use super::*;
use std::io::{Read, Write};

impl Store {
    pub fn export_directory(&self, project: &str, reference: &ObjectRef) -> Result<PathBuf> {
        let record = self.record(project, reference)?;
        if record.kind != "research_package" {
            bail!("此记录不是成果包");
        }
        let snapshot = record.body["snapshot_id"]
            .as_str()
            .context("成果包缺少快照标识")?;
        stable_id(snapshot)?;
        let run = record.run_id.as_deref().context("成果包缺少研究运行")?;
        stable_id(run)?;
        let root = self.project_directory(project)?;
        for candidate in [
            root.join("runs").join(run).join("reports").join(snapshot),
            root.join("restored_exports").join(snapshot),
        ] {
            if candidate.join("index.html").is_file() {
                return Ok(candidate);
            }
        }
        // Original absolute paths remain historical provenance after migration.
        if self.recovery_state(project)?.is_none() {
            let path = PathBuf::from(record.body["directory"].as_str().context("成果目录缺失")?);
            if path.join("index.html").is_file() {
                return Ok(path);
            }
        }
        bail!("成果入口文件缺失或已被移动")
    }

    fn artifact_branch_for_attempt(
        &self,
        project: &str,
        run: Option<&str>,
        revision: u32,
        attempt: Option<&str>,
    ) -> Result<Option<String>> {
        let Some(attempt) = attempt else {
            return Ok(None);
        };
        let conn = self.lock()?;
        let task: Option<ResearchTask> = conn
            .query_row(
                "SELECT t.data FROM tasks t JOIN attempts a ON a.task_id=t.id WHERE a.id=?1",
                [attempt],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(|data| serde_json::from_str(&data))
            .transpose()?;
        if let Some(task) = task {
            if task.project_id != project
                || Some(task.run_id.as_str()) != run
                || task.research_revision != revision
            {
                bail!("材料与来源任务归属不一致");
            }
            return Ok(task.branch_id);
        }
        Ok(None)
    }

    pub fn artifacts_for_attempt(&self, attempt: &str) -> Result<Vec<Artifact>> {
        read_many(
            &*self.lock()?,
            "SELECT data FROM artifacts WHERE json_extract(data,'$.attempt_id')=?1 ORDER BY rowid",
            [attempt],
        )
    }

    pub fn register_bundle(
        &self,
        project: &str,
        run: &str,
        revision: u32,
        attempt: &str,
        kind: &str,
        source: &Path,
    ) -> Result<Vec<Artifact>> {
        self.register_bundle_optional(project, run, revision, Some(attempt), kind, source)
    }

    pub fn register_bundle_optional(
        &self,
        project: &str,
        run: &str,
        revision: u32,
        attempt: Option<&str>,
        kind: &str,
        source: &Path,
    ) -> Result<Vec<Artifact>> {
        let branch_id =
            self.artifact_branch_for_attempt(project, Some(run), revision, attempt)?;
        let project_dir = self.project_directory(project)?;
        let run_data = self.run(run)?;
        if run_data.project_id != project {
            bail!("材料运行归属不匹配");
        }
        let source = fs::canonicalize(source)?;
        if !source.starts_with(&project_dir) {
            bail!("只能登记当前项目内部生成的材料");
        }
        let destination = project_dir.join("artifacts").join(new_id());
        fs::create_dir_all(destination.parent().context("材料路径无效")?)?;
        fs::rename(&source, &destination)?;
        let mut artifacts = vec![];
        for entry in walkdir::WalkDir::new(&destination).follow_links(false) {
            let entry = entry?;
            if entry.file_type().is_symlink() {
                bail!("材料不允许符号链接");
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let name = path
                .strip_prefix(&destination)?
                .to_string_lossy()
                .replace('\\', "/");
            let media = match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
                "md" => "text/markdown",
                "json" => "application/json",
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "webp" => "image/webp",
                "gif" => "image/gif",
                "svg" => "image/svg+xml",
                "zip" => "application/zip",
                _ => "application/octet-stream",
            };
            artifacts.push(Artifact {
                id: new_id(),
                project_id: project.into(),
                run_id: Some(run.into()),
                branch_id: branch_id.clone(),
                revision: 1,
                research_revision: revision,
                relative_path: path
                    .strip_prefix(&self.root)?
                    .to_string_lossy()
                    .replace('\\', "/"),
                original_name: name,
                media_type: media.into(),
                size: entry.metadata()?.len(),
                kind: kind.into(),
                attempt_id: attempt.map(Into::into),
                source: None,
                created_at: now(),
            });
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        for artifact in &artifacts {
            insert_artifact(&tx, artifact)?;
        }
        let target_id = attempt.unwrap_or(project);
        event(
            &tx,
            Some(project),
            "bundle_created",
            target_id,
            &serde_json::json!({"files":artifacts.len(),"kind":kind}),
        )?;
        tx.commit()?;
        Ok(artifacts)
    }
    pub fn project_directory(&self, project: &str) -> Result<PathBuf> {
        self.project(project)?;
        let path = self.root.join("research").join(project);
        fs::create_dir_all(&path)?;
        Ok(path)
    }

    pub fn import_papers(&self, request: &str, project: &str, paths: &[String]) -> Result<Value> {
        if let Some(reply) = self.previous_reply(request)? {
            return Ok(reply);
        }
        let project_data = self.project(project)?;
        let mut sources = std::collections::BTreeSet::new();
        for path in paths {
            let path = fs::canonicalize(path).context("无法读取选择的文件或目录")?;
            if path.is_dir() {
                for entry in walkdir::WalkDir::new(&path).follow_links(false) {
                    let entry = entry?;
                    if entry.file_type().is_file() && is_pdf_path(entry.path()) {
                        sources.insert(entry.path().to_path_buf());
                    }
                }
            } else if is_pdf_path(&path) {
                sources.insert(path);
            } else {
                bail!("论文导入目前接受 PDF 文件或包含 PDF 的目录");
            }
        }
        if sources.is_empty() {
            bail!("所选位置没有 PDF 文件");
        }
        // Publish each immutable file before its metadata. A failed transaction can leave an
        // unreferenced file, but can never make a partial file appear as a complete artifact.
        let mut artifacts = vec![];
        for path in sources {
            let mut input = File::open(&path)?;
            let mut prefix = [0u8; 5];
            input.read_exact(&mut prefix)?;
            if &prefix != b"%PDF-" {
                bail!("{} 不是有效的 PDF 文件", path.display());
            }
            let id = new_id();
            let relative = format!("research/{project}/sources/{id}.pdf");
            let target = self.root.join(&relative);
            fs::create_dir_all(target.parent().context("文件路径无效")?)?;
            let temp = target.with_extension("partial");
            let mut output = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temp)?;
            output.write_all(&prefix)?;
            let remainder = std::io::copy(&mut input, &mut output)?;
            output.sync_all()?;
            drop(output);
            fs::rename(&temp, &target)?;
            artifacts.push(Artifact {
                id,
                project_id: project.into(),
                run_id: Some(project_data.active_run_id.clone()),
                branch_id: None,
                revision: 1,
                research_revision: project_data.revision,
                relative_path: relative,
                original_name: path
                    .file_name()
                    .context("文件名无效")?
                    .to_string_lossy()
                    .into(),
                media_type: "application/pdf".into(),
                size: remainder + 5,
                kind: "source_pdf".into(),
                attempt_id: None,
                source: Some(path.to_string_lossy().into()),
                created_at: now(),
            });
        }
        self.mutate(request,|tx| {
            let mut current:Project=read_one(tx,"SELECT data FROM projects WHERE id=?1",[project])?;
            if current.revision!=project_data.revision {bail!("导入期间研究发生修订，请重新提交导入");}
            let mut run:ResearchRun=read_one(tx,"SELECT data FROM runs WHERE id=?1",[&current.active_run_id])?;
            // A document set means ingestion already froze a literature scope; new
            // papers must restart ingestion instead of silently missing the run.
            let has_research:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM records WHERE project_id=?1 AND kind IN ('evidence_claim','research_landscape','candidate_idea','theory_package','document_set'))",[project],|r|r.get(0))?;
            if has_research {
                let previous=current.revision;current.revision+=1;current.updated_at=now();
                let revision=ResearchRevision{id:new_id(),project_id:project.into(),number:current.revision,previous,source_message_id:None,reason:"用户追加论文，检查与当前主张、假设和近邻工作的关系".into(),brief:current.brief.clone(),changed_objects:artifacts.iter().map(|a|ObjectRef{id:a.id.clone(),revision:a.revision}).collect(),affected_stages:vec![],impact_state:"pending_analysis".into(),created_at:now()};
                tx.execute("INSERT INTO revisions VALUES (?1,?2,?3,?4)",params![revision.id,project,revision.number,json(&revision)?])?;
                tx.execute("UPDATE projects SET revision=?2,updated_at=?3,data=?4 WHERE id=?1",params![project,current.revision,current.updated_at,json(&current)?])?;
                let mut queued:Vec<ResearchTask>=read_many(tx,"SELECT data FROM tasks WHERE run_id=?1 AND status='QUEUED' AND kind!='chat'",[&run.id])?;
                for task in &mut queued{task.status=TaskStatus::Superseded;task.reason=Some(format!("追加论文触发修订 {}",current.revision));put_task(tx,task)?;}
                let mut records:Vec<Record>=read_many(tx,"SELECT data FROM records WHERE project_id=?1 AND applicability='current' AND kind NOT IN ('source_paper','model_trace','model_request','search_trace','canonical_document')",[project])?;
                for record in &mut records {record.applicability=Applicability::NeedsReview;tx.execute("UPDATE records SET applicability='needs_review',data=?3 WHERE id=?1 AND revision=?2",params![record.id,record.revision,json(record)?])?;}
                insert_task(tx,&ResearchTask{id:new_id(),project_id:project.into(),run_id:run.id.clone(),branch_id:None,research_revision:current.revision,stage:Stage::PaperIngestion,kind:"revision_impact".into(),status:TaskStatus::Queued,input:serde_json::json!({"revision_id":revision.id,"new_papers":revision.changed_objects}),dependencies:vec![],created_at:now(),updated_at:now(),reason:None,attempt_id:None})?;
                run.research_revision=current.revision;run.outcome=None;run.reason=Some("新论文已保存，依赖它的研究等待相关性与影响分析".into());if matches!(run.status,RunStatus::Closed|RunStatus::Cancelled|RunStatus::Failed){run.status=RunStatus::Paused;}put_run(tx,&run)?;
                event(tx,Some(project),"research_revised",&revision.id,&serde_json::json!({"revision":current.revision}))?;
            }
            for artifact in &mut artifacts {
                artifact.research_revision=current.revision;
                insert_artifact(tx,artifact)?;
                let record=Record{id:new_id(),project_id:project.into(),run_id:Some(current.active_run_id.clone()),branch_id:None,revision:1,research_revision:current.revision,
                    kind:"source_paper".into(),title:artifact.original_name.clone(),body:serde_json::json!({"artifact_id":artifact.id,"parse_state":"pending","evidence_scope":"original_pdf","quality_review":"not_started"}),
                    evidence_kind:EvidenceKind::Literature,applicability:Applicability::Current,source_refs:vec![ObjectRef{id:artifact.id.clone(),revision:1}],attempt_id:None,created_at:now()};
                insert_record(tx,&record)?;
            }
            event(tx,Some(project),"papers_imported",project,&serde_json::json!({"count":artifacts.len()}))?;
            Ok(serde_json::to_value(&artifacts)?)
        })
    }

    pub fn artifact(&self, project: &str, id: &str) -> Result<Artifact> {
        read_one(
            &*self.lock()?,
            "SELECT data FROM artifacts WHERE project_id=?1 AND id=?2 ORDER BY revision DESC LIMIT 1",
            params![project, id],
        )
    }

    pub fn artifact_path(&self, project: &str, id: &str) -> Result<PathBuf> {
        let artifact = self.artifact(project, id)?;
        let candidate = self.root.join(&artifact.relative_path);
        let path = fs::canonicalize(&candidate).context("材料文件缺失")?;
        let expected = fs::canonicalize(self.root.join("research").join(project))?;
        if !path.starts_with(expected) {
            bail!("材料路径不属于当前项目");
        }
        // A disk that filled mid-write leaves a file shorter than its recorded
        // size. Report it here so callers read a stated cause, not a parse error.
        // Only the short direction is a loss; a longer file is a local rewrite
        // that `sync_artifact_size` re-stamps.
        let actual = fs::metadata(&path).context("材料文件属性不可读")?.len();
        if actual < artifact.size {
            bail!(
                "材料 {} 记录为 {} 字节，实际只有 {} 字节，文件被截断",
                artifact.original_name,
                artifact.size,
                actual
            );
        }
        Ok(path)
    }

    pub fn read_artifact_text(&self, project: &str, id: &str) -> Result<String> {
        let artifact = self.artifact(project, id)?;
        if artifact.size > 4 * 1024 * 1024 {
            bail!("材料超过文本预览大小，请打开原始文件");
        }
        if artifact.media_type == "application/pdf" {
            bail!("请使用 PDF 预览打开此材料");
        }
        Ok(fs::read_to_string(self.artifact_path(project, id)?)?)
    }

    pub fn write_artifact(
        &self,
        project: &str,
        run: Option<&str>,
        revision: u32,
        kind: &str,
        name: &str,
        media_type: &str,
        bytes: &[u8],
        attempt: Option<&str>,
    ) -> Result<Artifact> {
        self.write_artifact_reader(
            project,
            run,
            revision,
            kind,
            name,
            media_type,
            &mut std::io::Cursor::new(bytes),
            attempt,
        )
    }

    pub fn write_file_artifact(
        &self,
        project: &str,
        run: Option<&str>,
        revision: u32,
        kind: &str,
        name: &str,
        media_type: &str,
        source: &Path,
        attempt: Option<&str>,
    ) -> Result<Artifact> {
        self.write_artifact_reader(
            project,
            run,
            revision,
            kind,
            name,
            media_type,
            &mut File::open(source)?,
            attempt,
        )
    }

    fn write_artifact_reader(
        &self,
        project: &str,
        run: Option<&str>,
        revision: u32,
        kind: &str,
        name: &str,
        media_type: &str,
        source: &mut impl Read,
        attempt: Option<&str>,
    ) -> Result<Artifact> {
        self.project(project)?;
        let branch_id = self.artifact_branch_for_attempt(project, run, revision, attempt)?;
        let safe_name = Path::new(name)
            .file_name()
            .context("材料文件名无效")?
            .to_str()
            .context("文件名不是 UTF-8")?;
        if safe_name != name || name.contains('\\') || name == "." || name == ".." {
            bail!("材料名称必须是单个文件名");
        }
        let id = new_id();
        let relative = format!("research/{project}/artifacts/{id}/{name}");
        let target = self.root.join(&relative);
        fs::create_dir_all(target.parent().context("路径无效")?)?;
        let temp = target.with_extension("partial");
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)?;
        let size = std::io::copy(source, &mut file)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, &target)?;
        let artifact = Artifact {
            id,
            project_id: project.into(),
            run_id: run.map(Into::into),
            branch_id,
            revision: 1,
            research_revision: revision,
            relative_path: relative,
            original_name: name.into(),
            media_type: media_type.into(),
            size,
            kind: kind.into(),
            attempt_id: attempt.map(Into::into),
            source: None,
            created_at: now(),
        };
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        insert_artifact(&tx, &artifact)?;
        event(
            &tx,
            Some(project),
            "artifact_created",
            &artifact.id,
            &serde_json::json!({"kind":kind}),
        )?;
        tx.commit()?;
        Ok(artifact)
    }
}

fn is_pdf_path(path: &Path) -> bool {
    path.extension()
        .and_then(|v| v.to_str())
        .is_some_and(|v| v.eq_ignore_ascii_case("pdf"))
}
fn insert_artifact(tx: &Connection, a: &Artifact) -> Result<()> {
    let branch_id = resolve_branch(tx, &a.project_id, a.branch_id.as_deref())?;
    tx.execute(
        "INSERT INTO artifacts (id,revision,project_id,run_id,relative_path,size,data,branch_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            a.id,
            a.revision,
            a.project_id,
            a.run_id,
            a.relative_path,
            i64::try_from(a.size)?,
            json(a)?,
            branch_id
        ],
    )?;
    Ok(())
}
