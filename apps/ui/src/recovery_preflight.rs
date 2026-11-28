use crate::{api, app::Ui};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local_scoped_with_cancellation as spawn_local};
use serde_json::Value;

#[component]
pub fn RecoveryPreflightPanel() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let report = RwSignal::new(None::<Value>);
    let busy = RwSignal::new(false);
    Effect::new(move |_| {
        let _ = ui.selected.get();
        report.set(None);
    });
    let check = move |_| {
        if busy.get_untracked() {
            return;
        }
        let project_id = ui.selected.get_untracked();
        if project_id.is_empty() {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            let result = api::rpc::<Value>(Command::RecoveryPreflight {
                project_id: project_id.clone(),
            })
            .await;
            if ui.selected.get_untracked() == project_id {
                match result {
                    Ok(value) => report.set(Some(value)),
                    Err(error) => ui.error.set(error),
                }
            }
            let _ = busy.try_set(false);
        });
    };
    view! {<section class="panel"><div class="panel-top"><h2>"恢复预检清单"</h2><button class="button" disabled=move||busy.get()||ui.selected.get().is_empty() on:click=check>{move||if busy.get(){"正在核对各项依赖…"}else{"检查 / 重新检查"}}</button></div><div class="panel-body"><p class="muted">"先查看全部缺项，再逐项修复。预检检查本地材料、服务绑定和远端连接；接续控制在下方单独执行。现有材料可继续浏览。"</p>
        <Show when=move||report.get().is_some()>{move||{
            let value=report.get().unwrap_or_default();
            let items=value["items"].as_array().cloned().unwrap_or_default();
            let ready=value["ready"].as_bool().unwrap_or(false);
            let pending=value["pending"].as_bool().unwrap_or(false);
            view!{<p class="mt-16">{if !pending {"当前项目没有待接续的恢复状态。"} else if ready {"预检未发现阻塞项，可核对调度权后接续。"} else {"仍有待修复项目，修复后重新检查。"}}</p>{items.into_iter().map(|item|{
                let blocked=item["severity"]=="blocker";
                let category=item["category"].as_str().unwrap_or("").to_owned();
                let page=if category=="file" {"papers"} else {"settings"};
                view!{<article class=if blocked{"alert error mt-16"}else{"empty-note mt-16"}><div><strong>{format!("{} · {}",if blocked{"需修复"}else{"需核对"},item["resource_id"].as_str().unwrap_or(""))}</strong><p class="small preserve-lines">{item["message"].as_str().unwrap_or("").to_owned()}</p><p class="small preserve-lines">{item["action"].as_str().unwrap_or("").to_owned()}</p><p class="small muted">{format!("影响任务 {} 个",item["impacted_task_ids"].as_array().map(Vec::len).unwrap_or(0))}</p><button class="button mt-16" on:click=move |_|ui.navigate(page)>"打开修复位置"</button></div></article>}
            }).collect_view()}
            <details class="mt-16"><summary>"预检详情"</summary><pre class="document-content">{serde_json::to_string_pretty(&value).unwrap_or_default()}</pre></details>}
        }}</Show>
    </div></section>}
}
