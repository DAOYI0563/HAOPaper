use crate::*;
use anyhow::{Context, Result, bail};
use haopaper_domain::*;
use serde_json::{Value, json};

pub fn build_request(
    provider: &ModelProvider,
    model: &ModelDefinition,
    request: &ModelRequest,
) -> Result<Value> {
    let mut body = json!({"model":model.id,"stream":request.stream});
    for (key, value) in model.parameters.iter().chain(&request.parameters) {
        if [
            "model",
            "messages",
            "input",
            "instructions",
            "system",
            "tools",
            "stream",
            "previous_response_id",
            "api_key",
        ]
        .contains(&key.as_str())
        {
            bail!("参数 {key} 必须由协议适配器管理");
        }
        body[key] = value.clone();
    }
    match provider.protocol {
        ModelProtocol::OpenaiChatCompletions => {
            let mut messages = vec![];
            if !request.system.is_empty() {
                messages.push(json!({"role":"system","content":request.system}));
            }
            for message in &request.messages {
                let mut blocks = vec![];
                let mut calls = vec![];
                for content in &message.content {
                    match content {
                        Content::Text{text}=>blocks.push(json!({"type":"text","text":text})),
                        Content::Image{url,..}=>blocks.push(json!({"type":"image_url","image_url":{"url":url}})),
                        Content::ToolCall{id,name,arguments}=>calls.push(json!({"id":id,"type":"function","function":{"name":name,"arguments":arguments.to_string()}})),
                        Content::ToolResult{call_id,content,..}=>messages.push(json!({"role":"tool","tool_call_id":call_id,"content":content})),
                    }
                }
                if !blocks.is_empty() || !calls.is_empty() {
                    let mut m = json!({"role":message.role,"content":if blocks.is_empty(){Value::Null}else{Value::Array(blocks)}});
                    if !calls.is_empty() {
                        m["tool_calls"] = Value::Array(calls);
                    }
                    messages.push(m);
                }
            }
            body["messages"] = Value::Array(messages);
            if !request.tools.is_empty() {
                body["tools"]=json!(request.tools.iter().map(|t|json!({"type":"function","function":{"name":t.name,"description":t.description,"parameters":t.parameters}})).collect::<Vec<_>>());
            }
            if let Some(schema) = &request.json_schema {
                body["response_format"] = json!({"type":"json_schema","json_schema":{"name":"research_output","strict":true,"schema":schema}});
            } else if request.json_output && model.capabilities.contains("json_object") {
                body["response_format"] = json!({"type":"json_object"});
            }
            if request.stream && model.capabilities.contains("stream_usage") {
                body["stream_options"] = json!({"include_usage":true});
            }
        }
        ModelProtocol::OpenaiResponses => {
            body["instructions"] = json!(request.system);
            let mut input = vec![];
            let native = matching_native(provider, model, request);
            let boundary = native
                .filter(|n| n.response_id.is_some())
                .and_then(|native| {
                    request
                        .messages
                        .iter()
                        .rposition(|message| native_tool_turn(message, native, provider.protocol))
                });
            for (index, message) in request.messages.iter().enumerate() {
                if boundary.is_some_and(|boundary| index <= boundary) {
                    continue;
                }
                if let Some(native) = native.filter(|n| {
                    n.response_id.is_none() && native_tool_turn(message, n, provider.protocol)
                }) {
                    input.extend(native.blocks.clone());
                    continue;
                }
                let mut blocks = vec![];
                for content in &message.content {
                    match content {
                        Content::Text{text}=>blocks.push(json!({"type":if message.role=="assistant"{"output_text"}else{"input_text"},"text":text})),
                        Content::Image{url,..}=>blocks.push(json!({"type":"input_image","image_url":url})),
                        Content::ToolCall{id,name,arguments}=>input.push(json!({"type":"function_call","call_id":id,"name":name,"arguments":arguments.to_string()})),
                        Content::ToolResult{call_id,content,..}=>input.push(json!({"type":"function_call_output","call_id":call_id,"output":content})),
                    }
                }
                if !blocks.is_empty() {
                    input.push(json!({"role":message.role,"content":blocks}));
                }
            }
            if let Some(native) = native {
                if let Some(id) = &native.response_id {
                    body["previous_response_id"] = json!(id);
                }
            }
            body["input"] = Value::Array(input);
            if !request.tools.is_empty() {
                body["tools"]=json!(request.tools.iter().map(|t|json!({"type":"function","name":t.name,"description":t.description,"parameters":t.parameters})).collect::<Vec<_>>());
            }
            if let Some(schema) = &request.json_schema {
                body["text"] = json!({"format":{"type":"json_schema","name":"research_output","strict":true,"schema":schema}});
            } else if request.json_output && model.capabilities.contains("json_object") {
                body["text"] = json!({"format":{"type":"json_object"}});
            }
        }
        ModelProtocol::AnthropicMessages => {
            body["system"] = json!(request.system);
            if body.get("max_tokens").is_none() {
                body["max_tokens"] = json!(8192);
            }
            let mut messages = vec![];
            for message in &request.messages {
                let mut blocks = vec![];
                if let Some(native) = matching_native(provider, model, request)
                    .filter(|n| native_tool_turn(message, n, provider.protocol))
                {
                    messages.push(json!({"role":"assistant","content":native.blocks}));
                    continue;
                }
                for content in &message.content {
                    match content {
                        Content::Text{text}=>blocks.push(json!({"type":"text","text":text})),
                        Content::Image{url,media_type}=>{
                            let source=if let Some(data)=url.strip_prefix("data:") {
                                let (mime,bytes)=data.split_once(";base64,").context("图像 data URL 格式无效")?;
                                json!({"type":"base64","media_type":media_type.as_deref().unwrap_or(mime),"data":bytes})
                            }else{json!({"type":"url","url":url})};
                            blocks.push(json!({"type":"image","source":source}));
                        }
                        Content::ToolCall{id,name,arguments}=>blocks.push(json!({"type":"tool_use","id":id,"name":name,"input":arguments})),
                        Content::ToolResult{call_id,content,is_error}=>blocks.push(json!({"type":"tool_result","tool_use_id":call_id,"content":content,"is_error":is_error})),
                    }
                }
                messages.push(json!({"role":if message.role=="tool"{"user"}else{&message.role},"content":blocks}));
            }
            body["messages"] = Value::Array(messages);
            if !request.tools.is_empty() {
                body["tools"]=json!(request.tools.iter().map(|t|json!({"name":t.name,"description":t.description,"input_schema":t.parameters})).collect::<Vec<_>>());
            }
            if let Some(schema) = &request.json_schema {
                body["output_config"] = json!({"format":{"type":"json_schema","schema":schema}});
            }
        }
    }
    Ok(body)
}

fn matching_native<'a>(
    provider: &ModelProvider,
    model: &ModelDefinition,
    request: &'a ModelRequest,
) -> Option<&'a NativeContinuation> {
    request.native_continuation.as_ref().filter(|n| {
        n.provider_id == provider.id && n.protocol == provider.protocol && n.model == model.id
    })
}
fn native_tool_turn(
    message: &Message,
    native: &NativeContinuation,
    protocol: ModelProtocol,
) -> bool {
    if message.role != "assistant" {
        return false;
    }
    let portable = message
        .content
        .iter()
        .filter_map(|c| {
            if let Content::ToolCall { id, .. } = c {
                Some(id.as_str())
            } else {
                None
            }
        })
        .collect::<std::collections::BTreeSet<_>>();
    let original = native
        .blocks
        .iter()
        .filter_map(|block| match protocol {
            ModelProtocol::OpenaiResponses if block["type"] == "function_call" => {
                block["call_id"].as_str()
            }
            ModelProtocol::AnthropicMessages if block["type"] == "tool_use" => block["id"].as_str(),
            _ => None,
        })
        .collect::<std::collections::BTreeSet<_>>();
    !portable.is_empty() && portable == original
}

pub fn parse_response(protocol: ModelProtocol, raw: Value) -> Result<ModelOutput> {
    if raw.get("error").is_some_and(|error| !error.is_null()) {
        bail!("提供商在响应中返回错误，未形成可用结果");
    }
    let mut result = ModelOutput {
        model: raw.get("model").and_then(Value::as_str).map(Into::into),
        response_id: raw.get("id").and_then(Value::as_str).map(Into::into),
        ..Default::default()
    };
    match protocol {
        ModelProtocol::OpenaiChatCompletions => {
            let choice = raw.pointer("/choices/0").context("Chat 响应缺少 choices")?;
            result.stop_reason = choice
                .get("finish_reason")
                .and_then(Value::as_str)
                .map(Into::into);
            result.complete = matches!(result.stop_reason.as_deref(), Some("stop" | "tool_calls"));
            if let Some(text) = choice.pointer("/message/content").and_then(Value::as_str) {
                result.text = text.into();
            }
            if let Some(calls) = choice
                .pointer("/message/tool_calls")
                .and_then(Value::as_array)
            {
                for call in calls {
                    result.tools.push(ToolCall {
                        id: string(call, "id")?,
                        name: string(&call["function"], "name")?,
                        arguments: serde_json::from_str(
                            call["function"]["arguments"]
                                .as_str()
                                .context("工具参数缺失")?,
                        )?,
                    });
                }
            }
            result.usage = usage(&raw["usage"], "prompt_tokens", "completion_tokens");
        }
        ModelProtocol::OpenaiResponses => {
            result.stop_reason = raw.get("status").and_then(Value::as_str).map(Into::into);
            result.complete = result.stop_reason.as_deref() == Some("completed");
            for item in raw["output"]
                .as_array()
                .context("Responses 响应缺少 output")?
            {
                match item["type"].as_str() {
                    Some("message") => {
                        if let Some(content) = item["content"].as_array() {
                            for block in content {
                                if block["type"] == "output_text" {
                                    result.text.push_str(block["text"].as_str().unwrap_or(""));
                                }
                            }
                        }
                    }
                    Some("function_call") => result.tools.push(ToolCall {
                        id: string(item, "call_id")?,
                        name: string(item, "name")?,
                        arguments: serde_json::from_str(
                            item["arguments"].as_str().context("工具参数缺失")?,
                        )?,
                    }),
                    _ => {}
                }
            }
            result.usage = usage(&raw["usage"], "input_tokens", "output_tokens");
        }
        ModelProtocol::AnthropicMessages => {
            result.stop_reason = raw
                .get("stop_reason")
                .and_then(Value::as_str)
                .map(Into::into);
            result.complete = matches!(
                result.stop_reason.as_deref(),
                Some("end_turn" | "tool_use" | "stop_sequence")
            );
            for block in raw["content"]
                .as_array()
                .context("Messages 响应缺少 content")?
            {
                match block["type"].as_str() {
                    Some("text") => result.text.push_str(block["text"].as_str().unwrap_or("")),
                    Some("tool_use") => result.tools.push(ToolCall {
                        id: string(block, "id")?,
                        name: string(block, "name")?,
                        arguments: block.get("input").context("工具参数缺失")?.clone(),
                    }),
                    _ => {}
                }
            }
            result.usage = usage(&raw["usage"], "input_tokens", "output_tokens");
        }
    }
    for tool in &result.tools {
        if tool.id.is_empty() || tool.name.is_empty() || !tool.arguments.is_object() {
            bail!("工具调用身份或参数不完整");
        }
    }
    result.native.push(raw);
    Ok(result)
}

fn string(value: &Value, key: &str) -> Result<String> {
    Ok(value
        .get(key)
        .and_then(Value::as_str)
        .context(format!("响应缺少 {key}"))?
        .into())
}
pub(crate) fn usage(value: &Value, input: &str, output: &str) -> Usage {
    Usage {
        model_calls: 1,
        input_tokens: value[input].as_u64().unwrap_or(0),
        output_tokens: value[output].as_u64().unwrap_or(0),
        ..Default::default()
    }
}
