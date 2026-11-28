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
        // Keep a repeat request idempotent even if a live run subsequently started.
        if let Some(reply) = self.previous_reply(request)? {
            return Ok(reply);
        }
        let mut metrics = metrics;
        metrics["verified_live"] = value!(false);
        metrics["source"] = value!("manual_unverified");
        self.mutate(request, |tx| {
            let mut policy: PolicyVariant =
                read_one(tx, "SELECT data FROM policy_variants WHERE id=?1", [id])?;
            if !matches!(policy.status, PolicyStatus::Draft | PolicyStatus::Evaluated) {
                bail!("当前政策状态不能写入评测");
            }
            if policy
                .evaluation
                .as_ref()
                .is_some_and(|v| matches!(v["status"].as_str(), Some("queued" | "running")))
            {
                bail!("实时评测进行中，不能覆盖报告");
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

    pub fn policy_evaluation_history(&self, id: &str) -> Result<Vec<Value>> {
        let conn = self.lock()?;
        let exists: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='policy_evaluation_runs')", [], |row| row.get(0))?;
        if !exists {
            return Ok(vec![]);
        }
        read_many(
            &conn,
            "SELECT data FROM policy_evaluation_runs WHERE policy_id=?1 ORDER BY rowid DESC",
            [id],
        )
    }

    /// Atomically reserve the policy evaluation slot; the request reply is durable.
    pub fn begin_policy_evaluation(&self, request: &str, id: &str, report: Value) -> Result<Value> {
        self.mutate(request, |tx| {
            let mut policy: PolicyVariant =
                read_one(tx, "SELECT data FROM policy_variants WHERE id=?1", [id])?;
            if !matches!(policy.status, PolicyStatus::Draft | PolicyStatus::Evaluated) {
                bail!("只能评测草稿或已评测策略");
            }
            if policy
                .evaluation
                .as_ref()
                .is_some_and(|v| matches!(v["status"].as_str(), Some("queued" | "running")))
            {
                bail!("此策略已有评测运行中");
            }
            tx.execute_batch("CREATE TABLE IF NOT EXISTS policy_evaluation_runs (run_id TEXT PRIMARY KEY, policy_id TEXT NOT NULL, data TEXT NOT NULL)")?;
            if let Some(previous) = policy.evaluation.as_ref().filter(|v| v["run_id"].is_string() && v["candidate"].is_object()) {
                tx.execute("INSERT OR IGNORE INTO policy_evaluation_runs(run_id,policy_id,data) VALUES (?1,?2,?3)",params![previous["run_id"].as_str(),id,json(previous)?])?;
            }
            tx.execute("INSERT INTO policy_evaluation_runs(run_id,policy_id,data) VALUES (?1,?2,?3)",params![report["run_id"].as_str().context("评测缺少运行 ID")?,id,json(&report)?])?;
            policy.metrics = value!({"passed":false,"verified_live":false});
            policy.evaluation = Some(report.clone());
            policy.updated_at = now();
            tx.execute(
                "UPDATE policy_variants SET updated_at=?2,data=?3 WHERE id=?1",
                params![id, policy.updated_at, json(&policy)?],
            )?;
            event(
                tx,
                None,
                "policy_evaluation_started",
                id,
                &value!({"run_id":report["run_id"]}),
            )?;
            Ok(report)
        })
    }

    /// Backend-only progress writer; manual/import paths never call this method.
    pub fn save_policy_evaluation(&self, id: &str, report: Value) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut policy: PolicyVariant =
            read_one(&tx, "SELECT data FROM policy_variants WHERE id=?1", [id])?;
        if policy.evaluation.as_ref().map(|v| &v["run_id"]) != Some(&report["run_id"]) {
            bail!("评测运行已被替换");
        }
        if report["candidate"]["content"] != policy.content {
            bail!("候选策略内容已改变");
        }
        if matches!(
            report["status"].as_str(),
            Some("completed" | "failed" | "interrupted")
        ) {
            policy.status = PolicyStatus::Evaluated;
            policy.metrics = report["summary"].clone();
            policy.metrics["verified_live"] = report["verified_live"].clone();
            policy.metrics["source"] = value!("live_policy_evaluation");
            policy.metrics["run_id"] = report["run_id"].clone();
        }
        if !report["summary"].is_object() {
            bail!("评测报告缺少摘要");
        }
        policy.evaluation = Some(report.clone());
        policy.updated_at = now();
        tx.execute(
            "UPDATE policy_variants SET status=?2,updated_at=?3,data=?4 WHERE id=?1",
            params![
                id,
                enum_name(policy.status)?,
                policy.updated_at,
                json(&policy)?
            ],
        )?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS policy_evaluation_runs (run_id TEXT PRIMARY KEY, policy_id TEXT NOT NULL, data TEXT NOT NULL)")?;
        tx.execute("INSERT INTO policy_evaluation_runs(run_id,policy_id,data) VALUES (?1,?2,?3) ON CONFLICT(run_id) DO UPDATE SET data=excluded.data WHERE policy_id=excluded.policy_id",params![report["run_id"].as_str().context("评测缺少运行 ID")?,id,json(&report)?])?;
        event(
            &tx,
            None,
            "policy_evaluation_progress",
            id,
            &value!({"run_id":report["run_id"],"status":report["status"],"progress":report["progress"]}),
        )?;
        tx.commit()?;
        Ok(())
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
            if policy.metrics.get("passed").and_then(Value::as_bool) != Some(true)
                || policy.metrics.get("verified_live").and_then(Value::as_bool) != Some(true)
                || !policy.evaluation.as_ref().is_some_and(|report| {
                    report["status"] == "completed" && report["verified_live"] == true
                        && report["candidate"]["content"] == policy.content
                })
            {
                bail!("需要当前策略内容的实时对照评测通过后才能晋升；手工或导入指标不可用于晋升");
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

#[cfg(test)]
mod evaluation_tests {
    use super::*;

    #[test]
    fn manual_metrics_cannot_impersonate_live_evaluation() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let store = Store::open(directory.path())?;
        let draft = store.create_policy_draft(
            "draft",
            "theory_prompt",
            "candidate",
            "research carefully",
            None,
        )?;
        let id = draft["id"].as_str().unwrap();
        let evaluated = store.evaluate_policy(
            "manual",
            id,
            value!({"passed":true,"verified_live":true,"source":"live_policy_evaluation"}),
        )?;
        assert_eq!(evaluated["metrics"]["verified_live"], false);
        assert!(
            store
                .promote_policy("promote", id, "manual improvement")
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn evaluation_progress_is_durable_and_bound_to_run() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let id;
        {
            let store = Store::open(directory.path())?;
            let draft = store.create_policy_draft(
                "draft",
                "theory_prompt",
                "candidate",
                "research carefully",
                None,
            )?;
            id = draft["id"].as_str().unwrap().to_owned();
            let mut report = value!({"run_id":"run-1","status":"queued","candidate":{"content":"research carefully"},"verified_live":false,"progress":{"completed":0,"total":8},"summary":{"passed":false}});
            store.begin_policy_evaluation("start", &id, report.clone())?;
            assert!(
                store
                    .begin_policy_evaluation("duplicate", &id, report.clone())
                    .is_err()
            );
            assert!(
                store
                    .evaluate_policy("overwrite", &id, value!({"passed":true}))
                    .is_err()
            );
            report["status"] = value!("running");
            report["progress"]["completed"] = value!(1);
            store.save_policy_evaluation(&id, report.clone())?;
            report["run_id"] = value!("wrong-run");
            assert!(store.save_policy_evaluation(&id, report).is_err());
        }
        let reopened = Store::open(directory.path())?;
        assert_eq!(
            reopened.policy(&id)?.evaluation.as_ref().unwrap()["progress"]["completed"],
            1
        );
        let mut prior = reopened.policy(&id)?.evaluation.unwrap();
        prior["status"] = value!("interrupted");
        reopened.save_policy_evaluation(&id, prior)?;
        let next = value!({"run_id":"run-2","status":"queued","candidate":{"content":"research carefully"},"verified_live":false,"summary":{"passed":false}});
        reopened.begin_policy_evaluation("restart", &id, next)?;
        let history = reopened.policy_evaluation_history(&id)?;
        assert_eq!(history.len(), 2);
        assert_eq!(history[1]["run_id"], "run-1");
        assert_eq!(history[1]["progress"]["completed"], 1);
        assert_eq!(history[1]["status"], "interrupted");
        Ok(())
    }
}
