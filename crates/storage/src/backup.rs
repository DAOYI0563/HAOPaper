use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};

// Deliberately create a project-only database. Copying the workspace database and
// deleting other projects would leave their data in SQLite's free pages.
const PROJECT_TABLES: &[(&str, &str)] = &[
    ("projects", "id=?1"),
    ("runs", "project_id=?1"),
    ("revisions", "project_id=?1"),
    ("tasks", "project_id=?1"),
    (
        "task_dependencies",
        "task_id IN (SELECT id FROM tasks WHERE project_id=?1)",
    ),
    ("attempts", "project_id=?1"),
    ("records", "project_id=?1"),
    ("record_dependencies", "project_id=?1"),
    ("artifacts", "project_id=?1"),
    ("messages", "project_id=?1"),
    ("checkpoints", "project_id=?1"),
    ("remote_jobs", "project_id=?1"),
    ("browser_actions", "project_id=?1"),
    (
        "commands",
        "request_id IN (SELECT json_extract(data,'$.command_id') FROM messages WHERE project_id=?1)",
    ),
];

impl Store {
    pub fn backups(&self, project: &str) -> Result<Vec<BackupJob>> {
        let conn = self.lock()?;
        let mut query = conn.prepare("SELECT id,project_id,trigger_id,state,created_at,data FROM backup_jobs WHERE project_id=?1 ORDER BY rowid DESC")?;
        let rows = query.query_map([project], backup_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn request_backup(
        &self,
        request: &str,
        project: &str,
        destination: Option<String>,
        handoff: bool,
    ) -> Result<Value> {
        self.mutate(request, |tx| {
            let project: Project = read_one(tx, "SELECT data FROM projects WHERE id=?1", [project])?;
            let mut run: ResearchRun = read_one(tx, "SELECT data FROM runs WHERE id=?1", [&project.active_run_id])?;
            if handoff {
                if run.handed_off || run.owner_id != self.instance_id { bail!("本机没有可移交的调度权"); }
                // Local writes must finish before publishing a transferable controller.
                let active: i64 = tx.query_row("SELECT count(*) FROM tasks WHERE project_id=?1 AND status IN ('DISPATCHING','RUNNING','CANCEL_REQUESTED')", [&project.id], |r| r.get(0))?;
                if active != 0 { bail!("请先暂停研究，等待当前本地请求保存回执后再移交；远端作业无需重新提交"); }
                run.handed_off = true;
                run.reason = Some("已交出本机调度权，等待迁移恢复；不会新增研究任务".into());
                put_run(tx, &run)?;
            }
            let job = BackupJob { id:new_id(), project_id:project.id.clone(), state:"queued".into(), created_at:now(), trigger_id:None, destination, handoff, snapshot_at:None, research_revision:None, stage:None, directory:None, copied_bytes:0, total_bytes:0, gaps:vec![], error:None, next_retry_at:None };
            tx.execute("INSERT INTO backup_jobs VALUES (?1,?2,NULL,'queued',?3,?4)", params![job.id,project.id,job.created_at,json(&job)?])?;
            event(tx, Some(&project.id), "backup_queued", &job.id, &serde_json::to_value(&job)?)?;
            Ok(serde_json::to_value(job)?)
        })
    }

    pub fn control_backup(&self, request: &str, id: &str, action: &str) -> Result<Value> {
        self.mutate(request, |tx| {
            let mut job = tx.query_row("SELECT id,project_id,trigger_id,state,created_at,data FROM backup_jobs WHERE id=?1", [id], backup_row)?;
            match action {
                "cancel" if ["queued","running","waiting"].contains(&job.state.as_str()) => job.state="cancelled".into(),
                "retry" if ["waiting","cancelled","incomplete"].contains(&job.state.as_str()) => {job.state="queued".into();job.error=None;job.next_retry_at=None;},
                _ => bail!("当前备份状态不支持此操作"),
            }
            put_backup(tx, &job)?;
            event(tx,Some(&job.project_id),"backup_updated",id,&serde_json::to_value(&job)?)?;
            Ok(serde_json::to_value(job)?)
        })
    }

    pub fn process_backup(&self) -> Result<bool> {
        let writer = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.root.join("backup-writer.lock"))?;
        if writer.try_lock_exclusive().is_err() {
            return Ok(false);
        }
        let mut job = {
            let conn = self.lock()?;
            conn.query_row("SELECT id,project_id,trigger_id,state,created_at,data FROM backup_jobs WHERE state IN ('queued','running','waiting') AND (json_extract(data,'$.next_retry_at') IS NULL OR json_extract(data,'$.next_retry_at')<=?1) ORDER BY rowid LIMIT 1",[now()],backup_row).optional()?
        };
        let Some(mut job) = job.take() else {
            return Ok(false);
        };
        job.state = "running".into();
        job.error = None;
        self.save_backup(&job)?;
        let outcome = self.write_backup(&mut job);
        if self.backup_cancelled(&job.id)? {
            return Ok(true);
        }
        match outcome {
            Ok(()) => {
                job.state = if job.gaps.is_empty() {
                    "completed"
                } else {
                    "incomplete"
                }
                .into();
                job.next_retry_at = None;
            }
            Err(error) => {
                job.state = "waiting".into();
                job.error = Some(format!("{error:#}"));
                job.next_retry_at = Some(
                    (chrono::Utc::now() + chrono::Duration::seconds(60))
                        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                );
            }
        }
        self.save_backup(&job)?;
        Ok(true)
    }

    fn write_backup(&self, job: &mut BackupJob) -> Result<()> {
        let settings = self.settings()?;
        let backup_root = job
            .destination
            .as_ref()
            .or(settings.backup_directory.as_ref())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.root.join("backups"));
        // Do not recreate an unavailable removable drive as a different target.
        if !backup_root.exists() {
            let parent = backup_root.parent().context("备份目标路径无效")?;
            if !parent.is_dir() {
                bail!("备份磁盘或父目录暂不可用");
            }
            fs::create_dir(&backup_root)?;
        }
        let backup_root = fs::canonicalize(backup_root)?;
        let project_root = self.project_directory(&job.project_id)?;
        if backup_root.starts_with(&project_root) {
            bail!("备份目标必须位于项目目录之外");
        }
        let repository = backup_root.join(&job.project_id);
        fs::create_dir_all(repository.join("points"))?;
        fs::create_dir_all(repository.join("objects"))?;
        let previous = self
            .backups(&job.project_id)?
            .into_iter()
            .filter(|b| b.id != job.id && ["completed", "incomplete"].contains(&b.state.as_str()))
            .find_map(|b| {
                b.directory
                    .map(PathBuf::from)
                    .filter(|p| p.starts_with(&repository))
            })
            .and_then(|point| {
                read_json::<BackupManifest>(&point.join("manifest.json"))
                    .ok()
                    .map(|m| (point, m))
            });
        let previous_files = previous
            .as_ref()
            .map(|(point, m)| {
                m.files
                    .iter()
                    .filter(|f| f.artifact.is_none())
                    .filter_map(|f| {
                        resolve_backup_file(point, f)
                            .ok()
                            .map(|path| (f.path.clone(), (f.clone(), path)))
                    })
                    .collect::<BTreeMap<_, _>>()
            })
            .unwrap_or_default();
        let point = repository.join("points").join(&job.id);
        // Previously published recovery points are immutable, including incomplete ones.
        if point.exists() {
            let previous: BackupManifest = read_json(&point.join("manifest.json"))?;
            if previous.gaps.is_empty() {
                self.apply_backup_result(job, &point, &previous);
                return Ok(());
            }
            job.id = self.replace_incomplete_job(job)?;
        }
        let point = repository.join("points").join(&job.id);
        let staging = repository
            .join("points")
            .join(format!(".{}.partial", job.id));
        fs::create_dir_all(&staging)?;
        let state_path = staging.join("snapshot.json");
        let mut manifest: BackupManifest;
        if state_path.is_file() {
            manifest = read_json(&state_path)?;
        } else {
            // Checkpoint writer and SQLite writer are held only while freezing the
            // metadata and mutable history files; immutable artifact copies follow.
            let history_lock = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(self.root.join("checkpoint-writer.lock"))?;
            history_lock.lock_exclusive()?;
            let conn = self.lock()?;
            let project: Project = read_one(
                &conn,
                "SELECT data FROM projects WHERE id=?1",
                [&job.project_id],
            )?;
            let run: ResearchRun = read_one(
                &conn,
                "SELECT data FROM runs WHERE id=?1",
                [&project.active_run_id],
            )?;
            let db_path = staging.join("project.sqlite3");
            if db_path.exists() {
                fs::remove_file(&db_path)?;
            }
            let mut frozen = Connection::open(&db_path)?;
            super::migrations::migrate(&mut frozen)?;
            {
                let tx = frozen.transaction()?;
                copy_project_tables(&conn, &tx, &project.id)?;
                let settings: Settings = read_one(
                    &conn,
                    "SELECT data FROM settings ORDER BY revision DESC LIMIT 1",
                    [],
                )?;
                tx.execute(
                    "INSERT INTO settings VALUES (?1,?2,?3)",
                    params![settings.revision, json(&settings)?, now()],
                )?;
                tx.commit()?;
            }
            frozen.close().map_err(|(_, e)| e)?;
            manifest = BackupManifest {
                format_version: 1,
                schema_version: SCHEMA_VERSION,
                id: job.id.clone(),
                project_id: project.id.clone(),
                run_id: run.id,
                source_instance_id: self.instance_id.clone(),
                created_at: now(),
                research_revision: project.revision,
                stage: run.stage,
                handoff: job.handoff,
                files: vec![],
                gaps: vec![],
            };
            let artifacts: Vec<Artifact> = read_many(
                &conn,
                "SELECT data FROM artifacts WHERE project_id=?1 ORDER BY rowid",
                [&project.id],
            )?;
            let prefix = format!("research/{}/", project.id);
            for artifact in artifacts {
                let path = artifact.relative_path.replace('\\', "/");
                let path = path
                    .strip_prefix(&prefix)
                    .context("材料不属于当前项目目录")?
                    .to_owned();
                relative_path(&path)?;
                stable_id(&artifact.id)?;
                manifest.files.push(BackupFile {
                    path,
                    stored_path: format!("../../objects/{}/r{}", artifact.id, artifact.revision),
                    size: artifact.size,
                    artifact: Some(ObjectRef {
                        id: artifact.id,
                        revision: artifact.revision,
                    }),
                });
            }
            let active:i64=conn.query_row("SELECT count(*) FROM tasks WHERE project_id=?1 AND status IN ('RUNNING','DISPATCHING','UNKNOWN','CANCEL_REQUESTED')",[&project.id],|r|r.get(0))?;
            if active > 0 {
                manifest.gaps.push(format!(
                    "快照时有 {active} 个在途任务；后续结果未包含，需要按原标识核对"
                ));
            }
            let remote:i64=conn.query_row("SELECT count(*) FROM remote_jobs j WHERE j.project_id=?1 AND NOT EXISTS (SELECT 1 FROM records r WHERE r.project_id=j.project_id AND r.kind='simulation_shard' AND json_extract(r.data,'$.body.receipt.shard_id')=j.id)",[&project.id],|r|r.get(0))?;
            if remote > 0 {
                manifest
                    .gaps
                    .push(format!("有 {remote} 个远端分片尚未登记本地完整结果"));
            }
            let known: BTreeSet<_> = manifest.files.iter().map(|f| f.path.clone()).collect();
            for entry in walkdir::WalkDir::new(&project_root)
                .follow_links(false)
                .into_iter()
                .filter_entry(|e| {
                    !["artifacts", ".venv", "node_modules", "__pycache__"]
                        .iter()
                        .any(|skip| e.file_name() == std::ffi::OsStr::new(skip))
                })
            {
                let entry = entry?;
                if entry.file_type().is_dir() {
                    continue;
                }
                let relative = entry
                    .path()
                    .strip_prefix(&project_root)?
                    .to_str()
                    .context("项目文件名不是有效 UTF-8")?
                    .replace('\\', "/");
                if known.contains(&relative) {
                    continue;
                }
                if entry.file_type().is_symlink()
                    || relative.ends_with(".partial")
                    || relative.ends_with(".lock")
                {
                    manifest
                        .gaps
                        .push(format!("未冻结链接或正在写入的文件：{relative}"));
                    continue;
                }
                relative_path(&relative)?;
                let before = entry.metadata()?;
                let file = freeze_work_file(entry.path(), &relative, &staging, &previous_files)?;
                let after = entry.metadata()?;
                if before.len() != after.len() || before.modified()? != after.modified()? {
                    manifest.gaps.push(format!("冻结期间发生变更：{relative}"));
                    continue;
                }
                manifest.files.push(file);
            }
            let exports: Vec<Record> = read_many(
                &conn,
                "SELECT data FROM records WHERE project_id=?1 AND kind='research_package' ORDER BY rowid",
                [&project.id],
            )?;
            let mut export_ids = BTreeSet::new();
            for record in exports {
                let Some(snapshot) = record.body["snapshot_id"].as_str() else {
                    continue;
                };
                stable_id(snapshot)?;
                if !export_ids.insert(snapshot.to_owned())
                    || project_root
                        .join("restored_exports")
                        .join(snapshot)
                        .is_dir()
                {
                    continue;
                }
                let Some(directory) = record.body["directory"].as_str() else {
                    continue;
                };
                let source = match fs::canonicalize(directory) {
                    Ok(path) => path,
                    Err(_) => {
                        manifest
                            .gaps
                            .push(format!("已导出的成果目录暂不可用：{snapshot}"));
                        continue;
                    }
                };
                if source.starts_with(&project_root) {
                    continue;
                }
                let index: Value = read_json(&source.join("index.json"))?;
                if index["project_id"] != project.id || index["snapshot_id"] != snapshot {
                    bail!("外部成果目录的项目或快照身份不匹配");
                }
                for entry in walkdir::WalkDir::new(&source).follow_links(false) {
                    let entry = entry?;
                    if entry.file_type().is_dir() {
                        continue;
                    }
                    if entry.file_type().is_symlink() {
                        manifest.gaps.push(format!(
                            "外部成果中的链接未备份：{}",
                            entry.path().display()
                        ));
                        continue;
                    }
                    let tail = entry
                        .path()
                        .strip_prefix(&source)?
                        .to_str()
                        .context("成果文件名不是有效 UTF-8")?
                        .replace('\\', "/");
                    relative_path(&tail)?;
                    let path = format!("restored_exports/{snapshot}/{tail}");
                    let before = entry.metadata()?;
                    let file = freeze_work_file(entry.path(), &path, &staging, &previous_files)?;
                    let after = entry.metadata()?;
                    if before.len() != after.len() || before.modified()? != after.modified()? {
                        manifest
                            .gaps
                            .push(format!("成果文件在冻结期间发生变更：{path}"));
                        continue;
                    }
                    manifest.files.push(file);
                }
            }
            drop(conn);
            write_json(&state_path, &manifest)?;
        }
        job.snapshot_at = Some(manifest.created_at.clone());
        job.stage = Some(manifest.stage);
        job.research_revision = Some(manifest.research_revision);
        job.total_bytes = manifest.files.iter().map(|f| f.size).sum();
        job.copied_bytes = 0;
        self.save_backup(job)?;
        let mut present = vec![];
        for entry in &manifest.files {
            if self.backup_cancelled(&job.id)? {
                bail!("用户已取消备份，已有恢复点保留");
            }
            let destination = resolve_backup_file(&staging, entry)?;
            if entry.artifact.is_some() && !destination.is_file() {
                let source = project_root.join(&entry.path);
                if !source.is_file() {
                    manifest.gaps.push(format!("材料缺失：{}", entry.path));
                    continue;
                }
                if fs::metadata(&source)?.len() != entry.size {
                    manifest
                        .gaps
                        .push(format!("材料尺寸已改变：{}", entry.path));
                    continue;
                }
                let mut progress = 0;
                copy_file(
                    &source,
                    &destination,
                    || self.backup_cancelled(&job.id),
                    |bytes| {
                        if bytes - progress >= 8 * 1024 * 1024 {
                            progress = bytes;
                            self.backup_progress(&job.id, job.copied_bytes + bytes)?;
                        }
                        Ok(())
                    },
                )?;
            }
            if !destination.is_file() || fs::metadata(&destination)?.len() != entry.size {
                manifest
                    .gaps
                    .push(format!("备份材料缺失或尺寸不符：{}", entry.path));
                continue;
            }
            job.copied_bytes += entry.size;
            present.push(entry.clone());
            self.backup_progress(&job.id, job.copied_bytes)?;
        }
        manifest.files = present;
        manifest.gaps.sort();
        manifest.gaps.dedup();
        write_json(&staging.join("manifest.json"), &manifest)?;
        fs::rename(&staging, &point)?;
        self.apply_backup_result(job, &point, &manifest);
        Ok(())
    }

    fn replace_incomplete_job(&self, job: &BackupJob) -> Result<String> {
        // Retrying a published incomplete point creates another point; old readers keep
        // the exact original manifest and missing-material declaration.
        let new_id = new_id();
        let mut next = job.clone();
        next.id = new_id.clone();
        next.directory = None;
        next.state = "running".into();
        next.trigger_id = None;
        next.created_at = now();
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE backup_jobs SET state='incomplete' WHERE id=?1",
            [&job.id],
        )?;
        tx.execute(
            "INSERT INTO backup_jobs VALUES (?1,?2,NULL,'running',?3,?4)",
            params![next.id, next.project_id, next.created_at, json(&next)?],
        )?;
        tx.commit()?;
        Ok(new_id)
    }

    fn apply_backup_result(&self, job: &mut BackupJob, path: &Path, manifest: &BackupManifest) {
        job.directory = Some(path.to_string_lossy().into());
        job.snapshot_at = Some(manifest.created_at.clone());
        job.research_revision = Some(manifest.research_revision);
        job.stage = Some(manifest.stage);
        job.gaps = manifest.gaps.clone();
        job.copied_bytes = manifest.files.iter().map(|f| f.size).sum();
    }
    fn save_backup(&self, job: &BackupJob) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        // A concurrent cancel must not be overwritten by progress or completion.
        let current: String = tx.query_row(
            "SELECT state FROM backup_jobs WHERE id=?1",
            [&job.id],
            |r| r.get(0),
        )?;
        if current == "cancelled" && job.state != "queued" {
            return Ok(());
        }
        put_backup(&tx, job)?;
        event(
            &tx,
            Some(&job.project_id),
            "backup_updated",
            &job.id,
            &serde_json::to_value(job)?,
        )?;
        tx.commit()?;
        Ok(())
    }
    fn backup_progress(&self, id: &str, bytes: u64) -> Result<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute("UPDATE backup_jobs SET data=json_set(data,'$.copied_bytes',?2) WHERE id=?1 AND state='running'",params![id,i64::try_from(bytes)?])?;
        let project: String = tx.query_row(
            "SELECT project_id FROM backup_jobs WHERE id=?1",
            [id],
            |r| r.get(0),
        )?;
        event(
            &tx,
            Some(&project),
            "backup_progress",
            id,
            &serde_json::json!({"copied_bytes":bytes}),
        )?;
        tx.commit()?;
        Ok(())
    }
    fn backup_cancelled(&self, id: &str) -> Result<bool> {
        Ok(self.lock()?.query_row(
            "SELECT state='cancelled' FROM backup_jobs WHERE id=?1",
            [id],
            |r| r.get(0),
        )?)
    }

    pub fn export_backup(&self, id: &str, destination: &Path) -> Result<Value> {
        let job = {
            let conn = self.lock()?;
            conn.query_row("SELECT id,project_id,trigger_id,state,created_at,data FROM backup_jobs WHERE id=?1",[id],backup_row)?
        };
        if !["completed", "incomplete"].contains(&job.state.as_str()) {
            bail!("备份尚未发布恢复点");
        }
        let point = PathBuf::from(job.directory.context("备份目录缺失")?);
        let mut manifest: BackupManifest = read_json(&point.join("manifest.json"))?;
        if destination.exists() {
            bail!("目标文件已存在，请选择新文件名");
        }
        if !destination.parent().is_some_and(Path::is_dir) {
            bail!("导出目录不存在");
        }
        let temporary = destination.with_extension(format!("{}.partial", new_id()));
        let result = (|| -> Result<()> {
            let file = OpenOptions::new()
                .create_new(true)
                .read(true)
                .write(true)
                .open(&temporary)?;
            let mut zip = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored)
                .large_file(true);
            zip.start_file("project.sqlite3", options)?;
            std::io::copy(&mut File::open(point.join("project.sqlite3"))?, &mut zip)?;
            for (index, entry) in manifest.files.iter_mut().enumerate() {
                let source = resolve_backup_file(&point, entry)?;
                if fs::metadata(&source)?.len() != entry.size {
                    bail!("备份材料尺寸不符：{}", entry.path);
                }
                entry.stored_path = format!("materials/{index}");
                zip.start_file(&entry.stored_path, options)?;
                std::io::copy(&mut File::open(source)?, &mut zip)?;
            }
            zip.start_file("manifest.json", options)?;
            serde_json::to_writer_pretty(&mut zip, &manifest)?;
            zip.finish()?.sync_all()?;
            fs::rename(&temporary, destination)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result?;
        Ok(
            serde_json::json!({"path":destination,"complete":manifest.gaps.is_empty(),"gaps":manifest.gaps,"project_id":manifest.project_id}),
        )
    }

    pub fn restore_project(&self, request: &str, source: &Path) -> Result<Value> {
        if let Some(reply) = self.previous_reply(request)? {
            return Ok(reply);
        }
        let root = self.root.join("restore-staging").join(new_id());
        fs::create_dir_all(&root)?;
        let extracted = root.join("package");
        let point = if source.is_dir() {
            fs::canonicalize(source)?
        } else {
            extract_backup(source, &extracted)?;
            extracted
        };
        let manifest: BackupManifest = read_json(&point.join("manifest.json"))?;
        if manifest.format_version != 1
            || manifest.schema_version > SCHEMA_VERSION
            || manifest.schema_version == 0
        {
            bail!("备份格式或数据版本不兼容，请使用匹配版本的 HAOPaper；原包保留");
        }
        stable_id(&manifest.project_id)?;
        stable_id(&manifest.run_id)?;
        stable_id(&manifest.id)?;
        {
            let conn = self.lock()?;
            if conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1)",
                [&manifest.project_id],
                |r| r.get::<_, bool>(0),
            )? {
                bail!("此工作区已有相同项目，未覆盖或合并；请使用另一工作区恢复");
            }
        }
        let database_copy = root.join("restoring.sqlite3");
        copy_file(
            &point.join("project.sqlite3"),
            &database_copy,
            || Ok(false),
            |_| Ok(()),
        )?;
        let mut db = Connection::open(&database_copy)?;
        let actual_version: u32 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if actual_version != manifest.schema_version {
            bail!("迁移包声明的数据版本与数据库不一致");
        }
        super::migrations::migrate(&mut db)?;
        db.execute_batch("PRAGMA trusted_schema=OFF;")?;
        let integrity: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        if integrity != "ok" {
            bail!("备份数据库完整性检查未通过");
        }
        if db.prepare("PRAGMA foreign_key_check")?.exists([])? {
            bail!("备份对象关系不完整");
        }
        let count: i64 = db.query_row("SELECT count(*) FROM projects", [], |r| r.get(0))?;
        let project: Project = read_one(
            &db,
            "SELECT data FROM projects WHERE id=?1",
            [&manifest.project_id],
        )?;
        if count != 1
            || project.id != manifest.project_id
            || project.active_run_id != manifest.run_id
        {
            bail!("备份项目身份不匹配");
        }
        let project_staging = root.join("project");
        fs::create_dir_all(&project_staging)?;
        let mut seen = BTreeSet::new();
        for entry in &manifest.files {
            relative_path(&entry.path)?;
            if !seen.insert(entry.path.to_ascii_lowercase()) {
                bail!("备份中有重复或大小写冲突路径");
            }
            let file = resolve_backup_file(&point, entry)?;
            if fs::metadata(&file)?.len() != entry.size {
                bail!("恢复材料尺寸不符：{}", entry.path);
            }
            copy_file(
                &file,
                &project_staging.join(&entry.path),
                || Ok(false),
                |_| Ok(()),
            )?;
        }
        let artifacts: Vec<Artifact> = read_many(
            &db,
            "SELECT data FROM artifacts WHERE project_id=?1 ORDER BY rowid",
            [&project.id],
        )?;
        let mut gaps = manifest.gaps.clone();
        let prefix = format!("research/{}/", project.id);
        for artifact in artifacts {
            let normalized = artifact.relative_path.replace('\\', "/");
            let relative = normalized
                .strip_prefix(&prefix)
                .context("备份材料路径与项目不匹配")?;
            relative_path(relative)?;
            if !project_staging.join(relative).is_file() {
                gaps.push(format!("材料待补齐：{}", artifact.id));
            }
        }
        let settings: Settings = read_one(
            &db,
            "SELECT data FROM settings ORDER BY revision DESC LIMIT 1",
            [],
        )?;
        settings.validate()?;
        let runs: Vec<ResearchRun> = read_many(
            &db,
            "SELECT data FROM runs WHERE project_id=?1 ORDER BY rowid",
            [&project.id],
        )?;
        let recovery = RecoveryState {
            project_id: project.id.clone(),
            source_instance_id: manifest.source_instance_id.clone(),
            backup_id: manifest.id.clone(),
            handoff: manifest.handoff,
            pending: true,
            imported_at: now(),
            gaps,
            settings,
            original_runs: runs,
        };
        let destination = self.root.join("research").join(&project.id);
        if destination.exists() {
            bail!("目标项目目录已存在，未覆盖；请先检查之前中断的恢复");
        }
        let result=self.mutate(request,|tx|{
            copy_project_tables(&db,tx,&project.id)?;
            for run in &recovery.original_runs{
                let mut run=run.clone();run.handed_off=true;run.recovery_pending=true;
                run.reason=Some("资料已恢复，等待凭据、执行环境与原调度权核对；尚未派发任务".into());
                if !matches!(run.status,RunStatus::Closed|RunStatus::Cancelled|RunStatus::Paused){run.status=RunStatus::Blocked;}
                put_run(tx,&run)?;
            }
            let mut tasks:Vec<ResearchTask>=read_many(tx,"SELECT data FROM tasks WHERE project_id=?1 AND status IN ('DISPATCHING','RUNNING','CANCEL_REQUESTED')",[&project.id])?;
            for task in &mut tasks{task.status=TaskStatus::Unknown;task.reason=Some("从备份恢复，在途结果须按原任务身份核对".into());put_task(tx,task)?;}
            tx.execute("UPDATE attempts SET status='UNKNOWN',data=json_set(data,'$.status','UNKNOWN') WHERE project_id=?1 AND status IN ('RUNNING','DISPATCHING','CANCEL_REQUESTED')",[&project.id])?;
            tx.execute("INSERT INTO workspace_meta VALUES (?1,?2)",params![format!("restore:{}",project.id),json(&recovery)?])?;
            event(tx,Some(&project.id),"project_restored",&manifest.id,&serde_json::to_value(&recovery)?)?;
            fs::rename(&project_staging,&destination)?;
            Ok(serde_json::json!({"project":project,"recovery":recovery}))
        });
        if result.is_err() && destination.exists() {
            let _ = fs::rename(&destination, &project_staging);
        }
        if result.is_ok() {
            let _ = fs::remove_dir_all(root);
        }
        result
    }

    pub fn recovery_state(&self, project: &str) -> Result<Option<RecoveryState>> {
        let conn = self.lock()?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT value FROM workspace_meta WHERE key=?1",
                [format!("restore:{project}")],
                |r| r.get(0),
            )
            .optional()?;
        raw.map(|s| serde_json::from_str(&s).map_err(Into::into))
            .transpose()
    }

    pub fn import_recovery_settings(&self, request: &str, project: &str) -> Result<Value> {
        let recovery = self
            .recovery_state(project)?
            .context("此项目没有待恢复配置")?;
        let mut current = self.settings()?;
        for mut provider in recovery.settings.providers {
            if let Some(existing) = current.providers.iter().find(|p| p.id == provider.id) {
                if existing.base_url != provider.base_url
                    || existing.protocol != provider.protocol
                    || existing.endpoint != provider.endpoint
                {
                    bail!("同名模型服务连接不同，请先处理配置冲突：{}", provider.name);
                }
            } else {
                provider.credential_ref = None;
                provider.secret_headers.clear();
                current.providers.push(provider);
            }
        }
        for mut provider in recovery.settings.judgment_providers {
            if let Some(existing) = current
                .judgment_providers
                .iter()
                .find(|p| p.id == provider.id)
            {
                if existing.protocol != provider.protocol
                    || existing.base_url != provider.base_url
                    || existing.endpoint != provider.endpoint
                {
                    bail!(
                        "同名结构化判断服务连接不同，请先处理配置冲突：{}",
                        provider.name
                    );
                }
            } else {
                provider.credential_ref = None;
                provider.secret_headers.clear();
                current.judgment_providers.push(provider);
            }
        }
        for mut service in recovery.settings.services {
            if let Some(existing) = current.services.iter().find(|s| s.id == service.id) {
                if existing.base_url != service.base_url || existing.kind != service.kind {
                    bail!("同名服务连接不同：{}", service.name);
                }
            } else {
                service.credential_ref = None;
                current.services.push(service);
            }
        }
        for mut target in recovery.settings.compute_targets {
            if let Some(existing) = current.compute_targets.iter().find(|t| t.id == target.id) {
                if existing.host != target.host
                    || existing.port != target.port
                    || existing.user != target.user
                    || existing.work_directory != target.work_directory
                {
                    bail!(
                        "同名计算目标不同，已有作业不能自动改投其他服务器：{}",
                        target.name
                    );
                }
            } else {
                target.credential_ref = None;
                for profile in &mut target.runtime_profiles {
                    profile.ready = false;
                    profile.checked_at = None;
                    profile.reason = Some("迁移后待重新检测".into());
                }
                current.compute_targets.push(target);
            }
        }
        for mut route in recovery.settings.routes {
            if route.project_id.as_deref().is_some_and(|id| id != project) {
                continue;
            }
            route.project_id = Some(project.into());
            if !current.routes.iter().any(|r| {
                r.project_id.as_deref() == Some(project)
                    && r.stage == route.stage
                    && r.role == route.role
            }) {
                route.id = new_id();
                current.routes.push(route);
            }
        }
        if current.default_compute_target.is_none() {
            current.default_compute_target = recovery.settings.default_compute_target;
            current.default_language = recovery.settings.default_language;
        }
        self.save_settings(request, current)
    }

    pub fn finish_recovery(&self, request: &str, project: &str, checked: &Value) -> Result<Value> {
        self.mutate(request, |tx| {
            let key = format!("restore:{project}");
            let raw: String = tx.query_row(
                "SELECT value FROM workspace_meta WHERE key=?1",
                [&key],
                |r| r.get(0),
            )?;
            let mut recovery: RecoveryState = serde_json::from_str(&raw)?;
            if !recovery.pending {
                return Ok(serde_json::to_value(recovery)?);
            }
            for original in &recovery.original_runs {
                let mut run: ResearchRun =
                    read_one(tx, "SELECT data FROM runs WHERE id=?1", [&original.id])?;
                let uncertain: i64 = tx.query_row(
                    "SELECT count(*) FROM tasks WHERE run_id=?1 AND status='UNKNOWN'",
                    [&run.id],
                    |r| r.get(0),
                )?;
                run.owner_id = self.instance_id.clone();
                run.owner_generation = original.owner_generation + 1;
                run.handed_off = false;
                run.recovery_pending = uncertain > 0;
                run.status = match original.status {
                    RunStatus::Paused | RunStatus::Cancelled | RunStatus::Closed => original.status,
                    _ if uncertain > 0 => RunStatus::Blocked,
                    RunStatus::Running | RunStatus::Queued => RunStatus::Queued,
                    _ => original.status,
                };
                run.reason = Some(
                    if uncertain > 0 {
                        "已接续本机控制，按原标识核对在途任务；未知模型请求不会自动重发"
                    } else {
                        "恢复核对完成，保留原运行状态与历史用量"
                    }
                    .into(),
                );
                put_run(tx, &run)?;
            }
            recovery.pending = false;
            tx.execute(
                "UPDATE workspace_meta SET value=?2 WHERE key=?1",
                params![key, json(&recovery)?],
            )?;
            event(
                tx,
                Some(project),
                "recovery_activated",
                &recovery.backup_id,
                checked,
            )?;
            Ok(serde_json::to_value(recovery)?)
        })
    }
}

fn backup_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<BackupJob> {
    let raw: String = row.get(5)?;
    let parsed = serde_json::from_str::<BackupJob>(&raw);
    let mut job = parsed.unwrap_or(BackupJob {
        id: row.get(0)?,
        project_id: row.get(1)?,
        trigger_id: row.get(2)?,
        state: row.get(3)?,
        created_at: row.get(4)?,
        destination: None,
        handoff: false,
        snapshot_at: None,
        research_revision: None,
        stage: None,
        directory: None,
        copied_bytes: 0,
        total_bytes: 0,
        gaps: vec![],
        error: None,
        next_retry_at: None,
    });
    job.state = row.get(3)?;
    Ok(job)
}
fn put_backup(conn: &Connection, job: &BackupJob) -> Result<()> {
    conn.execute(
        "UPDATE backup_jobs SET state=?2,data=?3 WHERE id=?1",
        params![job.id, job.state, json(job)?],
    )?;
    Ok(())
}
fn copy_project_tables(source: &Connection, target: &Connection, project: &str) -> Result<()> {
    for (table, predicate) in PROJECT_TABLES {
        let mut statement = source.prepare(&format!(
            "SELECT * FROM {table} WHERE {predicate} ORDER BY rowid"
        ))?;
        let columns = statement.column_count();
        let placeholders = (1..=columns)
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let mut insert = target.prepare(&format!("INSERT INTO {table} VALUES ({placeholders})"))?;
        let mut rows = statement.query([project])?;
        while let Some(row) = rows.next()? {
            let values = (0..columns)
                .map(|i| row.get::<_, rusqlite::types::Value>(i))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            insert.execute(rusqlite::params_from_iter(values))?;
        }
    }
    // Preserve event content, while the receiving workspace owns its sequence numbers.
    let mut query=source.prepare("SELECT project_id,kind,object_id,payload,created_at FROM events WHERE project_id=?1 ORDER BY sequence")?;
    let mut rows = query.query([project])?;
    while let Some(row) = rows.next()? {
        let values = (0..5)
            .map(|i| row.get::<_, rusqlite::types::Value>(i))
            .collect::<rusqlite::Result<Vec<_>>>()?;
        target.execute("INSERT INTO events(project_id,kind,object_id,payload,created_at) VALUES (?1,?2,?3,?4,?5)",rusqlite::params_from_iter(values))?;
    }
    Ok(())
}
fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    serde_json::to_writer_pretty(&file, value)?;
    file.sync_all()?;
    Ok(())
}
fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    Ok(serde_json::from_reader(std::io::BufReader::new(
        File::open(path)?,
    ))?)
}
fn resolve_backup_file(point: &Path, entry: &BackupFile) -> Result<PathBuf> {
    if let Some(rest) = entry.stored_path.strip_prefix("../../objects/") {
        if let Some(work) = rest.strip_prefix("work/") {
            stable_id(work)?;
            if entry.artifact.is_some() {
                bail!("工作文件不能替代登记材料的版本路径");
            }
        } else {
            let reference = entry.artifact.as_ref().context("增量文件缺少材料标识")?;
            stable_id(&reference.id)?;
            if rest != format!("{}/r{}", reference.id, reference.revision) {
                bail!("增量材料路径与标识不一致");
            }
        }
        let repository = point
            .parent()
            .and_then(Path::parent)
            .context("恢复点目录结构错误")?;
        let path = repository.join("objects").join(rest);
        if path.exists()
            && !fs::canonicalize(&path)?.starts_with(fs::canonicalize(repository.join("objects"))?)
        {
            bail!("增量材料路径越界");
        }
        Ok(path)
    } else {
        relative_path(&entry.stored_path)?;
        let path = point.join(&entry.stored_path);
        if path.exists() && !fs::canonicalize(&path)?.starts_with(fs::canonicalize(point)?) {
            bail!("备份材料路径越界");
        }
        Ok(path)
    }
}

fn freeze_work_file(
    source: &Path,
    path: &str,
    point: &Path,
    previous: &BTreeMap<String, (BackupFile, PathBuf)>,
) -> Result<BackupFile> {
    if let Some((entry, stored)) = previous.get(path) {
        if entry.stored_path.starts_with("../../objects/work/")
            && stored.is_file()
            && same_file_contents(source, stored)?
        {
            return Ok(entry.clone());
        }
    }
    let entry = BackupFile {
        path: path.into(),
        stored_path: format!("../../objects/work/{}", new_id()),
        size: fs::metadata(source)?.len(),
        artifact: None,
    };
    copy_file(
        source,
        &resolve_backup_file(point, &entry)?,
        || Ok(false),
        |_| Ok(()),
    )?;
    Ok(entry)
}
fn same_file_contents(a: &Path, b: &Path) -> Result<bool> {
    if fs::metadata(a)?.len() != fs::metadata(b)?.len() {
        return Ok(false);
    }
    let mut left = File::open(a)?;
    let mut right = File::open(b)?;
    let mut x = vec![0u8; 64 * 1024];
    let mut y = vec![0u8; 64 * 1024];
    loop {
        let n = left.read(&mut x)?;
        if n == 0 {
            return Ok(true);
        }
        right.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}
fn copy_file(
    source: &Path,
    destination: &Path,
    mut cancelled: impl FnMut() -> Result<bool>,
    mut progress: impl FnMut(u64) -> Result<()>,
) -> Result<()> {
    fs::create_dir_all(destination.parent().context("目标目录无效")?)?;
    let temp = destination.with_file_name(format!(
        "{}.{}.partial",
        destination.file_name().unwrap().to_string_lossy(),
        new_id()
    ));
    let mut input = File::open(source)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = (|| -> Result<()> {
        let mut buffer = vec![0u8; 1024 * 1024];
        let mut copied = 0;
        loop {
            if cancelled()? {
                bail!("用户取消了备份");
            }
            let count = input.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            output.write_all(&buffer[..count])?;
            copied += count as u64;
            progress(copied)?;
        }
        output.sync_all()?;
        Ok(())
    })();
    drop(output);
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result?;
    fs::rename(&temp, destination)?;
    Ok(())
}
fn extract_backup(source: &Path, destination: &Path) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(source)?)?;
    let mut seen = BTreeSet::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_owned();
        relative_path(&name)?;
        if !seen.insert(name.to_ascii_lowercase())
            || entry.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000)
        {
            bail!("迁移包包含重复路径或符号链接");
        }
        if name != "manifest.json" && name != "project.sqlite3" && !name.starts_with("materials/") {
            bail!("迁移包包含未声明的路径");
        }
        let path = destination.join(&name);
        fs::create_dir_all(path.parent().context("迁移文件路径无效")?)?;
        let mut output = OpenOptions::new().create_new(true).write(true).open(path)?;
        // ZipReader verifies each entry's CRC while streaming to disk.
        std::io::copy(&mut entry, &mut output)?;
        output.sync_all()?;
    }
    Ok(())
}
