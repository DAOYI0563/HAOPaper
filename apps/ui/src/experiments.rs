use crate::{api, app::Ui};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local};
use std::collections::BTreeMap;

/// Mount under the existing Ui context: `<ExperimentDashboard/>`.
/// Uses complete snapshot records when available; otherwise reads every Records
/// page and only publishes analysis once the complete read succeeds.
#[component]
pub fn ExperimentDashboard() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let records = RwSignal::new(Vec::<Record>::new());
    let loading = RwSignal::new(false);
    let error = RwSignal::new(String::new());
    let generation = RwSignal::new(0_u64);
    Effect::new(move |_| {
        let selected = ui.selected.get();
        let snapshot = ui.project.get();
        let next = generation.get_untracked().wrapping_add(1);
        generation.set(next);
        records.set(Vec::new());
        error.set(String::new());
        loading.set(false);
        let Some(snapshot) = snapshot.filter(|p| p.project.id == selected) else {
            return;
        };
        let total = snapshot.record_counts.values().copied().sum::<u64>();
        if total <= snapshot.records.len() as u64 {
            records.set(snapshot.records);
            return;
        }
        loading.set(true);
        spawn_local(async move {
            let mut all = Vec::new();
            let mut offset = 0_u32;
            let mut expected_total = None;
            let mut seen = std::collections::BTreeSet::new();
            loop {
                if generation.try_get_untracked() != Some(next)
                    || ui.selected.get_untracked() != selected
                {
                    return;
                }
                match api::rpc::<Page<Record>>(Command::Records {
                    project_id: selected.clone(),
                    kind: None,
                    query: String::new(),
                    offset,
                    limit: 200,
                })
                .await
                {
                    Ok(page) => {
                        if generation.try_get_untracked() != Some(next)
                            || ui.selected.get_untracked() != selected
                        {
                            return;
                        }
                        if expected_total.is_some_and(|n| n != page.total) {
                            error.set("读取期间记录发生变化，请刷新后重试。".into());
                            break;
                        }
                        expected_total = Some(page.total);
                        let count = page.items.len();
                        if page.items.iter().any(|r| {
                            r.project_id != selected || !seen.insert((r.id.clone(), r.revision))
                        }) {
                            error.set("分页包含重复记录或项目不匹配，请刷新后重试。".into());
                            break;
                        }
                        all.extend(page.items);
                        if all.len() as u64 >= page.total {
                            records.set(all);
                            break;
                        }
                        if count == 0 || offset.checked_add(count as u32).is_none() {
                            error.set("记录分页未完整返回，暂不计算实验统计。".into());
                            break;
                        }
                        offset += count as u32;
                    }
                    Err(message) => {
                        if generation.try_get_untracked() != Some(next) {
                            return;
                        }
                        error.set(message);
                        break;
                    }
                }
            }
            if generation.try_get_untracked() == Some(next) {
                loading.set(false);
            }
        });
    });
    let analysis = Memo::new(move |_| analyze_experiments(&records.get()));
    view! {
        <section class="panel" aria-label="实验统计看板">
            <div class="panel-body">
                <h2>"实验看板"</h2>
                <p class="small muted">"按冻结配置、运行、尝试、参数和对比方法分别统计；随机种子为重复单位。95% 区间仅在完整数据与明确统计假设支持时显示，不合并分片内标准误。"</p>
                <Show when=move || loading.get()><p role="status">"正在读取完整实验记录…"</p></Show>
                <Show when=move || !error.get().is_empty()><p role="alert">{move || error.get()}</p><button class="button" on:click=move |_| ui.refresh()>"刷新重试"</button></Show>
                {move || {
                    let data = analysis.get();
                    let source_records = records.get();
                    let empty = data.experiments.is_empty() && !loading.get() && error.get().is_empty();
                    view! {
                        {empty.then(|| view! { <p class="empty-note">"暂无可解析的冻结配置与实验分片。"</p> })}
                        {data.checks.into_iter().map(|check| check_view(check, &source_records, ui)).collect_view()}
                        {curve_views(&data.experiments)}
                        {data.experiments.into_iter().map(|experiment| experiment_view(experiment, &source_records, ui)).collect_view()}
                    }
                }}
            </div>
        </section>
    }
}

fn provenance(sources: &[ObjectRef], records: &[Record], ui: Ui) -> impl IntoView + use<> {
    sources.iter().map(|source| {
        let record = records.iter().find(|r| r.id == source.id && r.revision == source.revision).cloned();
        let label = record.as_ref().map(|r| format!("{} · v{}", r.title, r.revision)).unwrap_or_else(|| format!("{} · v{}", source.id, source.revision));
        view! { <button class="button small" disabled=record.is_none() on:click=move |_| { if let Some(record) = &record { ui.open_record(record.clone()); } }>{label}</button> }
    }).collect_view()
}

fn check_view(check: ExperimentCheck, records: &[Record], ui: Ui) -> impl IntoView + use<> {
    view! { <div class="empty-note"><strong>{check.code}</strong>" · "{check.message}<div class="button-row">{provenance(&check.sources, records, ui)}</div></div> }
}

fn experiment_view(
    experiment: ExperimentSummary,
    records: &[Record],
    ui: Ui,
) -> impl IntoView + use<> {
    let heading = format!(
        "{} · {} · {}",
        experiment.experiment_id,
        experiment.baseline.as_deref().unwrap_or("研究方法"),
        experiment.purpose
    );
    let identity = format!(
        "研究修订 {} · run {} · attempt {} · manifest {}",
        experiment.research_revision,
        experiment.run_id,
        experiment.attempt_id,
        experiment.manifest_id
    );
    let seeds = format!(
        "预期 {:?}；已观测 {:?}；缺失 {:?}；分片 {}/{}",
        experiment.expected_seeds,
        experiment.observed_seeds,
        experiment.missing_seeds,
        experiment.completed_shards,
        experiment.expected_shards
    );
    view! {
        <article class="panel" style="margin-top:16px"><div class="panel-body">
            <h3>{heading}</h3><p class="small muted">{identity}</p>
            <p><strong>"参数 "</strong><code>{experiment_parameter_key(&experiment.parameters)}</code></p>
            <p><strong>"种子与完整性 "</strong>{seeds}</p>
            <div style="overflow-x:auto"><table style="width:100%;text-align:left;border-collapse:collapse">
                <thead><tr><th>"指标 / 单位"</th><th>"方向"</th><th>"种子 / 样本"</th><th>"种子均值"</th><th>"种子标准误"</th><th>"95% 置信区间"</th></tr></thead>
                <tbody>{experiment.metrics.into_iter().map(|metric| {
                    let interval = metric.confidence_interval.as_ref().map(|ci| format!("[{:.6}, {:.6}] · {}", ci.lower, ci.upper, ci.method)).unwrap_or_else(|| metric.interval_unavailable_reason.clone().unwrap_or_else(|| "无有效区间".into()));
                    let direction = match metric.direction.as_str() { "minimize" => "越小越好", "maximize" => "越大越好", "none" => "无优化方向", _ => "未定义" };
                    view! { <tr><td>{format!("{} ({})", metric.name, metric.unit)}</td><td>{direction}</td><td>{format!("{} / {}", metric.seed_count, metric.sample_count.map(|n| n.to_string()).unwrap_or_else(|| "未报告".into()))}</td><td>{number(metric.mean)}</td><td>{number(metric.seed_standard_error)}</td><td>{interval}</td></tr>
                    <tr><td colspan="6"><details><summary>"条件与原始种子值"</summary><p>{format!("方法：{}；条件：{}", metric.method, experiment_parameter_key(&metric.conditions))}</p>
                        {metric.observations.into_iter().map(|observation| view! { <div>{format!("seed {}: {}；分片内 SE {}；样本 {}", observation.seed, number(observation.value), number(observation.standard_error), observation.sample_count.map(|n|n.to_string()).unwrap_or_else(||"未报告".into()))}{provenance(&[observation.source], records, ui)}</div> }).collect_view()}
                    </details></td></tr> }
                }).collect_view()}</tbody>
            </table></div>
            {experiment.checks.into_iter().map(|check| check_view(check, records, ui)).collect_view()}
            <div class="button-row">{provenance(&experiment.sources, records, ui)}</div>
        </div></article>
    }
}

fn number(value: Option<f64>) -> String {
    value
        .filter(|v| v.is_finite())
        .map(|v| format!("{v:.6}"))
        .unwrap_or_else(|| "—".into())
}

// A curve requires exactly one numeric parameter, all other parameters fixed,
// matching conditions/method/unit/direction, distinct x values and valid CIs.
// Everything else remains an explicit table, without synthetic chart values.
fn curve_views(experiments: &[ExperimentSummary]) -> impl IntoView + use<> {
    type Point = (f64, f64, f64, f64);
    let mut groups = BTreeMap::<String, (String, Vec<Point>)>::new();
    for experiment in experiments {
        if experiment.checks.iter().any(|check| check.blocking) {
            continue;
        }
        let Some(parameters) = experiment.parameters.as_object() else {
            continue;
        };
        let axes = parameters
            .iter()
            .filter_map(|(key, value)| value.as_f64().filter(|x| x.is_finite()).map(|x| (key, x)))
            .collect::<Vec<_>>();
        // Multiple numeric dimensions have no unambiguous default x axis.
        if axes.len() != 1 {
            continue;
        }
        let (axis, x) = axes[0];
        let fixed = parameters
            .iter()
            .filter(|(key, _)| *key != axis)
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<serde_json::Map<_, _>>();
        for metric in &experiment.metrics {
            let (Some(y), Some(ci)) = (metric.mean, &metric.confidence_interval) else {
                continue;
            };
            let key = serde_json::json!([
                experiment.project_id,
                experiment.manifest_id,
                experiment.run_id,
                experiment.attempt_id,
                experiment.experiment_id,
                experiment.baseline,
                axis,
                fixed,
                metric.name,
                metric.unit,
                metric.direction,
                metric.method,
                metric.conditions
            ])
            .to_string();
            let label = format!(
                "{} · {} · {} ({}) vs {} · 固定参数 {}",
                experiment.experiment_id,
                experiment.baseline.as_deref().unwrap_or("研究方法"),
                metric.name,
                metric.unit,
                axis,
                serde_json::Value::Object(fixed.clone())
            );
            groups
                .entry(key)
                .or_insert_with(|| (label, Vec::new()))
                .1
                .push((x, y, ci.lower, ci.upper));
        }
    }
    groups.into_values().filter_map(|(label, mut points)| {
        points.sort_by(|a,b|a.0.total_cmp(&b.0));
        if points.len() < 2 || points.windows(2).any(|pair|pair[0].0 == pair[1].0) { return None; }
        let xmin = points.first()?.0;
        let xmax = points.last()?.0;
        let ymin = points.iter().map(|p|p.2).fold(f64::INFINITY,f64::min);
        let ymax = points.iter().map(|p|p.3).fold(f64::NEG_INFINITY,f64::max);
        let xrange = xmax - xmin;
        let yrange = ymax - ymin;
        if !xrange.is_finite() || !yrange.is_finite() { return None; }
        let sx = |x:f64| 75.0 + (x-xmin)/xrange*580.0;
        let sy = |y:f64| if yrange == 0.0 { 160.0 } else { 260.0-(y-ymin)/yrange*200.0 };
        let polyline = points.iter().map(|p|format!("{:.3},{:.3}",sx(p.0),sy(p.1))).collect::<Vec<_>>().join(" ");
        Some(view! { <figure style="margin:16px 0"><figcaption>{label.clone()}</figcaption>
            <svg viewBox="0 0 720 320" role="img" aria-label=label style="width:100%;max-width:900px;height:auto">
                <title>"完整独立种子均值与 95% 置信区间"</title>
                <path d="M75 45V260H655" stroke="currentColor" fill="none"/>
                <polyline points=polyline fill="none" stroke="var(--accent, #2563eb)" stroke-width="2"/>
                {points.into_iter().map(|p| {
                    let x=sx(p.0); let y=sy(p.1); let low=sy(p.2); let high=sy(p.3);
                    view! { <g><title>{format!("x={}; mean={}; 95% CI=[{},{}]",p.0,p.1,p.2,p.3)}</title>
                        <line x1=x x2=x y1=low y2=high stroke="currentColor"/>
                        <line x1=x-5.0 x2=x+5.0 y1=low y2=low stroke="currentColor"/>
                        <line x1=x-5.0 x2=x+5.0 y1=high y2=high stroke="currentColor"/>
                        <circle cx=x cy=y r="4" fill="var(--accent, #2563eb)"/>
                        <text x=x y="280" text-anchor="middle" fill="currentColor" font-size="11">{format!("{:.4}",p.0)}</text>
                    </g> }
                }).collect_view()}
                <text x="68" y="60" text-anchor="end" fill="currentColor" font-size="11">{format!("{ymax:.4}")}</text>
                <text x="68" y="260" text-anchor="end" fill="currentColor" font-size="11">{format!("{ymin:.4}")}</text>
                <text x="365" y="310" text-anchor="middle" fill="currentColor" font-size="12">"误差棒：95% 置信区间；统计假设见条件"</text>
            </svg>
        </figure> })
    }).collect_view()
}
