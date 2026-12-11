use haopaper_domain::*;
use haopaper_model_gateway::*;
use serde_json::json;
use std::collections::BTreeMap;

fn provider(protocol: ModelProtocol) -> ModelProvider {
    ModelProvider {
        id: "test".into(),
        name: "test".into(),
        revision: 1,
        enabled: true,
        protocol,
        base_url: "https://host.test/v1".into(),
        endpoint: None,
        credential_ref: None,
        auth_header: None,
        extra_headers: BTreeMap::new(),
        secret_headers: BTreeMap::new(),
        models: vec![],
        models_endpoint: None,
        anthropic_version: None,
    }
}
fn model() -> ModelDefinition {
    ModelDefinition {
        id: "test-model".into(),
        identity: "test-model".into(),
        ..Default::default()
    }
}

#[test]
fn json_mode_is_opt_in_per_model_and_does_not_override_explicit_schema() {
    let mut model = model();
    let mut request = ModelRequest {
        json_output: true,
        ..Default::default()
    };
    let provider = provider(ModelProtocol::OpenaiChatCompletions);
    assert!(
        build_request(&provider, &model, &request)
            .unwrap()
            .get("response_format")
            .is_none()
    );
    model.capabilities.insert("json_object".into());
    assert_eq!(
        build_request(&provider, &model, &request).unwrap()["response_format"]["type"],
        "json_object"
    );
    request.json_schema =
        Some(json!({"type":"object","properties":{},"additionalProperties":false}));
    assert_eq!(
        build_request(&provider, &model, &request).unwrap()["response_format"]["type"],
        "json_schema"
    );
}

#[test]
fn tool_results_map_to_each_native_protocol() {
    let request = ModelRequest {
        system: "instruction".into(),
        messages: vec![
            Message {
                role: "assistant".into(),
                content: vec![Content::ToolCall {
                    id: "call-1".into(),
                    name: "search".into(),
                    arguments: json!({"q":"evidence"}),
                }],
            },
            Message {
                role: "tool".into(),
                content: vec![Content::ToolResult {
                    call_id: "call-1".into(),
                    content: "found".into(),
                    is_error: false,
                }],
            },
        ],
        ..Default::default()
    };
    let chat = build_request(
        &provider(ModelProtocol::OpenaiChatCompletions),
        &model(),
        &request,
    )
    .unwrap();
    assert_eq!(chat["messages"][2]["tool_call_id"], "call-1");
    let responses = build_request(
        &provider(ModelProtocol::OpenaiResponses),
        &model(),
        &request,
    )
    .unwrap();
    assert_eq!(responses["input"][1]["type"], "function_call_output");
    assert_eq!(responses["input"][1]["call_id"], "call-1");
    let anthropic = build_request(
        &provider(ModelProtocol::AnthropicMessages),
        &model(),
        &request,
    )
    .unwrap();
    assert_eq!(anthropic["messages"][1]["role"], "user");
    assert_eq!(
        anthropic["messages"][1]["content"][0]["tool_use_id"],
        "call-1"
    );
}

#[test]
fn native_response_identity_never_crosses_provider_boundary() {
    let mut request = ModelRequest::default();
    request.native_continuation = Some(NativeContinuation {
        provider_id: "other".into(),
        protocol: ModelProtocol::OpenaiResponses,
        model: "test-model".into(),
        response_id: Some("resp-secret".into()),
        blocks: vec![],
    });
    let body = build_request(
        &provider(ModelProtocol::OpenaiResponses),
        &model(),
        &request,
    )
    .unwrap();
    assert!(body.get("previous_response_id").is_none());
}

#[test]
fn native_tool_continuation_preserves_signed_blocks_and_avoids_duplicate_response_history() {
    let mut request = ModelRequest {
        messages: vec![
            Message::text("user", "Read the fixture"),
            Message {
                role: "assistant".into(),
                content: vec![Content::ToolCall {
                    id: "call-1".into(),
                    name: "lookup".into(),
                    arguments: json!({}),
                }],
            },
            Message {
                role: "tool".into(),
                content: vec![Content::ToolResult {
                    call_id: "call-1".into(),
                    content: "observed result".into(),
                    is_error: false,
                }],
            },
        ],
        ..Default::default()
    };
    let blocks = vec![
        json!({"type":"thinking","thinking":"Fixture reasoning","signature":"opaque-fixture-signature"}),
        json!({"type":"tool_use","id":"call-1","name":"lookup","input":{}}),
    ];
    request.native_continuation = Some(NativeContinuation {
        provider_id: "test".into(),
        protocol: ModelProtocol::AnthropicMessages,
        model: "test-model".into(),
        response_id: None,
        blocks: blocks.clone(),
    });
    let native = build_request(
        &provider(ModelProtocol::AnthropicMessages),
        &model(),
        &request,
    )
    .unwrap();
    assert_eq!(native["messages"][1]["content"], json!(blocks));
    request.native_continuation = Some(NativeContinuation {
        provider_id: "test".into(),
        protocol: ModelProtocol::OpenaiResponses,
        model: "test-model".into(),
        response_id: Some("previous-response".into()),
        blocks: vec![
            json!({"type":"function_call","call_id":"call-1","name":"lookup","arguments":"{}"}),
        ],
    });
    let response = build_request(
        &provider(ModelProtocol::OpenaiResponses),
        &model(),
        &request,
    )
    .unwrap();
    assert_eq!(response["input"].as_array().unwrap().len(), 1);
    assert_eq!(response["input"][0]["type"], "function_call_output");
    assert_eq!(response["previous_response_id"], "previous-response");
    request.native_continuation.as_mut().unwrap().provider_id = "different-service".into();
    let portable = build_request(
        &provider(ModelProtocol::OpenaiResponses),
        &model(),
        &request,
    )
    .unwrap();
    assert!(portable.get("previous_response_id").is_none());
    assert_eq!(portable["input"].as_array().unwrap().len(), 3);
}

#[test]
fn streamed_thinking_signatures_and_tool_inputs_can_be_reconstructed_without_changing_raw_events() {
    let events = vec![
        json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Check the sample"}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"opaque-a"}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"-b"}}),
        json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"tool-1","name":"lookup","input":{}}}),
    ];
    let output = ModelOutput {
        complete: true,
        native: events.clone(),
        tools: vec![ToolCall {
            id: "tool-1".into(),
            name: "lookup".into(),
            arguments: json!({"key":"observed"}),
        }],
        ..Default::default()
    };
    let blocks = native_blocks(&output, ModelProtocol::AnthropicMessages);
    assert_eq!(blocks[0]["signature"], "opaque-a-b");
    assert_eq!(blocks[0]["thinking"], "Check the sample");
    assert_eq!(blocks[1]["input"], json!({"key":"observed"}));
    assert_eq!(output.native, events);
}

#[test]
fn every_byte_fragmentation_preserves_chinese_and_tool_arguments() {
    let wire = concat!(
        "data: {\"id\":\"r\",\"model\":\"m\",\"choices\":[{\"delta\":{\"content\":\"证据\",\"tool_calls\":[{\"index\":0,\"id\":\"c\",\"function\":{\"name\":\"search\",\"arguments\":\"{\\\"q\\\":\"}}]}}]}\r\n\r\n",
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"论文\\\"}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n",
        "data: [DONE]\n\n"
    );
    let mut decoder = SseDecoder::default();
    let mut acc = StreamAccumulator::new(ModelProtocol::OpenaiChatCompletions);
    for byte in wire.as_bytes() {
        for frame in decoder.push(&[*byte]).unwrap() {
            acc.accept(&frame).unwrap();
        }
    }
    assert!(!decoder.has_unfinished_data());
    let result = acc.finish().unwrap();
    assert_eq!(result.text, "证据");
    assert_eq!(result.tools[0].arguments, json!({"q":"论文"}));
}

#[test]
fn partial_stream_or_malformed_tool_json_is_not_complete() {
    let mut acc = StreamAccumulator::new(ModelProtocol::OpenaiChatCompletions);
    acc.accept(&SseFrame {
        event: None,
        data: json!({"choices":[{"delta":{"content":"partial"}}]}).to_string(),
    })
    .unwrap();
    assert!(acc.finish().is_err());
    let mut acc = StreamAccumulator::new(ModelProtocol::AnthropicMessages);
    for value in [
        json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"a","name":"tool","input":{}}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{bad"}}),
        json!({"type":"message_delta","delta":{"stop_reason":"tool_use"}}),
        json!({"type":"message_stop"}),
    ] {
        acc.accept(&SseFrame {
            event: None,
            data: value.to_string(),
        })
        .unwrap();
    }
    assert!(acc.finish().is_err());
}

#[test]
fn truncated_stream_responses_remain_partial_with_known_outcome() {
    let mut acc = StreamAccumulator::new(ModelProtocol::OpenaiChatCompletions);
    for value in [
        json!({"choices":[{"delta":{"content":"partial"}}]}).to_string(),
        json!({"choices":[{"delta":{},"finish_reason":"length"}]}).to_string(),
        "[DONE]".to_string(),
    ] {
        acc.accept(&SseFrame { event: None, data: value }).unwrap();
    }
    let output = acc.finish().unwrap();
    assert!(!output.complete);
    assert_eq!(output.stop_reason.as_deref(), Some("length"));
    assert_eq!(output.text, "partial");
}

#[test]
fn truncated_nonstream_responses_remain_partial() {
    let output=parse_response(ModelProtocol::OpenaiResponses,json!({"id":"r","status":"incomplete","output":[{"type":"message","content":[{"type":"output_text","text":"partial"}]}]})).unwrap();
    assert!(!output.complete);
    assert_eq!(output.text, "partial");
    let output = parse_response(
        ModelProtocol::AnthropicMessages,
        json!({"stop_reason":"max_tokens","content":[{"type":"text","text":"partial"}]}),
    )
    .unwrap();
    assert!(!output.complete);
}

#[test]
fn responses_null_error_is_success_and_real_errors_stay_errors() {
    let raw = json!({"id":"r","model":"actual","status":"completed","error":null,"output":[{"type":"message","content":[{"type":"output_text","text":"OK"}]}]});
    let result = parse_response(ModelProtocol::OpenaiResponses, raw).unwrap();
    assert!(result.complete);
    assert_eq!(result.text, "OK");
    assert!(
        parse_response(
            ModelProtocol::OpenaiResponses,
            json!({"error":{"message":"failed"}})
        )
        .is_err()
    );
}
