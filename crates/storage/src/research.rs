use super::*;
use serde_json::json as value;

impl Store {
    /// Explicitly closes unknown pure model/evidence tasks after an interrupted
    /// desktop session. External effects (browser, MinerU, SSH, simulation)
    /// remain unknown and cannot be acknowledged through this path.
    pub fn acknowledge_research_unknown(&self, request: &str, project: &str) -> Result<Value> {
        self.mutate(request, |tx| {
            let project_data: Project =
                read_one(tx, "SELECT data FROM projects WHERE id=?1", [project])?;
            let run: ResearchRun = read_one(
                tx,
                "SELECT data FROM runs WHERE id=?1",
                [&project_data.active_run_id],
            )?;
            let mut tasks: Vec<ResearchTask> = read_many(
                tx,
                "SELECT data FROM tasks WHERE project_id=?1 AND run_id=?2 AND status='UNKNOWN'",
                params![project, run.id],
            )?;
            let mut acknowledged = 0u64;
            for task in &mut tasks {
                if !model_task_kind(&task.kind) || external_effect_task(task) {
                    continue;
                }
                let Some(attempt_id) = task.attempt_id.clone() else {
                    continue;
                };
                let mut attempt: TaskAttempt =
                    read_one(tx, "SELECT data FROM attempts WHERE id=?1", [&attempt_id])?;
                if attempt.status != TaskStatus::Unknown {
                    continue;
                }
                task.status = TaskStatus::Failed;
                task.reason =
                    Some("未取得上次模型回执；已显式确认不复用结果，继续时创建新尝试".into());
                task.updated_at = now();
                attempt.status = TaskStatus::Failed;
                attempt.error = task.reason.clone();
                attempt.finished_at = Some(now());
                put_task(tx, task)?;
                tx.execute(
                    "UPDATE attempts SET status='FAILED',data=?2 WHERE id=?1",
                    params![attempt.id, json(&attempt)?],
                )?;
                update_message_state(tx, task, "failed")?;
                event(
                    tx,
                    Some(project),
                    "unknown_acknowledged",
                    &task.id,
                    &value!({"task_kind":task.kind}),
                )?;
                acknowledged += 1;
            }
            if acknowledged == 0 {
                bail!("没有可安全确认的模型任务；外部任务仍需逐项核对");
            }
            let mut run = run;
            run.status = RunStatus::Blocked;
            run.reason = Some(format!(
                "已确认 {} 个模型任务结果未知，继续时重新执行",
                acknowledged
            ));
            put_run(tx, &run)?;
            Ok(value!({"acknowledged":acknowledged}))
        })
    }

    /// Close a single external-effect task whose receipt was never collected.
    /// This is the only path that may mark an external task (SSH/browser/
    /// simulation) as resolved, because the user has inspected the remote
    /// evidence themselves and confirmed there is nothing left to recover.
    /// Refusing to confirm keeps the task UNKNOWN and the run BLOCKED.
    pub fn reconcile_external_unknown(
        &self,
        request: &str,
        project: &str,
        task_id: &str,
        confirmed: bool,
    ) -> Result<Value> {
        self.mutate(request, |tx| {
            let project_data: Project =
                read_one(tx, "SELECT data FROM projects WHERE id=?1", [project])?;
            let run: ResearchRun = read_one(
                tx,
                "SELECT data FROM runs WHERE id=?1",
                [&project_data.active_run_id],
            )?;
            let mut task: ResearchTask =
                read_one(tx, "SELECT data FROM tasks WHERE id=?1", [task_id])?;
            if task.project_id != project || task.run_id != run.id {
                bail!("任务不属于当前项目");
            }
            if task.status != TaskStatus::Unknown {
                bail!("该任务回执已取得，无需核对");
            }
            if !external_effect_task(&task) {
                bail!("该任务不是外部任务，不能在此路径确认");
            }
            if !confirmed {
                bail!("未确认远程证据前不能清除这条外部任务回执");
            }
            let Some(attempt_id) = task.attempt_id.clone() else {
                bail!("任务缺少尝试标识，无法核对回执");
            };
            let mut attempt: TaskAttempt =
                read_one(tx, "SELECT data FROM attempts WHERE id=?1", [&attempt_id])?;
            if attempt.status != TaskStatus::Unknown {
                return Ok(value!({"reconciled":0,"message":"该任务回执已由其他路径取得"}));
            }
            task.status = TaskStatus::Failed;
            task.reason = Some(
                "用户已核对远端证据，确认无可恢复结果；继续时重新执行这一步".into(),
            );
            task.updated_at = now();
            attempt.status = TaskStatus::Failed;
            attempt.error = task.reason.clone();
            attempt.finished_at = Some(now());
            put_task(tx, &task)?;
            tx.execute(
                "UPDATE attempts SET status='FAILED',data=?2 WHERE id=?1",
                params![attempt.id, json(&attempt)?],
            )?;
            update_message_state(tx, &task, "failed")?;
            event(
                tx,
                Some(project),
                "external_unknown_reconciled",
                &task.id,
                &value!({"task_kind":task.kind,"stage":enum_name(task.stage)?}),
            )?;
            let mut run = run;
            run.status = RunStatus::Blocked;
            run.recovery_pending = false;
            run.reason = Some("外部任务回执已核对，等待继续".into());
            put_run(tx, &run)?;
            Ok(value!({"reconciled":1,"task_id":task_id}))
        })
    }

    pub fn resolve_scope_change(
        &self,
        request: &str,
        project_id: &str,
        proposal_ref: &ObjectRef,
        accept: bool,
        reason: &str,
    ) -> Result<Value> {
        if accept {
            bail!("接受边界变更需要先通过修订研究条件保存新的用户目标");
        }
        if reason.trim().is_empty() {
            bail!("拒绝边界变更需要说明仍遵守原始目标");
        }
        self.mutate(request, |tx| {
            let project: Project = read_one(
                tx,
                "SELECT data FROM projects WHERE id=?1",
                [project_id],
            )?;
            let mut run: ResearchRun =
                read_one(tx, "SELECT data FROM runs WHERE id=?1", [&project.active_run_id])?;
            let proposal: Record = read_one(
                tx,
                "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3",
                params![project_id, proposal_ref.id, proposal_ref.revision],
            )?;
            if proposal.kind != "scope_change_proposal"
                || proposal.research_revision != run.research_revision
                || proposal.body["state"] != "awaiting_user_decision"
            {
                bail!("边界建议不存在、已处理或不属于当前研究修订");
            }
            let attempt_id = proposal
                .attempt_id
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("边界建议缺少来源任务"))?;
            let source_attempt: TaskAttempt =
                read_one(tx, "SELECT data FROM attempts WHERE id=?1", [attempt_id])?;
            let mut source_task: ResearchTask = read_one(
                tx,
                "SELECT data FROM tasks WHERE id=?1",
                [&source_attempt.task_id],
            )?;
            if source_task.project_id != project_id
                || source_task.run_id != run.id
                || source_task.research_revision != run.research_revision
                || source_task.kind != "stage"
                || source_task.status != TaskStatus::Failed
                || source_attempt.status != TaskStatus::Failed
            {
                bail!("边界建议的来源任务尚未安全停止，不能重排研究路线");
            }
            if in_flight_count(tx, &run.id)? != 0 {
                bail!("仍有任务在执行或状态未知，不能重排研究路线");
            }
            let restart_stage = source_task.stage;
            let latest_revision: u32 = tx.query_row(
                "SELECT coalesce(max(revision),0) FROM records WHERE id=?1",
                [&proposal.id],
                |row| row.get(0),
            )?;
            let mut resolved = proposal.clone();
            resolved.revision = latest_revision + 1;
            resolved.body["state"] = Value::String("rejected".into());
            resolved.body["decision"] = Value::String("keep_original_scope".into());
            resolved.body["decision_reason"] = Value::String(reason.into());
            resolved.source_refs.push(ObjectRef {
                id: proposal.id.clone(),
                revision: proposal.revision,
            });
            resolved.created_at = now();
            insert_record(tx, &resolved)?;
            let decision = Record {
                id: new_id(),
                project_id: project_id.into(),
                run_id: Some(run.id.clone()),
                branch_id: proposal.branch_id.clone(),
                revision: 1,
                research_revision: run.research_revision,
                kind: "scope_change_decision".into(),
                title: "保持用户原始研究目标".into(),
                body: value!({
                    "proposal_ref": proposal_ref,
                    "decision": "rejected",
                    "reason": reason,
                    "original_brief": project.brief,
                }),
                evidence_kind: EvidenceKind::Inference,
                applicability: Applicability::Current,
                source_refs: vec![proposal_ref.clone(), ObjectRef { id: resolved.id.clone(), revision: resolved.revision }],
                attempt_id: None,
                created_at: now(),
            };
            insert_record(tx, &decision)?;
            // Keeping the original scope must not bump the research revision or
            // restart ideation: re-queue the failed stage task so the current
            // stage resumes with the proposal recorded as declined. The stage
            // prompt dedupes re-raising the same proposal.
            let resume_reason = format!("用户拒绝范围变更，保持原始研究目标，从当前阶段继续：{reason}");
            source_task.status = TaskStatus::Queued;
            source_task.reason = Some(resume_reason);
            source_task.attempt_id = None;
            source_task.updated_at = now();
            if let Some(input) = source_task.input.as_object_mut() {
                input.remove("resume_after");
            }
            put_task(tx, &source_task)?;
            run.status = RunStatus::Running;
            run.reason = Some(format!(
                "用户选择保留原始研究目标，正在从「{}」继续",
                restart_stage.label()
            ));
            run.updated_at = now();
            put_run(tx, &run)?;
            event(
                tx,
                Some(project_id),
                "scope_change_decided",
                &decision.id,
                &value!({"decision":"rejected","proposal":proposal_ref,"restart_stage":restart_stage,"resume_task":source_task.id}),
            )?;
            Ok(value!({
                "decision": "rejected",
                "proposal": ObjectRef { id: resolved.id, revision: resolved.revision },
                "record": ObjectRef { id: decision.id, revision: decision.revision },
                "restart_stage": restart_stage,
                "resume_task": source_task.id,
            }))
        })
    }
    pub fn attempt(&self, id: &str) -> Result<TaskAttempt> {
        read_one(
            &*self.lock()?,
            "SELECT data FROM attempts WHERE id=?1",
            [id],
        )
    }

    pub fn set_external_receipt(&self, attempt_id: &str, receipt: &Value) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut attempt: TaskAttempt =
            read_one(&tx, "SELECT data FROM attempts WHERE id=?1", [attempt_id])?;
        attempt.external_id = Some(json(receipt)?);
        tx.execute(
            "UPDATE attempts SET data=?2 WHERE id=?1",
            params![attempt_id, json(&attempt)?],
        )?;
        event(
            &tx,
            Some(&attempt.project_id),
            "external_receipt",
            attempt_id,
            &value!({"service":receipt["service"]}),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn claim_parse_recovery(&self) -> Result<Option<(ResearchTask, TaskAttempt)>> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let candidates: Vec<ResearchTask> = read_many(
            &tx,
            "SELECT data FROM tasks WHERE status='UNKNOWN' AND kind='parse_paper' ORDER BY created_at",
            [],
        )?;
        for mut task in candidates {
            let run: ResearchRun =
                read_one(&tx, "SELECT data FROM runs WHERE id=?1", [&task.run_id])?;
            if run.handed_off || run.owner_id != self.instance_id {
                continue;
            }
            let Some(id) = &task.attempt_id else {
                continue;
            };
            let mut attempt: TaskAttempt =
                read_one(&tx, "SELECT data FROM attempts WHERE id=?1", [id])?;
            let receipt = attempt
                .external_id
                .as_ref()
                .and_then(|s| serde_json::from_str::<Value>(s).ok());
            let resumable = receipt.as_ref().is_some_and(|r| {
                (r["service"] == "oxr" && r.get("task_id").and_then(Value::as_str).is_some())
                    || (r["service"] == "mineru" && r.get("jobs").is_some())
            });
            if !resumable {
                continue;
            }
            task.status = TaskStatus::Running;
            task.reason = Some("按原批次核对解析任务".into());
            task.updated_at = now();
            attempt.status = TaskStatus::Running;
            attempt.error = None;
            put_task(&tx, &task)?;
            tx.execute(
                "UPDATE attempts SET status='RUNNING',data=?2 WHERE id=?1",
                params![attempt.id, json(&attempt)?],
            )?;
            tx.commit()?;
            return Ok(Some((task, attempt)));
        }
        Ok(None)
    }

    pub fn enqueue_manual_task(
        &self,
        request: &str,
        project_id: &str,
        kind: &str,
        input: Value,
    ) -> Result<Value> {
        self.mutate(request, |tx| {
            let project: Project =
                read_one(tx, "SELECT data FROM projects WHERE id=?1", [project_id])?;
            let run: ResearchRun = read_one(
                tx,
                "SELECT data FROM runs WHERE id=?1",
                [&project.active_run_id],
            )?;
            if (project.archived && kind!="export_project") || run.handed_off || run.owner_id != self.instance_id {
                bail!("当前项目不能派发任务，请检查归档与调度权状态");
            }
            if kind=="parse_paper" {
                let duplicate:Option<String>=tx.query_row("SELECT id FROM tasks WHERE project_id=?1 AND kind='parse_paper' AND json_extract(data,'$.input.artifact_id')=?2 AND status IN ('QUEUED','DISPATCHING','RUNNING','UNKNOWN') LIMIT 1",params![project_id,input["artifact_id"].as_str()],|r|r.get(0)).optional()?;
                if let Some(id)=duplicate {return Ok(serde_json::to_value(CommandReceipt{request_id:request.into(),state:"queued".into(),message:"此论文已有解析任务，继续使用原任务".into(),object_id:Some(id)})?);}
            }
            if kind=="propose_directions" {
                let duplicate:Option<String>=tx.query_row("SELECT id FROM tasks WHERE project_id=?1 AND kind='propose_directions' AND status IN ('QUEUED','DISPATCHING','RUNNING') LIMIT 1",params![project_id],|r|r.get(0)).optional()?;
                if let Some(id)=duplicate {return Ok(serde_json::to_value(CommandReceipt{request_id:request.into(),state:"queued".into(),message:"研究方向分析正在排队或生成中，继续使用原任务".into(),object_id:Some(id)})?);}
            }
            let id = new_id();
            let branch_id = input
                .get("branch_id")
                .and_then(Value::as_str)
                .map(str::to_owned);
            insert_task(
                tx,
                &ResearchTask {
                    id: id.clone(),
                    project_id: project_id.into(),
                    run_id: run.id,
                    branch_id,
                    research_revision: project.revision,
                    stage: match kind {
                        "parse_paper" => Stage::PaperIngestion,
                        "literature_search" => Stage::LiteratureVerification,
                        "propose_directions" => Stage::IdeaGeneration,
                        _ => run.stage,
                    },
                    kind: kind.into(),
                    status: TaskStatus::Queued,
                    input,
                    dependencies: vec![],
                    created_at: now(),
                    updated_at: now(),
                    reason: None,
                    attempt_id: None,
                },
            )?;
            event(
                tx,
                Some(project_id),
                "task_queued",
                &id,
                &value!({"kind":kind}),
            )?;
            Ok(serde_json::to_value(CommandReceipt {
                request_id: request.into(),
                state: "queued".into(),
                message: "任务已加入队列".into(),
                object_id: Some(id),
            })?)
        })
    }
    /// Existing callers keep this shape; the default mode comes from settings,
    /// so it has exactly one source of truth. The Desk composer uses
    /// `create_project_with_mode` for the user's explicit choice.
    pub fn create_project(&self, request: &str, title: &str, brief: &str) -> Result<Value> {
        let default_mode = self.settings()?.run_mode_for_new_project;
        self.create_project_with_mode(request, title, brief, default_mode)
    }

    pub fn create_project_with_mode(
        &self,
        request: &str,
        title: &str,
        brief: &str,
        run_mode: RunMode,
    ) -> Result<Value> {
        let title = title.trim();
        let brief = brief.trim();
        if title.is_empty() || title.chars().count() > 160 || brief.is_empty() {
            bail!("请填写项目名称与研究描述，名称不超过 160 字");
        }
        self.mutate(request, |tx| {
            let at = now();
            let project_id = new_id();
            let run_id = new_id();
            let project = Project {
                id: project_id.clone(),
                title: title.into(),
                brief: brief.into(),
                revision: 1,
                created_at: at.clone(),
                updated_at: at.clone(),
                archived: false,
                active_run_id: run_id.clone(),
                run_mode,
            };
            let run = ResearchRun {
                id: run_id.clone(),
                project_id: project_id.clone(),
                research_revision: 1,
                stage: Stage::ProjectIntake,
                status: RunStatus::Paused,
                reason: Some("项目已创建，可以添加论文并开始研究".into()),
                outcome: None,
                iteration_count: 0,
                created_at: at.clone(),
                updated_at: at.clone(),
                owner_id: self.instance_id.clone(),
                owner_generation: 1,
                handed_off: false,
                recovery_pending: false,
                usage: Usage::default(),
            };
            tx.execute(
                "INSERT INTO projects VALUES (?1,?2,1,0,?3,?4)",
                params![project.id, project.title, at, json(&project)?],
            )?;
            tx.execute(
                "INSERT INTO runs VALUES (?1,?2,?3,?4,1,?5,?6)",
                params![
                    run.id,
                    project.id,
                    enum_name(run.status)?,
                    enum_name(run.stage)?,
                    at,
                    json(&run)?
                ],
            )?;
            let revision = ResearchRevision {
                id: new_id(),
                project_id: project_id.clone(),
                number: 1,
                previous: 0,
                source_message_id: None,
                reason: "创建项目".into(),
                brief: brief.into(),
                changed_objects: vec![],
                affected_stages: vec![Stage::ProjectIntake],
                impact_state: "applied".into(),
                created_at: at.clone(),
            };
            tx.execute(
                "INSERT INTO revisions VALUES (?1,?2,1,?3)",
                params![revision.id, project_id, json(&revision)?],
            )?;
            let message = ChatMessage {
                id: new_id(),
                project_id: project_id.clone(),
                run_id: Some(run_id.clone()),
                role: "user".into(),
                content: brief.into(),
                stage: Some(Stage::ProjectIntake),
                attachments: vec![],
                command_id: Some(request.into()),
                task_id: None,
                state: "saved".into(),
                created_at: at.clone(),
            };
            insert_message(tx, &message)?;
            let root_branch = ResearchBranch {
                id: format!("root-{project_id}"),
                project_id: project_id.clone(),
                run_id,
                parent_id: None,
                title: "主线".into(),
                hypothesis: brief.into(),
                falsifier: String::new(),
                status: BranchStatus::Active,
                research_revision: 1,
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
                updated_at: at.clone(),
            };
            tx.execute(
                "INSERT INTO branches VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
                params![
                    root_branch.id,
                    root_branch.project_id,
                    root_branch.run_id,
                    root_branch.parent_id,
                    enum_name(root_branch.status)?,
                    root_branch.created_at,
                    root_branch.updated_at,
                    json(&root_branch)?
                ],
            )?;
            event(
                tx,
                Some(&project_id),
                "project_created",
                &project_id,
                &value!({"revision":1}),
            )?;
            Ok(serde_json::to_value(project)?)
        })
    }

    pub fn archive_project(&self, request: &str, id: &str, archived: bool) -> Result<Value> {
        self.mutate(request, |tx| {
            let mut project: Project = read_one(tx, "SELECT data FROM projects WHERE id=?1", [id])?;
            let run: ResearchRun = read_one(
                tx,
                "SELECT data FROM runs WHERE id=?1",
                [&project.active_run_id],
            )?;
            let in_flight = in_flight_count(tx, &run.id)?;
            if archived
                && (in_flight > 0
                    || matches!(
                        run.status,
                        RunStatus::Running | RunStatus::Queued | RunStatus::CancelRequested
                    ))
            {
                bail!("先暂停或取消研究并核对在途任务，再归档项目");
            }
            project.archived = archived;
            project.updated_at = now();
            tx.execute(
                "UPDATE projects SET archived=?2,updated_at=?3,data=?4 WHERE id=?1",
                params![id, archived, project.updated_at, json(&project)?],
            )?;
            event(
                tx,
                Some(id),
                "project_updated",
                id,
                &value!({"archived":archived}),
            )?;
            Ok(serde_json::to_value(project)?)
        })
    }

    pub fn control_run(
        &self,
        request: &str,
        project_id: &str,
        action: RunControl,
    ) -> Result<Value> {
        self.mutate(request, |tx| {
            let project: Project =
                read_one(tx, "SELECT data FROM projects WHERE id=?1", [project_id])?;
            let mut run: ResearchRun = read_one(
                tx,
                "SELECT data FROM runs WHERE id=?1",
                [&project.active_run_id],
            )?;
            if project.archived {
                bail!("项目已归档，请先恢复项目");
            }
            if run.handed_off || run.owner_id != self.instance_id {
                bail!("此运行的调度权不属于本机，需要完成接管核对");
            }
            if !run.status.can_control(action) {
                bail!("当前状态不支持此操作");
            }
            match action {
                RunControl::Start | RunControl::Resume => {
                    let unknown: i64 = tx.query_row(
                        "SELECT count(*) FROM tasks WHERE run_id=?1 AND status='UNKNOWN'",
                        [&run.id],
                        |r| r.get(0),
                    )?;
                    if unknown > 0 {
                        bail!("仍有执行结果未知的任务，请先核对任务回执");
                    }
                    run.status = RunStatus::Queued;
                    run.recovery_pending = false;
                    run.reason = Some("等待项目运行名额".into());
                    let failed:Vec<ResearchTask>=read_many(tx,"SELECT data FROM tasks WHERE run_id=?1 AND revision=?2 AND status='FAILED' AND kind!='chat'",params![run.id,run.research_revision])?;
                    for mut failed in failed {
                        if failed.kind == "idea_evolution" || failed.input["manual_candidate_review"] == true {
                            continue;
                        }
                        failed.status=TaskStatus::Queued;failed.reason=Some("用户请求继续，创建新的执行尝试".into());failed.updated_at=now();put_task(tx,&failed)?;
                    }
                    tx.execute(
                        "UPDATE runs SET queued_at=?2 WHERE id=?1",
                        params![run.id, now()],
                    )?;
                }
                RunControl::Pause => {
                    run.status = RunStatus::Paused;
                    run.reason = Some("用户暂停；在途结果继续保存".into());
                }
                RunControl::Cancel => {
                    run.status = if in_flight_count(tx, &run.id)? == 0 {
                        RunStatus::Cancelled
                    } else {
                        RunStatus::CancelRequested
                    };
                    run.reason = Some("用户取消研究".into());
                    let mut tasks: Vec<ResearchTask> = read_many(
                        tx,
                        "SELECT data FROM tasks WHERE run_id=?1 AND status='QUEUED'",
                        [&run.id],
                    )?;
                    for task in &mut tasks {
                        task.status = TaskStatus::Cancelled;
                        task.reason = run.reason.clone();
                        task.updated_at = now();
                        put_task(tx, task)?;
                        if let Some(id)=&task.attempt_id{
                            tx.execute("UPDATE attempts SET status='CANCELLED',data=json_set(data,'$.status','CANCELLED') WHERE id=?1 AND status='QUEUED'",[id])?;
                        }
                    }
                }
            }
            run.updated_at = now();
            put_run(tx, &run)?;
            event(
                tx,
                Some(project_id),
                "run_changed",
                &run.id,
                &value!({"status":run.status,"reason":run.reason}),
            )?;
            Ok(serde_json::to_value(CommandReceipt {
                request_id: request.into(),
                state: enum_name(run.status)?,
                message: run.reason.clone().unwrap_or_default(),
                object_id: Some(run.id),
            })?)
        })
    }

    pub fn send_message(
        &self,
        request: &str,
        project_id: &str,
        content: &str,
        stage: Option<Stage>,
        attachments: Vec<ObjectRef>,
    ) -> Result<Value> {
        if content.trim().is_empty() {
            bail!("消息不能为空");
        }
        self.mutate(request,|tx| {
            let project: Project=read_one(tx,"SELECT data FROM projects WHERE id=?1",[project_id])?;
            let run: ResearchRun=read_one(tx,"SELECT data FROM runs WHERE id=?1",[&project.active_run_id])?;
            for attachment in &attachments {
                let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM artifacts WHERE project_id=?1 AND id=?2 AND revision=?3 UNION ALL SELECT 1 FROM records WHERE project_id=?1 AND id=?2 AND revision=?3)",params![project_id,attachment.id,attachment.revision],|r|r.get(0))?;
                if !exists {bail!("附件不属于当前项目或指定版本不存在");}
            }
            let task_id=new_id(); let message_id=new_id(); let at=now();
            let message=ChatMessage{id:message_id.clone(),project_id:project_id.into(),run_id:Some(run.id.clone()),role:"user".into(),content:content.into(),stage,
                attachments:attachments.clone(),command_id:Some(request.into()),task_id:Some(task_id.clone()),state:"queued".into(),created_at:at.clone()};
            insert_message(tx,&message)?;
            let task=ResearchTask{id:task_id.clone(),project_id:project_id.into(),run_id:run.id,branch_id:None,research_revision:project.revision,stage:stage.unwrap_or(run.stage),kind:"chat".into(),status:TaskStatus::Queued,
                input:value!({"message_id":message_id,"content":content,"attachments":attachments}),dependencies:vec![],created_at:at.clone(),updated_at:at,reason:None,attempt_id:None};
            insert_task(tx,&task)?;
            event(tx,Some(project_id),"message_created",&message_id,&value!({"task_id":task_id}))?;
            Ok(serde_json::to_value(CommandReceipt{request_id:request.into(),state:"queued".into(),message:"消息已保存，等待研究助手处理".into(),object_id:Some(task_id)})?)
        })
    }

    pub fn revise_brief(
        &self,
        request: &str,
        project_id: &str,
        brief: &str,
        reason: &str,
    ) -> Result<Value> {
        if brief.trim().is_empty() || reason.trim().is_empty() {
            bail!("修订内容与原因不能为空");
        }
        self.mutate(request,|tx| {
            let mut project: Project=read_one(tx,"SELECT data FROM projects WHERE id=?1",[project_id])?;
            let mut run: ResearchRun=read_one(tx,"SELECT data FROM runs WHERE id=?1",[&project.active_run_id])?;
            let previous=project.revision; project.revision+=1; project.brief=brief.into(); project.updated_at=now();
            let rev=ResearchRevision{id:new_id(),project_id:project_id.into(),number:project.revision,previous,
                source_message_id:None,reason:reason.into(),brief:brief.into(),changed_objects:vec![],affected_stages:vec![],impact_state:"pending_analysis".into(),created_at:now()};
            tx.execute("INSERT INTO revisions VALUES (?1,?2,?3,?4)",params![rev.id,project_id,rev.number,json(&rev)?])?;
            tx.execute("UPDATE projects SET revision=?2,updated_at=?3,data=?4 WHERE id=?1",params![project_id,project.revision,project.updated_at,json(&project)?])?;
            // No new dependent work is admitted until semantic and dependency impact is resolved.
            let mut records: Vec<Record> = read_many(tx,"SELECT data FROM records WHERE project_id=?1 AND applicability='current' AND kind NOT IN ('source_paper','search_trace','model_trace')",[project_id])?;
            for record in &mut records {
                record.applicability=Applicability::NeedsReview;
                tx.execute("UPDATE records SET applicability='needs_review',data=?3 WHERE id=?1 AND revision=?2",params![record.id,record.revision,json(record)?])?;
            }
            let mut queued: Vec<ResearchTask>=read_many(tx,"SELECT data FROM tasks WHERE run_id=?1 AND status='QUEUED' AND kind!='chat'",[&run.id])?;
            for task in &mut queued {task.status=TaskStatus::Superseded;task.reason=Some(format!("等待修订 {} 的影响分析",project.revision));put_task(tx,task)?;}
            let task=ResearchTask{id:new_id(),project_id:project_id.into(),run_id:run.id.clone(),branch_id:None,research_revision:project.revision,
                stage:run.stage,kind:"revision_impact".into(),status:TaskStatus::Queued,input:value!({"revision_id":rev.id,"reason":reason,"previous":previous}),
                dependencies:vec![],created_at:now(),updated_at:now(),reason:None,attempt_id:None};
            insert_task(tx,&task)?;
            run.research_revision=project.revision;run.outcome=None;run.updated_at=now();run.reason=Some("研究条件已修订，等待影响分析".into());
            if matches!(run.status,RunStatus::Closed|RunStatus::Cancelled|RunStatus::Failed) {run.status=RunStatus::Paused;}
            put_run(tx,&run)?;
            event(tx,Some(project_id),"research_revised",&rev.id,&value!({"revision":project.revision}))?;
            Ok(serde_json::to_value(rev)?)
        })
    }

    pub fn admit_projects(&self, max: usize) -> Result<Vec<ResearchRun>> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        // Paused, blocked, or cancelling runs with unresolved work continue to occupy a slot.
        // Occupancy is counted per project: admitting a queued run of a project that
        // already occupies a slot (for example after a manual recheck) adds no new
        // project and must not deadlock against its own in-flight work.
        let occupied: std::collections::BTreeSet<String> = read_many::<String, _>(
            &tx,
            "SELECT DISTINCT json_quote(r.project_id) FROM runs r WHERE r.status='RUNNING' OR EXISTS(SELECT 1 FROM tasks t WHERE t.run_id=r.id AND t.kind!='chat' AND t.status IN ('DISPATCHING','RUNNING','UNKNOWN','CANCEL_REQUESTED'))",
            [],
        )?
        .into_iter()
        .collect();
        let mut slots = occupied.len();
        let mut queued: Vec<ResearchRun> = read_many(
            &tx,
            "SELECT r.data FROM runs r JOIN projects p ON p.id=r.project_id WHERE r.status='QUEUED' AND p.archived=0 ORDER BY r.queued_at",
            [],
        )?;
        let mut admitted = vec![];
        for run in &mut queued {
            let already_occupies = occupied.contains(&run.project_id);
            if !already_occupies && slots >= max {
                // Earlier queued projects may be waiting for a slot, but a later
                // run of an occupying project adds no new project and can proceed.
                continue;
            }
            if run.owner_id != self.instance_id || run.handed_off {
                continue;
            }
            if !already_occupies {
                slots += 1;
            }
            run.status = RunStatus::Running;
            run.reason = None;
            run.updated_at = now();
            put_run(&tx, run)?;
            event(
                &tx,
                Some(&run.project_id),
                "run_admitted",
                &run.id,
                &value!({"status":run.status}),
            )?;
            admitted.push(run.clone());
        }
        tx.commit()?;
        Ok(admitted)
    }

    pub fn active_runs(&self) -> Result<Vec<ResearchRun>> {
        read_many(
            &*self.lock()?,
            "SELECT data FROM runs WHERE status='RUNNING'",
            [],
        )
    }

    /// Collapse duplicate queued pure-model work before it can be claimed.
    /// This also redirects dependency edges, so a parent waiting on a newer
    /// duplicate continues to wait on the surviving task.
    pub fn deduplicate_queued_model_tasks(&self, run_id: &str) -> Result<usize> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let tasks: Vec<ResearchTask> = read_many(
            &tx,
            "SELECT data FROM tasks WHERE run_id=?1 AND status='QUEUED' AND kind IN ('stage','revision_impact','document_review','evidence_extract','idea_batch','idea_search','idea_novelty','idea_debate','novelty_review') ORDER BY created_at,rowid",
            [run_id],
        )?;
        let mut kept: std::collections::HashMap<
            (Option<String>, u32, Stage, String, String),
            String,
        > = std::collections::HashMap::new();
        let mut redirects: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        for task in &tasks {
            let key = (
                task.branch_id.clone(),
                task.research_revision,
                task.stage,
                task.kind.clone(),
                serde_json::to_string(&task.input)?,
            );
            if let Some(existing) = kept.get(&key) {
                redirects.insert(task.id.clone(), existing.clone());
            } else {
                kept.insert(key, task.id.clone());
            }
        }
        for (duplicate, survivor) in &redirects {
            tx.execute(
                "INSERT OR IGNORE INTO task_dependencies(task_id,depends_on) SELECT task_id,?2 FROM task_dependencies WHERE depends_on=?1",
                params![duplicate, survivor],
            )?;
            tx.execute(
                "DELETE FROM task_dependencies WHERE depends_on=?1",
                [duplicate],
            )?;
        }

        let mut all_tasks: Vec<ResearchTask> =
            read_many(&tx, "SELECT data FROM tasks WHERE run_id=?1", [run_id])?;
        let resolve = |id: &str| {
            let mut current = id.to_owned();
            while let Some(next) = redirects.get(&current) {
                if next == &current {
                    break;
                }
                current = next.clone();
            }
            current
        };
        let duplicate_ids = redirects
            .keys()
            .cloned()
            .collect::<std::collections::HashSet<_>>();
        let mut merged_dependencies: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        for task in &tasks {
            if let Some(survivor) = redirects.get(&task.id) {
                merged_dependencies
                    .entry(resolve(survivor))
                    .or_default()
                    .extend(task.dependencies.iter().cloned());
            }
        }
        for (duplicate, survivor) in &redirects {
            let survivor = resolve(survivor);
            tx.execute(
                "INSERT OR IGNORE INTO task_dependencies(task_id,depends_on) SELECT ?2,depends_on FROM task_dependencies WHERE task_id=?1",
                params![duplicate, survivor],
            )?;
        }
        for task in &mut all_tasks {
            let mut changed = false;
            if let Some(extra) = merged_dependencies.get(&task.id) {
                for dependency in extra {
                    let resolved = resolve(dependency);
                    if !task.dependencies.contains(&resolved) {
                        task.dependencies.push(resolved);
                        changed = true;
                    }
                }
            }
            for dependency in &mut task.dependencies {
                let resolved = resolve(dependency);
                if resolved != *dependency {
                    *dependency = resolved;
                    changed = true;
                }
            }
            task.dependencies.sort();
            task.dependencies.dedup();
            if duplicate_ids.contains(&task.id) {
                task.status = TaskStatus::Superseded;
                task.reason = Some("相同输入的排队模型任务已合并".into());
                task.updated_at = now();
                if let Some(attempt_id) = task.attempt_id.clone() {
                    let mut attempt: TaskAttempt =
                        read_one(&tx, "SELECT data FROM attempts WHERE id=?1", [&attempt_id])?;
                    if attempt.status == TaskStatus::Queued {
                        attempt.status = TaskStatus::Superseded;
                        attempt.error = task.reason.clone();
                        attempt.finished_at = Some(now());
                        tx.execute(
                            "UPDATE attempts SET status='SUPERSEDED',data=?2 WHERE id=?1",
                            params![attempt.id, json(&attempt)?],
                        )?;
                    }
                }
                changed = true;
            }
            if changed {
                put_task(&tx, task)?;
            }
        }
        // A stage task that was superseded after publishing children can leave
        // a queued child without an incoming dependency. Reattach such work
        // to the surviving active stage before claiming it.
        let stage_id = all_tasks
            .iter()
            .find(|task| {
                task.kind == "stage"
                    && matches!(
                        task.status,
                        TaskStatus::Queued
                            | TaskStatus::Dispatching
                            | TaskStatus::Running
                            | TaskStatus::Unknown
                    )
            })
            .map(|task| task.id.clone());
        if let Some(stage_id) = stage_id {
            let orphan_ids: Vec<String> = all_tasks
                .iter()
                .filter(|task| {
                    task.status == TaskStatus::Queued
                        && task.input["manual_candidate_review"] != true
                        && matches!(
                            task.kind.as_str(),
                            "document_review"
                                | "evidence_extract"
                                | "idea_batch"
                                | "idea_search"
                                | "idea_novelty"
                                | "idea_debate"
                                | "novelty_review"
                        )
                        && task.id != stage_id
                })
                .filter_map(|task| {
                    let has_parent: bool = tx
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM task_dependencies WHERE depends_on=?1)",
                            [&task.id],
                            |row| row.get(0),
                        )
                        .ok()?;
                    (!has_parent).then_some(task.id.clone())
                })
                .collect();
            if !orphan_ids.is_empty() {
                if let Some(stage) = all_tasks.iter_mut().find(|task| task.id == stage_id) {
                    for orphan_id in &orphan_ids {
                        if !stage.dependencies.contains(orphan_id) {
                            stage.dependencies.push(orphan_id.clone());
                        }
                        tx.execute(
                            "INSERT OR IGNORE INTO task_dependencies(task_id,depends_on) VALUES (?1,?2)",
                            params![stage.id, orphan_id],
                        )?;
                    }
                    stage.dependencies.sort();
                    stage.dependencies.dedup();
                    stage.updated_at = now();
                    put_task(&tx, stage)?;
                }
            }
        }
        tx.commit()?;
        Ok(redirects.len())
    }

    pub fn ensure_stage_task(&self, run: &ResearchRun, input: Value) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let current: ResearchRun = read_one(&tx, "SELECT data FROM runs WHERE id=?1", [&run.id])?;
        if current.status != RunStatus::Running
            || current.handed_off
            || current.owner_id != self.instance_id
            || current.research_revision != run.research_revision
            || current.stage != run.stage
        {
            return Ok(());
        }
        let exists: bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM tasks WHERE run_id=?1 AND revision=?2 AND stage=?3 AND json_extract(data,'$.branch_id') IS NULL AND kind='stage' AND status IN ('QUEUED','DISPATCHING','RUNNING','UNKNOWN','SUCCEEDED','FAILED'))",params![run.id,run.research_revision,enum_name(run.stage)?],|r|r.get(0))?;
        let pending_impact:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM tasks WHERE run_id=?1 AND kind='revision_impact' AND status!='SUCCEEDED' AND revision=?2)",params![run.id,run.research_revision],|r|r.get(0))?;
        if !exists && !pending_impact {
            let branch_id = None;
            insert_task(
                &tx,
                &ResearchTask {
                    id: new_id(),
                    project_id: run.project_id.clone(),
                    run_id: run.id.clone(),
                    branch_id,
                    research_revision: run.research_revision,
                    stage: run.stage,
                    kind: "stage".into(),
                    status: TaskStatus::Queued,
                    input,
                    dependencies: vec![],
                    created_at: now(),
                    updated_at: now(),
                    reason: None,
                    attempt_id: None,
                },
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn claim_task(&self) -> Result<Option<(ResearchTask, TaskAttempt)>> {
        self.claim_task_kind(false)
    }
    pub fn claim_local_task(&self) -> Result<Option<(ResearchTask, TaskAttempt)>> {
        self.claim_task_kind(true)
    }
    fn claim_task_kind(&self, local_only: bool) -> Result<Option<(ResearchTask, TaskAttempt)>> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let candidates: Vec<ResearchTask> = read_many(
            &tx,
            "SELECT t.data FROM tasks t JOIN runs r ON r.id=t.run_id JOIN projects p ON p.id=t.project_id WHERE t.status='QUEUED' AND coalesce(json_extract(t.data,'$.input.resume_after'),'')<=?3 AND json_extract(r.data,'$.owner_id')=?2 AND coalesce(json_extract(r.data,'$.handed_off'),0)=0 AND (p.archived=0 OR t.kind='export_project') AND ((t.kind IN ('chat','literature_search','parse_paper','propose_directions','export_project','browser_action','recheck_stage','paper_acquire','idea_evolution') AND coalesce(json_extract(t.data,'$.input.automatic'),0)=0) OR (t.kind IN ('paper_full_text','document_review','evidence_extract') AND t.revision=r.revision AND (json_extract(t.data,'$.input.retry_token') IS NOT NULL OR json_extract(t.data,'$.input.retry.action') IS NOT NULL)) OR r.status='RUNNING') AND (?1=0 OR t.kind IN ('export_project','browser_action','recheck_stage') OR (t.kind='chat' AND json_extract(t.data,'$.input.content') IN ('当前进度','查看进度','进度','暂停研究','继续研究','取消研究','开始研究'))) AND NOT EXISTS(SELECT 1 FROM task_dependencies d JOIN tasks dep ON dep.id=d.depends_on WHERE d.task_id=t.id AND dep.status!='SUCCEEDED' AND NOT (t.kind='paper_full_text' AND (json_extract(t.data,'$.input.retry_token') IS NOT NULL OR json_extract(t.data,'$.input.retry.action') IS NOT NULL) AND dep.status IN ('FAILED','CANCELLED','SUPERSEDED'))) ORDER BY CASE WHEN t.kind IN ('chat','export_project') THEN 0 ELSE 1 END,t.created_at LIMIT 1",
            params![local_only, self.instance_id, now()],
        )?;
        let Some(mut task) = candidates.into_iter().next() else {
            return Ok(None);
        };
        let run: ResearchRun = read_one(&tx, "SELECT data FROM runs WHERE id=?1", [&task.run_id])?;
        if run.handed_off || run.owner_id != self.instance_id {
            return Ok(None);
        }
        task.status = TaskStatus::Running;
        task.updated_at = now();
        if let Some(id) = task.attempt_id.clone() {
            let mut previous: TaskAttempt =
                read_one(&tx, "SELECT data FROM attempts WHERE id=?1", [&id])?;
            let settings_revision = read_one::<Settings, _>(
                &tx,
                "SELECT data FROM settings ORDER BY revision DESC LIMIT 1",
                [],
            )?
            .revision;
            let frozen_revision = previous.input["_settings"]["revision"].as_u64();
            if previous.status == TaskStatus::Queued
                && model_task_kind(&task.kind)
                && frozen_revision != Some(settings_revision as u64)
            {
                // A service-waited model attempt is safe to replace after a
                // route revision; external-effect tasks retain their frozen
                // contract and are deliberately excluded here.
                let reason = "模型路由已更新；旧排队尝试不复用，按新配置创建执行尝试";
                previous.status = TaskStatus::Superseded;
                previous.error = Some(reason.into());
                previous.finished_at = Some(now());
                tx.execute(
                    "UPDATE attempts SET status='SUPERSEDED',data=?2 WHERE id=?1",
                    params![previous.id, json(&previous)?],
                )?;
                task.attempt_id = None;
                task.reason = Some(reason.into());
                if let Some(input) = task.input.as_object_mut() {
                    input.remove("resume_after");
                }
                put_task(&tx, &task)?;
                event(
                    &tx,
                    Some(&task.project_id),
                    "model_attempt_superseded",
                    &task.id,
                    &value!({"from_attempt":id,"settings_revision":settings_revision}),
                )?;
            }
        }
        if let Some(id) = &task.attempt_id {
            let mut previous: TaskAttempt =
                read_one(&tx, "SELECT data FROM attempts WHERE id=?1", [id])?;
            if previous.status == TaskStatus::Queued {
                previous.status = TaskStatus::Running;
                previous.error = None;
                if let Some(input) = task.input.as_object_mut() {
                    input.remove("resume_after");
                }
                put_task(&tx, &task)?;
                tx.execute(
                    "UPDATE attempts SET status='RUNNING',data=?2 WHERE id=?1",
                    params![previous.id, json(&previous)?],
                )?;
                event(
                    &tx,
                    Some(&task.project_id),
                    "service_wait_resumed",
                    &task.id,
                    &value!({"attempt_id":previous.id}),
                )?;
                tx.commit()?;
                return Ok(Some((task, previous)));
            }
        }
        let mut frozen_input = task.input.clone();
        if frozen_input.is_object() {
            let settings: Settings = read_one(
                &tx,
                "SELECT data FROM settings ORDER BY revision DESC LIMIT 1",
                [],
            )?;
            frozen_input["_settings"] = serde_json::to_value(settings)?;
        }
        let attempt = TaskAttempt {
            id: new_id(),
            task_id: task.id.clone(),
            project_id: task.project_id.clone(),
            run_id: task.run_id.clone(),
            research_revision: task.research_revision,
            status: TaskStatus::Running,
            input: frozen_input,
            output: None,
            error: None,
            started_at: now(),
            finished_at: None,
            external_id: None,
            usage: Usage::default(),
        };
        task.attempt_id = Some(attempt.id.clone());
        put_task(&tx, &task)?;
        update_message_state(&tx, &task, "running")?;
        tx.execute(
            "INSERT INTO attempts VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                attempt.id,
                task.id,
                task.project_id,
                task.run_id,
                task.research_revision,
                enum_name(attempt.status)?,
                json(&attempt)?
            ],
        )?;
        event(
            &tx,
            Some(&task.project_id),
            "task_started",
            &task.id,
            &value!({"attempt_id":attempt.id}),
        )?;
        tx.commit()?;
        Ok(Some((task, attempt)))
    }

    pub fn defer_service(
        &self,
        task_id: &str,
        attempt_id: &str,
        reason: &str,
        seconds: u64,
        usage: Usage,
    ) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut task: ResearchTask =
            read_one(&tx, "SELECT data FROM tasks WHERE id=?1", [task_id])?;
        let mut attempt: TaskAttempt =
            read_one(&tx, "SELECT data FROM attempts WHERE id=?1", [attempt_id])?;
        let mut run: ResearchRun =
            read_one(&tx, "SELECT data FROM runs WHERE id=?1", [&task.run_id])?;
        if task.attempt_id.as_deref() != Some(attempt_id) || attempt.status != TaskStatus::Running {
            bail!("等待回执对应的任务尝试已改变");
        }
        let delay =
            chrono::Duration::try_seconds(i64::try_from(seconds)?).context("服务等待时间无效")?;
        let retry = chrono::Utc::now()
            .checked_add_signed(delay)
            .context("服务等待日期无效")?
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        task.status = if task.research_revision != run.research_revision {
            TaskStatus::Superseded
        } else if matches!(
            run.status,
            RunStatus::Cancelled | RunStatus::CancelRequested
        ) {
            TaskStatus::Cancelled
        } else {
            TaskStatus::Queued
        };
        task.input["resume_after"] = Value::String(retry.clone());
        task.reason = Some(reason.into());
        task.updated_at = now();
        attempt.status = task.status;
        attempt.error = Some(reason.into());
        attempt.usage.add(&usage);
        run.usage.add(&usage);
        put_task(&tx, &task)?;
        tx.execute(
            "UPDATE attempts SET status=?2,data=?3 WHERE id=?1",
            params![attempt.id, enum_name(attempt.status)?, json(&attempt)?],
        )?;
        settle_cancel(&tx, &mut run)?;
        put_run(&tx, &run)?;
        event(
            &tx,
            Some(&task.project_id),
            "service_wait",
            task_id,
            &value!({"reason":reason,"resume_after":retry,"attempt_id":attempt_id}),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn complete_task(
        &self,
        task_id: &str,
        attempt_id: &str,
        output: Value,
        records: Vec<Record>,
        checks: Vec<GateCheck>,
        next: Option<Stage>,
        usage: Usage,
    ) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut task: ResearchTask =
            read_one(&tx, "SELECT data FROM tasks WHERE id=?1", [task_id])?;
        let mut attempt: TaskAttempt =
            read_one(&tx, "SELECT data FROM attempts WHERE id=?1", [attempt_id])?;
        if attempt.task_id != task.id || task.attempt_id.as_deref() != Some(attempt_id) {
            bail!("任务尝试身份不匹配");
        }
        if attempt.status == TaskStatus::Succeeded {
            return Ok(());
        }
        let mut run: ResearchRun =
            read_one(&tx, "SELECT data FROM runs WHERE id=?1", [&task.run_id])?;
        let current = run.research_revision == attempt.research_revision;
        for mut record in records {
            if record.project_id != task.project_id
                || record.research_revision != attempt.research_revision
                || record.attempt_id.as_deref() != Some(attempt_id)
            {
                bail!("成果与提交任务的输入版本不一致");
            }
            record.branch_id = task.branch_id.clone();
            if !current {
                record.applicability = Applicability::NeedsReview;
            }
            insert_record(&tx, &record)?;
        }
        attempt.status = TaskStatus::Succeeded;
        attempt.output = Some(output.clone());
        attempt.finished_at = Some(now());
        attempt.usage.add(&usage);
        tx.execute(
            "UPDATE attempts SET status=?2,data=?3 WHERE id=?1",
            params![attempt.id, enum_name(attempt.status)?, json(&attempt)?],
        )?;
        task.status = TaskStatus::Succeeded;
        task.updated_at = now();
        put_task(&tx, &task)?;
        update_message_state(&tx, &task, "completed")?;
        run.usage.add(&usage);
        if let Some(next) = next.filter(|_| {
            current
                && (task.kind == "stage"
                    || (task.branch_id.is_some() && task.kind == "recheck_stage"))
        }) {
            if checks.is_empty() || checks.iter().any(|c| !c.passed) {
                bail!("阶段检查尚未通过，不能推进");
            }
            let mut enqueue_next = true;
            let mut pilot_stop: Option<&str> = None;
            if let Some(id) = task.branch_id.as_deref() {
                let mut branch: ResearchBranch = read_one(
                    &tx,
                    "SELECT data FROM branches WHERE project_id=?1 AND id=?2",
                    params![task.project_id, id],
                )?;
                if let Some(pilot) = branch.pilot.as_mut() {
                    if task.kind == "stage"
                        && task.stage == Stage::SimulationReview
                        && next == Stage::ResearchIteration
                    {
                        pilot.completed_at = Some(now());
                        branch.status = BranchStatus::Active;
                        enqueue_next = false;
                        pilot_stop = Some("completed_exploration");
                    } else if task.kind == "stage" {
                        let current_position = Stage::SIMULATION
                            .iter()
                            .position(|stage| *stage == task.stage);
                        let next_position =
                            Stage::SIMULATION.iter().position(|stage| *stage == next);
                        if current_position
                            .zip(next_position)
                            .is_some_and(|(current, following)| following <= current)
                        {
                            // A repair started from the simulation design or later
                            // is charged to the code budget, not the theory budget.
                            let simulation_repair = Stage::SIMULATION
                                .iter()
                                .position(|stage| *stage == task.stage)
                                .zip(
                                    Stage::SIMULATION
                                        .iter()
                                        .position(|stage| *stage == Stage::SimulationDesign),
                                )
                                .is_some_and(|(current, design)| current >= design);
                            let used = if simulation_repair {
                                pilot.code_revision_rounds
                            } else {
                                pilot.revision_rounds
                            };
                            if used >= pilot.max_revision_rounds {
                                enqueue_next = false;
                                pilot_stop = Some("revision_limit");
                                branch.status = BranchStatus::Blocked;
                            } else if simulation_repair {
                                pilot.code_revision_rounds += 1;
                            } else {
                                pilot.revision_rounds += 1;
                            }
                        }
                    }
                    branch.updated_at = now();
                    tx.execute("UPDATE branches SET status=?3,updated_at=?4,data=?5 WHERE project_id=?1 AND id=?2", params![task.project_id,id,enum_name(branch.status)?,branch.updated_at,json(&branch)?])?;
                    if let Some(reason) = pilot_stop {
                        event(
                            &tx,
                            Some(&task.project_id),
                            "candidate_pilot_stopped",
                            id,
                            &value!({"reason":reason,"stage":task.stage}),
                        )?;
                    }
                }
            }
            let gate = Record {
                id: new_id(),
                project_id: task.project_id.clone(),
                run_id: Some(task.run_id.clone()),
                branch_id: task.branch_id.clone(),
                revision: 1,
                research_revision: attempt.research_revision,
                kind: "stage_gate".into(),
                title: format!("{} · 阶段检查", task.stage.label()),
                body: value!({"stage":task.stage,"checks":checks,"next":next,"enqueued":enqueue_next,"pilot_stop":pilot_stop}),
                evidence_kind: EvidenceKind::Inference,
                applicability: Applicability::Current,
                source_refs: vec![],
                attempt_id: Some(attempt.id.clone()),
                created_at: now(),
            };
            insert_record(&tx, &gate)?;
            if let Some(branch) = task.branch_id.as_deref() {
                if enqueue_next && next != Stage::Closed {
                    insert_task(
                        &tx,
                        &ResearchTask {
                            id: new_id(),
                            project_id: task.project_id.clone(),
                            run_id: task.run_id.clone(),
                            branch_id: Some(branch.into()),
                            research_revision: task.research_revision,
                            stage: next,
                            kind: "stage".into(),
                            status: TaskStatus::Queued,
                            input: value!({"automatic":true,"branch_id":branch}),
                            dependencies: vec![],
                            created_at: now(),
                            updated_at: now(),
                            reason: None,
                            attempt_id: None,
                        },
                    )?;
                }
            } else {
                run.stage = next;
                if next == Stage::Closed {
                    run.status = RunStatus::Closed;
                }
            }
            let checkpoint_id = new_id();
            let record_cutoff: i64 = tx.query_row(
                "SELECT coalesce(max(rowid),0) FROM records WHERE project_id=?1",
                [&task.project_id],
                |r| r.get(0),
            )?;
            let artifact_cutoff: i64 = tx.query_row(
                "SELECT coalesce(max(rowid),0) FROM artifacts WHERE project_id=?1",
                [&task.project_id],
                |r| r.get(0),
            )?;
            let frozen_project: Project = read_one(
                &tx,
                "SELECT data FROM projects WHERE id=?1",
                [&task.project_id],
            )?;
            tx.execute(
                "INSERT INTO checkpoints VALUES (?1,?2,?3,?4,?5,'queued',?6)",
                params![
                    checkpoint_id,
                    task.project_id,
                    task.run_id,
                    attempt.research_revision,
                    enum_name(task.stage)?,
                    json(&value!({"id":checkpoint_id,"gate_id":gate.id,"attempt_id":attempt.id,"record_cutoff":record_cutoff,"artifact_cutoff":artifact_cutoff,"project":frozen_project,"run":run}))?
                ],
            )?;
        }
        run.updated_at = now();
        settle_cancel(&tx, &mut run)?;
        if run.recovery_pending
            && run.status == RunStatus::Blocked
            && task.kind != "idea_evolution"
            && task.input["manual_candidate_review"] != true
            && in_flight_count(&tx, &run.id)? == 0
        {
            run.recovery_pending = false;
            run.status = RunStatus::Queued;
            run.reason = Some("既有任务已核对，等待重新准入".into());
        }
        put_run(&tx, &run)?;
        if task.kind == "chat" {
            let message = ChatMessage {
                id: new_id(),
                project_id: task.project_id.clone(),
                run_id: Some(task.run_id.clone()),
                role: "assistant".into(),
                content: output
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .into(),
                stage: Some(task.stage),
                attachments: vec![],
                command_id: None,
                task_id: Some(task.id.clone()),
                state: if current { "completed" } else { "historical" }.into(),
                created_at: now(),
            };
            insert_message(&tx, &message)?;
        }
        event(
            &tx,
            Some(&task.project_id),
            "task_completed",
            task_id,
            &value!({"revision":attempt.research_revision,"current":current,"stage":run.stage}),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn fail_task(
        &self,
        task_id: &str,
        attempt_id: &str,
        error: &str,
        unknown: bool,
        usage: Usage,
    ) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut task: ResearchTask =
            read_one(&tx, "SELECT data FROM tasks WHERE id=?1", [task_id])?;
        let mut attempt: TaskAttempt =
            read_one(&tx, "SELECT data FROM attempts WHERE id=?1", [attempt_id])?;
        if attempt.task_id != task.id || task.attempt_id.as_deref() != Some(attempt_id) {
            bail!("任务尝试身份不匹配");
        }
        if matches!(attempt.status, TaskStatus::Succeeded | TaskStatus::Failed) {
            return Ok(());
        }
        attempt.status = if unknown {
            TaskStatus::Unknown
        } else {
            TaskStatus::Failed
        };
        attempt.error = Some(error.into());
        attempt.finished_at = if unknown { None } else { Some(now()) };
        attempt.usage.add(&usage);
        task.status = attempt.status;
        task.reason = Some(error.into());
        task.updated_at = now();
        put_task(&tx, &task)?;
        update_message_state(&tx, &task, if unknown { "interrupted" } else { "failed" })?;
        tx.execute(
            "UPDATE attempts SET status=?2,data=?3 WHERE id=?1",
            params![attempt.id, enum_name(attempt.status)?, json(&attempt)?],
        )?;
        if !unknown && task.input["manual_candidate_review"] == true {
            let mut pending: Vec<ResearchTask> = read_many(
                &tx,
                "SELECT t.data FROM tasks t JOIN task_dependencies d ON d.task_id=t.id WHERE d.depends_on=?1 AND t.status='QUEUED'",
                [&task.id],
            )?;
            for dependent in &mut pending {
                if dependent.input["manual_candidate_review"] == true {
                    dependent.status = TaskStatus::Superseded;
                    dependent.reason =
                        Some("候选文献核查的前置任务失败；请查看原始失败记录后重试".into());
                    dependent.updated_at = now();
                    put_task(&tx, dependent)?;
                }
            }
        }
        let mut run: ResearchRun =
            read_one(&tx, "SELECT data FROM runs WHERE id=?1", [&task.run_id])?;
        run.usage.add(&usage);
        if !unknown
            && task.kind != "chat"
            && task.kind != "idea_evolution"
            && task.input["manual_candidate_review"] != true
            && run.recovery_pending
        {
            run.recovery_pending = false;
            run.reason = Some(error.into());
        }
        if task.kind != "chat"
            && task.kind != "export_project"
            && task.input["manual_candidate_review"] != true
            && task.branch_id.is_none()
            && run.status == RunStatus::Running
            && run.research_revision == task.research_revision
        {
            run.status = RunStatus::Blocked;
            run.reason = Some(error.into());
            if unknown && external_effect_task(&task) {
                run.recovery_pending = true;
            }
        }
        if let Some(branch) = task.branch_id.as_deref().filter(|_| {
            task.kind != "idea_evolution" && task.input["manual_candidate_review"] != true
        }) {
            let mut row: ResearchBranch = read_one(
                &tx,
                "SELECT data FROM branches WHERE project_id=?1 AND id=?2",
                params![task.project_id, branch],
            )?;
            if row.status == BranchStatus::Active {
                row.status = BranchStatus::Blocked;
                row.updated_at = now();
                tx.execute("UPDATE branches SET status='blocked',updated_at=?3,data=?4 WHERE project_id=?1 AND id=?2",params![task.project_id,branch,row.updated_at,json(&row)?])?;
            }
        }
        run.updated_at = now();
        settle_cancel(&tx, &mut run)?;
        put_run(&tx, &run)?;
        event(
            &tx,
            Some(&task.project_id),
            "task_failed",
            task_id,
            &value!({"error":error,"status":task.status}),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn recover(&self) -> Result<usize> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut tasks: Vec<ResearchTask> = read_many(
            &tx,
            "SELECT data FROM tasks WHERE status IN ('DISPATCHING','RUNNING')",
            [],
        )?;
        for task in &mut tasks {
            task.status = TaskStatus::Unknown;
            task.reason = Some("应用上次退出时任务未取得终态，需要核对回执".into());
            task.updated_at = now();
            put_task(&tx, task)?;
            update_message_state(&tx, task, "interrupted")?;
            if let Some(id) = &task.attempt_id {
                let mut attempt: TaskAttempt =
                    read_one(&tx, "SELECT data FROM attempts WHERE id=?1", [id])?;
                attempt.status = TaskStatus::Unknown;
                attempt.error = task.reason.clone();
                tx.execute(
                    "UPDATE attempts SET status='UNKNOWN',data=?2 WHERE id=?1",
                    params![id, json(&attempt)?],
                )?;
            }
        }
        let mut runs: Vec<ResearchRun> =
            read_many(&tx, "SELECT data FROM runs WHERE status='RUNNING'", [])?;
        for run in &mut runs {
            let count = in_flight_count(&tx, &run.id)?;
            run.status = if count > 0 {
                RunStatus::Blocked
            } else {
                RunStatus::Queued
            };
            run.recovery_pending = count > 0;
            run.reason = Some(
                if count > 0 {
                    "需要核对上次在途任务"
                } else {
                    "已恢复研究队列"
                }
                .into(),
            );
            put_run(&tx, run)?;
        }
        tx.commit()?;
        Ok(tasks.len())
    }

    pub fn append_message(&self, message: &ChatMessage) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        insert_message(&tx, message)?;
        event(
            &tx,
            Some(&message.project_id),
            "message_created",
            &message.id,
            &value!({}),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn save_partial_reply(&self, attempt_id: &str, text: &str) -> Result<()> {
        let conn = self.lock()?;
        let mut attempt: TaskAttempt =
            read_one(&conn, "SELECT data FROM attempts WHERE id=?1", [attempt_id])?;
        if attempt.status == TaskStatus::Running {
            attempt.output = Some(value!({"text":text,"complete":false}));
            conn.execute(
                "UPDATE attempts SET data=?2 WHERE id=?1",
                params![attempt_id, json(&attempt)?],
            )?;
        }
        Ok(())
    }
}

fn external_effect_task(task: &ResearchTask) -> bool {
    task.stage == Stage::SimulationExecution || task.kind == "browser_action"
}

fn model_task_kind(kind: &str) -> bool {
    matches!(
        kind,
        "chat"
            | "propose_directions"
            | "stage"
            | "revision_impact"
            | "document_review"
            | "evidence_extract"
            | "idea_batch"
            | "idea_search"
            | "idea_novelty"
            | "idea_debate"
            | "idea_evolution"
            | "novelty_review"
    )
}

fn update_message_state(tx: &Connection, task: &ResearchTask, state: &str) -> Result<()> {
    if task.kind != "chat" {
        return Ok(());
    }
    if let Some(id) = task.input["message_id"].as_str() {
        let mut message: ChatMessage = read_one(
            tx,
            "SELECT data FROM messages WHERE id=?1 AND project_id=?2",
            params![id, task.project_id],
        )?;
        message.state = state.into();
        tx.execute(
            "UPDATE messages SET data=?2 WHERE id=?1",
            params![id, json(&message)?],
        )?;
    }
    Ok(())
}

fn insert_message(tx: &Connection, message: &ChatMessage) -> Result<()> {
    tx.execute(
        "INSERT INTO messages VALUES (?1,?2,?3,?4)",
        params![
            message.id,
            message.project_id,
            message.created_at,
            json(message)?
        ],
    )?;
    Ok(())
}
fn in_flight_count(tx: &Connection, run: &str) -> Result<i64> {
    Ok(tx.query_row("SELECT count(*) FROM tasks WHERE run_id=?1 AND status IN ('DISPATCHING','RUNNING','UNKNOWN','CANCEL_REQUESTED')",[run],|r|r.get(0))?)
}
fn settle_cancel(tx: &Connection, run: &mut ResearchRun) -> Result<()> {
    if run.status == RunStatus::CancelRequested && in_flight_count(tx, &run.id)? == 0 {
        run.status = RunStatus::Cancelled;
    }
    Ok(())
}
