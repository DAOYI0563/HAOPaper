use super::*;
use serde_json::json as value;

impl Store {
    pub fn policies(&self) -> Result<Vec<PolicyVariant>> {
        let conn = self.lock()?;
        read_many(
            &conn,
            "SELECT data FROM policy_variants ORDER BY kind, created_at, id",
            [],
        )
    }

    pub fn promoted_policy(&self, kind: &str) -> Result<Option<PolicyVariant>> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT data FROM policy_variants WHERE kind=?1 AND status='promoted' ORDER BY updated_at DESC LIMIT 1",
            [kind],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|data| serde_json::from_str(&data).map_err(Into::into))
        .transpose()
    }

    pub fn policy(&self, id: &str) -> Result<PolicyVariant> {
        let conn = self.lock()?;
        read_one(&conn, "SELECT data FROM policy_variants WHERE id=?1", [id])
    }

    pub fn create_policy_draft(
        &self,
        request: &str,
        kind: &str,
        name: &str,
        content: &str,
        baseline: Option<String>,
    ) -> Result<Value> {
        if !POLICY_KINDS.contains(&kind) {
            bail!("不支持的政策类型");
        }
        let name = name.trim();
        let content = content.trim();
        if name.is_empty() || content.is_empty() {
            bail!("政策名称和内容不能为空");
        }
        self.mutate(request, |tx| {
            let at = now();
            let policy = PolicyVariant {
                id: new_id(),
                kind: kind.into(),
                name: name.into(),
                content: content.into(),
                status: PolicyStatus::Draft,
                baseline,
                metrics: value!({}),
                evaluation: None,
                notes: String::new(),
                created_at: at.clone(),
                updated_at: at,
                promoted_at: None,
                rolled_back_at: None,
            };
            tx.execute(
                "INSERT INTO policy_variants VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![
                    policy.id,
                    policy.kind,
                    policy.name,
                    enum_name(policy.status)?,
                    policy.created_at,
                    policy.updated_at,
                    json(&policy)?
                ],
            )?;
            event(
                tx,
                None,
                "policy_created",
                &policy.id,
                &value!({"kind": policy.kind, "name": policy.name}),
            )?;
            Ok(serde_json::to_value(policy)?)
        })
    }

    pub fn evaluate_policy(&self, request: &str, id: &str, metrics: Value) -> Result<Value> {
        if !metrics.is_object() {
            bail!("评测结果必须是 JSON 对象");
        }
        self.mutate(request, |tx| {
            let mut policy: PolicyVariant =
                read_one(tx, "SELECT data FROM policy_variants WHERE id=?1", [id])?;
            if !matches!(policy.status, PolicyStatus::Draft | PolicyStatus::Evaluated) {
                bail!("当前政策状态不能写入评测");
            }
            policy.status = PolicyStatus::Evaluated;
            policy.evaluation = Some(metrics.clone());
            policy.metrics = metrics;
            policy.updated_at = now();
            tx.execute(
                "UPDATE policy_variants SET status=?2,updated_at=?3,data=?4 WHERE id=?1",
                params![
                    policy.id,
                    enum_name(policy.status)?,
                    policy.updated_at,
                    json(&policy)?
                ],
            )?;
            event(
                tx,
                None,
                "policy_evaluated",
                &policy.id,
                &value!({"metrics": policy.metrics}),
            )?;
            Ok(serde_json::to_value(policy)?)
        })
    }

    pub fn import_policy_evaluation(&self, request: &str, id: &str, path: &str) -> Result<Value> {
        let metadata = fs::metadata(path).with_context(|| format!("无法读取评测结果 {path}"))?;
        if metadata.len() > 4 * 1024 * 1024 {
            bail!("评测结果文件过大");
        }
        let value: Value = serde_json::from_slice(
            &fs::read(path).with_context(|| format!("无法读取评测结果 {path}"))?,
        )
        .with_context(|| format!("评测结果不是有效 JSON：{path}"))?;
        let summary = value
            .get("summary")
            .and_then(Value::as_object)
            .context("评测结果缺少 summary")?;
        let total = summary.get("total").and_then(Value::as_u64).unwrap_or(0);
        let passed = summary.get("passed").and_then(Value::as_u64).unwrap_or(0);
        let failed = summary.get("failed").and_then(Value::as_u64).unwrap_or(0);
        let errors = summary.get("errors").and_then(Value::as_u64).unwrap_or(0);
        if total == 0 {
            bail!("评测结果没有任务");
        }
        let metrics = value!({
            "source": "eval_run",
            "run_id": value.get("run_id"),
            "mode": value.get("mode"),
            "passed": failed == 0 && errors == 0,
            "total": total,
            "passed_tasks": passed,
            "failed": failed,
            "errors": errors,
            "regressions": summary.get("regressions").cloned().unwrap_or(Value::Null),
        });
        self.evaluate_policy(request, id, metrics)
    }

    pub fn promote_policy(&self, request: &str, id: &str, reason: &str) -> Result<Value> {
        if reason.trim().is_empty() {
            bail!("晋升必须填写理由");
        }
        self.mutate(request, |tx| {
            let mut policy: PolicyVariant = read_one(
                tx,
                "SELECT data FROM policy_variants WHERE id=?1",
                [id],
            )?;
            if policy.status != PolicyStatus::Evaluated {
                bail!("只有已评测的政策可以晋升");
            }
            if policy.metrics.get("passed").and_then(Value::as_bool) != Some(true) {
                bail!("评测未通过，不能晋升");
            }
            let mut previous: Vec<PolicyVariant> = read_many(
                tx,
                "SELECT data FROM policy_variants WHERE kind=?1 AND status='promoted'",
                [&policy.kind],
            )?;
            for old in &mut previous {
                old.status = PolicyStatus::Superseded;
                old.updated_at = now();
                tx.execute(
                    "UPDATE policy_variants SET status=?2,updated_at=?3,data=?4 WHERE id=?1",
                    params![old.id, enum_name(old.status)?, old.updated_at, json(old)?],
                )?;
            }
            let at = now();
            policy.status = PolicyStatus::Promoted;
            policy.promoted_at = Some(at.clone());
            policy.updated_at = at;
            policy.notes = reason.trim().into();
            tx.execute(
                "UPDATE policy_variants SET status=?2,updated_at=?3,data=?4 WHERE id=?1",
                params![
                    policy.id,
                    enum_name(policy.status)?,
                    policy.updated_at,
                    json(&policy)?
                ],
            )?;
            event(
                tx,
                None,
                "policy_promoted",
                &policy.id,
                &value!({"kind": policy.kind, "reason": policy.notes, "superseded": previous.len()}),
            )?;
            Ok(serde_json::to_value(policy)?)
        })
    }

    pub fn rollback_policy(&self, request: &str, id: &str, reason: &str) -> Result<Value> {
        if reason.trim().is_empty() {
            bail!("回滚必须填写理由");
        }
        self.mutate(request, |tx| {
            let mut policy: PolicyVariant =
                read_one(tx, "SELECT data FROM policy_variants WHERE id=?1", [id])?;
            if policy.status != PolicyStatus::Promoted {
                bail!("只有已晋升的政策可以回滚");
            }
            let at = now();
            policy.status = PolicyStatus::RolledBack;
            policy.rolled_back_at = Some(at.clone());
            policy.updated_at = at;
            policy.notes = reason.trim().into();
            tx.execute(
                "UPDATE policy_variants SET status=?2,updated_at=?3,data=?4 WHERE id=?1",
                params![
                    policy.id,
                    enum_name(policy.status)?,
                    policy.updated_at,
                    json(&policy)?
                ],
            )?;
            event(
                tx,
                None,
                "policy_rolled_back",
                &policy.id,
                &value!({"kind": policy.kind, "reason": policy.notes}),
            )?;
            Ok(serde_json::to_value(policy)?)
        })
    }
}
