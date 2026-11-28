use super::*;
use haopaper_judgment::{
    StructuredJudgmentService, choice_question, score_question, validate_choice, validate_score,
};

const LITERATURE_QUESTION_VERSION: &str = "literature_relevance_score_v1";
const EVIDENCE_QUESTION_VERSION: &str = "evidence_relation_choice_v1";

fn judgment_endpoint(provider: &JudgmentProvider) -> Result<String> {
    let endpoint = provider
        .endpoint
        .as_deref()
        .unwrap_or(provider.protocol.endpoint());
    if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
        Ok(haopaper_domain::request_url(endpoint, "")?)
    } else {
        Ok(haopaper_domain::request_url(&provider.base_url, endpoint)?)
    }
}

impl Engine {
    pub(super) fn judgment_secrets(
        &self,
        provider: &JudgmentProvider,
    ) -> Result<(Option<String>, BTreeMap<String, String>)> {
        let credential = match provider.credential_ref.as_deref() {
            Some(reference) => Some(self.credentials.get(reference)?),
            None if provider.protocol == JudgmentProtocol::LayaPredict => {
                std::env::var("local_API_KEY")
                    .ok()
                    .filter(|credential| !credential.trim().is_empty())
            }
            None => None,
        };
        let mut headers = BTreeMap::new();
        for (name, reference) in &provider.secret_headers {
            headers.insert(name.clone(), self.credentials.get(reference)?);
        }
        Ok((credential, headers))
    }

    fn judgment_record(
        &self,
        project_id: &str,
        run_id: Option<&str>,
        research_revision: u32,
        task_id: Option<&str>,
        attempt_id: Option<&str>,
        title: &str,
        source_refs: Vec<ObjectRef>,
        mut body: Value,
    ) -> Result<Record> {
        if let Some(task_id) = task_id
            && let Some(object) = body.as_object_mut()
        {
            object.insert("task_id".into(), json!(task_id));
        }
        self.store.validate_refs(project_id, &source_refs)?;
        Ok(Record {
            id: new_id(),
            project_id: project_id.into(),
            run_id: run_id.map(str::to_owned),
            branch_id: None,
            revision: 1,
            research_revision,
            kind: "structured_judgment".into(),
            title: title.into(),
            body,
            evidence_kind: EvidenceKind::Inference,
            applicability: Applicability::Current,
            source_refs,
            attempt_id: attempt_id.map(str::to_owned),
            created_at: now(),
        })
    }

    pub(super) async fn rank_literature(
        &self,
        project_id: &str,
        references: Vec<ObjectRef>,
    ) -> Result<Value> {
        if references.is_empty() || references.len() > 20 {
            bail!("请选择 1 到 20 篇当前页文献进行排序");
        }
        let settings = self.store.settings()?;
        let provider = settings
            .judgment_providers
            .iter()
            .find(|provider| provider.enabled && provider.literature_ranking)
            .cloned()
            .context("没有启用文献排序的结构化判断服务")?;
        let project = self.store.project(project_id)?;
        let run = self.store.run(&project.active_run_id)?;
        let brief = self
            .store
            .brief_at_revision(project_id, run.research_revision)?;
        let papers = references
            .iter()
            .map(|reference| {
                let record = self.store.record(project_id, reference)?;
                if record.kind != "prior_work" {
                    bail!("文献排序只能选择联网检索的文献记录");
                }
                let paper: haopaper_literature::search::Paper =
                    serde_json::from_value(record.body.clone())?;
                Ok((record, paper))
            })
            .collect::<Result<Vec<_>>>()?;
        let levels = [
            "0: unrelated to the research question or conditions",
            "1: adjacent topic, with no useful method or evidence match",
            "2: relevant background or partially matching method/conditions",
            "3: closely related method, assumptions, or evaluation conditions",
            "4: directly comparable evidence, including support or counterevidence",
        ];
        let mut candidates = Vec::with_capacity(papers.len());
        let mut questions = BTreeMap::new();
        for (index, (record, paper)) in papers.iter().enumerate() {
            let mut abstract_text = paper.abstract_text.clone().unwrap_or_default();
            if abstract_text.chars().count() > 1200 {
                abstract_text = abstract_text.chars().take(1200).collect();
            }
            let question_id = format!("candidate_{index}");
            candidates.push(json!({
                "question_id":question_id,
                "candidate_id":record.id,
                "title":paper.title,
                "abstract":abstract_text,
                "authors":paper.authors,
                "year":paper.year,
                "venue":paper.venue,
                "doi":paper.doi,
                "evidence_scope":paper.evidence_scope,
                "source":paper.source,
                "url":paper.url,
            }));
            questions.insert(
                question_id,
                score_question(
                    &format!("Rate the relevance of candidate_{index} to the research question and conditions in state. Use only the candidate identified by this question id. Metadata or abstract alone cannot establish detailed methods or results. A directly relevant supporting or contradicting paper should receive a high score. This is only a reading-priority suggestion."),
                    levels,
                ),
            );
        }
        let state = json!({
            "research_question_and_conditions":brief,
            "candidates":candidates,
        });
        let evaluated = match self.judgment_secrets(&provider) {
            Ok((credential, headers)) => match StructuredJudgmentService::with_proxy(
                self.store
                    .settings()
                    .ok()
                    .and_then(|settings| settings.proxy.url())
                    .as_deref(),
            ) {
                Ok(service) => {
                    service
                        .evaluate(
                            &provider,
                            credential.as_deref(),
                            &headers,
                            state.clone(),
                            questions.clone(),
                        )
                        .await
                }
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        };
        let mut rankings = Vec::with_capacity(papers.len());
        match evaluated {
            Ok(response) => {
                let batch_record = self.judgment_record(
                    project_id,
                    Some(&run.id),
                    run.research_revision,
                    None,
                    None,
                    &format!("{} 文献排序批次", provider.name),
                    papers.iter().map(|(record, _)| ObjectRef {
                        id: record.id.clone(),
                        revision: record.revision,
                    }).collect(),
                    json!({
                        "scenario":"literature_ranking_batch",
                        "state":"completed",
                        "provider_id":provider.id,
                        "provider_name":provider.name,
                        "provider_revision":provider.revision,
                        "protocol":provider.protocol,
                        "endpoint":response.endpoint,
                        "requested_model":response.requested_model,
                        "actual_model":response.actual_model,
                        "request_id":response.request_id,
                        "question_version":LITERATURE_QUESTION_VERSION,
                        "input":state,
                        "raw_request":response.request,
                        "raw_response":response.raw,
                        "duration_ms":response.duration_ms,
                        "usage":{"input_tokens":response.usage.input_tokens,"output_tokens":response.usage.output_tokens},
                        "candidate_count":papers.len(),
                        "adoption":"display_order_only",
                        "evidence_boundary":"unverified reading priority; not evidence of novelty or support",
                    }),
                )?;
                let batch_ref = ObjectRef {
                    id: batch_record.id.clone(),
                    revision: batch_record.revision,
                };
                self.store.insert_record(&batch_record)?;
                for (index, (record, paper)) in papers.iter().enumerate() {
                    let question_id = format!("candidate_{index}");
                    let answer = &response.answers[&question_id];
                    let (score, probabilities) = validate_score(answer, levels.len())?;
                    let judgment = self.judgment_record(
                        project_id,
                        Some(&run.id),
                        run.research_revision,
                        None,
                        None,
                        &format!("{} · {} 文献排序", paper.title, provider.name),
                        vec![
                            ObjectRef {
                                id: record.id.clone(),
                                revision: record.revision,
                            },
                            batch_ref.clone(),
                        ],
                        json!({
                            "scenario":"literature_ranking",
                            "state":"completed",
                            "candidate_id":record.id,
                            "candidate_revision":record.revision,
                            "provider_id":provider.id,
                            "provider_revision":provider.revision,
                            "batch_ref":batch_ref,
                            "question_id":question_id,
                            "relevance_score":score,
                            "probabilities":probabilities,
                            "confidence":answer["confidence"],
                            "answer":answer,
                            "adoption":"display_order_only",
                        }),
                    )?;
                    let judgment_ref = ObjectRef {
                        id: judgment.id.clone(),
                        revision: judgment.revision,
                    };
                    self.store.insert_record(&judgment)?;
                    rankings.push(json!({
                        "reference":{"id":record.id,"revision":record.revision},
                        "state":"completed",
                        "score":score,
                        "probabilities":probabilities,
                        "judgment_ref":judgment_ref,
                    }));
                }
            }
            Err(error) => {
                let message = error.to_string();
                let batch_record = self.judgment_record(
                    project_id,
                    Some(&run.id),
                    run.research_revision,
                    None,
                    None,
                    &format!("{} 文献排序批次失败", provider.name),
                    papers
                        .iter()
                        .map(|(record, _)| ObjectRef {
                            id: record.id.clone(),
                            revision: record.revision,
                        })
                        .collect(),
                    json!({
                        "scenario":"literature_ranking_batch",
                        "state":"failed",
                        "provider_id":provider.id,
                        "provider_name":provider.name,
                        "provider_revision":provider.revision,
                        "protocol":provider.protocol,
                        "endpoint":judgment_endpoint(&provider).ok(),
                        "requested_model":provider.model,
                        "question_version":LITERATURE_QUESTION_VERSION,
                        "input":state,
                        "error":message,
                        "candidate_count":papers.len(),
                        "adoption":"none",
                    }),
                )?;
                let batch_ref = ObjectRef {
                    id: batch_record.id.clone(),
                    revision: batch_record.revision,
                };
                self.store.insert_record(&batch_record)?;
                for (record, paper) in &papers {
                    let judgment = self.judgment_record(
                        project_id,
                        Some(&run.id),
                        run.research_revision,
                        None,
                        None,
                        &format!("{} · {} 文献排序失败", paper.title, provider.name),
                        vec![
                            ObjectRef {
                                id: record.id.clone(),
                                revision: record.revision,
                            },
                            batch_ref.clone(),
                        ],
                        json!({
                            "scenario":"literature_ranking",
                            "state":"failed",
                            "candidate_id":record.id,
                            "candidate_revision":record.revision,
                            "provider_id":provider.id,
                            "provider_revision":provider.revision,
                            "batch_ref":batch_ref,
                            "protocol":provider.protocol,
                            "requested_model":provider.model,
                            "question_version":LITERATURE_QUESTION_VERSION,
                            "error":message,
                            "fallback_reason":"保留原检索顺序；结构化判断服务请求失败或凭据未配置",
                            "adoption":"none",
                        }),
                    )?;
                    let judgment_ref = ObjectRef {
                        id: judgment.id.clone(),
                        revision: judgment.revision,
                    };
                    self.store.insert_record(&judgment)?;
                    rankings.push(json!({
                        "reference":{"id":record.id,"revision":record.revision},
                        "state":"failed",
                        "score":null,
                        "judgment_ref":judgment_ref,
                    }));
                }
            }
        }
        Ok(
            json!({"rankings":rankings,"provider_id":provider.id,"provider_revision":provider.revision}),
        )
    }

    pub(super) async fn prescreen_evidence_claim(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        document_ref: &ObjectRef,
        claim: &EvidenceDraft,
        extraction_trace: &ObjectRef,
        located: bool,
        usage: &mut Usage,
    ) -> Result<(Value, Option<Record>)> {
        if !located {
            return Ok((
                json!({"state":"quote_unlocated","review_required":true}),
                None,
            ));
        }
        let settings = self.execution_settings(task, attempt)?;
        let Some(provider) = settings
            .judgment_providers
            .iter()
            .find(|provider| provider.enabled && provider.evidence_prescreen)
            .cloned()
        else {
            return Ok((
                json!({"state":"not_configured","review_required":true}),
                None,
            ));
        };
        let document = self.store.record(&task.project_id, document_ref)?;
        let state = json!({
            "paper_title":document.title,
            "claim":{"category":claim.category,"statement":claim.statement,"conditions":claim.conditions},
            "located_quotation":{"quote":claim.quote,"page":claim.page,"block_id":claim.block_id},
        });
        let categories = [
            "supports",
            "contradicts",
            "not_mentioned",
            "insufficient_context",
        ];
        let question = choice_question(
            "Does the located quotation support or contradict the stated claim under its conditions? Judge only the semantic relation between this exact quotation and the claim. If context or scope is missing, choose insufficient_context. This is a review-priority suggestion, not a verified research conclusion.",
            [
                (
                    "supports",
                    "The quotation directly supports the claim under the stated conditions.",
                ),
                (
                    "contradicts",
                    "The quotation directly contradicts the claim under the stated conditions.",
                ),
                (
                    "not_mentioned",
                    "The quotation does not establish either support or contradiction.",
                ),
                (
                    "insufficient_context",
                    "The quotation lacks enough context to determine the relation.",
                ),
            ],
        );
        let (credential, headers) = match self.judgment_secrets(&provider) {
            Ok(values) => values,
            Err(error) => {
                let record = self.save_evidence_judgment_failure(
                    task,
                    attempt,
                    document_ref,
                    extraction_trace,
                    &provider,
                    state,
                    error.to_string(),
                )?;
                return Ok((
                    json!({"state":"failed","review_required":true,"reason":"凭据未绑定","judgment_ref":{"id":record.id,"revision":record.revision}}),
                    Some(record),
                ));
            }
        };
        let service = match StructuredJudgmentService::with_proxy(
            self.store
                .settings()
                .ok()
                .and_then(|settings| settings.proxy.url())
                .as_deref(),
        ) {
            Ok(service) => service,
            Err(error) => {
                let record = self.save_evidence_judgment_failure(
                    task,
                    attempt,
                    document_ref,
                    extraction_trace,
                    &provider,
                    state,
                    error.to_string(),
                )?;
                return Ok((
                    json!({"state":"failed","review_required":true,"reason":"结构化判断 HTTP 客户端不可用"}),
                    Some(record),
                ));
            }
        };
        let response = service
            .evaluate(
                &provider,
                credential.as_deref(),
                &headers,
                state.clone(),
                BTreeMap::from([("relation".into(), question)]),
            )
            .await;
        match response {
            Ok(response) => {
                usage.model_calls += 1;
                usage.input_tokens += response.usage.input_tokens;
                usage.output_tokens += response.usage.output_tokens;
                let checked = validate_choice(&response.answers["relation"], &categories);
                let mut body = json!({
                    "scenario":"evidence_prescreen",
                    "state":"completed",
                    "provider_id":provider.id,
                    "provider_name":provider.name,
                    "provider_revision":provider.revision,
                    "protocol":provider.protocol,
                    "endpoint":response.endpoint,
                    "requested_model":response.requested_model,
                    "actual_model":response.actual_model,
                    "upstream_provider":response.upstream_provider,
                    "request_id":response.request_id,
                    "question_version":EVIDENCE_QUESTION_VERSION,
                    "input":state,
                    "raw_request":response.request,
                    "raw_response":response.raw,
                    "answers":response.answers,
                    "probabilities":response.answers["relation"]["probabilities"],
                    "confidence":response.answers["relation"]["confidence"],
                    "duration_ms":response.duration_ms,
                    "usage":{"input_tokens":response.usage.input_tokens,"output_tokens":response.usage.output_tokens},
                    "adoption":"review_priority_only",
                    "review_state":"pending",
                });
                let annotation = match checked {
                    Ok((choice, probabilities)) => {
                        body["suggestion"] = json!(choice);
                        body["probabilities"] = json!(probabilities);
                        json!({"state":"completed","suggestion":choice,"probabilities":probabilities,"confidence":response.answers["relation"]["confidence"],"review_required":true})
                    }
                    Err(error) => {
                        body["state"] = json!("failed");
                        body["error"] = json!(error.to_string());
                        body["fallback_reason"] = json!("保留待复核状态；结构化答案未通过校验");
                        json!({"state":"failed","review_required":true,"reason":"结构化响应未通过校验"})
                    }
                };
                let record = self.judgment_record(
                    &task.project_id,
                    Some(&task.run_id),
                    task.research_revision,
                    Some(&task.id),
                    Some(&attempt.id),
                    &format!("{} · {} 证据预筛", claim.statement, provider.name),
                    vec![document_ref.clone(), extraction_trace.clone()],
                    body,
                )?;
                let judgment_ref = ObjectRef {
                    id: record.id.clone(),
                    revision: record.revision,
                };
                let mut annotation = annotation;
                annotation["judgment_ref"] = json!(judgment_ref);
                Ok((annotation, Some(record)))
            }
            Err(error) => {
                let record = self.save_evidence_judgment_failure(
                    task,
                    attempt,
                    document_ref,
                    extraction_trace,
                    &provider,
                    state,
                    error.to_string(),
                )?;
                let judgment_ref = ObjectRef {
                    id: record.id.clone(),
                    revision: record.revision,
                };
                Ok((
                    json!({"state":"failed","review_required":true,"reason":"结构化判断服务不可用，保留待复核","judgment_ref":judgment_ref}),
                    Some(record),
                ))
            }
        }
    }

    fn save_evidence_judgment_failure(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        document_ref: &ObjectRef,
        extraction_trace: &ObjectRef,
        provider: &JudgmentProvider,
        state: Value,
        error: String,
    ) -> Result<Record> {
        let body = json!({
            "scenario":"evidence_prescreen",
            "state":"failed",
            "provider_id":provider.id,
            "provider_name":provider.name,
            "provider_revision":provider.revision,
            "protocol":provider.protocol,
            "endpoint":judgment_endpoint(provider).ok(),
            "requested_model":provider.model,
            "question_version":EVIDENCE_QUESTION_VERSION,
            "input":state,
            "error":error,
            "fallback_reason":"结构化判断服务不可用；保留待复核状态并沿用现有研究模型流程",
            "adoption":"none",
        });
        let record = self.judgment_record(
            &task.project_id,
            Some(&task.run_id),
            task.research_revision,
            Some(&task.id),
            Some(&attempt.id),
            &format!("{} 证据预筛失败", provider.name),
            vec![document_ref.clone(), extraction_trace.clone()],
            body,
        )?;
        Ok(record)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evidence_fixture() -> (
        tempfile::TempDir,
        Arc<Store>,
        Arc<Engine>,
        Project,
        ResearchTask,
        TaskAttempt,
        ObjectRef,
        ObjectRef,
        EvidenceDraft,
    ) {
        let root = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(root.path().join("workspace")).unwrap());
        let credentials = Arc::new(CredentialStore::new(root.path().join("credentials")).unwrap());
        let engine = Engine::new(store.clone(), credentials).unwrap();
        let project: Project = serde_json::from_value(
            store
                .create_project(&new_id(), "结构化判断回退测试", "验证原文主张与条件")
                .unwrap(),
        )
        .unwrap();
        let run = store.run(&project.active_run_id).unwrap();
        let document = Record {
            id: new_id(),
            project_id: project.id.clone(),
            run_id: Some(run.id.clone()),
            branch_id: None,
            revision: 1,
            research_revision: run.research_revision,
            kind: "canonical_document".into(),
            title: "Fixture paper".into(),
            body: json!({"source_pdf":"source","markdown":"Located evidence."}),
            evidence_kind: EvidenceKind::Literature,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: now(),
        };
        let trace = Record {
            id: new_id(),
            project_id: project.id.clone(),
            run_id: Some(run.id.clone()),
            branch_id: None,
            revision: 1,
            research_revision: run.research_revision,
            kind: "model_trace".into(),
            title: "Evidence extraction trace".into(),
            body: json!({"model":"fixture"}),
            evidence_kind: EvidenceKind::Inference,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: now(),
        };
        store.insert_record(&document).unwrap();
        store.insert_record(&trace).unwrap();
        let task = ResearchTask {
            id: new_id(),
            project_id: project.id.clone(),
            run_id: run.id.clone(),
            branch_id: None,
            research_revision: run.research_revision,
            stage: Stage::EvidenceMapping,
            kind: "evidence_extract".into(),
            status: TaskStatus::Running,
            input: json!({}),
            dependencies: vec![],
            created_at: now(),
            updated_at: now(),
            reason: None,
            attempt_id: Some("fixture-attempt".into()),
        };
        let attempt = TaskAttempt {
            id: "fixture-attempt".into(),
            task_id: task.id.clone(),
            project_id: project.id.clone(),
            run_id: run.id,
            research_revision: task.research_revision,
            status: TaskStatus::Running,
            input: json!({}),
            output: None,
            error: None,
            started_at: now(),
            finished_at: None,
            external_id: None,
            usage: Usage::default(),
        };
        (
            root,
            store,
            engine,
            project,
            task,
            attempt,
            ObjectRef {
                id: document.id,
                revision: 1,
            },
            ObjectRef {
                id: trace.id,
                revision: 1,
            },
            EvidenceDraft {
                category: EvidenceCategory::Result,
                block_id: "block-1".into(),
                page: 1,
                quote: "Located evidence.".into(),
                statement: "The method improves the measured result.".into(),
                confidence: None,
                conditions: vec!["under the stated noise model".into()],
            },
        )
    }

    #[tokio::test]
    async fn missing_laya_configuration_keeps_evidence_pending_without_blocking() {
        let (_root, _store, engine, _project, task, attempt, document, trace, claim) =
            evidence_fixture();
        let mut usage = Usage::default();
        let (annotation, record) = engine
            .prescreen_evidence_claim(&task, &attempt, &document, &claim, &trace, true, &mut usage)
            .await
            .unwrap();
        assert_eq!(annotation["state"], "not_configured");
        assert_eq!(annotation["review_required"], true);
        assert!(record.is_none());
        assert_eq!(usage.model_calls, 0);
    }

    #[tokio::test]
    async fn unavailable_laya_is_recorded_and_leaves_evidence_for_review() {
        let (_root, store, engine, _project, task, attempt, document, trace, claim) =
            evidence_fixture();
        let mut settings = store.settings().unwrap();
        settings.judgment_providers.push(JudgmentProvider {
            id: "offline".into(),
            name: "Offline fixture".into(),
            enabled: true,
            protocol: JudgmentProtocol::LayaPredict,
            base_url: "http://127.0.0.1:0".into(),
            endpoint: Some("laya/predict".into()),
            model: "fixture".into(),
            evidence_prescreen: true,
            ..Default::default()
        });
        store.save_settings(&new_id(), settings).unwrap();
        let mut usage = Usage::default();
        let (annotation, record) = engine
            .prescreen_evidence_claim(&task, &attempt, &document, &claim, &trace, true, &mut usage)
            .await
            .unwrap();
        assert_eq!(annotation["state"], "failed");
        assert_eq!(annotation["review_required"], true);
        let record = record.expect("failed Laya calls must be traceable");
        assert_eq!(record.kind, "structured_judgment");
        assert_eq!(record.body["state"], "failed");
        assert!(!record.body["error"].as_str().unwrap().is_empty());
        assert_eq!(record.source_refs.len(), 2);
        assert_eq!(usage.model_calls, 0);
    }
}
