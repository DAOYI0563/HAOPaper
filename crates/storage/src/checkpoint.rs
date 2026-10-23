use super::*;
use git2::{IndexAddOption, Repository, Signature};

impl Store {
    pub fn process_checkpoint(&self) -> Result<bool> {
        let writer = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.root.join("checkpoint-writer.lock"))?;
        fs2::FileExt::lock_exclusive(&writer)?;
        let entry = {
            let conn = self.lock()?;
            conn.query_row("SELECT c.id,c.project_id,c.run_id,c.revision,c.stage,c.data FROM checkpoints c JOIN runs r ON c.run_id=r.id WHERE c.state='queued' AND json_extract(r.data,'$.owner_id')=?1 AND coalesce(json_extract(r.data,'$.handed_off'),0)=0 ORDER BY c.rowid LIMIT 1",[&self.instance_id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,u32>(3)?,r.get::<_,String>(4)?,r.get::<_,String>(5)?))).optional()?
        };
        let Some((id, project, run, revision, stage, data)) = entry else {
            return Ok(false);
        };
        let mode = self.settings()?.git_mode;
        if mode != "auto_checkpoint" {
            return Ok(false);
        }
        let path = self.project_directory(&project)?.join("history");
        let frozen: Value = serde_json::from_str(&data)?;
        fs::create_dir_all(&path)?;
        let repo = if path.join(".git").exists() {
            Repository::open(&path)?
        } else {
            Repository::init(&path)?
        };
        let (index_data, files) = {
            let conn = self.lock()?;
            let record_cutoff = frozen["record_cutoff"]
                .as_i64()
                .context("阶段快照缺少冻结记录范围")?;
            let artifact_cutoff = frozen["artifact_cutoff"]
                .as_i64()
                .context("阶段快照缺少冻结材料范围")?;
            let mut statement=conn.prepare("SELECT id,revision,kind,title,research_revision,created_at FROM records WHERE project_id=?1 AND rowid<=?2 ORDER BY rowid")?;
            let records=statement.query_map(params![project,record_cutoff],|r|Ok(serde_json::json!({"id":r.get::<_,String>(0)?,"revision":r.get::<_,u32>(1)?,"kind":r.get::<_,String>(2)?,"title":r.get::<_,String>(3)?,"research_revision":r.get::<_,u32>(4)?,"created_at":r.get::<_,String>(5)?})))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let artifacts: Vec<Artifact> = read_many(
                &conn,
                "SELECT data FROM artifacts WHERE project_id=?1 AND rowid<=?2 ORDER BY rowid",
                params![project, artifact_cutoff],
            )?;
            let index = serde_json::json!({"project_id":project,"run_id":run,"research_revision":revision,"stage":stage,"project":frozen["project"],"run":frozen["run"],"records":records,"artifacts":artifacts});
            let files = artifacts
                .into_iter()
                .filter(|a| {
                    [
                        "theory_file",
                        "simulation_code",
                        "simulation_manifest",
                        "experiment_contract",
                    ]
                    .contains(&a.kind.as_str())
                })
                .collect::<Vec<_>>();
            (index, files)
        };
        for artifact in files {
            let source = self.artifact_path(&project, &artifact.id)?;
            let folder = path.join("files").join(&artifact.id);
            fs::create_dir_all(&folder)?;
            let name = std::path::Path::new(&artifact.original_name)
                .file_name()
                .context("工件文件名无效")?;
            let destination = folder.join(name);
            if !destination.exists() {
                fs::copy(source, destination)?;
            }
        }
        fs::write(
            path.join("research.json"),
            serde_json::to_vec_pretty(&index_data)?,
        )?;
        let mut index = repo.index()?;
        index.add_all(["research.json", "files"], IndexAddOption::DEFAULT, None)?;
        index.write()?;
        let tree = repo.find_tree(index.write_tree()?)?;
        let signature = Signature::now("HAOPaper", "local@haopaper.invalid")?;
        let branch = format!("refs/heads/research/{run}");
        let parent = repo
            .find_reference(&branch)
            .ok()
            .and_then(|r| r.peel_to_commit().ok());
        let parents: Vec<_> = parent.iter().collect();
        let commit = repo.commit(
            Some(&branch),
            &signature,
            &signature,
            &format!("{stage} · research revision {revision}"),
            &tree,
            &parents,
        )?;
        repo.set_head(&branch)?;
        let mut result: Value = serde_json::from_str(&data)?;
        result["git_commit"] = Value::String(commit.to_string());
        result["created_at"] = Value::String(now());
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE checkpoints SET state='completed',data=?2 WHERE id=?1",
            params![id, json(&result)?],
        )?;
        let settings: Settings = read_one(
            &tx,
            "SELECT data FROM settings ORDER BY revision DESC LIMIT 1",
            [],
        )?;
        if settings.automatic_backup {
            let backup = new_id();
            tx.execute("INSERT OR IGNORE INTO backup_jobs VALUES (?1,?2,?3,'queued',?4,?5)",params![backup,project,id,now(),json(&serde_json::json!({"id":backup,"checkpoint_id":id,"revision":revision,"stage":stage}))?])?;
        }
        event(
            &tx,
            Some(&project),
            "checkpoint_created",
            &id,
            &serde_json::json!({"stage":stage,"revision":revision}),
        )?;
        tx.commit()?;
        Ok(true)
    }
}
