use super::*;
use serde_json::json as value;

/// Candidate bodies cite limiting records and evidence directly. A pilot branch
/// must inherit those citations too, not only the candidate's source_refs.
fn collect_body_refs(value: &serde_json::Value, refs: &mut Vec<ObjectRef>) {
    match value {
        serde_json::Value::Object(map) => {
            if map.len() == 2 && map.contains_key("id") && map.contains_key("revision") {
                if let Ok(reference) = serde_json::from_value::<ObjectRef>(value.clone()) {
                    refs.push(reference);
                }
            } else {
                for child in map.values() {
                    collect_body_refs(child, refs);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for child in items {
                collect_body_refs(child, refs);
            }
        }
        _ => {}
    }
}

impl Store {
    /// Freeze explicit ancestor evidence and queue this branch without changing the trunk cursor.
    pub fn start_branch(
        &self,
        request: &str,
        project: &str,
        id: &str,
        stage: Stage,
        evidence_refs: Vec<ObjectRef>,
    ) -> Result<Value> {
        self.mutate(request, |tx| {
            let mut branch: ResearchBranch = read_one(tx,"SELECT data FROM branches WHERE project_id=?1 AND id=?2",params![project,id])?;
            let p: Project = read_one(tx,"SELECT data FROM projects WHERE id=?1",[project])?;
            let run: ResearchRun = read_one(tx,"SELECT data FROM runs WHERE id=?1",[&p.active_run_id])?;
            if matches!(run.status,RunStatus::Closed|RunStatus::Cancelled|RunStatus::CancelRequested) { bail!("当前运行已结束，不能启动分支"); }
            if branch.parent_id.is_none() || branch.execution.is_some() || !matches!(branch.status,BranchStatus::Proposed|BranchStatus::Active|BranchStatus::Blocked) { bail!("分支不能重复启动或不处于可执行状态"); }
            if !Stage::SIMULATION.contains(&stage) || matches!(stage,Stage::ProjectIntake|Stage::Closed) { bail!("分支起始阶段无效"); }
            if branch.pilot.is_some() && stage != Stage::TheoryFormulation { bail!("候选试验必须从理论构建开始，不能跳过假设与实验设计"); }
            let mut ancestors = Vec::new();
            let mut cursor = branch.parent_id.clone();
            while let Some(parent) = cursor {
                if ancestors.contains(&parent) { bail!("分支祖先存在循环"); }
                let row: ResearchBranch = read_one(tx,"SELECT data FROM branches WHERE project_id=?1 AND id=?2",params![project,parent])?;
                ancestors.push(parent); cursor = row.parent_id;
            }
            let mut refs = evidence_refs.clone();
            if let Some(pilot) = &branch.pilot {
                refs.push(pilot.candidate_ref.clone());
                let candidate: Record = read_one(
                    tx,
                    "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3",
                    params![project, pilot.candidate_ref.id, pilot.candidate_ref.revision],
                )?;
                collect_body_refs(&candidate.body, &mut refs);
                let related: Vec<Record> = read_many(tx, "SELECT data FROM records WHERE project_id=?1 AND kind IN ('idea_search','novelty_review') ORDER BY created_at,rowid", [project])?;
                for kind in ["idea_search", "novelty_review"] {
                    if let Some(record) = related.iter().rev().find(|record| record.kind == kind
                        && record.research_revision == p.revision && record.applicability == Applicability::Current
                        && record.body["idea_ref"] == value!(pilot.candidate_ref)
                        && record.branch_id.as_ref().is_none_or(|owner| ancestors.contains(owner))) {
                        refs.push(ObjectRef { id:record.id.clone(), revision:record.revision });
                    }
                }
            }
            refs.sort(); refs.dedup();
            let mut position=0;
            while position < refs.len() {
                let reference=refs[position].clone(); position+=1;
                let record: Option<Record> = tx.query_row("SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3",params![project,reference.id,reference.revision],|r|r.get::<_,String>(0)).optional()?.map(|s|serde_json::from_str(&s)).transpose()?;
                if let Some(record)=record {
                    if record.research_revision > p.revision || record.applicability != Applicability::Current || record.branch_id.as_ref().is_some_and(|owner| !ancestors.contains(owner)) { bail!("继承证据必须来自主线或祖先分支的适用记录"); }
                    for source in record.source_refs { if !refs.contains(&source) { refs.push(source); } }
                } else {
                    let artifact: Artifact=read_one(tx,"SELECT data FROM artifacts WHERE project_id=?1 AND id=?2 AND revision=?3",params![project,reference.id,reference.revision])?;
                    if artifact.research_revision > p.revision || artifact.branch_id.as_ref().is_some_and(|owner| !ancestors.contains(owner)) { bail!("继承材料不属于主线或祖先分支"); }
                }
            }
            refs.sort();
            branch.run_id = p.active_run_id.clone();
            branch.research_revision = p.revision;
            branch.execution = Some(BranchExecutionProvenance{research_revision:p.revision,start_stage:stage,inherited_refs:refs.clone(),started_at:now()});
            branch.status = BranchStatus::Active; branch.updated_at=now();
            tx.execute("UPDATE branches SET status='active',updated_at=?3,data=?4 WHERE project_id=?1 AND id=?2",params![project,id,branch.updated_at,json(&branch)?])?;
            if let Some(pilot) = &branch.pilot {
                let selection = Record {
                    id: new_id(), project_id: project.into(), run_id: Some(p.active_run_id.clone()),
                    branch_id: Some(id.into()), revision: 1, research_revision: p.revision,
                    kind: "selected_topic".into(), title: "候选试验的选题".into(),
                    body: value!({"primary":pilot.candidate_ref,"backups":[],"selection_kind":"user_candidate_pilot","rationale":"研究者选择此候选进行探索性试验；尚未证明创新或性能。","evidence_refs":[pilot.candidate_ref]}),
                    evidence_kind: EvidenceKind::Hypothesis, applicability: Applicability::Current,
                    source_refs: vec![pilot.candidate_ref.clone()], attempt_id: None, created_at: now(),
                };
                insert_record(tx, &selection)?;
            }
            insert_task(tx,&ResearchTask{id:new_id(),project_id:project.into(),run_id:p.active_run_id,branch_id:Some(id.into()),research_revision:p.revision,stage,kind:"stage".into(),status:TaskStatus::Queued,input:value!({"automatic":true,"branch_id":id,"inherited_refs":refs}),dependencies:vec![],created_at:now(),updated_at:now(),reason:None,attempt_id:None})?;
            event(tx,Some(project),"branch_started",id,&value!({"stage":stage,"inherited_refs":refs}))?;
            Ok(serde_json::to_value(branch)?)
        })
    }

    pub fn branches(&self, project: &str) -> Result<Vec<ResearchBranch>> {
        let conn = self.lock()?;
        read_many(
            &conn,
            "SELECT data FROM branches WHERE project_id=?1 ORDER BY created_at,id",
            [project],
        )
    }

    pub fn branch(&self, project: &str, id: &str) -> Result<ResearchBranch> {
        let conn = self.lock()?;
        read_one(
            &conn,
            "SELECT data FROM branches WHERE project_id=?1 AND id=?2",
            params![project, id],
        )
    }

    pub fn assign_branch(
        &self,
        request: &str,
        project: &str,
        id: &str,
        references: Vec<ObjectRef>,
    ) -> Result<Value> {
        if references.is_empty() {
            bail!("至少选择一个要归属的记录或材料");
        }
        self.mutate(request, |tx| {
            let mut branch: ResearchBranch = read_one(
                tx,
                "SELECT data FROM branches WHERE project_id=?1 AND id=?2",
                params![project, id],
            )?;
            let mut assigned = Vec::new();
            for reference in references {
                let owner: Option<String> = tx.query_row("SELECT json_extract(data,'$.branch_id') FROM records WHERE project_id=?1 AND id=?2 AND revision=?3 UNION ALL SELECT json_extract(data,'$.branch_id') FROM tasks WHERE project_id=?1 AND id=?2 AND revision=?3 UNION ALL SELECT json_extract(data,'$.branch_id') FROM artifacts WHERE project_id=?1 AND id=?2 AND revision=?3 LIMIT 1",params![project,reference.id,reference.revision],|r|r.get(0))?;
                if owner.as_deref().is_some_and(|owner|owner!=id) { bail!("不能将其他分支证据重新归属到当前分支；请使用显式继承"); }
                let branches: Vec<ResearchBranch> = read_many(tx,"SELECT data FROM branches WHERE project_id=?1",[project])?;
                if branches.iter().any(|b|b.execution.as_ref().is_some_and(|p|p.inherited_refs.contains(&reference))) { bail!("已冻结继承的证据不能重新归属"); }
                let mut changed = 0usize;
                changed += tx.execute(
                    "UPDATE records SET branch_id=?4,data=json_set(data,'$.branch_id',?4) WHERE project_id=?1 AND id=?2 AND revision=?3",
                    params![project, reference.id, reference.revision, id],
                )?;
                changed += tx.execute(
                    "UPDATE tasks SET branch_id=?4,data=json_set(data,'$.branch_id',?4) WHERE project_id=?1 AND id=?2 AND revision=?3",
                    params![project, reference.id, reference.revision, id],
                )?;
                changed += tx.execute(
                    "UPDATE artifacts SET branch_id=?4,data=json_set(data,'$.branch_id',?4) WHERE project_id=?1 AND id=?2 AND revision=?3",
                    params![project, reference.id, reference.revision, id],
                )?;
                if changed == 0 {
                    bail!("引用不属于当前项目或指定版本不存在");
                }
                if !branch.evidence_refs.iter().any(|known| {
                    known.id == reference.id && known.revision == reference.revision
                }) {
                    branch.evidence_refs.push(reference.clone());
                }
                assigned.push(reference);
            }
            branch.updated_at = now();
            tx.execute(
                "UPDATE branches SET updated_at=?3,data=?4 WHERE project_id=?1 AND id=?2",
                params![project, id, branch.updated_at, json(&branch)?],
            )?;
            event(
                tx,
                Some(project),
                "branch_evidence_assigned",
                id,
                &value!({"count": assigned.len()}),
            )?;
            Ok(serde_json::to_value(branch)?)
        })
    }

    pub fn bind_branch_evaluation(
        &self,
        request: &str,
        project: &str,
        id: &str,
        metric: &str,
        held_out_ref: ObjectRef,
        trunk_ref: ObjectRef,
        merge_margin: f64,
    ) -> Result<Value> {
        if !merge_margin.is_finite() || merge_margin < 0.0 {
            bail!("merge margin 无效");
        }
        self.mutate(request, |tx| {
            let mut branch: ResearchBranch = read_one(
                tx,
                "SELECT data FROM branches WHERE project_id=?1 AND id=?2",
                params![project, id],
            )?;
            if branch.status != BranchStatus::Active || branch.evaluation.is_some() {
                bail!("分支评测不可写入或已锁定");
            }
            if branch.pilot.is_some() {
                bail!("候选探索试验不能直接绑定为最终验证；请先使用探索结果比较");
            }
            let test = validated_metric(
                tx,
                project,
                &held_out_ref,
                Some(id),
                branch.research_revision,
                metric,
                "validation",
            )?;
            let parent = branch
                .parent_id
                .as_deref()
                .context("主线不能绑定分支对照")?;
            let parent_row: ResearchBranch = read_one(
                tx,
                "SELECT data FROM branches WHERE project_id=?1 AND id=?2",
                params![project, parent],
            )?;
            let control: Record = read_one(
                tx,
                "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3",
                params![project, trunk_ref.id, trunk_ref.revision],
            )?;
            if control.branch_id.as_deref() != Some(parent)
                && !(parent_row.parent_id.is_none() && control.branch_id.is_none())
            {
                bail!("主线对照必须来自父分支");
            }
            let trunk = validated_metric(
                tx,
                project,
                &trunk_ref,
                control.branch_id.as_deref(),
                branch.research_revision,
                metric,
                "validation",
            )?;
            if test.direction != trunk.direction
                || test.unit != trunk.unit
                || test.conditions != trunk.conditions
                || test.seeds != trunk.seeds
            {
                bail!("分支和主线指标的方向、单位、条件或随机种子不一致");
            }
            branch.metric = Some(metric.into());
            branch.test_metric = Some(test.value);
            branch.trunk_metric = Some(trunk.value);
            branch.merge_margin = Some(merge_margin);
            branch.held_out_ref = Some(held_out_ref.clone());
            branch.test_locked_at = Some(now());
            branch.evaluation = Some(BranchEvaluationBinding {
                held_out_ref,
                trunk_ref,
                metric: metric.into(),
                direction: test.direction,
                unit: test.unit,
                conditions: test.conditions,
                seeds: test.seeds,
                held_out_shards: test.refs,
                trunk_shards: trunk.refs,
                bound_at: now(),
            });
            branch.updated_at = now();
            tx.execute(
                "UPDATE branches SET updated_at=?3,data=?4 WHERE project_id=?1 AND id=?2",
                params![project, id, branch.updated_at, json(&branch)?],
            )?;
            event(
                tx,
                Some(project),
                "branch_evaluation_bound",
                id,
                &serde_json::to_value(&branch.evaluation)?,
            )?;
            Ok(serde_json::to_value(branch)?)
        })
    }

    /// Compare executed exploratory results under the same recorded conditions.
    #[allow(clippy::too_many_arguments)]
    pub fn compare_candidate_pilot(
        &self,
        request: &str,
        project: &str,
        id: &str,
        metric: &str,
        candidate_result: ObjectRef,
        baseline_result: ObjectRef,
        minimum_difference: f64,
    ) -> Result<Value> {
        if metric.trim().is_empty() || !minimum_difference.is_finite() || minimum_difference < 0.0 {
            bail!("请选择指标并填写非负的最小差异");
        }
        self.mutate(request, |tx| {
            let branch: ResearchBranch = read_one(tx, "SELECT data FROM branches WHERE project_id=?1 AND id=?2", params![project,id])?;
            let pilot = branch.pilot.as_ref().context("该分支不是候选探索试验")?;
            if branch.status != BranchStatus::Active || pilot.completed_at.is_none() {
                bail!("候选试验尚未完成结果复核，不能比较");
            }
            let project_row: Project = read_one(tx, "SELECT data FROM projects WHERE id=?1", [project])?;
            if project_row.revision != branch.research_revision {
                bail!("研究修订已变化，请重新建立候选试验");
            }
            let reviews: Vec<Record> = read_many(tx, "SELECT data FROM records WHERE project_id=?1 AND branch_id=?2 AND kind='simulation_review' ORDER BY created_at,rowid", params![project,id])?;
            let review = reviews.iter().rev().find(|record| record.research_revision == branch.research_revision && record.applicability == Applicability::Current).context("候选结果缺少当前仿真复核")?;
            let reviewed_result = review.source_refs.iter().any(|reference| {
                let check: Result<Record> = read_one(tx, "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3", params![project,reference.id,reference.revision]);
                check.is_ok_and(|record| record.kind == "deterministic_experiment_review" && record.branch_id.as_deref() == Some(id)
                    && record.body["result_ref"] == value!(candidate_result))
            });
            if !reviewed_result { bail!("所选结果不是本分支最近一次复核的结果"); }
            let review_ref = ObjectRef { id:review.id.clone(), revision:review.revision };
            let parent_id = branch.parent_id.as_deref().context("候选试验缺少父分支")?;
            let parent: ResearchBranch = read_one(tx, "SELECT data FROM branches WHERE project_id=?1 AND id=?2", params![project,parent_id])?;
            let baseline: Record = read_one(tx, "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3", params![project,baseline_result.id,baseline_result.revision])?;
            if baseline.branch_id.as_deref() != Some(parent_id) && !(parent.parent_id.is_none() && baseline.branch_id.is_none()) {
                bail!("探索对照必须来自候选的父分支");
            }
            let candidate = validated_metric(tx, project, &candidate_result, Some(id), branch.research_revision, metric, "exploration")?;
            let baseline_metric = validated_metric(tx, project, &baseline_result, baseline.branch_id.as_deref(), branch.research_revision, metric, "exploration")?;
            if candidate.direction != baseline_metric.direction || candidate.unit != baseline_metric.unit || candidate.conditions != baseline_metric.conditions || candidate.seeds != baseline_metric.seeds {
                bail!("候选与对照的指标方向、单位、实验条件或随机种子不一致");
            }
            let difference = match candidate.direction.as_str() {
                "minimize" => baseline_metric.value - candidate.value,
                "maximize" => candidate.value - baseline_metric.value,
                _ => bail!("指标方向无效"),
            };
            if !difference.is_finite() { bail!("候选与对照的指标差异不是有限数值"); }
            let record = Record {
                id:new_id(), project_id:project.into(), run_id:Some(branch.run_id.clone()), branch_id:Some(id.into()),
                revision:1, research_revision:branch.research_revision, kind:"pilot_comparison".into(),
                title:format!("{} · 探索结果比较", branch.title),
                body:value!({"candidate_ref":pilot.candidate_ref,"candidate_result":candidate_result,"baseline_result":baseline_result,"review_ref":review_ref,
                    "metric":metric,"direction":candidate.direction,"unit":candidate.unit,"conditions":candidate.conditions,
                    "seeds":candidate.seeds,"candidate_value":candidate.value,"baseline_value":baseline_metric.value,
                    "direction_adjusted_difference":difference,"minimum_difference":minimum_difference,
                    "observation":if difference > minimum_difference {"above_threshold"} else {"not_above_threshold"},
                    "scope":"exploration_only","interpretation":"描述性比较；仿真程序提供指标，未独立评分，不表示统计显著、机制成立或最终验证。"}),
                evidence_kind:EvidenceKind::Inference, applicability:Applicability::Current,
                source_refs:vec![pilot.candidate_ref.clone(),candidate_result,baseline_result,review_ref], attempt_id:None, created_at:now(),
            };
            insert_record(tx, &record)?;
            event(tx, Some(project), "candidate_pilot_compared", &record.id, &value!({"branch_id":id,"metric":metric}))?;
            Ok(serde_json::to_value(record)?)
        })
    }

    /// An explicit user action creates a model task; it never changes the tested candidate.
    pub fn enqueue_candidate_evolution(
        &self,
        request: &str,
        project: &str,
        id: &str,
        feedback_ref: ObjectRef,
    ) -> Result<Value> {
        self.mutate(request, |tx| {
            let project_row: Project = read_one(tx, "SELECT data FROM projects WHERE id=?1", [project])?;
            let run: ResearchRun = read_one(tx, "SELECT data FROM runs WHERE id=?1", [&project_row.active_run_id])?;
            let branch: ResearchBranch = read_one(tx, "SELECT data FROM branches WHERE project_id=?1 AND id=?2", params![project,id])?;
            if project_row.archived || run.handed_off || run.owner_id != self.instance_id || matches!(run.status, RunStatus::Closed | RunStatus::Cancelled | RunStatus::CancelRequested) || branch.pilot.is_none() || branch.execution.is_none()
                || !matches!(branch.status, BranchStatus::Active | BranchStatus::Blocked)
                || project_row.revision != branch.research_revision {
                bail!("当前候选试验不能生成后续假设");
            }
            let feedback: Record = read_one(tx, "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3", params![project,feedback_ref.id,feedback_ref.revision])?;
            if feedback.branch_id.as_deref() != Some(id) || feedback.research_revision != branch.research_revision
                || feedback.applicability != Applicability::Current
                || !matches!(feedback.kind.as_str(), "pilot_comparison" | "simulation_review" | "failure_report") {
                bail!("请选择本分支当前适用的探索比较、复核或失败记录");
            }
            let existing: Option<String> = tx.query_row("SELECT id FROM tasks WHERE project_id=?1 AND kind='idea_evolution' AND json_extract(data,'$.branch_id')=?2 AND json_extract(data,'$.input.feedback_ref.id')=?3 AND json_extract(data,'$.input.feedback_ref.revision')=?4 AND status IN ('QUEUED','DISPATCHING','RUNNING','UNKNOWN') LIMIT 1", params![project,id,feedback_ref.id,feedback_ref.revision], |r| r.get(0)).optional()?;
            if let Some(task_id) = existing {
                return Ok(serde_json::to_value(CommandReceipt { request_id:request.into(), state:"queued".into(), message:"该反馈已有待完成的候选演化任务".into(), object_id:Some(task_id) })?);
            }
            let task_id = new_id();
            insert_task(tx, &ResearchTask { id:task_id.clone(), project_id:project.into(), run_id:run.id,
                branch_id:Some(id.into()), research_revision:branch.research_revision, stage:Stage::IdeaGeneration,
                kind:"idea_evolution".into(), status:TaskStatus::Queued,
                input:value!({"branch_id":id,"feedback_ref":feedback_ref,"automatic":false}), dependencies:vec![],
                created_at:now(), updated_at:now(), reason:None, attempt_id:None })?;
            event(tx, Some(project), "candidate_evolution_queued", &task_id, &value!({"branch_id":id,"feedback_ref":feedback_ref}))?;
            Ok(serde_json::to_value(CommandReceipt { request_id:request.into(), state:"queued".into(), message:"已排队：根据探索记录提出后续候选".into(), object_id:Some(task_id) })?)
        })
    }

    /// Queue a candidate-specific search and novelty review without moving the trunk stage.
    pub fn enqueue_candidate_novelty(
        &self,
        request: &str,
        project: &str,
        candidate_ref: ObjectRef,
    ) -> Result<Value> {
        self.mutate(request, |tx| {
            let project_row: Project = read_one(tx, "SELECT data FROM projects WHERE id=?1", [project])?;
            let run: ResearchRun = read_one(tx, "SELECT data FROM runs WHERE id=?1", [&project_row.active_run_id])?;
            if project_row.archived || run.handed_off || run.owner_id != self.instance_id || matches!(run.status, RunStatus::Closed | RunStatus::Cancelled | RunStatus::CancelRequested) {
                bail!("当前项目不能启动候选文献核查");
            }
            let candidate: Record = read_one(tx, "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3", params![project,candidate_ref.id,candidate_ref.revision])?;
            let latest: u32 = tx.query_row("SELECT max(revision) FROM records WHERE project_id=?1 AND id=?2", params![project,candidate_ref.id], |r| r.get(0))?;
            if candidate.kind != "candidate_idea" || candidate.applicability != Applicability::Current
                || candidate.research_revision != project_row.revision || candidate.revision != latest {
                bail!("请选择当前研究修订下最新且适用的候选");
            }
            let root = resolve_branch(tx, project, None)?;
            let owner = candidate.branch_id.clone().filter(|id| id != &root);
            if let Some(id) = &owner {
                let branch: ResearchBranch = read_one(tx, "SELECT data FROM branches WHERE project_id=?1 AND id=?2", params![project,id])?;
                if matches!(branch.status, BranchStatus::Merged | BranchStatus::Pruned) { bail!("已结束分支的候选不能继续核查"); }
            }
            let pending: Option<String> = tx.query_row("SELECT id FROM tasks WHERE project_id=?1 AND kind='idea_novelty' AND json_extract(data,'$.input.manual_candidate_review')=1 AND json_extract(data,'$.input.idea_ref.id')=?2 AND json_extract(data,'$.input.idea_ref.revision')=?3 AND status IN ('QUEUED','DISPATCHING','RUNNING','UNKNOWN') LIMIT 1", params![project,candidate_ref.id,candidate_ref.revision], |r| r.get(0)).optional()?;
            if let Some(task_id) = pending {
                return Ok(serde_json::to_value(CommandReceipt { request_id:request.into(), state:"queued".into(), message:"该候选已有待完成的文献核查".into(), object_id:Some(task_id) })?);
            }
            let search_id = new_id();
            let review_id = new_id();
            let task = |id:String, stage:Stage, kind:&str, dependencies:Vec<String>| ResearchTask {
                id, project_id:project.into(), run_id:run.id.clone(), branch_id:owner.clone(), research_revision:project_row.revision,
                stage, kind:kind.into(), status:TaskStatus::Queued,
                input:value!({"idea_ref":candidate_ref,"automatic":true,"manual_candidate_review":true}),
                dependencies, created_at:now(), updated_at:now(), reason:None, attempt_id:None,
            };
            insert_task(tx, &task(search_id.clone(), Stage::LiteratureVerification, "idea_search", vec![]))?;
            insert_task(tx, &task(review_id.clone(), Stage::NoveltyReview, "idea_novelty", vec![search_id]))?;
            event(tx, Some(project), "candidate_novelty_queued", &review_id, &value!({"candidate_ref":candidate_ref,"branch_id":owner}))?;
            Ok(serde_json::to_value(CommandReceipt { request_id:request.into(), state:"queued".into(), message:"候选检索和新颖性核查已排队；研究暂停时请先继续".into(), object_id:Some(review_id) })?)
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_branch_evaluation(
        &self,
        request: &str,
        project: &str,
        id: &str,
        metric: Option<String>,
        score: Option<f64>,
        dev_metric: Option<f64>,
        test_metric: Option<f64>,
        trunk_metric: Option<f64>,
        merge_margin: Option<f64>,
        held_out_ref: Option<ObjectRef>,
    ) -> Result<Value> {
        if metric.is_none()
            && score.is_none()
            && dev_metric.is_none()
            && test_metric.is_none()
            && trunk_metric.is_none()
            && merge_margin.is_none()
            && held_out_ref.is_none()
        {
            bail!("至少填写一项评测指标");
        }
        if merge_margin.is_some_and(|margin| margin < 0.0) {
            bail!("merge margin 不能为负数");
        }
        self.mutate(request, |tx| {
            let mut branch: ResearchBranch = read_one(
                tx,
                "SELECT data FROM branches WHERE project_id=?1 AND id=?2",
                params![project, id],
            )?;
            if matches!(branch.status, BranchStatus::Merged | BranchStatus::Pruned) {
                bail!("已合并或已剪枝的分支不能再写入评测");
            }
            if branch.evaluation.is_some() { bail!("真实结果评测已锁定，不能手工覆盖"); }
            if [score,dev_metric,test_metric,trunk_metric,merge_margin].into_iter().flatten().any(|v|!v.is_finite()) { bail!("评测指标必须是有限数值"); }
            if let Some(reference) = &held_out_ref {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM records WHERE project_id=?1 AND id=?2 AND revision=?3)",
                    params![project, reference.id, reference.revision],
                    |row| row.get(0),
                )?;
                if !exists {
                    bail!("held-out 评测记录不存在");
                }
            }
            if let Some(metric) = metric {
                branch.metric = Some(metric);
            }
            if let Some(score) = score {
                branch.score = Some(score);
            }
            if let Some(value) = dev_metric {
                branch.dev_metric = Some(value);
            }
            if let Some(value) = test_metric {
                if branch.test_locked_at.is_some() {
                    bail!("held-out test 已锁定，不能重复或覆盖");
                }
                branch.test_metric = Some(value);
                branch.test_locked_at = Some(now());
            }
            if let Some(value) = trunk_metric {
                branch.trunk_metric = Some(value);
            }
            if let Some(value) = merge_margin {
                branch.merge_margin = Some(value);
            }
            if let Some(reference) = &held_out_ref {
                if !branch.evidence_refs.iter().any(|known| {
                    known.id == reference.id && known.revision == reference.revision
                }) {
                    branch.evidence_refs.push(reference.clone());
                }
            }
            branch.held_out_ref = held_out_ref.or(branch.held_out_ref);
            branch.updated_at = now();
            tx.execute(
                "UPDATE branches SET updated_at=?3,data=?4 WHERE project_id=?1 AND id=?2",
                params![project, id, branch.updated_at, json(&branch)?],
            )?;
            event(
                tx,
                Some(project),
                "branch_evaluated",
                id,
                &value!({"test_metric": branch.test_metric, "trunk_metric": branch.trunk_metric, "merge_margin": branch.merge_margin}),
            )?;
            Ok(serde_json::to_value(branch)?)
        })
    }

    pub fn request_pivot(
        &self,
        request: &str,
        project: &str,
        kind: &str,
        target_id: Option<String>,
        reason: &str,
    ) -> Result<Value> {
        if !matches!(
            kind,
            "change_theory"
                | "expand_scope"
                | "export_complete"
                | "resume_unknown"
                | "skip_document"
                | "merge_branch"
                | "prune_branch"
                | "provisional_direction"
        ) {
            bail!("不支持的 pivot 类型");
        }
        if matches!(kind, "merge_branch" | "prune_branch") && target_id.is_none() {
            bail!("分支 pivot 必须指定分支");
        }
        if reason.trim().is_empty() {
            bail!("pivot 请求必须填写理由");
        }
        self.mutate(request, |tx| {
            let _: Project = read_one(tx, "SELECT data FROM projects WHERE id=?1", [project])?;
            if let Some(target) = target_id.as_deref()
                && matches!(kind, "merge_branch" | "prune_branch")
            {
                let branch: ResearchBranch = read_one(
                    tx,
                    "SELECT data FROM branches WHERE project_id=?1 AND id=?2",
                    params![project, target],
                )?;
                if branch.status != BranchStatus::Active {
                    bail!("只有进行中的分支可以发起合并/剪枝 pivot");
                }
                let pending: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM pivot_decisions WHERE project_id=?1 AND status='pending' AND kind=?2 AND target_id=?3)",
                    params![project, kind, target],
                    |row| row.get(0),
                )?;
                if pending {
                    bail!("该分支已有待处理的同类 pivot");
                }
            }
            let at = now();
            let decision = PivotDecision {
                id: new_id(),
                project_id: project.into(),
                kind: kind.into(),
                target_id,
                choice: "pending".into(),
                reason: reason.trim().into(),
                status: "pending".into(),
                actor: "system".into(),
                created_at: at,
                decided_at: None,
            };
            tx.execute(
                "INSERT INTO pivot_decisions VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    decision.id,
                    decision.project_id,
                    decision.kind,
                    decision.target_id,
                    decision.status,
                    decision.created_at,
                    decision.decided_at,
                    json(&decision)?
                ],
            )?;
            event(
                tx,
                Some(project),
                "pivot_requested",
                &decision.id,
                &value!({"kind": decision.kind, "target": decision.target_id, "reason": decision.reason}),
            )?;
            Ok(serde_json::to_value(decision)?)
        })
    }

    pub fn resolve_pivot(
        &self,
        request: &str,
        project: &str,
        id: &str,
        approve: bool,
        reason: &str,
    ) -> Result<Value> {
        self.mutate(request, |tx| {
            let mut decision: PivotDecision = read_one(
                tx,
                "SELECT data FROM pivot_decisions WHERE project_id=?1 AND id=?2",
                params![project, id],
            )?;
            if decision.status != "pending" {
                bail!("该 pivot 已经决定，不能重复处理");
            }
            if !approve && reason.trim().is_empty() {
                bail!("拒绝 pivot 必须填写理由");
            }
            let final_reason = if reason.trim().is_empty() {
                decision.reason.clone()
            } else {
                format!("{}；决定：{}", decision.reason, reason.trim())
            };
            if approve && matches!(decision.kind.as_str(), "merge_branch" | "prune_branch") {
                let target = decision
                    .target_id
                    .as_deref()
                    .context("分支 pivot 缺少目标分支")?;
                let status = if decision.kind == "merge_branch" {
                    "merged"
                } else {
                    "pruned"
                };
                let branch =
                    apply_branch_state(tx, project, target, status, Some(&final_reason))?;
                event(
                    tx,
                    Some(project),
                    "branch_changed",
                    &branch.id,
                    &value!({"status": branch.status, "reason": final_reason}),
                )?;
            }
            if approve && decision.kind == "expand_scope" {
                let target = decision
                    .target_id
                    .as_deref()
                    .context("范围变更 pivot 缺少提案")?;
                approve_scope_proposal(tx, project, target, &final_reason)?;
            }
            let at = now();
            decision.status = if approve { "approved" } else { "rejected" }.into();
            decision.choice = if approve { "approve" } else { "reject" }.into();
            decision.reason = final_reason;
            decision.actor = "local_user".into();
            decision.decided_at = Some(at);
            tx.execute(
                "UPDATE pivot_decisions SET status=?3,decided_at=?4,data=?5 WHERE project_id=?1 AND id=?2",
                params![
                    project,
                    id,
                    decision.status,
                    decision.decided_at,
                    json(&decision)?
                ],
            )?;
            event(
                tx,
                Some(project),
                "pivot_resolved",
                id,
                &value!({"kind": decision.kind, "status": decision.status, "reason": decision.reason}),
            )?;
            Ok(serde_json::to_value(decision)?)
        })
    }

    pub fn approved_pivot(
        &self,
        project: &str,
        kind: &str,
        target_id: Option<&str>,
    ) -> Result<Option<PivotDecision>> {
        let decisions = self.pivot_decisions(project)?;
        Ok(decisions.into_iter().find(|decision| {
            decision.kind == kind
                && decision.status == "approved"
                && decision.target_id.as_deref() == target_id
        }))
    }

    pub fn pivot_decisions(&self, project: &str) -> Result<Vec<PivotDecision>> {
        let conn = self.lock()?;
        read_many(
            &conn,
            "SELECT data FROM pivot_decisions WHERE project_id=?1 ORDER BY created_at,id",
            [project],
        )
    }

    pub fn create_branch(
        &self,
        request: &str,
        project: &str,
        parent_id: Option<String>,
        title: &str,
        hypothesis: &str,
        falsifier: &str,
    ) -> Result<Value> {
        let title = title.trim();
        let hypothesis = hypothesis.trim();
        let falsifier = falsifier.trim();
        if title.is_empty() || hypothesis.is_empty() || falsifier.is_empty() {
            bail!("分支标题、假设和反驳条件都必须填写");
        }
        if title.chars().count() > 120 || hypothesis.chars().count() > 4000 {
            bail!("分支标题或假设过长");
        }
        self.mutate(request, |tx| {
            let project_row: Project =
                read_one(tx, "SELECT data FROM projects WHERE id=?1", [project])?;
            let run: ResearchRun = read_one(
                tx,
                "SELECT data FROM runs WHERE id=?1",
                [&project_row.active_run_id],
            )?;
            let parent: ResearchBranch = match parent_id.as_deref().filter(|id| !id.is_empty()) {
                Some(id) => read_one(
                    tx,
                    "SELECT data FROM branches WHERE project_id=?1 AND id=?2",
                    params![project, id],
                )?,
                None => read_one(
                    tx,
                    "SELECT data FROM branches WHERE project_id=?1 AND parent_id IS NULL",
                    [project],
                )?,
            };
            if parent.project_id != project {
                bail!("分支不能跨项目关联");
            }
            if matches!(parent.status, BranchStatus::Pruned | BranchStatus::Merged) {
                bail!("已剪枝或已合并的分支不能继续扩展");
            }
            let all: Vec<ResearchBranch> = read_many(
                tx,
                "SELECT data FROM branches WHERE project_id=?1",
                [project],
            )?;
            let mut depth = 1usize;
            let mut cursor = Some(parent.id.clone());
            while let Some(id) = cursor {
                depth += 1;
                if depth > 8 {
                    bail!("研究分支层级不能超过 8 层");
                }
                cursor = all
                    .iter()
                    .find(|branch| branch.id == id)
                    .and_then(|branch| branch.parent_id.clone());
            }
            let at = now();
            let branch = ResearchBranch {
                id: new_id(),
                project_id: project.into(),
                run_id: run.id,
                parent_id: Some(parent.id),
                title: title.into(),
                hypothesis: hypothesis.into(),
                falsifier: falsifier.into(),
                status: BranchStatus::Proposed,
                research_revision: project_row.revision,
                score: None,
                metric: None,
                dev_metric: None,
                test_metric: None,
                trunk_metric: None,
                merge_margin: None,
                held_out_ref: None,
                test_locked_at: None,
                evidence_refs: vec![],
                execution: None,
                evaluation: None,
                pilot: None,
                merge_reason: None,
                prune_reason: None,
                created_at: at.clone(),
                updated_at: at,
            };
            tx.execute(
                "INSERT INTO branches VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    branch.id,
                    branch.project_id,
                    branch.run_id,
                    branch.parent_id,
                    enum_name(branch.status)?,
                    branch.created_at,
                    branch.updated_at,
                    json(&branch)?
                ],
            )?;
            event(
                tx,
                Some(project),
                "branch_created",
                &branch.id,
                &value!({"parent_id": branch.parent_id, "title": branch.title}),
            )?;
            Ok(serde_json::to_value(branch)?)
        })
    }

    /// Create an explicitly selected exploratory branch without starting model or compute work.
    pub fn create_candidate_pilot(
        &self,
        request: &str,
        project: &str,
        candidate_ref: ObjectRef,
        max_revision_rounds: u32,
        max_experiment_shards: u32,
    ) -> Result<Value> {
        if max_revision_rounds > 3 {
            bail!("候选试验的自动修订上限不能超过 3 轮");
        }
        if !(1..=24).contains(&max_experiment_shards) {
            bail!("候选试验每轮实验分片上限必须在 1 到 24 之间");
        }
        self.mutate(request, |tx| {
            let project_row: Project = read_one(tx, "SELECT data FROM projects WHERE id=?1", [project])?;
            let run: ResearchRun = read_one(tx, "SELECT data FROM runs WHERE id=?1", [&project_row.active_run_id])?;
            if project_row.archived || run.handed_off || matches!(run.status, RunStatus::Closed | RunStatus::Cancelled | RunStatus::CancelRequested) {
                bail!("当前项目不能创建候选试验分支");
            }
            let candidate: Record = read_one(tx, "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3", params![project,candidate_ref.id,candidate_ref.revision])?;
            let latest: u32 = tx.query_row("SELECT max(revision) FROM records WHERE project_id=?1 AND id=?2", params![project,candidate_ref.id], |r| r.get(0))?;
            if candidate.kind != "candidate_idea" || candidate.applicability != Applicability::Current || candidate.research_revision != project_row.revision || candidate.revision != latest {
                bail!("请选择当前研究修订下最新且适用的候选");
            }
            let idea: CandidateIdea = serde_json::from_value(candidate.body["idea"].clone())?;
            idea.validate().map_err(|e| anyhow::anyhow!(e.message))?;
            let root: ResearchBranch = read_one(tx, "SELECT data FROM branches WHERE project_id=?1 AND parent_id IS NULL", [project])?;
            let parent_id = candidate.branch_id.as_deref().unwrap_or(&root.id);
            let parent: ResearchBranch = read_one(tx, "SELECT data FROM branches WHERE project_id=?1 AND id=?2", params![project,parent_id])?;
            if matches!(parent.status, BranchStatus::Pruned | BranchStatus::Merged) {
                bail!("已剪枝或已合并的分支不能继续扩展");
            }
            let mut depth = 1usize;
            let mut cursor = Some(parent.id.clone());
            while let Some(id) = cursor {
                depth += 1;
                if depth > 8 { bail!("研究分支层级不能超过 8 层"); }
                let ancestor: ResearchBranch = read_one(tx, "SELECT data FROM branches WHERE project_id=?1 AND id=?2", params![project,id])?;
                cursor = ancestor.parent_id;
            }
            let hypothesis = format!("{}；机制：{}", idea.research_question, idea.new_mechanism);
            if idea.title.chars().count() > 120 || hypothesis.chars().count() > 4000 {
                bail!("候选标题或假设过长，无法创建试验分支");
            }
            let at = now();
            let branch = ResearchBranch {
                id:new_id(), project_id:project.into(), run_id:run.id, parent_id:Some(parent.id),
                title:idea.title, hypothesis, falsifier:idea.falsifier, status:BranchStatus::Proposed,
                research_revision:project_row.revision, score:None, metric:None, dev_metric:None,
                test_metric:None, trunk_metric:None, merge_margin:None, held_out_ref:None,
                test_locked_at:None, evidence_refs:vec![candidate_ref.clone()], execution:None,
                evaluation:None, pilot:Some(CandidatePilot { candidate_ref, max_revision_rounds, revision_rounds:0, code_revision_rounds:0, max_experiment_shards, completed_at:None }),
                merge_reason:None, prune_reason:None, created_at:at.clone(), updated_at:at,
            };
            tx.execute("INSERT INTO branches VALUES (?1,?2,?3,?4,?5,?6,?7,?8)", params![branch.id,branch.project_id,branch.run_id,branch.parent_id,enum_name(branch.status)?,branch.created_at,branch.updated_at,json(&branch)?])?;
            event(tx, Some(project), "candidate_pilot_created", &branch.id, &value!({"candidate_ref":branch.pilot.as_ref().map(|p|&p.candidate_ref),"max_revision_rounds":max_revision_rounds,"max_experiment_shards":max_experiment_shards}))?;
            Ok(serde_json::to_value(branch)?)
        })
    }

    pub fn activate_branch(&self, request: &str, project: &str, id: &str) -> Result<Value> {
        self.change_branch_status(request, project, id, "active", None)
    }

    pub fn prune_branch(
        &self,
        request: &str,
        project: &str,
        id: &str,
        reason: &str,
    ) -> Result<Value> {
        if reason.trim().is_empty() {
            bail!("剪枝必须填写理由");
        }
        self.change_branch_status(request, project, id, "pruned", Some(reason.trim()))
    }

    pub fn merge_branch(
        &self,
        request: &str,
        project: &str,
        id: &str,
        reason: &str,
    ) -> Result<Value> {
        if reason.trim().is_empty() {
            bail!("合并必须填写理由");
        }
        self.change_branch_status(request, project, id, "merged", Some(reason.trim()))
    }

    fn change_branch_status(
        &self,
        request: &str,
        project: &str,
        id: &str,
        target: &str,
        reason: Option<&str>,
    ) -> Result<Value> {
        self.mutate(request, |tx| {
            let branch = apply_branch_state(tx, project, id, target, reason)?;
            if matches!(branch.status, BranchStatus::Merged | BranchStatus::Pruned) {
                record_branch_pivot(tx, project, &branch, reason.unwrap_or_default())?;
            }
            event(
                tx,
                Some(project),
                "branch_changed",
                id,
                &value!({"status": branch.status, "reason": reason}),
            )?;
            Ok(serde_json::to_value(branch)?)
        })
    }
}

struct ValidatedMetric {
    value: f64,
    direction: String,
    unit: String,
    conditions: Value,
    seeds: Vec<u64>,
    refs: Vec<ObjectRef>,
}

fn validated_metric(
    conn: &Connection,
    project: &str,
    reference: &ObjectRef,
    branch: Option<&str>,
    revision: u32,
    metric: &str,
    purpose: &str,
) -> Result<ValidatedMetric> {
    let summary: Record = read_one(
        conn,
        "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3",
        params![project, reference.id, reference.revision],
    )?;
    if summary.kind != "simulation_result"
        || summary.evidence_kind != EvidenceKind::Simulation
        || summary.applicability != Applicability::Current
        || summary.branch_id.as_deref() != branch
        || summary.research_revision != revision
    {
        bail!("评测必须引用当前分支的真实仿真结果");
    }
    let manifest: SimulationManifest = serde_json::from_value(summary.body["manifest"].clone())
        .context("仿真结果缺少冻结 Manifest")?;
    manifest.validate()?;
    if manifest.project_id != project
        || manifest.research_revision != revision
        || summary.run_id.as_deref() != Some(manifest.run_id.as_str())
        || summary.attempt_id.as_deref() != Some(manifest.attempt_id.as_str())
        || manifest.purpose != purpose
    {
        bail!("比较结果必须来自身份一致且目的匹配的仿真运行");
    }
    let definition = manifest
        .metrics
        .iter()
        .find(|m| m.name == metric)
        .context("指标不在冻结 Manifest 中")?;
    if !matches!(definition.direction.as_str(), "minimize" | "maximize") {
        bail!("指标必须定义 minimize 或 maximize");
    }
    let refs: Vec<ObjectRef> = serde_json::from_value(summary.body["shards"].clone())?;
    let mut seen = std::collections::BTreeSet::new();
    let mut samples = Vec::new();
    let mut selected = Vec::new();
    for shard_ref in &refs {
        let record: Record = read_one(
            conn,
            "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3",
            params![project, shard_ref.id, shard_ref.revision],
        )?;
        if record.kind != "simulation_shard"
            || record.branch_id.as_deref() != branch
            || record.research_revision != revision
            || record.attempt_id.as_deref() != Some(manifest.attempt_id.as_str())
            || record.evidence_kind != EvidenceKind::Simulation
        {
            bail!("分片来源与评测不一致");
        }
        let receipt: JobReceipt = serde_json::from_value(record.body["receipt"].clone())?;
        let shard = manifest
            .shards
            .iter()
            .find(|s| s.id == receipt.shard_id)
            .context("分片不属于 Manifest")?;
        if !seen.insert(shard.id.clone())
            || receipt.state != JobStatus::Succeeded
            || receipt.exit_code != Some(0)
            || receipt.manifest_id != manifest.id
            || receipt.run_id != manifest.run_id
            || receipt.attempt_id != manifest.attempt_id
            || record.body["manifest_id"] != manifest.id
        {
            bail!("分片重复、失败或回执身份不一致");
        }
        let result: ShardResult = serde_json::from_value(record.body["result"].clone())?;
        result.validate(&manifest, shard)?;
        if matches!(shard.experiment_id.as_str(), "smoke" | "unit_tests") {
            continue;
        }
        let metrics = result
            .metrics
            .iter()
            .filter(|m| m.name == metric)
            .collect::<Vec<_>>();
        if metrics.len() != 1 {
            bail!("分片缺少唯一评测指标");
        }
        let m = metrics[0];
        let value = m
            .value
            .filter(|v| v.is_finite())
            .context("评测指标缺少有限数值")?;
        samples.push((
            shard.experiment_id.clone(),
            shard.baseline.clone(),
            shard.seed,
            shard.parameters.clone(),
            m.conditions.clone(),
            value,
        ));
        selected.push(shard_ref.clone());
    }
    if seen.len() != manifest.shards.len() || samples.is_empty() {
        bail!("评测分片不完整或没有实际实验数据");
    }
    samples.sort_by_key(|s| {
        (
            s.0.clone(),
            s.1.clone(),
            s.2,
            s.3.to_string(),
            s.4.to_string(),
        )
    });
    let conditions = value!({"aggregation":"arithmetic_mean_over_frozen_shards","metric_definition":definition.definition,"samples":samples.iter().map(|s|value!({"experiment":s.0,"baseline":s.1,"seed":s.2,"parameters":s.3,"conditions":s.4})).collect::<Vec<_>>()});
    let mut seeds = samples.iter().map(|s| s.2).collect::<Vec<_>>();
    seeds.sort();
    seeds.dedup();
    let value = samples
        .iter()
        .map(|s| s.5 / samples.len() as f64)
        .sum::<f64>();
    if !value.is_finite() {
        bail!("聚合评测指标不是有限数值");
    }
    Ok(ValidatedMetric {
        value,
        direction: definition.direction.clone(),
        unit: definition.unit.clone(),
        conditions,
        seeds,
        refs: selected,
    })
}

fn approve_scope_proposal(
    tx: &Connection,
    project: &str,
    proposal_id: &str,
    reason: &str,
) -> Result<()> {
    let mut proposal: Record = read_one(
        tx,
        "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND kind='scope_change_proposal' ORDER BY revision DESC LIMIT 1",
        params![project, proposal_id],
    )?;
    if proposal.body["state"] != "awaiting_user_decision" {
        bail!("范围变更提案已处理或不属于当前状态");
    }
    let previous = ObjectRef {
        id: proposal.id.clone(),
        revision: proposal.revision,
    };
    let latest: u32 = tx.query_row(
        "SELECT coalesce(max(revision),0) FROM records WHERE id=?1",
        [&proposal.id],
        |row| row.get(0),
    )?;
    proposal.revision = latest + 1;
    proposal.body["state"] = Value::String("approved_pending_brief".into());
    proposal.body["decision"] = Value::String("expand_scope".into());
    proposal.body["decision_reason"] = Value::String(reason.into());
    proposal.source_refs.push(previous.clone());
    proposal.created_at = now();
    insert_record(tx, &proposal)?;
    let decision = Record {
        id: new_id(),
        project_id: project.into(),
        run_id: proposal.run_id.clone(),
        branch_id: proposal.branch_id.clone(),
        revision: 1,
        research_revision: proposal.research_revision,
        kind: "scope_change_decision".into(),
        title: "范围变更已批准，等待修订研究描述".into(),
        body: value!({
            "proposal_ref": {"id": proposal.id, "revision": proposal.revision},
            "decision": "expand_scope",
            "reason": reason,
        }),
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![ObjectRef {
            id: proposal.id.clone(),
            revision: proposal.revision,
        }],
        attempt_id: None,
        created_at: now(),
    };
    insert_record(tx, &decision)?;
    event(
        tx,
        Some(project),
        "scope_change_approved",
        &decision.id,
        &value!({"proposal": proposal.id, "reason": reason}),
    )?;
    Ok(())
}

fn apply_branch_state(
    tx: &Connection,
    project: &str,
    id: &str,
    target: &str,
    reason: Option<&str>,
) -> Result<ResearchBranch> {
    let mut branch: ResearchBranch = read_one(
        tx,
        "SELECT data FROM branches WHERE project_id=?1 AND id=?2",
        params![project, id],
    )?;
    let target = match target {
        "active" => BranchStatus::Active,
        "pruned" => BranchStatus::Pruned,
        "merged" => BranchStatus::Merged,
        _ => bail!("不支持的分支状态"),
    };
    match target {
        BranchStatus::Active
            if !matches!(
                branch.status,
                BranchStatus::Proposed | BranchStatus::Blocked
            ) =>
        {
            bail!("只有提议或受阻的分支可以激活");
        }
        BranchStatus::Pruned
            if !matches!(
                branch.status,
                BranchStatus::Proposed | BranchStatus::Active | BranchStatus::Blocked
            ) =>
        {
            bail!("当前分支状态不能剪枝");
        }
        BranchStatus::Merged if branch.status != BranchStatus::Active => {
            bail!("只有进行中的分支可以合并");
        }
        _ => {}
    }
    if target == BranchStatus::Merged && branch.parent_id.is_none() {
        bail!("主线不能合并到自身");
    }
    if target == BranchStatus::Pruned && branch.parent_id.is_none() {
        bail!("主线不能剪枝");
    }
    if target == BranchStatus::Merged {
        if branch.pilot.is_some() {
            bail!("候选探索试验不能直接合并；探索结果需要独立的后续验证");
        }
        let test = branch
            .test_metric
            .context("合并前需要 held-out test 指标")?;
        let trunk = branch.trunk_metric.context("合并前需要主线对照指标")?;
        let margin = branch.merge_margin.unwrap_or(0.0);
        let binding = branch
            .evaluation
            .as_ref()
            .context("合并需要真实结果绑定；手工或 legacy 指标不能作为合并依据")?;
        let actual = validated_metric(
            tx,
            project,
            &binding.held_out_ref,
            Some(id),
            branch.research_revision,
            &binding.metric,
            "validation",
        )?;
        let trunk_record: Record = read_one(
            tx,
            "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3",
            params![project, binding.trunk_ref.id, binding.trunk_ref.revision],
        )?;
        let control = validated_metric(
            tx,
            project,
            &binding.trunk_ref,
            trunk_record.branch_id.as_deref(),
            branch.research_revision,
            &binding.metric,
            "validation",
        )?;
        if actual.value != test
            || control.value != trunk
            || actual.conditions != binding.conditions
            || control.conditions != binding.conditions
            || actual.direction != binding.direction
            || control.direction != binding.direction
            || actual.unit != binding.unit
            || control.unit != binding.unit
        {
            bail!("冻结评测绑定与结果不一致");
        }
        let improved = match binding.direction.as_str() {
            "minimize" => test < trunk - margin,
            "maximize" => test > trunk + margin,
            _ => false,
        };
        if !improved {
            bail!("held-out 指标 {test:.4} 未超过主线 {trunk:.4} 的要求改进 margin {margin:.4}");
        }
        let simulations: i64 = tx.query_row(
            "SELECT count(*) FROM records WHERE project_id=?1 AND branch_id=?2 AND kind='simulation_result'",
            params![project, id],
            |row| row.get(0),
        )?;
        if simulations == 0 {
            bail!("合并前需要该分支的仿真结果，请先关联结果");
        }
        let integrity: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM records WHERE project_id=?1 AND branch_id=?2 AND research_revision=?3 AND kind='integrity_report' AND json_extract(data,'$.body.passed')=1)",
            params![project, id, branch.research_revision],
            |row| row.get(0),
        )?;
        if !integrity {
            bail!("合并前需要该分支通过完整性审计");
        }
    }
    branch.status = target;
    branch.updated_at = now();
    match target {
        BranchStatus::Merged => branch.merge_reason = reason.map(Into::into),
        BranchStatus::Pruned => branch.prune_reason = reason.map(Into::into),
        _ => {}
    }
    tx.execute(
        "UPDATE branches SET status=?3,updated_at=?4,data=?5 WHERE project_id=?1 AND id=?2",
        params![
            project,
            id,
            enum_name(branch.status)?,
            branch.updated_at,
            json(&branch)?
        ],
    )?;
    Ok(branch)
}

fn record_branch_pivot(
    tx: &Connection,
    project: &str,
    branch: &ResearchBranch,
    reason: &str,
) -> Result<()> {
    let at = now();
    let decision = PivotDecision {
        id: new_id(),
        project_id: project.into(),
        kind: if branch.status == BranchStatus::Merged {
            "merge_branch"
        } else {
            "prune_branch"
        }
        .into(),
        target_id: Some(branch.id.clone()),
        choice: branch.status.label().into(),
        reason: reason.into(),
        status: "approved".into(),
        actor: "local_user".into(),
        created_at: at.clone(),
        decided_at: Some(at),
    };
    tx.execute(
        "INSERT INTO pivot_decisions VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            decision.id,
            decision.project_id,
            decision.kind,
            decision.target_id,
            decision.status,
            decision.created_at,
            decision.decided_at,
            json(&decision)?
        ],
    )?;
    event(
        tx,
        Some(project),
        "pivot_decided",
        &decision.id,
        &value!({"kind": decision.kind, "target": decision.target_id, "reason": decision.reason}),
    )?;
    Ok(())
}
