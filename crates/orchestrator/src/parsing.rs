use crate::Engine;
use anyhow::{Context, Result, bail};
use haopaper_domain::*;
use haopaper_literature::mineru::{CanonicalDocument, MinerUClient, ParseOptions, UploadBatch};
use haopaper_model_gateway::{Message, ModelRequest};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub(crate) struct UnknownExternalOutcome(pub String);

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

impl Engine {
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
        let requested_model = task.input["model"].as_str().context("解析模式缺失")?;
        let language = task.input["language"].as_str().context("文档语言缺失")?;
        let fresh = self.store.attempt(&attempt.id)?;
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
