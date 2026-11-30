use super::*;
use haopaper_literature::mineru::{CanonicalBlock, inspect_quality};
use serde::Deserialize;

impl Engine {
    pub(super) async fn ingestion_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let sources = self.store.source_pdfs(&task.project_id)?;
        let documents = self
            .store
            .latest_records(&task.project_id, "canonical_document")?;
        if sources.is_empty() && documents.is_empty() {
            bail!("尚未导入 PDF 或 Markdown 全文，请添加论文后继续；没有文献不是科研方向不成立的证据");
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
        for document in &selected {
            let doc_ref = serde_json::to_value(reference(document))?;
            if let Some(review) = reviews
                .iter()
                .rev()
                .find(|r| r.body["document_ref"] == doc_ref)
            {
                if review.body["usable_for_extraction"] != true {
                    bail!("论文解析仍有质量问题需要处理：{}", review.body["issues"]);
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
        let manifest=self.science_record(task,attempt,"document_set","本轮文献与解析范围",json!({"documents":selected.iter().map(reference).collect::<Vec<_>>(),"reviews":review_refs,"scope":"full_text_parsed","original_visual_review":"not_certified"}),EvidenceKind::Literature,selected.iter().map(reference).chain(review_refs).collect())?;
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
