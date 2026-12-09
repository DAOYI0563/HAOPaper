use super::*;

impl Engine {
    pub(crate) fn execution_settings(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
    ) -> Result<Settings> {
        let mut settings = match attempt.input.get("_settings") {
            Some(v) => serde_json::from_value(v.clone())?,
            None => self.store.settings()?,
        };
        if self.store.recovery_state(&task.project_id)?.is_some() {
            let current = self.store.settings()?;
            for provider in &mut settings.providers {
                if let Some(bound) = current.providers.iter().find(|p| p.id == provider.id) {
                    if bound.protocol != provider.protocol
                        || bound.base_url != provider.base_url
                        || bound.endpoint != provider.endpoint
                    {
                        bail!("恢复配置与原模型请求的提供商不同：{}", provider.name);
                    }
                    provider.credential_ref = bound.credential_ref.clone();
                    provider.secret_headers = bound.secret_headers.clone();
                } else if provider.enabled {
                    bail!("请导入并重新绑定模型服务：{}", provider.name);
                }
            }
            for provider in &mut settings.judgment_providers {
                if let Some(bound) = current
                    .judgment_providers
                    .iter()
                    .find(|p| p.id == provider.id)
                {
                    if bound.protocol != provider.protocol
                        || bound.base_url != provider.base_url
                        || bound.endpoint != provider.endpoint
                    {
                        bail!("恢复配置与原结构化判断服务不同：{}", provider.name);
                    }
                    provider.credential_ref = bound.credential_ref.clone();
                    provider.secret_headers = bound.secret_headers.clone();
                } else {
                    provider.enabled = false;
                    provider.literature_ranking = false;
                    provider.evidence_prescreen = false;
                }
            }
            for target in &mut settings.compute_targets {
                *target = bind_target(target, &current)?;
            }
            for service in &mut settings.services {
                *service = bind_service(service, &current)?;
            }
        }
        if let Ok(Some(policy)) = self.store.promoted_policy("route_policy") {
            crate::policy::apply_route_policy(&mut settings, &policy.content);
        }
        Ok(settings)
    }

    pub(crate) fn recovered_service(
        &self,
        project: &str,
        config: &ServiceConfig,
    ) -> Result<ServiceConfig> {
        if self.store.recovery_state(project)?.is_some() {
            bind_service(config, &self.store.settings()?)
        } else {
            Ok(config.clone())
        }
    }

    /// Inspect recovery prerequisites without deploying, taking ownership, or
    /// mutating settings/recovery state. Operational failures become report items.
    pub(crate) async fn recovery_preflight(&self, project: &str) -> Result<Value> {
        let Some(recovery) = self.store.recovery_state(project)? else {
            return Ok(
                json!({"project_id": project, "pending": false, "ready": false,
                "read_only": true, "items": [], "reason": "no_recovery_state"}),
            );
        };
        let current = self.store.settings()?;
        let archive = self.store.export_snapshot(project)?;
        let (mut items, targets) = recovery_requirements(
            &recovery,
            &current,
            &archive.tasks,
            &archive.attempts,
            |reference| self.credentials.exists(reference),
        );
        let all_tasks = archive
            .tasks
            .iter()
            .map(|t| t.id.clone())
            .collect::<Vec<_>>();
        for artifact in &archive.artifacts {
            let result = self
                .store
                .artifact_path(project, &artifact.id)
                .and_then(|path| Ok(std::fs::metadata(path)?));
            let problem = match result {
                Ok(metadata) if metadata.is_file() && metadata.len() == artifact.size => None,
                Ok(_) => Some("Local artifact size or file type differs from the archive"),
                Err(_) => Some("Local artifact is missing or unreadable"),
            };
            if let Some(message) = problem {
                items.push(preflight_item(
                    PreflightCategory::File,
                    "artifact_unavailable",
                    &artifact.id,
                    message,
                    "Restore this immutable artifact from the recovery package",
                    &all_tasks,
                ));
            }
        }
        let runner_available = self
            .runner_binary
            .lock()
            .ok()
            .and_then(|path| path.clone())
            .is_some_and(|path| path.is_file());
        let needs_compute = recovery.settings.default_compute_target.is_some()
            || archive.attempts.iter().any(|attempt| {
                attempt
                    .external_id
                    .as_deref()
                    .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                    .is_some_and(|receipt| receipt["service"] == "compute")
            });
        if needs_compute && !runner_available {
            items.push(preflight_item(
                PreflightCategory::Compute,
                "runner_unavailable",
                "job_runner",
                "The local JobRunner installation resource is unavailable",
                "Repair the local application installation before activation",
                &all_tasks,
            ));
        }
        if needs_compute {
            let mut item = preflight_item(
                PreflightCategory::Compute,
                "activation_operations_not_probed",
                "job_runner",
                "",
                "",
                &all_tasks,
            );
            item.severity = PreflightSeverity::Warning;
            items.push(item);
        }
        let mut checks = Vec::new();
        for (target, impacted) in targets {
            // Bound credentials and host identities are checked independently;
            // failure of one target never prevents inspecting another.
            let connection = tokio::time::timeout(
                std::time::Duration::from_secs(40),
                self.connect_compute(&target, &current),
            )
            .await;
            match connection {
                Ok(Ok(ssh)) => {
                    match ssh.health().await {
                        Ok(health) => {
                            checks.push(json!({"target_id": target.id, "health": health}))
                        }
                        Err(_) => items.push(preflight_item(
                            PreflightCategory::Compute,
                            "compute_health_failed",
                            &target.id,
                            "Read-only remote health inspection failed",
                            "Check Linux account, scheduler, disk and resource availability",
                            &impacted,
                        )),
                    }
                    // Probe configured Python/uv only. MATLAB startup may create
                    // preference/log files, so do not invoke it during preflight.
                    for profile in target
                        .runtime_profiles
                        .iter()
                        .filter(|p| p.language == recovery.settings.default_language)
                    {
                        if profile.language == "python" {
                            if ssh.inspect_runtime(profile).await.is_err() {
                                items.push(preflight_item(
                                    PreflightCategory::Compute,
                                    "runtime_unavailable",
                                    &target.id,
                                    "Configured Python or uv executable is unavailable",
                                    "Repair the configured runtime and uv paths",
                                    &impacted,
                                ));
                            }
                        } else {
                            let mut item = preflight_item(
                                PreflightCategory::Compute,
                                "runtime_not_probed",
                                &target.id,
                                "Runtime license and toolboxes were not invoked by read-only preflight",
                                "Verify runtime readiness before activation",
                                &impacted,
                            );
                            item.severity = PreflightSeverity::Warning;
                            items.push(item);
                        }
                    }
                    if ssh.close().await.is_err() {
                        let mut item = preflight_item(
                            PreflightCategory::Compute,
                            "connection_close_failed",
                            &target.id,
                            "SSH disconnect did not complete cleanly",
                            "Check remote SSH connectivity",
                            &impacted,
                        );
                        item.severity = PreflightSeverity::Warning;
                        items.push(item);
                    }
                }
                _ => items.push(preflight_item(
                    PreflightCategory::Compute,
                    "compute_unreachable",
                    &target.id,
                    "Read-only SSH connection failed or timed out",
                    "Check host pin, SSH credential, jump host and network connectivity",
                    &impacted,
                )),
            }
        }
        let blockers = items
            .iter()
            .filter(|item| item.severity == PreflightSeverity::Blocker)
            .count();
        let warnings = items.len() - blockers;
        Ok(json!({"project_id": project, "pending": recovery.pending,
            "ready": recovery.pending && blockers == 0, "read_only": true,
            "activation_requires_source_stopped": !recovery.handoff,
            "ready_scope": "read_only_prerequisites",
            "activation_guaranteed": false,
            "readiness_message": "预检通过表示当前可只读验证的前置条件已满足；激活仍须确认原实例停机，并实际完成远端程序部署、作业归属移交及未探测的运行时检查。",
            "blockers": blockers, "warnings": warnings, "items": items, "compute_checks": checks}))
    }

    pub(crate) async fn activate_recovery(
        &self,
        request: &str,
        project: &str,
        source_stopped: bool,
    ) -> Result<Value> {
        let recovery = self
            .store
            .recovery_state(project)?
            .context("此项目没有待恢复信息")?;
        if !recovery.pending {
            return Ok(serde_json::to_value(recovery)?);
        }
        if !recovery.handoff && !source_stopped {
            bail!("普通备份尚未移交调度权，请先确认原实例已停止本项目的研究调度");
        }
        let current = self.store.settings()?;
        let mut refs = BTreeSet::new();
        for route in recovery
            .settings
            .routes
            .iter()
            .filter(|r| r.project_id.as_deref().is_none_or(|id| id == project))
        {
            for reference in std::iter::once(&route.primary).chain(&route.fallbacks) {
                let old = recovery
                    .settings
                    .providers
                    .iter()
                    .find(|p| p.id == reference.provider_id)
                    .context("迁移配置中的模型服务缺失")?;
                let provider = current
                    .providers
                    .iter()
                    .find(|p| p.id == reference.provider_id)
                    .context("请先导入恢复配置并绑定模型凭据")?;
                if provider.base_url != old.base_url
                    || provider.protocol != old.protocol
                    || provider.endpoint != old.endpoint
                {
                    bail!("提供商连接与迁移包不一致");
                }
                if old.credential_ref.is_some() {
                    refs.insert(
                        provider
                            .credential_ref
                            .clone()
                            .context("模型服务凭据待绑定")?,
                    );
                }
                for name in old.secret_headers.keys() {
                    refs.insert(
                        provider
                            .secret_headers
                            .get(name)
                            .context("模型附加认证头待绑定")?
                            .clone(),
                    );
                }
            }
        }
        for old in recovery.settings.services.iter().filter(|s| s.enabled) {
            let service = bind_service(old, &current)?;
            if old.credential_ref.is_some() {
                refs.insert(service.credential_ref.context("服务凭据待绑定")?);
            }
        }
        for reference in refs {
            if !self.credentials.exists(&reference)? {
                bail!("凭据尚未在本机绑定：{reference}");
            }
        }
        // Missing immutable local artifacts are a recovery failure; unfinished remote
        // work is allowed and must be reconciled using its original attempt identity.
        let archive = self.store.export_snapshot(project)?;
        for artifact in &archive.artifacts {
            let path = self.store.artifact_path(project, &artifact.id)?;
            if std::fs::metadata(path)?.len() != artifact.size {
                bail!("本地材料尺寸不符：{}", artifact.original_name);
            }
        }
        let mut targets = BTreeMap::<String, ComputeTarget>::new();
        if let Some(default) = recovery
            .settings
            .default_compute_target
            .as_ref()
            .and_then(|id| {
                recovery
                    .settings
                    .compute_targets
                    .iter()
                    .find(|t| &t.id == id)
            })
        {
            targets.insert(default.id.clone(), default.clone());
        }
        for attempt in &archive.attempts {
            if let Some(raw) = &attempt.external_id {
                let receipt: Value = serde_json::from_str(raw)?;
                if receipt["service"] == "compute" {
                    let target: ComputeTarget = serde_json::from_value(receipt["target"].clone())?;
                    targets.insert(target.id.clone(), target);
                }
            }
        }
        let mut checks = vec![];
        for (_, old_target) in targets {
            let target = bind_target(&old_target, &current)?;
            let ssh = self.connect_compute(&target, &current).await?;
            let health = ssh.health().await?;
            if let Some(profile) = target
                .runtime_profiles
                .iter()
                .find(|p| p.language == recovery.settings.default_language)
            {
                ssh.inspect_runtime(profile).await?;
            }
            let runner = self
                .runner_binary
                .lock()
                .map_err(|_| anyhow::anyhow!("作业程序路径异常"))?
                .clone()
                .context("安装资源缺少 JobRunner")?;
            ssh.deploy_runner(&runner).await?;
            for run in &recovery.original_runs {
                if !archive
                    .attempts
                    .iter()
                    .filter(|a| a.run_id == run.id)
                    .any(|a| {
                        a.external_id
                            .as_ref()
                            .and_then(|s| serde_json::from_str::<Value>(s).ok())
                            .is_some_and(|r| {
                                r["service"] == "compute" && r["target"]["id"] == target.id
                            })
                    })
                {
                    continue;
                }
                let previous = JobOwner {
                    run_id: run.id.clone(),
                    instance_id: run.owner_id.clone(),
                    generation: run.owner_generation,
                };
                let next = ssh
                    .transfer_owner(&previous, &self.store.instance_id)
                    .await?;
                checks.push(json!({"target_id":target.id,"owner":next,"health":health}));
            }
            ssh.close().await?;
        }
        self.store.finish_recovery(request,project,&json!({"source_stopped":source_stopped,"transfer_package":recovery.handoff,"compute_checks":checks,"credential_values_exported":false}))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum PreflightSeverity {
    Blocker,
    Warning,
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum PreflightCategory {
    Credential,
    Service,
    File,
    Compute,
    Safety,
}

#[derive(Debug, serde::Serialize)]
struct PreflightItem {
    severity: PreflightSeverity,
    category: PreflightCategory,
    code: String,
    resource_id: String,
    message: String,
    action: String,
    impacted_task_ids: Vec<String>,
    dependency_scope: &'static str,
}

fn preflight_item(
    category: PreflightCategory,
    code: &str,
    resource: &str,
    message: &str,
    action: &str,
    tasks: &[String],
) -> PreflightItem {
    let (message, action) = match code {
        "artifact_unavailable" => (
            "本地材料缺失、不可读，或文件类型及尺寸与恢复包不符",
            "从恢复包重新导入该材料，核对原文件名和尺寸",
        ),
        "runner_unavailable" => (
            "本机缺少可用的 JobRunner 安装资源",
            "修复或重新安装桌面应用后再次预检",
        ),
        "compute_health_failed" => (
            "远端只读健康检查失败",
            "核对 Linux 账户、Slurm 调度器、磁盘和计算资源是否可用",
        ),
        "runtime_unavailable" => (
            "原配置中的 Python 或 uv 运行时不可用",
            "在计算目标设置中修复原运行时和 uv 路径",
        ),
        "runtime_not_probed" => (
            "只读预检未启动 MATLAB，尚未核验许可和工具箱",
            "激活前确认 MATLAB 许可、工具箱和非交互运行能力；激活时会实际检测",
        ),
        "activation_operations_not_probed" => (
            "只读预检不会部署 JobRunner 或移交作业归属",
            "确认远端目录允许部署，并在激活时执行部署与原作业归属移交；预检通过不保证这些操作成功",
        ),
        "connection_close_failed" => (
            "SSH 连接未正常关闭",
            "检查远端 SSH 连接及网络状态后重试预检",
        ),
        "compute_unreachable" => (
            "SSH 只读连接失败或超时，包括激活要求检查的默认计算目标",
            "检查计算目标与跳板机网络、SSH 凭据和已固定的主机公钥；默认目标即使暂无作业也须可连接",
        ),
        "credential_unbound" | "credential_missing" | "credential_store_unreadable" => (
            "所需本机凭据未绑定、缺失或无法读取",
            "在本机设置中重新绑定该服务、模型或计算目标的凭据",
        ),
        "source_stop_confirmation_required" => (
            "普通备份尚未移交调度权",
            "先停止原实例对本项目的调度，再在激活时明确确认原实例已停止",
        ),
        "backup_gap" => (message, "核对备份缺口，必要时从原实例补回缺失材料后再恢复"),
        "provider_snapshot_missing" => (
            "恢复配置缺少原模型请求引用的提供商",
            "导入原提供商配置，保留原提供商标识",
        ),
        "provider_connection_changed" => (
            "模型提供商连接与原请求不同",
            "恢复原协议、服务地址和端点后重新绑定凭据",
        ),
        "provider_unbound" => (
            "原模型提供商尚未导入本机",
            "导入恢复配置，并在模型服务设置中绑定凭据",
        ),
        "service_not_probed" => (
            "服务绑定已核验，但未提交外部任务验证服务可用性",
            "在服务设置中执行连接测试；预检不会创建外部任务或产生模型请求",
        ),
        "service_binding_invalid" => (
            "必要服务未绑定，或服务地址及类型与原配置不同",
            "导入原服务地址和类型，再重新绑定服务凭据",
        ),
        "judgment_connection_changed" => (
            "结构化判断服务连接与原配置不同",
            "恢复原连接配置，或禁用可选的结构化判断服务",
        ),
        "judgment_unbound" => (
            "可选的结构化判断服务尚未绑定",
            "绑定原服务以恢复判断能力，或保持该能力禁用",
        ),
        "default_target_missing" => (
            "恢复配置中缺少默认计算目标",
            "恢复原默认计算目标配置；激活也会检查默认目标",
        ),
        "compute_receipt_invalid" => (
            "原计算作业回执缺少有效目标配置",
            "恢复原任务尝试回执，不要重新提交可能仍在运行的作业",
        ),
        "external_receipt_invalid" => (
            "外部请求回执不是有效 JSON",
            "恢复原请求回执后再核对外部执行结果",
        ),
        "host_key_unbound" => (
            "SSH 主机身份尚未固定",
            "核验原服务器公钥，并在计算目标设置中固定主机公钥",
        ),
        "runtime_profile_missing" => (
            "恢复所用语言没有运行时配置",
            "恢复原计算目标的运行语言和可执行程序配置",
        ),
        "jump_binding_invalid" => (
            "跳板机未固定主机公钥，或配置了多层跳转",
            "固定跳板机公钥，并改为当前支持的单层跳转配置",
        ),
        "jump_target_missing" => ("所配置的跳板机不存在", "恢复原跳板机配置并绑定凭据"),
        "compute_binding_invalid" => (
            "计算目标缺失，或服务器、端口、账户及工作目录与原作业不同",
            "绑定原主机、端口、账户和工作目录，保留原远端作业位置",
        ),
        _ => (message, action),
    };
    PreflightItem {
        severity: PreflightSeverity::Blocker,
        category,
        code: code.into(),
        resource_id: resource.into(),
        message: message.into(),
        action: action.into(),
        impacted_task_ids: tasks.to_vec(),
        dependency_scope: "including_transitive_dependents",
    }
}

fn impacted_tasks(tasks: &[ResearchTask], direct: Vec<String>) -> Vec<String> {
    let mut ids = direct.into_iter().collect::<BTreeSet<_>>();
    loop {
        let before = ids.len();
        for task in tasks {
            if task.dependencies.iter().any(|id| ids.contains(id)) {
                ids.insert(task.id.clone());
            }
        }
        if before == ids.len() {
            break;
        }
    }
    ids.into_iter().collect()
}

fn check_credential(
    items: &mut Vec<PreflightItem>,
    resource: &str,
    reference: Option<&str>,
    tasks: &[String],
    exists: &impl Fn(&str) -> Result<bool>,
) {
    let code = match reference {
        None => Some("credential_unbound"),
        Some(reference) => match exists(reference) {
            Ok(true) => None,
            Ok(false) => Some("credential_missing"),
            Err(_) => Some("credential_store_unreadable"),
        },
    };
    if let Some(code) = code {
        items.push(preflight_item(
            PreflightCategory::Credential,
            code,
            resource,
            "A required local credential is not available",
            "Bind the required credential in local settings",
            tasks,
        ));
    }
}

/// Pure inventory collection is kept separate from remote probing so multiple
/// configuration failures and transitive task impacts can be tested offline.
fn recovery_requirements(
    recovery: &RecoveryState,
    current: &Settings,
    tasks: &[ResearchTask],
    attempts: &[TaskAttempt],
    exists: impl Fn(&str) -> Result<bool>,
) -> (Vec<PreflightItem>, Vec<(ComputeTarget, Vec<String>)>) {
    let mut items = Vec::new();
    let all = tasks.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
    if !recovery.handoff {
        let mut item = preflight_item(
            PreflightCategory::Safety,
            "source_stop_confirmation_required",
            &recovery.project_id,
            "Ordinary backups require confirmation that source scheduling has stopped",
            "Stop source scheduling and confirm source_stopped during activation",
            &all,
        );
        item.severity = PreflightSeverity::Warning;
        items.push(item);
    }
    for gap in &recovery.gaps {
        let mut item = preflight_item(
            PreflightCategory::File,
            "backup_gap",
            &recovery.backup_id,
            gap,
            "Review the backup gap and restore missing material where needed",
            &all,
        );
        item.severity = PreflightSeverity::Warning;
        items.push(item);
    }
    let mut provider_ids = BTreeSet::new();
    for route in recovery.settings.routes.iter().filter(|r| {
        r.project_id
            .as_deref()
            .is_none_or(|id| id == recovery.project_id)
    }) {
        for reference in std::iter::once(&route.primary).chain(&route.fallbacks) {
            provider_ids.insert(reference.provider_id.clone());
        }
    }
    // Attempt snapshots may retain a provider no longer used by current routes.
    for attempt in attempts {
        if let Some(settings) = attempt
            .input
            .get("_settings")
            .and_then(|v| serde_json::from_value::<Settings>(v.clone()).ok())
        {
            provider_ids.extend(
                settings
                    .providers
                    .iter()
                    .filter(|p| p.enabled)
                    .map(|p| p.id.clone()),
            );
        }
    }
    for id in provider_ids {
        let old = recovery.settings.providers.iter().find(|p| p.id == id);
        let bound = current.providers.iter().find(|p| p.id == id);
        let Some(old) = old else {
            items.push(preflight_item(
                PreflightCategory::Service,
                "provider_snapshot_missing",
                &id,
                "A routed provider is missing from the recovery settings",
                "Restore the original provider configuration",
                &all,
            ));
            continue;
        };
        if let Some(bound) = bound {
            if old.protocol != bound.protocol
                || old.base_url != bound.base_url
                || old.endpoint != bound.endpoint
            {
                items.push(preflight_item(
                    PreflightCategory::Service,
                    "provider_connection_changed",
                    &id,
                    "Provider connection differs from the original request",
                    "Restore the original protocol, URL and endpoint",
                    &all,
                ));
            }
            if old.credential_ref.is_some() {
                check_credential(
                    &mut items,
                    &id,
                    bound.credential_ref.as_deref(),
                    &all,
                    &exists,
                );
            }
            for name in old.secret_headers.keys() {
                check_credential(
                    &mut items,
                    &format!("{id}:header:{name}"),
                    bound.secret_headers.get(name).map(String::as_str),
                    &all,
                    &exists,
                );
            }
        } else {
            items.push(preflight_item(
                PreflightCategory::Service,
                "provider_unbound",
                &id,
                "A routed model provider has not been imported",
                "Import recovery settings and bind this provider",
                &all,
            ));
        }
    }
    for old in recovery.settings.services.iter().filter(|s| s.enabled) {
        if old.credential_ref.is_some() {
            check_credential(
                &mut items,
                &old.id,
                current
                    .services
                    .iter()
                    .find(|s| s.id == old.id)
                    .and_then(|bound| bound.credential_ref.as_deref()),
                &all,
                &exists,
            );
        }
        match bind_service(old, current) {
            Ok(_) => {
                let mut item = preflight_item(
                    PreflightCategory::Service,
                    "service_not_probed",
                    &old.id,
                    "Service binding checked; no external job or billable request was submitted",
                    "Use the service connection test to verify availability",
                    &all,
                );
                item.severity = PreflightSeverity::Warning;
                items.push(item);
            }
            Err(_) => items.push(preflight_item(
                PreflightCategory::Service,
                "service_binding_invalid",
                &old.id,
                "Required service is missing or its connection changed",
                "Import the original service URL and kind, then bind credentials",
                &all,
            )),
        }
    }
    for old in recovery
        .settings
        .judgment_providers
        .iter()
        .filter(|p| p.enabled)
    {
        if let Some(bound) = current.judgment_providers.iter().find(|p| p.id == old.id) {
            if old.protocol != bound.protocol
                || old.base_url != bound.base_url
                || old.endpoint != bound.endpoint
            {
                items.push(preflight_item(
                    PreflightCategory::Service,
                    "judgment_connection_changed",
                    &old.id,
                    "Structured judgment connection differs from the recovery configuration",
                    "Restore original connection settings or disable optional judgment",
                    &all,
                ));
            }
            if old.credential_ref.is_some() {
                check_credential(
                    &mut items,
                    &old.id,
                    bound.credential_ref.as_deref(),
                    &all,
                    &exists,
                );
            }
            for name in old.secret_headers.keys() {
                check_credential(
                    &mut items,
                    &format!("{}:header:{name}", old.id),
                    bound.secret_headers.get(name).map(String::as_str),
                    &all,
                    &exists,
                );
            }
        } else {
            let mut item = preflight_item(
                PreflightCategory::Service,
                "judgment_unbound",
                &old.id,
                "Optional structured judgment provider is not bound",
                "Bind provider to restore judgment or continue with judgment disabled",
                &all,
            );
            item.severity = PreflightSeverity::Warning;
            items.push(item);
        }
    }
    let mut targets = BTreeMap::<String, ComputeTarget>::new();
    let mut direct = BTreeMap::<String, Vec<String>>::new();
    if let Some(id) = &recovery.settings.default_compute_target {
        if let Some(target) = recovery
            .settings
            .compute_targets
            .iter()
            .find(|t| &t.id == id)
        {
            targets.insert(id.clone(), target.clone());
            direct.insert(id.clone(), all.clone());
        } else {
            items.push(preflight_item(
                PreflightCategory::Compute,
                "default_target_missing",
                id,
                "Default compute target is missing from the recovery configuration",
                "Restore the original compute target",
                &all,
            ));
        }
    }
    for attempt in attempts {
        if let Some(raw) = &attempt.external_id {
            match serde_json::from_str::<Value>(raw) {
                Ok(receipt) if receipt["service"] == "compute" => {
                    match serde_json::from_value::<ComputeTarget>(receipt["target"].clone()) {
                        Ok(target) => {
                            direct
                                .entry(target.id.clone())
                                .or_default()
                                .push(attempt.task_id.clone());
                            targets.insert(target.id.clone(), target);
                        }
                        Err(_) => items.push(preflight_item(
                            PreflightCategory::Compute,
                            "compute_receipt_invalid",
                            &attempt.id,
                            "Compute receipt has no valid original target",
                            "Restore the original attempt receipt; do not resubmit the job",
                            &impacted_tasks(tasks, vec![attempt.task_id.clone()]),
                        )),
                    }
                }
                Err(_) => items.push(preflight_item(
                    PreflightCategory::Service,
                    "external_receipt_invalid",
                    &attempt.id,
                    "External request receipt is invalid JSON",
                    "Restore the original receipt before reconciling external work",
                    &impacted_tasks(tasks, vec![attempt.task_id.clone()]),
                )),
                _ => {}
            }
        }
    }
    let mut bound_targets = Vec::new();
    for (id, old) in targets {
        let impacted = impacted_tasks(tasks, direct.remove(&id).unwrap_or_default());
        match bind_target(&old, current) {
            Ok(bound) => {
                let before = items.len();
                check_credential(
                    &mut items,
                    &id,
                    bound.credential_ref.as_deref(),
                    &impacted,
                    &exists,
                );
                if bound.known_host_key.as_deref().is_none_or(str::is_empty) {
                    items.push(preflight_item(
                        PreflightCategory::Compute,
                        "host_key_unbound",
                        &id,
                        "SSH host identity is not pinned",
                        "Verify and pin the original server host key",
                        &impacted,
                    ));
                }
                if !bound
                    .runtime_profiles
                    .iter()
                    .any(|p| p.language == recovery.settings.default_language)
                {
                    items.push(preflight_item(
                        PreflightCategory::Compute,
                        "runtime_profile_missing",
                        &id,
                        "No profile exists for the recovery language",
                        "Configure the original runtime executable and language",
                        &impacted,
                    ));
                }
                if let Some(jump_id) = &bound.jump_target {
                    if let Some(jump) = current.compute_targets.iter().find(|t| &t.id == jump_id) {
                        check_credential(
                            &mut items,
                            jump_id,
                            jump.credential_ref.as_deref(),
                            &impacted,
                            &exists,
                        );
                        if jump.known_host_key.as_deref().is_none_or(str::is_empty)
                            || jump.jump_target.is_some()
                        {
                            items.push(preflight_item(
                                PreflightCategory::Compute,
                                "jump_binding_invalid",
                                jump_id,
                                "Jump host needs a pinned identity and a single-hop configuration",
                                "Pin jump host key and remove nested jumps",
                                &impacted,
                            ));
                        }
                    } else {
                        items.push(preflight_item(
                            PreflightCategory::Compute,
                            "jump_target_missing",
                            jump_id,
                            "Configured jump host does not exist",
                            "Restore and bind the original jump host",
                            &impacted,
                        ));
                    }
                }
                if items.len() == before {
                    bound_targets.push((bound, impacted));
                }
            }
            Err(_) => {
                items.push(preflight_item(
                    PreflightCategory::Compute,
                    "compute_binding_invalid",
                    &id,
                    "Compute target is missing or its server, account or directory changed",
                    "Bind the original host, port, user and work directory",
                    &impacted,
                ));
                let bound = current
                    .compute_targets
                    .iter()
                    .find(|target| target.id == id);
                check_credential(
                    &mut items,
                    &id,
                    bound.and_then(|target| target.credential_ref.as_deref()),
                    &impacted,
                    &exists,
                );
                if bound.is_some_and(|target| {
                    target.known_host_key.as_deref().is_none_or(str::is_empty)
                }) {
                    items.push(preflight_item(
                        PreflightCategory::Compute,
                        "host_key_unbound",
                        &id,
                        "SSH host identity is not pinned",
                        "Verify and pin the original server host key",
                        &impacted,
                    ));
                }
            }
        }
    }
    (items, bound_targets)
}

pub(crate) fn bind_target(old: &ComputeTarget, current: &Settings) -> Result<ComputeTarget> {
    let bound = current
        .compute_targets
        .iter()
        .find(|t| t.id == old.id)
        .context("计算目标尚未在本机绑定")?;
    if bound.host != old.host
        || bound.port != old.port
        || bound.user != old.user
        || bound.work_directory != old.work_directory
    {
        bail!("已有远程作业的服务器、账户或目录发生变化，请保留待恢复状态");
    }
    let mut target = old.clone();
    target.credential_ref = bound.credential_ref.clone();
    target.known_host_key = bound.known_host_key.clone();
    target.jump_target = bound.jump_target.clone();
    Ok(target)
}
#[cfg(test)]
mod preflight_tests {
    use super::*;

    fn recovery(settings: Settings) -> RecoveryState {
        RecoveryState {
            project_id: "p".into(),
            source_instance_id: "source".into(),
            backup_id: "backup".into(),
            handoff: false,
            pending: true,
            imported_at: "now".into(),
            gaps: vec!["remote output not copied".into()],
            settings,
            original_runs: vec![],
        }
    }

    #[test]
    fn collects_independent_failures_and_does_not_mutate_settings() {
        let mut settings = Settings::default();
        settings.services = vec![
            ServiceConfig {
                id: "s1".into(),
                name: "one".into(),
                kind: "search".into(),
                base_url: "https://original".into(),
                credential_ref: Some("secret".into()),
                enabled: true,
                options: BTreeMap::new(),
            },
            ServiceConfig {
                id: "s2".into(),
                name: "two".into(),
                kind: "parse".into(),
                base_url: "https://parse".into(),
                credential_ref: Some("secret2".into()),
                enabled: true,
                options: BTreeMap::new(),
            },
        ];
        settings.default_compute_target = Some("missing-target".into());
        let original = recovery(settings.clone());
        let mut current = settings;
        current.services[0].base_url = "https://changed".into();
        let before = serde_json::to_value(&current).unwrap();
        let (items, targets) = recovery_requirements(&original, &current, &[], &[], |_| Ok(false));
        for code in [
            "source_stop_confirmation_required",
            "backup_gap",
            "service_binding_invalid",
            "credential_missing",
            "default_target_missing",
        ] {
            assert!(
                items.iter().any(|item| item.code == code),
                "missing {code}: {items:?}"
            );
        }
        assert!(targets.is_empty());
        assert_eq!(serde_json::to_value(&current).unwrap(), before);
        let value = serde_json::to_value(&items).unwrap();
        assert_eq!(value[0]["category"], "safety");
        assert!(value[0].get("action").is_some());
    }

    #[test]
    fn affected_tasks_include_transitive_dependents() {
        let make = |id: &str, dependencies: Vec<String>| ResearchTask {
            id: id.into(),
            project_id: "p".into(),
            run_id: "r".into(),
            branch_id: None,
            research_revision: 1,
            stage: Stage::ProjectIntake,
            kind: "stage".into(),
            status: TaskStatus::Queued,
            input: json!({}),
            dependencies,
            created_at: "now".into(),
            updated_at: "now".into(),
            reason: None,
            attempt_id: None,
        };
        let tasks = vec![
            make("c", vec!["b".into()]),
            make("b", vec!["a".into()]),
            make("other", vec![]),
        ];
        assert_eq!(
            impacted_tasks(&tasks, vec!["a".into()]),
            vec!["a", "b", "c"]
        );
    }

    #[test]
    fn compute_inventory_reports_each_missing_prerequisite() {
        let target = ComputeTarget {
            id: "compute".into(),
            name: "Compute".into(),
            host: "original".into(),
            port: 22,
            user: "research".into(),
            auth_method: "password".into(),
            credential_ref: Some("ssh-secret".into()),
            known_host_key: None,
            work_directory: "/research".into(),
            scratch_directory: None,
            backend: "native".into(),
            jump_target: Some("missing-jump".into()),
            max_jobs: 1,
            cpus_per_job: 1,
            memory_mb: 1024,
            gpu_devices: vec![],
            runtime_profiles: vec![],
        };
        let mut settings = Settings::default();
        settings.compute_targets.push(target);
        settings.default_compute_target = Some("compute".into());
        let original = recovery(settings.clone());
        let (items, targets) = recovery_requirements(&original, &settings, &[], &[], |_| Ok(false));
        for code in [
            "credential_missing",
            "host_key_unbound",
            "runtime_profile_missing",
            "jump_target_missing",
        ] {
            assert!(items.iter().any(|item| item.code == code), "missing {code}");
        }
        assert!(
            targets.is_empty(),
            "must not probe targets with unsafe bindings"
        );
        // Activation probes the default target even without any remote attempts.
        // Once prerequisites are bound it must reach the SSH probe inventory.
        settings.compute_targets[0].known_host_key = Some("pinned-key".into());
        settings.compute_targets[0].jump_target = None;
        settings.compute_targets[0]
            .runtime_profiles
            .push(RuntimeProfile {
                id: "python".into(),
                language: settings.default_language.clone(),
                executable: "python3".into(),
                uv_executable: Some("uv".into()),
                environment_directory: None,
                revision: 1,
                version: None,
                uv_version: None,
                checked_at: None,
                ready: false,
                required_toolboxes: vec![],
                reason: None,
            });
        let original = recovery(settings.clone());
        let (items, targets) = recovery_requirements(&original, &settings, &[], &[], |_| Ok(true));
        assert_eq!(
            targets.len(),
            1,
            "unused default still requires a live activation check"
        );
        assert_eq!(targets[0].0.id, "compute");
        assert!(
            items
                .iter()
                .all(|item| item.severity == PreflightSeverity::Warning)
        );
        let item = preflight_item(
            PreflightCategory::Compute,
            "compute_unreachable",
            "compute",
            "",
            "",
            &[],
        );
        assert!(item.action.contains("默认目标"));
    }

    #[tokio::test]
    async fn missing_recovery_is_read_only_json() {
        let root = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(root.path().join("workspace")).unwrap());
        let credentials = Arc::new(CredentialStore::new(root.path().join("credentials")).unwrap());
        let engine = Engine::new(store.clone(), credentials).unwrap();
        let result = engine.recovery_preflight("absent").await.unwrap();
        assert_eq!(result["read_only"], true);
        assert_eq!(result["ready"], false);
        assert!(store.recovery_state("absent").unwrap().is_none());
    }
}

fn bind_service(old: &ServiceConfig, current: &Settings) -> Result<ServiceConfig> {
    let Some(bound) = current.services.iter().find(|s| s.id == old.id) else {
        if old.enabled {
            bail!("服务尚未绑定：{}", old.name);
        }
        return Ok(old.clone());
    };
    if old.base_url != bound.base_url || old.kind != bound.kind {
        bail!("原有外部请求的服务连接已改变：{}", old.name);
    }
    let mut service = old.clone();
    service.credential_ref = bound.credential_ref.clone();
    Ok(service)
}
