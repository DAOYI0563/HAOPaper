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
