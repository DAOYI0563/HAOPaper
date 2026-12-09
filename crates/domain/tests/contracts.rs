use haopaper_domain::*;
use std::collections::{BTreeMap, BTreeSet};

fn route(id: &str, stage: Option<Stage>, role: Option<&str>) -> ModelRoute {
    ModelRoute {
        id: id.into(),
        revision: 1,
        project_id: Some("project".into()),
        stage,
        role: role.map(Into::into),
        primary: ModelRef {
            provider_id: "provider".into(),
            model: id.into(),
        },
        fallbacks: vec![],
        required_capabilities: BTreeSet::new(),
        system_prompt: String::new(),
        parameters: BTreeMap::new(),
    }
}

#[test]
fn role_and_stage_overrides_do_not_inherit_other_fallbacks() {
    let mut default = route("global", None, None);
    default.project_id = None;
    default.fallbacks.push(ModelRef {
        provider_id: "provider".into(),
        model: "global-backup".into(),
    });
    let settings = Settings {
        routes: vec![
            default,
            route("stage", Some(Stage::ModelDebate), None),
            route("role", Some(Stage::ModelDebate), Some("judge")),
        ],
        ..Default::default()
    };
    let role = settings
        .resolve_route("project", Stage::ModelDebate, Some("judge"))
        .unwrap();
    assert_eq!(role.route.primary.model, "role");
    assert!(role.route.fallbacks.is_empty());
    assert_eq!(
        settings
            .resolve_route("project", Stage::ModelDebate, Some("proposer"))
            .unwrap()
            .route
            .primary
            .model,
        "stage"
    );
    assert_eq!(
        settings
            .resolve_route("project", Stage::TheoryFormulation, None)
            .unwrap()
            .route
            .primary
            .model,
        "global"
    );
}

#[test]
fn urls_preserve_custom_prefix_without_duplicate_version() {
    assert_eq!(
        request_url(
            "https://host.test",
            ModelProtocol::AnthropicMessages.endpoint()
        )
        .unwrap(),
        "https://host.test/v1/messages"
    );
    assert_eq!(
        request_url(
            "https://host.test/v1",
            ModelProtocol::OpenaiChatCompletions.endpoint()
        )
        .unwrap(),
        "https://host.test/v1/chat/completions"
    );
    assert_eq!(
        request_url("https://host.test/gateway/v1", "v1/responses").unwrap(),
        "https://host.test/gateway/v1/responses"
    );
    assert_eq!(
        request_url("https://host.test/typesafe/v1/systemone", "").unwrap(),
        "https://host.test/typesafe/v1/systemone"
    );
    assert!(request_url("https://user:pass@host.test/v1", "responses").is_err());
    assert!(request_url("https://host.test/v1?api_key=secret", "responses").is_err());
    assert!(request_url("file:///tmp", "responses").is_err());
}

#[test]
fn simulation_route_skips_hardware_and_supports_explicit_hardware_route() {
    assert_eq!(
        Stage::ResearchIteration.next(false),
        Some(Stage::FinalValidation)
    );
    assert_eq!(
        Stage::ResearchIteration.next(true),
        Some(Stage::HardwareMapping)
    );
    assert_eq!(Stage::Closed.next(false), None);
}

#[test]
fn stale_or_empty_gates_never_advance() {
    let mut result = StageResult {
        stage: Stage::TheoryVerification,
        research_revision: 2,
        checks: vec![],
        records: vec![],
        next: Stage::ExperimentDesign,
        summary: String::new(),
    };
    assert!(result.validate(2).is_err());
    result.checks.push(GateCheck {
        name: "model executable".into(),
        passed: true,
        reason: "checked".into(),
        evidence: vec![],
        reviewer: "code".into(),
    });
    assert!(result.validate(2).is_ok());
    assert!(result.validate(3).is_err());
}

#[test]
fn runtime_check_fields_default_when_reading_older_settings_and_health() {
    let settings: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
    assert!(settings.judgment_providers.is_empty());
    let old_judgment_provider: JudgmentProvider = serde_json::from_value(serde_json::json!({
        "id":"jev",
        "name":"legacy",
        "base_url":"https://example.test",
        "model":"jev-1",
        "protocol":"typesafe_systemone"
    }))
    .unwrap();
    assert_eq!(
        old_judgment_provider.protocol,
        JudgmentProtocol::TypesafeSystemone
    );
    assert_eq!(old_judgment_provider.models_format, "auto");

    let profile: RuntimeProfile = serde_json::from_value(serde_json::json!({
        "id":"python",
        "language":"python",
        "executable":"/usr/bin/python3",
        "uv_executable":"/home/user/.local/bin/uv",
        "environment_directory":null,
        "revision":1,
        "version":null,
        "checked_at":null,
        "ready":false,
        "required_toolboxes":[],
        "reason":null
    }))
    .unwrap();
    assert!(profile.uv_version.is_none());

    let health: ComputeHealth = serde_json::from_value(serde_json::json!({
        "target_id":"linux",
        "os":"Linux",
        "architecture":"x86_64",
        "account":"user",
        "home":"/home/user",
        "cpu_count":8,
        "memory_available_mb":4096,
        "disk_available_mb":102400,
        "gpu_status":"",
        "scheduler_available":false,
        "runtimes":{},
        "checked_at":"2026-09-23T00:00:00Z"
    }))
    .unwrap();
    assert!(health.runtime_profiles.is_empty());
}

#[test]
fn laya_and_jev_judgment_providers_keep_separate_protocols_and_credentials() {
    let settings = Settings {
        judgment_providers: vec![
            JudgmentProvider {
                id: "jev-main".into(),
                name: "Jev compatible".into(),
                enabled: true,
                protocol: JudgmentProtocol::TypesafeSystemone,
                base_url: "https://api.typesafe.ai".into(),
                endpoint: Some("v1/systemone".into()),
                model: "jev-1.13.0".into(),
                credential_ref: Some("jev-key".into()),
                models_format: "typesafe".into(),
                ..Default::default()
            },
            JudgmentProvider {
                id: "laya-main".into(),
                name: "Laya".into(),
                enabled: true,
                protocol: JudgmentProtocol::LayaPredict,
                base_url: "https://oxr.example.com/v1".into(),
                endpoint: Some("laya/predict".into()),
                model: "laya-multilingual".into(),
                credential_ref: Some("laya-key".into()),
                models_endpoint: Some("models".into()),
                models_format: "data".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    settings.validate().unwrap();
    let serialized = serde_json::to_value(&settings).unwrap();
    let restored: Settings = serde_json::from_value(serialized).unwrap();
    assert_eq!(restored.judgment_providers.len(), 2);
    assert_eq!(
        restored.judgment_providers[0].protocol,
        JudgmentProtocol::TypesafeSystemone
    );
    assert_eq!(
        restored.judgment_providers[1].protocol,
        JudgmentProtocol::LayaPredict
    );
    assert_ne!(
        restored.judgment_providers[0].credential_ref,
        restored.judgment_providers[1].credential_ref
    );
}

#[test]
fn actual_model_identity_deduplicates_across_providers() {
    let provider = |id: &str, model: &str| ModelProvider {
        id: id.into(),
        name: id.into(),
        revision: 1,
        enabled: true,
        protocol: ModelProtocol::OpenaiChatCompletions,
        base_url: "https://host.test/v1".into(),
        endpoint: None,
        credential_ref: None,
        auth_header: None,
        extra_headers: BTreeMap::new(),
        secret_headers: BTreeMap::new(),
        models: vec![ModelDefinition {
            id: model.into(),
            identity: "canonical-v1".into(),
            aliases: vec!["upstream-model".into()],
            ..Default::default()
        }],
        models_endpoint: None,
        anthropic_version: None,
    };
    let settings = Settings {
        providers: vec![provider("a", "alias-a"), provider("b", "alias-b")],
        ..Default::default()
    };
    let a = settings
        .model_identity(
            &ModelRef {
                provider_id: "a".into(),
                model: "alias-a".into(),
            },
            Some("upstream-model"),
        )
        .unwrap();
    let b = settings
        .model_identity(
            &ModelRef {
                provider_id: "b".into(),
                model: "alias-b".into(),
            },
            None,
        )
        .unwrap();
    assert_eq!(a, b);
}

#[test]
fn compute_scratch_directory_is_optional_and_must_be_absolute() {
    let target: ComputeTarget = serde_json::from_value(serde_json::json!({
        "id":"remote", "name":"remote", "host":"host", "port":22,
        "user":"user", "auth_method":"key", "credential_ref":null,
        "known_host_key":null, "work_directory":"/home/user/haopaper",
        "backend":"direct", "jump_target":null, "max_jobs":1,
        "cpus_per_job":1, "memory_mb":1024
    })).unwrap();
    assert!(target.scratch_directory.is_none());
    let mut settings = Settings::default();
    settings.compute_targets.push(target);
    settings.validate().unwrap();
    settings.compute_targets[0].scratch_directory = Some("/data/user/haopaper".into());
    settings.validate().unwrap();
    for invalid in ["relative", "/data/user/../other", r"/data/user\other"] {
        settings.compute_targets[0].scratch_directory = Some(invalid.into());
        assert!(settings.validate().is_err(), "{invalid}");
    }
}
