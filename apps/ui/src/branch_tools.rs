use crate::{api, app::Ui};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local_scoped_with_cancellation as spawn_local};
use serde_json::Value;

#[component]
pub fn BranchWorkbench() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let branch = RwSignal::new(String::new());
    let stage = RwSignal::new(10usize);
    let idea = RwSignal::new(String::new());
    let revision_limit = RwSignal::new("2".to_owned());
    let shard_limit = RwSignal::new("12".to_owned());
    let feedback = RwSignal::new(String::new());
    let inherited = RwSignal::new(Vec::<ObjectRef>::new());
    let records = RwSignal::new(Vec::<Record>::new());
    let candidate = RwSignal::new(String::new());
    let trunk = RwSignal::new(String::new());
    let metric = RwSignal::new(String::new());
    let margin = RwSignal::new("0".to_owned());
    let busy = RwSignal::new(false);
    let loading = RwSignal::new(false);
    let load = move |_| {
        let project_id = ui.selected.get_untracked();
        loading.set(true);
        spawn_local(async move {
            let result = async {
                let mut all = Vec::new();
                let mut offset = 0;
                loop {
                    let page: Page<Record> = api::rpc(Command::Records {
                        project_id: project_id.clone(),
                        kind: None,
                        query: String::new(),
                        offset,
                        limit: 100,
                    })
                    .await?;
                    let total = page.total;
                    let count = page.items.len();
                    all.extend(page.items);
                    if all.len() as u64 >= total {
                        break;
                    }
                    if count == 0 {
                        return Err("材料读取不完整，请重试".to_owned());
                    }
                    offset += count as u32;
                }
                Ok::<_, String>(all)
            }
            .await;
            if ui.selected.get_untracked() == project_id {
                match result {
                    Ok(all) => records.set(all),
                    Err(e) => ui.error.set(e),
                }
            }
            let _ = loading.try_set(false);
        });
    };
    let reason = RwSignal::new(String::new());
    let create_pilot = move |_| {
        let selected = idea.get_untracked();
        let Some(record) = records
            .get_untracked()
            .into_iter()
            .find(|r| format!("{}:{}", r.id, r.revision) == selected)
        else {
            ui.error.set("请先读取材料并选择一个候选".into());
            return;
        };
        let command = Command::CreateCandidatePilot {
            project_id: ui.selected.get_untracked(),
            candidate_ref: ObjectRef {
                id: record.id,
                revision: record.revision,
            },
            max_revision_rounds: revision_limit.get_untracked().parse().unwrap_or(2),
            max_experiment_shards: shard_limit.get_untracked().parse().unwrap_or(12),
        };
        busy.set(true);
        spawn_local(async move {
            match api::rpc::<ResearchBranch>(command).await {
                Ok(created) => {
                    branch.set(created.id);
                    stage.set(10);
                    inherited.set(Vec::new());
                    candidate.set(String::new());
                    feedback.set(String::new());
                    ui.notice
                        .set("已创建候选试验分支；核对继承材料后再启动。".into());
                    ui.refresh();
                }
                Err(error) => ui.error.set(error),
            }
            let _ = busy.try_set(false);
        });
    };
    let check_novelty = move |_| {
        let selected = idea.get_untracked();
        let Some(record) = records
            .get_untracked()
            .into_iter()
            .find(|r| format!("{}:{}", r.id, r.revision) == selected)
        else {
            ui.error.set("请先读取材料并选择一个候选".into());
            return;
        };
        let command = Command::CheckCandidateNovelty {
            project_id: ui.selected.get_untracked(),
            candidate_ref: ObjectRef {
                id: record.id,
                revision: record.revision,
            },
        };
        busy.set(true);
        spawn_local(async move {
            match api::rpc::<CommandReceipt>(command).await {
                Ok(receipt) => {
                    ui.notice.set(receipt.message);
                    ui.refresh();
                }
                Err(error) => ui.error.set(error),
            }
            let _ = busy.try_set(false);
        });
    };
    let recheck = move |_| {
        let command = Command::RecheckBranch {
            project_id: ui.selected.get_untracked(),
            branch_id: branch.get_untracked(),
            stage: Stage::SIMULATION[stage.get_untracked()],
            reason: reason.get_untracked(),
        };
        busy.set(true);
        spawn_local(async move {
            match api::rpc::<Value>(command).await {
                Ok(_) => {
                    ui.notice
                        .set("分支重审任务已排队，暂停状态下请点击继续研究。".into());
                    ui.refresh();
                }
                Err(e) => ui.error.set(e),
            }
            let _ = busy.try_set(false);
        });
    };
    let start = move |_| {
        let project_id = ui.selected.get_untracked();
        let branch_id = branch.get_untracked();
        if branch_id.is_empty() {
            ui.error.set("请选择要运行的分支".into());
            return;
        }
        busy.set(true);
        spawn_local(async move {
            match api::rpc::<Value>(Command::StartBranch {
                project_id,
                branch_id,
                stage: Stage::SIMULATION[stage.get_untracked()],
                evidence_refs: inherited.get_untracked(),
            })
            .await
            {
                Ok(_) => {
                    ui.notice
                        .set("已冻结分支输入并启动该分支；可从顶部暂停研究。".into());
                    ui.refresh();
                }
                Err(e) => ui.error.set(e),
            }
            let _ = busy.try_set(false);
        });
    };
    let bind = move |_| {
        let all = records.get_untracked();
        let Some(test) = all.iter().find(|r| r.id == candidate.get_untracked()) else {
            ui.error.set("请选择本分支的真实结果".into());
            return;
        };
        let Some(base) = all.iter().find(|r| r.id == trunk.get_untracked()) else {
            ui.error.set("请选择主线的真实结果".into());
            return;
        };
        let Ok(merge_margin) = margin.get_untracked().parse::<f64>() else {
            ui.error.set("改善阈值必须为非负数".into());
            return;
        };
        let command = Command::BindBranchEvaluation {
            project_id: ui.selected.get_untracked(),
            branch_id: branch.get_untracked(),
            metric: metric.get_untracked(),
            held_out_ref: ObjectRef {
                id: test.id.clone(),
                revision: test.revision,
            },
            trunk_ref: ObjectRef {
                id: base.id.clone(),
                revision: base.revision,
            },
            merge_margin,
        };
        busy.set(true);
        spawn_local(async move {
            match api::rpc::<ResearchBranch>(command).await {
                Ok(_) => {
                    ui.notice
                        .set("已校验真实运行、指标方向与实验条件，并锁定本次评测。".into());
                    ui.refresh();
                }
                Err(e) => ui.error.set(e),
            }
            let _ = busy.try_set(false);
        });
    };
    let compare_pilot = move |_| {
        let all = records.get_untracked();
        let Some(test) = all.iter().find(|r| r.id == candidate.get_untracked()) else {
            ui.error.set("请选择本分支的探索结果".into());
            return;
        };
        let Some(base) = all.iter().find(|r| r.id == trunk.get_untracked()) else {
            ui.error.set("请选择父分支的探索对照".into());
            return;
        };
        let Ok(minimum_difference) = margin.get_untracked().parse::<f64>() else {
            ui.error.set("最小差异必须为非负数".into());
            return;
        };
        let command = Command::CompareCandidatePilot {
            project_id: ui.selected.get_untracked(),
            branch_id: branch.get_untracked(),
            metric: metric.get_untracked(),
            candidate_result: ObjectRef {
                id: test.id.clone(),
                revision: test.revision,
            },
            baseline_result: ObjectRef {
                id: base.id.clone(),
                revision: base.revision,
            },
            minimum_difference,
        };
        busy.set(true);
        spawn_local(async move {
            match api::rpc::<Record>(command).await {
                Ok(record) => {
                    feedback.set(format!("{}:{}", record.id, record.revision));
                    records.update(|items| items.push(record));
                    ui.notice.set("已保存探索性比较；指标仍需独立复核。".into());
                    ui.refresh();
                }
                Err(error) => ui.error.set(error),
            }
            let _ = busy.try_set(false);
        });
    };
    let evolve = move |_| {
        let selected = feedback.get_untracked();
        let Some(record) = records
            .get_untracked()
            .into_iter()
            .find(|r| format!("{}:{}", r.id, r.revision) == selected)
        else {
            ui.error.set("请选择一条本分支的探索反馈".into());
            return;
        };
        let command = Command::EvolveCandidatePilot {
            project_id: ui.selected.get_untracked(),
            branch_id: branch.get_untracked(),
            feedback_ref: ObjectRef {
                id: record.id,
                revision: record.revision,
            },
        };
        busy.set(true);
        spawn_local(async move {
            match api::rpc::<CommandReceipt>(command).await {
                Ok(receipt) => {
                    ui.notice.set(receipt.message);
                    ui.refresh();
                }
                Err(error) => ui.error.set(error),
            }
            let _ = busy.try_set(false);
        });
    };
    let selected_pilot = move || {
        ui.project
            .get()
            .and_then(|p| p.branches.into_iter().find(|b| b.id == branch.get()))
            .and_then(|b| b.pilot)
    };
    view! {<section class="panel"><div class="panel-top"><h2>"候选试验与分支运行"</h2><button class="button" disabled=move||loading.get() on:click=load>"读取 / 刷新完整材料"</button></div><div class="panel-body">
        <h3>"从候选创建探索试验"</h3>
        <p class="small muted">"选择已有候选，冻结其版本与来源。试验从理论构建开始，在仿真复核后停止；不会自动认定创新或合并。"</p>
        <div class="field mt-16"><label for="pilot-idea">"候选选题"</label><select id="pilot-idea" prop:value=move||idea.get() on:change=move|e|idea.set(event_target_value(&e))><option value="">"读取材料后选择候选"</option>{move||{let all=records.get();let revision=ui.project.get().map(|p|p.project.revision).unwrap_or(0);all.iter().filter(|r|r.kind=="candidate_idea"&&r.research_revision==revision&&r.applicability==Applicability::Current&&!all.iter().any(|other|other.id==r.id&&other.revision>r.revision)).cloned().map(|r|view!{<option value=format!("{}:{}",r.id,r.revision)>{format!("{} · v{}",r.title,r.revision)}</option>}).collect_view()}}</select></div>
        <div class="form-grid"><div class="field"><label for="pilot-rounds">"自动修订上限"</label><select id="pilot-rounds" prop:value=move||revision_limit.get() on:change=move|e|revision_limit.set(event_target_value(&e))><option value="0">"0 轮"</option><option value="1">"1 轮"</option><option value="2">"2 轮"</option><option value="3">"3 轮"</option></select></div><div class="field"><label for="pilot-shards">"每轮实验分片上限"</label><input id="pilot-shards" type="number" min="1" max="24" prop:value=move||shard_limit.get() on:input=move|e|shard_limit.set(event_target_value(&e))/></div></div>
        <p class="small muted">"单元测试和 smoke 不计入分片上限；单个作业的资源和时限沿用计算目标配置。创建分支不会调用模型或启动仿真。"</p>
        <div class="button-row mt-16"><button class="button" disabled=move||busy.get()||idea.get().is_empty() on:click=check_novelty>"检索并核查此候选"</button><button class="button" disabled=move||busy.get()||idea.get().is_empty() on:click=create_pilot>"创建候选试验分支"</button></div>
        <p class="small muted">"文献核查需要配置模型和检索服务；任务随研究运行，暂停时等待继续。新颖性结论有检索范围，不等于全球首创。"</p>
        <h3 class="mt-16">"冻结输入并运行"</h3>
        <div class="form-grid"><div class="field"><label for="pilot-branch">"研究分支"</label><select id="pilot-branch" prop:value=move||branch.get() on:change=move|e|{branch.set(event_target_value(&e));stage.set(10);inherited.set(Vec::new());candidate.set(String::new());trunk.set(String::new());feedback.set(String::new());}><option value="">"请选择"</option>{move||ui.project.get().map(|p|p.branches.into_iter().filter(|b|b.parent_id.is_some()&&!matches!(b.status,BranchStatus::Merged|BranchStatus::Pruned)).map(|b|{let id=b.id.clone();view!{<option value=b.id prop:selected=move||branch.get()==id>{b.title}</option>}}).collect_view()).unwrap_or_default()}</select></div><div class="field"><label for="pilot-stage">"从哪个阶段开始"</label><select id="pilot-stage" disabled=move||selected_pilot().is_some() prop:value=move||stage.get().to_string() on:change=move|e|stage.set(event_target_value(&e).parse().unwrap_or(0))>{Stage::SIMULATION.iter().take(18).enumerate().skip(1).map(|(i,s)|view!{<option value=i.to_string()>{s.label()}</option>}).collect_view()}</select></div></div>
        <p class="small muted">"候选试验自动继承所选候选及其来源；若需公平对比，请在下方选择预算内的父分支探索结果。项目暂停时任务排队，点击顶部继续研究后执行。"</p>
        <details class="mt-16"><summary>{move||format!("选择继承证据（已选 {} 项）",inherited.get().len())}</summary><div style="max-height:300px;overflow:auto">{move||records.get().into_iter().filter(|r|r.branch_id.as_deref()!=Some(branch.get().as_str())&&!matches!(r.kind.as_str(),"model_request"|"model_trace"|"stage_gate"|"reference_map")).map(|r|{
            let reference=ObjectRef{id:r.id.clone(),revision:r.revision};let value=reference.clone();let detail=r.clone();
            view!{<div class="button-row"><label class="small"><input type="checkbox" prop:checked=move||inherited.get().contains(&reference) on:change=move|e|{let checked=event_target_checked(&e);inherited.update(|refs|{if checked{if !refs.contains(&value){refs.push(value.clone());}}else{refs.retain(|r|r!=&value);}});}/>{format!("{} · {} · v{}",r.kind,r.title,r.revision)}</label><button class="text-link" on:click=move |_|ui.open_record(detail.clone())>"查看"</button></div>}
        }).collect_view()}</div></details>
        <button class="button primary mt-16" disabled=move||busy.get()||branch.get().is_empty()||ui.project.get().and_then(|p|p.branches.into_iter().find(|b|b.id==branch.get())).is_some_and(|b|b.execution.is_some()) on:click=start>"冻结输入并运行此分支"</button>
        {move||ui.project.get().and_then(|p|p.branches.into_iter().find(|b|b.id==branch.get())).map(|b|view!{<details class="mt-16"><summary>"本分支的冻结输入与试验状态"</summary><pre class="document-content">{serde_json::to_string_pretty(&serde_json::json!({"pilot":b.pilot,"execution":b.execution,"evaluation":b.evaluation})).unwrap_or_default()}</pre></details>})}
        <div class="field mt-16"><label for="branch-recheck-reason">"分支重审原因"</label><input id="branch-recheck-reason" prop:value=move||reason.get() on:input=move|e|reason.set(event_target_value(&e)) placeholder="说明需要重新验证的假设、代码或实验问题"/></div><button class="button mt-16" disabled=move||busy.get()||branch.get().is_empty()||reason.get().trim().is_empty()||selected_pilot().is_some_and(|p|p.completed_at.is_some()) on:click=recheck>"从所选阶段重审此分支"</button>
        <h3 class="mt-16">"比较真实实验结果"</h3><div class="form-grid"><div class="field"><label for="pilot-result">"本分支结果"</label><select id="pilot-result" prop:value=move||candidate.get() on:change=move|e|{candidate.set(event_target_value(&e));metric.set(String::new());}><option value="">"选择仿真结果"</option>{move||records.get().into_iter().filter(|r|r.kind=="simulation_result"&&r.branch_id.as_deref()==Some(branch.get().as_str())).map(|r|view!{<option value=r.id>{format!("{} · v{}",r.title,r.revision)}</option>}).collect_view()}</select></div><div class="field"><label for="pilot-baseline">"父分支对照结果"</label><select id="pilot-baseline" prop:value=move||trunk.get() on:change=move|e|trunk.set(event_target_value(&e))><option value="">"选择父分支仿真结果"</option>{move||{let parent=ui.project.get().and_then(|p|p.branches.iter().find(|b|b.id==branch.get()).and_then(|b|b.parent_id.clone()).and_then(|id|p.branches.into_iter().find(|b|b.id==id)));records.get().into_iter().filter(|r|r.kind=="simulation_result"&&parent.as_ref().is_some_and(|p|r.branch_id.as_deref()==Some(p.id.as_str())||(p.parent_id.is_none()&&r.branch_id.is_none()))).map(|r|view!{<option value=r.id>{format!("{} · v{}",r.title,r.revision)}</option>}).collect_view()}}</select></div></div>
        <div class="form-grid"><div class="field"><label for="pilot-metric">"指标"</label><select id="pilot-metric" prop:value=move||metric.get() on:change=move|e|metric.set(event_target_value(&e))><option value="">"选择冻结指标"</option>{move||records.get().iter().find(|r|r.id==candidate.get()).and_then(|r|r.body["manifest"]["metrics"].as_array().cloned()).unwrap_or_default().into_iter().map(|m|{let name=m["name"].as_str().unwrap_or("").to_owned();view!{<option value=name>{format!("{} · {} · {}",m["name"].as_str().unwrap_or(""),m["unit"].as_str().unwrap_or(""),m["direction"].as_str().unwrap_or(""))}</option>}}).collect_view()}</select></div><div class="field"><label for="pilot-margin">"最小差异（指标原单位）"</label><input id="pilot-margin" type="number" min="0" step="any" prop:value=move||margin.get() on:input=move|e|margin.set(event_target_value(&e))/></div></div>
        <Show when=move||selected_pilot().is_some() fallback=move||view!{<p class="small muted">"结果绑定校验运行与条件；是否隔离最终测试集仍需另行核实。"</p><button class="button mt-16" disabled=move||busy.get()||metric.get().is_empty() on:click=bind>"校验并锁定验证结果"</button>}>
            <p class="small muted">"只比较目的为 exploration 的同条件结果。指标由仿真程序提供；差异不等于统计显著或最终验证。"</p><button class="button mt-16" disabled=move||busy.get()||metric.get().is_empty() on:click=compare_pilot>"保存探索性比较"</button>
            <h3 class="mt-16">"根据试验反馈提出后续候选"</h3><div class="field"><label for="pilot-feedback">"探索反馈"</label><select id="pilot-feedback" prop:value=move||feedback.get() on:change=move|e|feedback.set(event_target_value(&e))><option value="">"选择比较、复核或失败记录"</option>{move||records.get().into_iter().filter(|r|r.branch_id.as_deref()==Some(branch.get().as_str())&&matches!(r.kind.as_str(),"pilot_comparison"|"simulation_review"|"failure_report")&&r.applicability==Applicability::Current).map(|r|{let id=format!("{}:{}",r.id,r.revision);let selected=id.clone();view!{<option value=id prop:selected=move||feedback.get()==selected>{format!("{} · {} · v{}",r.title,r.kind,r.revision)}</option>}}).collect_view()}</select></div><button class="button mt-16" disabled=move||busy.get()||feedback.get().is_empty() on:click=evolve>"生成后续候选"</button><p class="small muted">"新候选保留原候选和反馈来源，新颖性需要重新核查；失败回执不会被当作假设已证伪。"</p>
        </Show>
    </div></section>}
}
