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
            if matches!(branch.status, BranchStatus::Merged | BranchStatus::Pruned) {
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
                    reason: reason.unwrap_or_default().into(),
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
