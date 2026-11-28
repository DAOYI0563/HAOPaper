use crate::{api, app::Ui};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local_scoped_with_cancellation as spawn_local};
use serde_json::Value;

#[component]
pub fn PolicyEvaluationPanel() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let policies = RwSignal::new(Vec::<PolicyVariant>::new());
    let candidate = RwSignal::new(String::new());
    let baseline = RwSignal::new(String::new());
    let selected_model = RwSignal::new(String::new());
    let report = RwSignal::new(Value::Null);
    let busy = RwSignal::new(false);
    let polling = RwSignal::new(false);
    let refresh = move || {
        spawn_local(async move {
            match api::rpc::<Vec<PolicyVariant>>(Command::Policies).await {
                Ok(items) => policies.set(items),
                Err(error) => ui.error.set(error),
            }
        })
    };
    refresh();
    // Poll while mounted. The server persists progress independently of this panel.
    Effect::new(move |_| {
        let id = candidate.get();
        baseline.set(String::new());
        report.set(Value::Null);
        if id.is_empty() {
            return;
        }
        spawn_local(async move {
            match api::rpc::<Value>(Command::PolicyEvaluationStatus {
                policy_id: id.clone(),
            })
            .await
            {
                Ok(value) if candidate.get_untracked() == id => report.set(value),
                Err(error) => ui.error.set(error),
                _ => {}
            }
        });
    });
    let interval = set_interval_with_handle(
        move || {
            let id = candidate.get_untracked();
            if id.is_empty() || polling.get_untracked() {
                return;
            }
            let status = report.get_untracked()["status"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            if !matches!(status.as_str(), "queued" | "running") {
                return;
            }
            polling.set(true);
            spawn_local(async move {
                match api::rpc::<Value>(Command::PolicyEvaluationStatus {
                    policy_id: id.clone(),
                })
                .await
                {
                    Ok(value) if candidate.get_untracked() == id => {
                        let done = !matches!(value["status"].as_str(), Some("queued" | "running"));
                        report.set(value);
                        if done {
                            ui.refresh();
                        }
                    }
                    Err(error) => ui.error.set(error),
                    _ => {}
                }
                polling.set(false);
            });
        },
        std::time::Duration::from_secs(2),
    )
    .ok();
    on_cleanup(move || {
        if let Some(handle) = interval {
            handle.clear();
        }
    });
    let running =
        move || busy.get() || matches!(report.get()["status"].as_str(), Some("queued" | "running"));
    view! {
        <section class="panel">
            <div class="panel-top"><h2>"实时策略对照评测"</h2><button class="button quiet" on:click=move |_|refresh()>"刷新策略"</button></div>
            <div class="panel-body">
                <p class="muted">"冻结候选与同类型基线，在相同的固定科研任务上调用实际配置模型。保存响应、引用、用量与回归；生成的仿真代码不会执行。评测在后台继续，关闭页面后可回来查看。"</p>
                <div class="form-grid">
                    <div class="field"><label for="eval-candidate">"候选策略"</label><select id="eval-candidate" disabled=running prop:value=move||candidate.get() on:change=move|event|candidate.set(event_target_value(&event))><option value="">"选择草稿或已评测策略"</option>{move||policies.get().into_iter().filter(|p|matches!(p.status,PolicyStatus::Draft|PolicyStatus::Evaluated)).map(|p|view!{<option value=p.id>{format!("{} · {}",p.name,p.kind)}</option>}).collect_view()}</select></div>
                    <div class="field"><label for="eval-baseline">"同类型基线"</label><select id="eval-baseline" disabled=running prop:value=move||baseline.get() on:change=move|event|baseline.set(event_target_value(&event))><option value="">"默认关联 / 已晋升 / 内置基线"</option>{move||{let id=candidate.get();let items=policies.get();let kind=items.iter().find(|p|p.id==id).map(|p|p.kind.clone());items.into_iter().filter(|p|p.id!=id&&Some(p.kind.clone())==kind).map(|p|view!{<option value=p.id>{p.name}</option>}).collect_view()}}</select></div>
                    <div class="field"><label for="eval-model">"配置模型（路由策略可覆盖）"</label><select id="eval-model" disabled=running prop:value=move||selected_model.get() on:change=move|event|selected_model.set(event_target_value(&event))><option value="">"选择实际模型"</option>{move||ui.settings.get().providers.into_iter().filter(|p|p.enabled).flat_map(|p|p.models.into_iter().map(move|m|{let reference=ModelRef{provider_id:p.id.clone(),model:m.id.clone()};view!{<option value=serde_json::to_string(&reference).unwrap_or_default()>{format!("{} / {}",p.name,m.id)}</option>}})).collect_view()}</select></div>
                </div>
                <button class="button primary" disabled=move||running()||candidate.get().is_empty()||selected_model.get().is_empty() on:click=move |_|{
                    let Ok(model)=serde_json::from_str::<ModelRef>(&selected_model.get_untracked()) else {ui.error.set("请选择模型".into());return;};
                    let id=candidate.get_untracked();let base=baseline.get_untracked();busy.set(true);
                    spawn_local(async move {
                        match api::rpc::<Value>(Command::StartPolicyEvaluation{policy_id:id.clone(),baseline_id:if base.is_empty(){None}else{Some(base)},model}).await {
                            Ok(value) if candidate.get_untracked()==id =>{report.set(value);ui.notice.set("策略评测已进入后台".into());},
                            Err(error)=>ui.error.set(error), _=>{},
                        }
                        busy.set(false);
                    });
                }>{move||if running(){"评测进行中…"}else{"开始实际对照评测"}}</button>
                <Show when=move||!report.get().is_null()>
                    <div class="mt-16" role="status" aria-live="polite"><p>{move||{let r=report.get();format!("{} · {}/{} · 任务版本 {}",r["status"].as_str().unwrap_or("未验证指标"),r["progress"]["completed"].as_u64().unwrap_or(0),r["progress"]["total"].as_u64().unwrap_or(0),r["task_version"].as_str().unwrap_or("—"))}}</p><progress max=move||report.get()["progress"]["total"].as_u64().unwrap_or(1).to_string() value=move||report.get()["progress"]["completed"].as_u64().unwrap_or(0).to_string()/>
                    <p class="small mono">{move||{let r=report.get();format!("候选 SHA-256: {}\n基线 SHA-256: {}",r["candidate"]["sha256"].as_str().unwrap_or("—"),r["baseline"]["sha256"].as_str().unwrap_or("—"))}}</p>
                    <p>{move||{let r=report.get();if r["status"]=="completed"{format!("{} · 通过 {} / {} · 错误 {} · 回归 {}",if r["summary"]["passed"]==true{"通过"}else{"未通过"},r["summary"]["passed_tasks"],r["summary"]["total"],r["summary"]["errors"],r["summary"]["regressions"])}else{r["error"].as_str().unwrap_or_default().to_owned()}}}</p></div>
                    {move||report.get()["tasks"].as_array().cloned().unwrap_or_default().into_iter().map(|task|{
                        let title=task["id"].as_str().unwrap_or_default().to_owned();let question=task["question"].as_str().unwrap_or_default().to_owned();
                        let regression=task["baseline"]["passed"]==true && task["candidate"].get("passed").is_some() && task["candidate"]["passed"]!=true;
                        view!{<details class="mt-16"><summary>{format!("{}{} · 基线 {} / 候选 {}",title,if regression{" · 回归"}else{""},arm_status(&task["baseline"]),arm_status(&task["candidate"]))}</summary><p>{question}</p><div class="form-grid">{["baseline","candidate"].into_iter().map(|arm|{let value=task[arm].clone();view!{<div><h3>{if arm=="baseline"{"基线"}else{"候选"}}</h3><p class="small">{format!("模型 {} · 耗时 {} ms · 用量 {}",value["model"],value["duration_ms"],value["usage"])}</p><pre class="document-content small">{value["response"].as_str().or(value["error"].as_str()).unwrap_or("等待执行").to_owned()}</pre><details><summary>"证据与检查详情"</summary><pre class="document-content small">{serde_json::to_string_pretty(&value).unwrap_or_default()}</pre></details></div>}}).collect_view()}</div></details>}
                    }).collect_view()}
                    {move||report.get()["history"].as_array().cloned().unwrap_or_default().into_iter().map(|run|view!{<details class="mt-16"><summary>{format!("历史评测 {} · {} · {}",run["run_id"].as_str().unwrap_or("—"),run["started_at"].as_str().unwrap_or("—"),run["status"].as_str().unwrap_or("—"))}</summary><pre class="document-content small">{serde_json::to_string_pretty(&run).unwrap_or_default()}</pre></details>}).collect_view()}
                    <details class="mt-16"><summary>"完整持久化报告"</summary><pre class="document-content small">{move||serde_json::to_string_pretty(&report.get()).unwrap_or_default()}</pre></details>
                </Show>
            </div>
        </section>
    }
}

fn arm_status(value: &Value) -> &'static str {
    if value.is_null() {
        "等待"
    } else if value.get("error").is_some() {
        "错误"
    } else if value["passed"] == true {
        "通过"
    } else {
        "未通过"
    }
}
