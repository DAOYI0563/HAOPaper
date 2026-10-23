use crate::{api, app::Ui, settings::persist};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local};
use serde_json::Value;

#[component]
pub fn ComputeSettings() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let edit = RwSignal::new(None::<String>);
    let name = RwSignal::new(String::new());
    let host = RwSignal::new(String::new());
    let user = RwSignal::new(String::new());
    let port = RwSignal::new("22".to_owned());
    let root = RwSignal::new(String::new());
    let auth = RwSignal::new("key".to_owned());
    let secret = RwSignal::new(String::new());
    let backend = RwSignal::new("direct".to_owned());
    let jobs = RwSignal::new("2".to_owned());
    let cpus = RwSignal::new("2".to_owned());
    let memory = RwSignal::new("4096".to_owned());
    let language = RwSignal::new(ui.settings.get_untracked().default_language);
    let python = RwSignal::new(String::new());
    let uv = RwSignal::new(String::new());
    let matlab = RwSignal::new(String::new());
    let toolboxes = RwSignal::new(String::new());
    let result = RwSignal::new(String::new());
    let observed = RwSignal::new(None::<(String, String)>);
    let busy = RwSignal::new(false);
    view! {<div class="view"><section class="panel"><div class="panel-top"><h2>"固定 Linux 计算目标"</h2></div><div class="panel-body"><p class="muted">"按目标分别配置 Python 或 MATLAB，独立准备项目环境，并保留已经运行的环境版本。"</p>
    <For each=move||ui.settings.get().compute_targets key=move |t|(t.id.clone(),ui.settings.get().revision) children=move|target|{
        let editing=target.clone();let test_id=target.id.clone();let probe_id=target.id.clone();
        view!{<div class="provider-row"><div><h3>{target.name}</h3><p class="small muted">{format!("{}@{}:{} · {}",target.user,target.host,target.port,target.backend)}</p><p class="small mono muted">{target.work_directory}</p><span class="tag neutral">{if target.known_host_key.is_some(){"已绑定主机公钥"}else{"主机身份待核对"}}</span></div><div class="button-row">
            <button class="button" on:click=move |_|{edit.set(Some(editing.id.clone()));name.set(editing.name.clone());host.set(editing.host.clone());user.set(editing.user.clone());port.set(editing.port.to_string());root.set(editing.work_directory.clone());auth.set(editing.auth_method.clone());backend.set(editing.backend.clone());jobs.set(editing.max_jobs.to_string());cpus.set(editing.cpus_per_job.to_string());memory.set(editing.memory_mb.to_string());secret.set(String::new());let p=editing.runtime_profiles.iter().find(|r|r.language=="python");python.set(p.map(|p|p.executable.clone()).unwrap_or_default());uv.set(p.and_then(|p|p.uv_executable.clone()).unwrap_or_default());let m=editing.runtime_profiles.iter().find(|r|r.language=="matlab");matlab.set(m.map(|m|m.executable.clone()).unwrap_or_default());toolboxes.set(m.map(|m|m.required_toolboxes.join("\n")).unwrap_or_default());}>"编辑环境"</button>
            <button class="button" on:click=move |_|{let id=test_id.clone();result.set("正在检测目标、运行时和资源…".into());spawn_local(async move{match api::rpc::<ComputeHealth>(Command::TestCompute{target_id:id}).await{Ok(h)=>{let configured=h.runtime_profiles.iter().map(|p|{let state=if p.ready{format!("就绪：{}{}",p.version.as_deref().unwrap_or("版本未知"),p.uv_version.as_deref().map(|v|format!(" · {v}")).unwrap_or_default())}else{format!("未就绪：{}",p.reason.as_deref().unwrap_or("尚未验证"))};format!("{} · {} · {}",p.language,p.executable,state)}).collect::<Vec<_>>().join("\n");let configured=if configured.is_empty(){"未配置".to_owned()}else{configured};let path=h.runtimes.iter().map(|(name,path)|format!("{name}={path}")).collect::<Vec<_>>().join(" · ");let path=if path.is_empty(){"无".to_owned()}else{path};result.set(format!("{} {} · {} · {} CPU · 可用内存 {} MB\n配置运行时：\n{}\nPATH：{}\nGPU：\n{}",h.os,h.architecture,h.account,h.cpu_count,h.memory_available_mb.map(|v|v.to_string()).unwrap_or_else(||"未知".into()),configured,path,h.gpu_status));},Err(e)=>result.set(e)}});}>"检测连接与运行时"</button>
            <button class="button quiet" on:click=move |_|{let id=probe_id.clone();spawn_local(async move{match api::rpc::<Value>(Command::ProbeHostKey{target_id:id.clone()}).await{Ok(value)=>{if let Some(key)=value["public_key"].as_str(){observed.set(Some((id,key.into())));}},Err(e)=>ui.error.set(e)}});}>"探测主机公钥"</button>
        </div></div>}
    }/>
    <Show when=move||!result.get().is_empty()><div class="alert preserve-lines" role="status">{move||result.get()}</div></Show>
    <Show when=move||observed.get().is_some()><div class="alert"><div><p>"请与服务器管理方提供的公钥核对，确认后绑定此主机身份。"</p><pre class="document-content small">{move||observed.get().map(|(_,key)|key).unwrap_or_default()}</pre><button class="button" on:click=move |_|{if let Some((id,key))=observed.get_untracked(){spawn_local(async move{let mut settings=ui.settings.get_untracked();if let Some(target)=settings.compute_targets.iter_mut().find(|t|t.id==id){target.known_host_key=Some(key);}match persist(ui,settings).await{Ok(_)=>observed.set(None),Err(e)=>ui.error.set(e)}});}}>"已核对，绑定公钥"</button></div></div></Show>
    </div></section>
    <form class="panel" on:submit=move|event|{event.prevent_default();if busy.get_untracked(){return;}busy.set(true);spawn_local(async move{
        let result=async{let mut settings=ui.settings.get_untracked();let id=edit.get_untracked().unwrap_or_else(new_id);let old=settings.compute_targets.iter().find(|t|t.id==id).cloned();let mut credential=old.as_ref().and_then(|t|t.credential_ref.clone());
            if !secret.get_untracked().is_empty(){let reference=format!("compute-{id}");let _:Value=api::rpc(Command::SaveSecret{reference:reference.clone(),secret:secret.get_untracked()}).await?;credential=Some(reference);}if credential.is_none(){return Err("请填写认证凭据".to_owned());}
            let mut profiles=vec![];for (lang,exe) in [("python",python.get_untracked()),("matlab",matlab.get_untracked())]{if exe.trim().is_empty(){continue;}let previous=old.as_ref().and_then(|t|t.runtime_profiles.iter().find(|r|r.language==lang));profiles.push(RuntimeProfile{id:previous.map(|r|r.id.clone()).unwrap_or_else(new_id),language:lang.into(),executable:exe,uv_executable:if lang=="python"{Some(uv.get_untracked())}else{None},environment_directory:None,revision:previous.map(|r|r.revision+1).unwrap_or(1),version:None,uv_version:None,checked_at:None,ready:false,required_toolboxes:if lang=="matlab"{toolboxes.get_untracked().lines().map(str::trim).filter(|s|!s.is_empty()).map(Into::into).collect()}else{vec![]},reason:Some("执行前核对目标运行环境".into())});}
            let hostname=host.get_untracked();let username=user.get_untracked();let port_value=port.get_untracked().parse::<u16>().map_err(|_|"SSH 端口无效".to_owned())?;
            let known=old.as_ref().filter(|t|t.host==hostname&&t.port==port_value).and_then(|t|t.known_host_key.clone());
            let target=ComputeTarget{id:id.clone(),name:name.get_untracked(),host:hostname,port:port_value,user:username,auth_method:auth.get_untracked(),credential_ref:credential,known_host_key:known,work_directory:root.get_untracked(),backend:backend.get_untracked(),jump_target:old.as_ref().and_then(|t|t.jump_target.clone()),max_jobs:jobs.get_untracked().parse().map_err(|_|"作业并发无效".to_owned())?,cpus_per_job:cpus.get_untracked().parse().map_err(|_|"CPU 数无效".to_owned())?,memory_mb:memory.get_untracked().parse().map_err(|_|"内存配置无效".to_owned())?,gpu_devices:old.map(|t|t.gpu_devices).unwrap_or_default(),runtime_profiles:profiles};
            settings.compute_targets.retain(|t|t.id!=id);settings.compute_targets.push(target);settings.default_compute_target=Some(id.clone());settings.default_language=language.get_untracked();persist(ui,settings).await?;edit.set(Some(id));secret.set(String::new());Ok::<_,String>(())
        }.await;if let Err(e)=result{ui.error.set(e);}busy.set(false);
    });}><div class="panel-top"><h2>{move||if edit.get().is_some(){"编辑计算目标与环境"}else{"添加计算目标"}}</h2><button class="button quiet" type="button" on:click=move |_|{edit.set(None);name.set(String::new());host.set(String::new());user.set(String::new());secret.set(String::new());}>"新增目标"</button></div><div class="panel-body">
        <div class="form-grid"><div class="field"><label for="compute-name">"显示名称"</label><input id="compute-name" required prop:value=move||name.get() on:input=move|e|name.set(event_target_value(&e))/></div><div class="field"><label for="compute-host">"主机地址"</label><input id="compute-host" required prop:value=move||host.get() on:input=move|e|host.set(event_target_value(&e))/></div><div class="field"><label for="compute-port">"SSH 端口"</label><input id="compute-port" type="number" min="1" max="65535" prop:value=move||port.get() on:input=move|e|port.set(event_target_value(&e))/></div><div class="field"><label for="compute-user">"远程用户"</label><input id="compute-user" required prop:value=move||user.get() on:input=move|e|user.set(event_target_value(&e))/></div></div>
        <div class="field"><label for="compute-root">"HAOPaper 专属远程绝对目录"</label><input id="compute-root" required prop:value=move||root.get() on:input=move|e|root.set(event_target_value(&e)) placeholder="/home/用户名/projects/haopaper"/></div>
        <div class="form-grid"><div class="field"><label for="compute-auth">"认证方式"</label><select id="compute-auth" prop:value=move||auth.get() on:change=move|e|auth.set(event_target_value(&e))><option value="key">"SSH 私钥"</option><option value="password">"密码"</option></select></div><div class="field"><label for="compute-backend">"作业后端"</label><select id="compute-backend" prop:value=move||backend.get() on:change=move|e|backend.set(event_target_value(&e))><option value="direct">"独立 JobRunner"</option><option value="slurm">"Slurm"</option></select></div></div>
        <div class="field"><label for="compute-secret">"新凭据（留空保留已保存凭据）"</label><textarea id="compute-secret" rows="3" prop:value=move||secret.get() on:input=move|e|secret.set(event_target_value(&e))/></div>
        <div class="form-grid"><div class="field"><label for="python-path">"Linux Python 路径或版本"</label><input id="python-path" prop:value=move||python.get() on:input=move|e|python.set(event_target_value(&e)) placeholder="/usr/bin/python3"/></div><div class="field"><label for="uv-path">"Linux uv 路径"</label><input id="uv-path" prop:value=move||uv.get() on:input=move|e|uv.set(event_target_value(&e)) placeholder="/home/用户名/.local/bin/uv"/></div><div class="field"><label for="matlab-path">"Linux MATLAB 路径（可选）"</label><input id="matlab-path" prop:value=move||matlab.get() on:input=move|e|matlab.set(event_target_value(&e))/></div><div class="field"><label for="simulation-language">"默认仿真语言"</label><select id="simulation-language" prop:value=move||language.get() on:change=move|e|language.set(event_target_value(&e))><option value="python">"Python"</option><option value="matlab">"MATLAB"</option></select></div></div>
        <div class="field"><label for="toolboxes">"MATLAB 工具箱（每行一个）"</label><textarea id="toolboxes" rows="2" prop:value=move||toolboxes.get() on:input=move|e|toolboxes.set(event_target_value(&e))/></div>
        <div class="form-grid"><div class="field"><label for="target-jobs">"目标并发作业数"</label><input id="target-jobs" type="number" min="1" prop:value=move||jobs.get() on:input=move|e|jobs.set(event_target_value(&e))/></div><div class="field"><label for="job-cpus">"每作业 CPU 数"</label><input id="job-cpus" type="number" min="1" prop:value=move||cpus.get() on:input=move|e|cpus.set(event_target_value(&e))/></div><div class="field"><label for="job-memory">"每作业内存（MB）"</label><input id="job-memory" type="number" min="1" prop:value=move||memory.get() on:input=move|e|memory.set(event_target_value(&e))/></div></div>
        <button class="button primary mt-16" disabled=move||busy.get()>"保存为默认计算目标"</button>
    </div></form></div>}
}
