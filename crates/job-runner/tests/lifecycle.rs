#![cfg(target_os = "linux")]
use haopaper_domain::*;
use serde_json::json;
use std::{
    fs,
    process::Command,
    time::{Duration, Instant},
};

fn fixture(root: &std::path::Path) -> SimulationManifest {
    let run = new_id();
    let attempt = new_id();
    let shard = new_id();
    SimulationManifest {
        contract_version: CONTRACT_VERSION,
        id: new_id(),
        project_id: new_id(),
        run_id: run.clone(),
        attempt_id: attempt,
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
        proof_obligation_refs: vec!["pending".into()],
        language: "python".into(),
        target_id: "fixture".into(),
        runtime_profile_id: "shell-fixture".into(),
        runtime_version: "fixture".into(),
        executable: "/bin/sh".into(),
        uv_executable: None,
        environment_directory: root.to_string_lossy().into(),
        environment_setup_revision: 1,
        dependencies: vec![],
        dependency_snapshot: "no dependencies".into(),
        required_toolboxes: vec![],
        entrypoint: "entry.sh".into(),
        test_entrypoint: "entry.sh".into(),
        parameter_space: json!({}),
        seeds: vec![42],
        baseline_implementations: vec![],
        shards: vec![SimulationShard {
            id: shard,
            seed: 42,
            parameters: json!({"n":4}),
            experiment_id: "e1".into(),
            baseline: None,
        }],
        metrics: vec![MetricDefinition {
            name: "value".into(),
            unit: "dimensionless".into(),
            definition: "fixture value".into(),
            direction: "none".into(),
        }],
        cpu: 1,
        memory_mb: 128,
        gpu_devices: vec![],
        expected_outputs: vec!["result.json".into()],
        operation_timeout_seconds: 10,
        heartbeat_seconds: 1,
        result_schema: 1,
        owner: JobOwner {
            run_id: run,
            instance_id: new_id(),
            generation: 1,
        },
    }
}

fn invoke(
    root: &std::path::Path,
    m: &SimulationManifest,
    command: &str,
    extra: &[&str],
) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_haopaper-job-runner"))
        .args([
            command,
            "--root",
            root.to_str().unwrap(),
            "--run",
            &m.run_id,
            "--manifest",
            &m.id,
            "--shard",
            &m.shards[0].id,
        ])
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn duplicate_submission_runs_once_and_stale_controller_is_rejected() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join(".haopaper-managed"), "fixture").unwrap();
    let m = fixture(root.path());
    let path = root
        .path()
        .join("runs")
        .join(&m.run_id)
        .join("simulations")
        .join(&m.id);
    fs::create_dir_all(path.join("code")).unwrap();
    let result = ShardResult {
        schema_version: 1,
        run_id: m.run_id.clone(),
        attempt_id: m.attempt_id.clone(),
        shard_id: m.shards[0].id.clone(),
        seed: 42,
        parameters: json!({"n":4}),
        metrics: vec![MetricResult {
            name: "value".into(),
            unit: "dimensionless".into(),
            value: Some(2.0),
            standard_error: None,
            sample_count: Some(4),
            method: "fixture".into(),
            conditions: json!({}),
        }],
        files: vec![],
        notes: vec!["test fixture, not scientific evidence".into()],
    };
    let script = format!(
        "printf 'executed\\n' >> '{}'/execution-count\ncat > \"$HAOPAPER_OUTPUT/result.json\" <<'RESULT'\n{}\nRESULT\nsleep 1\n",
        path.display(),
        serde_json::to_string(&result).unwrap()
    );
    fs::write(path.join("code/entry.sh"), script).unwrap();
    fs::write(path.join("manifest.json"), serde_json::to_vec(&m).unwrap()).unwrap();
    let claim = invoke(
        root.path(),
        &m,
        "claim",
        &["--instance", &m.owner.instance_id, "--generation", "1"],
    );
    assert!(
        claim.status.success(),
        "{}",
        String::from_utf8_lossy(&claim.stderr)
    );
    for _ in 0..2 {
        let result = invoke(root.path(), &m, "submit", &["--backend", "direct"]);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let output = invoke(root.path(), &m, "query", &[]);
        assert!(output.status.success());
        let receipt: JobReceipt = serde_json::from_slice(&output.stdout).unwrap();
        if receipt.state == JobStatus::Succeeded {
            assert_eq!(receipt.exit_code, Some(0));
            assert!(
                receipt
                    .artifacts
                    .iter()
                    .any(|f| f.path == "outputs/result.json")
            );
            break;
        }
        assert!(Instant::now() < deadline, "{receipt:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        fs::read_to_string(path.join("execution-count")).unwrap(),
        "executed\n"
    );
    let next = new_id();
    let transfer = invoke(
        root.path(),
        &m,
        "handoff",
        &[
            "--instance",
            &m.owner.instance_id,
            "--generation",
            "1",
            "--to-instance",
            &next,
        ],
    );
    assert!(transfer.status.success());
    let duplicate_transfer = invoke(
        root.path(),
        &m,
        "handoff",
        &[
            "--instance",
            &m.owner.instance_id,
            "--generation",
            "1",
            "--to-instance",
            &next,
        ],
    );
    assert!(duplicate_transfer.status.success());
    assert_eq!(
        serde_json::from_slice::<JobOwner>(&duplicate_transfer.stdout)
            .unwrap()
            .generation,
        2
    );
    assert!(
        !invoke(root.path(), &m, "submit", &["--backend", "direct"])
            .status
            .success()
    );
    let query = invoke(root.path(), &m, "query", &[]);
    assert!(
        query.status.success(),
        "old results remain readable after handoff"
    );
    let new_controller = invoke(
        root.path(),
        &m,
        "submit",
        &[
            "--backend",
            "direct",
            "--instance",
            &next,
            "--generation",
            "2",
        ],
    );
    assert!(
        new_controller.status.success(),
        "{}",
        String::from_utf8_lossy(&new_controller.stderr)
    );
    assert_eq!(
        fs::read_to_string(path.join("execution-count")).unwrap(),
        "executed\n"
    );
}

#[test]
fn server_restart_does_not_resubmit_unknown_work() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join(".haopaper-managed"), "fixture").unwrap();
    let m = fixture(root.path());
    let path = root
        .path()
        .join("runs")
        .join(&m.run_id)
        .join("simulations")
        .join(&m.id);
    let job = path.join("jobs").join(&m.shards[0].id);
    fs::create_dir_all(&job).unwrap();
    fs::write(path.join("manifest.json"), serde_json::to_vec(&m).unwrap()).unwrap();
    let r = JobReceipt {
        contract_version: CONTRACT_VERSION,
        manifest_id: m.id.clone(),
        run_id: m.run_id.clone(),
        attempt_id: m.attempt_id.clone(),
        shard_id: m.shards[0].id.clone(),
        owner: m.owner.clone(),
        backend: "direct".into(),
        scheduler_id: None,
        state: JobStatus::Running,
        supervisor_pid: Some(1),
        process_pid: Some(1),
        process_start: Some("old".into()),
        boot_id: "previous-boot".into(),
        submitted_at: now(),
        started_at: Some(now()),
        finished_at: None,
        heartbeat_at: now(),
        exit_code: None,
        elapsed_seconds: 12.0,
        error: None,
        output_directory: job.join("outputs").to_string_lossy().into(),
        artifacts: vec![],
    };
    fs::write(job.join("receipt.json"), serde_json::to_vec(&r).unwrap()).unwrap();
    let output = invoke(root.path(), &m, "query", &[]);
    assert!(output.status.success());
    let result: JobReceipt = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result.state, JobStatus::Unknown);
    assert_eq!(result.elapsed_seconds, 12.0);
}
