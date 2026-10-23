use crate::*;
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityProbe {
    pub provider_id: String,
    pub provider_revision: u32,
    pub protocol: ModelProtocol,
    pub model: String,
    pub capability: String,
    pub passed: bool,
    pub verified_capabilities: Vec<String>,
    pub actual_models: Vec<String>,
    pub tested_at: String,
    pub explanation: String,
    pub usage: Usage,
    pub requests: Vec<Value>,
    pub outputs: Vec<ModelOutput>,
}

impl ModelGateway {
    /// Exercises the real protocol, including a local fixture tool result. The
    /// fixture tool has no access to project files, services or external actions.
    pub async fn probe(
        &self,
        provider: &ModelProvider,
        model: &ModelDefinition,
        capability: &str,
        secret: Option<&str>,
        headers: &BTreeMap<String, String>,
    ) -> Result<CapabilityProbe, GatewayError> {
        if ![
            "stream",
            "tools",
            "tools_stream",
            "json_object",
            "json_schema",
            "native_continuation",
        ]
        .contains(&capability)
        {
            return Err(GatewayError::config("不支持此能力验证项目"));
        }
        if capability == "json_object" && provider.protocol == ModelProtocol::AnthropicMessages {
            return Err(GatewayError::config(
                "Anthropic Messages 请使用 JSON Schema 结构输出验证",
            ));
        }
        if capability == "native_continuation"
            && provider.protocol != ModelProtocol::OpenaiResponses
        {
            return Err(GatewayError::config("该续接检查适用于 OpenAI Responses"));
        }
        let key = new_id();
        let returned = format!("观察值-{key}");
        let mut definition = model.clone();
        definition.capabilities.insert("json_object".into());
        let streaming = matches!(capability, "stream" | "tools_stream");
        let mut request = ModelRequest {
            stream: streaming,
            ..Default::default()
        };
        let mut expected = json!({"probe":key,"value":7});
        let tools = matches!(capability, "tools" | "tools_stream" | "native_continuation");
        if tools {
            request.system="验证工具调用协议。先调用 lookup_validation_value 查询用户给出的 key，取得返回值后只输出该值。不要臆造工具结果。".into();
            request.messages = vec![Message::text("user", json!({"key":key}).to_string())];
            request.tools = vec![ToolDefinition {
                name: "lookup_validation_value".into(),
                description: "读取一个本地验证样例；不会访问文件或外部服务".into(),
                parameters: json!({"type":"object","properties":{"key":{"type":"string"}},"required":["key"],"additionalProperties":false}),
            }];
            request.parameters.insert(
                "tool_choice".into(),
                match provider.protocol {
                    ModelProtocol::AnthropicMessages => json!({"type":"auto"}),
                    _ => json!("auto"),
                },
            );
        } else if capability == "stream" {
            request.messages = vec![Message::text(
                "user",
                format!("请仅输出以下内容，保留汉字和符号：{returned}"),
            )];
            expected = json!(returned);
        } else {
            request.system = "只输出用户给出的 JSON 对象，不要使用 Markdown 代码围栏。".into();
            request.messages = vec![Message::text("user", expected.to_string())];
            request.json_output = capability == "json_object";
            if capability == "json_schema" {
                request.json_schema = Some(
                    json!({"type":"object","properties":{"probe":{"type":"string","enum":[key]},"value":{"type":"integer","enum":[7]}},"required":["probe","value"],"additionalProperties":false}),
                );
            }
        }
        let mut requests = vec![
            build_request(provider, &definition, &request)
                .map_err(|e| GatewayError::config(e.to_string()))?,
        ];
        let first = self
            .call(provider, &definition, &request, secret, headers, |_| {})
            .await?;
        let mut passed = if tools {
            first.tools.len() == 1
                && first.tools[0].name == "lookup_validation_value"
                && first.tools[0].arguments == json!({"key":key})
        } else if capability == "stream" {
            first.text.trim() == returned
        } else {
            serde_json::from_str::<Value>(&first.text).ok().as_ref() == Some(&expected)
        };
        if streaming {
            passed &= first.streamed == Some(true);
        }
        let mut outputs = vec![first];
        let mut failure = None;
        if tools && passed {
            let first = &outputs[0];
            let call = &first.tools[0];
            let mut content = vec![];
            if !first.text.is_empty() {
                content.push(Content::Text {
                    text: first.text.clone(),
                });
            }
            content.push(Content::ToolCall {
                id: call.id.clone(),
                name: call.name.clone(),
                arguments: call.arguments.clone(),
            });
            request.messages.push(Message {
                role: "assistant".into(),
                content,
            });
            request.messages.push(Message {
                role: "tool".into(),
                content: vec![Content::ToolResult {
                    call_id: call.id.clone(),
                    content: json!({"value":returned}).to_string(),
                    is_error: false,
                }],
            });
            request.parameters.insert(
                "tool_choice".into(),
                match provider.protocol {
                    ModelProtocol::AnthropicMessages => json!({"type":"none"}),
                    _ => json!("none"),
                },
            );
            request.native_continuation = Some(NativeContinuation {
                provider_id: provider.id.clone(),
                protocol: provider.protocol,
                model: model.id.clone(),
                response_id: if capability == "native_continuation" {
                    first.response_id.clone()
                } else {
                    None
                },
                blocks: native_blocks(first, provider.protocol),
            });
            requests.push(
                build_request(provider, &definition, &request)
                    .map_err(|e| GatewayError::config(e.to_string()))?,
            );
            match self
                .call(provider, &definition, &request, secret, headers, |_| {})
                .await
            {
                Ok(second) => {
                    passed = second.complete
                        && second.tools.is_empty()
                        && second.text.contains(&returned)
                        && (!streaming || second.streamed == Some(true));
                    outputs.push(second);
                }
                Err(error) => {
                    passed = false;
                    failure = Some(error.to_string());
                    outputs.push(*error.partial);
                }
            }
        }
        let mut usage = Usage::default();
        for output in &outputs {
            usage.add(&output.usage);
        }
        usage.model_calls = outputs.len() as u64;
        let verified_capabilities = if passed {
            match capability {
                "tools_stream" => vec!["text".into(), "tools".into(), "stream".into()],
                "native_continuation" => {
                    vec!["text".into(), "tools".into(), "native_continuation".into()]
                }
                other => vec!["text".into(), other.into()],
            }
        } else {
            vec![]
        };
        Ok(CapabilityProbe {
            provider_id: provider.id.clone(),
            provider_revision: provider.revision,
            protocol: provider.protocol,
            model: model.id.clone(),
            capability: capability.into(),
            passed,
            verified_capabilities,
            actual_models: outputs.iter().filter_map(|o| o.model.clone()).collect(),
            tested_at: now(),
            explanation: failure.unwrap_or_else(|| {
                if passed {
                    "本次请求及返回内容通过检查；后续实际调用仍逐次验证。"
                } else {
                    "响应未满足本次协议检查，未将该能力标为已验证。"
                }
                .into()
            }),
            usage,
            requests,
            outputs,
        })
    }
}

/// Keep opaque native content when a service returns it; portable tool calls
/// remain available independently for a different provider or protocol.
pub fn native_blocks(output: &ModelOutput, protocol: ModelProtocol) -> Vec<Value> {
    for event in output.native.iter().rev() {
        let value = if event.get("response").is_some() {
            &event["response"]
        } else {
            event
        };
        let field = match protocol {
            ModelProtocol::OpenaiResponses => "output",
            ModelProtocol::AnthropicMessages => "content",
            _ => return vec![],
        };
        if let Some(blocks) = value[field].as_array() {
            if !blocks.is_empty() || output.tools.is_empty() {
                return blocks.clone();
            }
        }
    }
    let mut blocks = BTreeMap::<u64, Value>::new();
    for event in &output.native {
        if protocol == ModelProtocol::OpenaiResponses {
            if event["type"] == "response.output_item.done" {
                if let Some(index) = event["output_index"].as_u64() {
                    blocks.insert(index, event["item"].clone());
                }
            }
        } else if protocol == ModelProtocol::AnthropicMessages {
            let Some(index) = event["index"].as_u64() else {
                continue;
            };
            if event["type"] == "content_block_start" {
                blocks.insert(index, event["content_block"].clone());
            } else if event["type"] == "content_block_delta" {
                if let Some(block) = blocks.get_mut(&index) {
                    let field = match event["delta"]["type"].as_str() {
                        Some("text_delta") => "text",
                        Some("thinking_delta") => "thinking",
                        Some("signature_delta") => "signature",
                        _ => continue,
                    };
                    let mut text = block[field].as_str().unwrap_or("").to_owned();
                    text.push_str(event["delta"][field].as_str().unwrap_or(""));
                    block[field] = json!(text);
                }
            }
        }
    }
    for block in blocks.values_mut() {
        if block["type"] == "tool_use" {
            if let Some(call) = output.tools.iter().find(|c| block["id"] == c.id) {
                block["input"] = call.arguments.clone();
            }
        }
    }
    blocks.into_values().collect()
}
