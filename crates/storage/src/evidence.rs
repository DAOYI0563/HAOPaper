use super::*;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

fn reference(record: &Record) -> ObjectRef {
    ObjectRef {
        id: record.id.clone(),
        revision: record.revision,
    }
}
fn latest_records_tx(tx: &Connection, project: &str) -> Result<Vec<Record>> {
    read_many(
        tx,
        "SELECT r.data FROM records r WHERE r.project_id=?1 AND r.revision=(SELECT max(v.revision) FROM records v WHERE v.project_id=r.project_id AND v.id=r.id) ORDER BY r.rowid",
        [project],
    )
}
fn exact(tx: &Connection, project: &str, reference: &ObjectRef) -> Result<Record> {
    read_one(
        tx,
        "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3",
        params![project, reference.id, reference.revision],
    )
}
/// Follow exact version dependencies, including intermediate non-novelty records.
/// Only publish new versions of affected novelty conclusions; history is immutable.
fn invalidate(tx: &Connection, project: &str, seed: &ObjectRef, reason: &str) -> Result<usize> {
    let all: Vec<Record> = read_many(
        tx,
        "SELECT data FROM records WHERE project_id=?1 ORDER BY rowid",
        [project],
    )?;
    let mut affected = BTreeSet::from([seed.clone()]);
    loop {
        let before = affected.len();
        for record in &all {
            if record.source_refs.iter().any(|r| affected.contains(r)) {
                affected.insert(reference(record));
            }
        }
        if before == affected.len() {
            break;
        }
    }
    let mut count = 0;
    for mut record in latest_records_tx(tx, project)? {
        if record.kind.contains("novelty")
            && affected.contains(&reference(&record))
            && record.applicability != Applicability::NeedsReview
        {
            let previous = reference(&record);
            record.revision += 1;
            record.applicability = Applicability::NeedsReview;
            record.created_at = now();
            record.attempt_id = None;
            record.source_refs.push(previous);
            record.body["evidence_review_invalidation"] =
                json!({"evidence_ref":seed,"reason":reason});
            insert_record(tx, &record)?;
            count += 1;
        }
    }
    Ok(count)
}

impl Store {
    /// Validate current manual-review eligibility without changing historical facts.
    /// A derived summary cannot bypass a rejected source through an intermediate record.
    pub fn validate_evidence_usage(&self, project: &str, references: &[ObjectRef]) -> Result<()> {
        let conn = self.lock()?;
        let mut pending = references.to_vec();
        let mut visited = BTreeSet::new();
        while let Some(target) = pending.pop() {
            if !visited.insert(target.clone()) {
                continue;
            }
            let review: Option<String> = conn.query_row(
                "SELECT json_extract(data,'$.body.status') FROM records WHERE project_id=?1 AND kind='evidence_review' AND json_extract(data,'$.body.evidence_ref.id')=?2 AND json_extract(data,'$.body.evidence_ref.revision')=?3 ORDER BY rowid DESC LIMIT 1",
                params![project,target.id,target.revision], |row| row.get(0),
            ).optional()?;
            if review.as_deref().is_some_and(|status| status != "accurate") {
                bail!(
                    "证据 {} / v{} 的最新人工核查存在问题，不能用于科学结论",
                    target.id,
                    target.revision
                );
            }
            let record: Option<String> = conn
                .query_row(
                    "SELECT data FROM records WHERE project_id=?1 AND id=?2 AND revision=?3",
                    params![project, target.id, target.revision],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(raw) = record {
                let record: Record = serde_json::from_str(&raw)?;
                pending.extend(record.source_refs);
            } else {
                let artifact: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM artifacts WHERE project_id=?1 AND id=?2 AND revision=?3)",params![project,target.id,target.revision],|row|row.get(0))?;
                if !artifact {
                    bail!("证据引用不存在或不属于当前项目");
                }
            }
        }
        Ok(())
    }

    pub fn literature_owned_records(
        &self,
        project: &str,
        kind: &str,
        branch: Option<&str>,
    ) -> Result<Vec<Record>> {
        read_many(
            &*self.lock()?,
            "SELECT r.data FROM records r WHERE r.project_id=?1 AND r.kind=?2 AND json_extract(r.data,'$.branch_id') IS ?3 AND r.revision=(SELECT max(v.revision) FROM records v WHERE v.project_id=r.project_id AND v.id=r.id AND json_extract(v.data,'$.branch_id') IS ?3) ORDER BY r.created_at,r.rowid",
            params![project, kind, branch],
        )
    }

    pub fn literature_retry_child(
        &self,
        project: &str,
        token: &str,
        kind: &str,
    ) -> Result<Option<ResearchTask>> {
        let conn = self.lock()?;
        let tasks: Vec<ResearchTask> = read_many(
            &conn,
            "SELECT data FROM tasks WHERE project_id=?1 AND kind=?2 AND json_extract(data,'$.input.retry_token')=?3 ORDER BY rowid DESC LIMIT 1",
            params![project, kind, token],
        )?;
        Ok(tasks.into_iter().next())
    }

    pub fn literature_chunk_attempted(
        &self,
        project: &str,
        token: &str,
        index: usize,
    ) -> Result<bool> {
        self.lock()?.query_row("SELECT EXISTS(SELECT 1 FROM tasks WHERE project_id=?1 AND kind='evidence_extract' AND json_extract(data,'$.input.retry_token')=?2 AND json_extract(data,'$.input.chunk_index')=?3)", params![project,token,index as i64], |r|r.get(0)).map_err(Into::into)
    }

    pub fn literature_source_document(
        &self,
        project: &str,
        source: &ObjectRef,
    ) -> Result<Option<Record>> {
        let records: Vec<Record> = read_many(
            &*self.lock()?,
            "SELECT data FROM records WHERE project_id=?1 AND kind='canonical_document' AND json_extract(data,'$.body.source_pdf')=?2 ORDER BY rowid DESC LIMIT 1",
            params![project, source.id],
        )?;
        Ok(records.into_iter().next())
    }

    pub fn literature_repair_queue(&self, project: &str) -> Result<Value> {
        self.project(project)?;
        let mut grouped = BTreeMap::<String, Record>::new();
        for reading in latest_records_tx(&*self.lock()?, project)?
            .into_iter()
            .filter(|r| r.kind == "prior_work_reading")
        {
            if let Some(id) = reading.body["work_ref"]["id"].as_str() {
                grouped.insert(id.to_owned(), reading);
            }
        }
        let failures: Vec<_> = grouped
            .into_values()
            .filter(|r| r.body["state"] != "ready")
            .collect();
        Ok(json!({"failures":failures,"source_pdfs":self.source_pdfs(project)?}))
    }

    pub fn review_evidence(
        &self,
        request: &str,
        project: &str,
        evidence: &ObjectRef,
        status: &str,
        note: &str,
    ) -> Result<Value> {
        if !["accurate", "conditions_missing", "parse_error", "rejected"].contains(&status) {
            bail!("证据核查状态无效");
        }
        if status != "accurate" && note.trim().is_empty() {
            bail!("发现问题时必须填写核查说明");
        }
        self.mutate(request, |tx| {
            let source = exact(tx, project, evidence)?;
            let refs = &source.source_refs;
            for source_ref in refs {
                let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM records WHERE project_id=?1 AND id=?2 AND revision=?3 UNION ALL SELECT 1 FROM artifacts WHERE project_id=?1 AND id=?2 AND revision=?3)", params![project,source_ref.id,source_ref.revision], |r| r.get(0))?;
                if !exists { bail!("证据包含无效来源引用"); }
            }
            if !["evidence_claim", "evidence_chunk", "prior_work_reading"].contains(&source.kind.as_str()) { bail!("只能核查具体文献证据"); }
            let invalidated_count = if status != "accurate" { invalidate(tx, project, evidence, note.trim())? } else { 0 };
            let review = Record { id:new_id(), project_id:project.into(), run_id:source.run_id.clone(), branch_id:source.branch_id.clone(), revision:1, research_revision:source.research_revision, kind:"evidence_review".into(), title:format!("{} · 人工核查", source.title), body:json!({"evidence_ref":evidence,"status":status,"note":note.trim(),"invalidated_count":invalidated_count}), evidence_kind:EvidenceKind::Literature, applicability:Applicability::Current, source_refs:vec![evidence.clone()], attempt_id:None, created_at:now() };
            insert_record(tx, &review)?;
            event(tx, Some(project), "evidence_reviewed", &review.id, &json!({"invalidated_count":invalidated_count}))?;
            Ok(json!({"review":review,"invalidated_count":invalidated_count}))
        })
    }

    pub fn retry_literature(
        &self,
        request: &str,
        project: &str,
        failure_ref: &ObjectRef,
        action: &str,
        replacement: Option<&ObjectRef>,
    ) -> Result<Value> {
        if !["download", "parse", "locate"].contains(&action) {
            bail!("修复动作必须是 download、parse 或 locate");
        }
        self.mutate(request, |tx| {
            let project_record: Project = read_one(tx, "SELECT data FROM projects WHERE id=?1", [project])?;
            let run: ResearchRun = read_one(tx, "SELECT data FROM runs WHERE id=?1", [&project_record.active_run_id])?;
            if project_record.archived || run.handed_off || run.owner_id != self.instance_id { bail!("当前项目不能派发修复任务"); }
            let failed = exact(tx, project, failure_ref)?;
            if failed.kind != "prior_work_reading" || failed.body["state"] == "ready" { bail!("请选择失败的全文核查记录"); }
            let work_ref: ObjectRef = serde_json::from_value(failed.body["work_ref"].clone())?;
            let work = exact(tx, project, &work_ref)?;
            if work.kind != "prior_work" { bail!("全文核查未关联有效文献"); }
            let latest_failure = latest_records_tx(tx, project)?.into_iter().filter(|r| r.kind == "prior_work_reading" && r.body["work_ref"]["id"] == work.id).last().context("找不到核查记录")?;
            if reference(&latest_failure) != *failure_ref { bail!("核查结果已有更新，请刷新修复队列"); }
            let active: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM tasks WHERE project_id=?1 AND kind='paper_full_text' AND json_extract(data,'$.input.work_ref.id')=?2 AND status IN ('QUEUED','DISPATCHING','RUNNING','UNKNOWN'))", params![project,work.id], |r| r.get(0))?;
            if active { bail!("该文献已有全文任务，请等待结果后再修复"); }
            let mut refs = vec![failure_ref.clone(), work_ref.clone()];
            let mut mapping_ref = None;
            if let Some(source) = replacement {
                let artifact: Artifact = read_one(tx, "SELECT data FROM artifacts WHERE project_id=?1 AND id=?2 AND revision=?3", params![project,source.id,source.revision])?;
                if artifact.kind != "source_pdf" || artifact.media_type != "application/pdf" { bail!("替换来源必须是本项目导入的 PDF"); }
                let mapping = Record { id:new_id(), project_id:project.into(), run_id:Some(run.id.clone()), branch_id:failed.branch_id.clone(), revision:1, research_revision:project_record.revision, kind:"paper_source_mapping".into(), title:format!("{} · 替换原文", work.title), body:json!({"work_ref":work_ref,"source_ref":source,"failed_ref":failure_ref,"identity_state":"pending_content_verification"}), evidence_kind:EvidenceKind::Literature, applicability:Applicability::Current, source_refs:vec![work_ref.clone(),source.clone(),failure_ref.clone()], attempt_id:None, created_at:now() };
                mapping_ref=Some(reference(&mapping));
                insert_record(tx, &mapping)?;
                refs.push(source.clone());
            }
            let mut invalidated_count = invalidate(tx, project, failure_ref, "人工请求重新获取或核查原文")?;
            invalidated_count += invalidate(tx, project, &work_ref, "人工请求重新获取或核查原文")?;
            let id=new_id();
            let task=ResearchTask { id:id.clone(), project_id:project.into(), run_id:run.id, branch_id:failed.branch_id.clone(), research_revision:project_record.revision, stage:run.stage, kind:"paper_full_text".into(), status:TaskStatus::Queued, input:json!({"work_ref":work_ref,"language":failed.body["language"].as_str().unwrap_or("en"),"retry":{"action":action,"failed_ref":failure_ref,"replacement_source":replacement},"replacement_mapping_ref":mapping_ref}), dependencies:vec![], created_at:now(), updated_at:now(), reason:None, attempt_id:None };
            insert_task(tx, &task)?;
            event(tx, Some(project), "literature_retry_queued", &id, &json!({"action":action,"invalidated_count":invalidated_count,"source_refs":refs}))?;
            Ok(json!({"request_id":request,"state":"queued","message":"已创建新的全文修复任务","object_id":id,"invalidated_count":invalidated_count}))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (tempfile::TempDir, Store, Project, Record) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("workspace")).unwrap();
        let project: Project = serde_json::from_value(
            store
                .create_project(&new_id(), "Evidence", "Repair tests")
                .unwrap(),
        )
        .unwrap();
        let evidence = Record {
            id: new_id(),
            project_id: project.id.clone(),
            run_id: Some(project.active_run_id.clone()),
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "evidence_claim".into(),
            title: "A located claim".into(),
            body: json!({"quote_located":true}),
            evidence_kind: EvidenceKind::Literature,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: now(),
        };
        store.insert_record(&evidence).unwrap();
        (dir, store, project, evidence)
    }
    #[test]
    fn skip_document_pivot_is_allowed_and_resolvable() {
        let (_dir, store, project, _evidence) = setup();
        let decision = store
            .request_pivot(
                &new_id(),
                &project.id,
                "skip_document",
                Some("doc-1".into()),
                "论文解析质量不合格",
            )
            .unwrap();
        let id = decision["id"].as_str().unwrap().to_string();
        let resolved = store
            .resolve_pivot(&new_id(), &project.id, &id, true, "确认跳过")
            .unwrap();
        assert_eq!(resolved["status"], "approved");
        assert!(
            store
                .approved_pivot(&project.id, "skip_document", Some("doc-1"))
                .unwrap()
                .is_some()
        );
    }
    #[test]
    fn reviews_are_exact_append_only_and_invalidate_transitive_novelty() {
        let (_dir, store, project, evidence) = setup();
        let intermediate = Record {
            id: new_id(),
            kind: "comparison".into(),
            source_refs: vec![reference(&evidence)],
            ..evidence.clone()
        };
        store.insert_record(&intermediate).unwrap();
        let novelty = Record {
            id: new_id(),
            kind: "novelty_assessment".into(),
            source_refs: vec![reference(&intermediate)],
            ..evidence.clone()
        };
        store.insert_record(&novelty).unwrap();
        assert!(
            store
                .review_evidence(
                    &new_id(),
                    &project.id,
                    &reference(&evidence),
                    "parse_error",
                    ""
                )
                .is_err()
        );
        assert!(
            store
                .review_evidence(
                    &new_id(),
                    "other-project",
                    &reference(&evidence),
                    "accurate",
                    ""
                )
                .is_err()
        );
        let request = new_id();
        let first = store
            .review_evidence(
                &request,
                &project.id,
                &reference(&evidence),
                "conditions_missing",
                "Only valid at high SNR",
            )
            .unwrap();
        assert_eq!(first["invalidated_count"], 1);
        assert_eq!(
            store
                .review_evidence(
                    &request,
                    &project.id,
                    &reference(&evidence),
                    "conditions_missing",
                    "Only valid at high SNR"
                )
                .unwrap(),
            first
        );
        assert_eq!(
            store
                .record(&project.id, &reference(&novelty))
                .unwrap()
                .applicability,
            Applicability::Current
        );
        assert_eq!(
            store
                .latest_record(&project.id, &novelty.id)
                .unwrap()
                .applicability,
            Applicability::NeedsReview
        );
        store
            .review_evidence(
                &new_id(),
                &project.id,
                &reference(&evidence),
                "accurate",
                "Checked again",
            )
            .unwrap();
        assert_eq!(
            store
                .latest_records(&project.id, "evidence_review")
                .unwrap()
                .len(),
            2
        );
    }
    #[test]
    fn eligibility_uses_latest_exact_review_and_checks_transitive_sources() {
        let (_dir, store, project, evidence) = setup();
        let summary = Record {
            id: new_id(),
            kind: "research_context".into(),
            source_refs: vec![reference(&evidence)],
            ..evidence.clone()
        };
        store.insert_record(&summary).unwrap();
        assert!(
            store
                .validate_evidence_usage(&project.id, &[reference(&summary)])
                .is_ok()
        );
        store
            .review_evidence(
                &new_id(),
                &project.id,
                &reference(&evidence),
                "rejected",
                "Wrong experimental condition",
            )
            .unwrap();
        assert!(
            store
                .validate_evidence_usage(&project.id, &[reference(&evidence)])
                .is_err()
        );
        assert!(
            store
                .validate_evidence_usage(&project.id, &[reference(&summary)])
                .is_err()
        );
        let revised = Record {
            revision: 2,
            source_refs: vec![],
            ..evidence.clone()
        };
        store.insert_record(&revised).unwrap();
        assert!(
            store
                .validate_evidence_usage(&project.id, &[reference(&revised)])
                .is_ok()
        );
        store
            .review_evidence(
                &new_id(),
                &project.id,
                &reference(&evidence),
                "accurate",
                "Verified original condition",
            )
            .unwrap();
        assert!(
            store
                .validate_evidence_usage(&project.id, &[reference(&summary)])
                .is_ok()
        );
        assert_eq!(
            store
                .record(&project.id, &reference(&evidence))
                .unwrap()
                .body,
            evidence.body
        );
        let mut cycle_a = Record {
            id: new_id(),
            kind: "comparison".into(),
            ..evidence.clone()
        };
        let cycle_b = Record {
            id: new_id(),
            kind: "comparison".into(),
            source_refs: vec![reference(&cycle_a)],
            ..evidence.clone()
        };
        cycle_a.source_refs = vec![reference(&cycle_b)];
        store.insert_record(&cycle_a).unwrap();
        store.insert_record(&cycle_b).unwrap();
        assert!(
            store
                .validate_evidence_usage(&project.id, &[reference(&cycle_a)])
                .is_ok()
        );
    }
    #[test]
    fn branch_replacement_binding_authorizes_exact_pdf_without_sibling_access() {
        let (_dir, store, project, evidence) = setup();
        let branch: ResearchBranch = serde_json::from_value(
            store
                .create_branch(
                    &new_id(),
                    &project.id,
                    None,
                    "Repair branch",
                    "A mechanism",
                    "A counterexample",
                )
                .unwrap(),
        )
        .unwrap();
        let sibling: ResearchBranch = serde_json::from_value(
            store
                .create_branch(
                    &new_id(),
                    &project.id,
                    None,
                    "Sibling",
                    "Another mechanism",
                    "A counterexample",
                )
                .unwrap(),
        )
        .unwrap();
        let work = Record {
            id: new_id(),
            kind: "prior_work".into(),
            branch_id: Some(branch.id.clone()),
            ..evidence.clone()
        };
        store.insert_record(&work).unwrap();
        let failure = Record {
            id: new_id(),
            kind: "prior_work_reading".into(),
            branch_id: Some(branch.id.clone()),
            body: json!({"work_ref":reference(&work),"state":"unavailable"}),
            source_refs: vec![reference(&work)],
            ..evidence.clone()
        };
        store.insert_record(&failure).unwrap();
        let pdf = store
            .write_artifact(
                &project.id,
                Some(&project.active_run_id),
                1,
                "source_pdf",
                "selected.pdf",
                "application/pdf",
                b"%PDF-1.7\n%%EOF",
                None,
            )
            .unwrap();
        let source = ObjectRef {
            id: pdf.id,
            revision: pdf.revision,
        };
        store
            .retry_literature(
                &new_id(),
                &project.id,
                &reference(&failure),
                "parse",
                Some(&source),
            )
            .unwrap();
        assert!(
            store
                .validate_branch_refs(&project.id, Some(&branch.id), &[source.clone()])
                .is_ok()
        );
        assert!(
            store
                .validate_branch_refs(&project.id, Some(&sibling.id), &[source])
                .is_err()
        );
    }
    #[test]
    fn queue_groups_latest_result_and_retry_validates_sources_and_creates_new_task() {
        let (_dir, store, project, evidence) = setup();
        let work = Record {
            id: new_id(),
            kind: "prior_work".into(),
            ..evidence.clone()
        };
        store.insert_record(&work).unwrap();
        let failure = Record {
            id: new_id(),
            kind: "prior_work_reading".into(),
            body: json!({"work_ref":reference(&work),"state":"unavailable"}),
            source_refs: vec![reference(&work)],
            ..evidence.clone()
        };
        store.insert_record(&failure).unwrap();
        assert_eq!(
            store.literature_repair_queue(&project.id).unwrap()["failures"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(
            store
                .retry_literature(&new_id(), &project.id, &reference(&failure), "bogus", None)
                .is_err()
        );
        assert!(
            store
                .retry_literature(
                    &new_id(),
                    &project.id,
                    &reference(&failure),
                    "parse",
                    Some(&ObjectRef {
                        id: "missing".into(),
                        revision: 1
                    })
                )
                .is_err()
        );
        let pdf = store
            .write_artifact(
                &project.id,
                Some(&project.active_run_id),
                1,
                "source_pdf",
                "replacement.pdf",
                "application/pdf",
                b"%PDF-1.7\n%%EOF",
                None,
            )
            .unwrap();
        let source = ObjectRef {
            id: pdf.id,
            revision: pdf.revision,
        };
        let queued = store
            .retry_literature(
                &new_id(),
                &project.id,
                &reference(&failure),
                "parse",
                Some(&source),
            )
            .unwrap();
        assert!(queued["object_id"].as_str().is_some());
        assert!(
            store
                .retry_literature(&new_id(), &project.id, &reference(&failure), "locate", None)
                .is_err()
        );
        let mappings = store
            .latest_records(&project.id, "paper_source_mapping")
            .unwrap();
        assert_eq!(mappings[0].body["source_ref"], json!(source));
        let ready = Record {
            id: new_id(),
            body: json!({"work_ref":reference(&work),"state":"ready"}),
            ..failure.clone()
        };
        store.insert_record(&ready).unwrap();
        assert!(
            store.literature_repair_queue(&project.id).unwrap()["failures"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            store
                .record(&project.id, &reference(&failure))
                .unwrap()
                .body["state"],
            "unavailable"
        );
    }
}
