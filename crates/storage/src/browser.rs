use super::*;

impl Store {
    pub fn browser_sessions(&self) -> Result<Vec<BrowserSession>> {
        read_many(
            &*self.lock()?,
            "SELECT data FROM browser_sessions ORDER BY last_seen DESC",
            [],
        )
    }
    pub fn save_browser_session(&self, session: &BrowserSession) -> Result<()> {
        stable_id(&session.session_id)?;
        stable_id(&session.profile_id)?;
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute("INSERT INTO browser_sessions VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET profile_id=excluded.profile_id,browser=excluded.browser,state=excluded.state,last_seen=excluded.last_seen,data=excluded.data",params![session.session_id,session.profile_id,session.browser,session.state,session.last_seen,json(session)?])?;
        event(
            &tx,
            None,
            "browser_session",
            &session.session_id,
            &serde_json::json!({"state":session.state,"browser":session.browser,"profile_id":session.profile_id}),
        )?;
        tx.commit()?;
        Ok(())
    }
    pub fn browser_actions(&self, project: &str) -> Result<Vec<BrowserActionRecord>> {
        read_many(
            &*self.lock()?,
            "SELECT json_remove(data,'$.receipt.result.text','$.receipt.result.nodes') FROM browser_actions WHERE project_id=?1 ORDER BY created_at DESC LIMIT 100",
            [project],
        )
    }
    pub fn browser_action(&self, project: &str, id: &str) -> Result<Option<BrowserActionRecord>> {
        let conn = self.lock()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT data FROM browser_actions WHERE project_id=?1 AND id=?2",
                params![project, id],
                |r| r.get(0),
            )
            .optional()?;
        raw.map(|r| serde_json::from_str(&r).map_err(Into::into))
            .transpose()
    }
    pub fn browser_scope(&self, project: &str, scope: &str) -> Result<()> {
        stable_id(scope)?;
        let belongs:bool=self.lock()?.query_row("SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND project_id=?2) OR EXISTS(SELECT 1 FROM tasks WHERE id=?1 AND project_id=?2)",params![scope,project],|r|r.get(0))?;
        if !belongs {
            bail!("浏览器任务范围不属于当前项目");
        }
        Ok(())
    }
    pub fn reserve_browser_action(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        scope: &str,
        session: &str,
        connection: &str,
        action: &BrowserAction,
    ) -> Result<BrowserActionRecord> {
        action.validate()?;
        self.browser_scope(&task.project_id, scope)?;
        if let Some(existing) = self.browser_action(&task.project_id, &task.id)? {
            return Ok(existing);
        }
        let record = BrowserActionRecord {
            id: task.id.clone(),
            project_id: task.project_id.clone(),
            run_id: task.run_id.clone(),
            task_id: task.id.clone(),
            attempt_id: attempt.id.clone(),
            scope_id: scope.into(),
            session_id: session.into(),
            connection_id: connection.into(),
            action: action.clone(),
            state: "dispatching".into(),
            created_at: now(),
            updated_at: now(),
            receipt: None,
            reason: None,
        };
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let run: ResearchRun = read_one(&tx, "SELECT data FROM runs WHERE id=?1", [&task.run_id])?;
        if run.handed_off
            || run.owner_id != self.instance_id
            || run.research_revision != task.research_revision
            || matches!(
                run.status,
                RunStatus::Cancelled | RunStatus::CancelRequested
            )
        {
            bail!("当前研究版本或调度权已改变，未派发网页动作");
        }
        tx.execute(
            "INSERT INTO browser_actions VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                record.id,
                record.project_id,
                record.run_id,
                record.task_id,
                record.attempt_id,
                record.scope_id,
                record.session_id,
                record.state,
                record.created_at,
                json(&record)?
            ],
        )?;
        event(
            &tx,
            Some(&task.project_id),
            "browser_action_dispatched",
            &record.id,
            &serde_json::json!({"session_id":session,"capability":action.capability()}),
        )?;
        tx.commit()?;
        Ok(record)
    }
    pub fn save_browser_receipt(
        &self,
        session: &str,
        id: &str,
        receipt: &Value,
    ) -> Result<BrowserActionRecord> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut record: BrowserActionRecord =
            read_one(&tx, "SELECT data FROM browser_actions WHERE id=?1", [id])?;
        if record.session_id != session
            || receipt["id"] != id
            || receipt["task_id"] != record.scope_id
        {
            bail!("网页动作回执与原会话或任务不一致");
        }
        if record.state == "completed" {
            if record.receipt.as_ref() != Some(receipt) {
                bail!("已保存的网页结果不能被不同回执覆盖");
            }
            return Ok(record);
        }
        let state = receipt["state"].as_str().context("网页动作没有状态")?;
        if !["completed", "unknown", "blocked"].contains(&state) {
            bail!("网页动作状态不受支持");
        }
        record.state = state.into();
        record.receipt = Some(receipt.clone());
        record.reason = receipt["error"]
            .as_str()
            .or_else(|| receipt["result"]["error"].as_str())
            .map(Into::into);
        record.updated_at = now();
        tx.execute(
            "UPDATE browser_actions SET state=?2,data=?3 WHERE id=?1",
            params![id, record.state, json(&record)?],
        )?;
        event(
            &tx,
            Some(&record.project_id),
            "browser_action_receipt",
            id,
            &serde_json::json!({"state":record.state}),
        )?;
        tx.commit()?;
        Ok(record)
    }
    pub fn mark_browser_unknown(
        &self,
        session: &str,
        connection: &str,
        reason: &str,
    ) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut actions: Vec<BrowserActionRecord> = read_many(
            &tx,
            "SELECT data FROM browser_actions WHERE session_id=?1 AND json_extract(data,'$.connection_id')=?2 AND state='dispatching'",
            params![session, connection],
        )?;
        for record in &mut actions {
            record.state = "unknown".into();
            record.reason = Some(reason.into());
            record.updated_at = now();
            tx.execute(
                "UPDATE browser_actions SET state='unknown',data=?2 WHERE id=?1",
                params![record.id, json(record)?],
            )?;
            event(
                &tx,
                Some(&record.project_id),
                "browser_action_unknown",
                &record.id,
                &serde_json::json!({"reason":reason}),
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn claim_browser_recovery(&self) -> Result<Option<(ResearchTask, TaskAttempt)>> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut tasks: Vec<ResearchTask> = read_many(
            &tx,
            "SELECT t.data FROM tasks t JOIN browser_actions b ON t.id=b.task_id JOIN runs r ON t.run_id=r.id WHERE t.status='UNKNOWN' AND b.state='completed' AND json_extract(r.data,'$.owner_id')=?1 AND coalesce(json_extract(r.data,'$.handed_off'),0)=0 ORDER BY t.created_at LIMIT 1",
            [&self.instance_id],
        )?;
        let Some(mut task) = tasks.pop() else {
            return Ok(None);
        };
        let mut attempt: TaskAttempt = read_one(
            &tx,
            "SELECT data FROM attempts WHERE id=?1",
            [task.attempt_id.as_deref().context("网页恢复缺少原尝试")?],
        )?;
        task.status = TaskStatus::Running;
        task.reason = Some("使用已保存的网页回执恢复，不重发动作".into());
        attempt.status = TaskStatus::Running;
        put_task(&tx, &task)?;
        tx.execute(
            "UPDATE attempts SET status='RUNNING',data=?2 WHERE id=?1",
            params![attempt.id, json(&attempt)?],
        )?;
        tx.commit()?;
        Ok(Some((task, attempt)))
    }
    pub fn recover_browser_connections(&self) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute("UPDATE browser_sessions SET state='disconnected',data=json_set(data,'$.state','disconnected','$.reason','应用重启，等待扩展重新连接')",[])?;
        tx.execute("UPDATE browser_actions SET state='unknown',data=json_set(data,'$.state','unknown','$.reason','应用退出前未保存终态，先核对回执，不重放动作') WHERE state='dispatching'",[])?;
        tx.commit()?;
        Ok(())
    }
}
