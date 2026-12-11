use crate::{NativeSsh, validate_remote_root};
use anyhow::{Context, Result, bail};
use haopaper_domain::*;
use std::path::Path;
use tokio::io::AsyncReadExt;

pub const RUNNER_PATH: &str = "tools/job-runner-v5";

impl NativeSsh {
    pub async fn deploy_runner(&self, binary: &Path) -> Result<()> {
        self.ensure_project_root().await?;
        let path = format!("{}/{}", self.target.work_directory, RUNNER_PATH);
        let existing = self.execute(&path, &["version".into()], None, 20).await;
        if let Ok(result) = existing {
            if result.exit_code == 0 {
                let v: serde_json::Value = serde_json::from_str(&result.stdout)?;
                if v["contract_version"] == CONTRACT_VERSION && v["runner_protocol"] == 5 {
                    return Ok(());
                }
                bail!("远端作业监督协议不兼容，需要部署新版本路径");
            }
        }
        self.upload_file(binary, RUNNER_PATH, true).await?;
        self.chmod_executable(RUNNER_PATH).await?;
        let check = self.execute(&path, &["version".into()], None, 20).await?;
        if check.exit_code != 0 {
            bail!("Linux JobRunner 无法启动：{}", check.stderr);
        }
        let v: serde_json::Value = serde_json::from_str(&check.stdout)?;
        if v["contract_version"] != CONTRACT_VERSION || v["runner_protocol"] != 5 {
            bail!("远端 JobRunner 协议版本不兼容");
        }
        Ok(())
    }

    pub async fn claim_owner(&self, owner: &JobOwner) -> Result<JobOwner> {
        stable_id(&owner.run_id)?;
        let result = self
            .runner_command(
                "claim",
                &owner.run_id,
                None,
                None,
                &[
                    "--instance".into(),
                    owner.instance_id.clone(),
                    "--generation".into(),
                    owner.generation.to_string(),
                ],
            )
            .await?;
        Ok(serde_json::from_str(&result)?)
    }

    pub async fn freeze_simulation(
        &self,
        manifest: &SimulationManifest,
        code_directory: &Path,
    ) -> Result<()> {
        self.freeze_simulation_with_owner(manifest, code_directory, &manifest.owner)
            .await
    }

    pub async fn freeze_simulation_with_owner(
        &self,
        manifest: &SimulationManifest,
        code_directory: &Path,
        owner: &JobOwner,
    ) -> Result<()> {
        manifest.validate()?;
        validate_remote_root(&self.target.work_directory)?;
        if manifest.target_id != self.target.id {
            bail!("冻结配置与 SSH 目标不一致");
        }
        self.ensure_workdir_space().await?;
        self.claim_owner(owner).await?;
        let base = format!("runs/{}/simulations/{}", manifest.run_id, manifest.id);
        let root = std::fs::canonicalize(code_directory)?;
        for entry in walkdir::WalkDir::new(&root).follow_links(false) {
            let entry = entry?;
            if entry.file_type().is_symlink() {
                bail!("仿真代码包不允许符号链接");
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let relative = entry
                .path()
                .strip_prefix(&root)?
                .to_str()
                .context("代码文件名必须为 UTF-8")?
                .replace('\\', "/");
            relative_path(&relative)?;
            self.upload_file(entry.path(), &format!("{base}/code/{relative}"), true)
                .await?;
        }
        let expected = serde_json::to_vec_pretty(manifest)?;
        let relative = format!("{base}/manifest.json");
        self.upload_bytes(&expected, &relative)
            .await
            .context("远程仿真 Manifest 缺失、截断或与冻结合同不一致")?;
        let path = format!("{}/{relative}", self.target.work_directory.trim_end_matches('/'));
        let sftp = self.sftp().await?;
        let mut file = sftp.open(&path).await.context("远程仿真 Manifest 无法读取")?;
        if sftp.metadata(&path).await?.len() != expected.len() as u64 {
            bail!("远程仿真 Manifest 大小不符，可能为空或被截断");
        }
        let mut actual = Vec::with_capacity(expected.len());
        file.read_to_end(&mut actual).await?;
        verify_manifest_bytes(&actual, &expected)?;
        Ok(())
    }

    pub async fn submit_shard(
        &self,
        manifest: &SimulationManifest,
        shard: &SimulationShard,
    ) -> Result<JobReceipt> {
        self.submit_shard_with_owner(manifest, shard, &manifest.owner)
            .await
    }

    pub async fn submit_shard_with_owner(
        &self,
        manifest: &SimulationManifest,
        shard: &SimulationShard,
        owner: &JobOwner,
    ) -> Result<JobReceipt> {
        manifest.validate()?;
        self.ensure_workdir_space().await?;
        let raw = self
            .runner_command(
                "submit",
                &manifest.run_id,
                Some(&manifest.id),
                Some(&shard.id),
                &[
                    "--backend".into(),
                    self.target.backend.clone(),
                    "--instance".into(),
                    owner.instance_id.clone(),
                    "--generation".into(),
                    owner.generation.to_string(),
                ],
            )
            .await?;
        let receipt: JobReceipt = serde_json::from_str(&raw)?;
        verify_receipt(&receipt, manifest, shard)?;
        Ok(receipt)
    }

    pub async fn transfer_owner(
        &self,
        previous: &JobOwner,
        next_instance: &str,
    ) -> Result<JobOwner> {
        let result = self
            .runner_command(
                "handoff",
                &previous.run_id,
                None,
                None,
                &[
                    "--instance".into(),
                    previous.instance_id.clone(),
                    "--generation".into(),
                    previous.generation.to_string(),
                    "--to-instance".into(),
                    next_instance.into(),
                ],
            )
            .await?;
        let owner: JobOwner = serde_json::from_str(&result)?;
        if owner.run_id != previous.run_id
            || owner.instance_id != next_instance
            || owner.generation != previous.generation + 1
        {
            bail!("远程移交回执与请求不匹配");
        }
        Ok(owner)
    }

    pub async fn query_shard(
        &self,
        manifest: &SimulationManifest,
        shard: &SimulationShard,
    ) -> Result<JobReceipt> {
        let raw = self
            .runner_command(
                "query",
                &manifest.run_id,
                Some(&manifest.id),
                Some(&shard.id),
                &[],
            )
            .await?;
        let receipt: JobReceipt = serde_json::from_str(&raw)?;
        verify_receipt(&receipt, manifest, shard)?;
        Ok(receipt)
    }

    pub async fn cancel_shard(
        &self,
        manifest: &SimulationManifest,
        shard: &SimulationShard,
        owner: &JobOwner,
    ) -> Result<()> {
        self.runner_command(
            "cancel",
            &manifest.run_id,
            Some(&manifest.id),
            Some(&shard.id),
            &[
                "--instance".into(),
                owner.instance_id.clone(),
                "--generation".into(),
                owner.generation.to_string(),
            ],
        )
        .await?;
        Ok(())
    }

    pub async fn collect_shard(
        &self,
        manifest: &SimulationManifest,
        shard: &SimulationShard,
        receipt: &JobReceipt,
        destination: &Path,
    ) -> Result<Option<ShardResult>> {
        verify_receipt(receipt, manifest, shard)?;
        if !matches!(
            receipt.state,
            JobStatus::Succeeded | JobStatus::Failed | JobStatus::Cancelled
        ) {
            bail!("远端作业没有已核实终态，不能把部分文件当作完整结果");
        }
        let base = format!(
            "runs/{}/simulations/{}/jobs/{}",
            manifest.run_id, manifest.id, shard.id
        );
        for file in &receipt.artifacts {
            relative_path(&file.path)?;
            self.download_file(
                &format!("{base}/{}", file.path),
                &destination.join(&file.path),
                Some(file.size),
            )
            .await?;
        }
        tokio::fs::create_dir_all(destination).await?;
        tokio::fs::write(
            destination.join("receipt.json"),
            serde_json::to_vec_pretty(receipt)?,
        )
        .await?;
        let result_file = destination.join("outputs/result.json");
        let result_bytes = if result_file.is_file() {
            Some(tokio::fs::read(&result_file).await?)
        } else {
            None
        };
        parse_collected_result(
            result_bytes.as_deref(),
            manifest,
            shard,
            receipt.state == JobStatus::Succeeded,
        )
    }

    async fn runner_command(
        &self,
        command: &str,
        run: &str,
        manifest: Option<&str>,
        shard: Option<&str>,
        extra: &[String],
    ) -> Result<String> {
        stable_id(run)?;
        let mut args = vec![
            command.into(),
            "--root".into(),
            self.target.work_directory.clone(),
            "--run".into(),
            run.into(),
        ];
        if let Some(id) = manifest {
            stable_id(id)?;
            args.extend(["--manifest".into(), id.into()]);
        }
        if let Some(id) = shard {
            stable_id(id)?;
            args.extend(["--shard".into(), id.into()]);
        }
        args.extend(extra.iter().cloned());
        let result = self
            .execute(
                &format!("{}/{}", self.target.work_directory, RUNNER_PATH),
                &args,
                None,
                45,
            )
            .await?;
        if result.exit_code != 0 {
            bail!(
                "远程作业操作未成功（{}）：{}",
                result.exit_code,
                result.stderr
            );
        }
        Ok(result.stdout)
    }
}

fn verify_manifest_bytes(actual: &[u8], expected: &[u8]) -> Result<()> {
    serde_json::from_slice::<serde_json::Value>(actual)
        .context("远程仿真 Manifest 为空、截断或不是有效 JSON")?;
    if actual != expected {
        bail!("远程仿真 Manifest 与冻结合同不一致");
    }
    Ok(())
}

#[cfg(test)]
mod manifest_tests {
    use super::verify_manifest_bytes;

    #[test]
    fn rejects_empty_truncated_and_different_manifests() {
        let expected = br#"{"shards":[1]}"#;
        assert!(verify_manifest_bytes(expected, expected).is_ok());
        for actual in [&b""[..], &b"{\"shards\":"[..], &b"{}"[..]] {
            assert!(verify_manifest_bytes(actual, expected).is_err());
        }
    }
}

fn verify_receipt(
    receipt: &JobReceipt,
    manifest: &SimulationManifest,
    shard: &SimulationShard,
) -> Result<()> {
    if receipt.contract_version != CONTRACT_VERSION
        || receipt.manifest_id != manifest.id
        || receipt.attempt_id != manifest.attempt_id
        || receipt.run_id != manifest.run_id
        || receipt.shard_id != shard.id
    {
        bail!("远程回执不属于提交的运行、尝试和分片");
    }
    Ok(())
}

/// Validate `outputs/result.json` strictly on succeeded shards, while allowing failed or
/// cancelled shards (whose artifact file stays preserved on disk) to return `None` so
/// `simulation_execute_stage` emits `failure_report` and routes back to code repair.
fn parse_collected_result(
    bytes: Option<&[u8]>,
    manifest: &SimulationManifest,
    shard: &SimulationShard,
    succeeded: bool,
) -> Result<Option<ShardResult>> {
    let Some(bytes) = bytes else {
        if succeeded && shard.experiment_id != "unit_tests" {
            bail!("作业回执称成功，但指标结果缺失");
        }
        return Ok(None);
    };
    if succeeded {
        let result: ShardResult = serde_json::from_slice(bytes)?;
        result.validate(manifest, shard)?;
        return Ok(Some(result));
    }
    Ok(serde_json::from_slice::<ShardResult>(bytes)
        .ok()
        .filter(|result| result.validate(manifest, shard).is_ok()))
}

#[cfg(test)]
mod collect_tests {
    use super::parse_collected_result;
    use haopaper_domain::*;
    use serde_json::json;

    #[test]
    fn failed_shard_with_invalid_result_returns_none_instead_of_crashing_stage() {
        let run_id = new_id();
        let attempt_id = new_id();
        let shard_id = new_id();
        let manifest = SimulationManifest {
            contract_version: CONTRACT_VERSION,
            id: new_id(),
            project_id: new_id(),
            run_id: run_id.clone(),
            attempt_id: attempt_id.clone(),
            research_revision: 1,
            theory_ref: ObjectRef { id: new_id(), revision: 1 },
            experiment_ref: ObjectRef { id: new_id(), revision: 1 },
            code_ref: ObjectRef { id: new_id(), revision: 1 },
            git_commit: None,
            purpose: "exploration".into(),
            proof_obligation_refs: vec![],
            language: "python".into(),
            target_id: "t".into(),
            runtime_profile_id: "p".into(),
            runtime_version: "3.13".into(),
            executable: "python".into(),
            uv_executable: None,
            environment_directory: "/env".into(),
            environment_setup_revision: 1,
            dependencies: vec![],
            dependency_snapshot: "ok".into(),
            required_toolboxes: vec![],
            entrypoint: "main.py".into(),
            test_entrypoint: "test_model.py".into(),
            parameter_space: json!({}),
            seeds: vec![1],
            baseline_implementations: vec![],
            shards: vec![SimulationShard {
                id: shard_id.clone(),
                seed: 1,
                parameters: json!({}),
                experiment_id: "smoke".into(),
                baseline: None,
            }],
            metrics: vec![MetricDefinition {
                name: "ber".into(),
                unit: "dimensionless".into(),
                definition: "BER".into(),
                direction: "minimize".into(),
            }],
            cpu: 1,
            memory_mb: 128,
            gpu_devices: vec![],
            expected_outputs: vec![],
            operation_timeout_seconds: 10,
            heartbeat_seconds: 1,
            result_schema: 1,
            owner: JobOwner { run_id: run_id.clone(), instance_id: new_id(), generation: 1 },
        };
        let bad = serde_json::to_vec(&ShardResult {
            schema_version: 1,
            run_id,
            attempt_id,
            shard_id,
            seed: 1,
            parameters: json!({}),
            metrics: vec![MetricResult {
                name: "ber".into(),
                unit: "dB".into(),
                value: Some(0.01),
                standard_error: None,
                sample_count: Some(10),
                method: "primary".into(),
                conditions: json!({"split": "smoke"}),
            }],
            files: vec![],
            notes: vec![],
        })
        .unwrap();
        assert!(parse_collected_result(Some(&bad), &manifest, &manifest.shards[0], true).is_err());
        assert!(
            parse_collected_result(Some(&bad), &manifest, &manifest.shards[0], false)
                .unwrap()
                .is_none()
        );
    }
}
