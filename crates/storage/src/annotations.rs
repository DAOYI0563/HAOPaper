//! PDF 批注记录（总纲 6.4：`kind="annotation"` 进证据链）。
//!
//! 批注 = 用户在 PDF 上的划选高亮与文字批注，body 存
//! `paper_id / page / rect / quote / text / color`（rect 为 0–1 页相对坐标）。
//! 删除语义：追加 `deleted=true` 的新修订并置 Superseded，历史保留。

use super::*;

const KIND: &str = "annotation";
const MAX_QUOTE: usize = 8000;
const MAX_TEXT: usize = 2000;

fn valid_rect(rect: [f32; 4]) -> bool {
    let [x, y, w, h] = rect;
    let in_unit = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
    in_unit(x) && in_unit(y) && in_unit(w) && in_unit(h) && w > 0.0 && h > 0.0
        && x + w <= 1.0 + 1e-4
        && y + h <= 1.0 + 1e-4
}

/// 解析论文 artifact 对应的 source_paper 记录引用（证据依赖用）。
fn source_paper_ref(tx: &Connection, project: &str, artifact_id: &str) -> Result<ObjectRef> {
    let rows: Vec<Record> = read_many(
        tx,
        "SELECT data FROM records WHERE project_id=?1 AND kind='source_paper' \
         AND json_extract(data,'$.body.artifact_id')=?2 ORDER BY revision DESC LIMIT 1",
        params![project, artifact_id],
    )?;
    match rows.first() {
        Some(record) => Ok(ObjectRef {
            id: record.id.clone(),
            revision: record.revision,
        }),
        None => bail!("论文解析记录不存在，请先完成论文导入"),
    }
}

fn annotation_from_record(record: &Record) -> Result<Annotation> {
    let body = &record.body;
    let rect: [f32; 4] = serde_json::from_value(
        body.get("rect")
            .cloned()
            .unwrap_or_else(|| serde_json::json!([0.0, 0.0, 0.0, 0.0])),
    )
    .unwrap_or([0.0, 0.0, 0.0, 0.0]);
    Ok(Annotation {
        id: record.id.clone(),
        paper_id: body
            .get("paper_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        page: body.get("page").and_then(Value::as_u64).unwrap_or(0) as u32,
        rect,
        quote: body
            .get("quote")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        text: body
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        color: body
            .get("color")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        created_at: record.created_at.clone(),
        deleted: body
            .get("deleted")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

impl Store {
    /// 新增批注（高亮或文字批注）。返回完整批注记录。
    #[allow(clippy::too_many_arguments)]
    pub fn add_annotation(
        &self,
        request_id: &str,
        project: &str,
        paper_id: &str,
        page: u32,
        rect: [f32; 4],
        quote: &str,
        text: &str,
        color: &str,
    ) -> Result<Value> {
        let quote = quote.trim();
        let text = text.trim();
        let color = color.trim();
        if page == 0 {
            bail!("批注页码无效");
        }
        if !valid_rect(rect) {
            bail!("批注区域无效");
        }
        if quote.is_empty() && text.is_empty() {
            bail!("批注需要引文或批注文字");
        }
        if quote.chars().count() > MAX_QUOTE || text.chars().count() > MAX_TEXT {
            bail!("批注内容过长");
        }
        if color.is_empty() {
            bail!("批注颜色无效");
        }
        self.mutate(request_id, |tx| {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM artifacts WHERE project_id=?1 AND id=?2)",
                params![project, paper_id],
                |r| r.get(0),
            )?;
            if !exists {
                bail!("论文不存在，无法保存批注");
            }
            let source = source_paper_ref(tx, project, paper_id)?;
            let project_row: Project =
                read_one(tx, "SELECT data FROM projects WHERE id=?1", [project])?;
            let run: ResearchRun =
                read_one(tx, "SELECT data FROM runs WHERE id=?1", [&project_row.active_run_id])?;
            let id = new_id();
            let record = Record {
                id: id.clone(),
                project_id: project.to_string(),
                run_id: Some(run.id),
                branch_id: None,
                revision: 1,
                research_revision: run.research_revision,
                kind: KIND.to_string(),
                title: if quote.is_empty() {
                    format!("批注 · 第 {page} 页")
                } else {
                    let preview: String = quote.chars().take(24).collect();
                    format!("批注 · 第 {page} 页 · {preview}")
                },
                body: serde_json::json!({
                    "paper_id": paper_id,
                    "page": page,
                    "rect": rect,
                    "quote": quote,
                    "text": text,
                    "color": color,
                    "deleted": false,
                }),
                evidence_kind: EvidenceKind::UserStatement,
                applicability: Applicability::Current,
                source_refs: vec![source],
                attempt_id: None,
                created_at: now(),
            };
            insert_record(tx, &record)?;
            event(
                tx,
                Some(project),
                "annotation_added",
                &id,
                &serde_json::json!({"paper_id": paper_id, "page": page}),
            )?;
            Ok(serde_json::to_value(annotation_from_record(&record)?)?)
        })
    }

    /// 某篇论文的全部当前批注（按页码、创建时间排序）。
    pub fn annotations(&self, project: &str, paper_id: &str) -> Result<Vec<Annotation>> {
        let conn = self.lock()?;
        let rows: Vec<Record> = read_many(
            &conn,
            "SELECT data FROM records WHERE project_id=?1 AND kind='annotation' \
             AND json_extract(data,'$.body.paper_id')=?2 \
             AND revision=(SELECT max(v.revision) FROM records v WHERE v.project_id=records.project_id AND v.id=records.id) \
             AND applicability!='superseded' ORDER BY json_extract(data,'$.body.page'), created_at",
            params![project, paper_id],
        )?;
        rows.iter()
            .map(annotation_from_record)
            .filter(|a| a.as_ref().is_ok_and(|a| !a.deleted))
            .collect()
    }

    /// 删除批注：追加 deleted 修订并置 Superseded，历史保留。
    pub fn delete_annotation(
        &self,
        request_id: &str,
        project: &str,
        annotation_id: &str,
    ) -> Result<Value> {
        self.mutate(request_id, |tx| {
            let latest: Option<String> = tx
                .query_row(
                    "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND kind='annotation' \
                     AND revision=(SELECT max(revision) FROM records WHERE project_id=?1 AND id=?2 AND kind='annotation')",
                    params![project, annotation_id],
                    |r| r.get(0),
                )
                .optional()?;
            let mut record: Record = match latest {
                Some(data) => serde_json::from_str(&data)?,
                None => bail!("批注不存在"),
            };
            if record.applicability == Applicability::Superseded {
                bail!("批注已删除");
            }
            record.revision += 1;
            record.applicability = Applicability::Superseded;
            record.body["deleted"] = serde_json::json!(true);
            record.created_at = now();
            insert_record(tx, &record)?;
            event(
                tx,
                Some(project),
                "annotation_removed",
                annotation_id,
                &serde_json::json!({"revision": record.revision}),
            )?;
            Ok(serde_json::json!({"removed": annotation_id, "revision": record.revision}))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup_with_paper() -> (tempfile::TempDir, Store, String, String) {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = Store::open(dir.path()).expect("store");
        let value = store.create_project("setup", "测试项目", "批注测试").unwrap();
        let project: Project = serde_json::from_value(value).expect("project");
        let paper_id = new_id();
        store
            .mutate(&new_id(), |tx| {
                let artifact = Artifact {
                    id: paper_id.clone(),
                    project_id: project.id.clone(),
                    run_id: None,
                    branch_id: None,
                    revision: 1,
                    research_revision: 1,
                    relative_path: format!("research/{}/sources/{paper_id}.pdf", project.id),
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
                    params![&artifact.id, &artifact.project_id, &artifact.relative_path, artifact.size as i64, json(&artifact)?],
                )?;
                // source_paper 记录：批注依赖解析。
                let record = Record {
                    id: new_id(),
                    project_id: project.id.clone(),
                    run_id: None,
                    branch_id: None,
                    revision: 1,
                    research_revision: 1,
                    kind: "source_paper".to_string(),
                    title: format!("{paper_id}.pdf"),
                    body: serde_json::json!({"artifact_id": paper_id, "parse_state": "pending"}),
                    evidence_kind: EvidenceKind::Literature,
                    applicability: Applicability::Current,
                    source_refs: vec![],
                    attempt_id: None,
                    created_at: now(),
                };
                insert_record(tx, &record)?;
                Ok(serde_json::json!({"paper": paper_id}))
            })
            .expect("paper");
        (dir, store, project.id, paper_id)
    }

    #[test]
    fn add_and_list_annotations() {
        let (_dir, store, project, paper) = setup_with_paper();
        let out = store
            .add_annotation(
                "a1",
                &project,
                &paper,
                3,
                [0.1, 0.2, 0.5, 0.05],
                "关键假设",
                "这里要复核",
                "#ff0000",
            )
            .expect("add");
        let ann: Annotation = serde_json::from_value(out).expect("annotation");
        assert_eq!(ann.page, 3);
        assert_eq!(ann.quote, "关键假设");
        assert!(!ann.deleted);

        store
            .add_annotation("a2", &project, &paper, 1, [0.0, 0.0, 0.9, 0.1], "", "首页批注", "#00ff00")
            .unwrap();
        let list = store.annotations(&project, &paper).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].page, 1);
        assert_eq!(list[1].page, 3);
    }

    #[test]
    fn rejects_invalid_input() {
        let (_dir, store, project, paper) = setup_with_paper();
        assert!(store
            .add_annotation("a1", &project, &paper, 0, [0.1, 0.1, 0.2, 0.2], "q", "", "#fff")
            .unwrap_err()
            .to_string()
            .contains("页码"));
        assert!(store
            .add_annotation("a2", &project, &paper, 1, [0.9, 0.1, 0.5, 0.2], "q", "", "#fff")
            .unwrap_err()
            .to_string()
            .contains("区域"));
        assert!(store
            .add_annotation("a3", &project, &paper, 1, [0.1, 0.1, 0.2, 0.2], "", "", "#fff")
            .unwrap_err()
            .to_string()
            .contains("引文或批注"));
        assert!(store
            .add_annotation("a4", &project, "ghost", 1, [0.1, 0.1, 0.2, 0.2], "q", "", "#fff")
            .unwrap_err()
            .to_string()
            .contains("论文不存在"));
    }

    #[test]
    fn delete_marks_superseded_and_hides_from_list() {
        let (_dir, store, project, paper) = setup_with_paper();
        let out = store
            .add_annotation("a1", &project, &paper, 2, [0.1, 0.1, 0.2, 0.2], "q", "t", "#fff")
            .unwrap();
        let ann: Annotation = serde_json::from_value(out).unwrap();
        store.delete_annotation("a2", &project, &ann.id).unwrap();
        assert!(store.annotations(&project, &paper).unwrap().is_empty());
        // 历史仍保留（2 个修订），且重复删除报错。锁在局部作用域内释放，避免与后续调用互锁。
        let revisions: u32 = {
            let conn = store.lock().unwrap();
            conn.query_row(
                "SELECT count(*) FROM records WHERE project_id=?1 AND id=?2",
                params![project, ann.id],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(revisions, 2);
        assert!(store
            .delete_annotation("a3", &project, &ann.id)
            .unwrap_err()
            .to_string()
            .contains("已删除"));
    }
}
