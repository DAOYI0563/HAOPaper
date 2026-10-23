use haopaper_domain::AppError;
use haopaper_literature::search::ServiceWait;
use haopaper_model_gateway::GatewayError;

/// Preserve machine-readable failure information instead of collapsing every
/// dispatch failure into an untyped `operation_failed`.
pub(crate) fn from_anyhow(error: anyhow::Error) -> AppError {
    if let Some(error) = error.downcast_ref::<AppError>() {
        return error.clone();
    }
    if let Some(error) = error.downcast_ref::<GatewayError>() {
        let code = match error.status {
            Some(401 | 403) => "provider_auth",
            Some(429) => "provider_rate_limited",
            Some(400 | 422) => "provider_rejected",
            _ if error.unknown => "model_outcome_unknown",
            _ => "provider_error",
        };
        return AppError {
            code: code.into(),
            message: error.message.clone(),
            retryable: error.retryable,
        };
    }
    if let Some(error) = error.downcast_ref::<ServiceWait>() {
        return AppError {
            code: "service_waiting".into(),
            message: error.message.clone(),
            retryable: true,
        };
    }
    let message = format!("{error:#}");
    if message.contains("held-out 指标")
        || message.contains("合并前需要")
        || message.contains("只有进行中的分支可以合并")
        || message.contains("当前分支状态不能剪枝")
        || message.contains("主线不能合并")
        || message.contains("主线不能剪枝")
    {
        return AppError::new("branch_blocked", message);
    }
    if message.contains("评测未通过，不能晋升") || message.contains("评测结果没有任务")
    {
        return AppError::new("eval_regression", message);
    }
    AppError::new("operation_failed", message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use haopaper_model_gateway::ModelOutput;

    fn gateway(status: Option<u16>, unknown: bool) -> GatewayError {
        GatewayError {
            message: "provider rejected request".into(),
            unknown,
            retryable: status == Some(429) || unknown,
            status,
            partial: Box::new(ModelOutput::default()),
            retry_after_seconds: None,
        }
    }

    #[test]
    fn rate_limit_keeps_code_and_retryability() {
        let error = from_anyhow(gateway(Some(429), false).into());
        assert_eq!(error.code, "provider_rate_limited");
        assert!(error.retryable);
    }

    #[test]
    fn auth_failure_is_not_retryable() {
        let error = from_anyhow(gateway(Some(401), false).into());
        assert_eq!(error.code, "provider_auth");
        assert!(!error.retryable);
    }

    #[test]
    fn unknown_outcome_is_visible_to_the_caller() {
        let error = from_anyhow(gateway(None, true).into());
        assert_eq!(error.code, "model_outcome_unknown");
        assert!(error.retryable);
    }

    #[test]
    fn app_errors_are_not_rewrapped() {
        let error = from_anyhow(AppError::new("invalid_input", "bad request").into());
        assert_eq!(error.code, "invalid_input");
        assert_eq!(error.message, "bad request");
    }

    #[test]
    fn branch_gate_errors_have_a_stable_code() {
        let error = from_anyhow(anyhow::anyhow!("held-out 指标 0.81 未超过主线 0.80"));
        assert_eq!(error.code, "branch_blocked");
    }

    #[test]
    fn policy_promotion_failure_has_eval_code() {
        let error = from_anyhow(anyhow::anyhow!("评测未通过，不能晋升"));
        assert_eq!(error.code, "eval_regression");
    }

    #[test]
    fn service_wait_is_retryable() {
        let error = from_anyhow(
            ServiceWait {
                message: "wait".into(),
                retry_after_seconds: 30,
            }
            .into(),
        );
        assert_eq!(error.code, "service_waiting");
        assert!(error.retryable);
    }
}
