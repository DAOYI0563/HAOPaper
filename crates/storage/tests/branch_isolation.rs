use haopaper_domain::*;
use haopaper_storage::Store;
use serde_json::json;
use std::fs;

fn setup() -> (tempfile::TempDir, Store, Project, ResearchBranch) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let p: Project = serde_json::from_value(
        store
            .create_project(&new_id(), "isolation", "branch evidence")
            .unwrap(),
    )
    .unwrap();
    let b: ResearchBranch = serde_json::from_value(
        store
            .create_branch(&new_id(), &p.id, None, "child", "hypothesis", "falsifier")
            .unwrap(),
    )
    .unwrap();
    (dir, store, p, b)
}

#[test]
fn sibling_evidence_is_not_stage_input() {
    let (_dir, store, p, b) = setup();
    let sibling: ResearchBranch = serde_json::from_value(
        store
            .create_branch(
                &new_id(),
                &p.id,
                None,
                "sibling",
                "other hypothesis",
                "other falsifier",
            )
            .unwrap(),
    )
    .unwrap();
    for (id, branch) in [
        ("shared", None),
        ("own", Some(b.id.clone())),
        ("sibling", Some(sibling.id.clone())),
    ] {
        store
            .insert_record(&Record {
                id: id.into(),
                project_id: p.id.clone(),
                run_id: Some(p.active_run_id.clone()),
                branch_id: branch,
                revision: 1,
                research_revision: 1,
                kind: "theory_package".into(),
                title: id.into(),
                body: json!({}),
                evidence_kind: EvidenceKind::Theoretical,
                applicability: Applicability::Current,
                source_refs: vec![],
                attempt_id: None,
                created_at: now(),
            })
            .unwrap();
    }
    let records = store.stage_records(&p.id, "theory_package", 1).unwrap();
    let branch_records = store
        .stage_records_for_branch(&p.id, "theory_package", 1, Some(&b.id))
        .unwrap();
    assert_eq!(
        branch_records
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        vec!["own"]
    );
    assert!(
        store
            .validate_branch_refs(
                &p.id,
                Some(&b.id),
                &[ObjectRef {
                    id: "sibling".into(),
                    revision: 1
                }]
            )
            .is_err()
    );
    assert_eq!(
        records.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        vec!["shared"]
    );
}

fn result_fixture(
    store: &Store,
    p: &Project,
    branch: Option<&str>,
    value: f64,
    direction: &str,
    seed: u64,
) -> ObjectRef {
    let attempt = new_id();
    let shard = new_id();
    let manifest = new_id();
    let owner = json!({"run_id":p.active_run_id,"instance_id":new_id(),"generation":1});
    let reference = json!({"id":new_id(),"revision":1});
    let frozen = json!({"contract_version":CONTRACT_VERSION,"id":manifest,"project_id":p.id,"run_id":p.active_run_id,"attempt_id":attempt,"research_revision":1,"theory_ref":reference,"experiment_ref":reference,"code_ref":reference,"git_commit":null,"purpose":"validation","proof_obligation_refs":[],"language":"python","target_id":"fixture","runtime_profile_id":"fixture","runtime_version":"3.12","executable":"python","uv_executable":null,"environment_directory":"fixture","environment_setup_revision":1,"dependencies":[],"dependency_snapshot":"frozen","required_toolboxes":[],"entrypoint":"main.py","test_entrypoint":"test.py","parameter_space":{},"seeds":[seed],"baseline_implementations":[],"shards":[{"id":shard,"seed":seed,"parameters":{"n":10},"experiment_id":"heldout","baseline":null}],"metrics":[{"name":"loss","unit":"ratio","definition":"heldout loss","direction":direction}],"cpu":1,"memory_mb":128,"gpu_devices":[],"expected_outputs":["result.json"],"operation_timeout_seconds":10,"heartbeat_seconds":1,"result_schema":1,"owner":owner});
    let record = Record {
        id: new_id(),
        project_id: p.id.clone(),
        run_id: Some(p.active_run_id.clone()),
        branch_id: branch.map(str::to_owned),
        revision: 1,
        research_revision: 1,
        kind: "simulation_shard".into(),
        title: "validated shard".into(),
        body: json!({"manifest_id":manifest,"receipt":{"contract_version":CONTRACT_VERSION,"manifest_id":manifest,"run_id":p.active_run_id,"attempt_id":attempt,"shard_id":shard,"owner":owner,"backend":"direct","scheduler_id":null,"state":"succeeded","supervisor_pid":1,"process_pid":2,"process_start":"start","boot_id":"boot","submitted_at":now(),"started_at":now(),"finished_at":now(),"heartbeat_at":now(),"exit_code":0,"elapsed_seconds":1.0,"error":null,"output_directory":"fixture","artifacts":[]},"result":{"schema_version":1,"run_id":p.active_run_id,"attempt_id":attempt,"shard_id":shard,"seed":seed,"parameters":{"n":10},"metrics":[{"name":"loss","unit":"ratio","value":value,"standard_error":null,"sample_count":10,"method":"mean","conditions":{"split":"heldout"}}],"files":[],"notes":[]}}),
        evidence_kind: EvidenceKind::Simulation,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: Some(attempt),
        created_at: now(),
    };
    store.insert_record(&record).unwrap();
    let shard_ref = ObjectRef {
        id: record.id.clone(),
        revision: 1,
    };
    let summary = Record {
        id: new_id(),
        kind: "simulation_result".into(),
        body: json!({"manifest":frozen,"shards":[shard_ref]}),
        source_refs: vec![shard_ref],
        ..record
    };
    store.insert_record(&summary).unwrap();
    ObjectRef {
        id: summary.id,
        revision: 1,
    }
}

#[test]
fn actual_minimize_results_merge_and_mismatched_seeds_fail() {
    let (_dir, store, p, b) = setup();
    store.activate_branch(&new_id(), &p.id, &b.id).unwrap();
    let test = result_fixture(&store, &p, Some(&b.id), 0.2, "minimize", 42);
    let wrong = result_fixture(&store, &p, None, 0.8, "minimize", 43);
    assert!(
        store
            .bind_branch_evaluation(&new_id(), &p.id, &b.id, "loss", test.clone(), wrong, 0.05)
            .is_err()
    );
    let trunk = result_fixture(&store, &p, None, 0.8, "minimize", 42);
    store
        .record_branch_evaluation(
            &new_id(),
            &p.id,
            &b.id,
            Some("loss".into()),
            None,
            None,
            Some(999.0),
            Some(998.0),
            None,
            None,
        )
        .unwrap();
    let bound = store
        .bind_branch_evaluation(&new_id(), &p.id, &b.id, "loss", test, trunk, 0.05)
        .unwrap();
    assert_eq!(bound["test_metric"], 0.2);
    let integrity = Record {
        id: new_id(),
        project_id: p.id.clone(),
        run_id: Some(p.active_run_id.clone()),
        branch_id: Some(b.id.clone()),
        revision: 1,
        research_revision: 1,
        kind: "integrity_report".into(),
        title: "audit".into(),
        body: json!({"passed":true}),
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: now(),
    };
    store.insert_record(&integrity).unwrap();
    assert!(
        store
            .merge_branch(&new_id(), &p.id, &b.id, "loss improved")
            .is_ok()
    );
}

#[test]
fn legacy_branches_deserialize_without_claiming_validated_provenance() {
    let (_dir, _store, _p, b) = setup();
    let mut value = serde_json::to_value(b).unwrap();
    value.as_object_mut().unwrap().remove("execution");
    value.as_object_mut().unwrap().remove("evaluation");
    let restored: ResearchBranch = serde_json::from_value(value).unwrap();
    assert!(restored.execution.is_none());
    assert!(restored.evaluation.is_none());
}

#[test]
fn maximize_and_minimize_use_opposite_comparisons() {
    for (direction, test, control, merges) in [
        ("minimize", 0.9, 0.8, false),
        ("maximize", 0.9, 0.8, true),
        ("maximize", 0.7, 0.8, false),
    ] {
        let (_dir, store, p, b) = setup();
        store.activate_branch(&new_id(), &p.id, &b.id).unwrap();
        let test = result_fixture(&store, &p, Some(&b.id), test, direction, 42);
        let trunk = result_fixture(&store, &p, None, control, direction, 42);
        store
            .bind_branch_evaluation(&new_id(), &p.id, &b.id, "loss", test, trunk, 0.05)
            .unwrap();
        store
            .insert_record(&Record {
                id: new_id(),
                project_id: p.id.clone(),
                run_id: Some(p.active_run_id.clone()),
                branch_id: Some(b.id.clone()),
                revision: 1,
                research_revision: 1,
                kind: "integrity_report".into(),
                title: "audit".into(),
                body: json!({"passed":true}),
                evidence_kind: EvidenceKind::Inference,
                applicability: Applicability::Current,
                source_refs: vec![],
                attempt_id: None,
                created_at: now(),
            })
            .unwrap();
        assert_eq!(
            store
                .merge_branch(&new_id(), &p.id, &b.id, "direction check")
                .is_ok(),
            merges,
            "{direction}"
        );
    }
}

#[test]
fn explicit_inheritance_is_frozen_and_excludes_new_parent_records() {
    let (_dir, store, p, b) = setup();
    let template = Record {
        id: new_id(),
        project_id: p.id.clone(),
        run_id: Some(p.active_run_id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "theory_package".into(),
        title: "parent".into(),
        body: json!({}),
        evidence_kind: EvidenceKind::Theoretical,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: now(),
    };
    store.insert_record(&template).unwrap();
    let inherited = ObjectRef {
        id: template.id.clone(),
        revision: 1,
    };
    store
        .start_branch(
            &new_id(),
            &p.id,
            &b.id,
            Stage::TheoryFormulation,
            vec![inherited.clone()],
        )
        .unwrap();
    store
        .insert_record(&Record {
            revision: 2,
            body: json!({"new":true}),
            ..template
        })
        .unwrap();
    let records = store
        .stage_records_for_branch(&p.id, "theory_package", 1, Some(&b.id))
        .unwrap();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].revision, 1);
    assert!(
        store
            .start_branch(&new_id(), &p.id, &b.id, Stage::TheoryFormulation, vec![])
            .is_err()
    );
}

#[test]
fn branch_task_is_authoritative_for_children_records_gates_and_artifacts() {
    let (_dir, store, p, b) = setup();
    store
        .control_run(&new_id(), &p.id, RunControl::Start)
        .unwrap();
    store.admit_projects(1).unwrap();
    store
        .start_branch(&new_id(), &p.id, &b.id, Stage::TheoryFormulation, vec![])
        .unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(task.branch_id.as_deref(), Some(b.id.as_str()));
    let artifact = store
        .write_artifact(
            &p.id,
            Some(&task.run_id),
            1,
            "test",
            "proof.txt",
            "text/plain",
            b"proof",
            Some(&attempt.id),
        )
        .unwrap();
    assert_eq!(artifact.branch_id, task.branch_id);
    let record = Record {
        id: new_id(),
        project_id: p.id.clone(),
        run_id: Some(task.run_id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "theory_package".into(),
        title: "branch".into(),
        body: json!({}),
        evidence_kind: EvidenceKind::Theoretical,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: Some(attempt.id.clone()),
        created_at: now(),
    };
    store
        .complete_task(
            &task.id,
            &attempt.id,
            json!({}),
            vec![record],
            vec![GateCheck {
                name: "proof".into(),
                passed: true,
                reason: "checked".into(),
                evidence: vec![],
                reviewer: "test".into(),
            }],
            Some(Stage::TheoryVerification),
            Usage::default(),
        )
        .unwrap();
    assert_eq!(store.run(&task.run_id).unwrap().stage, Stage::ProjectIntake);
    assert_eq!(
        store
            .stage_records_for_branch(&p.id, "stage_gate", 1, Some(&b.id))
            .unwrap()
            .len(),
        1
    );
    let (child, child_attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(child.branch_id, task.branch_id);
    assert_eq!(child.stage, Stage::TheoryVerification);
    store
        .complete_task(
            &child.id,
            &child_attempt.id,
            json!({}),
            vec![],
            vec![GateCheck {
                name: "branch close".into(),
                passed: true,
                reason: "done".into(),
                evidence: vec![],
                reviewer: "test".into(),
            }],
            Some(Stage::Closed),
            Usage::default(),
        )
        .unwrap();
    let run = store.run(&task.run_id).unwrap();
    assert_eq!(run.status, RunStatus::Running);
    assert_eq!(run.stage, Stage::ProjectIntake);
    store
        .enqueue_manual_task(
            &new_id(),
            &p.id,
            "recheck_stage",
            json!({"branch_id":b.id,"restart_stage":"THEORY_FORMULATION","reason":"local recheck"}),
        )
        .unwrap();
    let (recheck, recheck_attempt) = store.claim_local_task().unwrap().unwrap();
    let trigger = Record {
        id: new_id(),
        project_id: p.id.clone(),
        run_id: Some(task.run_id.clone()),
        branch_id: Some(b.id.clone()),
        revision: 1,
        research_revision: 1,
        kind: "review_restart".into(),
        title: "restart".into(),
        body: json!({}),
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: Some(recheck_attempt.id.clone()),
        created_at: now(),
    };
    let trigger_ref = ObjectRef {
        id: trigger.id.clone(),
        revision: 1,
    };
    store.insert_record(&trigger).unwrap();
    store
        .revise_route(
            &recheck,
            &recheck_attempt,
            Stage::TheoryFormulation,
            "local retry",
            &[trigger_ref],
            &Default::default(),
            Usage::default(),
        )
        .unwrap();
    let (retried, retried_attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(retried.branch_id, task.branch_id);
    assert_eq!(retried.stage, Stage::TheoryFormulation);
    assert_eq!(store.project(&p.id).unwrap().revision, 1);
    store
        .fail_task(
            &retried.id,
            &retried_attempt.id,
            "branch failure",
            false,
            Usage::default(),
        )
        .unwrap();
    assert_eq!(store.run(&task.run_id).unwrap().status, RunStatus::Running);
    assert_eq!(
        store.branch(&p.id, &b.id).unwrap().status,
        BranchStatus::Blocked
    );
}

#[test]
fn explicit_paused_literature_repair_collects_terminal_child_failure() {
    let (_dir, store, p, _b) = setup();
    store
        .enqueue_manual_task(
            &new_id(),
            &p.id,
            "paper_full_text",
            json!({"retry":{"action":"parse"}}),
        )
        .unwrap();
    let (parent, attempt) = store
        .claim_task()
        .unwrap()
        .expect("explicit repair runs while paused");
    let child = ResearchTask {
        id: new_id(),
        project_id: p.id.clone(),
        run_id: p.active_run_id.clone(),
        branch_id: None,
        research_revision: 1,
        stage: Stage::PaperIngestion,
        kind: "document_review".into(),
        status: TaskStatus::Queued,
        input: json!({"automatic":true,"retry_token":"repair"}),
        dependencies: vec![],
        created_at: now(),
        updated_at: now(),
        reason: None,
        attempt_id: None,
    };
    store
        .defer_to_children(&parent.id, &attempt.id, vec![child], Usage::default())
        .unwrap();
    let (child, child_attempt) = store
        .claim_task()
        .unwrap()
        .expect("explicit repair child runs while paused");
    store
        .fail_task(
            &child.id,
            &child_attempt.id,
            "parse failed",
            false,
            Usage::default(),
        )
        .unwrap();
    let (resumed, _) = store
        .claim_task()
        .unwrap()
        .expect("parent can record failed repair result");
    assert_eq!(resumed.id, parent.id);
}

#[test]
fn manual_metrics_and_empty_results_cannot_authorize_minimize_merge() {
    let (_dir, store, p, b) = setup();
    store.activate_branch(&new_id(), &p.id, &b.id).unwrap();
    for (kind, body) in [
        ("simulation_result", json!({"shards":[]})),
        ("integrity_report", json!({"passed":true})),
    ] {
        store
            .insert_record(&Record {
                id: new_id(),
                project_id: p.id.clone(),
                run_id: Some(p.active_run_id.clone()),
                branch_id: Some(b.id.clone()),
                revision: 1,
                research_revision: 1,
                kind: kind.into(),
                title: kind.into(),
                body,
                evidence_kind: EvidenceKind::Simulation,
                applicability: Applicability::Current,
                source_refs: vec![],
                attempt_id: None,
                created_at: now(),
            })
            .unwrap();
    }
    store
        .record_branch_evaluation(
            &new_id(),
            &p.id,
            &b.id,
            Some("loss".into()),
            None,
            None,
            Some(0.9),
            Some(0.8),
            Some(0.01),
            None,
        )
        .unwrap();
    assert!(
        store
            .merge_branch(&new_id(), &p.id, &b.id, "typed numbers are not results")
            .is_err()
    );
}

#[test]
fn a_truncated_artifact_is_reported_not_read_as_whole() {
    let (_dir, store, p, _b) = setup();
    store
        .control_run(&new_id(), &p.id, RunControl::Start)
        .unwrap();
    let artifact = store
        .write_artifact(
            &p.id,
            None,
            1,
            "test",
            "manifest.json",
            "application/json",
            b"{\"contract_version\":1,\"shards\":[]}",
            None,
        )
        .unwrap();
    // Reading the intact file works and matches the recorded size.
    let path = store.artifact_path(&p.id, &artifact.id).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().len(), artifact.size);
    // A disk that filled mid-write leaves the file short; the cause must be stated.
    fs::write(&path, b"{\"contract_version\":1").unwrap();
    let error = store.artifact_path(&p.id, &artifact.id).unwrap_err().to_string();
    assert!(error.contains("截断"), "{error}");
    assert!(error.contains("manifest.json"), "{error}");
}

#[test]
fn syncing_an_artifact_size_restores_a_readable_material() {
    let (_dir, store, p, _b) = setup();
    store
        .control_run(&new_id(), &p.id, RunControl::Start)
        .unwrap();
    let artifact = store
        .write_artifact(
            &p.id,
            None,
            1,
            "test",
            "haopaper_model.py",
            "text/x-python",
            b"original",
            None,
        )
        .unwrap();
    // A local fix rewrites the file; the recorded size is stale until synced.
    let path = store.artifact_path(&p.id, &artifact.id).unwrap();
    fs::write(&path, b"original plus the missing outputs").unwrap();
    // A longer file still reads; only a short one is reported as truncated.
    assert_eq!(store.artifact(&p.id, &artifact.id).unwrap().size, 8);
    assert_eq!(store.sync_artifact_size(&p.id, &artifact.id).unwrap(), 33);
    let path = store.artifact_path(&p.id, &artifact.id).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), "original plus the missing outputs");
    assert_eq!(store.artifact(&p.id, &artifact.id).unwrap().size, 33);
}
