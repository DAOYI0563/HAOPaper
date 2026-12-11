mod probe;
mod protocol;
pub use probe::*;
mod stream;
pub use protocol::*;
pub use stream::*;

use futures_util::StreamExt;
use haopaper_domain::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    pub content: Vec<Content>,
}

impl Message {
    pub fn text(role: &str, text: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            content: vec![Content::Text { text: text.into() }],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Content {
    Text {
        text: String,
    },
    Image {
        url: String,
        media_type: Option<String>,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: Value,
    },
    ToolResult {
        call_id: String,
        content: String,
        is_error: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelRequest {
    pub messages: Vec<Message>,
    pub system: String,
    pub tools: Vec<ToolDefinition>,
    pub stream: bool,
    /// Prefer JSON mode only when this model's configured capabilities support it.
    #[serde(default)]
    pub json_output: bool,
    pub json_schema: Option<Value>,
    pub parameters: BTreeMap<String, Value>,
    /// Native continuation is valid only for this exact provider/protocol/model.
    pub native_continuation: Option<NativeContinuation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeContinuation {
    pub provider_id: String,
    pub protocol: ModelProtocol,
    pub model: String,
    pub response_id: Option<String>,
    pub blocks: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelOutput {
    #[serde(default)]
    pub trace_id: Option<String>,
    #[serde(default)]
    pub identity: Option<String>,
    pub text: String,
    pub tools: Vec<ToolCall>,
    pub model: Option<String>,
    pub response_id: Option<String>,
    pub request_id: Option<String>,
    pub stop_reason: Option<String>,
    pub complete: bool,
    #[serde(default)]
    pub streamed: Option<bool>,
    pub usage: Usage,
    pub native: Vec<Value>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum StreamEvent {
    Text(String),
    ToolArguments { index: u64, fragment: String },
    Usage(Usage),
    Finished,
    Error(String),
}

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct GatewayError {
    pub message: String,
    pub unknown: bool,
    pub retryable: bool,
    pub status: Option<u16>,
    pub partial: Box<ModelOutput>,
    pub retry_after_seconds: Option<u64>,
}

impl GatewayError {
    pub fn config(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            unknown: false,
            retryable: false,
            status: None,
            partial: Box::default(),
            retry_after_seconds: None,
        }
    }
}

#[derive(Clone)]
pub struct ModelGateway {
    client: reqwest::Client,
}

impl ModelGateway {
    pub fn new() -> anyhow::Result<Self> {
        Self::with_proxy(None)
    }

    /// 以指定 HTTP 代理重建客户端（`http://host:port`；None 表示直连）。
    pub fn with_proxy(proxy_url: Option<&str>) -> anyhow::Result<Self> {
        let mut builder = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            // 大型上下文（全量记录重排、理论推导）单次生成常超过 3 分钟；完整仿真代码约 5.5 万输出 token，
            // 提供方排队或慢速流式时 600s 会被误判为连接失败并触发整段重试。
            .read_timeout(Duration::from_secs(1800))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("HAOPaper/0.1");
        if let Some(url) = proxy_url.filter(|u| !u.trim().is_empty()) {
            builder = builder.proxy(
                reqwest::Proxy::all(url)?
                    .no_proxy(reqwest::NoProxy::from_string("localhost,127.0.0.1,::1")),
            );
        } else {
            builder = builder.no_proxy();
        }
        Ok(Self {
            client: builder.build()?,
        })
    }

    pub async fn call<F>(
        &self,
        provider: &ModelProvider,
        model: &ModelDefinition,
        request: &ModelRequest,
        secret: Option<&str>,
        secret_headers: &BTreeMap<String, String>,
        mut on_event: F,
    ) -> Result<ModelOutput, GatewayError>
    where
        F: FnMut(StreamEvent),
    {
        if !provider.enabled {
            return Err(GatewayError::config("提供商已停用"));
        }
        let url = request_url(
            &provider.base_url,
            provider
                .endpoint
                .as_deref()
                .unwrap_or(provider.protocol.endpoint()),
        )
        .map_err(|e| GatewayError::config(e.message))?;
        let body = build_request(provider, model, request)
            .map_err(|e| GatewayError::config(e.to_string()))?;
        let mut call = self.client.post(url).json(&body);
        call = authenticate(call, provider, secret, secret_headers)?;
        let started = Instant::now();
        let response = call.send().await.map_err(|e| {
            // A connect/build failure never delivered the request, so the call
            // is known to have no effect and can be retried like a transient
            // error instead of poisoning the task as UNKNOWN.
            let connect_phase = e.is_connect() || e.is_builder();
            GatewayError {
                message: format!("模型连接失败：{}", e.without_url()),
                unknown: !connect_phase,
                retryable: true,
                status: None,
                partial: Box::default(),
                retry_after_seconds: None,
            }
        })?;
        let status = response.status();
        let request_id = response
            .headers()
            .get("x-request-id")
            .or_else(|| response.headers().get("request-id"))
            .and_then(|h| h.to_str().ok())
            .map(Into::into);
        if !status.is_success() {
            let retry_after_seconds = response
                .headers()
                .get("retry-after")
                .and_then(|h| h.to_str().ok())
                .and_then(|h| h.parse().ok());
            // Do not persist provider error bodies: gateways may echo authentication headers.
            let message = match status.as_u16() {
                401 | 403 => "认证或权限检查失败",
                404 => "请求端点或模型不存在",
                429 => "服务暂时限流",
                400 | 422 => "请求参数或模型能力不匹配",
                500..=599 => "提供商服务暂不可用",
                300..=399 => "服务重定向已停止，请配置最终服务地址",
                _ => "服务拒绝请求",
            };
            return Err(GatewayError {
                message: format!("{message}（HTTP {status}）"),
                unknown: false,
                retryable: status.as_u16() == 429 || status.is_server_error(),
                status: Some(status.as_u16()),
                partial: Box::default(),
                retry_after_seconds,
            });
        }
        let is_sse = response
            .headers()
            .get("content-type")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|v| v.contains("text/event-stream"));
        let mut output = if is_sse {
            let mut decoder = SseDecoder::default();
            let mut accumulator = StreamAccumulator::new(provider.protocol);
            let mut bytes = response.bytes_stream();
            while let Some(chunk) = bytes.next().await {
                let chunk = chunk.map_err(|e| GatewayError {
                    message: format!("模型响应中断：{}", e.without_url()),
                    unknown: true,
                    retryable: true,
                    status: None,
                    partial: Box::new(accumulator.partial()),
                    retry_after_seconds: None,
                })?;
                let frames = decoder
                    .push(&chunk)
                    .map_err(|e| GatewayError::config(e.to_string()))?;
                for frame in frames {
                    for event in accumulator.accept(&frame).map_err(|e| GatewayError {
                        message: e.to_string(),
                        unknown: false,
                        retryable: false,
                        status: None,
                        partial: Box::new(accumulator.partial()),
                        retry_after_seconds: None,
                    })? {
                        on_event(event);
                    }
                }
            }
            if decoder.has_unfinished_data() {
                return Err(GatewayError {
                    message: "模型数据流在完整事件结束前断开".into(),
                    unknown: true,
                    retryable: true,
                    status: None,
                    partial: Box::new(accumulator.partial()),
                    retry_after_seconds: None,
                });
            }
            accumulator.finish().map_err(|partial| GatewayError {
                message: "未收到有效完成事件，已保存部分响应".into(),
                unknown: true,
                retryable: true,
                status: None,
                partial: Box::new(partial),
                retry_after_seconds: None,
            })?
        } else {
            let raw: Value = response.json().await.map_err(|e| GatewayError {
                message: format!("模型响应不是完整 JSON：{}", e.without_url()),
                unknown: true,
                retryable: false,
                status: None,
                partial: Box::default(),
                retry_after_seconds: None,
            })?;
            if let Some(error) = raw.get("error").filter(|value| !value.is_null()) {
                let code = error
                    .get("code")
                    .or_else(|| error.get("type"))
                    .and_then(Value::as_str)
                    .unwrap_or("provider_error")
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .take(80)
                    .collect::<String>();
                let lower = code.to_ascii_lowercase();
                let retryable = code == "provider_error"
                    || [
                        "rate",
                        "limit",
                        "overload",
                        "server",
                        "timeout",
                        "tempor",
                        "stream",
                        "read",
                        "cooldown",
                        "busy",
                        "unavailable",
                    ]
                    .iter()
                    .any(|part| lower.contains(part));
                return Err(GatewayError {
                    message: format!("提供商返回错误对象（{code}）"),
                    unknown: false,
                    retryable,
                    status: Some(status.as_u16()),
                    partial: Box::default(),
                    retry_after_seconds: if retryable { Some(60) } else { None },
                });
            }
            parse_response(provider.protocol, raw)
                .map_err(|e| GatewayError::config(e.to_string()))?
        };
        output.request_id = request_id;
        output.streamed = Some(is_sse);
        output.duration_ms = started.elapsed().as_millis() as u64;
        output.usage.model_calls = 1;
        if !output.complete {
            return Err(GatewayError {
                message: format!(
                    "模型输出未完成：{}",
                    output.stop_reason.as_deref().unwrap_or("缺少结束状态")
                ),
                unknown: false,
                retryable: false,
                status: None,
                partial: Box::new(output),
                retry_after_seconds: None,
            });
        }
        Ok(output)
    }

    pub async fn models(
        &self,
        provider: &ModelProvider,
        secret: Option<&str>,
        secret_headers: &BTreeMap<String, String>,
    ) -> Result<Vec<String>, GatewayError> {
        let endpoint = provider.models_endpoint.as_deref().unwrap_or("v1/models");
        let url = request_url(&provider.base_url, endpoint)
            .map_err(|e| GatewayError::config(e.message))?;
        let response = authenticate(self.client.get(url), provider, secret, secret_headers)?
            .send()
            .await
            .map_err(|e| GatewayError::config(format!("无法获取模型列表：{}", e.without_url())))?;
        if !response.status().is_success() {
            return Err(GatewayError::config(format!(
                "模型列表接口返回 {}，仍可手动填写模型标识",
                response.status()
            )));
        }
        let raw: Value = response
            .json()
            .await
            .map_err(|e| GatewayError::config(e.without_url().to_string()))?;
        let list = raw
            .get("data")
            .or_else(|| raw.get("models"))
            .unwrap_or(&raw)
            .as_array()
            .ok_or_else(|| GatewayError::config("模型列表格式不兼容，请手动填写模型标识"))?;
        Ok(list
            .iter()
            .filter_map(|v| {
                v.as_str()
                    .or_else(|| v.get("id").and_then(Value::as_str))
                    .or_else(|| v.get("name").and_then(Value::as_str))
            })
            .map(Into::into)
            .collect())
    }

    /// 划词翻译：单轮 Chat 调用，返回纯译文。
    pub async fn translate(
        &self,
        provider: &ModelProvider,
        model: &ModelDefinition,
        text: &str,
        target: &str,
        secret: Option<&str>,
        secret_headers: &BTreeMap<String, String>,
    ) -> Result<String, GatewayError> {
        if text.trim().is_empty() {
            return Err(GatewayError::config("翻译文本为空"));
        }
        if target.trim().is_empty() {
            return Err(GatewayError::config("目标语言为空"));
        }
        let output = self
            .call(
                provider,
                model,
                &translate_request(text, target),
                secret,
                secret_headers,
                |_| {},
            )
            .await?;
        let translation = output.text.trim();
        if translation.is_empty() {
            return Err(GatewayError::config("翻译结果为空，请检查模型配置"));
        }
        Ok(translation.to_string())
    }
}

/// 划词翻译请求模板：单轮 Chat，只输出译文本身。
pub fn translate_request(text: &str, target: &str) -> ModelRequest {
    ModelRequest {
        system: format!(
            "你是严谨的学术翻译。把用户给出的文本翻译为{target}。只输出译文本身，不要任何解释、注释或引号；公式、变量与引文保持原样。"
        ),
        messages: vec![Message::text("user", text)],
        stream: false,
        ..Default::default()
    }
}

fn authenticate(
    mut call: reqwest::RequestBuilder,
    provider: &ModelProvider,
    secret: Option<&str>,
    secret_headers: &BTreeMap<String, String>,
) -> Result<reqwest::RequestBuilder, GatewayError> {
    if provider.credential_ref.is_some() && secret.is_none() {
        return Err(GatewayError::config("提供商凭据尚未绑定"));
    }
    if let Some(secret) = secret {
        let header = provider.auth_header.as_deref().unwrap_or(
            if provider.protocol == ModelProtocol::AnthropicMessages {
                "x-api-key"
            } else {
                "authorization"
            },
        );
        let value = if header.eq_ignore_ascii_case("authorization") {
            format!("Bearer {secret}")
        } else {
            secret.to_owned()
        };
        call = call.header(header, value);
    }
    if provider.protocol == ModelProtocol::AnthropicMessages {
        call = call.header(
            "anthropic-version",
            provider
                .anthropic_version
                .as_deref()
                .unwrap_or("2023-06-01"),
        );
    }
    for (name, value) in &provider.extra_headers {
        call = call.header(name, value);
    }
    for (name, value) in secret_headers {
        call = call.header(name, value);
    }
    Ok(call)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_connect_phase_failure_is_known_and_retryable() {
        let gateway = ModelGateway::new().unwrap();
        let provider: ModelProvider = serde_json::from_value(serde_json::json!({
            "id":"offline","name":"offline","revision":1,"enabled":true,"protocol":"openai_chat_completions",
            "base_url":"http://127.0.0.1:1","endpoint":null,"credential_ref":null,"auth_header":null,
            "models":[{"id":"m","identity":"m"}],"models_endpoint":null,"anthropic_version":null
        })).unwrap();
        let model = provider.models[0].clone();
        let error = gateway
            .call(&provider, &model, &ModelRequest::default(), None, &BTreeMap::new(), |_| {})
            .await
            .unwrap_err();
        assert!(!error.unknown, "connect failures never sent the request: {}", error.message);
        assert!(error.retryable);
    }

    #[tokio::test]
    async fn localhost_bypasses_configured_proxy() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = socket.read(&mut buf).await;
            let body = r#"{"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}]}"#;
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(reply.as_bytes()).await.unwrap();
        });
        let gateway = ModelGateway::with_proxy(Some("http://127.0.0.1:1")).unwrap();
        let provider: ModelProvider = serde_json::from_value(serde_json::json!({
            "id":"local","name":"local","revision":1,"enabled":true,"protocol":"openai_chat_completions",
            "base_url":format!("http://{addr}/v1"),"endpoint":null,"credential_ref":null,"auth_header":null,
            "models":[{"id":"m","identity":"m"}],"models_endpoint":null,"anthropic_version":null
        })).unwrap();
        let model = provider.models[0].clone();
        let output = gateway
            .call(&provider, &model, &ModelRequest::default(), None, &BTreeMap::new(), |_| {})
            .await
            .unwrap();
        assert_eq!(output.text, "ok");
        server.await.unwrap();
    }

    #[test]
    fn translate_request_prompts_pure_translation() {
        let request = translate_request("Attention is all you need.", "中文");
        assert!(!request.stream);
        assert!(request.system.contains("中文"));
        assert!(request.system.contains("只输出译文"));
        assert_eq!(request.messages.len(), 1);
        let Message { content, .. } = &request.messages[0];
        match &content[0] {
            Content::Text { text } => assert_eq!(text, "Attention is all you need."),
            other => panic!("expected text content, got {other:?}"),
        }
    }
}
