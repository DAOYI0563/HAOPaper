use super::*;

/// Apply a promoted `route_policy` JSON object by prepending its route.
/// Invalid policy content is ignored; the normal settings still apply.
pub(crate) fn apply_route_policy(settings: &mut Settings, content: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(content) else {
        return false;
    };
    let route_value = value.get("route").cloned().unwrap_or(value);
    let Ok(route) = serde_json::from_value::<ModelRoute>(route_value) else {
        return false;
    };
    if route.id.trim().is_empty() {
        return false;
    }
    settings.routes.insert(0, route);
    true
}

/// A promoted `tool_policy` may disable named tools. Invalid content allows
/// everything so a bad policy cannot silently lock the user out.
pub(crate) fn tool_policy_allows(content: &str, tool: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(content) else {
        return true;
    };
    let disabled = value
        .get("disabled_tools")
        .or_else(|| value.get("disabled"))
        .and_then(Value::as_array);
    !disabled.is_some_and(|items| items.iter().any(|item| item.as_str() == Some(tool)))
}

impl Engine {
    pub(crate) fn tool_allowed(&self, tool: &str) -> Result<bool> {
        Ok(self
            .store
            .promoted_policy("tool_policy")?
            .map(|policy| tool_policy_allows(&policy.content, tool))
            .unwrap_or(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route() -> Value {
        json!({
            "id": "policy-route",
            "revision": 1,
            "project_id": null,
            "stage": "THEORY_FORMULATION",
            "role": null,
            "primary": {"provider_id": "p", "model": "m"},
            "fallbacks": [],
            "required_capabilities": [],
            "system_prompt": "",
            "parameters": {}
        })
    }

    #[test]
    fn route_policy_is_prepended() {
        let mut settings = Settings::default();
        assert!(apply_route_policy(
            &mut settings,
            &json!({"route": route()}).to_string()
        ));
        assert_eq!(settings.routes.len(), 1);
        assert_eq!(settings.routes[0].id, "policy-route");
    }

    #[test]
    fn invalid_route_policy_is_ignored() {
        let mut settings = Settings::default();
        assert!(!apply_route_policy(&mut settings, "not json"));
        assert!(settings.routes.is_empty());
    }

    #[test]
    fn tool_policy_can_disable_browser() {
        assert!(!tool_policy_allows(
            r#"{"disabled_tools":["browser"]}"#,
            "browser"
        ));
        assert!(tool_policy_allows(
            r#"{"disabled_tools":["browser"]}"#,
            "compute"
        ));
        assert!(tool_policy_allows("not json", "browser"));
    }
}
