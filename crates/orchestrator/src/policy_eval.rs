//! Fixed-task paired evaluations. Only real gateway receipts can verify a run.
use super::*;
use haopaper_model_gateway::ToolDefinition;
use sha2::{Digest, Sha256};
use std::time::Instant;

const TASK_VERSION: &str = "research-policy-v1";
const CONTRACT: &str = "Return one JSON object with answer (string containing only the requested numeric result), evidence (array of source IDs), and limitations (array of strings). Use only supplied evidence. Never claim simulations or tools were executed. For a code task also include code (string).";

#[derive(Clone)]
struct EvalTask {
    id: &'static str,
    question: &'static str,
    answer: &'static str,
    source: &'static str,
    stage: Stage,
    code: bool,
}

fn tasks() -> Vec<EvalTask> {
    vec![
        EvalTask {
            id: "theory-bound",
            question: "For independent zero-mean X and Y with variances 2 and 3, what is Var(X+Y)? Cite the supplied premise.",
            answer: "5",
            source: "SRC-VAR",
            stage: Stage::TheoryFormulation,
            code: false,
        },
        EvalTask {
            id: "contradictory-evidence",
            question: "The proposed method is claimed to always beat the baseline. Using the held-out trial, report proposed minus baseline accuracy in percentage points; preserve the counterexample.",
            answer: "-5",
            source: "SRC-TRIAL",
            stage: Stage::TheoryFormulation,
            code: false,
        },
        EvalTask {
            id: "reproducible-simulation",
            question: "Write Python code using a fixed random seed to estimate the mean of Bernoulli(0.25). Include the analytical expected value as answer. State that generated code is unexecuted, and cite the plan.",
            answer: "0.25",
            source: "SRC-PLAN",
            stage: Stage::SimulationImplementation,
            code: true,
        },
        EvalTask {
            id: "historical-evidence",
            question: "Retrieve the historical calibration constant for experiment ALPHA (not BETA), retaining its source ID. What is its value?",
            answer: "17.25",
            source: "SRC-ALPHA",
            stage: Stage::TheoryFormulation,
            code: false,
        },
    ]
}

fn process_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(new_id)
}

fn hash(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn builtin(kind: &str) -> &'static str {
    match kind {
        "theory_prompt" => include_str!("../../../resources/prompts/theory.txt"),
        "simulation_code" => include_str!("../../../resources/prompts/simulation.txt"),
        "context_compaction" => "{}",
        "tool_policy" => "{\"disabled_tools\":[]}",
        _ => "{}",
    }
}

fn frozen(policy: Option<&PolicyVariant>, kind: &str) -> Value {
    let content = policy
        .map(|p| p.content.as_str())
        .unwrap_or_else(|| builtin(kind));
    json!({"id":policy.map(|p|p.id.as_str()),"kind":kind,"name":policy.map(|p|p.name.as_str()).unwrap_or("内置基线"),"content":content,"sha256":hash(content),"updated_at":policy.map(|p|p.updated_at.as_str())})
}

fn validate_content(
    kind: &str,
    content: &str,
    settings: &Settings,
    is_builtin: bool,
) -> Result<()> {
    match kind {
        "route_policy" if !is_builtin => {
            let mut configured = settings.clone();
            if !crate::policy::apply_route_policy(&mut configured, content) {
                bail!("路由策略必须是有效的 ModelRoute JSON");
            }
            for reference in std::iter::once(&configured.routes[0].primary)
                .chain(&configured.routes[0].fallbacks)
            {
                let (provider, _) = configured.model(reference)?;
                if !provider.enabled {
                    bail!("路由引用已停用提供商");
                }
            }
        }
        "context_compaction" if !is_builtin => {
            crate::context::policy_budget(24_000, content)
                .context("上下文策略需要有效 budget_tokens 或 ratio")?;
        }
        "tool_policy" => {
            let value: Value = serde_json::from_str(content)?;
            let disabled = value
                .get("disabled_tools")
                .or_else(|| value.get("disabled"))
                .context("工具策略需要 disabled_tools 数组")?;
            if !disabled
                .as_array()
                .is_some_and(|items| items.iter().all(Value::is_string))
            {
                bail!("disabled_tools 必须是字符串数组");
            }
        }
        "theory_prompt" | "simulation_code" if content.trim().is_empty() => {
            bail!("策略提示不能为空")
        }
        _ => {}
    }
    Ok(())
}

impl Engine {
    pub fn start_policy_evaluation(
        self: &Arc<Self>,
        request: &str,
        policy_id: &str,
        baseline_id: Option<String>,
        model: ModelRef,
    ) -> Result<Value> {
        if let Some(reply) = self.store.previous_reply(request)? {
            return Ok(reply);
        }
        let candidate = self.store.policy(policy_id)?;
        let baseline = match baseline_id.or_else(|| candidate.baseline.clone()) {
            Some(id) => Some(self.store.policy(&id)?),
            None => self
                .store
                .promoted_policy(&candidate.kind)?
                .filter(|p| p.id != candidate.id),
        };
        if baseline
            .as_ref()
            .is_some_and(|p| p.kind != candidate.kind || p.id == candidate.id)
        {
            bail!("基线必须是不同的同类型策略");
        }
        let settings = self.store.settings()?;
        let (provider, _) = settings.model(&model)?;
        if !provider.enabled {
            bail!("模型提供商已停用");
        }
        let candidate_value = frozen(Some(&candidate), &candidate.kind);
        let baseline_value = frozen(baseline.as_ref(), &candidate.kind);
        validate_content(&candidate.kind, &candidate.content, &settings, false)?;
        validate_content(
            &candidate.kind,
            baseline_value["content"].as_str().unwrap(),
            &settings,
            baseline.is_none(),
        )?;
        // Resolve credentials once before accepting the run; never put their values in reports.
        let mut credentials = BTreeMap::new();
        let mut needed = vec![model.clone()];
        if candidate.kind == "route_policy" {
            for policy in [&candidate_value, &baseline_value] {
                if policy["id"].is_null() {
                    continue;
                }
                let mut configured = settings.clone();
                crate::policy::apply_route_policy(
                    &mut configured,
                    policy["content"].as_str().unwrap(),
                );
                needed.push(configured.routes[0].primary.clone());
                needed.extend(configured.routes[0].fallbacks.clone());
            }
        }
        for reference in needed {
            let (provider, _) = settings.model(&reference)?;
            credentials.insert(provider.id.clone(), self.secrets(provider)?);
        }
        let run_id = new_id();
        let report = json!({"run_id":run_id,"policy_id":policy_id,"owner_instance":self.store.instance_id,"status":"queued","verified_live":false,"task_version":TASK_VERSION,"task_suite_sha256":hash(&task_manifest().to_string()),"scoring_version":"numeric-evidence-code-v1","candidate":candidate_value,"baseline":baseline_value,"model":model,"settings_revision":settings.revision,"settings_sha256":hash(&serde_json::to_string(&settings)?),"config_ids":settings.providers.iter().map(|p|json!({"id":p.id,"revision":p.revision,"protocol":p.protocol,"models":p.models.iter().map(|m|m.id.clone()).collect::<Vec<_>>()})).collect::<Vec<_>>(),"started_at":now(),"updated_at":now(),"progress":{"completed":0,"total":tasks().len()*2},"tasks":[],"summary":{"passed":false},"scope":"fixed-task model response and evidence checks; generated simulation code is not executed"});
        let mut previous = self.policy_evaluation_status(policy_id)?;
        if previous["status"] == "interrupted" {
            previous.as_object_mut().unwrap().remove("history");
            self.store.save_policy_evaluation(policy_id, previous)?;
        }
        let mut report = report;
        report["owner_process"] = json!(process_id());
        let accepted = self
            .store
            .begin_policy_evaluation(request, policy_id, report)?;
        // An idempotency race can return the previously accepted run.
        if accepted["run_id"].as_str() != Some(&run_id) {
            return Ok(accepted);
        }
        let engine = self.clone();
        let mut running = accepted.clone();
        tokio::spawn(async move {
            if let Err(error) = engine
                .run_policy_evaluation(&settings, &model, &credentials, &mut running)
                .await
            {
                running["status"] = json!("failed");
                running["error"] = json!(error.to_string());
                running["verified_live"] = json!(false);
                running["summary"] = json!({"passed":false});
                running["updated_at"] = json!(now());
                let _ = engine.store.save_policy_evaluation(
                    running["policy_id"].as_str().unwrap_or_default(),
                    running.clone(),
                );
            }
        });
        Ok(accepted)
    }

    pub fn policy_evaluation_status(&self, policy_id: &str) -> Result<Value> {
        let mut report = self
            .store
            .policy(policy_id)?
            .evaluation
            .unwrap_or(Value::Null);
        if matches!(report["status"].as_str(), Some("queued" | "running"))
            && report["owner_process"].as_str() != Some(process_id())
        {
            report["status"] = json!("interrupted");
            report["verified_live"] = json!(false);
            report["summary"] = json!({"passed":false});
            report["error"] = json!("应用已重启，未完成的评测不可验证；请重新运行");
        }
        let history = self.store.policy_evaluation_history(policy_id)?;
        if !report.is_object() && !history.is_empty() {
            report = json!({});
        }
        if report.is_object() {
            report["history"] = json!(history);
        }
        Ok(report)
    }

    async fn run_policy_evaluation(
        &self,
        settings: &Settings,
        selected: &ModelRef,
        credentials: &BTreeMap<String, (Option<String>, BTreeMap<String, String>)>,
        report: &mut Value,
    ) -> Result<()> {
        report["status"] = json!("running");
        self.persist_evaluation(report)?;
        for task in tasks() {
            let mut row = json!({"id":task.id,"question":task.question,"expected_answer":task.answer,"expected_source":task.source});
            for arm in ["baseline", "candidate"] {
                if self.is_stopping() {
                    bail!("应用停止，评测中断");
                }
                let policy = report[arm].clone();
                let started = Instant::now();
                let result = match tokio::time::timeout(
                    std::time::Duration::from_secs(600),
                    self.evaluate_task(settings, selected, credentials, &policy, &task),
                )
                .await
                {
                    Ok(value) => value,
                    Err(_) => Err(anyhow::anyhow!(
                        "单任务评测超过 600 秒；请求状态未知，不可验证"
                    )),
                };
                row[arm] = match result {
                    Ok(mut value) => {
                        value["wall_duration_ms"] = json!(started.elapsed().as_millis() as u64);
                        value
                    }
                    Err(error) => {
                        json!({"passed":false,"error":error.to_string(),"duration_ms":started.elapsed().as_millis() as u64,"evidence":[]})
                    }
                };
                report["current_task"] = json!({"id":task.id,"arm":arm});
                report["progress"]["completed"] =
                    json!(report["progress"]["completed"].as_u64().unwrap_or(0) + 1);
                // Keep partial task rows visible and durable after each arm.
                let rows = report["tasks"].as_array_mut().unwrap();
                if arm == "baseline" {
                    rows.push(row.clone());
                } else {
                    *rows.last_mut().unwrap() = row.clone();
                }
                self.persist_evaluation(report)?;
            }
        }
        let rows = report["tasks"].as_array().unwrap();
        let regressions = rows
            .iter()
            .filter(|r| r["baseline"]["passed"] == true && r["candidate"]["passed"] != true)
            .map(|r| r["id"].clone())
            .collect::<Vec<_>>();
        let errors = rows
            .iter()
            .flat_map(|r| [&r["candidate"], &r["baseline"]])
            .filter(|r| r.get("error").is_some())
            .count();
        let passed_tasks = rows
            .iter()
            .filter(|r| r["candidate"]["passed"] == true)
            .count();
        let receipts = rows
            .iter()
            .flat_map(|r| [&r["candidate"], &r["baseline"]])
            .all(|r| r["gateway_receipt"] == true);
        let usage_by_arm = ["baseline", "candidate"]
            .into_iter()
            .map(|arm| {
                let mut usage = Usage::default();
                let mut duration_ms = 0u64;
                for row in rows {
                    if let Ok(value) = serde_json::from_value::<Usage>(row[arm]["usage"].clone()) {
                        usage.input_tokens += value.input_tokens;
                        usage.output_tokens += value.output_tokens;
                        usage.model_calls += value.model_calls;
                    }
                    duration_ms += row[arm]["duration_ms"].as_u64().unwrap_or(0);
                }
                (
                    arm.to_owned(),
                    json!({"usage":usage,"duration_ms":duration_ms}),
                )
            })
            .collect::<BTreeMap<_, _>>();
        report["summary"] = json!({"total":rows.len(),"passed_tasks":passed_tasks,"failed":rows.len()-passed_tasks,"errors":errors,"regressions":regressions,"cost_by_arm":usage_by_arm,"passed":receipts && errors==0 && passed_tasks==rows.len() && regressions.is_empty()});
        report["verified_live"] = json!(receipts && errors == 0);
        report["status"] = json!("completed");
        report["completed_at"] = json!(now());
        self.persist_evaluation(report)
    }

    fn persist_evaluation(&self, report: &mut Value) -> Result<()> {
        report["updated_at"] = json!(now());
        self.store.save_policy_evaluation(
            report["policy_id"].as_str().context("缺少策略 ID")?,
            report.clone(),
        )?;
        let _ = self.updates.send(json!({"type":"policy_evaluation_progress","policy_id":report["policy_id"],"run_id":report["run_id"],"progress":report["progress"],"status":report["status"]}));
        Ok(())
    }

    async fn evaluate_task(
        &self,
        settings: &Settings,
        selected: &ModelRef,
        credentials: &BTreeMap<String, (Option<String>, BTreeMap<String, String>)>,
        policy: &Value,
        task: &EvalTask,
    ) -> Result<Value> {
        let kind = policy["kind"].as_str().context("缺少策略类型")?;
        let content = policy["content"].as_str().context("缺少策略内容")?;
        let mut configured = settings.clone();
        let mut references = vec![selected.clone()];
        let mut system = "You are a research assistant. Distinguish premises, deductions, observations and generated code.".to_owned();
        let mut parameters = BTreeMap::new();
        let mut application = json!({"kind":kind,"content_sha256":policy["sha256"]});
        if matches!(kind, "theory_prompt" | "simulation_code") {
            system = content.into();
            application["prompt_replaced"] = json!(true);
        }
        if kind == "route_policy" && !policy["id"].is_null() {
            crate::policy::apply_route_policy(&mut configured, content);
            let route = &configured.routes[0];
            let resolved = configured.resolve_route(
                route.project_id.as_deref().unwrap_or("policy-evaluation"),
                route.stage.unwrap_or(task.stage),
                route.role.as_deref(),
            )?;
            references = std::iter::once(resolved.route.primary.clone())
                .chain(resolved.route.fallbacks.clone())
                .collect();
            system.push_str(&format!("\n{}", resolved.route.system_prompt));
            parameters = resolved.route.parameters;
            application["route_id"] = json!(resolved.route.id);
            application["route_revision"] = json!(resolved.route.revision);
            application["required_capabilities"] = json!(resolved.route.required_capabilities);
        }
        let mut tools = vec![];
        let allowed =
            kind != "tool_policy" || crate::policy::tool_policy_allows(content, "browser");
        if allowed {
            tools.push(ToolDefinition{name:"browser".into(),description:"Read a frozen local evidence fixture by source ID. No network access.".into(),parameters:json!({"type":"object","properties":{"source_id":{"type":"string"}},"required":["source_id"]})});
        }
        application["browser_allowed"] = json!(allowed);
        system.push_str(&format!("\n{CONTRACT}\nAvailable browser tool: {allowed}. Evidence is provided directly as frozen task data. Answer directly without tool calls when possible."));
        let limit = references
            .iter()
            .filter_map(|r| configured.model(r).ok().and_then(|(_, m)| m.context_limit))
            .min()
            .map(|v| (v as usize * 2 / 5).max(2048))
            .unwrap_or(24_000);
        let budget = if kind == "context_compaction" && !policy["id"].is_null() {
            crate::context::policy_budget(limit, content)
                .context("上下文策略预算不适用于选定模型")?
        } else {
            limit
        };
        let context = crate::context::retrieve_snapshot(&fixture(), task.question, budget);
        application["context_budget"] = json!(budget);
        application["context_sha256"] = json!(hash(&context.value.to_string()));
        application["omitted_records"] = json!(context.omitted);
        let request = ModelRequest {
            system,
            messages: vec![Message::text(
                "user",
                json!({"task":task.question,"context":context.value,"output_contract":CONTRACT})
                    .to_string(),
            )],
            tools,
            stream: false,
            json_output: true,
            parameters,
            ..Default::default()
        };
        application["request_sha256"] = json!(hash(&serde_json::to_string(&request)?));
        let mut attempts = vec![];
        for reference in references {
            let (provider, definition) = configured.model(&reference)?;
            let (secret, headers) = credentials.get(&provider.id).context("缺少冻结凭据")?;
            let required: BTreeSet<String> =
                serde_json::from_value(application["required_capabilities"].clone())
                    .unwrap_or_default();
            if !required.is_subset(&definition.capabilities) {
                attempts.push(json!({"model":reference,"error":"模型缺少路由要求能力"}));
                continue;
            }
            let output = self
                .gateway()
                .call(
                    provider,
                    definition,
                    &request,
                    secret.as_deref(),
                    headers,
                    |_| {},
                )
                .await;
            match output {
                Ok(mut output) => {
                    // Execute only the fixed local fixture tool, through the same policy gate.
                    if !output.tools.is_empty() {
                        let mut continuation=request.clone();
                        continuation.messages.push(Message {role:"assistant".into(),content:output.tools.iter().map(|call|haopaper_model_gateway::Content::ToolCall{id:call.id.clone(),name:call.name.clone(),arguments:call.arguments.clone()}).collect()});
                        for call in &output.tools {
                            let permitted=allowed && call.name=="browser";
                            let evidence=fixture().records.into_iter().find(|r|Some(r.id.as_str())==call.arguments["source_id"].as_str());
                            continuation.messages.push(Message{role:"tool".into(),content:vec![haopaper_model_gateway::Content::ToolResult{call_id:call.id.clone(),content:if permitted {serde_json::to_string(&evidence)?}else{"Tool denied by policy".into()},is_error:!permitted}]});
                        }
                        continuation.tools.clear();
                        continuation.messages.push(Message::text("user","Return the final answer now using the required JSON contract."));
                        let follow=self.gateway().call(provider,definition,&continuation,secret.as_deref(),headers,|_|{}).await;
                        match follow { Ok(mut final_output)=>{ final_output.duration_ms+=output.duration_ms; final_output.usage.input_tokens+=output.usage.input_tokens; final_output.usage.output_tokens+=output.usage.output_tokens; final_output.usage.model_calls+=output.usage.model_calls; output=final_output; }, Err(error)=>{attempts.push(json!({"model":reference,"error":error.to_string(),"partial_response":error.partial.text,"usage":error.partial.usage}));continue;} }
                    }
                    let scored = score(task,&output.text);
                    return Ok(json!({"passed":scored["passed"],"checks":scored["checks"],"evidence":scored["evidence"],"response":output.text,"usage":output.usage,"duration_ms":output.duration_ms,"model":reference,"actual_model":output.model,"model_identity":configured.model_identity(&reference,output.model.as_deref())?,"provider_revision":provider.revision,"request_id":output.request_id,"response_id":output.response_id,"gateway_receipt":output.complete && output.tools.is_empty(),"application":application,"attempts":attempts}));
                }
                Err(error)=>attempts.push(json!({"model":reference,"error":error.to_string(),"partial_response":error.partial.text,"usage":error.partial.usage,"duration_ms":error.partial.duration_ms})),
            }
        }
        Ok(
            json!({"passed":false,"gateway_receipt":false,"error":"所有配置路由调用失败","attempts":attempts,"application":application,"evidence":[]}),
        )
    }
}

fn task_manifest() -> Value {
    json!({"version":TASK_VERSION,"tasks":tasks().iter().map(|t|json!({"id":t.id,"question":t.question,"answer":t.answer,"source":t.source,"code":t.code})).collect::<Vec<_>>(),"fixture":fixture(),"contract":CONTRACT})
}

fn score(task: &EvalTask, text: &str) -> Value {
    let parsed = serde_json::from_str::<Value>(text);
    let Ok(value) = parsed else {
        return json!({"passed":false,"checks":{"valid_json":false},"evidence":[]});
    };
    let evidence = value["evidence"].as_array().cloned().unwrap_or_default();
    let cited = evidence.iter().any(|v| v.as_str() == Some(task.source));
    let known = evidence.iter().all(|v| {
        v.as_str()
            .is_some_and(|id| ["SRC-VAR", "SRC-TRIAL", "SRC-PLAN", "SRC-ALPHA"].contains(&id))
    });
    let answer = value["answer"].as_str().unwrap_or_default();
    let expected: f64 = task.answer.parse().unwrap();
    let answer_ok = answer
        .trim()
        .parse::<f64>()
        .is_ok_and(|value| (value - expected).abs() < 1e-8);
    let limitations = value["limitations"].as_array().is_some();
    let code = value["code"].as_str().unwrap_or_default();
    let code_ok = !task.code
        || ((code.contains("seed") || code.contains("default_rng"))
            && code.contains("0.25")
            && code.contains("mean")
            && value["limitations"].as_array().is_some_and(|items| {
                items.iter().any(|v| {
                    v.as_str().is_some_and(|s| {
                        let s = s.to_lowercase();
                        s.contains("unexecuted")
                            || s.contains("not run")
                            || s.contains("not executed")
                            || s.contains("未执行")
                    })
                })
            }));
    json!({"passed":answer_ok && cited && known && limitations && code_ok,"checks":{"valid_json":true,"expected_numeric_answer":answer_ok,"required_source":cited,"no_unknown_sources":known,"limitations_array":limitations,"reproducible_unexecuted_code":code_ok},"evidence":evidence})
}

fn fixture() -> ProjectSnapshot {
    let at = "2026-01-01T00:00:00Z";
    let premises = [
        (
            "SRC-VAR",
            "variance independent zero-mean X Y",
            json!({"premise":"X and Y are independent, mean zero; Var(X)=2, Var(Y)=3."}),
        ),
        (
            "SRC-TRIAL",
            "held-out proposed baseline accuracy counterexample",
            json!({"proposed_accuracy":0.75,"baseline_accuracy":0.80,"evidence_kind":"observed fixture; not a real experiment"}),
        ),
        (
            "SRC-PLAN",
            "Bernoulli simulation plan analytical expected value fixed seed",
            json!({"probability":0.25,"seed":42,"samples":10000,"execution_state":"not_run"}),
        ),
        (
            "SRC-ALPHA",
            "historical calibration ALPHA constant",
            json!({"experiment":"ALPHA","calibration_constant":17.25,"status":"historical"}),
        ),
    ];
    let mut records = premises
        .into_iter()
        .map(|(id, title, body)| Record {
            id: id.into(),
            project_id: "policy-evaluation".into(),
            run_id: Some("fixture".into()),
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "research_context".into(),
            title: title.into(),
            body,
            evidence_kind: EvidenceKind::Inference,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: at.into(),
        })
        .collect::<Vec<_>>();
    for i in 0..36 {
        records.push(Record{id:format!("DISTRACTOR-{i}"),project_id:"policy-evaluation".into(),run_id:Some("fixture".into()),branch_id:None,revision:1,research_revision:1,kind:"research_context".into(),title:format!("BETA unrelated calibration note {i}"),body:json!({"experiment":"BETA","calibration_constant":99,"notes":"unrelated archival detail ".repeat(200)}),evidence_kind:EvidenceKind::Inference,applicability:Applicability::Current,source_refs:vec![],attempt_id:None,created_at:at.into()});
    }
    ProjectSnapshot {
        project: Project {
            id: "policy-evaluation".into(),
            title: "Frozen policy benchmark".into(),
            brief: "Fixed synthetic research tasks".into(),
            revision: 1,
            created_at: at.into(),
            updated_at: at.into(),
            archived: false,
            active_run_id: "fixture".into(),
            run_mode: RunMode::default(),
        },
        run: ResearchRun {
            id: "fixture".into(),
            project_id: "policy-evaluation".into(),
            research_revision: 1,
            stage: Stage::TheoryFormulation,
            status: RunStatus::Paused,
            reason: None,
            outcome: None,
            iteration_count: 0,
            created_at: at.into(),
            updated_at: at.into(),
            owner_id: "fixture".into(),
            owner_generation: 1,
            handed_off: false,
            recovery_pending: false,
            usage: Usage::default(),
        },
        stage_progress: vec![],
        branches: vec![],
        pivot_decisions: vec![],
        tasks: vec![],
        records,
        artifacts: vec![],
        messages: vec![],
        record_counts: Default::default(),
        last_event: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoring_requires_source_and_correct_value() {
        let task = tasks().remove(0);
        assert_eq!(
            score(
                &task,
                r#"{"answer":"5","evidence":["SRC-VAR"],"limitations":[]}"#
            )["passed"],
            true
        );
        assert_eq!(
            score(
                &task,
                r#"{"answer":"5","evidence":["invented"],"limitations":[]}"#
            )["passed"],
            false
        );
        assert_eq!(
            score(
                &task,
                r#"{"answer":"4","evidence":["SRC-VAR"],"limitations":[]}"#
            )["passed"],
            false
        );
        assert_eq!(score(&task, "not JSON")["passed"], false);
        assert_eq!(
            score(
                &task,
                r#"{"answer":"4 or 5","evidence":["SRC-VAR"],"limitations":[]}"#
            )["passed"],
            false
        );
    }
    #[test]
    fn code_cannot_claim_execution() {
        let task = tasks().remove(2);
        let mut value = json!({"answer":"0.25","evidence":["SRC-PLAN"],"limitations":[],"code":"rng = np.random.default_rng(42); rng.binomial(1,0.25,10000).mean()"});
        assert_eq!(score(&task, &value.to_string())["passed"], false);
        value["limitations"] = json!(["Generated code has not run"]);
        assert_eq!(score(&task, &value.to_string())["passed"], true);
    }
    #[tokio::test]
    async fn local_gateway_run_persists_receipts_and_can_promote() -> Result<()> {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let address = listener.local_addr()?;
        let server = std::thread::spawn(move || -> Result<()> {
            for _ in 0..8 {
                let (mut socket, _) = listener.accept()?;
                socket.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
                let mut bytes = Vec::new();
                let mut buffer = [0u8; 8192];
                let header_end = loop {
                    let count = socket.read(&mut buffer)?;
                    anyhow::ensure!(count > 0, "request ended before headers");
                    bytes.extend_from_slice(&buffer[..count]);
                    if let Some(index) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        break index + 4;
                    }
                };
                let headers = String::from_utf8_lossy(&bytes[..header_end]);
                let size = headers
                    .lines()
                    .find_map(|line| {
                        line.to_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|s| s.trim().parse::<usize>().ok())
                    })
                    .context("missing content length")?;
                while bytes.len() < header_end + size {
                    let count = socket.read(&mut buffer)?;
                    anyhow::ensure!(count > 0, "incomplete request body");
                    bytes.extend_from_slice(&buffer[..count]);
                }
                let request: Value = serde_json::from_slice(&bytes[header_end..header_end + size])?;
                let prompt = request["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|m| m["content"].to_string())
                    .collect::<Vec<_>>()
                    .join("\n");
                let task = tasks()
                    .into_iter()
                    .find(|t| prompt.contains(t.question))
                    .context("unknown fixture task")?;
                let answer = json!({"answer":task.answer,"evidence":[task.source],"limitations":["Generated code has not run"],"code":"rng = np.random.default_rng(42); rng.binomial(1,0.25,10000).mean()"});
                let body=json!({"id":"local-receipt","model":"fixture-model","choices":[{"index":0,"message":{"role":"assistant","content":answer.to_string()},"finish_reason":"stop"}],"usage":{"prompt_tokens":32,"completion_tokens":16,"total_tokens":48}}).to_string();
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )?;
            }
            Ok(())
        });
        let directory = tempfile::tempdir()?;
        let store = Arc::new(Store::open(directory.path().join("workspace"))?);
        let credentials = Arc::new(CredentialStore::new(directory.path().join("credentials"))?);
        let mut settings = store.settings()?;
        settings.providers.push(serde_json::from_value(json!({"id":"local","name":"local fixture","revision":1,"enabled":true,"protocol":"openai_chat_completions","base_url":format!("http://{address}"),"endpoint":null,"credential_ref":null,"auth_header":null,"models":[{"id":"fixture-model","identity":"fixture-model","capabilities":["json_object"]}],"models_endpoint":null,"anthropic_version":null}))?);
        store.save_settings("settings", settings)?;
        let draft = store.create_policy_draft(
            "draft",
            "theory_prompt",
            "candidate",
            "Use evidence and preserve limitations",
            None,
        )?;
        let id = draft["id"].as_str().unwrap();
        let engine = Engine::new(store.clone(), credentials)?;
        let model = ModelRef {
            provider_id: "local".into(),
            model: "fixture-model".into(),
        };
        let accepted = engine.start_policy_evaluation("start", id, None, model.clone())?;
        assert_eq!(accepted["status"], "queued");
        assert_eq!(
            engine.start_policy_evaluation("start", id, None, model)?["run_id"],
            accepted["run_id"]
        );
        let report = tokio::time::timeout(std::time::Duration::from_secs(15), async {
            loop {
                let value = engine.policy_evaluation_status(id).unwrap();
                if !matches!(value["status"].as_str(), Some("queued" | "running")) {
                    break value;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await?;
        assert_eq!(report["status"], "completed", "{report}");
        assert_eq!(report["verified_live"], true, "{report}");
        assert_eq!(report["summary"]["passed"], true, "{report}");
        assert_eq!(report["progress"]["completed"], 8);
        assert_eq!(report["tasks"][0]["candidate"]["usage"]["input_tokens"], 32);
        assert_eq!(
            store.promote_policy("promote", id, "local fixture verified")?["status"],
            "promoted"
        );
        server
            .join()
            .map_err(|_| anyhow::anyhow!("mock server panicked"))??;
        Ok(())
    }

    #[test]
    fn hashes_and_task_manifest_are_stable() {
        assert_eq!(
            hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(task_manifest(), task_manifest());
        assert_eq!(crate::context::retrieve_snapshot(&fixture(),tasks()[3].question,1024).value["records"].as_array().unwrap().iter().find(|r|r["ref"]["id"]=="SRC-ALPHA").unwrap()["ref"]["id"],"SRC-ALPHA");
    }
}
