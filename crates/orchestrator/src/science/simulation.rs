use super::*;
use haopaper_storage::Store;
use crate::parsing::UnknownExternalOutcome;
use haopaper_compute::environment::PreparedEnvironment;
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc};

mod simulation_harness;
use simulation_harness::{
    DryRun, DryRunAction, apply_harness, dry_parameters, dry_run_action, dry_run_config,
    find_local_python, run_local_dry, validate_model_contract,
};

#[derive(Serialize, Deserialize)]
struct ComputeReceipt {
    service: String,
    manifest: SimulationManifest,
    target: ComputeTarget,
    code_directory: String,
}

impl Engine {
    pub(super) async fn simulation_design_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let settings = self.execution_settings(task, attempt)?;
        let target = settings
            .compute_targets
            .iter()
            .find(|t| Some(&t.id) == settings.default_compute_target.as_ref())
            .context("请设置固定 Linux 计算目标")?;
        let profile = target
            .runtime_profiles
            .iter()
            .find(|r| r.language == settings.default_language)
            .context("计算目标尚未配置所选语言的运行环境")?;
        let ssh = self.connect_compute(target, &settings).await?;
        let health = ssh.health().await?;
        let detected = ssh.inspect_runtime(profile).await?;
        ssh.close().await?;
        let theory = self.stage_one(task, "theory_package")?;
        let experiment = self.stage_one(task, "experiment_claim_map")?;
        let reply:ScienceReply<SimulationPlan>=self.science_json_checked(task,attempt,Some("experiment"),
            "将主张—实验合同组织成可执行仿真设计。输出 {\"theory_ref\":{id,revision},\"experiment_ref\":{id,revision},\"purpose\":\"exploration|validation\",\"language\":所选语言,\"target_id\":所选目标,\"runtime_profile_id\":所选运行环境,\"parameter_space\":对象,\"seeds\":[非负整数],\"experiments\":[实验合同中的实验 id],\"metrics\":[{\"name\":简短英文标识符,\"unit\":字符串,\"definition\":字符串,\"direction\":\"minimize|maximize|none\"}],\"expected_outputs\":[\"result.json\",其他必要输出相对路径],\"dependencies\":[Python 包规格字符串],\"required_toolboxes\":[MATLAB 工具箱名称]}。metrics 是论文表格与图件的标量列：name 必须是小写英文标识符（字母、数字、下划线，如 success_rate_omp_m120、m50_omp），definition 写清算法、M、判据与汇总方式；不同算法、关键 M、判据的数值分别成为独立指标，禁止把整段说明或复合诊断当作一个指标名。保留原有指标、强基线及随机性检查，不引入凭据或绝对数据路径。探索所得主张保留后续验证需求。",
            json!({"user_brief":self.store.brief_at_revision(&task.project_id,task.research_revision)?,"theory":compact_record(&theory),"experiment":compact_record(&experiment),"target_id":target.id,"runtime":detected,"resource_status":health}),&BTreeSet::new(),usage,
            |plan:&SimulationPlan| {
                let mut names = BTreeSet::new();
                for metric in &plan.metrics {
                    if !is_machine_identifier(&metric.name) {
                        bail!("仿真指标 name 必须是简短英文标识符（字母、数字、下划线），不能是说明文字：{}", metric.name);
                    }
                    if !names.insert(metric.name.clone()) {
                        bail!("仿真指标 name 重复：{}", metric.name);
                    }
                }
                Ok(())
            }).await?;
        let plan = reply.value;
        if plan.theory_ref != reference(&theory)
            || plan.experiment_ref != reference(&experiment)
            || plan.target_id != target.id
            || plan.runtime_profile_id != profile.id
            || plan.language != profile.language
        {
            bail!("仿真设计未遵守所选理论、实验或计算环境");
        }
        let design: ExperimentDesign = serde_json::from_value(experiment.body.clone())?;
        if plan.purpose != design.purpose
            || plan.seeds.is_empty()
            || plan.metrics.is_empty()
            || plan
                .experiments
                .iter()
                .any(|id| !design.experiments.iter().any(|e| e.id == *id))
        {
            bail!("仿真设计修改了实验目的或引用了不存在的实验");
        }
        for file in &plan.expected_outputs {
            relative_path(file)?;
        }
        let record = self.science_record(
            task,
            attempt,
            "simulation_plan",
            "仿真设计与目标环境",
            json!({"plan":plan,"runtime":detected,"health":health}),
            EvidenceKind::Hypothesis,
            vec![reference(&theory), reference(&experiment), reply.trace],
        )?;
        let refs = vec![reference(&record)];
        self.finish_science_stage(
            task,
            attempt,
            vec![record],
            Stage::SimulationImplementation,
            "仿真目的、指标、随机数与执行目标已明确，正式环境将在代码依赖确定后冻结",
            refs,
            &reply.identity,
            usage,
        )
    }

    pub(super) async fn simulation_code_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let plan_record = self.stage_one(task, "simulation_plan")?;
        let plan: SimulationPlan = serde_json::from_value(plan_record.body["plan"].clone())?;
        let experiment = self.store.record(&task.project_id, &plan.experiment_ref)?;
        let design: ExperimentDesign = serde_json::from_value(experiment.body.clone())?;
        // Legacy or unrepaired designs may carry prose in executable parameters;
        // generated code cannot parse it, so repair the design before writing code.
        if let Err(error) = design
            .experiments
            .iter()
            .try_for_each(|experiment| validate_execution_parameters(&experiment.parameters))
        {
            let reason = format!(
                "冻结实验参数不是程序可直接执行的机器可读值，需要回到实验设计修正：{error}"
            );
            self.store.revise_route(
                task,
                attempt,
                Stage::ExperimentDesign,
                &reason,
                &[reference(&experiment), reference(&plan_record)],
                &simulation_reuse(true),
                usage.clone(),
            )?;
            return Ok(());
        }
        if let Some(pilot) = task
            .branch_id
            .as_deref()
            .map(|id| self.store.branch(&task.project_id, id))
            .transpose()?
            .and_then(|branch| branch.pilot)
        {
            let shard_count: usize = design
                .experiments
                .iter()
                .map(|experiment| experiment.seeds.len())
                .sum();
            if plan.purpose != "exploration"
                || design.purpose != "exploration"
                || design
                    .experiments
                    .iter()
                    .any(|experiment| experiment.purpose != "exploration")
                || shard_count > pilot.max_experiment_shards as usize
            {
                bail!("候选试验的实验目的或分片数量不符合冻结预算");
            }
        }
        let theory = self.store.record(&task.project_id, &plan.theory_ref)?;
        // A branch never rewrites the shared run reason; surface the user's
        // recheck reason and the last execution failure to the code generator.
        // When this revision was created by restarting SIMULATION_IMPLEMENTATION
        // (a repair round), the run reason has been cleared on resume, so the
        // durable revision record carries the previous attempt's failure.
        let revision_reason = simulation_code_revision_reason(
            &self.store,
            task,
            self.store.run(&task.run_id)?.reason,
        )?;
        let policy = self.policy_prompt("simulation_code")?;
        let prompt = policy
            .as_ref()
            .map(|policy| policy.content.as_str())
            .unwrap_or(include_str!("../../../../resources/prompts/simulation.txt"));
        let reply:ScienceReply<SimulationCode>=self.science_json_checked(task,attempt,None,prompt,
            json!({"user_brief":self.store.brief_at_revision(&task.project_id,task.research_revision)?,"theory":compact_record(&theory),"experiment":compact_record(&experiment),"simulation_plan":plan,"revision_reason":revision_reason}),&BTreeSet::new(),usage,
            |code:&SimulationCode| {
                // Validate the layout HAOPaper will actually ship: the harness file
                // is injected, so the model's own entrypoint choice never matters.
                let mut shipped = code.clone();
                apply_harness(&mut shipped);
                shipped.validate()?;
                if shipped.language != plan.language {
                    bail!("生成代码与项目指定语言不一致");
                }
                let paths = shipped.files.iter().map(|f| f.path.clone()).collect::<BTreeSet<_>>();
                validate_model_contract(
                    &shipped.language,
                    &paths,
                    &shipped.entrypoint,
                    &shipped.test_entrypoint,
                )
                .map_err(|error| anyhow::anyhow!(error))?;
                self.validate_model_refs(task, code)?;
                Ok(())
            }).await?;
        // HAOPaper owns the entrypoint; the model only fills in haopaper_model.
        let mut code = reply.value;
        apply_harness(&mut code);
        let mut refs = self.validate_model_refs(task, &code)?;
        for baseline in &mut code.baseline_implementations {
            baseline.execution_state = "not_run".into();
            baseline.reproduction_state = "not_checked".into();
            if baseline.source_kind != "paper_reimplementation" {
                bail!(
                    "作者或第三方代码必须先核对来源并获取原始版本，不能只凭生成模型声称已采用作者实现"
                );
            }
        }
        let directory = self
            .store
            .project_directory(&task.project_id)?
            .join("runs")
            .join(&task.run_id)
            .join("simulation")
            .join("branches")
            .join(branch_segment(task))
            .join(&attempt.id)
            .join("code");
        tokio::fs::create_dir_all(&directory).await?;
        for file in &code.files {
            relative_path(&file.path)?;
            let path = directory.join(&file.path);
            tokio::fs::create_dir_all(path.parent().context("代码目录无效")?).await?;
            tokio::fs::write(path, &file.content).await?;
        }
        // The local pre-flight runs on the tiny config before anything is uploaded,
        // so a defect costs repair rounds instead of remote shard time.
        let dry_output = directory
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| directory.clone())
            .join("dry_run");
        let passed = self
            .local_dry_run(
                task,
                attempt,
                &plan,
                &code,
                &directory,
                &dry_output,
                &dry_parameters(
                    &design
                        .experiments
                        .first()
                        .map(|experiment| experiment.parameters.clone())
                        .unwrap_or_else(|| json!({})),
                ),
                &reference(&plan_record),
                usage,
            )
            .await?;
        if !passed {
            // A code defect found locally must not reserve a single remote shard.
            return Ok(());
        }
        let store = Arc::clone(&self.store);
        let task_owned = task.clone();
        let attempt_id = attempt.id.clone();
        let artifacts = tokio::task::spawn_blocking(move || {
            store.register_bundle(
                &task_owned.project_id,
                &task_owned.run_id,
                task_owned.research_revision,
                &attempt_id,
                "simulation_code",
                &directory,
            )
        })
        .await??;
        refs.extend(artifacts.iter().map(|a| ObjectRef {
            id: a.id.clone(),
            revision: a.revision,
        }));
        refs.extend([reference(&plan_record), reply.trace.clone()]);
        let record=self.science_record(task,attempt,"simulation_code","仿真源码、基线与自检入口",json!({"code":code,"artifacts":artifacts,"plan_ref":reference(&plan_record),"generator_model":reply.identity,"policy_id":policy.as_ref().map(|policy| policy.id.clone()),"execution_state":"not_run"}),EvidenceKind::Hypothesis,refs)?;
        let mut records = vec![];
        for baseline in &code.baseline_implementations {
            records.push(self.science_record(
                task,
                attempt,
                "baseline_implementation",
                &baseline.id,
                baseline,
                EvidenceKind::Inference,
                vec![baseline.paper_ref.clone(), reply.trace.clone()],
            )?);
        }
        let gate = vec![reference(&record)];
        records.push(record);
        self.finish_science_stage(
            task,
            attempt,
            records,
            Stage::SimulationExecution,
            "代码与配置已保存；可执行性、smoke 和结果复现分别等待真实运行",
            gate,
            &reply.identity,
            usage,
        )
    }

    async fn reconcile_prior_simulation_jobs(
        &self,
        task: &ResearchTask,
        manifest: &SimulationManifest,
        settings: &Settings,
        target: &ComputeTarget,
        ssh: &haopaper_compute::NativeSsh,
    ) -> Result<()> {
        for (attempt_id, manifest_id, shard_id) in self
            .store
            .active_prior_remote_jobs(&task.run_id, &manifest.id)?
        {
            let attempt = self.store.attempt(&attempt_id)?;
            let raw = attempt.external_id.context("旧远程作业缺少冻结回执")?;
            let prior: ComputeReceipt = serde_json::from_str(&raw)?;
            if prior.service != "compute"
                || prior.manifest.project_id != task.project_id
                || prior.manifest.run_id != task.run_id
                || prior.manifest.attempt_id != attempt_id
                || prior.manifest.id != manifest_id
                || prior.manifest.target_id != prior.target.id
            {
                bail!("旧远程作业的运行身份与冻结回执不一致");
            }
            prior.manifest.validate()?;
            let shard = prior.manifest.shards.iter().find(|s| s.id == shard_id)
                .context("旧远程作业不在冻结分片中")?;
            let same_target = prior.target.id == target.id
                && prior.target.host == target.host
                && prior.target.port == target.port
                && prior.target.user == target.user
                && prior.target.work_directory == target.work_directory;
            let result = if same_target {
                ssh.query_shard(&prior.manifest, shard).await
            } else {
                let old_ssh = self.connect_compute(&prior.target, settings).await?;
                let result = old_ssh.query_shard(&prior.manifest, shard).await;
                let _ = old_ssh.close().await;
                result
            };
            let job = result.map_err(|e| UnknownExternalOutcome(
                format!("旧远程分片 {shard_id} 尚无法核对：{e:#}")
            ))?;
            self.store.save_remote_receipt(&job)?;
            if job.state == JobStatus::Unknown {
                return Err(UnknownExternalOutcome(format!(
                    "旧远程分片 {shard_id} 状态未知，不能释放名额"
                )).into());
            }
        }
        Ok(())
    }

    pub(super) async fn simulation_execute_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let settings = self.execution_settings(task, attempt)?;
        let original = self.store.attempt(&attempt.id)?;
        let mut receipt = if let Some(external) = original.external_id {
            serde_json::from_str::<ComputeReceipt>(&external)?
        } else {
            self.prepare_simulation(task, attempt, &settings).await?
        };
        if self.store.recovery_state(&task.project_id)?.is_some() {
            receipt.target =
                crate::recovery::bind_target(&receipt.target, &self.store.settings()?)?;
            let code_record = self
                .store
                .record(&task.project_id, &receipt.manifest.code_ref)?;
            let artifacts: Vec<Artifact> =
                serde_json::from_value(code_record.body["artifacts"].clone())?;
            let entry = artifacts
                .iter()
                .find(|a| a.original_name == receipt.manifest.entrypoint)
                .context("恢复后的代码入口材料缺失")?;
            let mut directory = self.store.artifact_path(&task.project_id, &entry.id)?;
            for _ in Path::new(&receipt.manifest.entrypoint).components() {
                directory.pop();
            }
            receipt.code_directory = directory.to_string_lossy().into();
        }
        let manifest = &receipt.manifest;
        let run = self.store.run(&task.run_id)?;
        let owner = JobOwner {
            run_id: run.id,
            instance_id: run.owner_id,
            generation: run.owner_generation,
        };
        let mut ssh = self
            .connect_compute(&receipt.target, &settings)
            .await
            .map_err(|e| UnknownExternalOutcome(format!("远程运行连接待恢复：{e}")))?;
        // A previous exit may have happened between receipt publication and input upload.
        // Immutable uploads reconcile the same files and never dispatch a second job.
        ssh.freeze_simulation_with_owner(manifest, &Path::new(&receipt.code_directory), &owner)
            .await?;
        // Existing remote job identities are always queried before any possible submission.
        let mut receipts = BTreeMap::<String, JobReceipt>::new();
        let mut collected = BTreeSet::new();
        let existing =
            self.store
                .latest_attempt_records(&task.project_id, &attempt.id, "simulation_shard")?;
        for r in existing {
            if let Ok(job) = serde_json::from_value::<JobReceipt>(r.body["receipt"].clone()) {
                collected.insert(job.shard_id.clone());
                receipts.insert(job.shard_id.clone(), job);
            }
        }
        loop {
            if self.is_stopping() {
                return Err(
                    UnknownExternalOutcome("客户端退出，远程分片按原配置继续运行".into()).into(),
                );
            }
            self.reconcile_prior_simulation_jobs(
                task, manifest, &settings, &receipt.target, &ssh,
            ).await?;
            let run = self.store.run(&task.run_id)?;
            let cancelled = matches!(
                run.status,
                RunStatus::CancelRequested | RunStatus::Cancelled
            );
            let stale = run.research_revision != task.research_revision;
            let unit_passed = manifest
                .shards
                .iter()
                .filter(|s| s.experiment_id == "unit_tests")
                .all(|s| {
                    receipts
                        .get(&s.id)
                        .is_some_and(|r| r.state == JobStatus::Succeeded)
                });
            let smoke_passed = manifest
                .shards
                .iter()
                .filter(|s| s.experiment_id == "smoke")
                .all(|s| {
                    receipts
                        .get(&s.id)
                        .is_some_and(|r| r.state == JobStatus::Succeeded)
                });
            for shard in &manifest.shards {
                if receipts.get(&shard.id).is_some_and(|r| {
                    matches!(
                        r.state,
                        JobStatus::Succeeded | JobStatus::Failed | JobStatus::Cancelled
                    )
                }) {
                    continue;
                }
                let state = self.store.remote_job_state(&shard.id)?;
                if state.is_none() {
                    if cancelled || stale || run.status != RunStatus::Running {
                        continue;
                    }
                    if shard.experiment_id == "smoke" && !unit_passed {
                        continue;
                    }
                    if !["unit_tests", "smoke"].contains(&shard.experiment_id.as_str())
                        && (!unit_passed || !smoke_passed)
                    {
                        continue;
                    }
                    let health = ssh.health().await?;
                    if health
                        .memory_available_mb
                        .is_some_and(|mb| mb < manifest.memory_mb * 2)
                        || health.cpu_count < manifest.cpu
                    {
                        continue;
                    }
                    ssh.ensure_workdir_space().await?;
                    if !self.store.reserve_remote_job(
                        manifest,
                        shard,
                        &receipt.target,
                        self.store.settings()?.max_remote_jobs,
                    )? {
                        continue;
                    }
                    match ssh.submit_shard_with_owner(manifest, shard, &owner).await {
                        Ok(job) => {
                            self.store.save_remote_receipt(&job)?;
                            receipts.insert(shard.id.clone(), job);
                        }
                        Err(_) => { /* A missing submit response is reconciled under the same identity below. */
                        }
                    }
                }
                let job = match ssh.query_shard(manifest, shard).await {
                    Ok(job) => job,
                    Err(error) => {
                        let _=self.updates.send(json!({"type":"service_wait","project_id":task.project_id,"message":format!("远程作业暂时无法核对，保留原任务：{error}")}));
                        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                        ssh = self
                            .connect_compute(&receipt.target, &settings)
                            .await
                            .map_err(|e| {
                                UnknownExternalOutcome(format!("远程连接仍不可用：{e}"))
                            })?;
                        continue;
                    }
                };
                if job.state == JobStatus::Unknown {
                    self.store.save_remote_receipt(&job)?;
                    return Err(UnknownExternalOutcome(
                        job.error
                            .clone()
                            .unwrap_or_else(|| "远程分片状态未知".into()),
                    )
                    .into());
                }
                if cancelled
                    && matches!(
                        job.state,
                        JobStatus::Running | JobStatus::Queued | JobStatus::Submitted
                    )
                {
                    ssh.cancel_shard(
                        manifest,
                        shard,
                        &JobOwner {
                            run_id: run.id.clone(),
                            instance_id: run.owner_id.clone(),
                            generation: run.owner_generation,
                        },
                    )
                    .await?;
                }
                if receipts.get(&shard.id).is_none_or(|old| {
                    old.state != job.state || job.elapsed_seconds - old.elapsed_seconds >= 10.0
                }) {
                    self.store.save_remote_receipt(&job)?;
                }
                receipts.insert(shard.id.clone(), job.clone());
                if matches!(
                    job.state,
                    JobStatus::Succeeded | JobStatus::Failed | JobStatus::Cancelled
                ) && !collected.contains(&shard.id)
                {
                    let destination = self
                        .store
                        .project_directory(&task.project_id)?
                        .join("runs")
                        .join(&task.run_id)
                        .join("results")
                        .join(branch_segment(task))
                        .join(&attempt.id)
                        .join(&shard.id);
                    let result = ssh
                        .collect_shard(manifest, shard, &job, &destination)
                        .await?;
                    let store = Arc::clone(&self.store);
                    let project = task.project_id.clone();
                    let run_id = task.run_id.clone();
                    let revision = task.research_revision;
                    let attempt_id = attempt.id.clone();
                    let artifacts = tokio::task::spawn_blocking(move || {
                        store.register_bundle(
                            &project,
                            &run_id,
                            revision,
                            &attempt_id,
                            "simulation_result",
                            &destination,
                        )
                    })
                    .await??;
                    let record=self.science_record(task,attempt,"simulation_shard",&format!("{} · 分片 {}",shard.experiment_id,shard.id),json!({"manifest_id":manifest.id,"receipt":job,"result":result,"artifacts":artifacts,"experiment_purpose":manifest.purpose,"theory_ref":manifest.theory_ref}),EvidenceKind::Simulation,artifacts.iter().map(|a|ObjectRef{id:a.id.clone(),revision:a.revision}).chain([manifest.theory_ref.clone(),manifest.code_ref.clone()]).collect())?;
                    self.store.insert_record(&record)?;
                    collected.insert(shard.id.clone());
                    usage.remote_jobs += 1;
                    usage.compute_seconds += job.elapsed_seconds;
                }
            }
            self.store
                .resume_after_compute_reconciliation(&task.run_id)?;
            let active = receipts.values().any(|r| {
                matches!(
                    r.state,
                    JobStatus::Running
                        | JobStatus::Queued
                        | JobStatus::Submitted
                        | JobStatus::Unknown
                )
            });
            if cancelled && !active {
                bail!("用户已取消，已取得的原始结果与作业回执继续保留");
            }
            if stale && !active {
                bail!("研究条件已更新，旧 Manifest 的已执行结果已归档，未派发分片不再执行");
            }
            if receipts
                .values()
                .any(|r| matches!(r.state, JobStatus::Failed | JobStatus::Cancelled))
                && !active
            {
                let reason = receipts
                    .values()
                    .filter(|r| r.state != JobStatus::Succeeded)
                    .map(|r| {
                        format!(
                            "{}: {}",
                            r.shard_id,
                            r.error.as_deref().unwrap_or("执行失败")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("；");
                let failure=self.science_record(task,attempt,"failure_report","仿真执行失败及原始记录",json!({"manifest_id":manifest.id,"reason":reason,"receipts":receipts,"scientific_rejection":false}),EvidenceKind::Simulation,vec![manifest.code_ref.clone()])?;
                self.store.insert_record(&failure)?;
                let mut reuse = simulation_reuse(true);
                reuse.extend(["experiment_claim_map", "simulation_plan"].map(Into::into));
                self.store.revise_route(
                    task,
                    attempt,
                    Stage::SimulationImplementation,
                    &format!("仿真实现需修复，失败不构成科研结论：{reason}"),
                    &[reference(&failure)],
                    &reuse,
                    usage.clone(),
                )?;
                return Ok(());
            }
            if collected.len() == manifest.shards.len() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        }
        ssh.close().await?;
        let shards =
            self.store
                .latest_attempt_records(&task.project_id, &attempt.id, "simulation_shard")?;
        let summary=self.science_record(task,attempt,"simulation_result","完整仿真分片与结果索引",json!({"manifest":manifest,"shards":shards.iter().map(reference).collect::<Vec<_>>(),"smoke_passed":true,"unit_tests_passed":true,"review_state":"unreviewed","raw_results_preserved":true}),EvidenceKind::Simulation,shards.iter().map(reference).collect())?;
        let refs = vec![reference(&summary)];
        self.finish_science_stage(
            task,
            attempt,
            vec![summary],
            Stage::SimulationReview,
            "单元入口、smoke 与完整分片均有实际回执，原始数据已取回且版本归属核对通过",
            refs,
            "job runner + result schema",
            usage,
        )
    }

    /// Run the harness plus generated model on one tiny config, locally, before any
    /// remote shard is reserved. A code defect goes straight back to repair with the
    /// stderr and costs no remote shard budget. Per the user's rule, heavy compute
    /// stays on the server: this is time-boxed and scale-bound.
    async fn local_dry_run(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        plan: &SimulationPlan,
        code: &SimulationCode,
        directory: &Path,
        output_directory: &Path,
        parameters: &Value,
        evidence: &ObjectRef,
        usage: &mut Usage,
    ) -> Result<bool> {
        let skipped = |reason: &'static str| json!({"skipped": true, "reason": reason});
        if code.language != "python" {
            // MATLAB needs a local MATLAB session; the server smoke shard is the check.
            self.record_dry_run(task, attempt, skipped("MATLAB 仿真由服务器 smoke 分片验证"), evidence)?;
            return Ok(true);
        }
        let Some(python) = find_local_python() else {
            self.record_dry_run(task, attempt, skipped("本机没有可用 Python（uv/python 均未找到），跳过本地预跑"), evidence)?;
            return Ok(true);
        };
        let config = dry_run_config(
            &json!({
                "schema_version": 1,
                "run_id": task.run_id,
                "attempt_id": attempt.id,
                "shard_id": "local-dry-run",
                "seed": plan.seeds[0],
                "parameters": parameters,
                "experiment_id": "dry_run",
                "baseline": null,
                "output_directory": output_directory,
                "purpose": plan.purpose,
                "metrics": plan.metrics,
                "expected_outputs": plan.expected_outputs,
                "smoke": true,
                "device": ""
            }),
            parameters,
            plan.seeds[0],
            &output_directory.to_string_lossy(),
        );
        let directory = directory.to_path_buf();
        let report = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            tokio::task::spawn_blocking(move || {
                run_local_dry(&python, &directory, &config, std::time::Duration::from_secs(15))
            }),
        )
        .await
        .map_err(|_| anyhow::anyhow!("本地预跑调度超时"))?
        .map_err(|error| anyhow::anyhow!("本地预跑线程异常：{error}"))?;
        match dry_run_action(&report) {
            DryRunAction::Proceed => {
                let body = match report {
                    DryRun::Passed => json!({"skipped": false, "passed": true}),
                    // The local interpreter lacks a declared package; the server venv
                    // is the authority, so this must not consume the code-repair budget.
                    DryRun::MissingDependency(stderr) => json!({
                        "skipped": true,
                        "reason": "本地 Python 缺少已声明依赖，交由服务器环境验证",
                        "stderr": stderr
                    }),
                    _ => json!({"skipped": false, "passed": true}),
                };
                self.record_dry_run(task, attempt, body, evidence)?;
                Ok(true)
            }
            DryRunAction::Repair => {
                let reason = match report {
                    DryRun::TimedOut => "本地预跑超过 15 秒时限，可能包含无限循环或规模过大".to_owned(),
                    DryRun::Failed(detail) => detail,
                    _ => "本地预跑异常".to_owned(),
                };
                let record = self.record_dry_run(
                    task, attempt,
                    json!({"skipped": false, "passed": false, "reason": reason}),
                    evidence,
                )?;
                let mut reuse = simulation_reuse(true);
                reuse.extend(["experiment_claim_map", "simulation_plan"].map(Into::into));
                self.store.revise_route(
                    task,
                    attempt,
                    Stage::SimulationImplementation,
                    &format!("本地预跑发现仿真代码缺陷，未派发任何远程分片：{reason}"),
                    &[reference(&record)],
                    &reuse,
                    usage.clone(),
                )?;
                Ok(false)
            }
        }
    }

    fn record_dry_run(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        body: Value,
        evidence: &ObjectRef,
    ) -> Result<Record> {
        let record = self.science_record(
            task,
            attempt,
            "simulation_dry_run",
            "本地仿真预跑",
            body,
            EvidenceKind::Simulation,
            vec![evidence.clone()],
        )?;
        self.store.insert_record(&record)?;
        Ok(record)
    }

    async fn prepare_simulation(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        settings: &Settings,
    ) -> Result<ComputeReceipt> {
        let code_record = self.stage_one(task, "simulation_code")?;
        let mut code: SimulationCode = serde_json::from_value(code_record.body["code"].clone())?;
        code.validate()?;
        let plan_record = self.stage_one(task, "simulation_plan")?;
        let plan: SimulationPlan = serde_json::from_value(plan_record.body["plan"].clone())?;
        let experiment = self.store.record(&task.project_id, &plan.experiment_ref)?;
        let design: ExperimentDesign = serde_json::from_value(experiment.body.clone())?;
        if let Some(pilot) = task
            .branch_id
            .as_deref()
            .map(|id| self.store.branch(&task.project_id, id))
            .transpose()?
            .and_then(|branch| branch.pilot)
        {
            let shard_count: usize = design
                .experiments
                .iter()
                .map(|experiment| experiment.seeds.len())
                .sum();
            if plan.purpose != "exploration"
                || design.purpose != "exploration"
                || design
                    .experiments
                    .iter()
                    .any(|experiment| experiment.purpose != "exploration")
                || shard_count > pilot.max_experiment_shards as usize
            {
                bail!("候选试验的实验目的或分片数量不符合冻结预算");
            }
        }
        let target = settings
            .compute_targets
            .iter()
            .find(|t| t.id == plan.target_id)
            .context("Manifest 目标配置不存在")?
            .clone();
        let profile = target
            .runtime_profiles
            .iter()
            .find(|r| r.id == plan.runtime_profile_id)
            .context("Manifest 运行环境不存在")?;
        let ssh = self.connect_compute(&target, settings).await?;
        let health = ssh.health().await?;
        if health.architecture != "x86_64" {
            bail!("当前附带的 Linux JobRunner 适配 x86_64，请配置受支持目标");
        }
        let runner = self
            .runner_binary
            .lock()
            .map_err(|_| anyhow::anyhow!("JobRunner 路径状态异常"))?
            .clone()
            .context("安装资源中缺少 Linux JobRunner")?;
        ssh.deploy_runner(&runner).await?;
        let environment_id = new_id();
        let prepared: PreparedEnvironment = ssh
            .prepare_environment(&task.run_id, &environment_id, profile, &code.dependencies)
            .await?;
        let environment = self.science_record(
            task,
            attempt,
            "environment_setup",
            "用户级仿真环境准备",
            &prepared,
            EvidenceKind::Inference,
            vec![reference(&code_record)],
        )?;
        self.store.insert_record(&environment)?;
        let code_artifacts: Vec<Artifact> =
            serde_json::from_value(code_record.body["artifacts"].clone())?;
        let entry = code_artifacts
            .iter()
            .find(|a| a.original_name == code.entrypoint)
            .context("冻结代码缺少入口文件")?;
        let path = self.store.artifact_path(&task.project_id, &entry.id)?;
        let mut code_directory = path.clone();
        for _ in Path::new(&code.entrypoint).components() {
            code_directory.pop();
        }
        let mut shards = vec![
            SimulationShard {
                id: new_id(),
                seed: plan.seeds[0],
                parameters: json!({}),
                experiment_id: "unit_tests".into(),
                baseline: None,
            },
            SimulationShard {
                id: new_id(),
                seed: plan.seeds[0],
                parameters: design.experiments[0].parameters.clone(),
                experiment_id: "smoke".into(),
                baseline: None,
            },
        ];
        let pilot_shard_cap = task
            .branch_id
            .as_deref()
            .and_then(|id| self.store.branch(&task.project_id, id).ok())
            .and_then(|branch| branch.pilot)
            .map(|pilot| pilot.max_experiment_shards as usize);
        let mut experiment_shards = Vec::new();
        for experiment in &design.experiments {
            for seed in &experiment.seeds {
                experiment_shards.push(SimulationShard {
                    id: new_id(),
                    seed: *seed,
                    parameters: experiment.parameters.clone(),
                    experiment_id: experiment.id.clone(),
                    baseline: None,
                });
            }
            // Schedule independent baseline shards under identical seeds & parameters
            // so `analyze_experiments` verifies each baseline under the same execution contract.
            for baseline in &code.baseline_implementations {
                let baseline_id = baseline.id.trim();
                if baseline_id.is_empty() {
                    continue;
                }
                let applies = experiment.baseline_refs.is_empty()
                    || experiment.baseline_refs.contains(&baseline.paper_ref);
                if !applies {
                    continue;
                }
                for seed in &experiment.seeds {
                    if let Some(cap) = pilot_shard_cap {
                        if experiment_shards.len() >= cap {
                            break;
                        }
                    }
                    experiment_shards.push(SimulationShard {
                        id: new_id(),
                        seed: *seed,
                        parameters: experiment.parameters.clone(),
                        experiment_id: experiment.id.clone(),
                        baseline: Some(baseline_id.to_owned()),
                    });
                }
            }
        }
        shards.extend(experiment_shards);
        let theory = self.store.record(&task.project_id, &plan.theory_ref)?;
        let theory_data: TheoryPackage = serde_json::from_value(theory.body.clone())?;
        let run = self.store.run(&task.run_id)?;
        if settings.git_mode == "auto_checkpoint" {
            let store = self.store.clone();
            tokio::task::spawn_blocking(move || {
                while store.process_checkpoint()? {}
                Ok::<_, anyhow::Error>(())
            })
            .await??;
        }
        let git_commit = self
            .store
            .checkpoint_for_stage(
                &task.run_id,
                task.research_revision,
                Stage::SimulationImplementation,
            )?
            .context("正式仿真前需要保存代码阶段的 Git 快照")?;
        let manifest = SimulationManifest {
            contract_version: CONTRACT_VERSION,
            id: new_id(),
            project_id: task.project_id.clone(),
            run_id: task.run_id.clone(),
            attempt_id: attempt.id.clone(),
            research_revision: task.research_revision,
            theory_ref: plan.theory_ref,
            experiment_ref: plan.experiment_ref,
            code_ref: reference(&code_record),
            git_commit: Some(git_commit),
            purpose: plan.purpose,
            proof_obligation_refs: theory_data
                .claims
                .iter()
                .flat_map(|c| c.proof_obligations.iter().map(|p| format!("{}: {p}", c.id)))
                .collect(),
            language: code.language,
            target_id: target.id.clone(),
            runtime_profile_id: profile.id.clone(),
            runtime_version: prepared.profile.version.clone().context("运行时版本缺失")?,
            executable: prepared.profile.executable,
            uv_executable: profile.uv_executable.clone(),
            environment_directory: prepared.setup_directory,
            environment_setup_revision: profile.revision,
            dependencies: code.dependencies,
            dependency_snapshot: prepared.dependency_snapshot,
            required_toolboxes: code.required_toolboxes,
            entrypoint: code.entrypoint,
            test_entrypoint: code.test_entrypoint,
            parameter_space: plan.parameter_space,
            seeds: plan.seeds,
            baseline_implementations: code.baseline_implementations,
            shards,
            metrics: plan.metrics,
            cpu: target.cpus_per_job as u32,
            memory_mb: target.memory_mb,
            gpu_devices: target.gpu_devices.clone(),
            expected_outputs: plan.expected_outputs,
            operation_timeout_seconds: 45,
            heartbeat_seconds: 3,
            result_schema: 1,
            owner: JobOwner {
                run_id: run.id,
                instance_id: run.owner_id,
                generation: run.owner_generation,
            },
        };
        manifest.validate()?;
        let receipt = ComputeReceipt {
            service: "compute".into(),
            manifest: manifest.clone(),
            target,
            code_directory: code_directory.to_string_lossy().into(),
        };
        let artifact = self.store.write_artifact(
            &task.project_id,
            Some(&task.run_id),
            task.research_revision,
            "simulation_manifest",
            "manifest.json",
            "application/json",
            &serde_json::to_vec_pretty(&manifest)?,
            Some(&attempt.id),
        )?;
        let record = self.science_record(
            task,
            attempt,
            "simulation_manifest",
            "冻结仿真合同",
            &manifest,
            EvidenceKind::Hypothesis,
            vec![
                reference(&environment),
                reference(&plan_record),
                reference(&code_record),
                ObjectRef {
                    id: artifact.id,
                    revision: artifact.revision,
                },
            ],
        )?;
        self.store.insert_record(&record)?;
        self.store
            .set_external_receipt(&attempt.id, &serde_json::to_value(&receipt)?)?;
        ssh.freeze_simulation(&manifest, &code_directory).await?;
        ssh.close().await?;
        Ok(receipt)
    }

    pub(super) async fn simulation_review_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        #[derive(Serialize, Deserialize)]
        struct Review {
            theory_ref: ObjectRef,
            conclusion: String,
            contradiction: bool,
            implementation_checked: bool,
            comparison_fair: bool,
            conforms_to_user_scope: bool,
            claim_assessments: Vec<Value>,
            negative_evidence: Vec<ObjectRef>,
            missing_evidence: Vec<String>,
            next_action: String,
            revision_instructions: Vec<String>,
            evidence_refs: Vec<ObjectRef>,
        }
        let theory = self.stage_one(task, "theory_package")?;
        let code = self.stage_one(task, "simulation_code")?;
        // The latest branch-visible result index identifies the frozen run and
        // attempt. Historical results must not create unrelated orphan findings.
        let result_index = self.stage_one(task, "simulation_result")?;
        let manifest =
            serde_json::from_value::<SimulationManifest>(result_index.body["manifest"].clone())
                .ok();
        let mut inputs = vec![result_index.clone()];
        for record in self.store.stage_records_for_branch(
            &task.project_id,
            "simulation_shard",
            task.research_revision,
            task.branch_id.as_deref(),
        )? {
            if manifest.as_ref().is_some_and(|manifest| {
                record.body["manifest_id"].as_str() == Some(manifest.id.as_str())
                    || (record.body["result"]["run_id"].as_str() == Some(manifest.run_id.as_str())
                        && record.body["result"]["attempt_id"].as_str()
                            == Some(manifest.attempt_id.as_str()))
            }) {
                inputs.push(record);
            }
        }
        let analysis = analyze_experiments(&inputs);
        let mut deterministic_gate = experiment_review_gate(&analysis);
        let deterministic = self.science_record(
            task, attempt, "deterministic_experiment_review", "确定性实验完整性与统计复核",
            json!({"analysis": analysis, "gate": deterministic_gate, "result_ref": reference(&result_index)}),
            EvidenceKind::Inference, inputs.iter().map(reference).collect(),
        )?;
        self.store.insert_record(&deterministic)?;
        deterministic_gate.evidence = vec![reference(&deterministic)];
        if !deterministic_gate.passed {
            // Metric/output contract violations are fixable in code; feed the
            // exact gate reasons back instead of dead-ending the branch.
            let reason = format!(
                "确定性实验复核未通过，需要修复代码与指标输出：{}",
                deterministic_gate.reason
            );
            let mut reuse = simulation_reuse(true);
            reuse.extend(["experiment_claim_map", "simulation_plan"].map(Into::into));
            self.store.revise_route(
                task,
                attempt,
                Stage::SimulationImplementation,
                &reason,
                &[reference(&deterministic)],
                &reuse,
                usage.clone(),
            )?;
            return Ok(());
        }
        let generator = code.body["generator_model"]
            .as_str()
            .context("仿真代码缺少生成模型身份")?;
        let reply:ScienceReply<Review>=self.science_json(task,attempt,Some("reviewer"),
            "独立审查真实仿真结果。先核对理论版本、实验目的、输入与实现一致性、指标定义、随机种子与方差，再检查公平 baseline、复现程度、参数偏置、消融、统计显著性和替代解释。数值支持不改变 proof_status。没有真实 baseline 运行不能声称优于它。输出 {\"theory_ref\":{id,revision},\"conclusion\":字符串,\"contradiction\":bool,\"implementation_checked\":bool,\"comparison_fair\":bool,\"conforms_to_user_scope\":bool,\"claim_assessments\":[{\"claim_id\":字符串,\"status\":\"supported|refuted|inconclusive\",\"conditions\":字符串,\"evidence_refs\":[{id,revision}]}],\"negative_evidence\":[{id,revision}],\"missing_evidence\":[字符串],\"next_action\":\"revise_theory|revise_code|revise_experiment|complete|more_evidence\",\"revision_instructions\":[字符串],\"evidence_refs\":[{id,revision}]}。有冲突时先诊断，不能直接用改指标或删 baseline 化解；需改变用户边界则 conforms_to_user_scope=false。",
            {
                let mut context = self.science_context(task,&["research_context","theory_package","experiment_claim_map","simulation_result","simulation_shard","baseline_implementation"])?;
                context["deterministic_experiment_review"] = json!({"record_ref":reference(&deterministic),"analysis":analysis,"gate":deterministic_gate,"review_instruction":"遵守确定性检查。无置信区间时不得声称统计显著；种子标准误不含重复计入的分片内标准误。"});
                context
            },&BTreeSet::from([generator.to_owned()]),usage).await?;
        if reply.value.theory_ref != reference(&theory) {
            bail!("仿真复核引用了错误理论版本");
        }
        let refs = self.validate_model_refs(task, &reply.value)?;
        if refs.is_empty() {
            bail!("仿真复核未给出结果证据");
        }
        let record = self.science_record(
            task,
            attempt,
            "simulation_review",
            "独立仿真结果复核",
            reply.value,
            EvidenceKind::Inference,
            refs.into_iter()
                .chain([reply.trace, reference(&deterministic)])
                .collect(),
        )?;
        let gate = vec![reference(&record), reference(&deterministic)];
        self.finish_science_stage(
            task,
            attempt,
            vec![record],
            Stage::ResearchIteration,
            "复核保留支持、反驳与不可判定结论，数值证据未升级为数学证明",
            gate,
            &reply.identity,
            usage,
        )
    }

    pub(super) async fn iteration_stage(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let review = self.stage_one(task, "simulation_review")?;
        if review.body["conforms_to_user_scope"] != true && !self.scope_declined(task)? {
            let proposal = self.science_record(
                task,
                attempt,
                "scope_change_proposal",
                "仿真结果修订涉及用户边界",
                json!({
                    "original_brief": self.store.brief_at_revision(&task.project_id, task.research_revision)?,
                    "proposed_changes": review.body["revision_instructions"],
                    "reason": review.body["conclusion"],
                    "restart_stage": Stage::TheoryFormulation,
                    "state": "awaiting_user_decision"
                }),
                EvidenceKind::Inference,
                vec![reference(&review)],
            )?;
            self.store.insert_record(&proposal)?;
            bail!("仿真复核提出了超出用户目标或限制的修订，已保存建议并等待用户决定");
        }
        let action = review.body["next_action"]
            .as_str()
            .context("复核没有下一步建议")?;
        if action == "complete"
            && review.body["contradiction"] == false
            && review.body["implementation_checked"] == true
            && review.body["comparison_fair"] == true
        {
            return self.finish_science_stage(
                task,
                attempt,
                vec![],
                Stage::FinalValidation,
                "仿真复核建议进入最终证据检查，仍须核对计划完成条件",
                vec![reference(&review)],
                "iteration controller",
                usage,
            );
        }
        let next = match action {
            "revise_code" => Stage::SimulationImplementation,
            "revise_experiment" | "more_evidence" => Stage::ExperimentDesign,
            _ => Stage::TheoryFormulation,
        };
        let mut reuse = simulation_reuse(next != Stage::TheoryFormulation);
        if next == Stage::SimulationImplementation {
            reuse.extend(["experiment_claim_map", "simulation_plan"].map(Into::into));
        }
        let reason = format!(
            "仿真结果触发科研修订：{}；{}",
            review.body["conclusion"], review.body["revision_instructions"]
        );
        self.store.revise_route(
            task,
            attempt,
            next,
            &reason,
            &[reference(&review)],
            &reuse,
            usage.clone(),
        )?;
        Ok(())
    }
}

/// Shared deterministic gate: missing or invalid evidence is a hard stop before
/// any model call; unavailable CIs alone do not invalidate descriptive evidence.
fn experiment_review_gate(analysis: &ExperimentAnalysis) -> GateCheck {
    let checks = analysis.checks.iter().chain(
        analysis
            .experiments
            .iter()
            .flat_map(|experiment| experiment.checks.iter()),
    );
    let failures = checks
        .filter(|check| check.blocking)
        .map(|check| format!("{}: {}", check.code, check.message))
        .collect::<Vec<_>>();
    let passed = !analysis.experiments.is_empty() && failures.is_empty();
    GateCheck {
        name: "确定性实验完整性与统计复核".into(),
        passed,
        reason: if analysis.experiments.is_empty() {
            "没有可核验的冻结实验与分片".into()
        } else if !passed {
            failures.join("；")
        } else {
            "冻结实验身份、种子、分片、单位、样本数与比较条件检查通过；区间仅在假设支持时提供"
                .into()
        },
        evidence: analysis
            .experiments
            .iter()
            .flat_map(|experiment| experiment.sources.clone())
            .chain(
                analysis
                    .checks
                    .iter()
                    .flat_map(|check| check.sources.clone()),
            )
            .collect(),
        reviewer: "deterministic experiment analysis".into(),
    }
}

#[cfg(test)]
mod experiment_review_tests {
    use super::*;
    use haopaper_storage::Store;
    #[test]
    fn empty_or_malformed_experiments_cannot_pass_the_review_gate() {
        assert!(!experiment_review_gate(&ExperimentAnalysis::default()).passed);
        let mut analysis = ExperimentAnalysis::default();
        analysis.checks.push(ExperimentCheck {
            code: "malformed_manifest".into(),
            message: "bad manifest".into(),
            blocking: true,
            sources: vec![],
        });
        assert!(!experiment_review_gate(&analysis).passed);
    }
    #[test]
    fn blocking_evidence_prevents_completion_but_missing_ci_does_not() {
        let summary = ExperimentSummary {
            manifest_id: "m".into(),
            project_id: "p".into(),
            run_id: "r".into(),
            attempt_id: "a".into(),
            research_revision: 1,
            purpose: "validation".into(),
            experiment_id: "e".into(),
            baseline: None,
            parameters: json!({}),
            expected_seeds: vec![1],
            observed_seeds: vec![1],
            missing_seeds: vec![],
            expected_shards: 1,
            completed_shards: 1,
            metrics: vec![ExperimentMetricSummary {
                name: "x".into(),
                unit: "ratio".into(),
                direction: "maximize".into(),
                conditions: json!({"channel":"AWGN"}),
                method: "mean".into(),
                seed_count: 1,
                sample_count: Some(10),
                mean: Some(0.5),
                seed_standard_error: None,
                confidence_interval: None,
                interval_unavailable_reason: Some("only one seed".into()),
                observations: vec![],
            }],
            sources: vec![],
            checks: vec![],
        };
        let mut analysis = ExperimentAnalysis {
            experiments: vec![summary],
            checks: vec![],
        };
        assert!(experiment_review_gate(&analysis).passed);
        analysis.experiments[0].checks.push(ExperimentCheck {
            code: "missing_seeds".into(),
            message: "seed 2 missing".into(),
            blocking: true,
            sources: vec![],
        });
        let gate = experiment_review_gate(&analysis);
        assert!(!gate.passed);
        assert!(gate.reason.contains("missing_seeds"));
    }
    #[test]
    fn resumed_repair_round_reads_failure_from_the_revision_record() {
        // A resumed SIMULATION_IMPLEMENTATION round clears run.reason on admit,
        // so the immutable revision record must still feed the previous
        // attempt's failure into the code-repair input.
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(directory.path().join("workspace")).unwrap());
        let project: Project =
            serde_json::from_value(store.create_project(&new_id(), "resume", "brief").unwrap())
                .unwrap();
        let run_id = project.active_run_id.clone();
        // Revision 1: a repair that restarted SIMULATION_IMPLEMENTATION.
        let failure = "c1_sym_mse 0.094 > 0.08；c2_uniqueness_gap 112 > 1e-3；zero-impairment loopback 17 ≠ 0";
        let revision = ResearchRevision {
            id: new_id(),
            project_id: project.id.clone(),
            number: 2,
            previous: 1,
            source_message_id: None,
            reason: failure.into(),
            brief: "brief".into(),
            changed_objects: vec![],
            affected_stages: vec![Stage::SimulationImplementation],
            impact_state: "applied".into(),
            created_at: now(),
        };
        store.insert_revision(&revision).unwrap();
        // The shared run has been admitted for the repair round: reason cleared.
        let mut run = store.run(&run_id).unwrap();
        run.research_revision = 2;
        run.reason = None;
        store.put_run(&run).unwrap();
        let task = ResearchTask {
            id: new_id(),
            project_id: project.id.clone(),
            run_id: run_id.clone(),
            branch_id: None,
            research_revision: 2,
            stage: Stage::SimulationImplementation,
            kind: "stage".into(),
            status: TaskStatus::Running,
            input: json!({}),
            dependencies: vec![],
            created_at: now(),
            updated_at: now(),
            reason: None,
            attempt_id: Some(new_id()),
        };
        let reason = simulation_code_revision_reason(&store, &task, None)
            .unwrap()
            .expect("resumed repair round must still carry the failure");
        assert!(
            reason.contains(failure),
            "revision reason lost on resume: {reason}"
        );
        // A non-repair revision (e.g. theory restart) must not leak it.
        let mut other = task.clone();
        other.research_revision = 3;
        let other_revision = ResearchRevision {
            id: new_id(),
            number: 3,
            reason: "理论修订".into(),
            affected_stages: vec![Stage::TheoryFormulation],
            ..revision.clone()
        };
        store.insert_revision(&other_revision).unwrap();
        let mut run3 = store.run(&run_id).unwrap();
        run3.research_revision = 3;
        run3.reason = None;
        store.put_run(&run3).unwrap();
        let reason3 = simulation_code_revision_reason(&store, &other, None).unwrap();
        assert!(
            reason3.is_none(),
            "non-SIMULATION_IMPLEMENTATION revision must not feed the code generator"
        );
    }
}

fn simulation_reuse(theory: bool) -> BTreeSet<String> {
    let mut kinds = BTreeSet::from(
        [
            "research_context",
            "document_set",
            "document_review",
            "evidence_claim",
            "evidence_chunk",
            "research_landscape",
            "problem_map",
            "research_limitation",
            "candidate_idea",
            "idea_search",
            "prior_work",
            "search_trace",
            "novelty_review",
            "debate",
            "selected_topic",
        ]
        .map(Into::into),
    );
    if theory {
        kinds.extend(["theory_package", "theory_review"].map(Into::into));
    }
    kinds
}

/// Repair feedback for the code generator. A branch never rewrites the shared
/// run, so its review/failure records are read directly. The main line reads
/// run.reason, but a resumed repair round clears it on admit, so the durable
/// revision record is consulted when this revision restarted
/// SIMULATION_IMPLEMENTATION. Branch/pilot behaviour is unchanged.
fn simulation_code_revision_reason(
    store: &Store,
    task: &ResearchTask,
    run_reason: Option<String>,
) -> Result<Option<String>> {
    if let Some(branch_id) = task.branch_id.as_deref() {
        let mut reasons = vec![];
        for (kind, label) in [
            ("review_restart", "用户重审理由"),
            ("failure_report", "上次执行失败"),
        ] {
            if let Some(reason) = store
                .stage_records_for_branch(
                    &task.project_id,
                    kind,
                    task.research_revision,
                    Some(branch_id),
                )?
                .last()
                .and_then(|record| record.body["reason"].as_str())
            {
                reasons.push(format!("{label}：{reason}"));
            }
        }
        if reasons.is_empty() {
            Ok(run_reason)
        } else {
            Ok(Some(reasons.join("；")))
        }
    } else if run_reason.is_some() {
        Ok(run_reason)
    } else {
        // A resumed repair round clears run.reason; the immutable revision
        // record stores the failure that triggered the repair.
        let revision = store.revision_at(&task.project_id, task.research_revision)?;
        Ok(if revision
            .affected_stages
            .contains(&Stage::SimulationImplementation)
        {
            Some(revision.reason)
        } else {
            None
        })
    }
}

fn branch_segment(task: &ResearchTask) -> &str {
    task.branch_id
        .as_deref()
        .filter(|id| {
            !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .unwrap_or("root")
}
