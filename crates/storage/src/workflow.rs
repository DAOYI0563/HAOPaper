use super::*;
use std::collections::BTreeSet;

impl Store {
    pub fn latest_record(&self, project: &str, id: &str) -> Result<Record> {
        read_one(
            &*self.lock()?,
            "SELECT data FROM records WHERE project_id=?1 AND id=?2 ORDER BY revision DESC LIMIT 1",
            params![project, id],
        )
    }
    pub fn reference_aliases_for_trace(
        &self,
        project: &str,
        trace: &ObjectRef,
    ) -> Result<std::collections::BTreeMap<String, ObjectRef>> {
        let conn = self.lock()?;
        let raw:Option<String>=conn.query_row("SELECT json_extract(m.data,'$.body') FROM records m JOIN records t ON t.project_id=m.project_id AND json_extract(m.data,'$.attempt_id')=json_extract(t.data,'$.attempt_id') WHERE t.project_id=?1 AND t.id=?2 AND t.revision=?3 AND t.kind='model_trace' AND m.kind='reference_map' AND m.rowid<t.rowid ORDER BY m.rowid DESC LIMIT 1",params![project,trace.id,trace.revision],|r|r.get(0)).optional()?;
        raw.map(|s| serde_json::from_str(&s).map_err(Into::into))
            .transpose()
            .map(|v| v.unwrap_or_default())
    }
    pub fn apply_revision_impact(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        impact: &RevisionImpact,
        usage: Usage,
    ) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut run: ResearchRun =
            read_one(&tx, "SELECT data FROM runs WHERE id=?1", [&task.run_id])?;
        if run.research_revision != task.research_revision {
            bail!("此影响分析已被更新的修订取代");
        }
        let mut revision: ResearchRevision = read_one(
            &tx,
            "SELECT data FROM revisions WHERE project_id=?1 AND revision=?2",
            params![task.project_id, task.research_revision],
        )?;
        let mut seen = BTreeSet::new();
        let mut copies = Vec::new();
        let mut rebindings = std::collections::BTreeMap::new();
        for decision in &impact.decisions {
            if !seen.insert(decision.record_ref.clone())
                || decision.reason.trim().is_empty()
                || !["reuse", "review", "recompute"].contains(&decision.action.as_str())
            {
                bail!("影响分析决策重复、缺少理由或类型无效");
            }
            let source: Record = read_one(
                &tx,
                "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3",
                params![
                    task.project_id,
                    decision.record_ref.id,
                    decision.record_ref.revision
                ],
            )?;
            if source.branch_id != task.branch_id {
                bail!("修订影响分析不能复用其他分支记录");
            }
            if source.research_revision >= task.research_revision {
                bail!("影响分析只能评估本次修订之前的结果");
            }
            if decision.action == "reuse" {
                if source.kind == "stage_gate" {
                    bail!("旧阶段 Gate 不能直接沿用为新版本通过依据");
                }
                let latest: u32 = tx.query_row(
                    "SELECT max(revision) FROM records WHERE id=?1",
                    [&source.id],
                    |r| r.get(0),
                )?;
                let mut copy = source.clone();
                copy.revision = latest + 1;
                copy.research_revision = task.research_revision;
                copy.applicability = Applicability::Current;
                copy.attempt_id = Some(attempt.id.clone());
                copy.created_at = now();
                rebindings.insert(
                    decision.record_ref.clone(),
                    ObjectRef {
                        id: copy.id.clone(),
                        revision: copy.revision,
                    },
                );
                copies.push((copy, decision));
            }
        }
        for (mut copy, decision) in copies {
            let mut changed_refs = Vec::new();
            rebind_record_refs(&mut copy.body, &rebindings, &mut changed_refs);
            for reference in &mut copy.source_refs {
                if let Some(current) = rebindings.get(reference) {
                    changed_refs.push((reference.clone(), current.clone()));
                    *reference = current.clone();
                }
            }
            copy.source_refs.push(decision.record_ref.clone());
            if let Some(body) = copy.body.as_object_mut() {
                body.insert("reuse_basis".into(),serde_json::json!({"reason":decision.reason,"impact_attempt":attempt.id,"from_ref":decision.record_ref,"reference_rebindings":changed_refs.iter().map(|(from,to)|serde_json::json!({"from":from,"to":to})).collect::<Vec<_>>()}));
            }
            insert_record(&tx, &copy)?;
        }
        revision.impact_state = "applied".into();
        revision.affected_stages = Stage::SIMULATION
            .iter()
            .copied()
            .skip_while(|s| *s != impact.restart_stage)
            .collect();
        tx.execute(
            "UPDATE revisions SET data=?2 WHERE id=?1",
            params![revision.id, json(&revision)?],
        )?;
        let impact_record = Record {
            id: new_id(),
            project_id: task.project_id.clone(),
            run_id: Some(task.run_id.clone()),
            branch_id: task.branch_id.clone(),
            revision: 1,
            research_revision: task.research_revision,
            kind: "research_revision".into(),
            title: format!("修订 {} · 影响分析", task.research_revision),
            body: serde_json::to_value(impact)?,
            evidence_kind: EvidenceKind::Inference,
            applicability: Applicability::Current,
            source_refs: impact
                .decisions
                .iter()
                .map(|d| d.record_ref.clone())
                .collect(),
            attempt_id: Some(attempt.id.clone()),
            created_at: now(),
        };
        insert_record(&tx, &impact_record)?;
        let mut saved_task: ResearchTask =
            read_one(&tx, "SELECT data FROM tasks WHERE id=?1", [&task.id])?;
        let mut saved_attempt: TaskAttempt =
            read_one(&tx, "SELECT data FROM attempts WHERE id=?1", [&attempt.id])?;
        if saved_task.attempt_id.as_deref() != Some(&attempt.id) {
            bail!("修订影响分析尝试身份不匹配");
        }
        saved_task.status = TaskStatus::Succeeded;
        saved_task.updated_at = now();
        put_task(&tx, &saved_task)?;
        saved_attempt.status = TaskStatus::Succeeded;
        saved_attempt.finished_at = Some(now());
        saved_attempt.output = Some(serde_json::to_value(impact)?);
        saved_attempt.usage.add(&usage);
        tx.execute(
            "UPDATE attempts SET status='SUCCEEDED',data=?2 WHERE id=?1",
            params![attempt.id, json(&saved_attempt)?],
        )?;
        run.stage = impact.restart_stage;
        run.reason = Some(impact.explanation.clone());
        run.usage.add(&usage);
        run.updated_at = now();
        put_run(&tx, &run)?;
        event(
            &tx,
            Some(&task.project_id),
            "revision_impact_applied",
            &revision.id,
            &serde_json::json!({"stage":run.stage}),
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn export_snapshot(&self, project: &str) -> Result<ResearchArchive> {
        let conn = self.lock()?;
        let project: Project = read_one(&conn, "SELECT data FROM projects WHERE id=?1", [project])?;
        let run = read_one(
            &conn,
            "SELECT data FROM runs WHERE id=?1",
            [&project.active_run_id],
        )?;
        Ok(ResearchArchive {
            format_version: 1,
            snapshot_id: new_id(),
            snapshot_at: now(),
            records: read_many(
                &conn,
                "SELECT data FROM records WHERE project_id=?1 ORDER BY rowid",
                [&project.id],
            )?,
            branches: read_many(
                &conn,
                "SELECT data FROM branches WHERE project_id=?1 ORDER BY created_at,id",
                [&project.id],
            )?,
            pivot_decisions: read_many(
                &conn,
                "SELECT data FROM pivot_decisions WHERE project_id=?1 ORDER BY created_at,id",
                [&project.id],
            )?,
            artifacts: read_many(
                &conn,
                "SELECT data FROM artifacts WHERE project_id=?1 ORDER BY rowid",
                [&project.id],
            )?,
            tasks: read_many(
                &conn,
                "SELECT data FROM tasks WHERE project_id=?1 ORDER BY rowid",
                [&project.id],
            )?,
            attempts: read_many(
                &conn,
                "SELECT data FROM attempts WHERE project_id=?1 ORDER BY rowid",
                [&project.id],
            )?,
            revisions: read_many(
                &conn,
                "SELECT data FROM revisions WHERE project_id=?1 ORDER BY revision",
                [&project.id],
            )?,
            messages: read_many(
                &conn,
                "SELECT data FROM messages WHERE project_id=?1 ORDER BY rowid",
                [&project.id],
            )?,
            checkpoints: read_many(
                &conn,
                "SELECT data FROM checkpoints WHERE project_id=?1 ORDER BY rowid",
                [&project.id],
            )?,
            project,
            run,
        })
    }
    pub fn resume_after_compute_reconciliation(&self, run_id: &str) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut run: ResearchRun = read_one(&tx, "SELECT data FROM runs WHERE id=?1", [run_id])?;
        if run.status != RunStatus::Blocked || !run.recovery_pending {
            return Ok(());
        }
        let uncertain:i64=tx.query_row("SELECT count(*) FROM remote_jobs WHERE run_id=?1 AND (state='unknown' OR json_extract(data,'$.intent_only')=1)",[run_id],|r|r.get(0))?;
        let unknown_tasks: i64 = tx.query_row(
            "SELECT count(*) FROM tasks WHERE run_id=?1 AND status='UNKNOWN'",
            [run_id],
            |r| r.get(0),
        )?;
        if uncertain == 0 && unknown_tasks == 0 {
            run.status = RunStatus::Running;
            run.recovery_pending = false;
            run.reason = Some("远程作业已按原标识核对，继续既有计划".into());
            put_run(&tx, &run)?;
            event(
                &tx,
                Some(&run.project_id),
                "run_reconciled",
                run_id,
                &serde_json::json!({}),
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn reserve_remote_job(
        &self,
        manifest: &SimulationManifest,
        shard: &SimulationShard,
        target: &ComputeTarget,
        max_global: usize,
    ) -> Result<bool> {
        manifest.validate()?;
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let existing: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM remote_jobs WHERE id=?1)",
            [&shard.id],
            |r| r.get(0),
        )?;
        if existing {
            return Ok(false);
        }
        let run: ResearchRun =
            read_one(&tx, "SELECT data FROM runs WHERE id=?1", [&manifest.run_id])?;
        if run.status != RunStatus::Running
            || run.handed_off
            || run.owner_id != self.instance_id
            || run.research_revision != manifest.research_revision
        {
            return Ok(false);
        }
        let global:i64=tx.query_row("SELECT count(*) FROM remote_jobs WHERE state IN ('submitted','queued','running','unknown','cancel_requested')",[],|r|r.get(0))?;
        let target_active:i64=tx.query_row("SELECT count(*) FROM remote_jobs WHERE target_id=?1 AND state IN ('submitted','queued','running','unknown','cancel_requested')",[&target.id],|r|r.get(0))?;
        if global as usize >= max_global || target_active as usize >= target.max_jobs {
            return Ok(false);
        }
        let data = serde_json::json!({"shard_id":shard.id,"manifest_id":manifest.id,"attempt_id":manifest.attempt_id,"intent_only":true,"target":target,"owner":manifest.owner});
        tx.execute(
            "INSERT INTO remote_jobs VALUES (?1,?2,?3,?4,?5,?6,'submitted',?7,?8,?9,?10)",
            params![
                shard.id,
                manifest.project_id,
                manifest.run_id,
                manifest.attempt_id,
                target.id,
                manifest.id,
                manifest.cpu,
                i64::try_from(manifest.memory_mb)?,
                now(),
                json(&data)?
            ],
        )?;
        event(
            &tx,
            Some(&manifest.project_id),
            "remote_job_reserved",
            &shard.id,
            &data,
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Jobs from an earlier manifest still count against the same run's quota.
    pub fn active_prior_remote_jobs(
        &self,
        run_id: &str,
        manifest_id: &str,
    ) -> Result<Vec<(String, String, String)>> {
        stable_id(run_id)?;
        stable_id(manifest_id)?;
        let conn = self.lock()?;
        select_active_prior_remote_jobs(&conn, run_id, manifest_id)
    }

    pub fn remote_job_state(&self, id: &str) -> Result<Option<(String, Value)>> {
        let conn = self.lock()?;
        let result: Option<(String, String)> = conn
            .query_row(
                "SELECT state,data FROM remote_jobs WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        result
            .map(|(state, data)| Ok((state, serde_json::from_str(&data)?)))
            .transpose()
    }

    pub fn save_remote_receipt(&self, receipt: &JobReceipt) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let row: (String, String, String) = tx.query_row(
            "SELECT project_id,attempt_id,manifest_id FROM remote_jobs WHERE id=?1",
            [&receipt.shard_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if row.1 != receipt.attempt_id || row.2 != receipt.manifest_id {
            bail!("远程作业回执与派发意图不一致");
        }
        tx.execute(
            "UPDATE remote_jobs SET state=?2,data=?3 WHERE id=?1",
            params![receipt.shard_id, enum_name(receipt.state)?, json(receipt)?],
        )?;
        event(
            &tx,
            Some(&row.0),
            "remote_job_updated",
            &receipt.shard_id,
            &serde_json::json!({"state":receipt.state,"elapsed_seconds":receipt.elapsed_seconds}),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn latest_checkpoint(&self, run: &str, revision: u32) -> Result<Option<String>> {
        let conn = self.lock()?;
        Ok(conn.query_row("SELECT json_extract(data,'$.git_commit') FROM checkpoints WHERE run_id=?1 AND revision=?2 AND state='completed' ORDER BY rowid DESC LIMIT 1",params![run,revision],|r|r.get(0)).optional()?)
    }
    pub fn checkpoint_for_stage(
        &self,
        run: &str,
        revision: u32,
        stage: Stage,
    ) -> Result<Option<String>> {
        let conn = self.lock()?;
        Ok(conn.query_row("SELECT json_extract(data,'$.git_commit') FROM checkpoints WHERE run_id=?1 AND revision=?2 AND stage=?3 AND state='completed' ORDER BY rowid DESC LIMIT 1",params![run,revision,enum_name(stage)?],|r|r.get(0)).optional()?)
    }

    pub fn claim_simulation_recovery(&self) -> Result<Option<(ResearchTask, TaskAttempt)>> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let tasks: Vec<ResearchTask> = read_many(
            &tx,
            "SELECT data FROM tasks WHERE status='UNKNOWN' AND kind='stage' AND stage='SIMULATION_EXECUTION' AND julianday(json_extract(data,'$.updated_at')) < julianday('now','-15 seconds') ORDER BY created_at",
            [],
        )?;
        for mut task in tasks {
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
            if attempt
                .external_id
                .as_ref()
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                .is_none_or(|v| v["service"] != "compute")
            {
                continue;
            }
            task.status = TaskStatus::Running;
            task.reason = Some("核对原有远程作业".into());
            put_task(&tx, &task)?;
            attempt.status = TaskStatus::Running;
            tx.execute(
                "UPDATE attempts SET status='RUNNING',data=?2 WHERE id=?1",
                params![attempt.id, json(&attempt)?],
            )?;
            tx.commit()?;
            return Ok(Some((task, attempt)));
        }
        Ok(None)
    }

    pub fn brief_at_revision(&self, project: &str, revision: u32) -> Result<String> {
        let r: ResearchRevision = read_one(
            &*self.lock()?,
            "SELECT data FROM revisions WHERE project_id=?1 AND revision=?2",
            params![project, revision],
        )?;
        Ok(r.brief)
    }
    /// The immutable research revision record for a project revision number.
    /// Branches never rewrite the shared run, so the persisted revision reason
    /// is the durable source of truth for repair feedback after a resume.
    pub fn revision_at(&self, project: &str, revision: u32) -> Result<ResearchRevision> {
        read_one(
            &*self.lock()?,
            "SELECT data FROM revisions WHERE project_id=?1 AND revision=?2",
            params![project, revision],
        )
    }
    pub fn record(&self, project: &str, reference: &ObjectRef) -> Result<Record> {
        read_one(
            &*self.lock()?,
            "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3",
            params![project, reference.id, reference.revision],
        )
    }

    pub fn stage_records(&self, project: &str, kind: &str, revision: u32) -> Result<Vec<Record>> {
        self.stage_records_for_branch(project, kind, revision, None)
    }

    /// Branch inputs consist only of owned records and explicitly frozen inherited versions.
    pub fn stage_records_for_branch(
        &self,
        project: &str,
        kind: &str,
        revision: u32,
        branch: Option<&str>,
    ) -> Result<Vec<Record>> {
        let conn = self.lock()?;
        let inherited = if let Some(id) = branch {
            let b: ResearchBranch = read_one(
                &conn,
                "SELECT data FROM branches WHERE project_id=?1 AND id=?2",
                params![project, id],
            )?;
            b.execution.map(|p| p.inherited_refs).unwrap_or_default()
        } else {
            vec![]
        };
        let records: Vec<Record> = read_many(
            &conn,
            "SELECT r.data FROM records r WHERE r.project_id=?1 AND r.kind=?2 ORDER BY r.created_at,r.rowid",
            params![project, kind],
        )?;
        let root: Option<String> = conn
            .query_row(
                "SELECT id FROM branches WHERE project_id=?1 AND parent_id IS NULL",
                [project],
                |r| r.get(0),
            )
            .optional()?;
        let owned = |r: &Record| {
            (r.branch_id.as_deref() == branch || (branch.is_none() && r.branch_id == root))
                && r.research_revision == revision
        };
        Ok(records
            .iter()
            .filter(|r| {
                inherited.contains(&ObjectRef {
                    id: r.id.clone(),
                    revision: r.revision,
                }) || (owned(r)
                    && !records
                        .iter()
                        .any(|v| v.id == r.id && owned(v) && v.revision > r.revision))
            })
            .cloned()
            .collect())
    }

    pub fn validate_branch_refs(
        &self,
        project: &str,
        branch: Option<&str>,
        refs: &[ObjectRef],
    ) -> Result<()> {
        self.validate_refs(project, refs)?;
        let inherited = branch
            .map(|id| self.branch(project, id))
            .transpose()?
            .and_then(|b| b.execution)
            .map(|p| p.inherited_refs)
            .unwrap_or_default();
        for reference in refs {
            if inherited.contains(reference) {
                continue;
            }
            let conn = self.lock()?;
            let owner: Option<Option<String>> = conn.query_row("SELECT json_extract(data,'$.branch_id') FROM records WHERE project_id=?1 AND id=?2 AND revision=?3 UNION ALL SELECT json_extract(data,'$.branch_id') FROM artifacts WHERE project_id=?1 AND id=?2 AND revision=?3 LIMIT 1",params![project,reference.id,reference.revision],|r|r.get(0)).optional()?;
            let owner = owner.flatten();
            let root: Option<String> = conn
                .query_row(
                    "SELECT id FROM branches WHERE project_id=?1 AND parent_id IS NULL",
                    [project],
                    |r| r.get(0),
                )
                .optional()?;
            if owner.as_deref() != branch && !(branch.is_none() && owner == root) {
                let mappings: Vec<Record> = read_many(
                    &conn,
                    "SELECT data FROM records WHERE project_id=?1 AND kind IN ('paper_source_mapping','paper_source_binding')",
                    [project],
                )?;
                let mapped = mappings.iter().filter(|m|m.branch_id.as_deref()==branch).any(|m| {
                    let source=serde_json::from_value::<ObjectRef>(m.body["source_ref"].clone()).ok();
                    if source.as_ref()==Some(reference) { return owner.is_none() || owner==root; }
                    let document: Option<Record> = read_one(&conn,"SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3",params![project,reference.id,reference.revision]).ok();
                    document.is_some_and(|d|d.kind=="canonical_document" && (d.branch_id.is_none() || d.branch_id==root) && source.as_ref().is_some_and(|s|d.source_refs.contains(s) && d.body["source_pdf"]==s.id))
                });
                if !mapped {
                    bail!("引用不属于当前分支且未显式继承");
                }
            }
        }
        Ok(())
    }

    pub fn latest_records(&self, project: &str, kind: &str) -> Result<Vec<Record>> {
        read_many(
            &*self.lock()?,
            "SELECT r.data FROM records r WHERE r.project_id=?1 AND r.kind=?2 AND r.revision=(SELECT max(v.revision) FROM records v WHERE v.id=r.id) ORDER BY r.created_at",
            params![project, kind],
        )
    }

    pub fn source_pdfs(&self, project: &str) -> Result<Vec<Artifact>> {
        read_many(
            &*self.lock()?,
            "SELECT data FROM artifacts WHERE project_id=?1 AND json_extract(data,'$.kind')='source_pdf' ORDER BY rowid",
            [project],
        )
    }

    pub fn validate_refs(&self, project: &str, refs: &[ObjectRef]) -> Result<()> {
        let conn = self.lock()?;
        for reference in refs {
            let exists:bool=conn.query_row("SELECT EXISTS(SELECT 1 FROM records WHERE project_id=?1 AND id=?2 AND revision=?3 UNION ALL SELECT 1 FROM artifacts WHERE project_id=?1 AND id=?2 AND revision=?3)",params![project,reference.id,reference.revision],|r|r.get(0))?;
            if !exists {
                bail!(
                    "引用 {} / {} 不属于当前项目或版本不存在",
                    reference.id,
                    reference.revision
                );
            }
        }
        Ok(())
    }

    /// Publish child work and its parent dependency barrier in one transaction. This is
    /// planning, not a stage Gate: the parent returns to the queue after all children finish.
    pub fn defer_to_children(
        &self,
        parent_id: &str,
        attempt_id: &str,
        children: Vec<ResearchTask>,
        usage: Usage,
    ) -> Result<()> {
        if children.is_empty() {
            bail!("没有子任务可等待");
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut parent: ResearchTask =
            read_one(&tx, "SELECT data FROM tasks WHERE id=?1", [parent_id])?;
        let mut attempt: TaskAttempt =
            read_one(&tx, "SELECT data FROM attempts WHERE id=?1", [attempt_id])?;
        if parent.attempt_id.as_deref() != Some(attempt_id)
            || attempt.task_id != parent.id
            || attempt.status != TaskStatus::Running
        {
            bail!("父任务尝试不是有效执行者");
        }
        let mut run: ResearchRun =
            read_one(&tx, "SELECT data FROM runs WHERE id=?1", [&parent.run_id])?;
        if run.research_revision != parent.research_revision {
            bail!("研究已修订，不再派发旧版本子任务");
        }
        let mut dependency_ids = Vec::with_capacity(children.len());
        for child in &children {
            if child.project_id != parent.project_id
                || child.run_id != parent.run_id
                || child.research_revision != parent.research_revision
                || child.branch_id != parent.branch_id
                || child.dependencies.contains(&parent.id)
            {
                bail!("子任务归属或依赖不合法");
            }
            let candidates: Vec<ResearchTask> = read_many(
                &tx,
                "SELECT data FROM tasks WHERE run_id=?1 AND revision=?2 AND kind=?3 AND status NOT IN ('SUPERSEDED','CANCELLED') ORDER BY created_at,rowid",
                params![child.run_id, child.research_revision, child.kind],
            )?;
            let existing = candidates.into_iter().find(|candidate| {
                candidate.branch_id == child.branch_id && candidate.input == child.input
            });
            let dependency_id = if let Some(existing) = existing {
                existing.id
            } else {
                insert_task(&tx, child)?;
                child.id.clone()
            };
            tx.execute(
                "INSERT OR IGNORE INTO task_dependencies VALUES (?1,?2)",
                params![parent.id, dependency_id],
            )?;
            if !parent.dependencies.contains(&dependency_id) {
                parent.dependencies.push(dependency_id.clone());
            }
            dependency_ids.push(dependency_id);
        }
        parent.status = TaskStatus::Queued;
        parent.updated_at = now();
        parent.reason = Some(format!("等待 {} 个子任务", dependency_ids.len()));
        put_task(&tx, &parent)?;
        attempt.status = TaskStatus::Succeeded;
        attempt.finished_at = Some(now());
        attempt.output = Some(serde_json::json!({"planning_only":true,"children":dependency_ids}));
        attempt.usage.add(&usage);
        tx.execute(
            "UPDATE attempts SET status='SUCCEEDED',data=?2 WHERE id=?1",
            params![attempt_id, json(&attempt)?],
        )?;
        run.usage.add(&usage);
        put_run(&tx, &run)?;
        event(
            &tx,
            Some(&parent.project_id),
            "task_waiting",
            &parent.id,
            &serde_json::json!({"children":parent.dependencies}),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn latest_attempt_records(
        &self,
        project: &str,
        attempt: &str,
        kind: &str,
    ) -> Result<Vec<Record>> {
        read_many(
            &*self.lock()?,
            "SELECT data FROM records WHERE project_id=?1 AND kind=?2 AND json_extract(data,'$.attempt_id')=?3 ORDER BY rowid",
            params![project, kind, attempt],
        )
    }

    /// A scientific revision creates new applicability records; it never overwrites old
    /// theory, gates, code, results, or negative evidence. The user's brief stays unchanged.
    pub fn revise_route(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        next: Stage,
        reason: &str,
        evidence: &[ObjectRef],
        reuse_kinds: &BTreeSet<String>,
        usage: Usage,
    ) -> Result<u32> {
        self.validate_branch_refs(&task.project_id, task.branch_id.as_deref(), evidence)?;
        if reason.trim().is_empty() || evidence.is_empty() {
            bail!("科研路线修订必须说明原因与触发证据");
        }
        if task.branch_id.is_some() {
            self.complete_task(
                &task.id,
                &attempt.id,
                serde_json::json!({"branch_iteration":true,"next_stage":next,"reason":reason}),
                vec![],
                vec![GateCheck {
                    name: "分支科研迭代".into(),
                    passed: true,
                    reason: reason.into(),
                    evidence: evidence.to_vec(),
                    reviewer: "branch route decision".into(),
                }],
                Some(next),
                usage,
            )?;
            // A branch recheck never rewrites the shared run. When the run was
            // blocked, the explicit manual recheck must make it admissible
            // again, otherwise the queued branch stage waits forever.
            if task.kind == "recheck_stage" {
                self.requeue_after_branch_recheck(&task.run_id)?;
            }
            return Ok(task.research_revision);
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut run: ResearchRun =
            read_one(&tx, "SELECT data FROM runs WHERE id=?1", [&task.run_id])?;
        let mut project: Project = read_one(
            &tx,
            "SELECT data FROM projects WHERE id=?1",
            [&task.project_id],
        )?;
        let mut current_task: ResearchTask =
            read_one(&tx, "SELECT data FROM tasks WHERE id=?1", [&task.id])?;
        let mut current_attempt: TaskAttempt =
            read_one(&tx, "SELECT data FROM attempts WHERE id=?1", [&attempt.id])?;
        if run.research_revision != task.research_revision
            || current_task.attempt_id.as_deref() != Some(&attempt.id)
            || current_attempt.status != TaskStatus::Running
        {
            bail!("修订来源任务已经过期");
        }
        let previous = project.revision;
        project.revision += 1;
        project.updated_at = now();
        let revision = ResearchRevision {
            id: new_id(),
            project_id: project.id.clone(),
            number: project.revision,
            previous,
            source_message_id: None,
            reason: reason.into(),
            brief: project.brief.clone(),
            changed_objects: evidence.to_vec(),
            affected_stages: Stage::SIMULATION
                .iter()
                .copied()
                .skip_while(|s| *s != next)
                .collect(),
            impact_state: "applied".into(),
            created_at: now(),
        };
        tx.execute(
            "INSERT INTO revisions VALUES (?1,?2,?3,?4)",
            params![revision.id, project.id, revision.number, json(&revision)?],
        )?;
        tx.execute(
            "UPDATE projects SET revision=?2,updated_at=?3,data=?4 WHERE id=?1",
            params![
                project.id,
                project.revision,
                project.updated_at,
                json(&project)?
            ],
        )?;
        let reuse_json = serde_json::to_string(reuse_kinds)?;
        let records: Vec<Record> = read_many(
            &tx,
            "SELECT r.data FROM records r WHERE r.project_id=?1 AND r.research_revision=?2 AND r.kind IN (SELECT value FROM json_each(?3)) AND r.revision=(SELECT max(v.revision) FROM records v WHERE v.id=r.id) ORDER BY rowid",
            params![project.id, previous, &reuse_json],
        )?;
        let reusable = records
            .into_iter()
            .filter(|r| r.branch_id == task.branch_id && reuse_kinds.contains(&r.kind))
            .collect::<Vec<_>>();
        let rebindings = reusable
            .iter()
            .map(|r| {
                (
                    ObjectRef {
                        id: r.id.clone(),
                        revision: r.revision,
                    },
                    ObjectRef {
                        id: r.id.clone(),
                        revision: r.revision + 1,
                    },
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        for old in reusable {
            let mut reused = old.clone();
            reused.revision += 1;
            reused.research_revision = project.revision;
            reused.created_at = now();
            reused.attempt_id = Some(attempt.id.clone());
            reused.applicability = Applicability::Current;
            let mut changed_refs = Vec::new();
            rebind_record_refs(&mut reused.body, &rebindings, &mut changed_refs);
            for reference in &mut reused.source_refs {
                if let Some(current) = rebindings.get(reference) {
                    changed_refs.push((reference.clone(), current.clone()));
                    *reference = current.clone();
                }
            }
            reused.source_refs.push(ObjectRef {
                id: old.id.clone(),
                revision: old.revision,
            });
            if let Some(body) = reused.body.as_object_mut() {
                body.insert("reuse_basis".into(),serde_json::json!({"reason":reason,"previous_research_revision":previous,"from_ref":{"id":old.id,"revision":old.revision},"triggering_evidence":evidence,"reference_rebindings":changed_refs.iter().map(|(from,to)|serde_json::json!({"from":from,"to":to})).collect::<Vec<_>>()}));
            }
            insert_record(&tx, &reused)?;
        }
        let queued: Vec<ResearchTask> = read_many(
            &tx,
            "SELECT data FROM tasks WHERE run_id=?1 AND status='QUEUED' AND kind!='chat'",
            [&run.id],
        )?;
        for mut queued in queued {
            queued.status = TaskStatus::Superseded;
            queued.reason = Some(format!("被研究修订 {} 替代", project.revision));
            put_task(&tx, &queued)?;
        }
        current_attempt.status = TaskStatus::Succeeded;
        current_attempt.finished_at = Some(now());
        current_attempt.output = Some(
            serde_json::json!({"revision":project.revision,"next_stage":next,"reason":reason}),
        );
        current_attempt.usage.add(&usage);
        tx.execute(
            "UPDATE attempts SET status='SUCCEEDED',data=?2 WHERE id=?1",
            params![attempt.id, json(&current_attempt)?],
        )?;
        current_task.status = TaskStatus::Succeeded;
        current_task.updated_at = now();
        put_task(&tx, &current_task)?;
        run.research_revision = project.revision;
        run.outcome = None;
        run.stage = next;
        run.iteration_count += 1;
        run.usage.add(&usage);
        run.updated_at = now();
        if run.status == RunStatus::Blocked {
            // A manual recheck is an explicit recovery action. Admit the new
            // revision again; a paused run remains paused so the user still
            // controls when automatic work resumes.
            run.status = RunStatus::Queued;
            run.reason = Some("重审修订已保存，等待项目重新准入".into());
        } else {
            run.reason = Some(reason.into());
        }
        put_run(&tx, &run)?;
        event(
            &tx,
            Some(&project.id),
            "research_revised",
            &revision.id,
            &serde_json::json!({"revision":project.revision,"next_stage":next,"reason":reason}),
        )?;
        tx.commit()?;
        Ok(project.revision)
    }

    fn requeue_after_branch_recheck(&self, run_id: &str) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut run: ResearchRun =
            read_one(&tx, "SELECT data FROM runs WHERE id=?1", [run_id])?;
        if run.status == RunStatus::Blocked {
            run.status = RunStatus::Queued;
            run.reason = Some("重审修订已保存，等待项目重新准入".into());
            run.updated_at = now();
            put_run(&tx, &run)?;
            tx.execute(
                "UPDATE runs SET queued_at=?2 WHERE id=?1",
                params![run.id, now()],
            )?;
            event(
                &tx,
                Some(&run.project_id),
                "run_requeued_for_recheck",
                &run.id,
                &serde_json::json!({"status":run.status}),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_outcome(&self, run_id: &str, outcome: &str, reason: &str) -> Result<()> {
        if !["no_viable_direction", "research_completed"].contains(&outcome) {
            bail!("研究结果类型无效");
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut run: ResearchRun = read_one(&tx, "SELECT data FROM runs WHERE id=?1", [run_id])?;
        run.outcome = Some(outcome.into());
        run.reason = Some(reason.into());
        put_run(&tx, &run)?;
        tx.commit()?;
        Ok(())
    }
}

fn select_active_prior_remote_jobs(
    conn: &Connection,
    run_id: &str,
    manifest_id: &str,
) -> Result<Vec<(String, String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT attempt_id, manifest_id, id FROM remote_jobs \
         WHERE run_id=?1 AND manifest_id<>?2 \
         AND state IN ('submitted','queued','running','unknown','cancel_requested')",
    )?;
    let rows = stmt.query_map(params![run_id, manifest_id], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

#[cfg(test)]
mod prior_job_tests {
    use super::*;

    #[test]
    fn selects_only_active_jobs_of_other_manifests_in_the_run() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE remote_jobs(run_id TEXT, manifest_id TEXT, id TEXT, attempt_id TEXT, state TEXT);
             INSERT INTO remote_jobs VALUES
             ('r','old','one','a','running'),('r','old','two','a','failed'),
             ('r','current','three','b','running'),('other','old','four','c','running');",
        ).unwrap();
        assert_eq!(
            select_active_prior_remote_jobs(&conn, "r", "current").unwrap(),
            vec![("a".into(), "old".into(), "one".into())]
        );
    }
}

fn rebind_record_refs(
    value: &mut Value,
    mapping: &std::collections::BTreeMap<ObjectRef, ObjectRef>,
    changed: &mut Vec<(ObjectRef, ObjectRef)>,
) {
    if value
        .as_object()
        .is_some_and(|m| m.len() == 2 && m.contains_key("id") && m.contains_key("revision"))
    {
        if let Ok(reference) = serde_json::from_value::<ObjectRef>(value.clone()) {
            if let Some(updated) = mapping.get(&reference) {
                changed.push((reference, updated.clone()));
                *value = serde_json::json!(updated);
                return;
            }
        }
    }
    match value {
        Value::Array(values) => {
            for value in values {
                rebind_record_refs(value, mapping, changed);
            }
        }
        Value::Object(values) => {
            for (key, value) in values {
                if key != "reuse_basis" {
                    rebind_record_refs(value, mapping, changed);
                }
            }
        }
        _ => {}
    }
}
