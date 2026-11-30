use crate::{
    api,
    app::{Icon, Ui},
};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub async fn persist(ui: Ui, settings: Settings) -> Result<(), String> {
    let saved = api::rpc(Command::SaveSettings { settings }).await?;
    ui.settings.set(saved);
    ui.notice.set("设置已保存，后续任务将使用新配置".into());
    Ok(())
}

#[component]
pub fn SettingsPage() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let tab = RwSignal::new("providers");
    Effect::new(move |_| {
        if !ui.pro_mode.get()
            && matches!(
                tab.get_untracked(),
                "judgment" | "compute" | "browser"
            )
        {
            tab.set("providers");
        }
    });
    view! {
        <div class="view">
            <div class="tabs" role="group" aria-label="设置分组">
                {move || {
                    let tabs: Vec<(&'static str, &'static str)> = if ui.pro_mode.get() {
                        vec![
                            ("providers", "生成模型"),
                            ("judgment", "结构化判断"),
                            ("routes", "阶段与角色"),
                            ("services", "文献与解析"),
                            ("compute", "计算目标"),
                            ("browser", "浏览器"),
                            ("workspace", "工作区"),
                        ]
                    } else {
                        vec![
                            ("providers", "模型配置"),
                            ("routes", "默认模型"),
                            ("services", "文献与解析"),
                            ("workspace", "通用偏好"),
                        ]
                    };
                    tabs.into_iter()
                        .map(|(id, label)| {
                            view! {
                                <button type="button" aria-pressed=move||if tab.get()==id{"true"}else{"false"} on:click=move |_|tab.set(id)>{label}</button>
                            }
                        })
                        .collect_view()
                }}
            </div>
            {move || match tab.get() {
                "browser" => view!{<crate::browser::BrowserSettings/>}.into_any(),
                "judgment" => view!{<JudgmentSettings/>}.into_any(),
                "routes" => view!{<Routes/>}.into_any(),
                "services" => view!{<Services/>}.into_any(),
                "compute" => view!{<crate::compute_settings::ComputeSettings/>}.into_any(),
                "workspace" => view!{<WorkspaceSettings/>}.into_any(),
                _ => view!{
                    <Providers/>
                    <Show when=move||ui.pro_mode.get() fallback=||view!{
                        <details>
                            <summary>"高级：模型协议能力测试"</summary>
                            <div class="mt-12"><ProtocolChecks/></div>
                        </details>
                    }>
                        <ProtocolChecks/>
                    </Show>
                }.into_any(),
            }}
        </div>
    }
}

#[component]
fn JudgmentSettings() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let editing = RwSignal::new(None::<String>);
    let name = RwSignal::new("Laya 决策服务".to_owned());
    let preset = RwSignal::new("laya".to_owned());
    let protocol = RwSignal::new("laya_predict".to_owned());
    let base = RwSignal::new("https://oxr.example.com/v1".to_owned());
    let endpoint = RwSignal::new("laya/predict".to_owned());
    let model = RwSignal::new("laya-multilingual".to_owned());
    let key = RwSignal::new(String::new());
    let auth_header = RwSignal::new(String::new());
    let auth_scheme = RwSignal::new("Bearer".to_owned());
    let options = RwSignal::new("{}".to_owned());
    let models_endpoint = RwSignal::new(String::new());
    let models_format = RwSignal::new("data".to_owned());
    let headers = RwSignal::new("{}".to_owned());
    let secret_headers = RwSignal::new(String::new());
    let enabled = RwSignal::new(true);
    let literature = RwSignal::new(true);
    let evidence = RwSignal::new(true);
    let busy = RwSignal::new(false);
    let result = RwSignal::new(String::new());
    view! {<div class="view">
        <section class="panel"><div class="panel-top"><h2>"结构化判断服务"</h2><span class="small muted">"密钥保存在 Windows 当前用户下"</span></div><div class="panel-body">
            <p class="muted">"Laya 与 Jev 配置可并存。文献排序仅调整阅读顺序；证据预筛结果须人工复核。"</p>
            <For each=move||ui.settings.get().judgment_providers key=|provider|(provider.id.clone(),provider.revision) children=move|provider|{
                let edit=provider.clone();
                let copy_provider=provider.clone();
                let test_id=provider.id.clone();
                let discover_id=provider.id.clone();
                view!{<div class="provider-row"><div><h3>{provider.name}</h3><p class="small muted">{format!("{:?} · {} · {} · 配置 {}",provider.protocol,provider.base_url,provider.model,provider.revision)}</p><p class="small muted">{format!("文献排序 {} · 证据预筛 {}",if provider.literature_ranking{"开"}else{"关"},if provider.evidence_prescreen{"开"}else{"关"})}</p></div><div class="button-row">
                    <button class="button" on:click=move |_|{editing.set(Some(edit.id.clone()));name.set(edit.name.clone());preset.set(edit.preset.clone());protocol.set(serde_json::to_value(edit.protocol).unwrap().as_str().unwrap().to_owned());base.set(edit.base_url.clone());endpoint.set(edit.endpoint.clone().unwrap_or_else(||edit.protocol.endpoint().into()));model.set(edit.model.clone());key.set(String::new());auth_header.set(edit.auth_header.clone().unwrap_or_default());auth_scheme.set(edit.auth_scheme.clone());options.set(serde_json::to_string_pretty(&edit.provider_options).unwrap_or_else(|_|"{}".into()));models_endpoint.set(edit.models_endpoint.clone().unwrap_or_default());models_format.set(edit.models_format.clone());headers.set(serde_json::to_string_pretty(&edit.extra_headers).unwrap_or_else(|_|"{}".into()));secret_headers.set(String::new());enabled.set(edit.enabled);literature.set(edit.literature_ranking);evidence.set(edit.evidence_prescreen);}>"编辑"</button>
                    <button class="button quiet" on:click=move |_|{let mut copy=copy_provider.clone();copy.id=new_id();copy.name=format!("{} 副本",copy.name);copy.literature_ranking=false;copy.evidence_prescreen=false;let mut settings=ui.settings.get_untracked();settings.judgment_providers.push(copy);spawn_local(async move{if let Err(error)=persist(ui,settings).await{ui.error.set(error);}});}>"复制"</button>
                    <button class="button" on:click=move |_|{let id=test_id.clone();result.set("正在检查 Noul、Choice 与 Score…".into());spawn_local(async move{match api::rpc::<Value>(Command::TestJudgment{provider_id:id}).await{Ok(value)=>result.set(format!("{} · 请求模型 {} · 实际模型 {} · 输入/输出 {} / {} tokens · {} ms",if value["passed"]==true{"能力检查通过"}else{"能力检查失败"},value["requested_model"].as_str().unwrap_or(""),value["actual_model"].as_str().unwrap_or("未披露"),value["usage"]["input_tokens"].as_u64().unwrap_or(0),value["usage"]["output_tokens"].as_u64().unwrap_or(0),value["duration_ms"].as_u64().unwrap_or(0))),Err(error)=>result.set(error)}}); }>"测试能力"</button>
                    <button class="button quiet" on:click=move |_|{let id=discover_id.clone();spawn_local(async move{match api::rpc::<Vec<String>>(Command::DiscoverJudgmentModels{provider_id:id}).await{Ok(values)=>result.set(format!("服务返回 {} 个模型：{}",values.len(),values.join("、"))),Err(error)=>result.set(error)}}); }>"读取模型列表"</button>
                </div></div>}
            }/>
            <Show when=move||!result.get().is_empty()><div class="alert mt-16" role="status">{move||result.get()}</div></Show>
        </div></section>
        <section class="panel"><div class="panel-top"><h2>{move||if editing.get().is_some(){"编辑判断服务"}else{"添加判断服务"}}</h2><Show when=move||editing.get().is_some()><button class="button quiet" type="button" on:click=move |_|{editing.set(None);name.set("Laya 决策服务".into());preset.set("laya".into());protocol.set("laya_predict".into());base.set("https://oxr.example.com/v1".into());endpoint.set("laya/predict".into());model.set("laya-multilingual".into());key.set(String::new());auth_header.set(String::new());auth_scheme.set("Bearer".into());options.set("{}".into());models_endpoint.set(String::new());models_format.set("data".into());headers.set("{}".into());secret_headers.set(String::new());enabled.set(true);literature.set(true);evidence.set(true);}> "改为新增" </button></Show></div>
            <form class="panel-body" on:submit=move|event|{event.prevent_default();if busy.get_untracked(){return;}busy.set(true);spawn_local(async move{
                let saved=async{
                    let mut settings=ui.settings.get_untracked();let id=editing.get_untracked().unwrap_or_else(new_id);
                    let existing=settings.judgment_providers.iter().find(|provider|provider.id==id).cloned();
                    let mut credential_ref=existing.as_ref().and_then(|provider|provider.credential_ref.clone());
                    if !key.get_untracked().is_empty(){let reference=format!("judgment-{id}");let _:Value=api::rpc(Command::SaveSecret{reference:reference.clone(),secret:key.get_untracked()}).await?;credential_ref=Some(reference);}
                    let provider_options:BTreeMap<String,Value>=serde_json::from_str(&options.get_untracked()).map_err(|error|format!("协议附加参数必须是 JSON 对象：{error}"))?;
                    let extra_headers:BTreeMap<String,String>=serde_json::from_str(&headers.get_untracked()).map_err(|error|format!("普通请求头必须是 JSON 对象：{error}"))?;
                    let mut saved_secret_headers=existing.as_ref().map(|provider|provider.secret_headers.clone()).unwrap_or_default();
                    if !secret_headers.get_untracked().trim().is_empty(){let values:BTreeMap<String,String>=serde_json::from_str(&secret_headers.get_untracked()).map_err(|error|format!("敏感请求头必须是 JSON 对象：{error}"))?;saved_secret_headers.clear();for (index,(header,value)) in values.into_iter().enumerate(){let reference=format!("judgment-{id}-header-{index}");let _:Value=api::rpc(Command::SaveSecret{reference:reference.clone(),secret:value}).await?;saved_secret_headers.insert(header,reference);}}
                    let provider=JudgmentProvider{id:id.clone(),name:name.get_untracked(),preset:preset.get_untracked(),revision:settings.revision,enabled:enabled.get_untracked(),protocol:serde_json::from_value(json!(protocol.get_untracked())).map_err(|error|error.to_string())?,base_url:base.get_untracked(),endpoint:if endpoint.get_untracked().trim().is_empty(){None}else{Some(endpoint.get_untracked())},model:model.get_untracked(),credential_ref,auth_header:if auth_header.get_untracked().trim().is_empty(){None}else{Some(auth_header.get_untracked())},auth_scheme:auth_scheme.get_untracked(),extra_headers,secret_headers:saved_secret_headers,provider_options,models_endpoint:if models_endpoint.get_untracked().trim().is_empty(){None}else{Some(models_endpoint.get_untracked())},models_format:models_format.get_untracked(),literature_ranking:literature.get_untracked(),evidence_prescreen:evidence.get_untracked()};
                    if provider.enabled&&provider.literature_ranking{for current in &mut settings.judgment_providers{current.literature_ranking=false;}}
                    if provider.enabled&&provider.evidence_prescreen{for current in &mut settings.judgment_providers{current.evidence_prescreen=false;}}
                    settings.judgment_providers.retain(|current|current.id!=id);settings.judgment_providers.push(provider);persist(ui,settings).await?;editing.set(Some(id));key.set(String::new());Ok::<_,String>(())
                }.await;if let Err(error)=saved{ui.error.set(error);}busy.set(false);
            });}>
                <div class="form-grid"><div class="field"><label for="judgment-preset">"提供商预设"</label><select id="judgment-preset" prop:value=move||preset.get() on:change=move|event|{let value=event_target_value(&event);let (label,protocol_value,base_value,endpoint_value,model_value,models_value,format_value)=match value.as_str(){"laya"=>("Laya 决策服务","laya_predict","https://oxr.example.com/v1","laya/predict","laya-multilingual","models","data"),"typesafe_official"=>("TypeSafe 官方","typesafe_systemone","https://api.typesafe.ai","v1/systemone","jev-1.13.0","v1/models","typesafe"),"vercel_typesafe"=>("Vercel TypeSafe","typesafe_systemone","https://ai-gateway.vercel.sh/typesafe","v1/systemone","typesafe-ai/jev","v1/models","typesafe"),"vercel_evaluation"=>("Vercel Evaluation","vercel_evaluation","https://ai-gateway.vercel.sh","v1/evaluate","typesafe-ai/jev","v1/models","auto"),"openrouter_systemone"=>("OpenRouter System One","typesafe_systemone","https://openrouter.ai","api/v1/systemone","typesafe/jev-1.13","api/v1/models","openrouter"),"openrouter_decisions"=>("OpenRouter Decisions","openrouter_decisions","https://openrouter.ai","api/alpha/decisions","typesafe/jev-1.13","api/v1/models","openrouter"),"google_decision"=>("Google decision","gemini_decisions","https://generativelanguage.googleapis.com","v1beta/decisions","gemini-decision-1","","data"),_=>{preset.set(value);return;}};preset.set(value);name.set(label.into());protocol.set(protocol_value.into());base.set(base_value.into());endpoint.set(endpoint_value.into());model.set(model_value.into());models_endpoint.set(models_value.into());models_format.set(format_value.into());auth_scheme.set("Bearer".into());if label=="Google decision"{auth_header.set("x-goog-api-key".into());}}><option value="laya">"Laya"</option><option value="typesafe_official">"TypeSafe 官方 Jev"</option><option value="vercel_typesafe">"Vercel TypeSafe"</option><option value="vercel_evaluation">"Vercel Evaluation"</option><option value="openrouter_systemone">"OpenRouter System One"</option><option value="openrouter_decisions">"OpenRouter Decisions"</option><option value="google_decision">"Google decision（Gemini Decision 1）"</option><option value="custom">"自定义服务"</option></select></div><div class="field"><label for="judgment-name">"配置名称"</label><input id="judgment-name" required prop:value=move||name.get() on:input=move|event|name.set(event_target_value(&event))/></div></div>
                <div class="form-grid"><div class="field"><label for="judgment-protocol">"请求协议"</label><select id="judgment-protocol" prop:value=move||protocol.get() on:change=move|event|protocol.set(event_target_value(&event))><option value="laya_predict">"Laya Predict"</option><option value="typesafe_systemone">"Jev System One 兼容"</option><option value="vercel_evaluation">"Vercel Evaluation"</option><option value="openrouter_decisions">"OpenRouter Decisions"</option><option value="gemini_decisions">"Gemini Decisions"</option></select></div><div class="field"><label for="judgment-model">"模型标识"</label><input id="judgment-model" required prop:value=move||model.get() on:input=move|event|model.set(event_target_value(&event))/></div></div>
                <div class="field"><label for="judgment-base">"服务基地址"</label><input id="judgment-base" type="url" required prop:value=move||base.get() on:input=move|event|base.set(event_target_value(&event))/></div>
                <div class="form-grid"><div class="field"><label for="judgment-endpoint">"请求端点"</label><input id="judgment-endpoint" required prop:value=move||endpoint.get() on:input=move|event|endpoint.set(event_target_value(&event)) placeholder="laya/predict"/></div><div class="field"><label for="judgment-models-endpoint">"模型列表端点"</label><input id="judgment-models-endpoint" prop:value=move||models_endpoint.get() on:input=move|event|models_endpoint.set(event_target_value(&event)) placeholder="models"/></div></div>
                <div class="form-grid"><div class="field"><label for="judgment-key">"API Key"</label><input id="judgment-key" type="password" autocomplete="new-password" prop:value=move||key.get() on:input=move|event|key.set(event_target_value(&event)) placeholder="留空保留已保存密钥；Laya 可读取 local_API_KEY"/></div><div class="field"><label for="judgment-models-format">"模型列表格式"</label><select id="judgment-models-format" prop:value=move||models_format.get() on:change=move|event|models_format.set(event_target_value(&event))><option value="auto">"自动识别 data / models"</option><option value="typesafe">"TypeSafe models"</option><option value="openrouter">"OpenRouter data"</option><option value="data">"data 数组"</option><option value="models">"models 数组"</option></select></div></div>
                <details class="mt-16"><summary>"高级连接设置"</summary><div class="form-grid mt-16"><div class="field"><label for="judgment-auth-header">"认证头名称"</label><input id="judgment-auth-header" prop:value=move||auth_header.get() on:input=move|event|auth_header.set(event_target_value(&event)) placeholder="默认 Authorization"/></div><div class="field"><label for="judgment-auth-scheme">"认证方案"</label><input id="judgment-auth-scheme" prop:value=move||auth_scheme.get() on:input=move|event|auth_scheme.set(event_target_value(&event)) placeholder="Bearer"/></div></div><div class="form-grid"><div class="field"><label for="judgment-options">"协议附加参数 JSON"</label><textarea id="judgment-options" rows="2" prop:value=move||options.get() on:input=move|event|options.set(event_target_value(&event)) placeholder="{}"/></div><div class="field"><label for="judgment-headers">"普通请求头 JSON"</label><textarea id="judgment-headers" rows="2" prop:value=move||headers.get() on:input=move|event|headers.set(event_target_value(&event)) placeholder="{}"/></div></div><div class="field"><label for="judgment-secret-headers">"敏感请求头 JSON"</label><textarea id="judgment-secret-headers" rows="2" prop:value=move||secret_headers.get() on:input=move|event|secret_headers.set(event_target_value(&event)) placeholder="留空保留已保存请求头"/></div></details>
                <label class="check-field"><input type="checkbox" prop:checked=move||enabled.get() on:change=move|event|enabled.set(event_target_checked(&event))/>{ "启用此服务" }</label>
                <label class="check-field"><input type="checkbox" prop:checked=move||literature.get() on:change=move|event|literature.set(event_target_checked(&event))/>{ "文献排序（手动应用于当前页，最多 20 篇）" }</label>
                <label class="check-field"><input type="checkbox" prop:checked=move||evidence.get() on:change=move|event|evidence.set(event_target_checked(&event))/>{ "证据关系预筛（仅处理已定位引文）" }</label>
                <button class="button primary mt-16" disabled=move||busy.get()>{move||if busy.get(){"保存中…"}else{"保存判断服务"}}</button>
            </form>
        </section>
    </div>}
}

#[component]
fn ProtocolChecks() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let model = RwSignal::new(String::new());
    let capability = RwSignal::new("tools".to_owned());
    let busy = RwSignal::new(false);
    let result = RwSignal::new(None::<Value>);
    view! {<section class="panel"><div class="panel-top"><h2>"模型协议能力"</h2></div><div class="panel-body">
        <p class="muted">"分别检查流式响应、工具调用与结果回传、结构化输出。验证使用独立样例，通过后更新该模型的可用能力。"</p>
        <form on:submit=move|e|{e.prevent_default();if busy.get_untracked(){return;}busy.set(true);result.set(None);spawn_local(async move{
            let outcome=async{
                let model:ModelRef=serde_json::from_str(&model.get_untracked()).map_err(|_|"请选择要验证的模型".to_owned())?;
                let value:Value=api::rpc(Command::ProbeModel{model,capability:capability.get_untracked()}).await?;
                if let Some(settings)=value.get("settings"){ui.settings.set(serde_json::from_value(settings.clone()).map_err(|e|e.to_string())?);}
                let _=result.try_set(Some(value));Ok::<(),String>(())
            }.await;if let Err(error)=outcome{ui.error.set(error);}let _=busy.try_set(false);
        });}>
            <div class="form-grid mt-16"><div class="field"><label for="probe-model">"模型"</label><select id="probe-model" required prop:value=move||model.get() on:change=move|e|model.set(event_target_value(&e))><ModelOptions/></select></div>
            <div class="field"><label for="probe-capability">"验证项目"</label><select id="probe-capability" prop:value=move||capability.get() on:change=move|e|capability.set(event_target_value(&e))><option value="tools">"工具调用与结果回传"</option><option value="stream">"流式中文响应"</option><option value="tools_stream">"流式工具往返"</option><option value="json_schema">"JSON Schema 结构输出"</option><option value="json_object">"JSON 对象输出（Chat / Responses）"</option><option value="native_continuation">"Responses 原生会话续接"</option></select></div></div>
            <button class="button primary" disabled=move||busy.get()>{move||if busy.get(){"正在验证…"}else{"验证并更新能力"}}</button>
        </form>
        <Show when=move||result.get().is_some()><div class="empty-note mt-16">{move||result.get().map(|r|format!("{} · {} · 实际模型：{}",if r["probe"]["passed"]==true{"本次检查通过"}else{"本次检查未通过"},r["note"].as_str().unwrap_or(r["probe"]["explanation"].as_str().unwrap_or("")),r["probe"]["actual_models"].as_array().map(|v|v.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" / ")).unwrap_or_default())).unwrap_or_default()}</div></Show>
        <For each=move||{
            let settings=ui.settings.get();let selected=serde_json::from_str::<ModelRef>(&model.get()).ok();
            selected.as_ref().and_then(|m|settings.model(m).ok()).map(|(_,m)|m.capability_checks.iter().map(|(k,v)|(k.clone(),v.clone())).collect::<Vec<_>>()).unwrap_or_default()
        } key=|(capability,check)|(capability.clone(),check["tested_at"].as_str().unwrap_or("").to_owned()) children=|(capability,check)|view!{<div class="provider-row"><span>{capability}</span><span class="tag neutral">{if check["passed"]==true{"已通过样例检查"}else{"未通过"}}</span><span class="small muted">{check["tested_at"].as_str().unwrap_or("").to_owned()}</span></div>}/>
    </div></section>}
}

#[component]
fn Providers() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let editing = RwSignal::new(None::<String>);
    let editing_revision = RwSignal::new(None::<u32>);
    let name = RwSignal::new(String::new());
    let base = RwSignal::new("https://cpa.zhldai.com/v1".to_owned());
    let protocol = RwSignal::new("openai_chat_completions".to_owned());
    let models = RwSignal::new(String::new());
    let key = RwSignal::new(String::new());
    let endpoint = RwSignal::new(String::new());
    let context_limit = RwSignal::new(String::new());
    let streaming = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let test_result = RwSignal::new(String::new());
    let syncing = RwSignal::new(false);
    let auto_refresh = ui.auto_sync_models;
    let synced_providers = RwSignal::new(BTreeSet::<(
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    )>::new());
    Effect::new(move |_| {
        if !auto_refresh.get() {
            synced_providers.update(|s| s.clear());
            return;
        }
        if syncing.get_untracked() {
            return;
        }
        let already = synced_providers.get_untracked();
        let pending: Vec<_> = ui
            .settings
            .get()
            .providers
            .into_iter()
            .filter(|p| p.enabled)
            .map(|p| {
                (
                    p.id,
                    format!("{:?}", p.protocol),
                    p.base_url,
                    p.endpoint,
                    p.models_endpoint,
                    p.credential_ref,
                )
            })
            .filter(|key| !already.contains(key))
            .collect();
        if pending.is_empty() {
            return;
        }
        // 按连接指纹记录当前页签已尝试的提供商：既避免同步成功/失败或切主题时重复触发，又支持新增/编辑/重进页签后自动同步
        synced_providers.update(|s| {
            for key in &pending {
                s.insert(key.clone());
            }
        });
        syncing.set(true);
        spawn_local(async move {
            for (provider_id, ..) in pending {
                match api::rpc::<Value>(Command::SyncModels {
                    provider_id: provider_id.clone(),
                })
                .await
                {
                    Ok(value) => {
                        if let Some(settings) = value.get("settings") {
                            if let Ok(fresh) = serde_json::from_value::<Settings>(settings.clone())
                            {
                                if fresh.revision >= ui.settings.get_untracked().revision {
                                    ui.settings.set(fresh);
                                }
                            }
                        }
                    }
                    Err(error) => {
                        let _ = test_result.try_set(format!("自动同步模型失败：{error}"));
                    }
                }
            }
            let _ = syncing.try_set(false);
        });
    });
    view! {<div class="view"><section class="panel"><div class="panel-top"><h2>"已配置的提供商"</h2><span class="small muted">"凭据保存在 Windows 当前用户下"</span><label class="sync-switch"><input type="checkbox" prop:checked=move||auto_refresh.get() on:change=move|e|{let checked=event_target_checked(&e);auto_refresh.set(checked);api::local_set("haopaper-auto-sync", if checked {"1"} else {"0"});}/>"自动同步模型"</label></div><div class="panel-body">
    <Show when=move||!ui.settings.get().providers.is_empty() fallback=||view!{<p class="muted">"添加一个模型提供商，再配置默认模型与辩论角色。"</p>}>
        <For each=move||ui.settings.get().providers key=|p|(p.id.clone(),p.revision) children=move|provider|{
            let edit=provider.clone();let test=provider.clone();let provider_id=provider.id.clone();
            view!{<div class="provider-row"><div><h3>{provider.name}</h3><p class="small muted">{format!("{} · {} 个模型",provider.base_url,provider.models.len())}</p><p class="small mono muted">{format!("{:?} · 配置 {}",provider.protocol,provider.revision)}</p></div><div class="button-row"><button class="button" on:click=move |_|{
                editing.set(Some(edit.id.clone()));editing_revision.set(Some(ui.settings.get_untracked().revision));name.set(edit.name.clone());base.set(edit.base_url.clone());protocol.set(serde_json::to_value(edit.protocol).unwrap().as_str().unwrap().into());
                models.set(edit.models.iter().map(|m|m.id.clone()).collect::<Vec<_>>().join("\n"));endpoint.set(edit.endpoint.clone().unwrap_or_default());let limits=edit.models.iter().map(|m|m.context_limit).collect::<BTreeSet<_>>();context_limit.set(if limits.len()==1{limits.first().copied().flatten().map(|value|value.to_string()).unwrap_or_default()}else{String::new()});key.set(String::new());streaming.set(edit.models.iter().any(|m|m.capabilities.contains("stream")));
            }>"编辑"</button><button class="button" on:click=move |_|{
                if let Some(model)=test.models.first(){let model=ModelRef{provider_id:test.id.clone(),model:model.id.clone()};test_result.set("正在检查基本文本调用…".into());spawn_local(async move{match api::rpc::<Value>(Command::TestModel{model}).await{Ok(result)=>test_result.set(format!("{} · 实际模型 {} · {} ms",result["text"].as_str().unwrap_or(""),result["actual_model"].as_str().unwrap_or("服务未披露"),result["duration_ms"])),Err(e)=>test_result.set(e)}});}
            }>"测试连接"</button><button class="button quiet" disabled=move||syncing.get() on:click=move |_|{
                syncing.set(true);test_result.set("正在从服务同步模型列表…".into());let id=provider_id.clone();
                spawn_local(async move{
                    match api::rpc::<Value>(Command::SyncModels{provider_id:id}).await{
                        Ok(value)=>{let count=value["count"].as_u64().unwrap_or(0);let _=test_result.try_set(format!("已同步 {} 个模型",count));if let Some(settings)=value.get("settings"){if let Ok(fresh)=serde_json::from_value::<Settings>(settings.clone()){if fresh.revision>=ui.settings.get_untracked().revision{ui.settings.set(fresh);}}}}
                        Err(e)=>{let _=test_result.try_set(e);},
                    }
                    let _=syncing.try_set(false);
                });
            }>{move||if syncing.get(){"同步中…"}else{"同步模型列表"}}</button></div></div>}
        }/>
    </Show><Show when=move||!test_result.get().is_empty()><div class="alert mt-16" role="status">{move||test_result.get()}</div></Show>
    </div></section>
    <section class="panel"><div class="panel-top"><h2>{move||if editing.get().is_some(){"编辑提供商"}else{"添加提供商"}}</h2><Show when=move||editing.get().is_some()><button class="button quiet" on:click=move |_|{editing.set(None);name.set(String::new());models.set(String::new());context_limit.set(String::new());key.set(String::new());}>"改为新增"</button></Show></div><form class="panel-body" on:submit=move|event|{
        event.prevent_default();if busy.get_untracked(){return;}busy.set(true);
        spawn_local(async move{
            let result=async{
                let mut settings=ui.settings.get_untracked();
                if editing.get_untracked().is_some() && editing_revision.get_untracked()!=Some(settings.revision){return Err("配置已更新，请重新点击编辑后再保存".to_owned());}
                let id=editing.get_untracked().unwrap_or_else(new_id);
                let existing=settings.providers.iter().find(|p|p.id==id).cloned();
                let mut credential_ref=existing.as_ref().and_then(|p|p.credential_ref.clone());
                if !key.get_untracked().is_empty(){let reference=format!("provider-{id}");let _:Value=api::rpc(Command::SaveSecret{reference:reference.clone(),secret:key.get_untracked()}).await?;credential_ref=Some(reference);}
                let configured_limit=context_limit.get_untracked().trim().to_owned();
                let configured_limit=if configured_limit.is_empty(){None}else{let value=configured_limit.parse::<u64>().map_err(|_|"上下文上限必须是正整数".to_owned())?;if value<1024{return Err("上下文上限至少为 1024 tokens".to_owned());}Some(value)};
                let definitions=models.get_untracked().lines().map(str::trim).filter(|s|!s.is_empty()).map(|id|{
                    let old=existing.as_ref().and_then(|p|p.models.iter().find(|m|m.id==id));
                    let mut capabilities=old.map(|m|m.capabilities.clone()).unwrap_or_default();capabilities.insert("text".into());if streaming.get_untracked(){capabilities.insert("stream".into());}else{capabilities.remove("stream");}
                    ModelDefinition{id:id.into(),identity:old.map(|m|m.identity.clone()).unwrap_or_else(||id.into()),aliases:old.map(|m|m.aliases.clone()).unwrap_or_default(),capabilities,capability_checks:old.map(|m|m.capability_checks.clone()).unwrap_or_default(),context_limit:configured_limit.or_else(||old.and_then(|m|m.context_limit)),parameters:old.map(|m|m.parameters.clone()).unwrap_or_default()}
                }).collect::<Vec<_>>();
                if definitions.is_empty(){return Err("请至少填写一个模型标识".to_owned());}
                let provider=ModelProvider{id:id.clone(),name:name.get_untracked(),revision:settings.revision,enabled:true,
                    protocol:serde_json::from_value(json!(protocol.get_untracked())).map_err(|e|e.to_string())?,base_url:base.get_untracked(),endpoint:if endpoint.get_untracked().trim().is_empty(){None}else{Some(endpoint.get_untracked())},credential_ref,
                    auth_header:existing.as_ref().and_then(|p|p.auth_header.clone()),extra_headers:existing.as_ref().map(|p|p.extra_headers.clone()).unwrap_or_default(),secret_headers:existing.as_ref().map(|p|p.secret_headers.clone()).unwrap_or_default(),models:definitions.clone(),models_endpoint:existing.as_ref().and_then(|p|p.models_endpoint.clone()),anthropic_version:Some("2023-06-01".into())};
                settings.providers.retain(|p|p.id!=id);settings.providers.push(provider);
                if settings.routes.is_empty(){settings.routes.push(ModelRoute{id:new_id(),revision:settings.revision,project_id:None,stage:None,role:None,primary:ModelRef{provider_id:id.clone(),model:definitions[0].id.clone()},fallbacks:vec![],required_capabilities:BTreeSet::from(["text".into()]),system_prompt:String::new(),parameters:BTreeMap::new()});}
                synced_providers.update(|s|s.retain(|k|k.0!=id));persist(ui,settings).await?;editing.set(Some(id));editing_revision.set(Some(ui.settings.get_untracked().revision));key.set(String::new());Ok::<_,String>(())
            }.await;
            if let Err(e)=result{ui.error.set(e);}busy.set(false);
        });
    }><div class="form-grid"><div class="field"><label for="provider-name">"显示名称"</label><input id="provider-name" required prop:value=move||name.get() on:input=move|e|name.set(event_target_value(&e))/></div><div class="field"><label for="provider-protocol">"接口协议"</label><select id="provider-protocol" prop:value=move||protocol.get() on:change=move|e|protocol.set(event_target_value(&e))><option value="openai_chat_completions">"OpenAI Chat Completions"</option><option value="openai_responses">"OpenAI Responses"</option><option value="anthropic_messages">"Anthropic Messages"</option></select></div></div>
        <div class="field"><label for="provider-base">"API 基地址"</label><input id="provider-base" type="url" required prop:value=move||base.get() on:input=move|e|base.set(event_target_value(&e))/></div>
        <div class="form-grid"><div class="field"><label for="provider-key">"API Key"</label><input id="provider-key" type="password" autocomplete="new-password" prop:value=move||key.get() on:input=move|e|key.set(event_target_value(&e)) placeholder="留空保留已保存凭据"/></div><div class="field"><label for="provider-endpoint">"自定义端点（可选）"</label><input id="provider-endpoint" prop:value=move||endpoint.get() on:input=move|e|endpoint.set(event_target_value(&e)) placeholder="使用所选协议的标准端点"/></div></div>
        <div class="field"><label for="provider-models">"模型标识（每行一个）"</label><textarea id="provider-models" rows="4" required prop:value=move||models.get() on:input=move|e|models.set(event_target_value(&e)) placeholder="填写服务实际接受的模型名称"/></div>
        <div class="field"><label for="provider-context-limit">"统一上下文上限（tokens，可选）"</label><input id="provider-context-limit" type="number" min="1024" step="1024" prop:value=move||context_limit.get() on:input=move|e|context_limit.set(event_target_value(&e)) placeholder="例如 128000；留空保留已有配置"/><p class="small muted">"统一应用于本页所有模型；留空保留已有配置。超过上限的请求会在发送前失败并尝试备用模型。"</p></div>
        <label class="check-field"><input type="checkbox" prop:checked=move||streaming.get() on:change=move|e|streaming.set(event_target_checked(&e))/>"此服务支持流式响应"</label>
        <button class="button primary mt-16" disabled=move||busy.get()>{move||if busy.get(){"保存中…"}else{"保存提供商"}}</button>
    </form></section></div>}
}

fn model_value(model: &ModelRef) -> String {
    serde_json::to_string(model).unwrap_or_default()
}

#[component]
fn ModelOptions() -> impl IntoView {
    let ui = expect_context::<Ui>();
    view! {<option value="">"选择模型"</option>{move||ui.settings.get().providers.into_iter().filter(|p|p.enabled).flat_map(|p|{let id=p.id;let name=p.name;p.models.into_iter().map(move|m|{let value=model_value(&ModelRef{provider_id:id.clone(),model:m.id.clone()});view!{<option value=value>{format!("{} / {}",name,m.id)}</option>}})}).collect_view()}}
}

#[component]
fn Routes() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let primary = RwSignal::new(String::new());
    let stage = RwSignal::new(String::new());
    let role = RwSignal::new(String::new());
    let project_only = RwSignal::new(false);
    let fallback = RwSignal::new(String::new());
    let fallbacks = RwSignal::new(Vec::<ModelRef>::new());
    view! {<div class="view">
        <section class="panel"><div class="panel-top"><h2>{move||if ui.pro_mode.get(){"有效模型与继承"}else{"当前已设模型"}}</h2></div><div class="panel-body">
            <Show when=move||ui.pro_mode.get()><p class="muted">"角色配置优先，其次为阶段配置，最后使用全局默认。正式辩论的提出者、主反方与裁决者必须使用三个不同模型。"</p></Show>
            <For each=move||ui.settings.get().routes key=|r|(r.id.clone(),r.revision) children=move|route|{
                let selected=route.clone();view!{<button class="record-row" on:click=move |_|{primary.set(model_value(&selected.primary));stage.set(selected.stage.map(|s|serde_json::to_string(&s).unwrap()).unwrap_or_default());role.set(selected.role.clone().unwrap_or_default());project_only.set(selected.project_id.is_some());fallbacks.set(selected.fallbacks.clone());}>
                    <div><h3>{format!("{}{}{}",route.project_id.as_ref().map(|_|"当前项目 · ").unwrap_or(""),route.stage.map(|s|s.label()).unwrap_or("全局默认"),route.role.map(|r|format!(" / {r}")).unwrap_or_default())}</h3><p>{format!("{} · {} 个备用模型",route.primary.model,route.fallbacks.len())}</p></div><span class="small muted">"编辑"</span></button>}
            }/>
        </div></section>
        <form class="panel" on:submit=move|event|{event.prevent_default();spawn_local(async move{
        let result=async{
            let mut settings=ui.settings.get_untracked();let st=if stage.get_untracked().is_empty(){None}else{Some(serde_json::from_str::<Stage>(&stage.get_untracked()).map_err(|e|e.to_string())?)};
            let ro=if st.is_some()&&!role.get_untracked().is_empty(){Some(role.get_untracked())}else{None};
            let project_id=if project_only.get_untracked(){if ui.selected.get_untracked().is_empty(){return Err("请先打开项目".into());}Some(ui.selected.get_untracked())}else{None};
            let selected:ModelRef=serde_json::from_str(&primary.get_untracked()).map_err(|_|"请选择主模型".to_owned())?;
            let existing=settings.routes.iter().find(|r|r.project_id==project_id&&r.stage==st&&r.role==ro).cloned();
            let id=existing.as_ref().map(|r|r.id.clone()).unwrap_or_else(new_id);
            settings.routes.retain(|r|r.id!=id);settings.routes.push(ModelRoute{id,revision:settings.revision,project_id,stage:st,role:ro,primary:selected,fallbacks:fallbacks.get_untracked(),required_capabilities:BTreeSet::from(["text".into()]),system_prompt:existing.as_ref().map(|r|r.system_prompt.clone()).unwrap_or_default(),parameters:existing.map(|r|r.parameters).unwrap_or_default()});
            persist(ui,settings).await
        }.await;if let Err(e)=result{ui.error.set(e);}
    });}><div class="panel-top"><h2>{move||if ui.pro_mode.get(){"设置模型路由"}else{"选择默认模型"}}</h2></div><div class="panel-body">
        <div class="field"><label for="route-primary">"主模型"</label><select id="route-primary" required prop:value=move||primary.get() on:change=move|e|primary.set(event_target_value(&e))><ModelOptions/></select></div>
        <Show when=move||ui.pro_mode.get() fallback=move||view!{
            <details class="mt-12">
                <summary>"按阶段/角色细分与备用模型（可选）"</summary>
                <div class="form-grid mt-12"><div class="field"><label for="route-stage">"适用阶段"</label><select id="route-stage" prop:value=move||stage.get() on:change=move|e|stage.set(event_target_value(&e))><option value="">"全局默认"</option>{Stage::SIMULATION.into_iter().map(|stage|view!{<option value=serde_json::to_string(&stage).unwrap()>{stage.label()}</option>}).collect_view()}</select></div><div class="field"><label for="route-role">"阶段内角色"</label><select id="route-role" disabled=move||stage.get().is_empty() prop:value=move||role.get() on:change=move|e|role.set(event_target_value(&e))><option value="">"阶段默认"</option><option value="proposer">"提出者"</option><option value="lead_skeptic">"主反方"</option><option value="judge">"裁决者"</option><option value="reviewer">"独立审查"</option><option value="literature">"文献审查"</option><option value="theory">"理论审查"</option><option value="experiment">"实验审查"</option></select></div></div>
                <label class="check-field"><input type="checkbox" prop:checked=move||project_only.get() on:change=move|e|project_only.set(event_target_checked(&e))/>"只应用于当前项目"</label>
                <div class="field"><label for="route-fallback">"备用模型（按添加顺序尝试）"</label><div class="button-row"><select id="route-fallback" prop:value=move||fallback.get() on:change=move|e|fallback.set(event_target_value(&e))><ModelOptions/></select><button type="button" class="button" on:click=move |_|{if let Ok(model)=serde_json::from_str::<ModelRef>(&fallback.get_untracked()){fallbacks.update(|v|{if !v.contains(&model){v.push(model);}});}}>"添加备用"</button></div></div>
                {move||fallbacks.get().into_iter().enumerate().map(|(i,m)|view!{<div class="provider-row"><span>{format!("{}. {}",i+1,m.model)}</span><div class="button-row"><button class="text-link" type="button" disabled=i==0 on:click=move |_|fallbacks.update(|v|{if i>0&&i<v.len(){v.swap(i,i-1);}})>"上移"</button><button class="text-link" type="button" on:click=move |_|fallbacks.update(|v|{if i<v.len(){v.remove(i);}})>"移除"</button></div></div>}).collect_view()}
            </details>
        }>
            <div class="form-grid mt-12"><div class="field"><label for="route-stage">"适用阶段"</label><select id="route-stage" prop:value=move||stage.get() on:change=move|e|stage.set(event_target_value(&e))><option value="">"全局默认"</option>{Stage::SIMULATION.into_iter().map(|stage|view!{<option value=serde_json::to_string(&stage).unwrap()>{stage.label()}</option>}).collect_view()}</select></div><div class="field"><label for="route-role">"阶段内角色"</label><select id="route-role" disabled=move||stage.get().is_empty() prop:value=move||role.get() on:change=move|e|role.set(event_target_value(&e))><option value="">"阶段默认"</option><option value="proposer">"提出者"</option><option value="lead_skeptic">"主反方"</option><option value="judge">"裁决者"</option><option value="reviewer">"独立审查"</option><option value="literature">"文献审查"</option><option value="theory">"理论审查"</option><option value="experiment">"实验审查"</option></select></div></div>
            <label class="check-field"><input type="checkbox" prop:checked=move||project_only.get() on:change=move|e|project_only.set(event_target_checked(&e))/>"只应用于当前项目"</label>
            <div class="field"><label for="route-fallback">"备用模型（按添加顺序尝试）"</label><div class="button-row"><select id="route-fallback" prop:value=move||fallback.get() on:change=move|e|fallback.set(event_target_value(&e))><ModelOptions/></select><button type="button" class="button" on:click=move |_|{if let Ok(model)=serde_json::from_str::<ModelRef>(&fallback.get_untracked()){fallbacks.update(|v|{if !v.contains(&model){v.push(model);}});}}>"添加备用"</button></div></div>
            {move||fallbacks.get().into_iter().enumerate().map(|(i,m)|view!{<div class="provider-row"><span>{format!("{}. {}",i+1,m.model)}</span><div class="button-row"><button class="text-link" type="button" disabled=i==0 on:click=move |_|fallbacks.update(|v|{if i>0&&i<v.len(){v.swap(i,i-1);}})>"上移"</button><button class="text-link" type="button" on:click=move |_|fallbacks.update(|v|{if i<v.len(){v.remove(i);}})>"移除"</button></div></div>}).collect_view()}
        </Show>
        <button class="button primary mt-16">"保存模型设置"</button></div></form></div>}
}

#[component]
fn Services() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let initial_oxr_base = ui
        .settings
        .get_untracked()
        .services
        .into_iter()
        .find(|s| s.kind == "oxr")
        .map(|s| s.base_url)
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| "https://oxr.example.com/v1".to_owned());
    let kind = RwSignal::new("oxr".to_owned());
    let base = RwSignal::new(initial_oxr_base);
    let key = RwSignal::new(String::new());
    let email = RwSignal::new(String::new());
    let oxr_status = RwSignal::new(String::new());
    let oxr_testing = RwSignal::new(false);
    let visible_services = move || {
        ui.settings
            .get()
            .services
            .into_iter()
            .filter(|s| s.kind != "mineru")
            .collect::<Vec<_>>()
    };
    view! {<section class="panel"><div class="panel-top"><h2>"文献与解析服务"</h2><span class="tag ok">"OXR 自部署默认已接入"</span></div><div class="panel-body">
        <p class="small muted">"PDF 精确解析使用自部署 OXR（默认地址 https://oxr.example.com/v1，自动走系统代理并读取本机环境变量 local_API_KEY）；也支持在「文献与 PDF」页直接导入已有 Markdown 全文。"</p>
        <div class="mt-12"><For each=visible_services key=|s|s.id.clone() children=move|service|view!{<div class="provider-row"><div><h3>{service.name}</h3><p class="small muted">{service.base_url}</p></div><span class="tag neutral">{if service.enabled{"已配置"}else{"已停用"}}</span></div>}/></div>
        <form class="mt-12" on:submit=move|event|{event.prevent_default();spawn_local(async move{
            let result=async{
                let mut settings=ui.settings.get_untracked();
                let service_kind=kind.get_untracked();
                let id=settings.services.iter().find(|s|s.kind==service_kind).map(|s|s.id.clone()).unwrap_or_else(new_id);
                let mut reference=settings.services.iter().find(|s|s.id==id).and_then(|s|s.credential_ref.clone());
                if !key.get_untracked().is_empty(){
                    let r=format!("service-{id}");
                    let _:Value=api::rpc(Command::SaveSecret{reference:r.clone(),secret:key.get_untracked()}).await?;
                    reference=Some(r);
                }
                let mut options=settings.services.iter().find(|s|s.id==id).map(|s|s.options.clone()).unwrap_or_default();
                if service_kind=="unpaywall"{options.insert("email".into(),json!(email.get_untracked().trim()));}
                let display_name = match service_kind.as_str() {
                    "oxr" => "OXR 自部署解析",
                    "sciverse" => "SciVerse",
                    "crossref" => "Crossref",
                    "openalex" => "OpenAlex",
                    "semantic_scholar" => "Semantic Scholar",
                    "easyscholar" => "EasyScholar 期刊指标",
                    "unpaywall" => "Unpaywall 原文发现",
                    other => other,
                }
                .to_owned();
                settings.services.retain(|s|s.id!=id && s.kind!="mineru");
                settings.services.push(ServiceConfig{id,kind:service_kind,name:display_name,base_url:base.get_untracked(),credential_ref:reference,enabled:true,options});
                persist(ui,settings).await?;
                key.set(String::new());
                Ok::<_,String>(())
            }.await;
            if let Err(e)=result{ui.error.set(e);}
        });}>
            <div class="field"><label for="service-kind">"服务类型"</label><select id="service-kind" prop:value=move||kind.get() on:change=move|e|{
                let selected=event_target_value(&e);
                base.set(match selected.as_str(){
                    "oxr"=>"https://oxr.example.com/v1",
                    "crossref"=>"https://api.crossref.org",
                    "openalex"=>"https://api.openalex.org",
                    "semantic_scholar"=>"https://api.semanticscholar.org/graph/v1",
                    "unpaywall"=>"https://api.unpaywall.org/v2",
                    "easyscholar"=>"https://www.easyscholar.cc",
                    _=>""
                }.into());
                if let Some(existing)=ui.settings.get_untracked().services.into_iter().find(|s|s.kind==selected){
                    base.set(existing.base_url);
                    email.set(existing.options.get("email").and_then(Value::as_str).unwrap_or("").into());
                }else{
                    email.set(String::new());
                }
                key.set(String::new());
                oxr_status.set(String::new());
                kind.set(selected);
            }>
                <option value="oxr">"OXR 自部署 PDF 解析（默认）"</option>
                <option value="sciverse">"SciVerse"</option>
                <option value="crossref">"Crossref"</option>
                <option value="openalex">"OpenAlex"</option>
                <option value="semantic_scholar">"Semantic Scholar"</option>
                <option value="easyscholar">"EasyScholar 期刊指标"</option>
                <option value="unpaywall">"Unpaywall 原文发现"</option>
            </select></div>
            <Show when=move||kind.get()=="unpaywall"><div class="field"><label for="unpaywall-email">"Unpaywall 请求邮箱"</label><input id="unpaywall-email" type="email" required prop:value=move||email.get() on:input=move|e|email.set(event_target_value(&e))/></div></Show>
            <div class="field"><label for="service-base">"服务地址"</label><input id="service-base" type="url" required prop:value=move||base.get() on:input=move|e|base.set(event_target_value(&e))/></div>
            <div class="field"><label for="service-key">{move||if kind.get()=="oxr"{"API Key（留空自动读取本机环境变量 local_API_KEY）"}else{"API Key（按服务要求填写）"}}</label><input id="service-key" type="password" placeholder=move||if kind.get()=="oxr"{"留空即使用 local_API_KEY 环境变量"}else{"填写对应服务的密钥"} prop:value=move||key.get() on:input=move|e|key.set(event_target_value(&e))/></div>
            <div class="button-row mt-16">
                <button class="button primary" type="submit">"保存服务"</button>
                <Show when=move||kind.get()=="oxr">
                    <button class="button" type="button" disabled=move||oxr_testing.get() on:click=move|_|{
                        let url = base.get_untracked();
                        oxr_testing.set(true);
                        oxr_status.set("正在检查 OXR 健康状态…".into());
                        spawn_local(async move{
                            match api::rpc::<Value>(Command::TestOxrService{base_url:Some(url)}).await {
                                Ok(v) => {
                                    let h = &v["health"];
                                    let api_ok = if h["api"].as_bool().unwrap_or(false) {"✓"} else {"✗"};
                                    let layout_ok = if h["layout"].as_bool().unwrap_or(false) {"✓"} else {"✗"};
                                    let model_ok = if h["model_ready"].as_bool().unwrap_or(false) {"✓"} else {"✗"};
                                    let src = match v["token_source"].as_str() {
                                        Some("saved") => "已保存密钥",
                                        Some("env") => "本机 local_API_KEY",
                                        _ => "未知",
                                    };
                                    oxr_status.set(format!("OXR 就绪 · api {api_ok} · layout {layout_ok} · model {model_ok}（令牌：{src}）"));
                                }
                                Err(err) => oxr_status.set(format!("OXR 检查失败：{err}")),
                            }
                            oxr_testing.set(false);
                        });
                    }>{move||if oxr_testing.get(){"检测中…"}else{"测试 OXR 连通性"}}</button>
                </Show>
            </div>
            <Show when=move||!oxr_status.get().is_empty()>
                <p class="small muted mono mt-12">{move||oxr_status.get()}</p>
            </Show>
        </form>
    </div></section>}
}

#[component]
fn WorkspaceSettings() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let max_projects = RwSignal::new(ui.settings.get_untracked().max_active_projects.to_string());
    let max_models = RwSignal::new(ui.settings.get_untracked().max_model_requests.to_string());
    let max_jobs = RwSignal::new(ui.settings.get_untracked().max_remote_jobs.to_string());
    let theme = RwSignal::new(ui.settings.get_untracked().theme);
    let backup = RwSignal::new(
        ui.settings
            .get_untracked()
            .backup_directory
            .unwrap_or_default(),
    );
    let proxy_enabled = RwSignal::new(ui.settings.get_untracked().proxy.enabled);
    let proxy_host = RwSignal::new(ui.settings.get_untracked().proxy.host);
    let proxy_port = RwSignal::new(ui.settings.get_untracked().proxy.port.to_string());
    let proxy_result = RwSignal::new(String::new());
    view! {<div class="view">
        <div class="pro-mode-card">
            <div>
                <h3>"专业模式（完整科研流水线）"</h3>
                <p>"默认简洁版仅展示「总览 / 文献与 PDF / 选题思路 / 成果资料 / 设置」。开启专业模式后，立刻展开理论工作台、仿真中心、研究分支、策略归档、备份历史、Laya/Jev、SSH 计算目标与浏览器扩展；所有后端数据始终完整保留。"</p>
            </div>
            <label class="mp-switch" aria-label="切换专业模式">
                <input type="checkbox" prop:checked=move||ui.pro_mode.get() on:change=move|e|{
                    let next=event_target_checked(&e);
                    ui.set_pro_mode(next);
                    ui.notice.set(if next{"已开启专业模式，全部进阶功能已显示".into()}else{"已切回简洁版，界面保持清爽聚焦".into()});
                }/>
                <span class="mp-switch-track"></span>
            </label>
        </div>
        <form class="panel" on:submit=move|event|{event.prevent_default();spawn_local(async move{let result=async{
        let mut settings=ui.settings.get_untracked();settings.max_active_projects=max_projects.get_untracked().parse().map_err(|_|"项目并发必须为正整数".to_owned())?;settings.max_model_requests=max_models.get_untracked().parse().map_err(|_|"模型并发必须为正整数".to_owned())?;settings.max_remote_jobs=max_jobs.get_untracked().parse().map_err(|_|"作业并发必须为正整数".to_owned())?;settings.theme=theme.get_untracked();settings.backup_directory=if backup.get_untracked().is_empty(){None}else{Some(backup.get_untracked())};settings.proxy=ProxyConfig{enabled:proxy_enabled.get_untracked(),host:proxy_host.get_untracked(),port:proxy_port.get_untracked().trim().parse().map_err(|_|"代理端口必须是 1—65535 的整数".to_owned())?};persist(ui,settings).await
    }.await;if let Err(e)=result{ui.error.set(e);}});}>
        <div class="panel-top"><h2>"显示与网络偏好"</h2><Icon name="settings"/></div><div class="panel-body">
        <div class="field"><label for="theme-choice">"显示主题"</label><select id="theme-choice" prop:value=move||theme.get() on:change=move|e|theme.set(event_target_value(&e))><option value="light">"浅色"</option><option value="dark">"深色"</option><option value="system">"跟随系统"</option></select></div>
        <section class="mt-16"><h3>"网络代理"</h3><p class="small muted">"模型与联网文献请求经此 HTTP 代理（例如本机 Clash 的 127.0.0.1:7890）。保存后即时生效。"</p><div class="form-grid mt-12"><div class="field"><label for="proxy-enabled"><input id="proxy-enabled" type="checkbox" prop:checked=move||proxy_enabled.get() on:change=move|e|proxy_enabled.set(event_target_checked(&e))/>"启用代理"</label></div><div class="field"><label for="proxy-host">"代理主机"</label><input id="proxy-host" prop:value=move||proxy_host.get() on:input=move|e|proxy_host.set(event_target_value(&e)) placeholder="127.0.0.1"/></div><div class="field"><label for="proxy-port">"端口"</label><input id="proxy-port" type="number" min="1" max="65535" prop:value=move||proxy_port.get() on:input=move|e|proxy_port.set(event_target_value(&e)) placeholder="7890"/></div><div class="field"><span class="button-row"><button class="button" type="button" disabled=move||!proxy_enabled.get() on:click=move|_|{let host=proxy_host.get_untracked();let port=proxy_port.get_untracked();let port_value:u16=match port.trim().parse(){Ok(value)=>value,Err(_)=>{proxy_result.set("端口必须是 1—65535 的整数".into());return;}};proxy_result.set("正在测试代理…".into());spawn_local(async move{match api::rpc::<Value>(Command::ProxyTest{host,port:port_value}).await{Ok(value)=>{let text=format!("代理可用 · HTTP {} · {} ms",value["status"],value["elapsed_ms"]);proxy_result.set(text);},Err(error)=>proxy_result.set(format!("代理不可用：{error}")),}});}>"测试代理"</button></span><span class="small muted mono">{move||proxy_result.get()}</span></div></div></section>
        <Show when=move||ui.pro_mode.get() fallback=move||view!{
            <details class="mt-16">
                <summary>"高级并发与备份目录"</summary>
                <div class="form-grid mt-12"><div class="field"><label for="max-projects">"同时运行的项目"</label><input id="max-projects" type="number" min="1" required prop:value=move||max_projects.get() on:input=move|e|max_projects.set(event_target_value(&e))/></div><div class="field"><label for="max-models">"同时调用的模型"</label><input id="max-models" type="number" min="1" required prop:value=move||max_models.get() on:input=move|e|max_models.set(event_target_value(&e))/></div><div class="field"><label for="max-jobs">"同时运行的远程作业"</label><input id="max-jobs" type="number" min="1" required prop:value=move||max_jobs.get() on:input=move|e|max_jobs.set(event_target_value(&e))/></div><div class="field"><label for="backup-directory">"备份目录"</label><input id="backup-directory" prop:value=move||backup.get() on:input=move|e|backup.set(event_target_value(&e)) placeholder="留空使用默认本地备份目录"/></div></div>
            </details>
        }>
            <div class="form-grid mt-16"><div class="field"><label for="max-projects">"同时运行的项目"</label><input id="max-projects" type="number" min="1" required prop:value=move||max_projects.get() on:input=move|e|max_projects.set(event_target_value(&e))/></div><div class="field"><label for="max-models">"同时调用的模型"</label><input id="max-models" type="number" min="1" required prop:value=move||max_models.get() on:input=move|e|max_models.set(event_target_value(&e))/></div><div class="field"><label for="max-jobs">"同时运行的远程作业"</label><input id="max-jobs" type="number" min="1" required prop:value=move||max_jobs.get() on:input=move|e|max_jobs.set(event_target_value(&e))/></div><div class="field"><label for="backup-directory">"备份目录"</label><input id="backup-directory" prop:value=move||backup.get() on:input=move|e|backup.set(event_target_value(&e)) placeholder="留空使用默认本地备份目录"/></div></div>
        </Show>
        <p class="small muted mt-16">{move||ui.workspace.get().map(|w|format!("研究数据目录：{}",w.data_directory)).unwrap_or_default()}</p><button class="button primary mt-16">"保存偏好设置"</button></div></form></div>}
}
