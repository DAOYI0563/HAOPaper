use haopaper_domain::*;
use haopaper_storage::Store;
use serde_json::json;

fn setup() -> (tempfile::TempDir, Store, Project, ObjectRef) {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path()).unwrap();
    let project: Project = serde_json::from_value(
        store
            .create_project(&new_id(), "pilot", "Research a measurable mechanism")
            .unwrap(),
    )
    .unwrap();
    let evidence = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(project.active_run_id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "research_limitation".into(),
        title: "Known bottleneck".into(),
        body: json!({"bottleneck":"The baseline is sensitive to noise"}),
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: now(),
    };
    store.insert_record(&evidence).unwrap();
    let evidence_ref = ObjectRef {
        id: evidence.id,
        revision: 1,
    };
    let candidate = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(project.active_run_id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "candidate_idea".into(),
        title: "Adaptive mechanism".into(),
        body: json!({"idea":{"title":"Adaptive mechanism","research_question":"Does adaptive weighting improve noisy cases?",
            "real_world_problem":"Noise","importance":"Reliability","challenged_assumption":"Uniform trust",
            "new_mechanism":"Condition-dependent weighting","mathematical_core":"Weighted loss",
            "expected_theoretical_contribution":"A testable condition","expected_engineering_contribution":"Robustness",
            "why_now":"Available data","closest_prior_work":[],"limitation_refs":[evidence_ref],
            "novelty_hypothesis":"Condition-dependent weighting may differ","falsifier":"No improvement under noise",
            "minimum_pilot":"Paired noisy runs","simulation_plan":"Compare matched seeds","hardware_plan":null,
            "failure_value":"Identify failure conditions","risks":[],"evidence_refs":[evidence_ref]}}),
        evidence_kind: EvidenceKind::Hypothesis,
        applicability: Applicability::Current,
        source_refs: vec![evidence_ref],
        attempt_id: None,
        created_at: now(),
    };
    store.insert_record(&candidate).unwrap();
    (
        directory,
        store,
        project,
        ObjectRef {
            id: candidate.id,
            revision: 1,
        },
    )
}

fn create(store: &Store, project: &Project, candidate: ObjectRef, rounds: u32) -> ResearchBranch {
    serde_json::from_value(
        store
            .create_candidate_pilot(&new_id(), &project.id, candidate, rounds, 8)
            .unwrap(),
    )
    .unwrap()
}

fn pass_gate() -> Vec<GateCheck> {
    vec![GateCheck {
        name: "stage".into(),
        passed: true,
        reason: "fixture".into(),
        evidence: vec![],
        reviewer: "test".into(),
    }]
}

fn start(store: &Store, project: &Project, branch: &ResearchBranch) {
    store
        .start_branch(
            &new_id(),
            &project.id,
            &branch.id,
            Stage::TheoryFormulation,
            vec![],
        )
        .unwrap();
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    store.admit_projects(1).unwrap();
}

fn result(
    store: &Store,
    project: &Project,
    branch: Option<&str>,
    value: f64,
    seed: u64,
    purpose: &str,
) -> ObjectRef {
    let attempt = new_id();
    let shard = new_id();
    let manifest = new_id();
    let owner = json!({"run_id":project.active_run_id,"instance_id":new_id(),"generation":1});
    let reference = json!({"id":new_id(),"revision":1});
    let frozen = json!({"contract_version":CONTRACT_VERSION,"id":manifest,"project_id":project.id,"run_id":project.active_run_id,"attempt_id":attempt,"research_revision":1,"theory_ref":reference,"experiment_ref":reference,"code_ref":reference,"git_commit":null,"purpose":purpose,"proof_obligation_refs":[],"language":"python","target_id":"fixture","runtime_profile_id":"fixture","runtime_version":"3.12","executable":"python","uv_executable":null,"environment_directory":"fixture","environment_setup_revision":1,"dependencies":[],"dependency_snapshot":"frozen","required_toolboxes":[],"entrypoint":"main.py","test_entrypoint":"test.py","parameter_space":{},"seeds":[seed],"baseline_implementations":[],"shards":[{"id":shard,"seed":seed,"parameters":{"n":10},"experiment_id":"paired","baseline":null}],"metrics":[{"name":"loss","unit":"ratio","definition":"paired loss","direction":"minimize"}],"cpu":1,"memory_mb":128,"gpu_devices":[],"expected_outputs":["result.json"],"operation_timeout_seconds":10,"heartbeat_seconds":1,"result_schema":1,"owner":owner});
    let record = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(project.active_run_id.clone()),
        branch_id: branch.map(str::to_owned),
        revision: 1,
        research_revision: 1,
        kind: "simulation_shard".into(),
        title: "shard".into(),
        body: json!({"manifest_id":manifest,"receipt":{"contract_version":CONTRACT_VERSION,"manifest_id":manifest,"run_id":project.active_run_id,"attempt_id":attempt,"shard_id":shard,"owner":owner,"backend":"direct","scheduler_id":null,"state":"succeeded","supervisor_pid":1,"process_pid":2,"process_start":"start","boot_id":"boot","submitted_at":now(),"started_at":now(),"finished_at":now(),"heartbeat_at":now(),"exit_code":0,"elapsed_seconds":1.0,"error":null,"output_directory":"fixture","artifacts":[]},"result":{"schema_version":1,"run_id":project.active_run_id,"attempt_id":attempt,"shard_id":shard,"seed":seed,"parameters":{"n":10},"metrics":[{"name":"loss","unit":"ratio","value":value,"standard_error":null,"sample_count":10,"method":"mean","conditions":{"scenario":"noise"}}],"files":[],"notes":[]}}),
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

fn complete_review(
    store: &Store,
    project: &Project,
    branch: &ResearchBranch,
    candidate_result: ObjectRef,
) {
    let (first, first_attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(first.stage, Stage::TheoryFormulation);
    store
        .complete_task(
            &first.id,
            &first_attempt.id,
            json!({}),
            vec![],
            pass_gate(),
            Some(Stage::SimulationReview),
            Usage::default(),
        )
        .unwrap();
    let (review, attempt) = store.claim_task().unwrap().unwrap();
    let deterministic = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(project.active_run_id.clone()),
        branch_id: Some(branch.id.clone()),
        revision: 1,
        research_revision: 1,
        kind: "deterministic_experiment_review".into(),
        title: "check".into(),
        body: json!({"result_ref":candidate_result}),
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![candidate_result],
        attempt_id: Some(attempt.id.clone()),
        created_at: now(),
    };
    let deterministic_ref = ObjectRef {
        id: deterministic.id.clone(),
        revision: 1,
    };
    let scientific = Record {
        id: new_id(),
        kind: "simulation_review".into(),
        title: "review".into(),
        body: json!({"conclusion":"fixture"}),
        source_refs: vec![deterministic_ref],
        ..deterministic.clone()
    };
    store
        .complete_task(
            &review.id,
            &attempt.id,
            json!({}),
            vec![deterministic, scientific],
            pass_gate(),
            Some(Stage::ResearchIteration),
            Usage::default(),
        )
        .unwrap();
}

#[test]
fn pilot_inherits_refs_cited_inside_candidate_body() {
    let (_directory, store, project, original) = setup();
    let cited = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(project.active_run_id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "research_limitation".into(),
        title: "Cited only in the candidate body".into(),
        body: json!({"bottleneck":"Only the candidate body points here"}),
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: now(),
    };
    store.insert_record(&cited).unwrap();
    let cited_ref = ObjectRef {
        id: cited.id,
        revision: 1,
    };
    let mut candidate = store.record(&project.id, &original).unwrap();
    candidate.id = new_id();
    candidate.body["idea"]["limitation_refs"] = json!([cited_ref]);
    store.insert_record(&candidate).unwrap();
    let candidate_ref = ObjectRef {
        id: candidate.id,
        revision: 1,
    };
    assert!(!candidate.source_refs.contains(&cited_ref));
    let branch = create(&store, &project, candidate_ref.clone(), 1);
    start(&store, &project, &branch);
    let inherited = store
        .branch(&project.id, &branch.id)
        .unwrap()
        .execution
        .unwrap()
        .inherited_refs;
    assert!(inherited.contains(&candidate_ref));
    // A citation inside the candidate body is usable by the branch without an
    // extra manual start_branch evidence_refs argument.
    assert!(inherited.contains(&cited_ref));
}

#[test]
fn candidate_branch_freezes_selected_idea_and_stops_after_exploration() {
    let (_directory, store, project, candidate) = setup();
    assert!(
        store
            .create_candidate_pilot(&new_id(), &project.id, candidate.clone(), 4, 8)
            .is_err()
    );
    assert!(
        store
            .create_candidate_pilot(&new_id(), &project.id, candidate.clone(), 1, 0)
            .is_err()
    );
    let branch = create(&store, &project, candidate.clone(), 1);
    assert!(
        store
            .start_branch(
                &new_id(),
                &project.id,
                &branch.id,
                Stage::SimulationExecution,
                vec![]
            )
            .is_err()
    );
    start(&store, &project, &branch);
    let saved = store.branch(&project.id, &branch.id).unwrap();
    assert!(saved.execution.unwrap().inherited_refs.contains(&candidate));
    let selection = store
        .stage_records_for_branch(&project.id, "selected_topic", 1, Some(&branch.id))
        .unwrap();
    assert_eq!(selection.len(), 1);
    assert_eq!(selection[0].body["primary"], json!(candidate));
    let observed = result(&store, &project, Some(&branch.id), 0.3, 42, "exploration");
    complete_review(&store, &project, &branch, observed);
    assert!(
        store
            .branch(&project.id, &branch.id)
            .unwrap()
            .pilot
            .unwrap()
            .completed_at
            .is_some()
    );
    assert!(store.claim_task().unwrap().is_none());
    assert!(
        store
            .merge_branch(
                &new_id(),
                &project.id,
                &branch.id,
                "exploration is not final"
            )
            .is_err()
    );
}

#[test]
fn automatic_revisions_stop_at_the_saved_limit() {
    let (_directory, store, project, candidate) = setup();
    let branch = create(&store, &project, candidate, 1);
    start(&store, &project, &branch);
    for next in [
        Stage::TheoryVerification,
        Stage::TheoryFormulation,
        Stage::TheoryVerification,
        Stage::TheoryFormulation,
    ] {
        let (task, attempt) = store.claim_task().unwrap().unwrap();
        store
            .complete_task(
                &task.id,
                &attempt.id,
                json!({}),
                vec![],
                pass_gate(),
                Some(next),
                Usage::default(),
            )
            .unwrap();
    }
    let saved = store.branch(&project.id, &branch.id).unwrap();
    assert_eq!(saved.status, BranchStatus::Blocked);
    assert_eq!(saved.pilot.unwrap().revision_rounds, 1);
    assert!(store.claim_task().unwrap().is_none());
}

#[test]
fn pilot_comparison_requires_reviewed_matched_exploration_and_preserves_feedback() {
    let (_directory, store, project, candidate) = setup();
    let branch = create(&store, &project, candidate, 0);
    start(&store, &project, &branch);
    let observed = result(&store, &project, Some(&branch.id), 0.3, 42, "exploration");
    let control = result(&store, &project, None, 0.6, 42, "exploration");
    assert!(
        store
            .compare_candidate_pilot(
                &new_id(),
                &project.id,
                &branch.id,
                "loss",
                observed.clone(),
                control.clone(),
                0.1
            )
            .is_err()
    );
    complete_review(&store, &project, &branch, observed.clone());
    let wrong_seed = result(&store, &project, None, 0.6, 43, "exploration");
    assert!(
        store
            .compare_candidate_pilot(
                &new_id(),
                &project.id,
                &branch.id,
                "loss",
                observed.clone(),
                wrong_seed,
                0.1
            )
            .is_err()
    );
    let validation = result(&store, &project, None, 0.6, 42, "validation");
    assert!(
        store
            .compare_candidate_pilot(
                &new_id(),
                &project.id,
                &branch.id,
                "loss",
                observed.clone(),
                validation,
                0.1
            )
            .is_err()
    );
    let other = result(&store, &project, Some(&branch.id), 0.2, 42, "exploration");
    assert!(
        store
            .compare_candidate_pilot(
                &new_id(),
                &project.id,
                &branch.id,
                "loss",
                other,
                control.clone(),
                0.1
            )
            .is_err()
    );
    let comparison: Record = serde_json::from_value(
        store
            .compare_candidate_pilot(
                &new_id(),
                &project.id,
                &branch.id,
                "loss",
                observed,
                control,
                0.1,
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(comparison.body["observation"], "above_threshold");
    assert_eq!(comparison.body["scope"], "exploration_only");
    assert!(
        comparison.body["interpretation"]
            .as_str()
            .unwrap()
            .contains("未独立评分")
    );
    let feedback = ObjectRef {
        id: comparison.id,
        revision: comparison.revision,
    };
    let queued: CommandReceipt = serde_json::from_value(
        store
            .enqueue_candidate_evolution(&new_id(), &project.id, &branch.id, feedback.clone())
            .unwrap(),
    )
    .unwrap();
    let duplicate: CommandReceipt = serde_json::from_value(
        store
            .enqueue_candidate_evolution(&new_id(), &project.id, &branch.id, feedback)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(queued.object_id, duplicate.object_id);
    let (task, _) = store.claim_task().unwrap().unwrap();
    assert_eq!(task.kind, "idea_evolution");
    assert_eq!(task.branch_id.as_deref(), Some(branch.id.as_str()));
}

#[test]
fn manual_novelty_search_is_ordered_and_does_not_change_trunk_stage() {
    let (_directory, store, project, candidate) = setup();
    let receipt: CommandReceipt = serde_json::from_value(
        store
            .enqueue_candidate_novelty(&new_id(), &project.id, candidate.clone())
            .unwrap(),
    )
    .unwrap();
    let duplicate: CommandReceipt = serde_json::from_value(
        store
            .enqueue_candidate_novelty(&new_id(), &project.id, candidate)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(receipt.object_id, duplicate.object_id);
    assert!(store.claim_task().unwrap().is_none());
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    store.admit_projects(1).unwrap();
    let (search, attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(search.kind, "idea_search");
    store
        .complete_task(
            &search.id,
            &attempt.id,
            json!({}),
            vec![],
            vec![],
            None,
            Usage::default(),
        )
        .unwrap();
    let (review, _) = store.claim_task().unwrap().unwrap();
    assert_eq!(review.kind, "idea_novelty");
    assert_eq!(
        store.run(&project.active_run_id).unwrap().stage,
        Stage::ProjectIntake
    );
}

#[test]
fn failed_manual_novelty_search_preserves_trunk_and_cancels_dependent_review() {
    let (_directory, store, project, candidate) = setup();
    store
        .enqueue_candidate_novelty(&new_id(), &project.id, candidate)
        .unwrap();
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    store.admit_projects(1).unwrap();
    let (search, attempt) = store.claim_task().unwrap().unwrap();
    store
        .fail_task(
            &search.id,
            &attempt.id,
            "search unavailable",
            false,
            Usage::default(),
        )
        .unwrap();
    assert_eq!(
        store.run(&project.active_run_id).unwrap().status,
        RunStatus::Running
    );
    assert!(store.claim_task().unwrap().is_none());
    store
        .control_run(&new_id(), &project.id, RunControl::Pause)
        .unwrap();
    store
        .control_run(&new_id(), &project.id, RunControl::Resume)
        .unwrap();
    let original = store
        .snapshot(&project.id)
        .unwrap()
        .tasks
        .into_iter()
        .find(|task| task.id == search.id)
        .unwrap();
    assert_eq!(original.status, TaskStatus::Failed);
}

#[test]
fn failed_candidate_evolution_does_not_clear_an_unrelated_unknown_outcome() {
    let (_directory, store, project, candidate) = setup();
    let branch = create(&store, &project, candidate, 1);
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    store.admit_projects(1).unwrap();
    store
        .enqueue_manual_task(&new_id(), &project.id, "browser_action", json!({}))
        .unwrap();
    let (browser, browser_attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(browser.kind, "browser_action");
    store
        .start_branch(
            &new_id(),
            &project.id,
            &branch.id,
            Stage::TheoryFormulation,
            vec![],
        )
        .unwrap();
    store
        .fail_task(
            &browser.id,
            &browser_attempt.id,
            "remote outcome unknown",
            true,
            Usage::default(),
        )
        .unwrap();
    assert!(store.run(&project.active_run_id).unwrap().recovery_pending);
    let feedback = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(project.active_run_id.clone()),
        branch_id: Some(branch.id.clone()),
        revision: 1,
        research_revision: 1,
        kind: "failure_report".into(),
        title: "prior attempt".into(),
        body: json!({"scientific_rejection":false}),
        evidence_kind: EvidenceKind::Simulation,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: now(),
    };
    store.insert_record(&feedback).unwrap();
    store
        .enqueue_candidate_evolution(
            &new_id(),
            &project.id,
            &branch.id,
            ObjectRef {
                id: feedback.id,
                revision: 1,
            },
        )
        .unwrap();
    let (evolution, evolution_attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(evolution.kind, "idea_evolution");
    store
        .fail_task(
            &evolution.id,
            &evolution_attempt.id,
            "model unavailable",
            false,
            Usage::default(),
        )
        .unwrap();
    let run = store.run(&project.active_run_id).unwrap();
    assert!(run.recovery_pending);
    assert_eq!(run.status, RunStatus::Blocked);
}

#[test]
fn code_repairs_have_a_budget_separate_from_theory_revisions() {
    let (_directory, store, project, candidate) = setup();
    let branch = create(&store, &project, candidate, 1);
    start(&store, &project, &branch);
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    store
        .complete_task(
            &task.id,
            &attempt.id,
            json!({}),
            vec![],
            pass_gate(),
            Some(Stage::TheoryFormulation),
            Usage::default(),
        )
        .unwrap();
    assert_eq!(
        store
            .branch(&project.id, &branch.id)
            .unwrap()
            .pilot
            .unwrap()
            .revision_rounds,
        1
    );
    for next in [
        Stage::ExperimentDesign,
        Stage::SimulationDesign,
        Stage::SimulationImplementation,
    ] {
        let (task, attempt) = store.claim_task().unwrap().unwrap();
        store
            .complete_task(
                &task.id,
                &attempt.id,
                json!({}),
                vec![],
                pass_gate(),
                Some(next),
                Usage::default(),
            )
            .unwrap();
    }
    // The theory budget is exhausted; a simulation-phase repair still runs.
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(task.stage, Stage::SimulationImplementation);
    store
        .complete_task(
            &task.id,
            &attempt.id,
            json!({}),
            vec![],
            pass_gate(),
            Some(Stage::ExperimentDesign),
            Usage::default(),
        )
        .unwrap();
    let saved = store.branch(&project.id, &branch.id).unwrap();
    assert_ne!(saved.status, BranchStatus::Blocked);
    let pilot = saved.pilot.unwrap();
    assert_eq!(pilot.revision_rounds, 1);
    assert_eq!(pilot.code_revision_rounds, 1);
    assert_eq!(
        store.claim_task().unwrap().unwrap().0.stage,
        Stage::ExperimentDesign
    );
}

#[test]
fn branch_recheck_requeues_a_blocked_run_and_admits_its_own_project() {
    let (directory, store, project, candidate) = setup();
    let branch = create(&store, &project, candidate, 3);
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({})).unwrap();
    let _in_flight = store.claim_task().unwrap().unwrap();
    drop(store);
    let store = Store::open(directory.path()).unwrap();
    store.recover().unwrap();
    assert_eq!(
        store.run(&project.active_run_id).unwrap().status,
        RunStatus::Blocked
    );
    store
        .start_branch(
            &new_id(),
            &project.id,
            &branch.id,
            Stage::TheoryFormulation,
            vec![],
        )
        .unwrap();
    store
        .enqueue_manual_task(
            &new_id(),
            &project.id,
            "recheck_stage",
            json!({"branch_id":branch.id,"restart_stage":"THEORY_FORMULATION","reason":"local recheck"}),
        )
        .unwrap();
    let (recheck, recheck_attempt) = store.claim_local_task().unwrap().unwrap();
    let trigger = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(project.active_run_id.clone()),
        branch_id: Some(branch.id.clone()),
        revision: 1,
        research_revision: 1,
        kind: "review_restart".into(),
        title: "restart".into(),
        body: json!({"reason":"local retry"}),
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
    assert_eq!(
        store.run(&project.active_run_id).unwrap().status,
        RunStatus::Queued,
        "an explicit branch recheck requeues the blocked shared run"
    );
    let admitted = store.admit_projects(1).unwrap();
    assert_eq!(admitted.len(), 1);
    assert_eq!(admitted[0].project_id, project.id);
    let (retried, _) = store.claim_task().unwrap().unwrap();
    assert_eq!(retried.stage, Stage::TheoryFormulation);
    assert_eq!(retried.branch_id.as_deref(), Some(branch.id.as_str()));
}
