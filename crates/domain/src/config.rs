use crate::{AppError, AppResult, RunMode, Stage};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelProtocol {
    OpenaiChatCompletions,
    OpenaiResponses,
    AnthropicMessages,
}

impl ModelProtocol {
    pub fn endpoint(self) -> &'static str {
        match self {
            Self::OpenaiChatCompletions => "v1/chat/completions",
            Self::OpenaiResponses => "v1/responses",
            Self::AnthropicMessages => "v1/messages",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelProvider {
    pub id: String,
    pub name: String,
    pub revision: u32,
    pub enabled: bool,
    pub protocol: ModelProtocol,
    pub base_url: String,
    pub endpoint: Option<String>,
    pub credential_ref: Option<String>,
    pub auth_header: Option<String>,
    #[serde(default)]
    pub extra_headers: BTreeMap<String, String>,
    #[serde(default)]
    pub secret_headers: BTreeMap<String, String>,
    #[serde(default)]
    pub models: Vec<ModelDefinition>,
    pub models_endpoint: Option<String>,
    pub anthropic_version: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelDefinition {
    pub id: String,
    pub identity: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub capabilities: BTreeSet<String>,
    #[serde(default)]
    pub capability_checks: BTreeMap<String, Value>,
    #[serde(default)]
    pub context_limit: Option<u64>,
    #[serde(default)]
    pub parameters: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelRef {
    pub provider_id: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelRoute {
    pub id: String,
    pub revision: u32,
    pub project_id: Option<String>,
    pub stage: Option<Stage>,
    pub role: Option<String>,
    pub primary: ModelRef,
    #[serde(default)]
    pub fallbacks: Vec<ModelRef>,
    #[serde(default)]
    pub required_capabilities: BTreeSet<String>,
    #[serde(default)]
    pub system_prompt: String,
    #[serde(default)]
    pub parameters: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedRoute {
    pub route: ModelRoute,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceConfig {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub base_url: String,
    pub credential_ref: Option<String>,
    pub enabled: bool,
    #[serde(default)]
    pub options: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JudgmentProtocol {
    TypesafeSystemone,
    VercelEvaluation,
    OpenrouterDecisions,
    LayaPredict,
    GeminiDecisions,
}

impl JudgmentProtocol {
    pub fn endpoint(self) -> &'static str {
        match self {
            Self::TypesafeSystemone => "v1/systemone",
            Self::VercelEvaluation => "v1/evaluate",
            Self::OpenrouterDecisions => "api/alpha/decisions",
            Self::LayaPredict => "laya/predict",
            Self::GeminiDecisions => "v1beta/decisions",
        }
    }

    pub fn models_endpoint(self) -> &'static str {
        match self {
            Self::TypesafeSystemone | Self::VercelEvaluation => "v1/models",
            Self::OpenrouterDecisions => "api/v1/models",
            Self::LayaPredict => "models",
            // Decisions API 仅支持 gemini-decision-1：模型列表离线固定，不请求远端。
            Self::GeminiDecisions => "",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct JudgmentProvider {
    pub id: String,
    pub name: String,
    pub preset: String,
    pub revision: u32,
    pub enabled: bool,
    pub protocol: JudgmentProtocol,
    pub base_url: String,
    pub endpoint: Option<String>,
    pub model: String,
    pub credential_ref: Option<String>,
    pub auth_header: Option<String>,
    pub auth_scheme: String,
    pub extra_headers: BTreeMap<String, String>,
    pub secret_headers: BTreeMap<String, String>,
    pub provider_options: BTreeMap<String, Value>,
    pub models_endpoint: Option<String>,
    pub models_format: String,
    pub literature_ranking: bool,
    pub evidence_prescreen: bool,
}

impl Default for JudgmentProvider {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            preset: "custom".into(),
            revision: 1,
            enabled: false,
            protocol: JudgmentProtocol::TypesafeSystemone,
            base_url: String::new(),
            endpoint: None,
            model: String::new(),
            credential_ref: None,
            auth_header: None,
            auth_scheme: "Bearer".into(),
            extra_headers: BTreeMap::new(),
            secret_headers: BTreeMap::new(),
            provider_options: BTreeMap::new(),
            models_endpoint: None,
            models_format: "auto".into(),
            literature_ranking: false,
            evidence_prescreen: false,
        }
    }
}

/// 新工作区种子预设：Google decision（Gemini Decisions API，gemini-decision-1）。
pub fn google_decision_provider() -> JudgmentProvider {
    JudgmentProvider {
        id: "google-decision".into(),
        name: "Google decision".into(),
        preset: "google_decision".into(),
        revision: 1,
        enabled: false,
        protocol: JudgmentProtocol::GeminiDecisions,
        base_url: "https://generativelanguage.googleapis.com".into(),
        endpoint: Some("v1beta/decisions".into()),
        model: "gemini-decision-1".into(),
        credential_ref: None,
        auth_header: Some("x-goog-api-key".into()),
        auth_scheme: "Bearer".into(),
        extra_headers: BTreeMap::new(),
        secret_headers: BTreeMap::new(),
        provider_options: BTreeMap::new(),
        models_endpoint: None,
        models_format: "data".into(),
        literature_ranking: false,
        evidence_prescreen: false,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComputeTarget {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth_method: String,
    pub credential_ref: Option<String>,
    pub known_host_key: Option<String>,
    pub work_directory: String,
    #[serde(default)]
    pub scratch_directory: Option<String>,
    pub backend: String,
    pub jump_target: Option<String>,
    pub max_jobs: usize,
    pub cpus_per_job: usize,
    pub memory_mb: u64,
    #[serde(default)]
    pub gpu_devices: Vec<String>,
    #[serde(default)]
    pub runtime_profiles: Vec<RuntimeProfile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeProfile {
    pub id: String,
    pub language: String,
    pub executable: String,
    pub uv_executable: Option<String>,
    pub environment_directory: Option<String>,
    pub revision: u32,
    pub version: Option<String>,
    #[serde(default)]
    pub uv_version: Option<String>,
    pub checked_at: Option<String>,
    pub ready: bool,
    #[serde(default)]
    pub required_toolboxes: Vec<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxyConfig {
    pub enabled: bool,
    /// 主机名或 IP，不含协议与路径。
    pub host: String,
    pub port: u16,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            host: "127.0.0.1".into(),
            port: 7890,
        }
    }
}

impl ProxyConfig {
    /// HTTP 代理地址（启用时），供 reqwest::Proxy::all 使用。
    pub fn url(&self) -> Option<String> {
        if !self.enabled || self.host.trim().is_empty() || self.port == 0 {
            return None;
        }
        Some(format!("http://{}:{}", self.host.trim(), self.port))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub revision: u32,
    pub max_active_projects: usize,
    pub max_model_requests: usize,
    pub max_remote_jobs: usize,
    pub theme: String,
    pub backup_directory: Option<String>,
    pub automatic_backup: bool,
    pub git_mode: String,
    pub browser: crate::BrowserConfig,
    pub proxy: ProxyConfig,
    pub providers: Vec<ModelProvider>,
    pub routes: Vec<ModelRoute>,
    pub services: Vec<ServiceConfig>,
    pub judgment_providers: Vec<JudgmentProvider>,
    pub compute_targets: Vec<ComputeTarget>,
    pub default_compute_target: Option<String>,
    pub default_language: String,
    /// The run mode a new project gets when the composer does not say.
    pub run_mode_for_new_project: RunMode,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            revision: 1,
            max_active_projects: 1,
            max_model_requests: 3,
            max_remote_jobs: 2,
            theme: "light".into(),
            backup_directory: None,
            automatic_backup: true,
            git_mode: "auto_checkpoint".into(),
            browser: crate::BrowserConfig::default(),
            proxy: ProxyConfig::default(),
            providers: vec![],
            routes: vec![],
            services: vec![],
            judgment_providers: vec![],
            compute_targets: vec![],
            default_compute_target: None,
            default_language: "python".into(),
            run_mode_for_new_project: RunMode::default(),
        }
    }
}

impl Settings {
    pub fn validate(&self) -> AppResult<()> {
        self.browser.validate()?;
        if self.max_active_projects == 0
            || self.max_model_requests == 0
            || self.max_remote_jobs == 0
        {
            return Err(AppError::new("invalid_concurrency", "并发数必须为正整数"));
        }
        if !["light", "dark", "system"].contains(&self.theme.as_str()) {
            return Err(AppError::new("invalid_theme", "主题配置无效"));
        }
        let host = self.proxy.host.trim();
        if host.is_empty() || host.len() > 253 || host.chars().any(|c| c.is_whitespace() || c == '/' || c == ':') {
            return Err(AppError::new(
                "invalid_proxy_host",
                "代理主机必须是有效的主机名或 IP（不含协议与路径）",
            ));
        }
        if self.proxy.port == 0 {
            return Err(AppError::new("invalid_proxy_port", "代理端口必须在 1—65535 之间"));
        }
        let mut ids = BTreeSet::new();
        for provider in &self.providers {
            if provider.id.is_empty() || !ids.insert(provider.id.clone()) {
                return Err(AppError::new("duplicate_provider", "提供商标识为空或重复"));
            }
            request_url(
                &provider.base_url,
                provider
                    .endpoint
                    .as_deref()
                    .unwrap_or(provider.protocol.endpoint()),
            )?;
            for (name, value) in &provider.extra_headers {
                if is_sensitive_name(name) || value.contains('\n') || value.contains('\r') {
                    return Err(AppError::new(
                        "sensitive_header",
                        "认证与敏感请求头必须使用凭据引用",
                    ));
                }
            }
            let mut models = BTreeSet::new();
            for model in &provider.models {
                if model.id.trim().is_empty()
                    || model.identity.trim().is_empty()
                    || !models.insert(&model.id)
                {
                    return Err(AppError::new(
                        "invalid_model",
                        "模型名称和标准身份必填，同一服务内模型名称不可重复",
                    ));
                }
                if model.context_limit.is_some_and(|limit| limit < 1024) {
                    return Err(AppError::new(
                        "invalid_context_limit",
                        format!("模型 {} 的上下文上限至少为 1024 tokens", model.id),
                    ));
                }
            }
        }
        let mut judgment_ids = BTreeSet::new();
        for provider in &self.judgment_providers {
            if provider.id.trim().is_empty() || !judgment_ids.insert(provider.id.clone()) {
                return Err(AppError::new(
                    "duplicate_judgment_provider",
                    "结构化判断服务标识为空或重复",
                ));
            }
            let endpoint = provider
                .endpoint
                .as_deref()
                .unwrap_or(provider.protocol.endpoint());
            if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
                request_url(endpoint, "")?;
            } else {
                request_url(&provider.base_url, endpoint)?;
            }
            if let Some(endpoint) = provider.models_endpoint.as_deref() {
                if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
                    request_url(endpoint, "")?;
                } else {
                    request_url(&provider.base_url, endpoint)?;
                }
            }
            if provider.model.trim().is_empty() {
                return Err(AppError::new(
                    "invalid_judgment_model",
                    "结构化判断模型标识不能为空",
                ));
            }
            if !["auto", "typesafe", "openrouter", "data", "models"]
                .contains(&provider.models_format.as_str())
            {
                return Err(AppError::new(
                    "invalid_judgment_models_format",
                    "模型列表格式无效",
                ));
            }
            if provider.auth_header.as_deref().is_some_and(|name| {
                name.is_empty()
                    || !name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c))
            }) || provider.auth_scheme.chars().any(char::is_control)
            {
                return Err(AppError::new(
                    "invalid_judgment_auth",
                    "结构化判断认证头配置无效",
                ));
            }
            for (name, value) in &provider.extra_headers {
                if is_sensitive_name(name)
                    || !name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c))
                    || value.contains('\n')
                    || value.contains('\r')
                {
                    return Err(AppError::new(
                        "sensitive_judgment_header",
                        "认证与敏感请求头必须使用凭据引用",
                    ));
                }
            }
            if provider.protocol == JudgmentProtocol::OpenrouterDecisions
                && ["state", "model", "questions"]
                    .iter()
                    .any(|reserved| provider.provider_options.contains_key(*reserved))
            {
                return Err(AppError::new(
                    "reserved_judgment_option",
                    "OpenRouter 参数不能覆盖 state、model 或 questions",
                ));
            }
        }
        let mut scopes = BTreeSet::new();
        for route in &self.routes {
            if route.role.is_some() && route.stage.is_none() {
                return Err(AppError::new("invalid_route", "角色路由必须指定阶段"));
            }
            let scope =
                serde_json::to_string(&(&route.project_id, route.stage, &route.role)).unwrap();
            if !scopes.insert(scope) {
                return Err(AppError::new(
                    "duplicate_route",
                    "同一作用域只能配置一条路由",
                ));
            }
            for model in std::iter::once(&route.primary).chain(route.fallbacks.iter()) {
                self.model(model)?;
            }
        }
        let mut target_ids = BTreeSet::new();
        for target in &self.compute_targets {
            if target.id.trim().is_empty()
                || !target_ids.insert(&target.id)
                || target.host.trim().is_empty()
                || target.user.trim().is_empty()
                || target.port == 0
                || target.max_jobs == 0
                || target.cpus_per_job == 0
                || target.memory_mb == 0
            {
                return Err(AppError::new(
                    "invalid_compute_target",
                    "计算目标标识、账户、端口与资源配置必须有效",
                ));
            }
            if !target.work_directory.starts_with('/')
                || target
                    .work_directory
                    .split('/')
                    .filter(|p| !p.is_empty())
                    .count()
                    < 3
                || target
                    .work_directory
                    .split('/')
                    .any(|p| p == ".." || p == ".")
                || target.work_directory.chars().any(char::is_control)
            {
                return Err(AppError::new(
                    "invalid_compute_root",
                    "请设置明确归属 HAOPaper 的远程绝对目录",
                ));
            }
            if let Some(path) = &target.scratch_directory {
                if !path.starts_with('/')
                    || path.split('/').filter(|p| !p.is_empty()).count() < 3
                    || path.split('/').any(|p| p == ".." || p == ".")
                    || path.contains('\\')
                    || path.chars().any(char::is_control)
                {
                    return Err(AppError::new(
                        "invalid_compute_scratch",
                        "请设置明确归属 HAOPaper 的远程临时绝对目录",
                    ));
                }
            }
            if !["direct", "slurm"].contains(&target.backend.as_str())
                || !["key", "password"].contains(&target.auth_method.as_str())
            {
                return Err(AppError::new(
                    "invalid_compute_protocol",
                    "作业后端或认证类型无效",
                ));
            }
            let mut runtime_ids = BTreeSet::new();
            for runtime in &target.runtime_profiles {
                if runtime.id.trim().is_empty()
                    || !runtime_ids.insert(&runtime.id)
                    || !["python", "matlab"].contains(&runtime.language.as_str())
                    || runtime.executable.trim().is_empty()
                {
                    return Err(AppError::new(
                        "invalid_runtime",
                        "运行环境身份、语言与可执行入口不能为空",
                    ));
                }
                if runtime.language == "python"
                    && runtime
                        .uv_executable
                        .as_ref()
                        .is_none_or(|v| v.trim().is_empty())
                {
                    return Err(AppError::new(
                        "missing_uv",
                        "Python 环境需要配置目标上的 uv 路径",
                    ));
                }
            }
        }
        if self
            .default_compute_target
            .as_ref()
            .is_some_and(|id| !target_ids.contains(id))
        {
            return Err(AppError::new(
                "missing_compute_target",
                "默认计算目标不存在",
            ));
        }
        for target in &self.compute_targets {
            if target
                .jump_target
                .as_ref()
                .is_some_and(|id| id == &target.id || !target_ids.contains(id))
            {
                return Err(AppError::new(
                    "invalid_jump_target",
                    "跳板机配置不存在或形成自引用",
                ));
            }
        }
        for service in &self.services {
            request_url(&service.base_url, "")?;
        }
        Ok(())
    }

    pub fn resolve_route(
        &self,
        project: &str,
        stage: Stage,
        role: Option<&str>,
    ) -> AppResult<ResolvedRoute> {
        let find = |project_id: Option<&str>, st: Option<Stage>, ro: Option<&str>| {
            self.routes.iter().find(|r| {
                r.project_id.as_deref() == project_id && r.stage == st && r.role.as_deref() == ro
            })
        };
        let scopes = [
            (Some(project), Some(stage), role, "项目角色"),
            (Some(project), Some(stage), None, "项目阶段"),
            (None, Some(stage), role, "通用角色"),
            (None, Some(stage), None, "通用阶段"),
            (None, None, None, "全局默认"),
        ];
        for (project_id, st, ro, source) in scopes {
            if let Some(route) = find(project_id, st, ro) {
                return Ok(ResolvedRoute {
                    route: route.clone(),
                    source: source.into(),
                });
            }
        }
        Err(AppError::new(
            "model_not_configured",
            "尚未配置此阶段的模型，请在模型与服务中设置全局默认或阶段路由",
        ))
    }

    pub fn model(&self, reference: &ModelRef) -> AppResult<(&ModelProvider, &ModelDefinition)> {
        let provider = self
            .providers
            .iter()
            .find(|p| p.id == reference.provider_id)
            .ok_or_else(|| AppError::new("missing_provider", "路由引用的提供商不存在"))?;
        let model = provider
            .models
            .iter()
            .find(|m| m.id == reference.model)
            .ok_or_else(|| AppError::new("missing_model", "路由引用的模型不存在"))?;
        Ok((provider, model))
    }

    pub fn model_identity(&self, reference: &ModelRef, actual: Option<&str>) -> AppResult<String> {
        let (_, declared) = self.model(reference)?;
        if let Some(name) = actual.filter(|s| !s.is_empty()) {
            // Canonical identities and aliases are global across providers and protocols.
            for p in &self.providers {
                for model in &p.models {
                    if model.id == name
                        || model.identity == name
                        || model.aliases.iter().any(|a| a == name)
                    {
                        return Ok(model.identity.to_lowercase());
                    }
                }
            }
            return Ok(name.to_lowercase());
        }
        Ok(declared.identity.to_lowercase())
    }
}

pub fn is_sensitive_name(value: &str) -> bool {
    let s = value.to_ascii_lowercase().replace('-', "_");
    [
        "authorization",
        "api_key",
        "apikey",
        "password",
        "secret",
        "token",
        "cookie",
        "private_key",
        "credential",
    ]
    .iter()
    .any(|k| s.contains(k))
}

pub fn request_url(base: &str, endpoint: &str) -> AppResult<String> {
    let mut url = url::Url::parse(base)
        .map_err(|_| AppError::new("invalid_url", "服务地址必须是完整的 HTTP(S) URL"))?;
    if !["http", "https"].contains(&url.scheme())
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(AppError::new(
            "invalid_url",
            "服务 URL 不可包含登录凭据或片段",
        ));
    }
    if url.query().is_some() {
        return Err(AppError::new(
            "invalid_url",
            "服务地址不接受查询参数；认证请使用凭据设置",
        ));
    }
    let base_parts: Vec<_> = url
        .path()
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let end_parts: Vec<_> = endpoint
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if end_parts
        .iter()
        .any(|p| *p == ".." || p.contains('?') || p.contains('#') || p.contains(':'))
    {
        return Err(AppError::new(
            "invalid_endpoint",
            "端点应为相对路径，不能包含凭据或查询参数",
        ));
    }
    let overlap = (0..=base_parts.len().min(end_parts.len()))
        .rev()
        .find(|n| base_parts[base_parts.len() - n..] == end_parts[..*n])
        .unwrap_or(0);
    let mut parts = base_parts.clone();
    parts.extend_from_slice(&end_parts[overlap..]);
    url.set_path(&format!("/{}", parts.join("/")));
    Ok(url.to_string())
}
