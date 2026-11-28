use crate::{
    api,
    app::{RecordsView, Ui},
};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local};
use serde_json::{Value, json};

#[component]
pub fn BackupsView() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let jobs = RwSignal::new(Vec::<BackupJob>::new());
    let recovery = RwSignal::new(None::<RecoveryState>);
    let busy = RwSignal::new(false);
    let handoff = RwSignal::new(false);
    let source_stopped = RwSignal::new(false);
    Effect::new(move |_| {
        let project_id = ui.selected.get();
        let _ = ui.workspace.get().map(|w| w.last_event);
        if project_id.is_empty() {
            return;
        }
        spawn_local(async move {
            let response = api::rpc::<Vec<BackupJob>>(Command::Backups {
                project_id: project_id.clone(),
            })
            .await;
            if ui.selected.get_untracked() != project_id {
                return;
            }
            if let Ok(value) = response {
                let _ = jobs.try_set(value);
            }
            if let Ok(value) =
                api::rpc::<Option<RecoveryState>>(Command::RecoveryState { project_id }).await
            {
                let _ = recovery.try_set(value);
            }
        });
    });
    view! {<div class="view"><crate::recovery_preflight::RecoveryPreflightPanel/><section class="panel"><div class="panel-top"><h2>"恢复点与迁移"</h2><button class="button" disabled=move||busy.get() on:click=move |_|{
        busy.set(true);spawn_local(async move{let result=async{let path:Option<String>=api::invoke("pick_backup_path",&json!({"mode":"restore"})).await?;if let Some(path)=path{let value:Value=api::rpc(Command::RestoreProject{path}).await?;if let Some(id)=value["project"]["id"].as_str(){ui.select(id.into());}ui.notice.set("项目资料已恢复，请完成凭据、执行环境与调度权核对后接续研究。".into());}Ok::<(),String>(())}.await;if let Err(e)=result{ui.error.set(e);}let _=busy.try_set(false);});}>"从迁移包恢复"</button></div>
        <div class="panel-body"><p class="muted">"恢复点保留研究状态、历史和已有材料。迁移包包含所选恢复点需要的全部文件；服务凭据在目标电脑重新绑定。"</p>
        <Show when=move||!ui.selected.get().is_empty()><div class="button-row mt-16"><button class="button primary" disabled=move||busy.get() on:click=move |_|{
            let project_id=ui.selected.get_untracked();spawn_local(async move{match api::rpc::<BackupJob>(Command::BackupProject{project_id,destination:None,handoff:false}).await{Ok(_)=>{ui.notice.set("已加入后台备份队列".into());ui.refresh();},Err(e)=>ui.error.set(e)}});
        }>"立即备份"</button><button class="button" on:click=move |_|ui.navigate("settings")>"修改备份目录"</button></div>
        <details class="mt-16"><summary>"迁移到另一台电脑"</summary><p class="small muted mt-16">"先暂停研究并等待当前请求保存。移交后原机保留资料，停止新增调度；在目标电脑导入迁移包并核对已有作业。"</p><label class="small"><input type="checkbox" prop:checked=move||handoff.get() on:change=move|e|handoff.set(event_target_checked(&e))/>"交出本机调度权并创建迁移恢复点"</label><div class="mt-16"><button class="button" disabled=move||!handoff.get()||busy.get() on:click=move |_|{
            let project_id=ui.selected.get_untracked();spawn_local(async move{match api::rpc::<BackupJob>(Command::BackupProject{project_id,destination:None,handoff:true}).await{Ok(_)=>{ui.notice.set("已移交调度权，等待恢复点完成后导出迁移包。".into());ui.refresh();},Err(e)=>ui.error.set(e)}});
        }>"创建迁移恢复点"</button></div></details></Show>
        <Show when=move||busy.get()><p role="status" class="muted mt-16">"正在处理迁移资料，请保留当前窗口…"</p></Show>
        <Show when=move||recovery.get().is_some_and(|r|r.pending)><div class="alert mt-16"><div><strong>"资料已恢复 · 等待接续核对"</strong><p class="small">{move||recovery.get().map(|r|format!("恢复时间：{}。原有任务和用量已保留。{}",r.imported_at,r.gaps.join("；"))).unwrap_or_default()}</p><div class="button-row mt-16"><button class="button" on:click=move |_|{let project_id=ui.selected.get_untracked();spawn_local(async move{match api::rpc::<Settings>(Command::ImportRecoverySettings{project_id}).await{Ok(settings)=>{ui.settings.set(settings);ui.notice.set("连接与路由已导入，请在模型与服务页面重新绑定凭据。".into());},Err(e)=>ui.error.set(e)}});}>"导入连接与路由"</button><button class="button" on:click=move |_|ui.navigate("settings")>"检查服务与计算配置"</button></div><p class="small mt-16"><label><input type="checkbox" prop:checked=move||source_stopped.get() on:change=move|e|source_stopped.set(event_target_checked(&e))/>"原实例已停止此项目的调度"</label></p><button class="button primary mt-16" disabled=move||busy.get()||(!source_stopped.get()&&!recovery.get().is_some_and(|r|r.handoff)) on:click=move |_|{busy.set(true);let project_id=ui.selected.get_untracked();let stopped=source_stopped.get_untracked();spawn_local(async move{match api::rpc::<RecoveryState>(Command::ActivateRecovery{project_id,source_stopped:stopped}).await{Ok(state)=>{let _=recovery.try_set(Some(state));ui.notice.set("接续核对完成。原来暂停的项目保持暂停，在途任务按原标识核对。".into());ui.refresh();},Err(e)=>ui.error.set(e)}let _=busy.try_set(false);});}>"核对并接续控制"</button></div></div></Show>
        </div></section>
        <Show when=move||!ui.selected.get().is_empty()><section class="panel"><div class="panel-top"><h2>"备份任务"</h2><span class="muted small">{move||format!("{} 个恢复点或任务",jobs.get().len())}</span></div><div class="panel-body">
        <Show when=move||jobs.get().is_empty()><p class="empty-note">"尚无备份。完成阶段后会自动保存恢复点，也可以立即备份。"</p></Show>
        <For each=move||jobs.get() key=|job|(job.id.clone(),job.state.clone(),job.copied_bytes,job.error.clone()) children=move|job|{
            let state=match job.state.as_str(){"queued"=>"等待备份","running"=>"正在备份","completed"=>"资料齐全","incomplete"=>"含待补齐资料","waiting"=>"等待目标恢复","cancelled"=>"已取消",_=>"待检查"};
            let can_export=["completed","incomplete"].contains(&job.state.as_str());let can_cancel=["queued","running","waiting"].contains(&job.state.as_str());let can_retry=["waiting","cancelled","incomplete"].contains(&job.state.as_str());
            let action_id=StoredValue::new(job.id.clone());
            view!{<article class="provider-row"><div><h3>{job.stage.map(|s|s.label().to_owned()).unwrap_or_else(||"项目快照".into())}<span class="tag neutral">{state}</span></h3><p class="small muted">{format!("{} · {:.1} / {:.1} MB",job.snapshot_at.unwrap_or(job.created_at),job.copied_bytes as f64/1048576.0,job.total_bytes as f64/1048576.0)}</p><p class="small mono muted">{job.directory.or(job.destination).unwrap_or_else(||"使用工作区备份目录".into())}</p><p class="small preserve-lines">{job.gaps.join("\n")}</p><p class="small">{job.error.unwrap_or_default()}</p></div><div class="button-row">
                <Show when=move||can_export><button class="button" disabled=move||busy.get() on:click=move |_|{let id=action_id.get_value();busy.set(true);spawn_local(async move{let result=async{let path:Option<String>=api::invoke("pick_backup_path",&json!({"mode":"export"})).await?;if let Some(destination)=path{let _:Value=api::rpc(Command::ExportBackup{backup_id:id,destination}).await?;ui.notice.set("迁移包已导出，包含恢复点依赖的全部现有材料。".into());}Ok::<(),String>(())}.await;if let Err(e)=result{ui.error.set(e);}let _=busy.try_set(false);});}>"导出迁移包"</button></Show>
                <Show when=move||can_cancel><button class="button quiet" on:click=move |_|control(ui,action_id.get_value(),"cancel")>"取消"</button></Show>
                <Show when=move||can_retry><button class="button" on:click=move |_|control(ui,action_id.get_value(),"retry")>"重试"</button></Show>
            </div></article>}
        }/></div></section><RecordsView kinds=vec![("research_revision","研究修订"),("stage_gate","阶段检查"),("model_trace","模型调用")]/></Show>
    </div>}
}

fn control(ui: Ui, id: String, action: &'static str) {
    spawn_local(async move {
        match api::rpc::<BackupJob>(Command::ControlBackup {
            backup_id: id,
            action: action.into(),
        })
        .await
        {
            Ok(_) => ui.refresh(),
            Err(e) => ui.error.set(e),
        }
    });
}
