use super::*;
use haopaper_literature::{
    hub::{
        HubDownloadOutcome, HubDownloadRequest, HubPaper, HubSearchRequest, deduplicate_hub_papers,
        hub_download_pdf, hub_search,
    },
    mineru::{CanonicalBlock, inspect_quality},
};
use serde::Deserialize;
use std::sync::Arc;

/// Deterministic fallback query builder when starting a research project with 0 papers.
pub(crate) fn extract_seed_queries(title: &str, brief: &str) -> Vec<String> {
    let mut queries = Vec::new();
    let ascii_terms = |text: &str| -> String {
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .filter(|w| w.len() >= 3)
            .take(8)
            .collect::<Vec<_>>()
            .join(" ")
    };
    let t_ascii = ascii_terms(title);
    let b_ascii = ascii_terms(brief);
    if !t_ascii.is_empty() {
        queries.push(t_ascii);
    }
    if !b_ascii.is_empty() && !queries.contains(&b_ascii) {
        queries.push(b_ascii);
    }
    if queries.is_empty() {
        let compact: String = title
            .trim()
            .chars()
            .chain(std::iter::once(' '))
            .chain(brief.trim().chars())
            .take(80)
            .collect();
        let cleaned = compact.trim().to_owned();
        if !cleaned.is_empty() {
            queries.push(cleaned);
        }
    }
    queries.truncate(2);
    queries
}

impl Engine {
    /// Cold-start seed paper acquisition for zero-paper projects:
    /// derives academic search queries from the research brief, searches OA/cross-source hubs,
    /// saves deduplicated `prior_work` seeds, downloads OA PDFs into the vault, and routes
    /// paywalled items into `literature_failure` for explicit institutional repair.
    async fn bootstrap_seed_papers(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<(usize, usize)> {
        let project = self.store.project(&task.project_id)?;
        let brief = self
            .store
            .brief_at_revision(&task.project_id, task.research_revision)
            .unwrap_or_else(|_| project.brief.clone());
        let context_rec = self.stage_one(task, "research_context").ok();

        #[derive(Deserialize)]
        struct SeedQueryPlan {
            queries: Vec<String>,
        }

        let queries = match self
            .science_json::<SeedQueryPlan>(
                task,
                attempt,
                Some("literature"),
                "为 0 文献冷启动课题生成 2 条精准英文学术检索式（适合 arXiv / OpenAlex / Crossref），用于获取首批开源种子论文。输出 {\"queries\":[字符串]}。",
                json!({
                    "title": project.title,
                    "brief": brief,
                    "research_context": context_rec.as_ref().map(|r| &r.body),
                }),
                &BTreeSet::new(),
                usage,
            )
            .await
        {
            Ok(reply) => {
                let qs: Vec<String> = reply
                    .value
                    .queries
                    .into_iter()
                    .map(|q| q.trim().to_owned())
                    .filter(|q| !q.is_empty())
                    .take(2)
                    .collect();
                if qs.is_empty() {
                    extract_seed_queries(&project.title, &brief)
                } else {
                    qs
                }
            }
            Err(_) => extract_seed_queries(&project.title, &brief),
        };

        if queries.is_empty() {
            return Ok((0, 0));
        }

        let settings = self.store.settings()?;
        let proxy = settings.proxy.url();
        let mut all_papers: Vec<HubPaper> = Vec::new();
        for q in &queries {
            // Prioritize arXiv + multi-source OA so cold-start projects get verifiable full-text PDFs
            for src in ["arxiv", "auto"] {
                let req = HubSearchRequest {
                    query: q.clone(),
                    mode: "search".into(),
                    source: src.into(),
                    year: String::new(),
                    limit: 5,
                };
                if let Ok(resp) = hub_search(&req, None, proxy.as_deref()).await {
                    let trace = self.science_record(
                        task,
                        attempt,
                        "search_trace",
                        &format!("冷启动种子检索：{q} ({src})"),
                        json!({
                            "source": resp.engine,
                            "query": q,
                            "state": "succeeded",
                            "result_count": resp.papers.len(),
                            "error": null
                        }),
                        EvidenceKind::Literature,
                        vec![],
                    )?;
                    let _ = self.store.insert_record(&trace);
                    all_papers.extend(resp.papers);
                }
            }
        }

        let deduped = deduplicate_hub_papers(all_papers);
        let mut downloaded = 0usize;
        let mut needs_repair = 0usize;

        for paper in deduped.into_iter().take(6) {
            let prior = self.science_record(
                task,
                attempt,
                "prior_work",
                &paper.title,
                json!({
                    "title": paper.title,
                    "authors": paper.authors,
                    "year": paper.year,
                    "journal": paper.journal,
                    "doi": paper.doi,
                    "arxiv_id": paper.arxiv_id,
                    "url": paper.url,
                    "pdf_url": paper.pdf_url,
                    "abstract": paper.abstract_text,
                    "source": paper.source,
                    "decision": "keep",
                    "identity_verified": paper.doi.is_some() || paper.arxiv_id.is_some(),
                    "seed_bootstrap": true
                }),
                EvidenceKind::Literature,
                vec![],
            )?;
            let prior_ref = reference(&prior);
            let _ = self.store.insert_record(&prior);

            if downloaded >= 3 {
                continue;
            }
            let save_dir = std::env::temp_dir()
                .join("haopaper-seed-bootstrap")
                .join(new_id());
            let dl_req = HubDownloadRequest {
                title: paper.title.clone(),
                authors: paper.authors.clone(),
                year: paper.year,
                doi: paper.doi.clone(),
                paper_id: Some(paper.id.clone()),
                arxiv_id: paper.arxiv_id.clone(),
                source: Some(paper.source.clone()),
                pdf_url: paper.pdf_url.clone(),
                url: Some(paper.url.clone()),
            };
            match hub_download_pdf(&dl_req, &save_dir, proxy.as_deref()).await {
                Ok(HubDownloadOutcome::Downloaded { path, .. }) => {
                    let store = Arc::clone(&self.store);
                    let pid = task.project_id.clone();
                    let imported = tokio::task::spawn_blocking(move || {
                        store.import_papers(&new_id(), &pid, &[path])
                    })
                    .await?;
                    if imported.is_ok() {
                        downloaded += 1;
                    }
                }
                Ok(HubDownloadOutcome::NeedsInstitutional {
                    landing_url,
                    las_url,
                    vendor,
                    reason,
                }) => {
                    needs_repair += 1;
                    let failure = self.science_record(
                        task,
                        attempt,
                        "literature_failure",
                        &format!("{} · 待机构获取或补传 PDF", paper.title),
                        json!({
                            "state": "needs_institutional",
                            "reason": reason,
                            "paper_ref": prior_ref,
                            "landing_url": landing_url,
                            "las_url": las_url,
                            "vendor": vendor,
                            "doi": paper.doi,
                            "title": paper.title,
                        }),
                        EvidenceKind::Literature,
                        vec![prior_ref],
                    )?;
                    let _ = self.store.insert_record(&failure);
                }
                Err(err) => {
                    needs_repair += 1;
                    let failure = self.science_record(
                        task,
                        attempt,
                        "literature_failure",
                        &format!("{} · 下载失败", paper.title),
                        json!({
                            "state": "download_failed",
                            "reason": err.to_string(),
                            "paper_ref": prior_ref,
                            "landing_url": paper.url,
                            "doi": paper.doi,
                            "title": paper.title,
                        }),
                        EvidenceKind::Literature,
                        vec![prior_ref],
                    )?;
                    let _ = self.store.insert_record(&failure);
                }
            }
        }
        Ok((downloaded, needs_repair))
    }

    pub(super) async fn ingestion_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let mut sources = self.store.source_pdfs(&task.project_id)?;
        let documents = self
            .store
            .latest_records(&task.project_id, "canonical_document")?;
        // A retried shelf download can import identical bytes twice; the same PDF
        // must not yield two documents and duplicated evidence.
        let store = self.store.clone();
        let project_id = task.project_id.clone();
        let ids = sources.iter().map(|source| source.id.clone()).collect::<Vec<_>>();
        let digests = tokio::task::spawn_blocking(move || {
            ids.into_iter()
                .map(|id| {
                    let digest = store
                        .artifact_path(&project_id, &id)
                        .ok()
                        .and_then(|path| std::fs::read(path).ok())
                        .map(|bytes| {
                            use sha2::{Digest, Sha256};
                            format!("{:x}", Sha256::digest(&bytes))
                        });
                    (id, digest)
                })
                .collect::<BTreeMap<String, Option<String>>>()
        })
        .await?;
        sources = keep_first_per_digest(sources, |source| {
            digests.get(&source.id).and_then(|digest| digest.as_deref())
        });
        if sources.is_empty() && documents.is_empty() {
            let (downloaded, needs_repair) = self
                .bootstrap_seed_papers(task, attempt, usage)
                .await
                .unwrap_or((0, 0));
            sources = self.store.source_pdfs(&task.project_id)?;
            if sources.is_empty() {
                if needs_repair > 0 {
                    bail!(
                        "已从研究简述自动发现种子文献（其中 {needs_repair} 篇需机构授权或人工补传），请在「文献工坊 → 证据修复队列」绑定替换 PDF 或直接导入本地 PDF 后继续"
                    );
                }
                if downloaded == 0 {
                    bail!(
                        "尚未导入 PDF 或 Markdown 全文，且冷启动检索未获取到开放获取 PDF；请到「文献工坊」检索/导入论文后继续（没有文献不是科研方向不成立的证据）"
                    );
                }
            }
        }
        let mut children = vec![];
        let mut selected = vec![];
        let mut seen_docs = BTreeSet::new();
        for source in sources {
            if let Some(document) = documents
                .iter()
                .rev()
                .find(|d| d.body["source_pdf"].as_str() == Some(&source.id))
            {
                if seen_docs.insert(document.id.clone()) {
                    selected.push(document.clone());
                }
            } else {
                let settings = self.store.settings()?;
                let (service, _, _) = self.resolve_oxr_service(&settings, None)?;
                children.push(self.science_child(
                    task,
                    "parse_paper",
                    Stage::PaperIngestion,
                    json!({
                        "artifact_id": source.id,
                        "model": "oxr",
                        "language": "auto",
                        "service_config": service
                    }),
                ));
            }
        }
        for document in &documents {
            if document.body["source_pdf"].is_null() && seen_docs.insert(document.id.clone()) {
                selected.push(document.clone());
            }
        }
        if !children.is_empty() {
            self.store
                .defer_to_children(&task.id, &attempt.id, children, usage.clone())?;
            return Ok(());
        }
        let reviews = self.store.stage_records_for_branch(
            &task.project_id,
            "document_review",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        let mut review_refs = vec![];
        let mut excluded_documents = vec![];
        let mut skipped_documents = BTreeSet::new();
        for document in &selected {
            if self
                .store
                .approved_pivot(&task.project_id, "skip_document", Some(&document.id))?
                .is_some()
            {
                skipped_documents.insert(document.id.clone());
                excluded_documents.push(json!({
                    "document": reference(document),
                    "title": document.title,
                    "reason": "用户已确认跳过解析质量不合格的文档"
                }));
                continue;
            }
            let doc_ref = serde_json::to_value(reference(document))?;
            if let Some(review) = reviews
                .iter()
                .rev()
                .find(|r| r.body["document_ref"] == doc_ref)
            {
                if review.body["usable_for_extraction"] != true {
                    let reason = format!(
                        "论文《{}》解析质量不合格：{}。同意则从本轮证据中排除该文档并继续；暂缓则保留该文档，待替换或补传更清晰的全文后重试。",
                        document.title,
                        review.body["issues"]
                    );
                    self.store.request_pivot(
                        &new_id(),
                        &task.project_id,
                        "skip_document",
                        Some(document.id.clone()),
                        &reason,
                    )?;
                    bail!("{reason}");
                }
                review_refs.push(reference(review));
            } else {
                children.push(self.science_child(
                    task,
                    "document_review",
                    Stage::PaperIngestion,
                    json!({"document_ref":reference(document)}),
                ));
            }
        }
        if !children.is_empty() {
            self.store
                .defer_to_children(&task.id, &attempt.id, children, usage.clone())?;
            return Ok(());
        }
        let usable = selected
            .iter()
            .filter(|d| !skipped_documents.contains(&d.id))
            .collect::<Vec<_>>();
        if usable.is_empty() {
            // An empty document set cannot produce located evidence; keep the run
            // at ingestion so newly added PDFs are parsed on the next resume.
            bail!(
                "当前没有可用于证据提取的全文文档（已解析文档均被跳过或复核未通过）；请补充 PDF 后继续"
            );
        }
        let manifest=self.science_record(task,attempt,"document_set","本轮文献与解析范围",json!({"documents":selected.iter().filter(|d|!skipped_documents.contains(&d.id)).map(reference).collect::<Vec<_>>(),"excluded_documents":excluded_documents,"reviews":review_refs,"scope":"full_text_parsed","original_visual_review":"not_certified"}),EvidenceKind::Literature,selected.iter().filter(|d|!skipped_documents.contains(&d.id)).map(reference).chain(review_refs).collect())?;
        let refs = vec![reference(&manifest)];
        self.finish_science_stage(
            task,
            attempt,
            vec![manifest],
            Stage::EvidenceMapping,
            "文档身份、解析资产和结构质量已检查，原文定位保留到逐条证据复核",
            refs,
            "program + document reviewer",
            usage,
        )
    }

    pub(super) async fn review_document(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let reference: ObjectRef = serde_json::from_value(task.input["document_ref"].clone())?;
        let document = self.store.record(&task.project_id, &reference)?;
        let markdown = document.body["markdown"]
            .as_str()
            .context("文档缺少 Markdown")?;
        let blocks: Vec<CanonicalBlock> = serde_json::from_value(document.body["blocks"].clone())?;
        let assets: Vec<Artifact> = serde_json::from_value(document.body["assets"].clone())?;
        let md = assets
            .iter()
            .find(|a| a.original_name.ends_with("full.md"))
            .or_else(|| assets.iter().find(|a| a.media_type == "text/markdown"))
            .context("文档没有可读取的 Markdown 材料")?;
        let path = self.store.artifact_path(&task.project_id, &md.id)?;
        let quality = inspect_quality(
            markdown,
            &blocks,
            &path.parent().context("文档资源目录缺失")?.to_path_buf(),
        );
        #[derive(Deserialize, Serialize)]
        struct Review {
            usable_for_extraction: bool,
            issues: Vec<String>,
            title: String,
            scope_limitations: Vec<String>,
            checks: BTreeMap<String, String>,
        }
        let reply:ScienceReply<Review>=self.science_json(task,attempt,Some("reviewer"),
            "检查文档结构是否足以进行带原文定位的证据提取。比较标题、首尾、专业词、连字/乱码、公式、表格、阅读顺序、参考文献末项。这里只能检查解析文本和结构；不能声称已逐像素核对原始 PDF。对缺页、系统乱码、公式丢失等严重问题返回 false；具体片段的不确定性列为问题和范围限制。输出 {\"usable_for_extraction\":bool,\"issues\":[字符串],\"title\":字符串,\"scope_limitations\":[字符串],\"checks\":{\"headings\":字符串,\"formulas\":字符串,\"tables\":字符串,\"reading_order\":字符串,\"references\":字符串,\"glyphs\":字符串}}。",
            json!({"document_ref":reference,"automatic_checks":quality,"headings":markdown.lines().filter(|l|l.starts_with('#')).collect::<Vec<_>>(),"equation_samples":blocks.iter().filter(|b|b.kind=="equation").take(8).map(|b|json!({"page":b.page,"text":b.text})).collect::<Vec<_>>(),"table_samples":blocks.iter().filter(|b|b.kind=="table").take(3).map(|b|json!({"page":b.page,"text":b.text})).collect::<Vec<_>>()}),&BTreeSet::new(),usage).await?;
        let usable = quality.passed_automatic_checks && reply.value.usable_for_extraction;
        let review=self.science_record(task,attempt,"document_review",&format!("{} · 解析复核",reply.value.title),json!({"document_ref":reference,"usable_for_extraction":usable,"observed_title":reply.value.title,"issues":reply.value.issues,"scope_limitations":reply.value.scope_limitations,"checks":reply.value.checks,"automatic_checks":quality,"model":reply.identity,"source_fidelity":"reviewed_parsed_text_not_visual_certification"}),EvidenceKind::Inference,vec![reference,reply.trace])?;
        self.store.complete_task(
            &task.id,
            &attempt.id,
            json!({"usable_for_extraction":usable}),
            vec![review],
            vec![],
            None,
            usage.clone(),
        )
    }

    pub(super) async fn evidence_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let set = self.stage_one(task, "document_set")?;
        let documents: Vec<ObjectRef> = serde_json::from_value(set.body["documents"].clone())?;
        let done = self.store.stage_records_for_branch(
            &task.project_id,
            "evidence_chunk",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        let mut children = vec![];
        for reference in documents {
            let document = self.store.record(&task.project_id, &reference)?;
            let blocks: Vec<CanonicalBlock> =
                serde_json::from_value(document.body["blocks"].clone())?;
            let mut chunks = vec![];
            let mut chunk = vec![];
            let mut size = 0;
            for block in blocks.into_iter().filter(|b| !b.text.trim().is_empty()) {
                if size + block.text.chars().count() > 16000 && !chunk.is_empty() {
                    chunks.push(chunk);
                    chunk = vec![];
                    size = 0;
                }
                size += block.text.chars().count();
                chunk.push(
                    json!({"id":block.id,"page":block.page,"kind":block.kind,"text":block.text}),
                );
            }
            if !chunk.is_empty() {
                chunks.push(chunk);
            }
            for (index, blocks) in chunks.into_iter().enumerate() {
                if !done.iter().any(|r| {
                    r.body["document_ref"] == json!(reference)
                        && r.body["chunk_index"] == json!(index)
                }) {
                    children.push(self.science_child(
                        task,
                        "evidence_extract",
                        Stage::EvidenceMapping,
                        json!({"document_ref":reference,"chunk_index":index,"blocks":blocks}),
                    ));
                }
            }
        }
        if !children.is_empty() {
            self.store
                .defer_to_children(&task.id, &attempt.id, children, usage.clone())?;
            return Ok(());
        }
        let claims = self
            .store
            .stage_records_for_branch(
                &task.project_id,
                "evidence_claim",
                task.research_revision,
                task.branch_id.as_deref(),
            )?
            .into_iter()
            .filter(|r| {
                r.applicability == Applicability::Current
                    && self
                        .store
                        .validate_evidence_usage(&task.project_id, &[reference(r)])
                        .is_ok()
            })
            .collect::<Vec<_>>();
        let located = claims
            .iter()
            .filter(|r| r.body["quote_located"] == true)
            .count();
        if located == 0 {
            bail!("尚无可以定位到原文的证据，不能进入领域判断");
        }
        let mut context = self.science_context(task, &["research_context"])?;
        context["evidence"] = json!(
            claims
                .iter()
                .filter(|r| r.body["quote_located"] == true)
                .map(compact_record)
                .collect::<Vec<_>>()
        );
        let reply: ScienceReply<ResearchContext> = self
            .science_json(
                task,
                attempt,
                Some("reviewer"),
                include_str!("../../../../resources/prompts/intake.txt"),
                context,
                &BTreeSet::new(),
                usage,
            )
            .await?;
        reply.value.validate(
            &self
                .store
                .brief_at_revision(&task.project_id, task.research_revision)?,
        )?;
        let mut record = self.science_record(
            task,
            attempt,
            "research_context",
            "结合论文证据的研究理解",
            reply.value,
            EvidenceKind::Inference,
            claims
                .iter()
                .map(reference)
                .chain(std::iter::once(reply.trace))
                .collect(),
        )?;
        if let Ok(previous) = self.stage_one(task, "research_context") {
            record.id = previous.id.clone();
            record.revision = previous.revision + 1;
            record.source_refs.push(reference(&previous));
        }
        let refs = vec![reference(&record), reference(&set)];
        self.finish_science_stage(
            task,
            attempt,
            vec![record],
            Stage::ResearchLandscape,
            &format!(
                "已保存 {} 条证据，其中 {} 条原句可定位；未定位材料保留待复核",
                claims.len(),
                located
            ),
            refs,
            &reply.identity,
            usage,
        )
    }

    pub(super) async fn extract_evidence(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        #[derive(Deserialize)]
        struct Drafts {
            claims: Vec<EvidenceDraft>,
            summary: String,
        }
        let doc_ref: ObjectRef = serde_json::from_value(task.input["document_ref"].clone())?;
        let doc = self.store.record(&task.project_id, &doc_ref)?;
        let blocks = task.input["blocks"]
            .as_array()
            .context("提取任务没有原文块")?;
        // A task may have been created by an older build with a 16k-character
        // batch. Split again at execution time so a provider context error
        // cannot invalidate the whole evidence task.
        let mut batches: Vec<Vec<Value>> = vec![];
        let mut current = vec![];
        let mut size = 0usize;
        for block in blocks {
            let block_size = block["text"]
                .as_str()
                .map(|s| s.chars().count())
                .unwrap_or(0);
            // Keep individual extraction requests comfortably below provider
            // context limits; the stored task still retains the full source
            // chunk and exact block/page provenance.
            if !current.is_empty() && size + block_size > 3500 {
                batches.push(std::mem::take(&mut current));
                size = 0;
            }
            size += block_size;
            current.push(block.clone());
        }
        if !current.is_empty() {
            batches.push(current);
        }
        let instruction = "从给定论文原文块提取研究问题、问题、方法、系统模型、假设、数据、实验设置、baseline、指标、结果、局限、未来工作、公式、变量、参考文献。仅提取本批确有内容的类别，不凑数量。quote 必须逐字复制某一块中的连续原句或公式，不得转述；block_id 和 page 必须来自该块。输出 {\"claims\":[{\"category\":\"research_question|problem|method|system_model|assumption|dataset|experiment|baseline|metric|result|limitation|future_work|equation|variable|reference 中的一项\",\"block_id\":字符串,\"page\":整数,\"quote\":字符串,\"statement\":中文陈述,\"confidence\":null或0到1,\"conditions\":[字符串]}],\"summary\":中文批次摘要}。避免把仅在引用中出现的论文结论当作本论文实证结果。";
        let mut drafts: Vec<(EvidenceDraft, String, ObjectRef)> = vec![];
        let mut summaries = vec![];
        let mut trace_refs = vec![];
        let mut batch_blocks = vec![];
        for batch in batches {
            let model_batch = batch.iter().map(compact_evidence_block).collect::<Vec<_>>();
            let reply: ScienceReply<Drafts> = self
                .science_json(
                    task,
                    attempt,
                    None,
                    instruction,
                    json!({"document_ref":doc_ref,"blocks":model_batch}),
                    &BTreeSet::new(),
                    usage,
                )
                .await?;
            summaries.push(reply.value.summary);
            trace_refs.push(reply.trace.clone());
            batch_blocks.push(batch.clone());
            drafts.extend(
                reply
                    .value
                    .claims
                    .into_iter()
                    .map(|draft| (draft, reply.identity.clone(), reply.trace.clone())),
            );
        }
        let existing = self.store.stage_records_for_branch(
            &task.project_id,
            "evidence_claim",
            task.research_revision,
            task.branch_id.as_deref(),
        )?;
        let doc_count = existing
            .iter()
            .filter(|r| r.body["document_ref"] == json!(&doc_ref))
            .count();
        let budget = evidence_claim_budget(existing.len(), doc_count);
        // shortcut: caps are read-then-trimmed per child, so same-document
        // chunks running concurrently can overshoot by up to one chunk. Upgrade
        // to a transactional counter if that overshoot ever matters.
        if drafts.len() > budget {
            drafts.sort_by(|a, b| {
                b.0.confidence
                    .unwrap_or(f64::NEG_INFINITY)
                    .total_cmp(&a.0.confidence.unwrap_or(f64::NEG_INFINITY))
            });
            drafts.truncate(budget);
        }
        let mut records = vec![];
        for (draft, extraction_model, trace) in drafts {
            if draft.statement.trim().is_empty() || draft.quote.trim().is_empty() {
                bail!("证据陈述或引文为空");
            }
            if draft
                .confidence
                .is_some_and(|c| !c.is_finite() || !(0.0..=1.0).contains(&c))
            {
                bail!("提取置信度超出范围");
            }
            let block = batch_blocks
                .iter()
                .flatten()
                .find(|b| b["id"] == draft.block_id && b["page"] == draft.page);
            let located = block.is_some_and(|b| {
                normalize_quote(b["text"].as_str().unwrap_or(""))
                    .contains(&normalize_quote(&draft.quote))
            });
            let data = EvidenceClaimData {
                paper_id: doc.body["source_pdf"]
                    .as_str()
                    .context("原始 PDF 标识缺失")?
                    .into(),
                document_ref: doc_ref.clone(),
                extraction: draft.clone(),
                extraction_model,
                evidence_scope: "full_text".into(),
                quote_located: located,
                review_state: if located {
                    ReviewState::Unreviewed
                } else {
                    ReviewState::NeedsEvidence
                },
                issues: if located {
                    vec![]
                } else {
                    vec!["引用未定位，须回查原文；不据此判定伪造".into()]
                },
            };
            let (judgment_prescreen, judgment_record) = self
                .prescreen_evidence_claim(task, attempt, &doc_ref, &draft, &trace, located, usage)
                .await?;
            if let Some(record) = judgment_record {
                records.push(record);
            }
            let mut data = serde_json::to_value(data)?;
            data["judgment_prescreen"] = judgment_prescreen;
            records.push(self.science_record(
                task,
                attempt,
                "evidence_claim",
                &draft.statement,
                data,
                EvidenceKind::Literature,
                vec![doc_ref.clone(), trace],
            )?);
        }
        let count = records.len();
        let located = records
            .iter()
            .filter(|r| r.body["quote_located"] == true)
            .count();
        // Keep the original claims and an explicit batch receipt even when there are no claims.
        let receipt=self.science_record(task,attempt,"evidence_chunk","原文证据提取批次",json!({"document_ref":doc_ref,"chunk_index":task.input["chunk_index"],"summary":summaries.join("\n"),"claim_count":count,"located_count":located,"claim_refs":records.iter().map(reference).collect::<Vec<_>>()}),EvidenceKind::Inference,std::iter::once(doc_ref).chain(trace_refs).collect())?;
        records.push(receipt);
        self.store.complete_task(
            &task.id,
            &attempt.id,
            json!({"claims":count,"located":located}),
            records,
            vec![],
            None,
            usage.clone(),
        )
    }

    pub(super) async fn landscape_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let context =
            self.science_context(task, &["research_context", "evidence_chunk", "prior_work"])?;
        let reply:ScienceReply<Value>=self.science_json(task,attempt,None,
            "建立领域地图。输出对象必须含 directions、theories、methods、assumptions、datasets、metrics、strong_baselines、performance_bottlenecks、theory_bottlenecks、engineering_bottlenecks、open_problems、hotspots、declining_directions、new_conditions、negative_evidence、gaps、evidence_refs。前十六项为有依据的中文字符串数组，evidence_refs 为实际对象引用数组。未覆盖的维度使用空数组并在 gaps 说明。热点与趋势尚未获联网或时序证据时必须标为待核查推断。",
            context,&BTreeSet::new(),usage).await?;
        for field in [
            "directions",
            "theories",
            "methods",
            "assumptions",
            "datasets",
            "metrics",
            "strong_baselines",
            "performance_bottlenecks",
            "theory_bottlenecks",
            "engineering_bottlenecks",
            "open_problems",
            "hotspots",
            "declining_directions",
            "new_conditions",
            "negative_evidence",
            "gaps",
        ] {
            if !reply.value[field].is_array() {
                bail!("领域地图缺少 {field} 数组");
            }
        }
        let mut refs = self.validate_model_refs(task, &reply.value)?;
        if refs.is_empty() {
            bail!("领域地图没有证据引用");
        }
        refs.push(reply.trace);
        let record = self.science_record(
            task,
            attempt,
            "research_landscape",
            "领域、方法与瓶颈地图",
            reply.value,
            EvidenceKind::Inference,
            refs,
        )?;
        let gate = vec![reference(&record)];
        self.finish_science_stage(
            task,
            attempt,
            vec![record],
            Stage::ProblemDiscovery,
            "领域地图已关联当前文献范围与证据缺口",
            gate,
            &reply.identity,
            usage,
        )
    }

    pub(super) async fn problem_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let reply:ScienceReply<ProblemMap>=self.science_json(task,attempt,None,
            "从领域瓶颈发现具体可研究的问题，遵守用户原话目标和限制。输出 {\"problems\":[{\"title\":字符串,\"importance\":字符串,\"bottleneck\":字符串,\"current_methods\":[字符串],\"evidence_refs\":[{id,revision}],\"open_questions\":[字符串],\"conditions\":[字符串]}]}。以实际证据保留问题，允许数量较少，但不能伪造支持。",
            self.science_context(task,&["research_context","research_landscape"] )?,&BTreeSet::new(),usage).await?;
        if reply.value.problems.is_empty() {
            bail!("当前材料不足以形成具体研究问题，需要补充文献或条件");
        }
        let mut refs = self.validate_model_refs(task, &reply.value)?;
        refs.push(reply.trace);
        let problems = reply.value.problems.clone();
        let record = self.science_record(
            task,
            attempt,
            "problem_map",
            "研究问题与现实瓶颈",
            reply.value,
            EvidenceKind::Inference,
            refs,
        )?;
        let gate = vec![reference(&record)];
        let mut records = vec![record.clone()];
        for (index, problem) in problems.into_iter().enumerate() {
            let mut sources = problem.evidence_refs.clone();
            sources.push(reference(&record));
            sources.sort();
            sources.dedup();
            records.push(Record {
                id: new_id(), project_id: task.project_id.clone(), run_id: Some(task.run_id.clone()),
                branch_id: task.branch_id.clone(), revision: 1, research_revision: task.research_revision,
                kind: "research_limitation".into(), title: format!("{} · 已识别瓶颈", problem.title),
                body: json!({"problem_map_ref":reference(&record),"problem_index":index,"importance":problem.importance,
                    "bottleneck":problem.bottleneck,"current_methods":problem.current_methods,"conditions":problem.conditions,
                    "open_questions":problem.open_questions,"evidence_refs":problem.evidence_refs,
                    "status":if problem.evidence_refs.is_empty() {"evidence_missing"} else {"evidence_grounded_inference"},"root_cause_status":"unverified"}),
                evidence_kind: EvidenceKind::Inference, applicability: Applicability::Current,
                source_refs:sources, attempt_id:Some(attempt.id.clone()), created_at:now(),
            });
        }
        self.finish_science_stage(
            task,
            attempt,
            records,
            Stage::IdeaGeneration,
            "具体问题已保存其重要性、瓶颈、条件与依据",
            gate,
            &reply.identity,
            usage,
        )
    }
}

fn compact_evidence_block(block: &Value) -> Value {
    let mut compact = block.clone();
    if let Some(text) = compact.get("text").and_then(Value::as_str) {
        let mut clipped = text.chars().take(1200).collect::<String>();
        if text.chars().count() > 1200 {
            clipped.push_str("…");
        }
        compact["text"] = Value::String(clipped);
    }
    compact
}

/// Keeps the first item per content digest; items without a digest are kept.
fn keep_first_per_digest<T, D: AsRef<str>>(
    items: Vec<T>,
    digest: impl Fn(&T) -> Option<D>,
) -> Vec<T> {
    let mut seen = BTreeSet::new();
    items
        .into_iter()
        .filter(|item| digest(item).is_none_or(|digest| seen.insert(digest.as_ref().to_owned())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_sources_are_ingested_once() {
        let items = vec![
            ("a", Some("x")),
            ("b", Some("y")),
            ("c", Some("x")),
            ("d", None),
        ];
        let kept = keep_first_per_digest(items, |item| item.1);
        assert_eq!(
            kept.into_iter().map(|item| item.0).collect::<Vec<_>>(),
            ["a", "b", "d"]
        );
    }
}
