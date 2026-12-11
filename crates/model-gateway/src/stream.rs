use crate::{ModelOutput, StreamEvent, ToolCall, parse_response};
use anyhow::{Result, bail};
use haopaper_domain::ModelProtocol;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug)]
pub struct SseFrame {
    pub event: Option<String>,
    pub data: String,
}

/// Decode after collecting a complete line, so chunk boundaries may split UTF-8.
#[derive(Default)]
pub struct SseDecoder {
    buffer: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
}

impl SseDecoder {
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<SseFrame>> {
        self.buffer.extend_from_slice(bytes);
        if self.buffer.len() > 8 * 1024 * 1024 {
            bail!("单个流事件过大，无法安全解析");
        }
        let mut frames = vec![];
        while let Some(end) = self.buffer.iter().position(|b| *b == b'\n') {
            let mut line = self.buffer.drain(..=end).collect::<Vec<_>>();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8(line)?;
            if line.is_empty() {
                if !self.data.is_empty() {
                    frames.push(SseFrame {
                        event: self.event.take(),
                        data: self.data.join("\n"),
                    });
                    self.data.clear();
                } else {
                    self.event = None;
                }
            } else if let Some(value) = line.strip_prefix("data:") {
                self.data
                    .push(value.strip_prefix(' ').unwrap_or(value).into());
            } else if let Some(value) = line.strip_prefix("event:") {
                self.event = Some(value.trim().into());
            }
        }
        Ok(frames)
    }
    pub fn has_unfinished_data(&self) -> bool {
        !self.buffer.is_empty() || !self.data.is_empty()
    }
}

#[derive(Default, Clone)]
struct PartialTool {
    id: String,
    name: String,
    arguments: String,
    initial: Option<Value>,
}

pub struct StreamAccumulator {
    protocol: ModelProtocol,
    output: ModelOutput,
    tools: BTreeMap<u64, PartialTool>,
    terminal: bool,
}

impl StreamAccumulator {
    pub fn new(protocol: ModelProtocol) -> Self {
        Self {
            protocol,
            output: ModelOutput::default(),
            tools: BTreeMap::new(),
            terminal: false,
        }
    }
    pub fn partial(&self) -> ModelOutput {
        self.output.clone()
    }

    pub fn accept(&mut self, frame: &SseFrame) -> Result<Vec<StreamEvent>> {
        if frame.data == "[DONE]" {
            if self.protocol == ModelProtocol::OpenaiChatCompletions {
                self.terminal = true;
            }
            return Ok(vec![]);
        }
        let value: Value = serde_json::from_str(&frame.data)?;
        let kind = value["type"]
            .as_str()
            .or(frame.event.as_deref())
            .unwrap_or("");
        if kind == "error" || value.get("error").is_some_and(|error| !error.is_null()) {
            bail!("提供商在数据流中返回错误，部分输出已保留");
        }
        let mut events = vec![];
        match self.protocol {
            ModelProtocol::OpenaiChatCompletions => {
                self.update_identity(&value);
                if let Some(u) = value.get("usage").filter(|v| !v.is_null()) {
                    self.output.usage =
                        crate::protocol::usage(u, "prompt_tokens", "completion_tokens");
                    events.push(StreamEvent::Usage(self.output.usage.clone()));
                }
                if let Some(choice) = value.pointer("/choices/0") {
                    if let Some(text) = choice.pointer("/delta/content").and_then(Value::as_str) {
                        self.output.text.push_str(text);
                        events.push(StreamEvent::Text(text.into()));
                    }
                    if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
                        self.output.stop_reason = Some(reason.into());
                    }
                    if let Some(calls) = choice
                        .pointer("/delta/tool_calls")
                        .and_then(Value::as_array)
                    {
                        for call in calls {
                            let index = call["index"]
                                .as_u64()
                                .ok_or_else(|| anyhow::anyhow!("工具增量缺少索引"))?;
                            let tool = self.tools.entry(index).or_default();
                            if let Some(id) = call["id"].as_str() {
                                tool.id.push_str(id);
                            }
                            if let Some(name) = call["function"]["name"].as_str() {
                                tool.name.push_str(name);
                            }
                            if let Some(fragment) = call["function"]["arguments"].as_str() {
                                tool.arguments.push_str(fragment);
                                events.push(StreamEvent::ToolArguments {
                                    index,
                                    fragment: fragment.into(),
                                });
                            }
                        }
                    }
                }
            }
            ModelProtocol::OpenaiResponses => match kind {
                "response.created" | "response.in_progress" => {
                    self.update_identity(&value["response"])
                }
                "response.output_text.delta" => {
                    let text = value["delta"].as_str().unwrap_or("");
                    self.output.text.push_str(text);
                    events.push(StreamEvent::Text(text.into()));
                }
                "response.output_item.added" => {
                    let item = &value["item"];
                    if item["type"] == "function_call" {
                        let index = value["output_index"]
                            .as_u64()
                            .ok_or_else(|| anyhow::anyhow!("工具输出缺少索引"))?;
                        self.tools.insert(
                            index,
                            PartialTool {
                                id: item["call_id"].as_str().unwrap_or("").into(),
                                name: item["name"].as_str().unwrap_or("").into(),
                                arguments: item["arguments"].as_str().unwrap_or("").into(),
                                initial: None,
                            },
                        );
                    }
                }
                "response.function_call_arguments.delta" => {
                    let index = value["output_index"]
                        .as_u64()
                        .ok_or_else(|| anyhow::anyhow!("工具增量缺少索引"))?;
                    let fragment = value["delta"].as_str().unwrap_or("");
                    self.tools
                        .entry(index)
                        .or_default()
                        .arguments
                        .push_str(fragment);
                    events.push(StreamEvent::ToolArguments {
                        index,
                        fragment: fragment.into(),
                    });
                }
                "response.completed" => {
                    let parsed = parse_response(self.protocol, value["response"].clone())?;
                    self.output = parsed;
                    self.terminal = true;
                    self.tools.clear();
                    events.push(StreamEvent::Finished);
                }
                "response.failed" | "response.incomplete" => {
                    self.update_identity(&value["response"]);
                    self.output.stop_reason = Some(kind.into());
                    self.output.complete = false;
                    self.terminal = true;
                }
                _ => {}
            },
            ModelProtocol::AnthropicMessages => match kind {
                "message_start" => {
                    self.update_identity(&value["message"]);
                    self.output.usage = crate::protocol::usage(
                        &value["message"]["usage"],
                        "input_tokens",
                        "output_tokens",
                    );
                }
                "content_block_start" => {
                    let block = &value["content_block"];
                    if block["type"] == "tool_use" {
                        let index = value["index"]
                            .as_u64()
                            .ok_or_else(|| anyhow::anyhow!("内容块缺少索引"))?;
                        self.tools.insert(
                            index,
                            PartialTool {
                                id: block["id"].as_str().unwrap_or("").into(),
                                name: block["name"].as_str().unwrap_or("").into(),
                                arguments: String::new(),
                                initial: block.get("input").cloned(),
                            },
                        );
                    } else if block["type"] == "text" {
                        let text = block["text"].as_str().unwrap_or("");
                        self.output.text.push_str(text);
                        if !text.is_empty() {
                            events.push(StreamEvent::Text(text.into()));
                        }
                    }
                }
                "content_block_delta" => {
                    let delta = &value["delta"];
                    match delta["type"].as_str() {
                        Some("text_delta") => {
                            let text = delta["text"].as_str().unwrap_or("");
                            self.output.text.push_str(text);
                            events.push(StreamEvent::Text(text.into()));
                        }
                        Some("input_json_delta") => {
                            let index = value["index"]
                                .as_u64()
                                .ok_or_else(|| anyhow::anyhow!("工具增量缺少索引"))?;
                            let fragment = delta["partial_json"].as_str().unwrap_or("");
                            self.tools
                                .entry(index)
                                .or_default()
                                .arguments
                                .push_str(fragment);
                            events.push(StreamEvent::ToolArguments {
                                index,
                                fragment: fragment.into(),
                            });
                        }
                        _ => {}
                    }
                }
                "message_delta" => {
                    self.output.stop_reason =
                        value["delta"]["stop_reason"].as_str().map(Into::into);
                    if let Some(tokens) = value["usage"]["output_tokens"].as_u64() {
                        self.output.usage.output_tokens = tokens;
                    }
                    events.push(StreamEvent::Usage(self.output.usage.clone()));
                }
                "message_stop" => {
                    self.terminal = true;
                    events.push(StreamEvent::Finished);
                }
                _ => {}
            },
        }
        self.output.native.push(value);
        Ok(events)
    }

    fn update_identity(&mut self, value: &Value) {
        if let Some(model) = value["model"].as_str() {
            self.output.model = Some(model.into());
        }
        if let Some(id) = value["id"].as_str() {
            self.output.response_id = Some(id.into());
        }
    }

    pub fn finish(mut self) -> std::result::Result<ModelOutput, ModelOutput> {
        let valid_reason = match self.protocol {
            ModelProtocol::OpenaiChatCompletions => matches!(
                self.output.stop_reason.as_deref(),
                Some("stop" | "tool_calls")
            ),
            ModelProtocol::OpenaiResponses => {
                self.output.stop_reason.as_deref() == Some("completed")
            }
            ModelProtocol::AnthropicMessages => matches!(
                self.output.stop_reason.as_deref(),
                Some("end_turn" | "tool_use" | "stop_sequence")
            ),
        };
        if !self.terminal {
            self.output.complete = false;
            return Err(self.output);
        }
        if !valid_reason {
            self.output.complete = false;
            return Ok(self.output);
        }
        for (_, tool) in self.tools {
            let arguments = if tool.arguments.is_empty() {
                tool.initial.unwrap_or(Value::Null)
            } else {
                serde_json::from_str(&tool.arguments).unwrap_or(Value::Null)
            };
            if tool.id.is_empty() || tool.name.is_empty() || !arguments.is_object() {
                self.output.complete = false;
                return Err(self.output);
            }
            self.output.tools.push(ToolCall {
                id: tool.id,
                name: tool.name,
                arguments,
            });
        }
        self.output.complete = true;
        Ok(self.output)
    }
}
