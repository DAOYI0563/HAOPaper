mod annotations;
mod artifacts;
mod backup;
mod branches;
mod browser;
pub mod checkpoint;
mod credentials;
mod evidence;
mod migrations;
mod notes;
mod paper_meta;
mod policies;
mod research;
mod workflow;

use anyhow::{Context, Result, bail};
pub use credentials::CredentialStore;
use fs2::FileExt;
use haopaper_domain::*;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

pub struct Store {
    pub(crate) connection: Mutex<Connection>,
    pub root: PathBuf,
    pub instance_id: String,
    _ownership: File,
}

impl Store {
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        fs::create_dir_all(root.as_ref())?;
        let root = fs::canonicalize(root)?;
        let ownership = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("workspace.lock"))?;
        ownership
            .try_lock_exclusive()
            .context("该数据目录已由另一个 HAOPaper 实例管理")?;
        let connection = migrations::open_workspace_database(&root)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        connection.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;",
        )?;
        let instance_id: Option<String> = connection
            .query_row(
                "SELECT value FROM workspace_meta WHERE key='instance_id'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let instance_id = instance_id.unwrap_or_else(new_id);
        connection.execute(
            "INSERT OR IGNORE INTO workspace_meta(key,value) VALUES ('instance_id',?1)",
            [&instance_id],
        )?;
        if connection.query_row("SELECT count(*) FROM settings", [], |r| r.get::<_, i64>(0))? == 0 {
            let mut defaults = Settings::default();
            // 新工作区种子：默认 Google decision（Gemini Decisions API 预设，未启用）。
            defaults.judgment_providers.push(google_decision_provider());
            connection.execute(
                "INSERT INTO settings VALUES (1,?1,?2)",
                params![json(&defaults)?, now()],
            )?;
        }
        fs::create_dir_all(root.join("research"))?;
        fs::create_dir_all(root.join("backups"))?;
        Ok(Self {
            connection: Mutex::new(connection),
            root,
            instance_id,
            _ownership: ownership,
        })
    }

    pub(crate) fn lock(&self) -> Result<MutexGuard<'_, Connection>> {
        self.connection
            .lock()
            .map_err(|_| anyhow::anyhow!("数据库写入线程异常，需要重新启动应用"))
    }

    pub fn settings(&self) -> Result<Settings> {
        let conn = self.lock()?;
        read_one(
            &conn,
            "SELECT data FROM settings ORDER BY revision DESC LIMIT 1",
            [],
        )
    }

    pub fn latest_event(&self) -> Result<i64> {
        last_event(&*self.lock()?)
    }

    pub fn save_settings(&self, request_id: &str, mut settings: Settings) -> Result<Value> {
        settings.validate()?;
        self.mutate(request_id, |tx| {
            let old: Settings = read_one(
                tx,
                "SELECT data FROM settings ORDER BY revision DESC LIMIT 1",
                [],
            )?;
            if settings.revision != old.revision {
                bail!("配置已被另一操作更新，请重新加载后保存");
            }
            settings.revision = old.revision + 1;
            for provider in &mut settings.providers {
                provider.revision = settings.revision;
            }
            for route in &mut settings.routes {
                route.revision = settings.revision;
            }
            for provider in &mut settings.judgment_providers {
                provider.revision = settings.revision;
            }
            tx.execute(
                "INSERT INTO settings VALUES (?1,?2,?3)",
                params![settings.revision, json(&settings)?, now()],
            )?;
            event(
                tx,
                None,
                "settings_changed",
                "settings",
                &serde_json::json!({"revision":settings.revision}),
            )?;
            Ok(serde_json::to_value(settings)?)
        })
    }

    pub(crate) fn mutate<F>(&self, request_id: &str, operation: F) -> Result<Value>
    where
        F: FnOnce(&Transaction<'_>) -> Result<Value>,
    {
        if request_id.trim().is_empty() || request_id.len() > 128 {
            bail!("指令标识无效");
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        if let Some(reply) = tx
            .query_row(
                "SELECT reply FROM commands WHERE request_id=?1",
                [request_id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            return Ok(serde_json::from_str(&reply)?);
        }
        let reply = operation(&tx)?;
        tx.execute(
            "INSERT INTO commands VALUES (?1,?2,?3)",
            params![request_id, json(&reply)?, now()],
        )?;
        tx.commit()?;
        Ok(reply)
    }

    pub fn previous_reply(&self, request_id: &str) -> Result<Option<Value>> {
        let conn = self.lock()?;
        let value: Option<String> = conn
            .query_row(
                "SELECT reply FROM commands WHERE request_id=?1",
                [request_id],
                |r| r.get(0),
            )
            .optional()?;
        value
            .map(|v| serde_json::from_str(&v).map_err(Into::into))
            .transpose()
    }

    pub fn workspace(&self) -> Result<WorkspaceSnapshot> {
        let settings = self.settings()?;
        let conn = self.lock()?;
        let projects = read_many(
            &conn,
            "SELECT data FROM projects ORDER BY archived,updated_at DESC",
            [],
        )?;
        let runs: Vec<ResearchRun> =
            read_many(&conn, "SELECT data FROM runs ORDER BY queued_at", [])?;
        let active_projects = runs
            .iter()
            .filter(|r| r.status == RunStatus::Running)
            .count();
        Ok(WorkspaceSnapshot {
            contract_version: CONTRACT_VERSION,
            projects,
            runs,
            active_projects,
            max_active_projects: settings.max_active_projects,
            last_event: last_event(&conn)?,
            data_directory: self.root.to_string_lossy().into(),
            instance_id: self.instance_id.clone(),
        })
    }

    pub fn project(&self, id: &str) -> Result<Project> {
        read_one(
            &*self.lock()?,
            "SELECT data FROM projects WHERE id=?1",
            [id],
        )
    }

    pub fn run(&self, id: &str) -> Result<ResearchRun> {
        read_one(&*self.lock()?, "SELECT data FROM runs WHERE id=?1", [id])
    }

    pub fn snapshot(&self, id: &str) -> Result<ProjectSnapshot> {
        let conn = self.lock()?;
        let project: Project = read_one(&conn, "SELECT data FROM projects WHERE id=?1", [id])?;
        let run: ResearchRun = read_one(
            &conn,
            "SELECT data FROM runs WHERE id=?1",
            [&project.active_run_id],
        )?;
        let gates: Vec<Record> = read_many(
            &conn,
            "SELECT data FROM records WHERE project_id=?1 AND kind='stage_gate' ORDER BY research_revision",
            [id],
        )?;
        let revisions: Vec<ResearchRevision> = read_many(
            &conn,
            "SELECT data FROM revisions WHERE project_id=?1 ORDER BY revision",
            [id],
        )?;
        let mut tasks_by_stage = vec![Vec::<TaskStatus>::new(); Stage::SIMULATION.len()];
        let stage_tasks = {
            let mut stmt = conn.prepare(
                "SELECT stage,status FROM tasks WHERE project_id=?1 AND run_id=?2 AND revision=?3 AND kind!='chat'",
            )?;
            stmt.query_map(params![id, run.id, run.research_revision], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (stage, status) in stage_tasks {
            let Ok(stage) = serde_json::from_value::<Stage>(Value::String(stage)) else {
                continue;
            };
            let Ok(status) = serde_json::from_value::<TaskStatus>(Value::String(status)) else {
                continue;
            };
            if let Some(index) = Stage::SIMULATION
                .iter()
                .position(|candidate| *candidate == stage)
            {
                tasks_by_stage[index].push(status);
            }
        }
        let stage_names = Stage::SIMULATION
            .iter()
            .map(|stage| enum_name(*stage))
            .collect::<Result<Vec<_>>>()?;
        let stage_progress = Stage::SIMULATION
            .into_iter()
            .enumerate()
            .map(|(index, stage)| {
                let task_status = if tasks_by_stage[index].contains(&TaskStatus::Unknown) {
                    Some(StageProgressStatus::Blocked)
                } else if tasks_by_stage[index].contains(&TaskStatus::CancelRequested) {
                    Some(StageProgressStatus::CancelRequested)
                } else if tasks_by_stage[index]
                    .iter()
                    .any(|status| matches!(status, TaskStatus::Dispatching | TaskStatus::Running))
                {
                    Some(StageProgressStatus::Running)
                } else if tasks_by_stage[index].contains(&TaskStatus::Queued) {
                    Some(StageProgressStatus::Queued)
                } else if tasks_by_stage[index].contains(&TaskStatus::Failed) {
                    Some(StageProgressStatus::Failed)
                } else if tasks_by_stage[index].contains(&TaskStatus::Cancelled) {
                    Some(StageProgressStatus::Cancelled)
                } else if tasks_by_stage[index].contains(&TaskStatus::Succeeded) {
                    Some(StageProgressStatus::AwaitingReview)
                } else {
                    None
                };
                let latest_gate = gates
                    .iter()
                    .filter(|gate| {
                        gate.research_revision <= run.research_revision
                            && gate.body["stage"].as_str() == Some(stage_names[index].as_str())
                    })
                    .max_by_key(|gate| gate.research_revision);
                let is_current_gate =
                    latest_gate.is_some_and(|gate| gate.research_revision == run.research_revision);
                let invalidated = latest_gate.is_some_and(|gate| {
                    revisions.iter().any(|revision| {
                        revision.number > gate.research_revision
                            && revision.number <= run.research_revision
                            && revision.affected_stages.contains(&stage)
                    })
                });
                let impact_pending = latest_gate.is_some_and(|gate| {
                    revisions.iter().any(|revision| {
                        revision.number > gate.research_revision
                            && revision.number <= run.research_revision
                            && revision.impact_state == "pending_analysis"
                    })
                });
                let status = if stage == run.stage {
                    match run.status {
                        RunStatus::Queued => StageProgressStatus::Queued,
                        RunStatus::Running => task_status.unwrap_or_else(|| {
                            if is_current_gate {
                                StageProgressStatus::Completed
                            } else {
                                StageProgressStatus::Running
                            }
                        }),
                        RunStatus::Paused => StageProgressStatus::Paused,
                        RunStatus::Blocked => StageProgressStatus::Blocked,
                        RunStatus::Failed => StageProgressStatus::Failed,
                        RunStatus::CancelRequested => StageProgressStatus::CancelRequested,
                        RunStatus::Cancelled => StageProgressStatus::Cancelled,
                        RunStatus::Closed => StageProgressStatus::Completed,
                    }
                } else if task_status.is_some_and(|status| {
                    matches!(
                        status,
                        StageProgressStatus::Blocked
                            | StageProgressStatus::CancelRequested
                            | StageProgressStatus::Running
                            | StageProgressStatus::Queued
                    )
                }) {
                    task_status.unwrap()
                } else if is_current_gate {
                    StageProgressStatus::Completed
                } else if impact_pending {
                    StageProgressStatus::AwaitingReview
                } else if latest_gate.is_some() && !invalidated {
                    StageProgressStatus::Reused
                } else {
                    task_status.unwrap_or(StageProgressStatus::NotStarted)
                };
                StageProgress { stage, status }
            })
            .collect();
        let mut tasks: Vec<ResearchTask> = read_many(
            &conn,
            "SELECT json_set(data,'$.input',json('{}')) FROM tasks WHERE project_id=?1 ORDER BY CASE WHEN status='UNKNOWN' THEN 0 ELSE 1 END,created_at DESC LIMIT 100",
            [id],
        )?;
        for task in &mut tasks {
            if task.status != TaskStatus::Unknown || task.kind != "parse_paper" {
                continue;
            }
            let Some(attempt_id) = task.attempt_id.as_deref() else {
                continue;
            };
            let external_id: Option<String> = conn
                .query_row(
                    "SELECT json_extract(data,'$.external_id') FROM attempts WHERE id=?1",
                    [attempt_id],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            let Some(external_id) = external_id else {
                continue;
            };
            let Ok(receipt) = serde_json::from_str::<Value>(&external_id) else {
                continue;
            };
            if receipt["service"] == "oxr_submission_unknown" {
                let reason = task.reason.take().unwrap_or_default();
                task.reason = Some(if reason.contains("OXR") {
                    reason
                } else {
                    format!("{reason} · OXR 提交回执待核对（避免重复提交）")
                });
                continue;
            }
            if receipt["service"] != "mineru_submission_unknown" {
                continue;
            }
            let data_id = receipt["data_id"].as_str().map(str::to_owned).or_else(|| {
                receipt["label"]
                    .as_str()
                    .map(|label| format!("{attempt_id}-{label}"))
            });
            if let Some(data_id) = data_id {
                let reason = task.reason.take().unwrap_or_default();
                task.reason = Some(if reason.contains(&data_id) {
                    reason
                } else {
                    format!("{reason} · MinerU data_id={data_id}")
                });
            }
        }
        let records = read_many(
            &conn,
            "SELECT json_remove(data,'$.body.blocks','$.body.markdown','$.body.assets','$.body.output.native','$.body.output.text','$.body.partial.native','$.body.partial.text','$.body.code.files','$.body.raw','$.body.papers','$.body.artifacts','$.body.result.text','$.body.result.nodes','$.body.receipt.result.text','$.body.receipt.result.nodes') FROM records WHERE project_id=?1 ORDER BY created_at DESC LIMIT 100",
            [id],
        )?;
        let artifacts = read_many(
            &conn,
            "SELECT data FROM artifacts WHERE project_id=?1 ORDER BY CASE WHEN json_extract(data,'$.kind')='source_pdf' THEN 0 ELSE 1 END, rowid DESC LIMIT 100",
            [id],
        )?;
        let messages = read_many(
            &conn,
            "SELECT data FROM (SELECT rowid,data,created_at FROM messages WHERE project_id=?1 ORDER BY rowid DESC LIMIT 100) ORDER BY rowid",
            [id],
        )?;
        let mut stmt =
            conn.prepare("SELECT kind,count(*) FROM records WHERE project_id=?1 GROUP BY kind")?;
        let record_counts = stmt
            .query_map([id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ProjectSnapshot {
            project,
            run,
            stage_progress,
            branches: read_many(
                &conn,
                "SELECT data FROM branches WHERE project_id=?1 ORDER BY created_at,id",
                [id],
            )?,
            pivot_decisions: read_many(
                &conn,
                "SELECT data FROM pivot_decisions WHERE project_id=?1 ORDER BY created_at,id",
                [id],
            )?,
            tasks,
            records,
            artifacts,
            messages,
            record_counts,
            last_event: last_event(&conn)?,
        })
    }

    pub fn records(
        &self,
        project: &str,
        kind: Option<&str>,
        query: &str,
        offset: u32,
        limit: u32,
    ) -> Result<Page<Record>> {
        let ranking_provider = if kind == Some("prior_work") {
            self.settings()?
                .judgment_providers
                .into_iter()
                .find(|provider| provider.enabled && provider.literature_ranking)
        } else {
            None
        };
        let conn = self.lock()?;
        let limit = limit.clamp(1, 100);
        let query = query.trim();
        let pattern = format!(
            "%{}%",
            query
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        // Trigram FTS supports arbitrary substrings of 3+ codepoints, including CJK.
        let fts = query.chars().count() >= 3;
        let from = if fts {
            "records r JOIN records_fts f ON r.rowid=f.rowid"
        } else {
            "records r"
        };
        let filter = if fts {
            "records_fts MATCH ?3"
        } else {
            "(r.title LIKE ?3 ESCAPE '\\' OR r.data LIKE ?3 ESCAPE '\\')"
        };
        let term = if fts {
            format!("\"{}\"", query.replace('"', "\"\""))
        } else {
            pattern
        };
        let clause =
            format!("FROM {from} WHERE r.project_id=?1 AND (?2 IS NULL OR r.kind=?2) AND {filter}");
        let total = conn.query_row(
            &format!("SELECT count(*) {clause}"),
            params![project, kind, term],
            |r| r.get::<_, i64>(0).map(|n| n as u64),
        )?;
        let rank_score = "(SELECT CAST(json_extract(j.data,'$.body.relevance_score') AS REAL) FROM records j WHERE j.project_id=r.project_id AND j.kind IN ('structured_judgment','laya_judgment','jev_judgment') AND json_extract(j.data,'$.body.scenario')='literature_ranking' AND json_extract(j.data,'$.body.candidate_id')=json_extract(r.data,'$.id') AND json_extract(j.data,'$.body.candidate_revision')=json_extract(r.data,'$.revision') AND json_extract(j.data,'$.body.provider_id')=?6 AND json_extract(j.data,'$.body.provider_revision')=?7 ORDER BY j.created_at DESC,j.rowid DESC LIMIT 1)";
        let ordering = format!(
            "ORDER BY CASE WHEN ?6 IS NOT NULL AND {rank_score} IS NOT NULL THEN 0 ELSE 1 END, {rank_score} DESC, r.created_at DESC"
        );
        let items = read_many(
            &conn,
            &format!(
                "SELECT json_remove(r.data,'$.body.blocks','$.body.markdown','$.body.assets','$.body.output.native','$.body.output.text','$.body.partial.native','$.body.partial.text','$.body.code.files','$.body.raw','$.body.papers','$.body.artifacts','$.body.result.text','$.body.result.nodes','$.body.receipt.result.text','$.body.receipt.result.nodes') {clause} {ordering} LIMIT ?4 OFFSET ?5"
            ),
            params![
                project,
                kind,
                term,
                limit,
                offset,
                ranking_provider
                    .as_ref()
                    .map(|provider| provider.id.as_str()),
                ranking_provider
                    .as_ref()
                    .map(|provider| provider.revision as i64),
            ],
        )?;
        Ok(Page {
            items,
            total,
            offset,
            limit,
        })
    }

    pub fn messages(&self, project: &str, offset: u32, limit: u32) -> Result<Page<ChatMessage>> {
        let conn = self.lock()?;
        let limit = limit.clamp(1, 100);
        let total = conn.query_row(
            "SELECT count(*) FROM messages WHERE project_id=?1",
            [project],
            |r| r.get::<_, i64>(0).map(|n| n as u64),
        )?;
        let items = read_many(
            &conn,
            "SELECT data FROM messages WHERE project_id=?1 ORDER BY rowid DESC LIMIT ?2 OFFSET ?3",
            params![project, limit, offset],
        )?;
        Ok(Page {
            items,
            total,
            offset,
            limit,
        })
    }

    pub fn events(&self, after: i64, project: Option<&str>) -> Result<Vec<Event>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare("SELECT sequence,project_id,kind,object_id,payload,created_at FROM events WHERE sequence>?1 AND (?2 IS NULL OR project_id=?2 OR project_id IS NULL) ORDER BY sequence LIMIT 500")?;
        let rows = stmt.query_map(params![after, project], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get::<_, String>(4)?,
                r.get(5)?,
            ))
        })?;
        rows.map(|r| {
            let (sequence, project_id, kind, object_id, payload, created_at) = r?;
            Ok(Event {
                sequence,
                project_id,
                kind,
                object_id,
                payload: serde_json::from_str(&payload)?,
                created_at,
            })
        })
        .collect()
    }

    pub fn note_event(
        &self,
        project: &str,
        kind: &str,
        object_id: &str,
        payload: &Value,
    ) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        event(&tx, Some(project), kind, object_id, payload)?;
        tx.commit()?;
        Ok(())
    }

    /// Re-stamp an artifact's recorded size after its file was rewritten on disk.
    /// The artifact row is the only record of the size that `artifact_path` checks,
    /// so a fixed code file must update it or every later read reports truncation.
    pub fn sync_artifact_size(&self, project: &str, id: &str) -> Result<u64> {
        let artifact = self.artifact(project, id)?;
        let path = self.artifact_path(project, id)?;
        let size = fs::metadata(&path).context("材料文件属性不可读")?.len();
        let size = i64::try_from(size).context("材料文件长度超出记录范围")?;
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE artifacts SET size=?3, data=json_set(data,'$.size',?3) WHERE project_id=?1 AND id=?2 AND revision=?4",
            params![project, id, size, artifact.revision],
        )?;
        event(
            &tx,
            Some(project),
            "artifact_size_synced",
            id,
            &serde_json::json!({"size": size}),
        )?;
        tx.commit()?;
        Ok(size as u64)
    }

    pub fn insert_record(&self, record: &Record) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        insert_record(&tx, record)?;
        event(
            &tx,
            Some(&record.project_id),
            "record_created",
            &record.id,
            &serde_json::json!({"kind":record.kind,"revision":record.revision}),
        )?;
        tx.commit()?;
        Ok(())
    }
    /// Persist a research revision record. Used by tests to set up a resumed
    /// repair round whose immutable revision reason is the durable failure source.
    pub fn insert_revision(&self, revision: &ResearchRevision) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO revisions VALUES (?1,?2,?3,?4)",
            params![revision.id, revision.project_id, revision.number, json(revision)?],
        )?;
        tx.commit()?;
        Ok(())
    }
    /// Overwrite a run row. Used by tests to simulate a resumed run whose
    /// `reason` has been cleared on admit.
    pub fn put_run(&self, run: &ResearchRun) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        put_run(&tx, &run)?;
        tx.commit()?;
        Ok(())
    }
}

pub(crate) fn json<T: Serialize>(value: &T) -> Result<String> {
    Ok(serde_json::to_string(value)?)
}
pub(crate) fn enum_name<T: Serialize>(value: T) -> Result<String> {
    Ok(serde_json::to_value(value)?
        .as_str()
        .context("枚举无效")?
        .to_owned())
}
pub(crate) fn read_one<T: DeserializeOwned, P: rusqlite::Params>(
    conn: &Connection,
    sql: &str,
    args: P,
) -> Result<T> {
    let data: String = conn
        .query_row(sql, args, |r| r.get(0))
        .context("未找到对应记录")?;
    Ok(serde_json::from_str(&data)?)
}
pub(crate) fn read_many<T: DeserializeOwned, P: rusqlite::Params>(
    conn: &Connection,
    sql: &str,
    args: P,
) -> Result<Vec<T>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(args, |r| r.get::<_, String>(0))?;
    rows.map(|r| Ok(serde_json::from_str(&r?)?)).collect()
}
pub(crate) fn last_event(conn: &Connection) -> Result<i64> {
    Ok(
        conn.query_row("SELECT coalesce(max(sequence),0) FROM events", [], |r| {
            r.get(0)
        })?,
    )
}
pub(crate) fn event(
    tx: &Connection,
    project: Option<&str>,
    kind: &str,
    id: &str,
    payload: &Value,
) -> Result<()> {
    tx.execute(
        "INSERT INTO events(project_id,kind,object_id,payload,created_at) VALUES (?1,?2,?3,?4,?5)",
        params![project, kind, id, json(payload)?, now()],
    )?;
    Ok(())
}
pub(crate) fn put_run(tx: &Connection, run: &ResearchRun) -> Result<()> {
    tx.execute(
        "UPDATE runs SET status=?2,stage=?3,revision=?4,data=?5 WHERE id=?1",
        params![
            run.id,
            enum_name(run.status)?,
            enum_name(run.stage)?,
            run.research_revision,
            json(run)?
        ],
    )?;
    Ok(())
}
pub(crate) fn put_task(tx: &Connection, task: &ResearchTask) -> Result<()> {
    tx.execute(
        "UPDATE tasks SET status=?2,data=?3 WHERE id=?1",
        params![task.id, enum_name(task.status)?, json(task)?],
    )?;
    Ok(())
}
pub(crate) fn insert_task(tx: &Connection, task: &ResearchTask) -> Result<()> {
    let branch_id = resolve_branch(tx, &task.project_id, task.branch_id.as_deref())?;
    tx.execute(
        "INSERT INTO tasks (id,project_id,run_id,revision,stage,kind,status,created_at,data,branch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            task.id,
            task.project_id,
            task.run_id,
            task.research_revision,
            enum_name(task.stage)?,
            task.kind,
            enum_name(task.status)?,
            task.created_at,
            json(task)?,
            branch_id
        ],
    )?;
    for dependency in &task.dependencies {
        tx.execute(
            "INSERT INTO task_dependencies VALUES (?1,?2)",
            params![task.id, dependency],
        )?;
    }
    Ok(())
}
pub(crate) fn resolve_branch(
    tx: &Connection,
    project: &str,
    requested: Option<&str>,
) -> Result<String> {
    if let Some(id) = requested {
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM branches WHERE project_id=?1 AND id=?2)",
            params![project, id],
            |row| row.get(0),
        )?;
        if !exists {
            bail!("分支不属于当前项目");
        }
        return Ok(id.to_owned());
    }
    tx.query_row(
        "SELECT id FROM branches WHERE project_id=?1 AND parent_id IS NULL LIMIT 1",
        [project],
        |row| row.get(0),
    )
    .context("项目缺少主线分支")
}

pub(crate) fn insert_record(tx: &Connection, record: &Record) -> Result<()> {
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1)",
        [&record.project_id],
        |r| r.get(0),
    )?;
    if !exists {
        bail!("成果所属项目不存在");
    }
    if let Some(run_id) = &record.run_id {
        let run: ResearchRun = read_one(tx, "SELECT data FROM runs WHERE id=?1", [run_id])?;
        if run.project_id != record.project_id {
            bail!("成果不能跨项目关联运行");
        }
    }
    let branch_id = resolve_branch(tx, &record.project_id, record.branch_id.as_deref())?;
    tx.execute(
        "INSERT INTO records (id,revision,project_id,run_id,research_revision,kind,title,applicability,created_at,data,branch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        params![
            record.id,
            record.revision,
            record.project_id,
            record.run_id,
            record.research_revision,
            record.kind,
            record.title,
            enum_name(record.applicability)?,
            record.created_at,
            json(record)?,
            branch_id
        ],
    )?;
    // A record may reference the same object twice (model output plus a
    // program-added ref); the dependency graph is a set, not a multiset.
    let mut seen = std::collections::BTreeSet::new();
    for source in &record.source_refs {
        if !seen.insert((source.id.clone(), source.revision)) {
            continue;
        }
        tx.execute(
            "INSERT INTO record_dependencies VALUES (?1,?2,?3,?4,?5)",
            params![
                record.project_id,
                record.id,
                record.revision,
                source.id,
                source.revision
            ],
        )?;
    }
    Ok(())
}
