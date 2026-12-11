use anyhow::{Context, Result, bail};
use haopaper_domain::{JudgmentProtocol, JudgmentProvider, request_url};
use reqwest::{Client, RequestBuilder, header::HeaderName};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

#[derive(Debug, Clone)]
pub struct JudgmentUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone)]
pub struct JudgmentResponse {
    pub endpoint: String,
    pub request: Value,
    pub raw: Value,
    pub answers: Value,
    pub requested_model: String,
    pub actual_model: Option<String>,
    pub upstream_provider: Option<String>,
    pub request_id: Option<String>,
    pub usage: JudgmentUsage,
    pub duration_ms: u64,
}

#[derive(Clone)]
pub struct StructuredJudgmentService {
    http: Client,
}

impl StructuredJudgmentService {
    pub fn new() -> Result<Self> {
        Self::with_proxy(None)
    }

    /// 以指定 HTTP 代理重建客户端（`http://host:port`；None 表示直连）。
    pub fn with_proxy(proxy_url: Option<&str>) -> Result<Self> {
        let mut builder = Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(120))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("HAOPaper/0.1 (structured judgment)");
        if let Some(url) = proxy_url.filter(|u| !u.trim().is_empty()) {
            builder = builder.proxy(
                reqwest::Proxy::all(url)?
                    .no_proxy(reqwest::NoProxy::from_string("localhost,127.0.0.1,::1")),
            );
        } else {
            builder = builder.no_proxy();
        }
        Ok(Self {
            http: builder.build()?,
        })
    }

    pub async fn evaluate(
        &self,
        provider: &JudgmentProvider,
        credential: Option<&str>,
        secret_headers: &BTreeMap<String, String>,
        state: Value,
        questions: BTreeMap<String, Value>,
    ) -> Result<JudgmentResponse> {
        if provider.protocol != JudgmentProtocol::LayaPredict {
            return self
                .evaluate_compat(provider, credential, secret_headers, state, questions)
                .await;
        }
        if !provider.enabled {
            bail!("Laya 服务已停用");
        }
        if provider.model.trim().is_empty() || questions.is_empty() {
            bail!("Laya 模型和判断题目不能为空");
        }
        let credential = credential
            .filter(|credential| !credential.trim().is_empty())
            .context("Laya API Key 未配置；请设置 local_API_KEY 或绑定密钥")?;
        if provider.credential_ref.is_some() && credential.is_empty() {
            bail!("Laya 凭据尚未绑定");
        }
        let endpoint = resolve_endpoint(
            &provider.base_url,
            provider
                .endpoint
                .as_deref()
                .unwrap_or(JudgmentProtocol::LayaPredict.endpoint()),
        )?;
        let mut question_map = Map::new();
        let mut question_types = BTreeMap::new();
        for (id, question) in questions {
            if id.trim().is_empty() || !question.is_object() {
                bail!("Laya 判断题目格式无效");
            }
            let question_type = question["type"]
                .as_str()
                .filter(|kind| ["noul", "choice", "score"].contains(kind))
                .context("Laya 判断类型必须是 noul、choice 或 score")?
                .to_owned();
            if question["instructions"].as_str().is_none_or(str::is_empty) {
                bail!("Laya 问题必须包含 instructions");
            }
            match question_type.as_str() {
                "noul" => {}
                "choice" => {
                    let options = question_criteria(&question)?;
                    if options.len() < 2 {
                        bail!("Laya choice 至少需要两个选项");
                    }
                }
                "score" => {
                    if question["criteria"]
                        .as_array()
                        .is_none_or(|levels| levels.len() < 2)
                    {
                        bail!("Laya score 至少需要两个有序等级");
                    }
                }
                _ => unreachable!(),
            }
            question_types.insert(id.clone(), question_type.clone());
            question_map.insert(id, question);
        }
        let request = json!({"model":provider.model,"state":state,"questions":question_map});

        let call = authenticate(
            self.http.post(&endpoint).json(&request),
            provider,
            Some(credential),
            secret_headers,
        )?;

        let started = Instant::now();
        let response = call
            .send()
            .await
            .map_err(|error| anyhow::anyhow!("Laya 请求失败：{}", error.without_url()))?;
        let status = response.status();
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let request_id = response
            .headers()
            .get("x-request-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let bytes = response.bytes().await.context("Laya 响应读取失败")?;
        let raw: Value = serde_json::from_slice(&bytes)
            .map_err(|_| anyhow::anyhow!("Laya 返回非 JSON 响应（HTTP {status}）"))?;
        if !status.is_success() {
            let message = raw["error"]["message"]
                .as_str()
                .or_else(|| raw["message"].as_str())
                .or_else(|| raw["error"].as_str())
                .unwrap_or("服务未提供错误说明");
            let retry_advice = if matches!(status.as_u16(), 429 | 529) {
                format!(
                    "；服务要求退避{}",
                    retry_after
                        .as_deref()
                        .map(|value| format!("，Retry-After: {value}"))
                        .unwrap_or_default()
                )
            } else {
                String::new()
            };
            bail!(
                "Laya 请求失败（HTTP {status}）：{}{}",
                message.chars().take(500).collect::<String>(),
                retry_advice
            );
        }
        if raw["object"] != "laya.decision" {
            bail!("Laya 响应 object 不匹配；预期 laya.decision");
        }
        let answers = raw
            .get("answers")
            .and_then(Value::as_object)
            .cloned()
            .context("Laya 响应缺少 answers 对象")?;
        if answers.len() != question_types.len() {
            bail!("Laya 返回的问题数量与请求不一致");
        }
        for (id, question_type) in &question_types {
            let answer = answers.get(id).context("Laya 响应缺少已请求问题的答案")?;
            let question = &request["questions"][id];
            if answer["type"] != question_type.as_str() {
                bail!("Laya {question_type} 响应类型不匹配");
            }
            match question_type.as_str() {
                "noul" => {
                    validate_noul(answer)?;
                }
                "choice" => {
                    let options = question_criteria(question)?;
                    let option_refs = options.iter().map(String::as_str).collect::<Vec<_>>();
                    validate_choice(answer, &option_refs)?;
                }
                "score" => {
                    validate_score(answer, question["criteria"].as_array().unwrap().len())?;
                }
                _ => unreachable!(),
            }
            validate_answer_metadata(answer)?;
        }
        let usage = &raw["usage"];
        Ok(JudgmentResponse {
            endpoint,
            request,
            raw: raw.clone(),
            answers: Value::Object(answers),
            requested_model: provider.model.clone(),
            actual_model: raw["model"].as_str().map(str::to_owned),
            upstream_provider: raw["provider"].as_str().map(str::to_owned).or_else(|| {
                raw.pointer("/provider_metadata/gateway/routing/finalProvider")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            }),
            request_id: raw["id"].as_str().map(str::to_owned).or(request_id),
            usage: JudgmentUsage {
                input_tokens: usage["input_tokens"].as_u64().unwrap_or(0),
                output_tokens: usage["output_tokens"].as_u64().unwrap_or(0),
            },
            duration_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
        })
    }

    async fn evaluate_compat(
        &self,
        provider: &JudgmentProvider,
        credential: Option<&str>,
        secret_headers: &BTreeMap<String, String>,
        state: Value,
        questions: BTreeMap<String, Value>,
    ) -> Result<JudgmentResponse> {
        if !provider.enabled {
            bail!("判断服务已停用");
        }
        if provider.model.trim().is_empty() || questions.is_empty() {
            bail!("判断模型和题目不能为空");
        }
        let endpoint_path = provider
            .endpoint
            .as_deref()
            .unwrap_or(provider.protocol.endpoint());
        let endpoint = resolve_endpoint(&provider.base_url, endpoint_path)?;
        let mut question_map = Map::new();
        let mut question_types = BTreeMap::new();
        for (id, mut question) in questions {
            if id.trim().is_empty() || !question.is_object() {
                bail!("判断题目格式无效");
            }
            let question_type = question["type"]
                .as_str()
                .filter(|kind| ["noul", "choice", "score"].contains(kind))
                .context("判断类型必须是 noul、choice 或 score")?
                .to_owned();
            if question["instructions"].as_str().is_none_or(str::is_empty) {
                bail!("判断题目必须包含 instructions");
            }
            if question_type == "noul" && question.get("criteria").is_none() {
                question["criteria"] = json!({
                    "true":"The condition described by the instructions holds.",
                    "false":"The condition described by the instructions does not hold."
                });
            }
            match question_type.as_str() {
                "noul" => {}
                "choice" if question_criteria(&question)?.len() >= 2 => {}
                "choice" => bail!("choice 至少需要两个选项"),
                "score"
                    if question["criteria"]
                        .as_array()
                        .is_some_and(|levels| levels.len() >= 2) => {}
                "score" => bail!("score 至少需要两个有序等级"),
                _ => unreachable!(),
            }
            question_types.insert(id.clone(), question_type.clone());
            if provider.protocol == JudgmentProtocol::VercelEvaluation && question_type == "noul" {
                question["type"] = json!("boolean");
            }
            question_map.insert(id, question);
        }
        let mut request = json!({"model":provider.model,"state":state,"questions":question_map});
        let mut gemini_keys = BTreeMap::new();
        let body = if provider.protocol == JudgmentProtocol::GeminiDecisions {
            // Gemini Decisions：共享输入用 Content 文本块（state 序列化），
            // 问题键须匹配 [A-Za-z0-9_-]+（≤64 字符），noul criteria 换官方键名。
            let mut mapped = serde_json::Map::new();
            let mut used = BTreeSet::new();
            let state_text = serde_json::to_string(&request["state"])?;
            for (id, mut question) in request["questions"].as_object().cloned().unwrap_or_default() {
                let mut key = sanitize_gemini_key(&id);
                let mut suffix = 0u32;
                while used.contains(&key) {
                    suffix += 1;
                    key = format!("{}_{suffix}", key.chars().take(60).collect::<String>());
                }
                used.insert(key.clone());
                gemini_keys.insert(key.clone(), id);
                if question["type"] == "noul" {
                    if let Some(criteria) = question.get_mut("criteria").and_then(Value::as_object_mut)
                    {
                        if let Some(true_description) = criteria.remove("true") {
                            criteria.insert("true_description".into(), true_description);
                        }
                        if let Some(false_description) = criteria.remove("false") {
                            criteria.insert("false_description".into(), false_description);
                        }
                    }
                }
                mapped.insert(key, question);
            }
            json!({
                "model": provider.model,
                "input": [{"type":"text","text": state_text}],
                "questions": mapped,
            })
        } else {
            request.clone()
        };
        match provider.protocol {
            JudgmentProtocol::VercelEvaluation if !provider.provider_options.is_empty() => {
                request["providerOptions"] = serde_json::to_value(&provider.provider_options)?;
            }
            JudgmentProtocol::OpenrouterDecisions => {
                let object = request.as_object_mut().context("判断请求无法编码")?;
                for (key, value) in &provider.provider_options {
                    if ["state", "model", "questions"].contains(&key.as_str()) {
                        bail!("OpenRouter 参数不能覆盖 state、model 或 questions");
                    }
                    object.insert(key.clone(), value.clone());
                }
            }
            _ => {}
        }
        let call = authenticate(
            self.http.post(&endpoint).json(&body),
            provider,
            credential,
            secret_headers,
        )?;
        let started = Instant::now();
        let response = call
            .send()
            .await
            .map_err(|error| anyhow::anyhow!("判断请求失败：{}", error.without_url()))?;
        let status = response.status();
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let request_id = response
            .headers()
            .get("x-request-id")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let bytes = response.bytes().await.context("判断响应读取失败")?;
        let raw: Value = serde_json::from_slice(&bytes)
            .map_err(|_| anyhow::anyhow!("判断服务返回非 JSON 响应（HTTP {status}）"))?;
        if !status.is_success() {
            let message = raw["error"]["message"]
                .as_str()
                .or_else(|| raw["message"].as_str())
                .or_else(|| raw["error"].as_str())
                .unwrap_or("服务未提供错误说明");
            let retry_advice = if matches!(status.as_u16(), 429 | 529) {
                format!(
                    "；服务要求退避{}",
                    retry_after
                        .as_deref()
                        .map(|value| format!("，Retry-After: {value}"))
                        .unwrap_or_default()
                )
            } else {
                String::new()
            };
            bail!(
                "判断请求失败（HTTP {status}）：{}{}",
                message.chars().take(500).collect::<String>(),
                retry_advice
            );
        }
        let mut answers = raw
            .get("answers")
            .and_then(Value::as_object)
            .cloned()
            .context("判断响应缺少 answers 对象")?;
        if provider.protocol == JudgmentProtocol::GeminiDecisions {
            for (sanitized, original) in &gemini_keys {
                if let Some(value) = answers.remove(sanitized) {
                    answers.insert(original.clone(), value);
                }
            }
        }
        if answers.len() != question_types.len() {
            bail!("判断响应的问题数量与请求不一致");
        }
        for (id, expected) in &question_types {
            let answer = answers
                .get_mut(id)
                .context("判断响应缺少已请求问题的答案")?;
            if provider.protocol == JudgmentProtocol::VercelEvaluation && expected == "noul" {
                if answer["type"] != "boolean" {
                    bail!("Vercel boolean 响应类型不符");
                }
                let probability = answer
                    .get("probability")
                    .and_then(Value::as_f64)
                    .context("Vercel boolean 响应缺少 probability")?;
                validate_probability(probability, "Vercel probability")?;
                answer["type"] = json!("noul");
                answer["noul"] = json!(probability);
            } else if provider.protocol == JudgmentProtocol::VercelEvaluation
                && answer.get("type").is_none()
            {
                answer["type"] = json!(expected);
            }
            if answer["type"] != expected.as_str() {
                bail!("判断服务 {expected} 响应类型不匹配");
            }
            match expected.as_str() {
                "noul" => {
                    validate_noul(answer)?;
                }
                "choice" => {
                    let options = question_criteria(&request["questions"][id])?;
                    let option_refs = options.iter().map(String::as_str).collect::<Vec<_>>();
                    validate_choice(answer, &option_refs)?;
                }
                "score" => {
                    let levels = request["questions"][id]["criteria"]
                        .as_array()
                        .context("score criteria 缺失")?
                        .len();
                    validate_score(answer, levels)?;
                }
                _ => unreachable!(),
            }
            validate_optional_answer_metadata(answer)?;
        }
        let usage = &raw["usage"];
        Ok(JudgmentResponse {
            endpoint,
            request,
            raw: raw.clone(),
            answers: Value::Object(answers),
            requested_model: provider.model.clone(),
            actual_model: raw["model"].as_str().map(str::to_owned),
            upstream_provider: raw["provider"].as_str().map(str::to_owned).or_else(|| {
                raw.pointer("/provider_metadata/gateway/routing/finalProvider")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            }),
            request_id: raw["id"].as_str().map(str::to_owned).or(request_id),
            usage: JudgmentUsage {
                input_tokens: usage["input_tokens"]
                    .as_u64()
                    .or_else(|| usage["inputTokens"].as_u64())
                    .or_else(|| usage["total_input_tokens"].as_u64())
                    .unwrap_or(0),
                output_tokens: usage["output_tokens"]
                    .as_u64()
                    .or_else(|| usage["outputTokens"].as_u64())
                    .or_else(|| usage["total_output_tokens"].as_u64())
                    .unwrap_or(0),
            },
            duration_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
        })
    }

    pub async fn probe(
        &self,
        provider: &JudgmentProvider,
        credential: Option<&str>,
        secret_headers: &BTreeMap<String, String>,
    ) -> Result<Value> {
        let response = self
            .evaluate(
                provider,
                credential,
                secret_headers,
                json!({"sample":"A study compares two estimators under the same noise model."}),
                BTreeMap::from([
                    (
                        "binary".into(),
                        noul_question("Is a direct empirical comparison described?"),
                    ),
                    (
                        "category".into(),
                        choice_question(
                            "Which evidence category best matches the state?",
                            [
                                ("method", "A method is described."),
                                ("result", "An empirical result is described."),
                                ("insufficient", "The state is insufficient to classify."),
                            ],
                        ),
                    ),
                    (
                        "relevance".into(),
                        score_question(
                            "Rate relevance to a study comparing estimators under equal assumptions.",
                            ["unrelated", "weakly related", "related", "strongly related"],
                        ),
                    ),
                ]),
            )
            .await?;
        let answers = &response.answers;
        validate_noul(&answers["binary"])?;
        validate_choice(&answers["category"], &["method", "result", "insufficient"])?;
        validate_score(&answers["relevance"], 4)?;
        Ok(json!({
            "passed": true,
            "endpoint": response.endpoint,
            "requested_model": response.requested_model,
            "actual_model": response.actual_model,
            "upstream_provider": response.upstream_provider,
            "request_id": response.request_id,
            "answers": response.answers,
            "raw": response.raw,
            "duration_ms": response.duration_ms,
            "usage": {"input_tokens":response.usage.input_tokens,"output_tokens":response.usage.output_tokens},
        }))
    }

    pub async fn discover_models(
        &self,
        provider: &JudgmentProvider,
        credential: Option<&str>,
        secret_headers: &BTreeMap<String, String>,
    ) -> Result<Vec<String>> {
        if provider.protocol == JudgmentProtocol::GeminiDecisions {
            // Decisions API 仅支持 gemini-decision-1：离线返回固定列表。
            return Ok(vec!["gemini-decision-1".to_string()]);
        }
        let path = provider
            .models_endpoint
            .as_deref()
            .unwrap_or(provider.protocol.models_endpoint());
        let endpoint = resolve_endpoint(&provider.base_url, path)?;
        let call = authenticate(
            self.http.get(&endpoint),
            provider,
            credential,
            secret_headers,
        )?;
        let response = call.send().await.map_err(|error| {
            anyhow::anyhow!("读取判断服务模型列表失败：{}", error.without_url())
        })?;
        let status = response.status();
        let raw: Value = response
            .json()
            .await
            .context("判断服务模型列表不是有效 JSON")?;
        if !status.is_success() {
            let message = raw["error"]["message"]
                .as_str()
                .or_else(|| raw["message"].as_str())
                .unwrap_or("服务未提供错误说明");
            bail!(
                "读取判断服务模型列表失败（HTTP {status}）：{}",
                message.chars().take(500).collect::<String>()
            );
        }
        let items = match provider.models_format.as_str() {
            "data" | "openrouter" => raw.get("data").and_then(Value::as_array),
            "models" | "typesafe" => raw.get("models").and_then(Value::as_array),
            _ => raw
                .get("data")
                .and_then(Value::as_array)
                .or_else(|| raw.get("models").and_then(Value::as_array)),
        }
        .context("判断服务模型列表格式无法识别")?;
        let models = items
            .iter()
            .filter_map(|item| {
                item.as_str()
                    .or_else(|| item["id"].as_str())
                    .or_else(|| item["name"].as_str())
                    .map(str::to_owned)
            })
            .collect::<Vec<_>>();
        if models.is_empty() {
            bail!("判断服务模型列表为空或格式不兼容");
        }
        Ok(models)
    }
}

fn authenticate(
    mut call: RequestBuilder,
    provider: &JudgmentProvider,
    credential: Option<&str>,
    secret_headers: &BTreeMap<String, String>,
) -> Result<RequestBuilder> {
    let credential = credential
        .filter(|credential| !credential.trim().is_empty())
        .context(if provider.protocol == JudgmentProtocol::LayaPredict {
            "Laya API Key 未配置；请设置 local_API_KEY 或绑定密钥"
        } else {
            "判断服务 API Key 未配置或未绑定"
        })?;
    if provider.protocol == JudgmentProtocol::LayaPredict {
        call = call.header(
            HeaderName::from_bytes(b"authorization")?,
            format!("Bearer {credential}"),
        );
    } else {
        let name = provider.auth_header.as_deref().unwrap_or("authorization");
        let value = if name.eq_ignore_ascii_case("authorization") {
            let scheme = if provider.auth_scheme.trim().is_empty() {
                "Bearer"
            } else {
                provider.auth_scheme.trim()
            };
            format!("{scheme} {credential}")
        } else {
            credential.to_owned()
        };
        call = call.header(HeaderName::from_bytes(name.as_bytes())?, value);
    }
    for (name, value) in &provider.extra_headers {
        call = call.header(HeaderName::from_bytes(name.as_bytes())?, value);
    }
    for (name, value) in secret_headers {
        call = call.header(HeaderName::from_bytes(name.as_bytes())?, value);
    }
    Ok(call)
}

pub fn noul_question(instructions: &str) -> Value {
    json!({"type":"noul","instructions":instructions})
}

fn question_criteria(question: &Value) -> Result<Vec<String>> {
    if let Some(criteria) = question["criteria"].as_object() {
        return Ok(criteria.keys().cloned().collect());
    }
    question["criteria"]
        .as_array()
        .context("choice criteria 必须是对象或数组")?
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .context("choice criteria 数组只能包含字符串")
        })
        .collect()
}

fn validate_answer_metadata(answer: &Value) -> Result<()> {
    let confidence = answer["confidence"]
        .as_f64()
        .context("Laya 答案缺少 confidence")?;
    validate_probability(confidence, "confidence")?;
    let action_probability = answer["action"]["act_probability"]
        .as_f64()
        .context("Laya 答案缺少 action.act_probability")?;
    validate_probability(action_probability, "action.act_probability")
}

fn validate_optional_answer_metadata(answer: &Value) -> Result<()> {
    if let Some(confidence) = answer.get("confidence").and_then(Value::as_f64) {
        validate_probability(confidence, "confidence")?;
    }
    if let Some(action_probability) = answer
        .pointer("/action/act_probability")
        .and_then(Value::as_f64)
    {
        validate_probability(action_probability, "action.act_probability")?;
    }
    Ok(())
}

fn resolve_endpoint(base: &str, endpoint: &str) -> Result<String> {
    if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
        Ok(request_url(endpoint, "")?)
    } else {
        Ok(request_url(base, endpoint)?)
    }
}

/// Gemini Decisions 问题键：`[A-Za-z0-9_-]+`，1–64 字符，字母开头。
fn sanitize_gemini_key(id: &str) -> String {
    let mut key: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if key.is_empty() || !key.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        key.insert(0, 'q');
    }
    key.chars().take(64).collect()
}

fn validate_probability(value: f64, label: &str) -> Result<()> {
    if !value.is_finite() || !(0.0..=1.0).contains(&value) {
        bail!("判断服务 {label} 超出 0 到 1 范围");
    }
    Ok(())
}

pub fn choice_question<'a>(
    instructions: &str,
    options: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Value {
    let criteria = options
        .into_iter()
        .map(|(name, description)| (name.to_owned(), json!(description)))
        .collect::<Map<_, _>>();
    json!({"type":"choice","instructions":instructions,"criteria":criteria})
}

pub fn score_question<'a>(instructions: &str, levels: impl IntoIterator<Item = &'a str>) -> Value {
    json!({"type":"score","instructions":instructions,"criteria":levels.into_iter().collect::<Vec<_>>()})
}

pub fn validate_noul(answer: &Value) -> Result<f64> {
    if answer["type"] != "noul" {
        bail!("noul 响应类型不符");
    }
    let value = answer["noul"].as_f64().context("noul 答案缺失")?;
    validate_probability(value, "noul")?;
    Ok(value)
}

pub fn validate_choice(
    answer: &Value,
    options: &[&str],
) -> Result<(String, BTreeMap<String, f64>)> {
    if answer["type"] != "choice" {
        bail!("choice 响应类型不符");
    }
    let chosen = answer["choice"].as_str().context("choice 答案缺失")?;
    if !options.contains(&chosen) {
        bail!("choice 返回了题目以外的选项");
    }
    let probabilities = probability_map(&answer["probabilities"])?;
    if options
        .iter()
        .any(|option| !probabilities.contains_key(*option))
        || probabilities.len() != options.len()
    {
        bail!("choice 概率分布与选项不一致");
    }
    validate_distribution(probabilities.values().copied())?;
    Ok((chosen.into(), probabilities))
}

pub fn validate_score(answer: &Value, levels: usize) -> Result<(f64, BTreeMap<String, f64>)> {
    if answer["type"] != "score" {
        bail!("score 响应类型不符");
    }
    let score = answer["score"].as_f64().context("score 答案缺失")?;
    if !score.is_finite() || score < 0.0 || score > (levels.saturating_sub(1)) as f64 {
        bail!("score 答案超出量表范围");
    }
    let probabilities = probability_map(&answer["probabilities"])?;
    if (0..levels).any(|index| !probabilities.contains_key(&index.to_string()))
        || probabilities.len() != levels
    {
        bail!("score 概率分布与量表等级不一致");
    }
    validate_distribution(probabilities.values().copied())?;
    Ok((score, probabilities))
}

fn probability_map(value: &Value) -> Result<BTreeMap<String, f64>> {
    value
        .as_object()
        .context("概率分布缺失")?
        .iter()
        .map(|(key, value)| {
            let probability = value.as_f64().context("概率格式无效")?;
            if !probability.is_finite() || !(0.0..=1.0).contains(&probability) {
                bail!("概率超出范围");
            }
            Ok((key.clone(), probability))
        })
        .collect()
}

fn validate_distribution(values: impl Iterator<Item = f64>) -> Result<()> {
    let total: f64 = values.sum();
    if (total - 1.0).abs() > 0.02 {
        bail!("概率分布之和不接近 1");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        http::{HeaderMap, StatusCode},
        routing::{get, post},
    };
    use std::{collections::BTreeMap, net::SocketAddr};

    fn provider(base_url: String, endpoint: &str) -> JudgmentProvider {
        JudgmentProvider {
            id: "laya".into(),
            name: "fixture".into(),
            revision: 2,
            enabled: true,
            protocol: JudgmentProtocol::LayaPredict,
            base_url,
            endpoint: Some(endpoint.into()),
            model: "fixture-model".into(),
            ..Default::default()
        }
    }

    async fn response(
        headers: HeaderMap,
        Json(request): Json<Value>,
    ) -> Result<Json<Value>, StatusCode> {
        if headers
            .get("authorization")
            .and_then(|value| value.to_str().ok())
            != Some("Bearer fixture-key")
            || request["model"] != "fixture-model"
        {
            return Err(StatusCode::UNAUTHORIZED);
        }
        let questions = request["questions"].as_object().unwrap();
        let vercel_shape = questions
            .values()
            .any(|question| question["type"] == "boolean");
        let mut answers = Map::new();
        for (id, question) in questions {
            let answer = match question["type"].as_str().unwrap() {
                "noul" => {
                    json!({"type":"noul","noul":0.7,"confidence":0.7,"action":{"act_probability":1.0}})
                }
                "boolean" => json!({"type":"boolean","probability":0.7}),
                "choice" => {
                    let keys = question_criteria(question).unwrap();
                    let probabilities = keys
                        .iter()
                        .enumerate()
                        .map(|(index, key)| {
                            (key.clone(), json!(if index == 0 { 1.0 } else { 0.0 }))
                        })
                        .collect::<Map<_, _>>();
                    if vercel_shape {
                        json!({"choice":keys[0],"probabilities":probabilities})
                    } else {
                        json!({"type":"choice","choice":keys[0],"probabilities":probabilities,"confidence":1.0,"action":{"act_probability":1.0}})
                    }
                }
                "score" => {
                    let levels = question["criteria"].as_array().unwrap();
                    let probabilities = levels
                        .iter()
                        .enumerate()
                        .map(|(index, _)| {
                            (index.to_string(), json!(if index == 0 { 1.0 } else { 0.0 }))
                        })
                        .collect::<Map<_, _>>();
                    if vercel_shape {
                        json!({"score":0.0,"probabilities":probabilities})
                    } else {
                        json!({"type":"score","score":0.0,"legend":levels.iter().enumerate().map(|(index,value)|(index.to_string(),value.clone())).collect::<Map<_,_>>(),"probabilities":probabilities,"confidence":1.0,"action":{"act_probability":1.0}})
                    }
                }
                _ => json!({"type":"invalid"}),
            };
            answers.insert(id.clone(), answer);
        }
        Ok(Json(
            json!({"object":"laya.decision","model":"fixture-actual","answers":answers,"usage":{"input_tokens":12,"output_tokens":0}}),
        ))
    }

    async fn models() -> Json<Value> {
        Json(json!({
            "object":"list",
            "data":[{"id":"laya-multilingual"},{"id":"laya"}],
            "models":[{"name":"jev-1.13.0"}]
        }))
    }

    async fn limited() -> (StatusCode, [(&'static str, &'static str); 1], Json<Value>) {
        (
            StatusCode::TOO_MANY_REQUESTS,
            [("retry-after", "2")],
            Json(json!({"error":{"message":"slow down"}})),
        )
    }

    async fn fixture() -> (String, tokio::task::JoinHandle<()>) {
        let app = Router::new()
            .route("/v1/laya/predict", post(response))
            .route("/v1/systemone", post(response))
            .route("/v1/evaluate", post(response))
            .route("/api/alpha/decisions", post(response))
            .route("/v1beta/decisions", post(response_gemini))
            .route("/v1/models", get(models))
            .route("/api/v1/models", get(models))
            .route("/limited/v1/laya/predict", post(limited));
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address: SocketAddr = socket.local_addr().unwrap();
        let task = tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
        (format!("http://{address}/v1"), task)
    }

    async fn response_gemini(
        headers: HeaderMap,
        Json(request): Json<Value>,
    ) -> Result<Json<Value>, StatusCode> {
        if headers
            .get("x-goog-api-key")
            .and_then(|value| value.to_str().ok())
            != Some("fixture-key")
            || request["model"] != "gemini-decision-1"
            || !request["input"].is_array()
        {
            return Err(StatusCode::UNAUTHORIZED);
        }
        let questions = request["questions"].as_object().unwrap();
        let mut answers = Map::new();
        for (id, question) in questions {
            let answer = match question["type"].as_str().unwrap() {
                "noul" => {
                    if let Some(criteria) = question.get("criteria") {
                        // 官方键名校验：发送端必须已完成 true/false → *_description 重命名。
                        if criteria.get("true_description").is_none()
                            || criteria.get("false_description").is_none()
                        {
                            return Err(StatusCode::BAD_REQUEST);
                        }
                    }
                    json!({"type":"noul","noul":0.7,"confidence":0.7})
                }
                "choice" => {
                    let keys = question_criteria(question).unwrap();
                    let probabilities = keys
                        .iter()
                        .enumerate()
                        .map(|(index, key)| {
                            (key.clone(), json!(if index == 0 { 1.0 } else { 0.0 }))
                        })
                        .collect::<Map<_, _>>();
                    json!({"type":"choice","choice":keys[0],"probabilities":probabilities,"confidence":1.0})
                }
                "score" => {
                    let levels = question["criteria"].as_array().unwrap();
                    let probabilities = levels
                        .iter()
                        .enumerate()
                        .map(|(index, _)| {
                            (index.to_string(), json!(if index == 0 { 1.0 } else { 0.0 }))
                        })
                        .collect::<Map<_, _>>();
                    json!({"type":"score","score":0.0,"legend":levels.iter().enumerate().map(|(index,value)|(index.to_string(),value.clone())).collect::<Map<_,_>>(),"probabilities":probabilities,"confidence":1.0})
                }
                _ => json!({"type":"invalid"}),
            };
            answers.insert(id.clone(), answer);
        }
        Ok(Json(json!({
            "answers": answers,
            "usage": {"total_input_tokens": 12, "total_output_tokens": 0}
        })))
    }

    #[tokio::test]
    async fn laya_request_uses_bearer_model_and_all_structured_question_types() {
        let (base, task) = fixture().await;
        let service = StructuredJudgmentService::new().unwrap();
        let response = service
            .evaluate(
                &provider(base, "laya/predict"),
                Some("fixture-key"),
                &BTreeMap::new(),
                json!({"sample":"research"}),
                BTreeMap::from([
                    (
                        "binary".into(),
                        noul_question("Does this describe a result?"),
                    ),
                    (
                        "category".into(),
                        choice_question(
                            "Which category fits?",
                            [("method", "Method"), ("result", "Result")],
                        ),
                    ),
                    (
                        "relevance".into(),
                        score_question("Rate relevance.", ["low", "medium", "high"]),
                    ),
                ]),
            )
            .await
            .unwrap();
        assert!(response.endpoint.ends_with("/v1/laya/predict"));
        assert_eq!(response.request["model"], "fixture-model");
        assert_eq!(
            response.request["questions"]["binary"].get("criteria"),
            None
        );
        assert_eq!(response.answers["binary"]["type"], "noul");
        assert_eq!(response.answers["category"]["type"], "choice");
        assert_eq!(response.answers["relevance"]["type"], "score");
        assert_eq!(response.usage.input_tokens, 12);
        assert_eq!(response.usage.output_tokens, 0);
        assert_eq!(response.actual_model.as_deref(), Some("fixture-actual"));
        task.abort();
    }

    #[tokio::test]
    async fn capability_probe_checks_noul_choice_and_score_in_one_call() {
        let (base, task) = fixture().await;
        let service = StructuredJudgmentService::new().unwrap();
        let result = service
            .probe(
                &provider(base, "laya/predict"),
                Some("fixture-key"),
                &BTreeMap::new(),
            )
            .await
            .unwrap();
        assert_eq!(result["passed"], true);
        assert_eq!(result["actual_model"], "fixture-actual");
        assert_eq!(result["usage"]["output_tokens"], 0);
        task.abort();
    }

    #[tokio::test]
    async fn jev_systemone_keeps_its_native_request_protocol() {
        let (base, task) = fixture().await;
        let service = StructuredJudgmentService::new().unwrap();
        let mut config = provider(base, "v1/systemone");
        config.protocol = JudgmentProtocol::TypesafeSystemone;
        config.preset = "typesafe_official".into();
        let result = service
            .evaluate(
                &config,
                Some("fixture-key"),
                &BTreeMap::new(),
                json!({"sample":"research"}),
                BTreeMap::from([("binary".into(), noul_question("Is a comparison described?"))]),
            )
            .await
            .unwrap();
        assert!(result.endpoint.ends_with("/v1/systemone"));
        assert_eq!(result.request["questions"]["binary"]["type"], "noul");
        assert!(result.request["questions"]["binary"]["criteria"].is_object());
        assert_eq!(result.answers["binary"]["type"], "noul");
        task.abort();
    }

    #[tokio::test]
    async fn gemini_decisions_uses_official_request_shape_and_remaps_keys() {
        let (base, task) = fixture().await;
        let root = base.trim_end_matches("/v1").to_owned();
        let service = StructuredJudgmentService::new().unwrap();
        let mut config = provider(root, "v1beta/decisions");
        config.protocol = JudgmentProtocol::GeminiDecisions;
        config.model = "gemini-decision-1".into();
        config.auth_header = Some("x-goog-api-key".into());
        let result = service
            .evaluate(
                &config,
                Some("fixture-key"),
                &BTreeMap::new(),
                json!({"sample":"research"}),
                BTreeMap::from([
                    (
                        "binary".into(),
                        noul_question("Is a direct comparison described?"),
                    ),
                    (
                        "category".into(),
                        choice_question(
                            "Which evidence category fits?",
                            [("method", "Method"), ("result", "Result")],
                        ),
                    ),
                    ("我的-问题".into(), score_question("Rate relevance.", ["low", "high"])),
                ]),
            )
            .await
            .unwrap();
        assert!(result.endpoint.ends_with("/v1beta/decisions"));
        // 官方请求形状：mock 只在 input 为 Content 数组且问题键被清洗时回 200；
        // raw.answers 按清洗后的键返回，校验键名均匹配 [A-Za-z0-9_-]+。
        let gemini_question = result.raw["answers"].as_object().unwrap();
        assert!(gemini_question.keys().all(|key| {
            key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        }));
        // request 镜像保留原始问题（noul criteria 仍是 true/false），答案按原键映射回来。
        assert!(result.request["questions"]["binary"]["criteria"]["true"].is_string());
        assert_eq!(result.answers["binary"]["type"], "noul");
        assert_eq!(validate_noul(&result.answers["binary"]).unwrap(), 0.7);
        assert_eq!(result.answers["category"]["type"], "choice");
        assert_eq!(result.answers["我的-问题"]["type"], "score");
        // usage 采用官方 total_input_tokens 键。
        assert_eq!(result.usage.input_tokens, 12);
        assert_eq!(result.usage.output_tokens, 0);
        task.abort();
    }

    #[tokio::test]
    async fn jev_vercel_evaluation_maps_noul_to_boolean() {
        let (base, task) = fixture().await;
        let service = StructuredJudgmentService::new().unwrap();
        let mut config = provider(base, "v1/evaluate");
        config.protocol = JudgmentProtocol::VercelEvaluation;
        config.preset = "vercel_evaluation".into();
        let result = service
            .evaluate(
                &config,
                Some("fixture-key"),
                &BTreeMap::new(),
                json!({"sample":"research"}),
                BTreeMap::from([("binary".into(), noul_question("Is a comparison described?"))]),
            )
            .await
            .unwrap();
        assert!(result.endpoint.ends_with("/v1/evaluate"));
        assert_eq!(result.request["questions"]["binary"]["type"], "boolean");
        assert_eq!(result.answers["binary"]["type"], "noul");
        assert_eq!(validate_noul(&result.answers["binary"]).unwrap(), 0.7);
        task.abort();
    }

    #[tokio::test]
    async fn jev_compatible_protocols_all_probe_noul_choice_and_score() {
        let (base, task) = fixture().await;
        let root = base.trim_end_matches("/v1").to_owned();
        let service = StructuredJudgmentService::new().unwrap();
        let configs = [
            (
                JudgmentProtocol::TypesafeSystemone,
                provider(base.clone(), "v1/systemone"),
            ),
            (
                JudgmentProtocol::VercelEvaluation,
                provider(base, "v1/evaluate"),
            ),
            (
                JudgmentProtocol::OpenrouterDecisions,
                provider(root, "api/alpha/decisions"),
            ),
        ];
        for (protocol, mut config) in configs {
            config.protocol = protocol;
            let result = service
                .probe(&config, Some("fixture-key"), &BTreeMap::new())
                .await
                .unwrap();
            assert_eq!(result["passed"], true, "{protocol:?}");
            if protocol == JudgmentProtocol::VercelEvaluation {
                assert_eq!(result["raw"]["answers"]["category"].get("type"), None);
                assert_eq!(result["answers"]["category"]["type"], "choice");
                assert_eq!(result["answers"]["relevance"]["type"], "score");
            }
        }
        task.abort();
    }

    #[tokio::test]
    async fn jev_openrouter_decisions_uses_its_endpoint_and_provider_options() {
        let (base, task) = fixture().await;
        let root = base.trim_end_matches("/v1").to_owned();
        let service = StructuredJudgmentService::new().unwrap();
        let mut config = provider(root, "api/alpha/decisions");
        config.protocol = JudgmentProtocol::OpenrouterDecisions;
        config.preset = "openrouter_decisions".into();
        config.provider_options.insert(
            "provider".into(),
            json!({"order":["fixture"],"allow_fallbacks":false}),
        );
        let result = service
            .evaluate(
                &config,
                Some("fixture-key"),
                &BTreeMap::new(),
                json!({"sample":"research"}),
                BTreeMap::from([(
                    "category".into(),
                    choice_question(
                        "Which category fits?",
                        [("method", "Method"), ("result", "Result")],
                    ),
                )]),
            )
            .await
            .unwrap();
        assert!(result.endpoint.ends_with("/api/alpha/decisions"));
        assert_eq!(result.request["provider"]["allow_fallbacks"], false);
        assert_eq!(result.answers["category"]["type"], "choice");
        task.abort();
    }

    #[tokio::test]
    async fn jev_models_discovery_uses_protocol_specific_route_and_data_shape() {
        let (base, task) = fixture().await;
        let root = base.trim_end_matches("/v1").to_owned();
        let service = StructuredJudgmentService::new().unwrap();
        let mut typesafe = provider(base.clone(), "v1/systemone");
        typesafe.protocol = JudgmentProtocol::TypesafeSystemone;
        typesafe.models_format = "typesafe".into();
        assert_eq!(
            service
                .discover_models(&typesafe, Some("fixture-key"), &BTreeMap::new())
                .await
                .unwrap(),
            vec!["jev-1.13.0"]
        );
        let mut config = provider(root, "api/alpha/decisions");
        config.protocol = JudgmentProtocol::OpenrouterDecisions;
        config.models_format = "openrouter".into();
        assert_eq!(
            service
                .discover_models(&config, Some("fixture-key"), &BTreeMap::new())
                .await
                .unwrap(),
            vec!["laya-multilingual", "laya"]
        );
        assert_eq!(
            JudgmentProtocol::TypesafeSystemone.models_endpoint(),
            "v1/models"
        );
        assert_eq!(
            JudgmentProtocol::OpenrouterDecisions.models_endpoint(),
            "api/v1/models"
        );
        task.abort();
    }

    #[tokio::test]
    async fn discovers_models_from_laya_openai_compatible_data_list() {
        let (base, task) = fixture().await;
        let service = StructuredJudgmentService::new().unwrap();
        let mut config = provider(base, "laya/predict");
        config.credential_ref = Some("laya-key".into());
        assert_eq!(
            service
                .discover_models(&config, Some("fixture-key"), &BTreeMap::new())
                .await
                .unwrap(),
            vec!["laya-multilingual", "laya"]
        );
        task.abort();
    }

    #[tokio::test]
    async fn rate_limit_errors_surface_retry_after_without_retrying() {
        let (base, task) = fixture().await;
        let service = StructuredJudgmentService::new().unwrap();
        let config = provider(
            format!("{}/limited/v1", base.trim_end_matches("/v1")),
            "laya/predict",
        );
        let error = service
            .evaluate(
                &config,
                Some("fixture-key"),
                &BTreeMap::new(),
                json!({"sample":"study"}),
                BTreeMap::from([("binary".into(), noul_question("Is it relevant?"))]),
            )
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("HTTP 429"));
        assert!(error.contains("Retry-After: 2"));
        task.abort();
    }

    #[test]
    fn validates_probability_distributions_and_score_bounds() {
        assert!(validate_choice(
            &json!({"type":"choice","choice":"a","probabilities":{"a":0.7,"b":0.3},"confidence":0.5}),
            &["a", "b"]
        ).is_ok());
        assert!(
            validate_choice(
                &json!({"type":"choice","choice":"other","probabilities":{"a":0.7,"b":0.3}}),
                &["a", "b"]
            )
            .is_err()
        );
        assert!(
            validate_score(
                &json!({"type":"score","score":1.5,"probabilities":{"0":0.2,"1":0.3,"2":0.5}}),
                3
            )
            .is_ok()
        );
        assert!(
            validate_score(
                &json!({"type":"score","score":3.0,"probabilities":{"0":0.2,"1":0.3,"2":0.5}}),
                3
            )
            .is_err()
        );
    }
}
