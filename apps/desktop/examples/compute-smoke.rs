use anyhow::{Context, Result, bail};
use haopaper_compute::NativeSsh;
use haopaper_domain::*;
use haopaper_storage::{CredentialStore, Store};
use serde_json::json;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

#[tokio::main]
async fn main() -> Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    let value = |key: &str| {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
            .cloned()
            .context(format!("missing {key}"))
    };
    let root = PathBuf::from(value("--workspace")?);
    let store = Store::open(root.join("workspace"))?;
    let settings = store.settings()?;
    let mut target = settings
        .compute_targets
        .iter()
        .find(|t| Some(&t.id) == settings.default_compute_target.as_ref())
        .context("No compute target")?
        .clone();
    let credential_dir = directories::ProjectDirs::from("com", "HAOPaper", "HAOPaper")
        .context("No user directory")?
        .data_local_dir()
        .join("credentials");
    let credentials = CredentialStore::new(credential_dir)?;
    let secret = credentials.get(target.credential_ref.as_deref().context("No credential")?)?;
    target.work_directory = format!(
        "{}/native-validation",
        target.work_directory.trim_end_matches('/')
    );
    let ssh = NativeSsh::connect(target.clone(), &secret, None).await?;
    let health = ssh.health().await?;
    let run_id = new_id();
    let attempt_id = new_id();
    let shard_id = new_id();
    let profile = RuntimeProfile {
        id: "native-smoke-python".into(),
        language: "python".into(),
        executable: health
            .runtimes
            .get("python")
            .cloned()
            .context("Python missing")?,
        uv_executable: Some(format!("{}/.local/bin/uv", health.home)),
        environment_directory: None,
        revision: 1,
        version: None,
        uv_version: None,
        checked_at: None,
        ready: false,
        required_toolboxes: vec![],
        reason: None,
    };
    ssh.deploy_runner(&PathBuf::from(value("--runner")?))
        .await?;
    let prepared = ssh
        .prepare_environment(&run_id, &new_id(), &profile, &[])
        .await?;
    let code = root.join("compute-smoke-code").join(&run_id);
    tokio::fs::create_dir_all(&code).await?;
    let source = r#"import argparse, json, os, random, statistics, time
parser=argparse.ArgumentParser(); parser.add_argument('--config',required=True); args=parser.parse_args()
with open(args.config,encoding='utf-8') as f: c=json.load(f)
os.makedirs(c['output_directory'],exist_ok=True)
with open(os.path.join(c['output_directory'],'executions.txt'),'a',encoding='utf-8') as f: f.write('started\n')
r=random.Random(c['seed']); values=[r.gauss(0,1) for _ in range(c['parameters']['n'])]
mean=statistics.mean(values)
with open(os.path.join(c['output_directory'],'samples.csv'),'w',encoding='utf-8') as f: f.write('sample\n'+'\n'.join(map(str,values)))
time.sleep(3)
result={k:c[k] for k in ['schema_version','run_id','attempt_id','shard_id','seed','parameters']}
result['metrics']=[{'name':'sample_mean','unit':'dimensionless','value':mean,'standard_error':statistics.stdev(values)/(len(values)**0.5),'sample_count':len(values),'method':'native_integration_fixture','conditions':c['parameters']}]
result['files']=['samples.csv','executions.txt']; result['notes']=['Software integration fixture; not a scientific novelty result.']
with open(os.path.join(c['output_directory'],'result.json'),'w',encoding='utf-8') as f: json.dump(result,f,allow_nan=False)
"#;
    tokio::fs::write(code.join("entry.py"), source).await?;
    let shard = SimulationShard {
        id: shard_id,
        seed: 42,
        parameters: json!({"n":256}),
        experiment_id: "native_integration_fixture".into(),
        baseline: None,
    };
    let manifest = SimulationManifest {
        contract_version: 1,
        id: new_id(),
        project_id: new_id(),
        run_id: run_id.clone(),
        attempt_id,
        research_revision: 1,
        theory_ref: ObjectRef {
            id: new_id(),
            revision: 1,
        },
        experiment_ref: ObjectRef {
            id: new_id(),
            revision: 1,
        },
        code_ref: ObjectRef {
            id: new_id(),
            revision: 1,
        },
        git_commit: None,
        purpose: "exploration".into(),
        proof_obligation_refs: vec![],
        language: "python".into(),
        target_id: target.id.clone(),
        runtime_profile_id: profile.id,
        runtime_version: prepared.profile.version.context("No version")?,
        executable: prepared.profile.executable,
        uv_executable: profile.uv_executable,
        environment_directory: prepared.setup_directory,
        environment_setup_revision: 1,
        dependencies: vec![],
        dependency_snapshot: prepared.dependency_snapshot,
        required_toolboxes: vec![],
        entrypoint: "entry.py".into(),
        test_entrypoint: "entry.py".into(),
        parameter_space: shard.parameters.clone(),
        seeds: vec![42],
        baseline_implementations: vec![],
        shards: vec![shard.clone()],
        metrics: vec![MetricDefinition {
            name: "sample_mean".into(),
            unit: "dimensionless".into(),
            definition: "arithmetic mean of generated samples".into(),
            direction: "none".into(),
        }],
        cpu: 1,
        memory_mb: 128,
        gpu_devices: vec![],
        expected_outputs: vec!["result.json".into(), "samples.csv".into()],
        operation_timeout_seconds: 45,
        heartbeat_seconds: 1,
        result_schema: 1,
        owner: JobOwner {
            run_id,
            instance_id: store.instance_id.clone(),
            generation: 1,
        },
    };
    tokio::fs::write(
        code.join("../manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )
    .await?;
    ssh.freeze_simulation(&manifest, &code).await?;
    let first = ssh.submit_shard(&manifest, &shard).await?;
    let duplicate = ssh.submit_shard(&manifest, &shard).await?;
    assert_eq!(first.shard_id, duplicate.shard_id);
    ssh.close().await?;
    drop(ssh);
    let ssh = NativeSsh::connect(target, &secret, None).await?;
    let start = Instant::now();
    let receipt = loop {
        let receipt = ssh.query_shard(&manifest, &shard).await?;
        if matches!(
            receipt.state,
            JobStatus::Succeeded | JobStatus::Failed | JobStatus::Cancelled | JobStatus::Unknown
        ) {
            break receipt;
        }
        if start.elapsed() > Duration::from_secs(60) {
            bail!(
                "Observation window expired; preserve job {} for further query",
                shard.id
            );
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    };
    let destination = root.join("compute-smoke-result").join(&manifest.id);
    let result = ssh
        .collect_shard(&manifest, &shard, &receipt, &destination)
        .await?;
    if receipt.state != JobStatus::Succeeded {
        bail!("Remote fixture did not succeed: {:?}", receipt.error);
    }
    assert_eq!(
        tokio::fs::read_to_string(destination.join("outputs/executions.txt")).await?,
        "started\n"
    );
    let result = result.context("Result missing")?;
    assert_eq!(result.metrics[0].sample_count, Some(256));
    assert_eq!(result.metrics[0].value.is_some(), true);
    ssh.close().await?;
    println!(
        "Native Windows SSH/SFTP PASS: environment preparation, detached execution, duplicate submission, reconnect, result validation and raw data download. Run {}",
        manifest.run_id
    );
    Ok(())
}
