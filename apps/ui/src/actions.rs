use crate::{api, app::Ui};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local_scoped_with_cancellation as spawn_local};
use serde_json::Value;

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
    view! {<section class="panel"><div class="panel-top"><h2>"下一步行动"</h2><span class="small muted">"依据完整任务历史、当前审计与证据缺口"</span></div><div class="panel-body">
        <p class="preserve-lines">{move || report.get().map(|r| {
            let tasks=r["tasks"].as_array().cloned().unwrap_or_default();
            let unknown=tasks.iter().filter(|t|t["status"]=="UNKNOWN").count();
            let failed=tasks.iter().filter(|t|t["status"]=="FAILED").count();
            format!("当前：{} · {}。待决定 {} 项，结果待核对 {} 项，失败任务 {} 项，文献待修复 {} 篇。\n{}",r["stage_label"].as_str().unwrap_or(""),r["status_label"].as_str().unwrap_or(""),r["decisions"].as_array().map(Vec::len).unwrap_or(0),unknown,failed,r["repair_count"],r["reason"].as_str().unwrap_or(""))
        }).unwrap_or_else(||"正在汇总完整研究状态…".into())}</p>
        <div class="button-row mt-16"><button class="button" on:click=move |_|ui.navigate("papers")>"修复文献与查看证据"</button><button class="button" on:click=move |_|ui.navigate("branches")>"处理研究决策"</button><button class="button" on:click=move |_|ui.navigate("simulation")>"核对实验与任务"</button><button class="button" on:click=move |_|ui.navigate("reports")>"查看审计问题"</button><button class="button" on:click=move |_|ui.navigate("backups")>"恢复预检"</button></div>
        <p class="small muted mt-16">{move||report.get().and_then(|r|r["next_action"].as_str().map(str::to_owned)).unwrap_or_default()}</p>
        <p class="small muted">{move||report.get().map(|r|format!("累计模型调用 {} 次 · 输入 {} tokens · 输出 {} tokens · 远端计算 {} 秒",r["usage"]["model_calls"],r["usage"]["input_tokens"],r["usage"]["output_tokens"],r["usage"]["compute_seconds"])).unwrap_or_default()}</p>
        <details class="mt-16"><summary>"待处理任务与决策"</summary>{move||report.get().map(|r|{
            let mut items=r["tasks"].as_array().cloned().unwrap_or_default();items.extend(r["decisions"].as_array().cloned().unwrap_or_default());
            items.into_iter().map(|item|{let page=item["page"].as_str().unwrap_or("overview").to_owned();view!{<div class="activity-row"><div class="activity-copy"><strong>{format!("{} · {}",item["kind"].as_str().unwrap_or(""),item["id"].as_str().unwrap_or(""))}</strong><p>{item["reason"].as_str().unwrap_or("请核对原执行回执").to_owned()}</p></div><button class="button" on:click=move |_|ui.navigate(&page)>"打开"</button></div>}}).collect_view()
        }).unwrap_or_default()}</details>
        <details class="mt-16"><summary>"当前完整性审计发现"</summary>{move||report.get().map(|r|r["audit_findings"].as_array().cloned().unwrap_or_default().into_iter().map(|f|view!{<div class="empty-note"><strong>{f["message"].as_str().unwrap_or("").to_owned()}</strong><p>{f["remediation"].as_str().unwrap_or("").to_owned()}</p><button class="button" on:click=move |_|ui.navigate("reports")>"查看审计来源"</button></div>}).collect_view()).unwrap_or_default()}</details>
    </div></section>}
}
