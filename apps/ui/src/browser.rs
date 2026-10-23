use crate::{api, app::Ui, settings::persist};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local};
use serde_json::json;

#[component]
pub fn BrowserSettings() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let status = RwSignal::new(None::<BrowserStatus>);
    let actions = RwSignal::new(Vec::<BrowserActionRecord>::new());
    let selected = RwSignal::new(None::<BrowserActionRecord>);
    let enabled = RwSignal::new(ui.settings.get_untracked().browser.enabled);
    let ids = RwSignal::new(
        ui.settings
            .get_untracked()
            .browser
            .chromium_extension_ids
            .join("\n"),
    );
    let profile = RwSignal::new(
        ui.settings
            .get_untracked()
            .browser
            .selected_profile_id
            .unwrap_or_default(),
    );
    let url = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    Effect::new(move |_| {
        let project_id = ui.selected.get();
        let _ = ui.workspace.get().map(|w| w.last_event);
        spawn_local(async move {
            if let Ok(value) = api::rpc(Command::BrowserStatus).await {
                let _ = status.try_set(Some(value));
            }
            if !project_id.is_empty() {
                if let Ok(value) = api::rpc(Command::BrowserActions { project_id }).await {
                    let _ = actions.try_set(value);
                }
            }
        });
    });
    view! {<div class="view"><section class="panel"><div class="panel-top"><h2>"默认浏览器"</h2><span class="tag neutral">{move||status.get().map(|s|match s.default_browser.as_str(){"chrome"=>"Chrome","edge"=>"Microsoft Edge","firefox"=>"Firefox",_=>"待检查"}).unwrap_or("待检查")}</span></div><div class="panel-body">
        <p class="muted">"网页操作使用实际连接的浏览器配置文件与登录状态。每个研究运行使用自己创建的标签，动作结果不明时先核对回执。"</p>
        <Show when=move||status.get().is_some_and(|s|s.reason.is_some())><p class="alert mt-16">{move||status.get().and_then(|s|s.reason).unwrap_or_default()}</p></Show>
        <form on:submit=move|e|{e.prevent_default();busy.set(true);spawn_local(async move{let result=async{let mut settings=ui.settings.get_untracked();settings.browser=BrowserConfig{enabled:enabled.get_untracked(),chromium_extension_ids:ids.get_untracked().lines().map(str::trim).filter(|s|!s.is_empty()).map(Into::into).collect(),selected_profile_id:if profile.get_untracked().is_empty(){None}else{Some(profile.get_untracked())}};persist(ui,settings).await?;let state=api::rpc(Command::SetupBrowser).await?;let _=status.try_set(Some(state));Ok::<(),String>(())}.await;if let Err(e)=result{ui.error.set(e);}let _=busy.try_set(false);});}>
            <label class="check-field mt-16"><input type="checkbox" prop:checked=move||enabled.get() on:change=move|e|enabled.set(event_target_checked(&e))/>"启用研究网页连接"</label>
            <div class="field mt-16"><label for="browser-extension-ids">"Chrome / Edge 扩展标识（每行一个）"</label><textarea id="browser-extension-ids" rows="2" prop:value=move||ids.get() on:input=move|e|ids.set(event_target_value(&e))/><p class="small muted">"从已安装的 HAOPaper 扩展面板复制标识。Firefox 使用配套扩展的固定标识。"</p></div>
            <div class="field"><label for="browser-profile">"研究使用的配置文件会话"</label><select id="browser-profile" prop:value=move||profile.get() on:change=move|e|profile.set(event_target_value(&e))><option value="">"单个连接时自动选择"</option><For each=move||status.get().map(|s|s.sessions).unwrap_or_default() key=|s|s.session_id.clone() children=move|s|view!{<option value=s.profile_id.clone()>{format!("{} · {} · {}",s.browser,&s.profile_id[..s.profile_id.len().min(8)],if s.state=="connected"{"已连接"}else{"已断开"})}</option>}/></select></div>
            <div class="button-row mt-16"><button class="button primary" disabled=move||busy.get()>"保存并注册连接组件"</button><button type="button" class="button" on:click=move |_|spawn_local(async move{if let Err(e)=api::invoke::<()>("open_browser_bundle",&json!({})).await{ui.error.set(e);}})>"打开扩展安装资料"</button></div>
        </form><p class="small muted mt-16">"安装并启用扩展后，在扩展面板授权网页访问并连接 HAOPaper。浏览器登录失效时，在该配置文件中完成登录后继续。"</p>
    </div></section>
    <Show when=move||!ui.selected.get().is_empty()><section class="panel"><div class="panel-top"><h2>"研究标签与网页资料"</h2></div><div class="panel-body">
        <form class="button-row" on:submit=move|e|{e.prevent_default();submit(ui,BrowserAction::Navigate{url:url.get_untracked()});}><input aria-label="研究网页地址" type="url" required placeholder="https://…" prop:value=move||url.get() on:input=move|e|url.set(event_target_value(&e))/><button class="button primary">"打开研究标签"</button></form>
        <div class="mt-16"><button class="button quiet" on:click=move |_|submit(ui,BrowserAction::CloseTask)>"关闭本研究的任务标签"</button></div>
        <For each=move||actions.get() key=|a|(a.id.clone(),a.state.clone(),a.updated_at.clone()) children=move|action|{
            let id=StoredValue::new(action.id.clone());let tab=action.receipt.as_ref().and_then(|r|r["result"]["tab_id"].as_u64());
            view!{<article class="provider-row"><div><h3>{action.action.capability()}<span class="tag neutral">{match action.state.as_str(){"completed"=>"已完成","unknown"=>"结果待核对","blocked"=>"待处理",_=>"执行中"}}</span></h3><p class="small muted">{action.reason.unwrap_or(action.created_at)}</p></div><div class="button-row"><button class="button quiet" on:click=move |_|{let action_id=id.get_value();let project_id=ui.selected.get_untracked();spawn_local(async move{match api::rpc(Command::BrowserActionDetail{project_id,action_id}).await{Ok(value)=>{let _=selected.try_set(value);},Err(e)=>ui.error.set(e)}});}>"查看资料"</button><Show when=move||tab.is_some()><button class="button" on:click=move |_|submit(ui,BrowserAction::Snapshot{tab_id:tab.unwrap(),text_offset:0,text_length:60000,node_offset:0})>"读取页面"</button></Show><button class="button quiet" on:click=move |_|submit(ui,BrowserAction::Reconcile{request_id:id.get_value()})>"核对回执"</button></div></article>}
        }/>
        <Show when=move||selected.get().is_some()><div class="mt-16"><h3>"网页动作资料"</h3><pre class="document-content">{move||selected.get().map(|s|serde_json::to_string_pretty(&s.receipt).unwrap_or_default()).unwrap_or_default()}</pre></div></Show>
    </div></section></Show></div>}
}
fn submit(ui: Ui, action: BrowserAction) {
    let project_id = ui.selected.get_untracked();
    spawn_local(async move {
        match api::rpc::<CommandReceipt>(Command::BrowserAction {
            project_id,
            scope_id: None,
            action,
        })
        .await
        {
            Ok(r) => {
                ui.notice.set(r.message);
                ui.refresh();
            }
            Err(e) => ui.error.set(e),
        }
    });
}
