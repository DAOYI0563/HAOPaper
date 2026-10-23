use super::*;
use haopaper_literature::{
    mineru::CanonicalBlock,
    pdf::download_pdf,
    search::{Paper, PaperSearchService, normalize_doi},
};
use serde::Deserialize;

fn identity(paper: &Paper) -> String {
    paper
        .doi
        .as_ref()
        .map(|d| format!("doi:{}", normalize_doi(d)))
        .unwrap_or_else(|| format!("{}:{}", paper.source, paper.source_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use haopaper_storage::{CredentialStore, Store};
    use std::sync::Arc;

    #[tokio::test]
    async fn existing_pdf_evidence_is_reused_only_after_identity_quality_and_quote_checks() {
        for located in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let store = Arc::new(Store::open(root.path().join("workspace")).unwrap());
            let engine = Engine::new(
                store.clone(),
                Arc::new(CredentialStore::new(root.path().join("credentials")).unwrap()),
            )
            .unwrap();
            let project: Project = serde_json::from_value(
                store
                    .create_project(&new_id(), "Source fixture", "Test source provenance")
                    .unwrap(),
            )
            .unwrap();
            store
                .control_run(&new_id(), &project.id, RunControl::Start)
                .unwrap();
            store.admit_projects(1).unwrap();
            let pdf = store
                .write_artifact(
                    &project.id,
                    Some(&project.active_run_id),
                    1,
                    "source_pdf",
                    "fixture.pdf",
                    "application/pdf",
                    b"%PDF-1.7\n%%EOF",
                    None,
                )
                .unwrap();
            let base = Record {
                id: new_id(),
                project_id: project.id.clone(),
                run_id: Some(project.active_run_id.clone()),
                branch_id: None,
                revision: 1,
                research_revision: 1,
                kind: "prior_work".into(),
                title: "A controlled source fixture".into(),
                body: json!({}),
                evidence_kind: EvidenceKind::Literature,
                applicability: Applicability::Current,
                source_refs: vec![],
                attempt_id: None,
                created_at: now(),
            };
            let paper = Paper {
                source: "fixture".into(),
                source_id: "known-paper".into(),
                title: base.title.clone(),
                authors: vec!["Fixture".into()],
                year: Some(2026),
                doi: None,
                pmid: None,
                url: "https://example.org/paper".into(),
                abstract_text: None,
                pdf_urls: vec![],
                venue: None,
                evidence_scope: "metadata".into(),
                retrieved_at: now(),
                identity_verified: true,
                raw: json!({}),
            };
            let work = Record {
                body: json!(paper),
                ..base.clone()
            };
            store.insert_record(&work).unwrap();
            let doc = Record {
                id: new_id(),
                kind: "canonical_document".into(),
                body: json!({"source_pdf":pdf.id,"blocks":[{"id":"block-1","page":1,"kind":"text","text":"A controlled source fixture. The comparison has a negative result.","raw":{}}]}),
                ..base.clone()
            };
            store.insert_record(&doc).unwrap();
            for (kind, body) in [
                (
                    "document_review",
                    json!({"document_ref":reference(&doc),"usable_for_extraction":true,"observed_title":work.title}),
                ),
                (
                    "evidence_chunk",
                    json!({"document_ref":reference(&doc),"chunk_index":0,"summary":"The comparison is negative."}),
                ),
                (
                    "evidence_claim",
                    json!({"document_ref":reference(&doc),"quote_located":located,"extraction":{"quote":"The comparison has a negative result.","page":1,"block_id":"block-1"}}),
                ),
            ] {
                store
                    .insert_record(&Record {
                        id: new_id(),
                        kind: kind.into(),
                        body,
                        ..base.clone()
                    })
                    .unwrap();
            }
            store
                .enqueue_manual_task(
                    &new_id(),
                    &project.id,
                    "paper_full_text",
                    json!({"work_ref":reference(&work),"language":"en"}),
                )
                .unwrap();
            let (task, attempt) = store.claim_task().unwrap().unwrap();
            engine
                .read_prior_work(&task, &attempt, &mut Usage::default())
                .await
                .unwrap();
            let current = store.latest_record(&project.id, &work.id).unwrap();
            assert_eq!(
                current.body["evidence_scope"],
                if located { "full_text" } else { "metadata" }
            );
            assert_eq!(
                store.record(&project.id, &reference(&work)).unwrap().body["evidence_scope"],
                "metadata"
            );
            assert!(
                store
                    .latest_records(&project.id, "paper_fetch_request")
                    .unwrap()
                    .is_empty()
            );
            assert!(
                store
                    .latest_records(&project.id, "model_request")
                    .unwrap()
                    .is_empty()
            );
            if located {
                assert_eq!(
                    current.body["full_text"]["evidence"][0]["body"]["extraction"]["quote"],
                    "The comparison has a negative result."
                );
            }
        }
    }
}
fn title_key(title: &str) -> String {
    title
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

#[derive(Serialize, Deserialize)]
struct SourceChoice {
    work_ref: ObjectRef,
    reason: String,
    language: String,
}
#[derive(Serialize, Deserialize)]
struct SourcePlan {
    papers: Vec<SourceChoice>,
    explanation: String,
}

impl Engine {
    fn paper_service(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
    ) -> Result<PaperSearchService> {
        let settings = self.execution_settings(task, attempt)?;
        let mut keys = BTreeMap::new();
        for service in &settings.services {
            if let Some(key) = service
                .credential_ref
                .as_ref()
                .and_then(|r| self.credentials.get(r).ok())
            {
                keys.insert(service.kind.clone(), key);
            }
        }
        PaperSearchService::new(settings.services, keys)
    }

    pub(super) async fn acquire_paper(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let work_ref: ObjectRef = serde_json::from_value(task.input["work_ref"].clone())?;
        let work = self.store.record(&task.project_id, &work_ref)?;
        if work.kind != "prior_work" {
            bail!("下载对象不是已核验文献");
        }
        let paper: Paper = serde_json::from_value(work.body.clone())?;
        let key = identity(&paper);
        let existing = self
            .store
            .latest_records(&task.project_id, "paper_download")?
            .into_iter()
            .rev()
            .find(|r| r.body["identity"] == key && r.body["state"] == "downloaded");
        if let Some(existing) = existing {
            return self.store.complete_task(
                &task.id,
                &attempt.id,
                json!({"state":"reused","download_ref":reference(&existing)}),
                vec![],
                vec![],
                None,
                usage.clone(),
            );
        }
        let service = self.paper_service(task, attempt)?;
        let discovery = service.discover_pdf(&paper).await?;
        let intent = self.science_record(
            task,
            attempt,
            "paper_fetch_request",
            &format!("{} · 原文获取", paper.title),
            json!({"work_ref":work_ref,"identity":key,"discovery":discovery}),
            EvidenceKind::Literature,
            vec![work_ref.clone()],
        )?;
        let intent_ref = reference(&intent);
        self.store.insert_record(&intent)?;
        let directory = self
            .store
            .project_directory(&task.project_id)?
            .join("work")
            .join(&attempt.id);
        std::fs::create_dir_all(&directory)?;
        let temporary = directory.join(format!("{}.pdf", new_id()));
        let limit = self
            .execution_settings(task, attempt)?
            .services
            .iter()
            .find(|s| s.kind == "mineru" && s.enabled)
            .and_then(|s| s.options.get("max_pdf_bytes"))
            .and_then(Value::as_u64)
            .unwrap_or(200 * 1024 * 1024);
        let (body, mut refs, source) = match download_pdf(&discovery, &temporary, limit).await {
            Ok(download) => {
                let artifact = self.store.write_file_artifact(
                    &task.project_id,
                    Some(&task.run_id),
                    task.research_revision,
                    "source_pdf",
                    &format!("{}.pdf", work.id),
                    "application/pdf",
                    &temporary,
                    Some(&attempt.id),
                )?;
                let _ = std::fs::remove_file(&temporary);
                let source = ObjectRef {
                    id: artifact.id.clone(),
                    revision: artifact.revision,
                };
                (
                    json!({"work_ref":work_ref,"identity":key,"state":"downloaded","source_ref":source,"receipt":download}),
                    vec![source.clone()],
                    Some(source),
                )
            }
            Err(error) => (
                json!({"work_ref":work_ref,"identity":key,"state":"unavailable","reason":error.to_string(),"discovery":discovery}),
                vec![],
                None,
            ),
        };
        refs.extend([work_ref.clone(), intent_ref]);
        let download = self.science_record(
            task,
            attempt,
            "paper_download",
            &format!("{} · 原文获取结果", paper.title),
            body.clone(),
            EvidenceKind::Literature,
            refs,
        )?;
        let mut records = vec![download];
        if let Some(source) = source {
            records.push(self.science_record(task,attempt,"source_paper",&paper.title,json!({"metadata_ref":work_ref,"source_ref":source,"identity_state":"metadata_verified_content_pending","origin":"native_download"}),EvidenceKind::Literature,vec![work_ref,source])?);
        }
        self.store.complete_task(
            &task.id,
            &attempt.id,
            body,
            records,
            vec![],
            None,
            usage.clone(),
        )
    }

    /// Select the nearest relevant works before spending a full-text parse on them.
    /// Selection is saved across child-task attempts and can expand in later revisions.
    pub(super) async fn prepare_prior_sources(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        idea: &Record,
        works: &[Record],
        usage: &mut Usage,
    ) -> Result<bool> {
        if works.is_empty() {
            return Ok(false);
        }
        let saved = self
            .store
            .stage_records(
                &task.project_id,
                "source_acquisition_plan",
                task.research_revision,
            )?
            .into_iter()
            .find(|r| r.body["task_id"] == task.id);
        let plan = if let Some(saved) = saved {
            serde_json::from_value::<SourcePlan>(saved.body["plan"].clone())?
        } else {
            let reply:ScienceReply<SourcePlan>=self.science_json_checked(task,attempt,Some("literature"),
                "从已核验条目中选择本候选最需要阅读原文的近邻与强 baseline。首批优先 2—4 篇覆盖核心机制和最强反例的工作；这是单批获取计划，后续缺证据时仍可追加。不要为凑数量选择无关条目。输出 {\"papers\":[{\"work_ref\":{id,revision},\"reason\":字符串,\"language\":MinerU实际文档语言代码如en/ch}],\"explanation\":字符串}。work_ref 只能来自 works.ref。无法找到相关条目时 papers 可为空，并具体说明缺口。",
                json!({"idea":compact_record(idea),"works":works.iter().map(compact_record).collect::<Vec<_>>()}),&BTreeSet::new(),usage,|plan:&SourcePlan|{
                    let mut seen=BTreeSet::new();
                    for choice in &plan.papers{
                        if !works.iter().any(|w|reference(w)==choice.work_ref) || !seen.insert(choice.work_ref.clone()) || choice.reason.trim().is_empty() || choice.language.trim().is_empty(){bail!("全文获取计划含无效、重复文献或缺少选择依据/文档语言");}
                    }Ok(())
                }).await?;
            let record = self.science_record(
                task,
                attempt,
                "source_acquisition_plan",
                "近邻原文获取计划",
                json!({"task_id":task.id,"idea_ref":reference(idea),"plan":reply.value}),
                EvidenceKind::Inference,
                vec![reference(idea), reply.trace],
            )?;
            self.store.insert_record(&record)?;
            reply.value
        };
        let readings = self.store.stage_records(
            &task.project_id,
            "prior_work_reading",
            task.research_revision,
        )?;
        let mut children = vec![];
        for choice in plan.papers {
            let work = self
                .store
                .latest_record(&task.project_id, &choice.work_ref.id)?;
            if work.body["evidence_scope"] == "full_text"
                || readings.iter().any(|r| r.body["work_ref"]["id"] == work.id)
            {
                continue;
            }
            children.push(self.science_child(task,"paper_full_text",task.stage,json!({"work_ref":reference(&work),"language":choice.language,"reason":choice.reason})));
        }
        if children.is_empty() {
            return Ok(false);
        }
        self.store
            .defer_to_children(&task.id, &attempt.id, children, usage.clone())?;
        Ok(true)
    }

    pub(super) async fn read_prior_work(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let work_ref: ObjectRef = serde_json::from_value(task.input["work_ref"].clone())?;
        let work = self.store.latest_record(&task.project_id, &work_ref.id)?;
        if work.body["evidence_scope"] == "full_text" {
            return self.store.complete_task(
                &task.id,
                &attempt.id,
                json!({"state":"reused","work_ref":reference(&work)}),
                vec![],
                vec![],
                None,
                usage.clone(),
            );
        }
        let paper: Paper = serde_json::from_value(work.body.clone())?;
        let key = identity(&paper);
        let docs = self
            .store
            .latest_records(&task.project_id, "canonical_document")?;
        let local = docs.iter().find(|doc| {
            let Some(blocks) = doc.body["blocks"].as_array() else {
                return false;
            };
            let head = blocks
                .iter()
                .take(18)
                .filter_map(|b| b["text"].as_str())
                .collect::<Vec<_>>()
                .join(" ");
            !title_key(&paper.title).is_empty()
                && title_key(&head).contains(&title_key(&paper.title))
        });
        let downloads = self
            .store
            .latest_records(&task.project_id, "paper_download")?;
        let download = downloads
            .iter()
            .rev()
            .find(|r| r.body["identity"] == key && r.body["state"] == "downloaded")
            .or_else(|| {
                downloads.iter().rev().find(|r| {
                    r.body["identity"] == key && r.research_revision == task.research_revision
                })
            });
        let source_ref = if let Some(doc) = local {
            ObjectRef {
                id: doc.body["source_pdf"]
                    .as_str()
                    .context("已有文档未记录原始 PDF")?
                    .into(),
                revision: 1,
            }
        } else {
            let Some(download) = download else {
                return self.store.defer_to_children(
                    &task.id,
                    &attempt.id,
                    vec![self.science_child(
                        task,
                        "paper_acquire",
                        task.stage,
                        json!({"work_ref":reference(&work)}),
                    )],
                    usage.clone(),
                );
            };
            if download.body["state"] != "downloaded" {
                return self.finish_source_reading(
                    task,
                    attempt,
                    &work,
                    "unavailable",
                    json!({"reason":download.body["reason"],"download_ref":reference(download)}),
                    vec![reference(download)],
                    usage,
                );
            }
            serde_json::from_value::<ObjectRef>(download.body["source_ref"].clone())?
        };
        let Some(doc) = docs.iter().find(|d| d.body["source_pdf"] == source_ref.id) else {
            let service = self
                .execution_settings(task, attempt)?
                .services
                .into_iter()
                .find(|s| s.kind == "mineru" && s.enabled)
                .context("读取近邻全文需要配置 MinerU")?;
            let model = service
                .options
                .get("parse_mode")
                .and_then(Value::as_str)
                .unwrap_or("compare")
                .to_owned();
            let language = task.input["language"]
                .as_str()
                .context("近邻论文语言缺失")?;
            return self.store.defer_to_children(&task.id,&attempt.id,vec![self.science_child(task,"parse_paper",task.stage,json!({"artifact_id":source_ref.id,"model":model,"language":language,"service_config":service}))],usage.clone());
        };
        let reviews = self
            .store
            .latest_records(&task.project_id, "document_review")?;
        let Some(review) = reviews
            .iter()
            .find(|r| r.body["document_ref"] == json!(reference(doc)))
        else {
            return self.store.defer_to_children(
                &task.id,
                &attempt.id,
                vec![self.science_child(
                    task,
                    "document_review",
                    task.stage,
                    json!({"document_ref":reference(doc)}),
                )],
                usage.clone(),
            );
        };
        if review.body["usable_for_extraction"] != true {
            return self.finish_source_reading(
                task,
                attempt,
                &work,
                "parse_needs_review",
                json!({"issues":review.body["issues"]}),
                vec![reference(doc), reference(review)],
                usage,
            );
        }
        let blocks: Vec<CanonicalBlock> = serde_json::from_value(doc.body["blocks"].clone())?;
        let head = blocks
            .iter()
            .take(18)
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let observed = review.body["observed_title"].as_str().unwrap_or("");
        let title_matches = !title_key(&paper.title).is_empty()
            && (title_key(observed) == title_key(&paper.title)
                || title_key(&head).contains(&title_key(&paper.title)));
        if !title_matches {
            return self.finish_source_reading(task,attempt,&work,"identity_needs_review",json!({"reason":"下载文档标题尚未与文献元数据匹配，未将其用于该论文的全文证据","expected_title":paper.title,"observed_title":observed}),vec![reference(doc),reference(review)],usage);
        }
        let done = self
            .store
            .latest_records(&task.project_id, "evidence_chunk")?;
        let mut chunks = vec![];
        let mut chunk = vec![];
        let mut size = 0;
        for block in blocks.iter().filter(|b| !b.text.trim().is_empty()) {
            let length = block.text.chars().count();
            if size + length > 16000 && !chunk.is_empty() {
                chunks.push(chunk);
                chunk = vec![];
                size = 0;
            }
            size += length;
            chunk
                .push(json!({"id":block.id,"page":block.page,"kind":block.kind,"text":block.text}));
        }
        if !chunk.is_empty() {
            chunks.push(chunk);
        }
        let mut children = vec![];
        for (index, blocks) in chunks.iter().enumerate() {
            if !done.iter().any(|r| {
                r.body["document_ref"] == json!(reference(doc))
                    && r.body["chunk_index"] == json!(index)
            }) {
                children.push(self.science_child(
                    task,
                    "evidence_extract",
                    task.stage,
                    json!({"document_ref":reference(doc),"chunk_index":index,"blocks":blocks}),
                ));
            }
        }
        if !children.is_empty() {
            return self
                .store
                .defer_to_children(&task.id, &attempt.id, children, usage.clone());
        }
        let claims = self
            .store
            .latest_records(&task.project_id, "evidence_claim")?
            .into_iter()
            .filter(|r| {
                r.body["document_ref"] == json!(reference(doc)) && r.body["quote_located"] == true
            })
            .collect::<Vec<_>>();
        if claims.is_empty() {
            return self.finish_source_reading(
                task,
                attempt,
                &work,
                "no_located_evidence",
                json!({"reason":"已解析原文，但尚无通过引文定位检查的证据"}),
                vec![reference(doc), reference(review)],
                usage,
            );
        }
        let summaries = done
            .iter()
            .filter(|r| r.body["document_ref"] == json!(reference(doc)))
            .map(|r| json!({"ref":reference(r),"summary":r.body["summary"]}))
            .collect::<Vec<_>>();
        let mut refs = vec![reference(doc), reference(review)];
        if let Some(download) = download.filter(|d| d.body["state"] == "downloaded") {
            refs.push(reference(download));
        }
        refs.extend(claims.iter().map(reference));
        self.finish_source_reading(task,attempt,&work,"ready",json!({"document_ref":reference(doc),"quality_review_ref":reference(review),"parse_issues":review.body["issues"],"scope_limitations":review.body["scope_limitations"],"identity_check":"normalized_title_match_in_parsed_front_matter","scope":"full_text","chunks_read":chunks.len(),"summaries":summaries,"evidence":claims.iter().map(compact_record).collect::<Vec<_>>()}),refs,usage)
    }

    fn finish_source_reading(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        work: &Record,
        state: &str,
        mut body: Value,
        mut refs: Vec<ObjectRef>,
        usage: &Usage,
    ) -> Result<()> {
        body["work_ref"] = json!(reference(work));
        body["state"] = json!(state);
        refs.push(reference(work));
        let reading = self.science_record(
            task,
            attempt,
            "prior_work_reading",
            &format!("{} · 全文核查", work.title),
            body.clone(),
            EvidenceKind::Literature,
            refs,
        )?;
        let mut records = vec![reading.clone()];
        if state == "ready" {
            let mut enriched = work.clone();
            enriched.revision += 1;
            enriched.research_revision = task.research_revision;
            enriched.attempt_id = Some(attempt.id.clone());
            enriched.created_at = now();
            enriched.body["evidence_scope"] = json!("full_text");
            enriched.body["full_text"] = body;
            enriched
                .source_refs
                .extend([reference(work), reference(&reading)]);
            records.push(enriched);
        }
        self.store.complete_task(
            &task.id,
            &attempt.id,
            json!({"state":state,"reading_ref":reference(&reading)}),
            records,
            vec![],
            None,
            usage.clone(),
        )
    }
}
