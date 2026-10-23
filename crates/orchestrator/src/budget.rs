use haopaper_domain::ModelDefinition;
use haopaper_model_gateway::{Content, ModelRequest};
use serde_json::Value;

/// Conservative token estimate for a mixed Chinese/English prompt.
///
/// ASCII text is assumed to average three characters per token. CJK and other
/// non-ASCII characters are assumed to cost one token each. The estimate is
/// intentionally pessimistic: rejecting a request locally is cheaper than a
/// failed remote call or a truncated context.
pub(crate) fn estimate_text(text: &str) -> usize {
    let mut ascii = 0usize;
    let mut wide = 0usize;
    for character in text.chars() {
        if character.is_ascii() {
            ascii += 1;
        } else {
            wide += 1;
        }
    }
    ascii.div_ceil(3).saturating_add(wide)
}

pub(crate) fn estimate_value(value: &Value) -> usize {
    serde_json::to_string(value)
        .map(|text| estimate_text(&text))
        .unwrap_or(0)
}

pub(crate) fn estimate_request(request: &ModelRequest) -> usize {
    let mut total = estimate_text(&request.system).saturating_add(8);
    for message in &request.messages {
        total = total.saturating_add(8);
        for content in &message.content {
            total = total.saturating_add(match content {
                Content::Text { text } => estimate_text(text),
                Content::Image { url, media_type } => estimate_text(url)
                    .saturating_add(media_type.as_deref().map(estimate_text).unwrap_or(0))
                    .saturating_add(1024),
                Content::ToolCall {
                    id,
                    name,
                    arguments,
                } => estimate_text(id)
                    .saturating_add(estimate_text(name))
                    .saturating_add(estimate_value(arguments))
                    .saturating_add(16),
                Content::ToolResult {
                    call_id, content, ..
                } => estimate_text(call_id)
                    .saturating_add(estimate_text(content))
                    .saturating_add(16),
            });
        }
    }
    for tool in &request.tools {
        total = total
            .saturating_add(estimate_text(&tool.name))
            .saturating_add(estimate_text(&tool.description))
            .saturating_add(estimate_value(&tool.parameters))
            .saturating_add(16);
    }
    if let Some(schema) = &request.json_schema {
        total = total
            .saturating_add(estimate_value(schema))
            .saturating_add(8);
    }
    if !request.parameters.is_empty() {
        total = total.saturating_add(estimate_value(&Value::Object(
            request.parameters.clone().into_iter().collect(),
        )));
    }
    if let Some(continuation) = &request.native_continuation {
        total = total
            .saturating_add(estimate_value(&Value::Array(continuation.blocks.clone())))
            .saturating_add(16);
    }
    // A small margin absorbs protocol envelopes, role tags and tokenizer variance.
    total.saturating_add(total / 20)
}

pub(crate) fn output_reserve(request: &ModelRequest, model: &ModelDefinition) -> usize {
    let configured = request
        .parameters
        .get("max_tokens")
        .or_else(|| model.parameters.get("max_tokens"))
        .and_then(Value::as_u64);
    configured
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(8192)
}

/// Returns a readable reason when a request cannot fit the configured context.
pub(crate) fn check_request(model: &ModelDefinition, request: &ModelRequest) -> Result<(), String> {
    let Some(limit) = model.context_limit.filter(|limit| *limit > 0) else {
        return Ok(());
    };
    let Ok(limit) = usize::try_from(limit) else {
        return Ok(());
    };
    let input = estimate_request(request);
    // A model cannot usefully spend half of its context on output. Capping the
    // reserve keeps small-context models usable while still leaving room for a
    // substantial answer.
    let reserve = output_reserve(request, model).min(limit / 2).max(1);
    let needed = input.saturating_add(reserve);
    if needed <= limit {
        return Ok(());
    }
    Err(format!(
        "预计需要 {needed} tokens（输入约 {input}，输出预留 {reserve}），超过模型配置的上下文上限 {limit}；请缩短材料、移除附件，或改用更大上下文的模型"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use haopaper_domain::ModelDefinition;
    use haopaper_model_gateway::{Message, ModelRequest};
    use serde_json::json;
    use std::collections::BTreeMap;

    fn model(context_limit: Option<u64>) -> ModelDefinition {
        ModelDefinition {
            id: "test-model".into(),
            identity: "test-model".into(),
            aliases: vec![],
            capabilities: Default::default(),
            capability_checks: Default::default(),
            context_limit,
            parameters: BTreeMap::new(),
        }
    }

    #[test]
    fn ascii_text_is_estimated_conservatively() {
        assert_eq!(estimate_text("abcdef"), 2);
        assert_eq!(estimate_text("中文字符"), 4);
        assert!(estimate_text("mixed 中文 text") >= 6);
    }

    #[test]
    fn request_within_limit_is_accepted() {
        let request = ModelRequest {
            system: "system".into(),
            messages: vec![Message::text("user", "hello")],
            ..Default::default()
        };
        assert!(check_request(&model(Some(8192)), &request).is_ok());
    }

    #[test]
    fn oversized_request_reports_input_reserve_and_limit() {
        let request = ModelRequest {
            system: "x".repeat(3000),
            messages: vec![Message::text("user", "y".repeat(3000))],
            ..Default::default()
        };
        let error = check_request(&model(Some(4096)), &request).unwrap_err();
        assert!(error.contains("输入约"));
        assert!(error.contains("输出预留 2048"));
        assert!(error.contains("上下文上限 4096"));
    }

    #[test]
    fn output_reserve_uses_request_then_model_parameters() {
        let mut request = ModelRequest::default();
        request.parameters.insert("max_tokens".into(), json!(2048));
        assert_eq!(output_reserve(&request, &model(None)), 2048);
        let mut model_parameters = model(None);
        model_parameters
            .parameters
            .insert("max_tokens".into(), json!(4096));
        assert_eq!(
            output_reserve(&ModelRequest::default(), &model_parameters),
            4096
        );
    }

    #[test]
    fn unknown_or_zero_limit_does_not_block() {
        let request = ModelRequest {
            system: "x".repeat(100_000),
            ..Default::default()
        };
        assert!(check_request(&model(None), &request).is_ok());
        assert!(check_request(&model(Some(0)), &request).is_ok());
    }
}
