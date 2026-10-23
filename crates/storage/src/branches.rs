use super::*;
use serde_json::json as value;

impl Store {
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
                | "merge_branch"
                | "prune_branch"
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
        let test = branch
            .test_metric
            .context("合并前需要 held-out test 指标")?;
        let trunk = branch.trunk_metric.context("合并前需要主线对照指标")?;
        let margin = branch.merge_margin.unwrap_or(0.0);
        if test <= trunk + margin {
            bail!("held-out 指标 {test:.4} 未超过主线 {trunk:.4} + margin {margin:.4}");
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
            "SELECT EXISTS(SELECT 1 FROM records WHERE project_id=?1 AND branch_id=?2 AND kind='integrity_report' AND json_extract(data,'$.body.passed')=1)",
            params![project, id],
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
