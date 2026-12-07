use crate::Engine;
use anyhow::{Context, Result, bail};
use haopaper_domain::*;
use haopaper_literature::{
    mineru::{CanonicalDocument, MinerUClient, ParseOptions, UploadBatch},
    oxr::{DEFAULT_OXR_BASE_URL, OxrClient, OxrSubmissionUnknown, resolve_oxr_token},
};
use haopaper_model_gateway::{Message, ModelRequest};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(crate) struct UnknownExternalOutcome(pub String);

/// How many consecutive unreadable OXR polls end the wait and trigger the fallback
/// chain. With the client's 3 transient retries each, this bounds an outage to a
/// couple of minutes instead of blocking the paper forever.
const MAX_OXR_POLL_MISSES: u32 = 10;

#[derive(Clone, Serialize, Deserialize)]
struct ParseJob {
    batch_id: String,
    data_id: String,
    options: ParseOptions,
    upload_ref: String,
    state: String,
}

#[derive(Clone, Serialize, Deserialize)]
struct ParseReceipt {
    service: String,
    config: ServiceConfig,
    source_artifact: String,
    jobs: BTreeMap<String, ParseJob>,
    selected_model: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct OxrReceipt {
    service: String,
    config: ServiceConfig,
    source_artifact: String,
    task_id: Option<String>,
    state: String,
    /// Set once the attempt degraded away from OXR; names the parser it switched to.
    /// Recovery reads the matching artifact bundle instead of re-submitting.
    #[serde(default)]
    degraded: Option<String>,
    /// The MinerU batch the degraded attempt is waiting on, so a restart resumes
    /// the same batch rather than submitting the PDF a second time.
    #[serde(default)]
    degraded_job: Option<ParseJob>,
}

/// One parser tried for a PDF, in preference order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ParserAttempt {
    pub engine: &'static str,
    /// It produced a document at all.
    pub parsed: bool,
    /// That document passed the automatic quality gate.
    pub passed: bool,
}

/// Prefer the first clean parse; otherwise the first parser that produced anything,
/// so a weaker structured document still beats a later plain-text rescue.
pub(crate) fn select_parser(attempts: &[ParserAttempt]) -> Option<usize> {
    attempts
        .iter()
        .position(|a| a.parsed && a.passed)
        .or_else(|| attempts.iter().position(|a| a.parsed))
}

impl Engine {
    /// Resolve OXR service config and Bearer token (saved Settings credential > local_API_KEY env var).
    pub(crate) fn resolve_oxr_service(
        &self,
        settings: &Settings,
        override_base: Option<&str>,
    ) -> Result<(ServiceConfig, String, &'static str)> {
        let mut config = settings
            .services
            .iter()
            .find(|s| s.kind == "oxr" && s.enabled)
            .cloned()
            .unwrap_or_else(|| ServiceConfig {
                id: "oxr-default".into(),
                kind: "oxr".into(),
                name: "OXR 自部署解析".into(),
                base_url: DEFAULT_OXR_BASE_URL.into(),
                credential_ref: None,
                enabled: true,
                options: BTreeMap::new(),
            });
        if let Some(base) = override_base.map(str::trim).filter(|s| !s.is_empty()) {
            config.base_url = base.to_owned();
        }
        if config.base_url.trim().is_empty() {
            config.base_url = DEFAULT_OXR_BASE_URL.into();
        }
        let saved = config
            .credential_ref
            .as_deref()
            .and_then(|r| self.credentials.get(r).ok());
        let (token, source) = resolve_oxr_token(saved.as_deref()).context(
            "未找到 OXR 访问令牌：请在「设置 → 文献与解析」填写 API Key，或配置本机环境变量 local_API_KEY",
        )?;
        Ok((config, token, source))
    }

    pub(crate) async fn parse_paper(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let source_id = task.input["artifact_id"].as_str().context("PDF 标识缺失")?;
        let source = self.store.artifact(&task.project_id, source_id)?;
        if source.kind != "source_pdf" {
            bail!("此材料不是原始 PDF");
        }
        let path = self.store.artifact_path(&task.project_id, source_id)?;
        let fresh = self.store.attempt(&attempt.id)?;
        let receipt_service = fresh
            .external_id
            .as_deref()
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .and_then(|v| v["service"].as_str().map(str::to_owned));
        let input_service = task.input["service_config"]["kind"]
            .as_str()
            .map(str::to_owned);
        let use_mineru = receipt_service.as_deref() == Some("mineru")
            || (receipt_service.is_none() && input_service.as_deref() == Some("mineru"));
        if !use_mineru {
            return self
                .parse_paper_oxr(task, attempt, usage, &source, &path, fresh.external_id)
                .await;
        }
        let requested_model = task.input["model"].as_str().context("解析模式缺失")?;
        let language = task.input["language"].as_str().context("文档语言缺失")?;
        let mut receipt = if let Some(value) = fresh.external_id {
            serde_json::from_str::<ParseReceipt>(&value)?
        } else {
            ParseReceipt {
                service: "mineru".into(),
                config: serde_json::from_value(task.input["service_config"].clone())?,
                source_artifact: source_id.into(),
                jobs: BTreeMap::new(),
                selected_model: None,
            }
        };
        if receipt.source_artifact != source_id || receipt.service != "mineru" {
            bail!("解析回执与原任务身份不一致");
        }
        let bound_config = self.recovered_service(&task.project_id, &receipt.config)?;
        let client = MinerUClient::new_with_proxy(
            &bound_config,
            self.store
                .settings()
                .ok()
                .and_then(|settings| settings.proxy.url())
                .as_deref(),
        )?;
        let key = self.credentials.get(
            bound_config
                .credential_ref
                .as_deref()
                .context("MinerU 凭据未配置")?,
        )?;
        let selected = if let Some(model) = receipt.selected_model.clone() {
            model
        } else if requested_model == "compare" {
            let pipeline = self
                .parse_one(
                    task,
                    attempt,
                    &client,
                    &key,
                    &path,
                    "sample_pipeline",
                    ParseOptions {
                        model: "pipeline".into(),
                        ocr: false,
                        language: language.into(),
                        pages: Some("1-3".into()),
                    },
                    &mut receipt,
                )
                .await?;
            let vlm = self
                .parse_one(
                    task,
                    attempt,
                    &client,
                    &key,
                    &path,
                    "sample_vlm",
                    ParseOptions {
                        model: "vlm".into(),
                        ocr: true,
                        language: language.into(),
                        pages: Some("1-3".into()),
                    },
                    &mut receipt,
                )
                .await?;
            let output=self.research_call(task,attempt,Some("reviewer"),ModelRequest{
                system:"比较同一 PDF 前 1—3 页的两份精确解析。核对标题、专业术语、连字、字符遗漏、公式、表格与双栏顺序。只输出 JSON：{\"model\":\"pipeline 或 vlm\",\"reason\":\"具体比较依据\",\"issues\":[\"仍需全文或原文核对的问题\"]}。不能把一致性检查称为原文质量已经确认。样页可能没有参考文献，不因此否定解析。保留字符更忠实、公式和阅读顺序更完整的一份。".into(),
                messages:vec![Message::text("user",json!({"pipeline":sample_comparison_view(&pipeline.0),"vlm":sample_comparison_view(&vlm.0)}).to_string())],stream:true,..Default::default()
            },&BTreeSet::new(),usage).await?;
            let choice = crate::parse_json(&output.text)?;
            let model = choice["model"]
                .as_str()
                .filter(|v| ["pipeline", "vlm"].contains(v))
                .context("解析比较未给出有效模式")?
                .to_owned();
            if choice["reason"]
                .as_str()
                .is_none_or(|r| r.trim().is_empty())
            {
                bail!("解析模式选择缺少比较依据");
            }
            self.store.insert_record(&Record {
                id: new_id(),
                project_id: task.project_id.clone(),
                run_id: Some(task.run_id.clone()),
                branch_id: task.branch_id.clone(),
                revision: 1,
                research_revision: task.research_revision,
                kind: "parse_selection".into(),
                title: format!("{} · 样页比较", source.original_name),
                body: choice,
                evidence_kind: EvidenceKind::Inference,
                applicability: Applicability::Current,
                source_refs: pipeline
                    .1
                    .iter()
                    .chain(vlm.1.iter())
                    .map(|a| ObjectRef {
                        id: a.id.clone(),
                        revision: a.revision,
                    })
                    .collect(),
                attempt_id: Some(attempt.id.clone()),
                created_at: now(),
            })?;
            model
        } else {
            requested_model.to_owned()
        };
        receipt.selected_model = Some(selected.clone());
        self.store
            .set_external_receipt(&attempt.id, &serde_json::to_value(&receipt)?)?;
        let (document, artifacts) = self
            .parse_one(
                task,
                attempt,
                &client,
                &key,
                &path,
                "full",
                ParseOptions {
                    model: selected.clone(),
                    ocr: selected == "vlm",
                    language: language.into(),
                    pages: None,
                },
                &mut receipt,
            )
            .await?;
        let mut refs = vec![ObjectRef {
            id: source.id.clone(),
            revision: source.revision,
        }];
        refs.extend(artifacts.iter().map(|a| ObjectRef {
            id: a.id.clone(),
            revision: a.revision,
        }));
        let record = Record {
            id: new_id(),
            project_id: task.project_id.clone(),
            run_id: Some(task.run_id.clone()),
            branch_id: task.branch_id.clone(),
            revision: 1,
            research_revision: task.research_revision,
            kind: "canonical_document".into(),
            title: format!("{} · 解析结果", source.original_name),
            body: json!({"source_pdf":source_id,"markdown":document.markdown,"blocks":document.blocks,"quality":document.quality,"model":selected,"language":language,"review_state":"unreviewed","assets":artifacts}),
            evidence_kind: EvidenceKind::Literature,
            applicability: Applicability::Current,
            source_refs: refs,
            attempt_id: Some(attempt.id.clone()),
            created_at: now(),
        };
        self.store.complete_task(
            &task.id,
            &attempt.id,
            json!({"document_id":record.id,"review_state":"unreviewed"}),
            vec![record],
            vec![],
            None,
            usage.clone(),
        )?;
        Ok(())
    }

    async fn parse_one(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        client: &MinerUClient,
        key: &str,
        source: &std::path::Path,
        label: &str,
        options: ParseOptions,
        receipt: &mut ParseReceipt,
    ) -> Result<(CanonicalDocument, Vec<Artifact>)> {
        let kind = format!("parsed_{label}");
        let existing = self
            .store
            .artifacts_for_attempt(&attempt.id)?
            .into_iter()
            .filter(|a| a.kind == kind)
            .collect::<Vec<_>>();
        if let Some(canonical) = existing
            .iter()
            .find(|a| a.original_name == "_canonical.json")
        {
            let document = serde_json::from_reader(std::fs::File::open(
                self.store.artifact_path(&task.project_id, &canonical.id)?,
            )?)?;
            return Ok((document, existing));
        }
        if !receipt.jobs.contains_key(label) {
            if self.is_stopping() {
                return Err(UnknownExternalOutcome("解析启动前应用已退出".into()).into());
            }
            let data_id = format!("{}-{label}", attempt.id);
            // A durable intent exists before submission. Its absence of batch_id is never
            // interpreted as evidence that the request did not reach MinerU.
            self.store.set_external_receipt(&attempt.id,&json!({"service":"mineru_submission_unknown","source_artifact":receipt.source_artifact,"label":label,"data_id":data_id,"previous":receipt}))?;
            let batch = client
                .prepare_upload(
                    source
                        .file_name()
                        .and_then(|p| p.to_str())
                        .context("PDF 文件名无效")?,
                    &data_id,
                    &options,
                    key,
                )
                .await
                .map_err(|e| {
                    if e.is::<haopaper_literature::mineru::SubmissionUnknown>() {
                        anyhow::Error::new(UnknownExternalOutcome(format!(
                            "解析提交需要核对（data_id {data_id}）：{e}"
                        )))
                    } else {
                        e
                    }
                })?;
            let upload_ref = format!("mineru-upload-{}-{label}", attempt.id);
            receipt.jobs.insert(
                label.into(),
                ParseJob {
                    batch_id: batch.batch_id,
                    data_id,
                    options: options.clone(),
                    upload_ref: upload_ref.clone(),
                    state: "waiting-file".into(),
                },
            );
            self.store
                .set_external_receipt(&attempt.id, &serde_json::to_value(&receipt)?)?;
            self.credentials.set(&upload_ref, &batch.upload_url)?;
        }
        let job = receipt.jobs[label].clone();
        let result_url = loop {
            if self.is_stopping() {
                return Err(UnknownExternalOutcome(
                    "解析批次继续保留，下次启动按原标识核对".into(),
                )
                .into());
            }
            let status = match client.status(&job.batch_id, &job.data_id, key).await {
                Ok(status) => status,
                Err(error) => {
                    // A failed observation is not a terminal state and never creates another batch.
                    let _=self.updates.send(json!({"type":"service_wait","project_id":task.project_id,"message":format!("解析状态暂不可读，保留原批次：{error}")}));
                    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                    continue;
                }
            };
            if receipt.jobs[label].state != status.state {
                receipt.jobs.get_mut(label).unwrap().state = status.state.clone();
                self.store
                    .set_external_receipt(&attempt.id, &serde_json::to_value(&receipt)?)?;
            }
            match status.state.as_str() {
                "done" => break status.zip_url.context("解析已结束但结果地址缺失")?,
                "failed" => bail!(
                    "MinerU 解析失败：{}",
                    status.error.unwrap_or_else(|| "服务未提供原因".into())
                ),
                "waiting-file" => {
                    let upload_url = self
                        .credentials
                        .get(&job.upload_ref)
                        .context("原批次等待上传，但本机已无可用上传地址，需要核对该批次")?;
                    let batch = UploadBatch {
                        batch_id: job.batch_id.clone(),
                        data_id: job.data_id.clone(),
                        options: job.options.clone(),
                        upload_url,
                    };
                    if let Err(error) = client.upload(&batch, source).await {
                        let _=self.updates.send(json!({"type":"service_wait","project_id":task.project_id,"message":format!("上传回执待核对：{error}")}));
                    }
                }
                "pending" | "running" | "converting" => {}
                other => {
                    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                    return Err(UnknownExternalOutcome(format!(
                        "MinerU 返回未知状态 {other}，保留原批次"
                    ))
                    .into());
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        };
        let directory = self
            .store
            .project_directory(&task.project_id)?
            .join("runs")
            .join(&task.run_id)
            .join("parsing")
            .join(&attempt.id)
            .join(label);
        tokio::fs::create_dir_all(&directory).await?;
        let archive = directory.join("result.zip");
        if !archive.exists() {
            client.download(&result_url, &archive).await?;
        }
        let unpacked = directory.join(new_id());
        let unpack_archive = archive.clone();
        let unpack_target = unpacked.clone();
        let document = tokio::task::spawn_blocking(move || {
            haopaper_literature::mineru::unpack(&unpack_archive, &unpack_target)
        })
        .await??;
        tokio::fs::write(
            unpacked.join("_canonical.json"),
            serde_json::to_vec(&document)?,
        )
        .await?;
        tokio::fs::rename(&archive, unpacked.join("_source_archive.zip")).await?;
        let store = Arc::clone(&self.store);
        let project = task.project_id.clone();
        let run = task.run_id.clone();
        let revision = task.research_revision;
        let attempt_id = attempt.id.clone();
        let artifacts = tokio::task::spawn_blocking(move || {
            store.register_bundle(&project, &run, revision, &attempt_id, &kind, &unpacked)
        })
        .await??;
        Ok((document, artifacts))
    }

    async fn parse_paper_oxr(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
        source: &Artifact,
        path: &Path,
        existing_external_id: Option<String>,
    ) -> Result<()> {
        let settings = self.store.settings()?;
        let mut receipt = if let Some(value) = existing_external_id {
            serde_json::from_str::<OxrReceipt>(&value)?
        } else {
            let config = serde_json::from_value::<ServiceConfig>(task.input["service_config"].clone())
                .ok()
                .filter(|c| c.kind == "oxr")
                .unwrap_or_else(|| {
                    settings
                        .services
                        .iter()
                        .find(|s| s.kind == "oxr" && s.enabled)
                        .cloned()
                        .unwrap_or_else(|| ServiceConfig {
                            id: "oxr-default".into(),
                            kind: "oxr".into(),
                            name: "OXR 自部署解析".into(),
                            base_url: DEFAULT_OXR_BASE_URL.into(),
                            credential_ref: None,
                            enabled: true,
                            options: BTreeMap::new(),
                        })
                });
            OxrReceipt {
                service: "oxr".into(),
                config,
                source_artifact: source.id.clone(),
                task_id: None,
                state: "submitting".into(),
                degraded: None,
                degraded_job: None,
            }
        };
        if receipt.source_artifact != source.id || receipt.service != "oxr" {
            bail!("OXR 解析回执与原任务身份不一致");
        }
        let saved = receipt
            .config
            .credential_ref
            .as_deref()
            .and_then(|r| self.credentials.get(r).ok())
            .or_else(|| {
                settings
                    .services
                    .iter()
                    .find(|s| s.kind == "oxr" && s.enabled)
                    .and_then(|s| s.credential_ref.as_deref())
                    .and_then(|r| self.credentials.get(r).ok())
            });
        let (token, _) = resolve_oxr_token(saved.as_deref()).context(
            "未找到 OXR 访问令牌：请在「设置 → 文献与解析」填写 API Key，或配置本机环境变量 local_API_KEY",
        )?;
        let client =
            OxrClient::new_with_proxy(&receipt.config.base_url, settings.proxy.url().as_deref())?;

        // A degraded attempt resumes the parser it already chose; a fresh one asks OXR
        // first. A failure or a quality-gate miss then walks the fallback chain in
        // preference order, so a paper is never skipped outright:
        //   OXR → configured MinerU service → local pdftotext text layer.
        // Plain text runs only when nothing structured exists at all, because a
        // flagged but structured document still beats an unformatted text dump.
        let mut notes: Vec<String> = vec![];
        let mut attempts: Vec<ParserAttempt> = vec![];
        let mut produced: Vec<Option<(CanonicalDocument, Vec<Artifact>)>> = vec![];
        let push = |engine: &'static str,
                        parsed: bool,
                        passed: bool,
                        document: Option<(CanonicalDocument, Vec<Artifact>)>,
                        attempts: &mut Vec<ParserAttempt>,
                        produced: &mut Vec<Option<(CanonicalDocument, Vec<Artifact>)>>| {
            attempts.push(ParserAttempt { engine, parsed, passed });
            produced.push(document);
        };
        let resumed_engine = match receipt.degraded.as_deref() {
            Some(parser) if parser.starts_with("mineru") => "mineru",
            Some(parser) if parser.starts_with("pdftotext") => "pdftotext",
            _ => "oxr",
        };
        if let Some(resumed) = self.resumed_document(task, attempt, &receipt).await? {
            let passed = resumed.0.quality.passed_automatic_checks;
            push(
                resumed_engine,
                true,
                passed,
                Some(resumed),
                &mut attempts,
                &mut produced,
            );
        } else if receipt.degraded.is_none() {
            match self
                .oxr_document(task, attempt, source, path, &mut receipt, &client, &token)
                .await
            {
                Err(error) if error.is::<UnknownExternalOutcome>() => return Err(error),
                Err(error) => {
                    notes.push(format!("OXR 解析失败：{error}"));
                    push("oxr", false, false, None, &mut attempts, &mut produced);
                }
                Ok(result) => {
                    let passed = result.0.quality.passed_automatic_checks;
                    if !passed {
                        notes.push(format!("OXR 未通过质量检查：{}", result.0.quality.issues.join("；")));
                    }
                    push("oxr", true, passed, Some(result), &mut attempts, &mut produced);
                }
            }
        }
        // Later parsers are consulted only while nothing clean exists yet.
        if !attempts.iter().any(|a| a.parsed && a.passed) {
            match self
                .mineru_document(task, attempt, source, path, &mut receipt)
                .await
            {
                Err(error) if error.is::<UnknownExternalOutcome>() => return Err(error),
                Err(error) => notes.push(format!("MinerU 降级失败：{error}")),
                Ok(Some(result)) => {
                    let passed = result.0.quality.passed_automatic_checks;
                    notes.push(format!(
                        "已降级使用 {} 解析",
                        Self::parser_label("mineru", &result.0.quality)
                    ));
                    push("mineru", true, passed, Some(result), &mut attempts, &mut produced);
                }
                Ok(None) => notes.push("未配置可用的 MinerU 服务".into()),
            }
        }
        if !attempts.iter().any(|a| a.parsed) {
            match self.pdftotext_document(task, attempt, path).await {
                Ok(Some(result)) => {
                    notes.push("已使用本机 pdftotext 文本层（质量较低，公式与版面可能丢失）".into());
                    push("pdftotext", true, false, Some(result), &mut attempts, &mut produced);
                }
                Ok(None) => notes.push("本机没有 pdftotext 或该 PDF 没有文本层".into()),
                Err(error) => notes.push(format!("本机文本抽取失败：{error}")),
            }
        }
        let index = select_parser(&attempts).ok_or_else(|| {
            anyhow::anyhow!(
                "OXR 与降级解析均未产出结果：{}",
                if notes.is_empty() { "无原因记录".into() } else { notes.join("；") }
            )
        })?;
        let engine = attempts[index].engine;
        if receipt.degraded.as_deref() != Some(engine) {
            receipt.degraded = Some(engine.to_owned());
            self.store
                .set_external_receipt(&attempt.id, &serde_json::to_value(&receipt)?)?;
        }
        let (document, artifacts) = produced[index]
            .take()
            .expect("select_parser only chooses a parser that produced a document");
        let parser = Self::parser_label(engine, &document.quality);

        let mut refs = vec![ObjectRef {
            id: source.id.clone(),
            revision: source.revision,
        }];
        refs.extend(artifacts.iter().map(|a| ObjectRef {
            id: a.id.clone(),
            revision: a.revision,
        }));
        let record = Record {
            id: new_id(),
            project_id: task.project_id.clone(),
            run_id: Some(task.run_id.clone()),
            branch_id: task.branch_id.clone(),
            revision: 1,
            research_revision: task.research_revision,
            kind: "canonical_document".into(),
            title: format!("{} · {parser} 解析结果", source.original_name),
            body: json!({
                "source_pdf": source.id,
                "markdown": document.markdown,
                "blocks": document.blocks,
                "quality": document.quality,
                "model": parser,
                "parser": parser,
                "fallback_notes": notes,
                "language": "auto",
                "oxr_task_id": receipt.task_id,
                "review_state": "unreviewed",
                "assets": artifacts
            }),
            evidence_kind: EvidenceKind::Literature,
            applicability: Applicability::Current,
            source_refs: refs,
            attempt_id: Some(attempt.id.clone()),
            created_at: now(),
        };
        let doc_id = record.id.clone();
        self.store.complete_task(
            &task.id,
            &attempt.id,
            json!({"document_id": doc_id, "engine": parser, "review_state": "unreviewed"}),
            vec![record],
            vec![],
            None,
            usage.clone(),
        )?;
        // Automatically propose multiple research directions with novelty & difficulty assessment
        // once parsing completes (deduplicated per project; skipped silently if no LLM is configured).
        if task.input.get("auto_propose_directions").and_then(Value::as_bool) != Some(false) {
            if let Ok(current_settings) = self.store.settings() {
                if !current_settings.providers.is_empty() {
                    if let Err(err) = self.store.enqueue_manual_task(
                        &new_id(),
                        &task.project_id,
                        "propose_directions",
                        json!({
                            "trigger": "after_oxr_parse",
                            "triggered_by_document": doc_id,
                            "count": 4,
                        }),
                    ) {
                        tracing::warn!("OXR 解析后自动排队研究方向评估失败：{err}");
                    }
                }
            }
        }
        Ok(())
    }

    /// Which parser produced a document. A result that misses the automatic quality
    /// gate keeps its text but is labelled lower, so review knows to check the source.
    fn parser_label(engine: &str, quality: &haopaper_literature::mineru::ParseQuality) -> String {
        if quality.passed_automatic_checks {
            engine.into()
        } else {
            format!("{engine}_unverified")
        }
    }

    /// A document already registered under this attempt for `kind`, i.e. the parser
    /// this attempt degraded to before an exit. Never re-submits an existing bundle.
    fn stored_document(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        kind: &str,
    ) -> Result<Option<(CanonicalDocument, Vec<Artifact>)>> {
        let artifacts = self
            .store
            .artifacts_for_attempt(&attempt.id)?
            .into_iter()
            .filter(|a| a.kind == kind)
            .collect::<Vec<_>>();
        let Some(canonical) = artifacts
            .iter()
            .find(|a| a.original_name == "_canonical.json")
        else {
            return Ok(None);
        };
        let document: CanonicalDocument = serde_json::from_reader(std::fs::File::open(
            self.store.artifact_path(&task.project_id, &canonical.id)?,
        )?)?;
        Ok(Some((document, artifacts)))
    }

    /// Resume whatever this attempt already produced: the degraded parser's bundle if
    /// one was chosen, otherwise an already-materialized OXR document.
    async fn resumed_document(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        receipt: &OxrReceipt,
    ) -> Result<Option<(CanonicalDocument, Vec<Artifact>)>> {
        match receipt.degraded.as_deref() {
            Some(parser) if parser.starts_with("mineru") => {
                self.stored_document(task, attempt, "parsed_fallback_mineru")
            }
            Some(parser) if parser.starts_with("pdftotext") => {
                self.stored_document(task, attempt, "parsed_pdftotext")
            }
            Some(_) => Ok(None),
            None => self.stored_document(task, attempt, "parsed_oxr"),
        }
    }

    /// Ask OXR once (submit + poll + materialize). Transient HTTP failures are retried
    /// inside the client; a result is always quality-labelled, never dropped.
    async fn oxr_document(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        source: &Artifact,
        path: &Path,
        receipt: &mut OxrReceipt,
        client: &OxrClient,
        token: &str,
    ) -> Result<(CanonicalDocument, Vec<Artifact>)> {
        // Consecutive unreadable polls before the wait ends; each poll retries
        // transient failures inside the client, so this bounds the whole outage.
        let mut misses = 0u32;
        let oxr_task_id = if let Some(id) = receipt.task_id.clone() {
            id
        } else {
            if self.is_stopping() {
                return Err(UnknownExternalOutcome("OXR 解析启动前应用已退出".into()).into());
            }
            // Record durable intent before POSTing so interrupted submission is never blindly duplicated.
            self.store.set_external_receipt(
                &attempt.id,
                &json!({
                    "service": "oxr_submission_unknown",
                    "source_artifact": receipt.source_artifact,
                    "previous": receipt,
                }),
            )?;
            let task_id = client.submit_pdf(path, token).await.map_err(|e| {
                if e.is::<OxrSubmissionUnknown>() {
                    anyhow::Error::new(UnknownExternalOutcome(e.to_string()))
                } else {
                    e
                }
            })?;
            receipt.task_id = Some(task_id.clone());
            receipt.state = "queuing".into();
            self.store
                .set_external_receipt(&attempt.id, &serde_json::to_value(&receipt)?)?;
            task_id
        };
        let result_payload = loop {
            if self.is_stopping() {
                return Err(UnknownExternalOutcome(format!(
                    "OXR 解析任务（task_id={oxr_task_id}）继续保留，下次启动按原标识继续查询"
                ))
                .into());
            }
            let poll = match client.poll_task(&oxr_task_id, token).await {
                Ok(poll) => poll,
                Err(error) => {
                    // Each poll already retried transient failures; a sustained outage
                    // must end the wait so the fallback chain can run at all.
                    misses += 1;
                    if misses > MAX_OXR_POLL_MISSES {
                        bail!("OXR 连续 {misses} 次无法读取任务状态：{error}");
                    }
                    let _ = self.updates.send(json!({
                        "type": "service_wait",
                        "project_id": task.project_id,
                        "message": format!("OXR 解析状态暂不可读，保留原 task_id：{error}")
                    }));
                    tokio::time::sleep(std::time::Duration::from_secs(6)).await;
                    continue;
                }
            };
            misses = 0;
            if receipt.state != poll.status {
                receipt.state = poll.status.clone();
                self.store
                    .set_external_receipt(&attempt.id, &serde_json::to_value(&receipt)?)?;
            }
            match poll.status.as_str() {
                "success" => {
                    let result = poll.result.context("OXR 解析已完成但缺少 result 字段")?;
                    break json!({
                        "task_id": oxr_task_id,
                        "file_name": source.original_name,
                        "metadata": poll.metadata,
                        "result": result,
                    });
                }
                "failed" => bail!(
                    "OXR 解析失败：{}",
                    poll.error.unwrap_or_else(|| "服务未提供失败原因".into())
                ),
                "queuing" | "processing" => {}
                other => {
                    return Err(UnknownExternalOutcome(format!(
                        "OXR 返回未知任务状态 {other}，保留原 task_id={oxr_task_id}"
                    ))
                    .into());
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        };
        let directory = self.parse_directory(task, attempt, "oxr").await?;
        let unpacked = directory.join(new_id());
        let unpack_target = unpacked.clone();
        let document = tokio::task::spawn_blocking(move || {
            haopaper_literature::oxr::materialize_oxr_result(&result_payload, &unpack_target)
        })
        .await??;
        tokio::fs::write(
            unpacked.join("_canonical.json"),
            serde_json::to_vec(&document)?,
        )
        .await?;
        let artifacts = self
            .register_bundle(task, attempt, "parsed_oxr", &unpacked)
            .await?;
        Ok((document, artifacts))
    }

    async fn parse_directory(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        label: &str,
    ) -> Result<std::path::PathBuf> {
        let directory = self
            .store
            .project_directory(&task.project_id)?
            .join("runs")
            .join(&task.run_id)
            .join("parsing")
            .join(&attempt.id)
            .join(label);
        tokio::fs::create_dir_all(&directory).await?;
        Ok(directory)
    }

    async fn register_bundle(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        kind: &str,
        unpacked: &Path,
    ) -> Result<Vec<Artifact>> {
        let store = Arc::clone(&self.store);
        let project = task.project_id.clone();
        let run = task.run_id.clone();
        let revision = task.research_revision;
        let attempt_id = attempt.id.clone();
        let kind = kind.to_owned();
        let unpacked = unpacked.to_path_buf();
        Ok(tokio::task::spawn_blocking(move || {
            store.register_bundle(&project, &run, revision, &attempt_id, &kind, &unpacked)
        })
        .await??)
    }

    /// MinerU as a configured service (base URL + credential). Returns `Ok(None)`
    /// when no MinerU service is enabled, so the caller can try the next fallback.
    async fn mineru_document(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        source: &Artifact,
        path: &Path,
        receipt: &mut OxrReceipt,
    ) -> Result<Option<(CanonicalDocument, Vec<Artifact>)>> {
        let settings = self.store.settings()?;
        let Some(config) = settings
            .services
            .iter()
            .find(|s| s.kind == "mineru" && s.enabled)
            .cloned()
        else {
            return Ok(None);
        };
        let key = config
            .credential_ref
            .as_deref()
            .and_then(|r| self.credentials.get(r).ok())
            .or_else(|| {
                settings
                    .services
                    .iter()
                    .find(|s| s.kind == "mineru" && s.enabled)
                    .and_then(|s| s.credential_ref.as_deref())
                    .and_then(|r| self.credentials.get(r).ok())
            });
        let Some(key) = key.filter(|k| !k.trim().is_empty()) else {
            bail!("MinerU 服务已启用但缺少 API 令牌，无法作为降级解析器");
        };
        let client = MinerUClient::new_with_proxy(&config, settings.proxy.url().as_deref())?;
        // The degraded batch is resumed, never duplicated: the stored batch/data_id is
        // polled again after a restart, so an exit mid-parse costs no second submission.
        let options = ParseOptions {
            model: "pipeline".into(),
            ocr: false,
            language: Self::mineru_language(task),
            pages: None,
        };
        let job = match receipt.degraded_job.clone() {
            Some(job) => job,
            None => {
                if self.is_stopping() {
                    return Err(UnknownExternalOutcome("降级解析启动前应用已退出".into()).into());
                }
                let data_id = format!("{}-fallback", attempt.id);
                let batch = client
                    .prepare_upload(
                        &source.original_name,
                        &data_id,
                        &options,
                        &key,
                    )
                    .await
                    .map_err(|e| {
                        if e.is::<haopaper_literature::mineru::SubmissionUnknown>() {
                            anyhow::Error::new(UnknownExternalOutcome(format!(
                                "降级解析提交需要核对（data_id {data_id}）：{e}"
                            )))
                        } else {
                            e
                        }
                    })?;
                let upload_ref = format!("mineru-upload-{}-fallback", attempt.id);
                let job = ParseJob {
                    batch_id: batch.batch_id,
                    data_id,
                    options,
                    upload_ref: upload_ref.clone(),
                    state: "waiting-file".into(),
                };
                receipt.degraded_job = Some(job.clone());
                self.store
                    .set_external_receipt(&attempt.id, &serde_json::to_value(receipt)?)?;
                self.credentials.set(&upload_ref, &batch.upload_url)?;
                job
            }
        };
        let result_url = loop {
            if self.is_stopping() {
                return Err(UnknownExternalOutcome(
                    "降级解析批次继续保留，下次启动按原标识核对".into(),
                )
                .into());
            }
            let status = match client.status(&job.batch_id, &job.data_id, &key).await {
                Ok(status) => status,
                Err(error) => {
                    let _ = self.updates.send(json!({
                        "type": "service_wait",
                        "project_id": task.project_id,
                        "message": format!("降级解析状态暂不可读，保留原批次：{error}")
                    }));
                    tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                    continue;
                }
            };
            match status.state.as_str() {
                "done" => break status.zip_url.context("解析已结束但结果地址缺失")?,
                "failed" => bail!(
                    "MinerU 降级解析失败：{}",
                    status.error.unwrap_or_else(|| "服务未提供原因".into())
                ),
                "waiting-file" => {
                    let upload_url = self
                        .credentials
                        .get(&job.upload_ref)
                        .context("原批次等待上传，但本机已无可用上传地址，需要核对该批次")?;
                    let batch = UploadBatch {
                        batch_id: job.batch_id.clone(),
                        data_id: job.data_id.clone(),
                        options: job.options.clone(),
                        upload_url,
                    };
                    client.upload(&batch, path).await?;
                }
                "pending" | "running" | "converting" => {}
                other => {
                    return Err(UnknownExternalOutcome(format!(
                        "MinerU 返回未知状态 {other}，保留原批次"
                    ))
                    .into());
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        };
        let directory = self.parse_directory(task, attempt, "fallback_mineru").await?;
        let archive = directory.join("result.zip");
        if !archive.exists() {
            client.download(&result_url, &archive).await?;
        }
        let unpacked = directory.join(new_id());
        let unpack_archive = archive.clone();
        let unpack_target = unpacked.clone();
        let document = tokio::task::spawn_blocking(move || {
            haopaper_literature::mineru::unpack(&unpack_archive, &unpack_target)
        })
        .await??;
        tokio::fs::write(
            unpacked.join("_canonical.json"),
            serde_json::to_vec(&document)?,
        )
        .await?;
        tokio::fs::rename(&archive, unpacked.join("_source_archive.zip")).await?;
        let artifacts = self
            .register_bundle(task, attempt, "parsed_fallback_mineru", &unpacked)
            .await?;
        Ok(Some((document, artifacts)))
    }

    /// MinerU needs an explicit document language; "auto" is only meaningful for OXR.
    fn mineru_language(task: &ResearchTask) -> String {
        match task.input["language"].as_str().map(str::trim) {
            Some(value) if !value.is_empty() && value != "auto" => value.to_owned(),
            _ => "en".into(),
        }
    }

    /// Last resort: the PDF's own text layer via pdftotext. No layout, no formulas,
    /// so the result is always marked lower quality than a real parser.
    async fn pdftotext_document(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        path: &Path,
    ) -> Result<Option<(CanonicalDocument, Vec<Artifact>)>> {
        let Some(exe) = haopaper_literature::pdf::pdftotext_executable() else {
            return Ok(None);
        };
        let directory = self.parse_directory(task, attempt, "pdftotext").await?;
        let unpacked = directory.join(new_id());
        tokio::fs::create_dir_all(&unpacked).await?;
        let text = unpacked.join("full.txt");
        let source = path.to_path_buf();
        let extracted = tokio::task::spawn_blocking(move || {
            haopaper_literature::pdf::extract_text_layer(&exe, &source, &text)
        })
        .await??;
        let Some(extracted) = extracted else {
            return Ok(None);
        };
        let document =
            haopaper_literature::pdf::plain_text_document(&extracted, &unpacked)?;
        tokio::fs::write(
            unpacked.join("_canonical.json"),
            serde_json::to_vec(&document)?,
        )
        .await?;
        let artifacts = self
            .register_bundle(task, attempt, "parsed_pdftotext", &unpacked)
            .await?;
        Ok(Some((document, artifacts)))
    }
}

/// Keep sample comparison requests within provider context limits. The raw MinerU
/// block payload contains coordinates and duplicated layout metadata that is useful
/// for the stored document but not for deciding which parser is more faithful.
fn sample_comparison_view(document: &CanonicalDocument) -> Value {
    let blocks = document
        .blocks
        .iter()
        .filter(|block| block.page <= 3)
        .map(|block| {
            json!({
                "id": block.id,
                "page": block.page,
                "kind": block.kind,
                "text": truncate_chars(&block.text, 1800),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "blocks": blocks,
        "quality": {
            "headings": document.quality.headings,
            "formulas": document.quality.formulas,
            "tables": document.quality.tables,
            "issues": document.quality.issues,
            "first_excerpt": truncate_chars(&document.quality.first_excerpt, 1800),
        },
        "markdown_excerpt": truncate_chars(&document.markdown, 6000),
    })
}

fn truncate_chars(text: &str, limit: usize) -> String {
    let mut value = text.chars().take(limit).collect::<String>();
    if text.chars().count() > limit {
        value.push_str("…");
    }
    value
}

fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|v| v.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

fn collect_markdown_recursive(dir: &Path, out: &mut BTreeSet<std::path::PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if path
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.starts_with('.'))
            {
                continue;
            }
            collect_markdown_recursive(&path, out)?;
        } else if meta.is_file() && is_markdown_path(&path) {
            out.insert(std::fs::canonicalize(&path)?);
        }
    }
    Ok(())
}

/// Import one or more existing local Markdown paper files (or a folder of `.md` files with
/// relative `assets/` images) directly as `canonical_document` records, automatically linking
/// matching-stem PDFs in the project or explicitly binding `source_pdf_id`.
pub(crate) fn import_markdown_files(
    store: &haopaper_storage::Store,
    project_id: &str,
    paths: &[String],
    source_pdf_id: Option<&str>,
) -> Result<Value> {
    let project = store.project(project_id)?;
    let pdfs = store.source_pdfs(project_id)?;
    let explicit_pdf = if let Some(pdf_id) = source_pdf_id.map(str::trim).filter(|s| !s.is_empty())
    {
        let found = pdfs
            .iter()
            .find(|a| a.id == pdf_id)
            .cloned()
            .context("待关联的 PDF 不属于当前项目")?;
        Some(found)
    } else {
        None
    };

    let mut files = BTreeSet::new();
    for raw in paths {
        let meta = std::fs::symlink_metadata(raw)
            .with_context(|| format!("无法读取选择的 Markdown 路径：{raw}"))?;
        if meta.file_type().is_symlink() {
            bail!("不允许导入符号链接：{raw}");
        }
        let canonical = std::fs::canonicalize(raw)?;
        if canonical.is_dir() {
            collect_markdown_recursive(&canonical, &mut files)?;
        } else if is_markdown_path(&canonical) {
            files.insert(canonical);
        } else {
            bail!("Markdown 导入仅接受 .md/.markdown 文件或包含它们的目录");
        }
    }
    if files.is_empty() {
        bail!("所选位置没有 Markdown (.md) 文件");
    }
    if explicit_pdf.is_some() && files.len() != 1 {
        bail!("关联到单个 PDF 时，请只选择 1 个 Markdown 文件");
    }

    let pdf_by_stem: BTreeMap<String, &Artifact> = pdfs
        .iter()
        .filter_map(|pdf| {
            Path::new(&pdf.original_name)
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|stem| (stem.to_ascii_lowercase(), pdf))
        })
        .collect();

    let staging_root = store.project_directory(project_id)?.join("staging");
    std::fs::create_dir_all(&staging_root)?;

    let mut summary = Vec::new();
    let mut linked_pdfs = 0usize;
    for md_path in files {
        let original_name = md_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("paper.md")
            .to_owned();
        let stem = md_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let linked = explicit_pdf
            .as_ref()
            .or_else(|| pdf_by_stem.get(&stem).copied());

        let staged = staging_root.join(format!("md-{}", new_id()));
        let (title, document) =
            haopaper_literature::oxr::stage_local_markdown(&md_path, &staged)?;
        std::fs::write(
            staged.join("_canonical.json"),
            serde_json::to_vec(&document)?,
        )?;
        let artifacts = store.register_bundle_optional(
            project_id,
            &project.active_run_id,
            project.revision,
            None,
            "canonical_markdown",
            &staged,
        )?;

        let mut refs = Vec::new();
        if let Some(pdf) = linked {
            linked_pdfs += 1;
            refs.push(ObjectRef {
                id: pdf.id.clone(),
                revision: pdf.revision,
            });
        }
        refs.extend(artifacts.iter().map(|a| ObjectRef {
            id: a.id.clone(),
            revision: a.revision,
        }));

        let record = Record {
            id: new_id(),
            project_id: project_id.to_owned(),
            run_id: Some(project.active_run_id.clone()),
            branch_id: None,
            revision: 1,
            research_revision: project.revision,
            kind: "canonical_document".into(),
            title: format!("{title} · Markdown 全文"),
            body: json!({
                "source_pdf": linked.map(|p| p.id.as_str()),
                "original_markdown_name": original_name,
                "markdown": document.markdown,
                "blocks": document.blocks,
                "quality": document.quality,
                "model": "local_markdown",
                "language": "auto",
                "review_state": "user_imported",
                "assets": artifacts
            }),
            evidence_kind: EvidenceKind::Literature,
            applicability: Applicability::Current,
            source_refs: refs,
            attempt_id: None,
            created_at: now(),
        };
        store.insert_record(&record)?;
        summary.push(json!({
            "id": record.id,
            "title": record.title,
            "source_pdf": linked.map(|p| p.id.as_str()),
            "original_markdown_name": original_name,
            "headings": document.quality.headings,
            "formulas": document.quality.formulas,
            "tables": document.quality.tables,
            "passed_checks": document.quality.passed_automatic_checks,
            "issues": document.quality.issues,
        }));
    }

    Ok(json!({
        "count": summary.len(),
        "linked_pdfs": linked_pdfs,
        "documents": summary,
    }))
}

#[cfg(test)]
mod parser_preference_tests {
    use super::{ParserAttempt, select_parser};

    fn attempt(engine: &'static str, parsed: bool, passed: bool) -> ParserAttempt {
        ParserAttempt { engine, parsed, passed }
    }

    #[test]
    fn a_clean_oxr_parse_wins_and_stops_the_chain() {
        let attempts = [attempt("oxr", true, true), attempt("mineru", true, true)];
        assert_eq!(select_parser(&attempts), Some(0));
    }

    #[test]
    fn a_quality_gate_miss_degrades_to_the_configured_service() {
        // OXR answered but its result failed the gate: MinerU takes over.
        let attempts = [attempt("oxr", true, false), attempt("mineru", true, true)];
        assert_eq!(select_parser(&attempts), Some(1));
    }

    #[test]
    fn a_service_failure_also_degrades() {
        let attempts = [attempt("oxr", false, false), attempt("mineru", true, true)];
        assert_eq!(select_parser(&attempts), Some(1));
    }

    #[test]
    fn plain_text_is_the_last_resort_and_never_beats_a_structured_document() {
        // Nothing structured: text layer still yields a document, not a skipped paper.
        let attempts = [
            attempt("oxr", false, false),
            attempt("mineru", false, false),
            attempt("pdftotext", true, false),
        ];
        assert_eq!(select_parser(&attempts), Some(2));
        // With a flagged OXR document present, text loses: structure beats volume.
        let attempts = [attempt("oxr", true, false), attempt("pdftotext", true, false)];
        assert_eq!(select_parser(&attempts), Some(0));
    }

    #[test]
    fn no_parser_at_all_reports_a_failure_instead_of_a_silent_skip() {
        let attempts = [attempt("oxr", false, false), attempt("mineru", false, false)];
        assert_eq!(select_parser(&attempts), None);
    }
}
