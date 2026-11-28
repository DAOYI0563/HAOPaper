//! 论文级元数据：标签、收藏、已读状态（总纲 3.2 表 agentero 吸收项）。
//!
//! 以 `kind="paper_meta"` 的 Record 为真源（id = 论文 artifact id），
//! 复用 records 的修订、事件与导出机制；重命名标签时联动更新所有引用。

use super::*;
use std::collections::BTreeSet;

const KIND: &str = "paper_meta";
const MAX_TAGS: usize = 64;

fn normalize_tags(raw: Vec<String>) -> Result<Vec<String>> {
    let tags: BTreeSet<String> = raw
        .into_iter()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    if tags.len() > MAX_TAGS {
        bail!("标签数量超过上限 {MAX_TAGS}");
    }
    Ok(tags.into_iter().collect())
}

fn meta_record(
    project: &str,
    run_id: &str,
    research_revision: u32,
    revision: u32,
    meta: &PaperMeta,
) -> Record {
    Record {
        id: meta.paper_id.clone(),
        project_id: project.to_string(),
        run_id: Some(run_id.to_string()),
        branch_id: None,
        revision,
        research_revision,
        kind: KIND.to_string(),
        title: "论文状态与标签".to_string(),
        body: serde_json::json!({
            "tags": meta.tags,
            "favorite": meta.favorite,
            "is_read": meta.is_read,
        }),
        evidence_kind: EvidenceKind::Literature,
        applicability: Applicability::Current,
        source_refs: vec![ObjectRef {
            id: meta.paper_id.clone(),
            revision: 1,
        }],
        attempt_id: None,
        created_at: now(),
    }
}

impl Store {
    /// 读取单篇论文的最新元数据；从未设置过时返回 None。
    pub fn paper_meta(&self, project: &str, paper_id: &str) -> Result<Option<PaperMeta>> {
        let conn = self.lock()?;
        let row: Option<String> = conn
            .query_row(
                "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND kind='paper_meta' \
                 AND revision=(SELECT max(revision) FROM records WHERE project_id=?1 AND id=?2 AND kind='paper_meta')",
                params![project, paper_id],
                |r| r.get(0),
            )
            .optional()?;
        match row {
            None => Ok(None),
            Some(data) => Ok(Some(paper_meta_from_json(paper_id, &data)?)),
        }
    }

    /// 项目内全部论文的最新元数据（文献列表角标/标签筛选用）。
    pub fn paper_meta_list(&self, project: &str) -> Result<Vec<PaperMeta>> {
        let conn = self.lock()?;
        let rows: Vec<(String, String)> = {
            let mut stmt = conn.prepare(
                "SELECT r.id, r.data FROM records r WHERE r.project_id=?1 AND r.kind='paper_meta' \
                 AND r.revision=(SELECT max(v.revision) FROM records v WHERE v.project_id=r.project_id AND v.id=r.id AND v.kind='paper_meta') ORDER BY r.id",
            )?;
            let mapped = stmt.query_map([project], |r| Ok((r.get(0)?, r.get(1)?)))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()?
        };
        rows.iter()
            .map(|(id, data)| paper_meta_from_json(id, data))
            .collect()
    }

    /// 设置论文标签/收藏/已读（整组覆盖语义，逐次修订）。
    pub fn set_paper_meta(
        &self,
        request_id: &str,
        project: &str,
        paper_id: &str,
        tags: Vec<String>,
        favorite: bool,
        is_read: bool,
    ) -> Result<Value> {
        let tags = normalize_tags(tags)?;
        self.mutate(request_id, |tx| {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM artifacts WHERE project_id=?1 AND id=?2)",
                params![project, paper_id],
                |r| r.get(0),
            )?;
            if !exists {
                bail!("论文不存在，无法保存标签");
            }
            let project_row: Project =
                read_one(tx, "SELECT data FROM projects WHERE id=?1", [project])?;
            let run: ResearchRun =
                read_one(tx, "SELECT data FROM runs WHERE id=?1", [&project_row.active_run_id])?;
            let latest: Option<u32> = tx
                .query_row(
                    "SELECT max(revision) FROM records WHERE project_id=?1 AND id=?2 AND kind='paper_meta'",
                    params![project, paper_id],
                    |r| r.get::<_, Option<u32>>(0),
                )
                .optional()?
                .flatten();
            let revision = latest.unwrap_or(0) + 1;
            let record = meta_record(
                project,
                &run.id,
                run.research_revision,
                revision,
                &PaperMeta {
                    paper_id: paper_id.to_string(),
                    tags: tags.clone(),
                    favorite,
                    is_read,
                },
            );
            insert_record(tx, &record)?;
            event(
                tx,
                Some(project),
                "paper_meta_changed",
                paper_id,
                &serde_json::json!({"revision": revision}),
            )?;
            Ok(serde_json::to_value(PaperMeta {
                paper_id: paper_id.to_string(),
                tags,
                favorite,
                is_read,
            })?)
        })
    }

    /// 重命名标签：项目内所有引用该标签的论文联动更新。返回受影响论文数。
    pub fn rename_tag(
        &self,
        request_id: &str,
        project: &str,
        from: &str,
        to: &str,
    ) -> Result<Value> {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || to.is_empty() {
            bail!("标签名不能为空");
        }
        if from == to {
            bail!("新旧标签名相同");
        }
        self.mutate(request_id, |tx| {
            let project_row: Project =
                read_one(tx, "SELECT data FROM projects WHERE id=?1", [project])?;
            let run: ResearchRun =
                read_one(tx, "SELECT data FROM runs WHERE id=?1", [&project_row.active_run_id])?;
            // 事务内直读最新元数据，避免嵌套加锁。
            let rows: Vec<(String, String)> = {
                let mut stmt = tx.prepare(
                    "SELECT r.id, r.data FROM records r WHERE r.project_id=?1 AND r.kind='paper_meta' \
                     AND r.revision=(SELECT max(v.revision) FROM records v WHERE v.project_id=r.project_id AND v.id=r.id AND v.kind='paper_meta')",
                )?;
                let mapped = stmt.query_map([project], |r| Ok((r.get(0)?, r.get(1)?)))?;
                mapped.collect::<rusqlite::Result<Vec<_>>>()?
            };
            let current: Vec<PaperMeta> = rows
                .iter()
                .map(|(id, data)| paper_meta_from_json(id, data))
                .collect::<Result<_>>()?;
            let mut renamed = 0usize;
            for mut meta in current {
                if !meta.tags.iter().any(|t| t == from) {
                    continue;
                }
                let mut tags: BTreeSet<String> = meta.tags.iter().cloned().collect();
                tags.remove(from);
                tags.insert(to.to_string());
                meta.tags = tags.into_iter().collect();
                let latest: u32 = tx
                    .query_row(
                        "SELECT max(revision) FROM records WHERE project_id=?1 AND id=?2 AND kind='paper_meta'",
                        params![project, meta.paper_id],
                        |r| r.get::<_, Option<u32>>(0),
                    )
                    .optional()?
                    .flatten()
                    .unwrap_or(0);
                let record = meta_record(project, &run.id, run.research_revision, latest + 1, &meta);
                insert_record(tx, &record)?;
                renamed += 1;
            }
            event(
                tx,
                Some(project),
                "paper_tags_renamed",
                project,
                &serde_json::json!({"from": from, "to": to, "renamed": renamed}),
            )?;
            Ok(serde_json::json!({"renamed": renamed}))
        })
    }
}

fn paper_meta_from_json(paper_id: &str, data: &str) -> Result<PaperMeta> {
    let record: Record = serde_json::from_str(data)?;
    let body = record.body;
    Ok(PaperMeta {
        paper_id: paper_id.to_string(),
        tags: body
            .get("tags")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        favorite: body.get("favorite").and_then(Value::as_bool).unwrap_or(false),
        is_read: body.get("is_read").and_then(Value::as_bool).unwrap_or(false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, Store, String) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        let value = store.create_project("setup", "测试项目", "论文标签测试").unwrap();
        let project: Project = serde_json::from_value(value).expect("project");
        let id = project.id.clone();
        (dir, store, id)
    }

    fn insert_fake_artifact(store: &Store, project: &str, paper_id: &str) {
        store
            .mutate(&new_id(), |tx| {
                let artifact = Artifact {
                    id: paper_id.to_string(),
                    project_id: project.to_string(),
                    run_id: None,
                    branch_id: None,
                    revision: 1,
                    research_revision: 1,
                    relative_path: format!("research/{project}/sources/{paper_id}.pdf"),
                    original_name: format!("{paper_id}.pdf"),
                    media_type: "application/pdf".to_string(),
                    size: 1024,
                    kind: "source_pdf".to_string(),
                    attempt_id: None,
                    source: None,
                    created_at: now(),
                };
                tx.execute(
                    "INSERT INTO artifacts (id, revision, project_id, run_id, branch_id, relative_path, size, data) VALUES (?1,1,?2,NULL,NULL,?3,?4,?5)",
                    params![
                        &artifact.id,
                        &artifact.project_id,
                        &artifact.relative_path,
                        artifact.size as i64,
                        json(&artifact)?
                    ],
                )?;
                Ok(serde_json::json!({"inserted": paper_id}))
            })
            .expect("artifact");
    }

    #[test]
    fn set_and_read_meta_dedupes_and_sorts_tags() {
        let (_dir, store, project) = setup();
        insert_fake_artifact(&store, &project, "paper1");
        let out = store
            .set_paper_meta(
                "m1",
                &project,
                "paper1",
                vec![" 综述 ".into(), "物理层".into(), "综述".into(), "".into()],
                true,
                false,
            )
            .expect("set");
        let meta: PaperMeta = serde_json::from_value(out).expect("meta");
        assert_eq!(meta.tags, vec!["物理层".to_string(), "综述".to_string()]);
        assert!(meta.favorite);
        assert!(!meta.is_read);

        let read = store.paper_meta(&project, "paper1").unwrap().unwrap();
        assert_eq!(read.tags.len(), 2);
        let list = store.paper_meta_list(&project).unwrap();
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn set_updates_revision_and_preserves_history() {
        let (_dir, store, project) = setup();
        insert_fake_artifact(&store, &project, "paper1");
        store
            .set_paper_meta("m1", &project, "paper1", vec!["a".into()], false, false)
            .unwrap();
        store
            .set_paper_meta("m2", &project, "paper1", vec!["b".into()], false, true)
            .unwrap();
        let meta = store.paper_meta(&project, "paper1").unwrap().unwrap();
        assert_eq!(meta.tags, vec!["b"]);
        assert!(meta.is_read);
        let conn = store.lock().unwrap();
        let revisions: u32 = conn
            .query_row(
                "SELECT count(*) FROM records WHERE project_id=?1 AND id='paper1' AND kind='paper_meta'",
                [&project],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(revisions, 2);
    }

    #[test]
    fn rename_tag_updates_all_references() {
        let (_dir, store, project) = setup();
        insert_fake_artifact(&store, &project, "paper1");
        insert_fake_artifact(&store, &project, "paper2");
        store
            .set_paper_meta("m1", &project, "paper1", vec!["old".into(), "keep".into()], false, false)
            .unwrap();
        store
            .set_paper_meta("m2", &project, "paper2", vec!["old".into()], false, false)
            .unwrap();
        let out = store.rename_tag("m3", &project, "old", "new").unwrap();
        assert_eq!(out["renamed"], 2);
        let meta1 = store.paper_meta(&project, "paper1").unwrap().unwrap();
        assert_eq!(meta1.tags, vec!["keep", "new"]);
        let meta2 = store.paper_meta(&project, "paper2").unwrap().unwrap();
        assert_eq!(meta2.tags, vec!["new"]);
        // 未被引用的标签重命名不影响其他论文。
        let out = store.rename_tag("m4", &project, "ghost", "x").unwrap();
        assert_eq!(out["renamed"], 0);
    }

    #[test]
    fn set_rejects_missing_paper() {
        let (_dir, store, project) = setup();
        let err = store
            .set_paper_meta("m1", &project, "ghost", vec!["a".into()], false, false)
            .unwrap_err();
        assert!(err.to_string().contains("论文不存在"));
    }

    #[test]
    fn tags_cap_is_enforced() {
        let tags: Vec<String> = (0..=MAX_TAGS).map(|i| format!("t{i}")).collect();
        let err = normalize_tags(tags).unwrap_err();
        assert!(err.to_string().contains("上限"));
    }
}
