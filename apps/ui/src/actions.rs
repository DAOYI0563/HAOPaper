use crate::{api, app::Ui};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local_scoped_with_cancellation as spawn_local};
use serde_json::Value;

fn format_seconds(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "0".into();
    }
    if (secs - secs.round()).abs() < 0.05 {
        format!("{:.0}", secs.round())
    } else {
        format!("{secs:.1}")
    }
}

#[component]
pub fn NextActions() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let report = RwSignal::new(None::<Value>);
    Effect::new(move |_| {
        let project_id = ui.selected.get();
        let _ = ui.project.get().map(|p| p.last_event);
        if project_id.is_empty() {
            report.set(None);
            return;
        }
        spawn_local(async move {
            match api::rpc::<Value>(Command::ProjectActions {
                project_id: project_id.clone(),
            })
            .await
            {
                Ok(value) if ui.selected.get_untracked() == project_id => report.set(Some(value)),
                Err(error) if ui.selected.get_untracked() == project_id => ui.error.set(error),
                _ => {}
            }
        });
    });
    let primary_page = Memo::new(move |_| {
        report
            .get()
            .and_then(|r| {
                r["primary_page"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        r["tasks"]
                            .as_array()
                            .and_then(|arr| {
                                arr.iter()
                                    .find(|t| t["status"] == "FAILED" || t["status"] == "UNKNOWN")
                            })
                            .and_then(|t| t["page"].as_str().map(str::to_owned))
                    })
                    .or_else(|| {
                        if r["repair_count"].as_u64().unwrap_or(0) > 0 {
                            Some("papers".into())
                        } else if r["decisions"].as_array().is_some_and(|d| !d.is_empty()) {
                            Some("branches".into())
                        } else if r["audit_findings"]
                            .as_array()
                            .is_some_and(|f| !f.is_empty())
                        {
                            Some("reports".into())
                        } else {
                            None
                        }
                    })
            })
            .unwrap_or_default()
    });
    view! {<section class="panel"><div class="panel-top"><h2>"下一步行动"</h2><span class="small muted">"依据完整任务历史、当前审计与证据缺口"</span></div><div class="panel-body">
        <p class="preserve-lines">{move || report.get().map(|r| {
            let tasks=r["tasks"].as_array().cloned().unwrap_or_default();
            let unknown=tasks.iter().filter(|t|t["status"]=="UNKNOWN").count();
            let failed=tasks.iter().filter(|t|t["status"]=="FAILED").count();
            let decisions=r["decisions"].as_array().map(Vec::len).unwrap_or(0);
            let repairs=r["repair_count"].as_u64().unwrap_or(0);
            let stage=r["stage_label"].as_str().unwrap_or("");
            let status=r["status_label"].as_str().unwrap_or("");
            let reason=r["reason"].as_str().unwrap_or("");
            let prefix=if !stage.is_empty() || !status.is_empty() { format!("当前：{stage} · {status}。") } else { String::new() };
            let suffix=if !reason.is_empty() { format!("\n{reason}") } else { String::new() };
            format!("{prefix}待决定 {decisions} 项，结果待核对 {unknown} 项，失败任务 {failed} 项，文献待修复 {repairs} 篇。{suffix}")
        }).unwrap_or_else(||"正在汇总完整研究状态…".into())}</p>
        <Show when=move||report.get().and_then(|r|r["next_action"].as_str().map(|s|!s.is_empty())).unwrap_or(false)>
            <div class="next-action-callout mt-12">
                <strong>"建议优先处理："</strong>
                <span>{move||report.get().and_then(|r|r["next_action"].as_str().map(str::to_owned)).unwrap_or_default()}</span>
            </div>
        </Show>
        <div class="action-grid mt-12">
            <button class="button" class:primary=move||primary_page.get()=="papers" on:click=move |_|ui.navigate("papers")>"修复文献与证据"</button>
            <button class="button" class:primary=move||primary_page.get()=="branches" on:click=move |_|ui.navigate("branches")>"处理研究决策"</button>
            <button class="button" class:primary=move||primary_page.get()=="simulation" || primary_page.get()=="theory" on:click=move |_|{ let target = primary_page.get_untracked(); ui.navigate(if target == "theory" { "theory" } else { "simulation" }); }>{move||if primary_page.get()=="theory"{"处理理论复核"}else{"核对实验与任务"}}</button>
            <button class="button" class:primary=move||primary_page.get()=="reports" on:click=move |_|ui.navigate("reports")>"查看审计问题"</button>
            <button class="button" on:click=move |_|ui.navigate("backups")>"恢复预检"</button>
        </div>
        <div class="usage-line mt-16">{move||report.get().map(|r|{
            let calls=r["usage"]["model_calls"].as_u64().unwrap_or(0);
            let input=r["usage"]["input_tokens"].as_u64().unwrap_or(0);
            let output=r["usage"]["output_tokens"].as_u64().unwrap_or(0);
            let secs=format_seconds(r["usage"]["compute_seconds"].as_f64().unwrap_or(0.0));
            format!("模型调用 {calls} 次 · 输入 {input} tokens · 输出 {output} tokens · 远端计算 {secs} 秒")
        }).unwrap_or_else(||"累计用量统计读取中…".into())}</div>
        <details class="mt-16"><summary>"待处理任务与决策"</summary>{move||report.get().map(|r|{
            let mut items=r["tasks"].as_array().cloned().unwrap_or_default();items.extend(r["decisions"].as_array().cloned().unwrap_or_default());
            items.into_iter().map(|item|{let page=item["page"].as_str().unwrap_or("overview").to_owned();view!{<div class="activity-row"><div class="activity-copy"><strong>{format!("{} · {}",item["kind"].as_str().unwrap_or(""),item["id"].as_str().unwrap_or(""))}</strong><p>{item["reason"].as_str().unwrap_or("请核对原执行回执").to_owned()}</p></div><button class="button" on:click=move |_|ui.navigate(&page)>"打开"</button></div>}}).collect_view()
        }).unwrap_or_default()}</details>
        <details class="mt-16"><summary>"当前完整性审计发现"</summary>{move||report.get().map(|r|r["audit_findings"].as_array().cloned().unwrap_or_default().into_iter().map(|f|view!{<div class="empty-note"><strong>{f["message"].as_str().unwrap_or("").to_owned()}</strong><p>{f["remediation"].as_str().unwrap_or("").to_owned()}</p><button class="button" on:click=move |_|ui.navigate("reports")>"查看审计来源"</button></div>}).collect_view()).unwrap_or_default()}</details>
    </div></section>}
}
