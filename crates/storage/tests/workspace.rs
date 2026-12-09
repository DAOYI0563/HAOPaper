use haopaper_domain::*;
use haopaper_storage::Store;
use serde_json::json;

fn create(store: &Store, title: &str) -> Project {
    serde_json::from_value(
        store
            .create_project(&new_id(), title, "研究有限样本条件下的估计误差")
            .unwrap(),
    )
    .unwrap()
}
fn gate() -> Vec<GateCheck> {
    vec![GateCheck {
        name: "schema".into(),
        passed: true,
        reason: "checked".into(),
        evidence: vec![],
        reviewer: "test".into(),
    }]
}

#[test]
fn service_wait_resumes_the_original_attempt_without_losing_usage() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let project = create(&store, "服务等待");
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    store
        .defer_service(
            &task.id,
            &attempt.id,
            "rate limited",
            0,
            Usage {
                model_calls: 1,
                input_tokens: 10,
                ..Usage::default()
            },
        )
        .unwrap();
    drop(store);
    let store = Store::open(temp.path()).unwrap();
    store.recover().unwrap();
    store.admit_projects(1).unwrap();
    let (resumed, same_attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(resumed.id, task.id);
    assert_eq!(same_attempt.id, attempt.id);
    assert_eq!(same_attempt.input, attempt.input);
    store
        .defer_service(&task.id, &attempt.id, "rate limited", 60, Usage::default())
        .unwrap();
    assert!(store.claim_task().unwrap().is_none());
    let saved = store.attempt(&attempt.id).unwrap();
    assert_eq!(saved.status, TaskStatus::Queued);
    assert_eq!(saved.usage.model_calls, 1);
    assert_eq!(store.run(&run.id).unwrap().status, RunStatus::Running);
    // A distinct ready task may proceed while this source is cooling down.
    store
        .enqueue_manual_task(
            &new_id(),
            &project.id,
            "literature_search",
            json!({"query":"other source","sources":["dblp"]}),
        )
        .unwrap();
    let (other, _) = store.claim_task().unwrap().unwrap();
    assert_ne!(other.id, task.id);
    store
        .control_run(&new_id(), &project.id, RunControl::Cancel)
        .unwrap();
    assert_eq!(
        store.attempt(&attempt.id).unwrap().status,
        TaskStatus::Cancelled
    );
    assert_eq!(store.run(&run.id).unwrap().usage.input_tokens, 10);
}

#[test]
fn laya_literature_scores_change_order_without_removing_candidates() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let project = create(&store, "文献排序");
    let mut settings = store.settings().unwrap();
    settings.judgment_providers.push(JudgmentProvider {
        id: "laya".into(),
        name: "Laya fixture".into(),
        enabled: true,
        protocol: JudgmentProtocol::LayaPredict,
        base_url: "https://laya.example".into(),
        endpoint: Some("laya/predict".into()),
        model: "fixture".into(),
        literature_ranking: true,
        ..Default::default()
    });
    store.save_settings(&new_id(), settings).unwrap();

    for (id, title) in [
        ("low", "Low relevance"),
        ("high", "High relevance"),
        ("none", "Unranked"),
    ] {
        store
            .insert_record(&Record {
                id: id.into(),
                project_id: project.id.clone(),
                run_id: Some(project.active_run_id.clone()),
                branch_id: None,
                revision: 1,
                research_revision: 1,
                kind: "prior_work".into(),
                title: title.into(),
                body: json!({"title":title}),
                evidence_kind: EvidenceKind::Literature,
                applicability: Applicability::Current,
                source_refs: vec![],
                attempt_id: None,
                created_at: now(),
            })
            .unwrap();
    }
    for (candidate, score) in [("low", 1.0), ("high", 4.0)] {
        store
            .insert_record(&Record {
                id: new_id(),
                project_id: project.id.clone(),
                run_id: Some(project.active_run_id.clone()),
                branch_id: None,
                revision: 1,
                research_revision: 1,
                kind: "structured_judgment".into(),
                title: format!("{candidate} relevance"),
                body: json!({
                    "scenario":"literature_ranking",
                    "state":"completed",
                    "candidate_id":candidate,
                    "candidate_revision":1,
                    "provider_id":"laya",
                    "provider_revision":2,
                    "relevance_score":score
                }),
                evidence_kind: EvidenceKind::Inference,
                applicability: Applicability::Current,
                source_refs: vec![ObjectRef {
                    id: candidate.into(),
                    revision: 1,
                }],
                attempt_id: None,
                created_at: now(),
            })
            .unwrap();
    }

    let page = store
        .records(&project.id, Some("prior_work"), "", 0, 10)
        .unwrap();
    assert_eq!(page.total, 3);
    assert_eq!(page.items[0].id, "high");
    assert_eq!(page.items[1].id, "low");
    assert_eq!(page.items[2].id, "none");
}

#[test]
fn theory_conflict_revision_keeps_old_results_and_does_not_reuse_theory_or_simulation() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let project = create(&store, "理论冲突修订");
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store
        .ensure_stage_task(&run, json!({"stage":Stage::ProjectIntake,"revision":1}))
        .unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    let add_record = |id: &str,
                      kind: &str,
                      title: &str,
                      body: serde_json::Value,
                      evidence_kind: EvidenceKind| Record {
        id: id.into(),
        project_id: project.id.clone(),
        run_id: Some(run.id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: kind.into(),
        title: title.into(),
        body,
        evidence_kind,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: now(),
    };
    let context = add_record(
        "context",
        "research_context",
        "Current research context",
        json!({"scope":"fixed"}),
        EvidenceKind::Inference,
    );
    let theory = add_record(
        "theory",
        "theory_package",
        "Original theory",
        json!({"version":1}),
        EvidenceKind::Theoretical,
    );
    let code = add_record(
        "code",
        "simulation_code",
        "Original implementation",
        json!({"revision":1}),
        EvidenceKind::Inference,
    );
    let result = add_record(
        "result",
        "simulation_result",
        "Contradictory result",
        json!({"metric":-0.4}),
        EvidenceKind::Simulation,
    );
    for record in [&context, &theory, &code, &result] {
        store.insert_record(record).unwrap();
    }
    let review = add_record(
        "review",
        "simulation_review",
        "Theory prediction conflicts with result",
        json!({"contradiction":true,"next_action":"revise_theory","conclusion":"The measured effect has the opposite sign."}),
        EvidenceKind::Inference,
    );
    store.insert_record(&review).unwrap();

    let reuse = std::collections::BTreeSet::from(["research_context".to_owned()]);
    store
        .revise_route(
            &task,
            &attempt,
            Stage::TheoryFormulation,
            "结果与理论预测方向相反，保留原始结果并修订理论",
            &[ObjectRef {
                id: review.id.clone(),
                revision: 1,
            }],
            &reuse,
            Usage::default(),
        )
        .unwrap();

    let revised = store.run(&run.id).unwrap();
    assert_eq!(revised.research_revision, 2);
    assert_eq!(revised.stage, Stage::TheoryFormulation);
    assert_eq!(revised.iteration_count, 1);
    assert_eq!(store.project(&project.id).unwrap().brief, project.brief);
    assert_eq!(
        store
            .stage_records(&project.id, "research_context", 2)
            .unwrap()
            .len(),
        1
    );
    assert!(
        store
            .stage_records(&project.id, "theory_package", 2)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .stage_records(&project.id, "simulation_code", 2)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .stage_records(&project.id, "simulation_result", 2)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .record(
                &project.id,
                &ObjectRef {
                    id: "theory".into(),
                    revision: 1
                }
            )
            .unwrap()
            .body["version"],
        1
    );
    assert_eq!(
        store
            .record(
                &project.id,
                &ObjectRef {
                    id: "result".into(),
                    revision: 1
                }
            )
            .unwrap()
            .body["metric"],
        -0.4
    );
    assert_eq!(
        store.attempt(&attempt.id).unwrap().status,
        TaskStatus::Succeeded
    );
}

#[test]
fn duplicate_creation_is_exactly_one_project_and_message() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let request = new_id();
    let first = store.create_project(&request, "研究", "原始想法").unwrap();
    let second = store.create_project(&request, "研究", "原始想法").unwrap();
    assert_eq!(first, second);
    assert_eq!(store.workspace().unwrap().projects.len(), 1);
    let project: Project = serde_json::from_value(first).unwrap();
    assert_eq!(store.snapshot(&project.id).unwrap().messages.len(), 1);
    assert!(Store::open(temp.path()).is_err());
}

#[test]
fn persistent_fifo_admission_and_paused_inflight_resource_ownership() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let a = create(&store, "A");
    let b = create(&store, "B");
    store
        .control_run(&new_id(), &a.id, RunControl::Start)
        .unwrap();
    store
        .control_run(&new_id(), &b.id, RunControl::Start)
        .unwrap();
    let admitted = store.admit_projects(1).unwrap();
    assert_eq!(admitted.len(), 1);
    assert_eq!(admitted[0].project_id, a.id);
    store.ensure_stage_task(&admitted[0], json!({})).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    store
        .control_run(&new_id(), &a.id, RunControl::Pause)
        .unwrap();
    assert!(store.admit_projects(1).unwrap().is_empty());
    store
        .complete_task(
            &task.id,
            &attempt.id,
            json!({}),
            vec![],
            gate(),
            Some(Stage::PaperIngestion),
            Usage::default(),
        )
        .unwrap();
    assert_eq!(
        store.run(&a.active_run_id).unwrap().status,
        RunStatus::Paused
    );
    assert_eq!(store.admit_projects(1).unwrap()[0].project_id, b.id);
}

#[test]
fn old_attempt_output_is_retained_without_advancing_new_revision() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let project = create(&store, "修订测试");
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({"frozen":1})).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    store
        .revise_brief(&new_id(), &project.id, "现在限定为非高斯噪声", "更新条件")
        .unwrap();
    let record = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(run.id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "research_context".into(),
        title: "旧理论".into(),
        body: json!({"noise":"gaussian"}),
        evidence_kind: EvidenceKind::Inference,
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
            gate(),
            Some(Stage::PaperIngestion),
            Usage {
                model_calls: 1,
                ..Default::default()
            },
        )
        .unwrap();
    let snapshot = store.snapshot(&project.id).unwrap();
    assert_eq!(snapshot.run.research_revision, 2);
    assert_eq!(snapshot.run.stage, Stage::ProjectIntake);
    assert_eq!(snapshot.run.usage.model_calls, 1);
    assert_eq!(
        snapshot.records[0].applicability,
        Applicability::NeedsReview
    );
    assert!(!snapshot.records.iter().any(|r| r.kind == "stage_gate"));
}

#[test]
fn restart_preserves_pause_and_marks_unfinished_execution_unknown() {
    let temp = tempfile::tempdir().unwrap();
    let project;
    {
        let store = Store::open(temp.path()).unwrap();
        project = create(&store, "恢复测试");
        store
            .control_run(&new_id(), &project.id, RunControl::Start)
            .unwrap();
        let run = store.admit_projects(1).unwrap().remove(0);
        store.ensure_stage_task(&run, json!({})).unwrap();
        store.claim_task().unwrap().unwrap();
        store
            .control_run(&new_id(), &project.id, RunControl::Pause)
            .unwrap();
    }
    let store = Store::open(temp.path()).unwrap();
    assert_eq!(store.recover().unwrap(), 1);
    let snapshot = store.snapshot(&project.id).unwrap();
    assert_eq!(snapshot.run.status, RunStatus::Paused);
    assert_eq!(snapshot.tasks[0].status, TaskStatus::Unknown);
    assert!(
        store
            .control_run(&new_id(), &project.id, RunControl::Resume)
            .is_err()
    );
}

#[test]
fn explicit_model_unknown_acknowledgement_forces_a_fresh_attempt() {
    let root = tempfile::tempdir().unwrap();
    let project;
    {
        let store = Store::open(root.path()).unwrap();
        project = create(&store, "模型回执核对");
        store
            .control_run(&new_id(), &project.id, RunControl::Start)
            .unwrap();
        let run = store.admit_projects(1).unwrap().remove(0);
        store.ensure_stage_task(&run, json!({})).unwrap();
        store.claim_task().unwrap().unwrap();
    }
    let store = Store::open(root.path()).unwrap();
    assert_eq!(store.recover().unwrap(), 1);
    let acknowledged = store
        .acknowledge_research_unknown(&new_id(), &project.id)
        .unwrap();
    assert_eq!(acknowledged["acknowledged"], 1);
    let snapshot = store.snapshot(&project.id).unwrap();
    assert_eq!(snapshot.tasks[0].status, TaskStatus::Failed);
    let attempt = snapshot.tasks[0].attempt_id.as_deref().unwrap();
    assert_eq!(store.attempt(attempt).unwrap().status, TaskStatus::Failed);
    assert_eq!(snapshot.run.status, RunStatus::Blocked);
    store
        .control_run(&new_id(), &project.id, RunControl::Resume)
        .unwrap();
    let resumed = store.run(&project.active_run_id).unwrap();
    assert_eq!(resumed.status, RunStatus::Queued);
    assert!(!resumed.recovery_pending);
}

#[test]
fn unknown_idea_batch_model_task_can_be_acknowledged() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let project = create(&store, "候选批次回执核对");
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({})).unwrap();
    store.claim_task().unwrap().unwrap();
    store
        .enqueue_manual_task(
            &new_id(),
            &project.id,
            "idea_batch",
            json!({"batch": 0, "focus": "mixed"}),
        )
        .unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(task.kind, "idea_batch");
    store
        .fail_task(&task.id, &attempt.id, "模型连接失败", true, Usage::default())
        .unwrap();
    let acknowledged = store
        .acknowledge_research_unknown(&new_id(), &project.id)
        .unwrap();
    assert_eq!(acknowledged["acknowledged"], 1);
    let snapshot = store.snapshot(&project.id).unwrap();
    let batch = snapshot
        .tasks
        .iter()
        .find(|item| item.kind == "idea_batch")
        .unwrap();
    assert_eq!(batch.status, TaskStatus::Failed);
    store
        .control_run(&new_id(), &project.id, RunControl::Resume)
        .unwrap();
    let resumed = store.run(&project.active_run_id).unwrap();
    assert_eq!(resumed.status, RunStatus::Queued);
}

#[test]
fn unknown_simulation_execution_stage_task_still_requires_reconciliation() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let project = create(&store, "仿真执行回执核对");
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    store
        .complete_task(
            &task.id,
            &attempt.id,
            json!({}),
            vec![],
            gate(),
            Some(Stage::SimulationExecution),
            Usage::default(),
        )
        .unwrap();
    let run = store.run(&run.id).unwrap();
    assert_eq!(run.stage, Stage::SimulationExecution);
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(task.kind, "stage");
    assert_eq!(task.stage, Stage::SimulationExecution);
    store
        .fail_task(&task.id, &attempt.id, "远程运行结果未知", true, Usage::default())
        .unwrap();
    // Acknowledging would requeue SSH execution and could submit twice.
    assert!(store
        .acknowledge_research_unknown(&new_id(), &project.id)
        .is_err());
    let snapshot = store.snapshot(&project.id).unwrap();
    assert_eq!(
        snapshot
            .tasks
            .iter()
            .find(|item| item.id == task.id)
            .unwrap()
            .status,
        TaskStatus::Unknown
    );
}

#[test]
fn unknown_external_effect_task_still_requires_manual_reconciliation() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let project = create(&store, "外部任务回执核对");
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({})).unwrap();
    store.claim_task().unwrap().unwrap();
    store
        .enqueue_manual_task(
            &new_id(),
            &project.id,
            "browser_action",
            json!({"action": "open"}),
        )
        .unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(task.kind, "browser_action");
    store
        .fail_task(&task.id, &attempt.id, "浏览器结果未知", true, Usage::default())
        .unwrap();
    assert!(store
        .acknowledge_research_unknown(&new_id(), &project.id)
        .is_err());
}

#[test]
fn external_unknown_can_be_reconciled_after_user_inspection() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let project = create(&store, "外部任务回执核对");
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({})).unwrap();
    store.claim_task().unwrap().unwrap();
    store
        .enqueue_manual_task(
            &new_id(),
            &project.id,
            "browser_action",
            json!({"action": "open"}),
        )
        .unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(task.kind, "browser_action");
    store
        .fail_task(&task.id, &attempt.id, "浏览器结果未知", true, Usage::default())
        .unwrap();
    assert!(store
        .acknowledge_research_unknown(&new_id(), &project.id)
        .is_err());
    // The user has inspected the remote evidence themselves and confirms there
    // is nothing left to recover, so the external receipt may be closed.
    let receipt = store
        .reconcile_external_unknown(
            &new_id(),
            &project.id,
            &task.id,
            true,
        )
        .unwrap();
    assert_eq!(receipt["reconciled"], 1);
    let snapshot = store.snapshot(&project.id).unwrap();
    assert_eq!(
        snapshot
            .tasks
            .iter()
            .find(|item| item.id == task.id)
            .unwrap()
            .status,
        TaskStatus::Failed
    );
    // Refusing to confirm on a still-unknown external task keeps it UNKNOWN.
    store
        .enqueue_manual_task(
            &new_id(),
            &project.id,
            "browser_action",
            json!({"action": "open"}),
        )
        .unwrap();
    let (task2, attempt2) = store.claim_task().unwrap().unwrap();
    store
        .fail_task(&task2.id, &attempt2.id, "远端结果未知", true, Usage::default())
        .unwrap();
    assert!(store
        .reconcile_external_unknown(&new_id(), &project.id, &task2.id, false)
        .is_err());
    let snapshot = store.snapshot(&project.id).unwrap();
    assert_eq!(
        snapshot
            .tasks
            .iter()
            .find(|item| item.id == task2.id)
            .unwrap()
            .status,
        TaskStatus::Unknown
    );
    // A model task cannot be closed through this path either.
    store
        .send_message(&new_id(), &project.id, "当前进度", None, vec![])
        .unwrap();
    let (task3, attempt3) = store.claim_task().unwrap().unwrap();
    store
        .fail_task(&task3.id, &attempt3.id, "模型结果未知", true, Usage::default())
        .unwrap();
    assert!(store
        .reconcile_external_unknown(&new_id(), &project.id, &task3.id, true)
        .is_err());
}

#[test]
fn rejecting_scope_change_resumes_current_stage_without_revision_bump() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let project = create(&store, "范围建议拒绝");
    let original_brief = project.brief.clone();
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    store.admit_projects(1).unwrap();

    for stage in Stage::SIMULATION
        .into_iter()
        .take_while(|stage| *stage != Stage::ModelDebate)
    {
        let run = store.run(&project.active_run_id).unwrap();
        store.ensure_stage_task(&run, json!({})).unwrap();
        let (task, attempt) = store.claim_task().unwrap().unwrap();
        assert_eq!(task.stage, stage);
        store
            .complete_task(
                &task.id,
                &attempt.id,
                json!({}),
                vec![],
                gate(),
                stage.next(false),
                Usage::default(),
            )
            .unwrap();
    }

    let run = store.run(&project.active_run_id).unwrap();
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(task.stage, Stage::ModelDebate);
    let proposal = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(run.id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: run.research_revision,
        kind: "scope_change_proposal".into(),
        title: "候选建议涉及研究边界".into(),
        body: json!({
            "original_brief": original_brief,
            "proposed_changes": "缩小研究目标",
            "state": "awaiting_user_decision"
        }),
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: Some(attempt.id.clone()),
        created_at: now(),
    };
    store.insert_record(&proposal).unwrap();
    store
        .fail_task(
            &task.id,
            &attempt.id,
            "用户边界决定待处理",
            false,
            Usage::default(),
        )
        .unwrap();

    let request = new_id();
    let proposal_ref = ObjectRef {
        id: proposal.id.clone(),
        revision: proposal.revision,
    };
    let decision = store
        .resolve_scope_change(
            &request,
            &project.id,
            &proposal_ref,
            false,
            "保持原始研究范围",
        )
        .unwrap();
    assert_eq!(decision["restart_stage"], json!(Stage::ModelDebate));
    assert_eq!(decision["resume_task"], json!(task.id));
    assert_eq!(
        store
            .resolve_scope_change(
                &request,
                &project.id,
                &proposal_ref,
                false,
                "保持原始研究范围"
            )
            .unwrap(),
        decision
    );
    assert_eq!(store.project(&project.id).unwrap().brief, original_brief);
    assert_eq!(store.project(&project.id).unwrap().revision, 1);
    let resumed = store.run(&run.id).unwrap();
    assert_eq!(resumed.status, RunStatus::Running);
    assert_eq!(resumed.stage, Stage::ModelDebate);
    assert_eq!(resumed.research_revision, 1);
    assert_eq!(
        store.attempt(&attempt.id).unwrap().status,
        TaskStatus::Failed
    );

    // The same failed stage task is re-queued in the current revision: no
    // recheck_stage task, no ideation restart, no research revision bump.
    let (again, again_attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(again.id, task.id);
    assert_eq!(again.kind, "stage");
    assert_eq!(again.stage, Stage::ModelDebate);
    assert_eq!(again.research_revision, 1);
    assert_ne!(again_attempt.id, attempt.id);
    let after = store.run(&run.id).unwrap();
    assert_eq!(after.research_revision, 1);
    assert_eq!(store.project(&project.id).unwrap().revision, 1);
}

#[test]
fn snapshot_surfaces_mineru_data_id_for_legacy_unknown_submission() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let project = create(&store, "MinerU 提交核对");
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    store.admit_projects(1).unwrap();
    store
        .enqueue_manual_task(
            &new_id(),
            &project.id,
            "parse_paper",
            json!({"artifact_id":"source-pdf","model":"compare","language":"en"}),
        )
        .unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    store
        .set_external_receipt(
            &attempt.id,
            &json!({
                "service":"mineru_submission_unknown",
                "source_artifact":"source-pdf",
                "label":"sample_vlm",
                "previous":{"service":"mineru","config":{"credential_ref":"private-ref"},"jobs":{}}
            }),
        )
        .unwrap();
    store
        .fail_task(
            &task.id,
            &attempt.id,
            "解析提交需要核对：error sending request",
            true,
            Usage::default(),
        )
        .unwrap();

    for index in 0..105 {
        store
            .enqueue_manual_task(
                &new_id(),
                &project.id,
                "literature_search",
                json!({"query":format!("recent task {index}"),"sources":["dblp"]}),
            )
            .unwrap();
    }

    let snapshot = store.snapshot(&project.id).unwrap();
    let surfaced = snapshot
        .tasks
        .iter()
        .find(|candidate| candidate.id == task.id)
        .unwrap();
    assert_eq!(surfaced.status, TaskStatus::Unknown);
    assert!(
        surfaced
            .reason
            .as_deref()
            .unwrap()
            .contains(&format!("MinerU data_id={}-sample_vlm", attempt.id))
    );
    assert!(!surfaced.reason.as_deref().unwrap().contains("private-ref"));
}

#[test]
fn snapshot_stage_progress_keeps_completed_gates_beyond_record_page_limit() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let project = create(&store, "阶段看板完整性");
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    store
        .complete_task(
            &task.id,
            &attempt.id,
            json!({}),
            vec![],
            gate(),
            Some(Stage::PaperIngestion),
            Usage::default(),
        )
        .unwrap();

    for index in 0..105 {
        store
            .insert_record(&Record {
                id: new_id(),
                project_id: project.id.clone(),
                run_id: Some(run.id.clone()),
                branch_id: None,
                revision: 1,
                research_revision: run.research_revision,
                kind: "recent_activity".into(),
                title: format!("近期活动 {index}"),
                body: json!({"index":index}),
                evidence_kind: EvidenceKind::Inference,
                applicability: Applicability::Current,
                source_refs: vec![],
                attempt_id: None,
                created_at: format!("9999-12-31T23:59:59.{index:03}Z"),
            })
            .unwrap();
    }

    let snapshot = store.snapshot(&project.id).unwrap();
    assert!(
        !snapshot
            .records
            .iter()
            .any(|record| record.kind == "stage_gate")
    );
    let intake = snapshot
        .stage_progress
        .iter()
        .find(|stage| stage.stage == Stage::ProjectIntake)
        .unwrap();
    assert_eq!(intake.status, StageProgressStatus::Completed);
    let ingestion = snapshot
        .stage_progress
        .iter()
        .find(|stage| stage.stage == Stage::PaperIngestion)
        .unwrap();
    assert_eq!(ingestion.status, StageProgressStatus::Running);
}

#[test]
fn stage_progress_reuses_unaffected_gates_and_resets_affected_stages() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let project = create(&store, "阶段修订状态");
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    store.admit_projects(1).unwrap();
    let run = store.run(&project.active_run_id).unwrap();
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (intake, intake_attempt) = store.claim_task().unwrap().unwrap();
    store
        .complete_task(
            &intake.id,
            &intake_attempt.id,
            json!({}),
            vec![],
            gate(),
            Some(Stage::PaperIngestion),
            Usage::default(),
        )
        .unwrap();

    let run = store.run(&project.active_run_id).unwrap();
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    let trigger = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(run.id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: run.research_revision,
        kind: "review_restart".into(),
        title: "从论文解析阶段重审".into(),
        body: json!({"reason":"重新检查论文解析"}),
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: Some(attempt.id.clone()),
        created_at: now(),
    };
    store.insert_record(&trigger).unwrap();
    store
        .revise_route(
            &task,
            &attempt,
            Stage::PaperIngestion,
            "只重审论文解析及后续阶段",
            &[ObjectRef {
                id: trigger.id,
                revision: 1,
            }],
            &std::collections::BTreeSet::new(),
            Usage::default(),
        )
        .unwrap();

    let snapshot = store.snapshot(&project.id).unwrap();
    let intake = snapshot
        .stage_progress
        .iter()
        .find(|stage| stage.stage == Stage::ProjectIntake)
        .unwrap();
    assert_eq!(intake.status, StageProgressStatus::Reused);
    let ingestion = snapshot
        .stage_progress
        .iter()
        .find(|stage| stage.stage == Stage::PaperIngestion)
        .unwrap();
    assert_eq!(ingestion.status, StageProgressStatus::Running);
}

#[test]
fn search_is_project_scoped_and_supports_chinese_substrings() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let a = create(&store, "甲");
    let b = create(&store, "乙");
    for p in [&a, &b] {
        store
            .insert_record(&Record {
                id: new_id(),
                project_id: p.id.clone(),
                run_id: Some(p.active_run_id.clone()),
                branch_id: None,
                revision: 1,
                research_revision: 1,
                kind: "evidence_claim".into(),
                title: "有限样本估计边界".into(),
                body: json!({"quote":"估计误差依赖有效样本数量"}),
                evidence_kind: EvidenceKind::Literature,
                applicability: Applicability::Current,
                source_refs: vec![],
                attempt_id: None,
                created_at: now(),
            })
            .unwrap();
    }
    let results = store
        .records(&a.id, Some("evidence_claim"), "有效样本", 0, 10)
        .unwrap();
    assert_eq!(results.total, 1);
    assert_eq!(results.items[0].project_id, a.id);
    assert_eq!(store.records(&a.id, None, "边界", 0, 10).unwrap().total, 1);
}

#[test]
fn failed_gate_rolls_back_all_output_and_state() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let p = create(&store, "阶段门禁");
    store
        .control_run(&new_id(), &p.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    assert!(
        store
            .complete_task(
                &task.id,
                &attempt.id,
                json!({}),
                vec![],
                vec![],
                Some(Stage::Closed),
                Usage {
                    model_calls: 1,
                    ..Default::default()
                }
            )
            .is_err()
    );
    let snapshot = store.snapshot(&p.id).unwrap();
    assert_eq!(snapshot.run.stage, Stage::ProjectIntake);
    assert_eq!(snapshot.tasks[0].status, TaskStatus::Running);
    assert_eq!(snapshot.run.usage.model_calls, 0);
}

#[test]
fn resumed_attempt_preserves_pre_interruption_usage() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let p = create(&store, "解析恢复统计");
    store
        .enqueue_manual_task(
            &new_id(),
            &p.id,
            "parse_paper",
            json!({"artifact_id":"test-fixture"}),
        )
        .unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    store
        .set_external_receipt(&attempt.id, &json!({"service":"mineru","jobs":{}}))
        .unwrap();
    store
        .fail_task(
            &task.id,
            &attempt.id,
            "interrupted",
            true,
            Usage {
                model_calls: 2,
                input_tokens: 100,
                ..Default::default()
            },
        )
        .unwrap();
    let (resumed, resumed_attempt) = store.claim_parse_recovery().unwrap().unwrap();
    assert_eq!(resumed_attempt.id, attempt.id);
    store
        .complete_task(
            &resumed.id,
            &resumed_attempt.id,
            json!({}),
            vec![],
            vec![],
            None,
            Usage {
                model_calls: 1,
                input_tokens: 40,
                ..Default::default()
            },
        )
        .unwrap();
    let persisted = store.attempt(&attempt.id).unwrap();
    assert_eq!(persisted.usage.model_calls, 3);
    assert_eq!(persisted.usage.input_tokens, 140);
    assert_eq!(store.run(&p.active_run_id).unwrap().usage.model_calls, 3);
}

#[test]
fn child_barrier_is_persistent_and_pause_blocks_automatic_children() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let p = create(&store, "子任务依赖");
    store
        .control_run(&new_id(), &p.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (parent, planning) = store.claim_task().unwrap().unwrap();
    let child = ResearchTask {
        id: new_id(),
        project_id: p.id.clone(),
        run_id: run.id.clone(),
        branch_id: None,
        research_revision: 1,
        stage: Stage::PaperIngestion,
        kind: "parse_paper".into(),
        status: TaskStatus::Queued,
        input: json!({"automatic":true}),
        dependencies: vec![],
        created_at: now(),
        updated_at: now(),
        reason: None,
        attempt_id: None,
    };
    store
        .defer_to_children(
            &parent.id,
            &planning.id,
            vec![child.clone()],
            Usage::default(),
        )
        .unwrap();
    store
        .control_run(&new_id(), &p.id, RunControl::Pause)
        .unwrap();
    assert!(store.claim_task().unwrap().is_none());
    store
        .control_run(&new_id(), &p.id, RunControl::Resume)
        .unwrap();
    store.admit_projects(1).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(task.id, child.id);
    store
        .complete_task(
            &task.id,
            &attempt.id,
            json!({}),
            vec![],
            vec![],
            None,
            Usage::default(),
        )
        .unwrap();
    let (resumed, new_attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(resumed.id, parent.id);
    assert_ne!(new_attempt.id, planning.id);
    assert!(
        store.snapshot(&p.id).unwrap().records.is_empty(),
        "planning a child is not a stage Gate"
    );
}

#[test]
fn task_start_freezes_model_configuration_and_cross_project_refs_are_rejected() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let a = create(&store, "甲");
    let b = create(&store, "乙");
    store
        .send_message(&new_id(), &a.id, "讨论一下", None, vec![])
        .unwrap();
    let (_, attempt) = store.claim_task().unwrap().unwrap();
    let original = attempt.input["_settings"].clone();
    let mut settings = store.settings().unwrap();
    settings.max_model_requests = 8;
    store.save_settings(&new_id(), settings).unwrap();
    assert_eq!(
        store.attempt(&attempt.id).unwrap().input["_settings"],
        original
    );
    let record = Record {
        id: new_id(),
        project_id: a.id.clone(),
        run_id: Some(a.active_run_id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "evidence_claim".into(),
        title: "evidence".into(),
        body: json!({}),
        evidence_kind: EvidenceKind::Literature,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: now(),
    };
    store.insert_record(&record).unwrap();
    let reference = ObjectRef {
        id: record.id,
        revision: 1,
    };
    assert!(
        store
            .validate_refs(&a.id, std::slice::from_ref(&reference))
            .is_ok()
    );
    assert!(store.validate_refs(&b.id, &[reference]).is_err());
}

#[test]
fn checkpoint_uses_the_stage_snapshot_even_if_later_records_arrive() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let p = create(&store, "冻结阶段快照");
    store
        .control_run(&new_id(), &p.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    store
        .complete_task(
            &task.id,
            &attempt.id,
            json!({}),
            vec![],
            gate(),
            Some(Stage::PaperIngestion),
            Usage::default(),
        )
        .unwrap();
    let late = Record {
        id: new_id(),
        project_id: p.id.clone(),
        run_id: Some(run.id),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "later_result".into(),
        title: "after checkpoint".into(),
        body: json!({"large_data":"not in Git"}),
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: now(),
    };
    store.insert_record(&late).unwrap();
    assert!(store.process_checkpoint().unwrap());
    let path = store.project_directory(&p.id).unwrap().join("history");
    let snapshot: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.join("research.json")).unwrap()).unwrap();
    assert!(
        !snapshot["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == late.id)
    );
    assert!(
        snapshot["records"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r.get("body").is_none())
    );
    let repo = git2::Repository::open(path).unwrap();
    assert!(repo.head().is_ok());
}

#[test]
fn adding_papers_after_evidence_creates_an_impact_barrier() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path().join("workspace")).unwrap();
    let p = create(&store, "运行中添加材料");
    store
        .insert_record(&Record {
            id: new_id(),
            project_id: p.id.clone(),
            run_id: Some(p.active_run_id.clone()),
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "evidence_claim".into(),
            title: "已有证据".into(),
            body: json!({"statement":"old"}),
            evidence_kind: EvidenceKind::Literature,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: now(),
        })
        .unwrap();
    let pdf = root.path().join("additional.pdf");
    std::fs::write(&pdf, b"%PDF-new-fixture").unwrap();
    let request = new_id();
    let artifacts = store
        .import_papers(&request, &p.id, &[pdf.to_string_lossy().into()])
        .unwrap();
    let duplicate = store
        .import_papers(&request, &p.id, &[pdf.to_string_lossy().into()])
        .unwrap();
    assert_eq!(artifacts, duplicate);
    let snapshot = store.snapshot(&p.id).unwrap();
    assert_eq!(snapshot.project.revision, 2);
    assert_eq!(snapshot.run.status, RunStatus::Paused);
    assert_eq!(snapshot.artifacts[0].research_revision, 2);
    assert!(
        snapshot
            .tasks
            .iter()
            .any(|t| t.kind == "revision_impact" && t.research_revision == 2)
    );
    assert!(
        snapshot
            .records
            .iter()
            .any(|r| r.kind == "evidence_claim" && r.applicability == Applicability::NeedsReview)
    );
}

#[test]
fn adding_papers_after_ingestion_creates_an_impact_barrier() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path().join("workspace")).unwrap();
    let p = create(&store, "入库后添加材料");
    // Ingestion already froze a document scope but no evidence exists yet.
    store
        .insert_record(&Record {
            id: new_id(),
            project_id: p.id.clone(),
            run_id: Some(p.active_run_id.clone()),
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "document_set".into(),
            title: "本轮文献与解析范围".into(),
            body: json!({"documents": []}),
            evidence_kind: EvidenceKind::Literature,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: None,
            created_at: now(),
        })
        .unwrap();
    let pdf = root.path().join("late.pdf");
    std::fs::write(&pdf, b"%PDF-late-fixture").unwrap();
    store
        .import_papers(&new_id(), &p.id, &[pdf.to_string_lossy().into()])
        .unwrap();
    let snapshot = store.snapshot(&p.id).unwrap();
    assert_eq!(snapshot.project.revision, 2);
    assert!(
        snapshot
            .tasks
            .iter()
            .any(|t| t.kind == "revision_impact" && t.research_revision == 2),
        "追加论文必须重新进入解析与文献范围维护"
    );
}

#[test]
fn impact_reuse_creates_new_applicability_without_rewriting_original_execution() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let p = create(&store, "影响复用");
    let evidence = Record {
        id: new_id(),
        project_id: p.id.clone(),
        run_id: Some(p.active_run_id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "evidence_claim".into(),
        title: "原文".into(),
        body: json!({"quote":"unchanged"}),
        evidence_kind: EvidenceKind::Literature,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: now(),
    };
    store.insert_record(&evidence).unwrap();
    store
        .revise_brief(
            &new_id(),
            &p.id,
            "研究相同资料中的另一个问题",
            "用户修改研究问题",
        )
        .unwrap();
    store
        .control_run(&new_id(), &p.id, RunControl::Resume)
        .unwrap();
    store.admit_projects(1).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(task.kind, "revision_impact");
    let reference = ObjectRef {
        id: evidence.id.clone(),
        revision: 1,
    };
    let impact = RevisionImpact {
        decisions: vec![ImpactDecision {
            record_ref: reference.clone(),
            action: "reuse".into(),
            reason: "原文未改变，作为文献事实继续适用".into(),
        }],
        restart_stage: Stage::ProjectIntake,
        explanation: "更新研究理解".into(),
        new_material_relevance: "没有新增论文".into(),
        missing_information: vec![],
    };
    store
        .apply_revision_impact(&task, &attempt, &impact, Usage::default())
        .unwrap();
    let old = store.record(&p.id, &reference).unwrap();
    let reused = store.stage_records(&p.id, "evidence_claim", 2).unwrap();
    assert_eq!(old.research_revision, 1);
    assert_eq!(old.body["quote"], "unchanged");
    assert_eq!(reused[0].revision, 2);
    assert!(reused[0].body.get("reuse_basis").is_some());
}

#[test]
fn a_queued_run_is_admitted_even_when_its_own_project_still_has_in_flight_work() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let a = create(&store, "A");
    let b = create(&store, "B");
    store
        .control_run(&new_id(), &a.id, RunControl::Start)
        .unwrap();
    store
        .control_run(&new_id(), &b.id, RunControl::Start)
        .unwrap();
    let admitted = store.admit_projects(1).unwrap();
    assert_eq!(admitted[0].project_id, a.id);
    store.ensure_stage_task(&admitted[0], json!({})).unwrap();
    let _running = store.claim_task().unwrap().unwrap();
    // A manual recheck re-queues the run while its execution task stays in flight.
    store
        .control_run(&new_id(), &a.id, RunControl::Pause)
        .unwrap();
    store
        .control_run(&new_id(), &a.id, RunControl::Start)
        .unwrap();
    assert_eq!(
        store.run(&a.active_run_id).unwrap().status,
        RunStatus::Queued
    );
    let admitted = store.admit_projects(1).unwrap();
    assert_eq!(admitted.len(), 1);
    assert_eq!(admitted[0].project_id, a.id);
    assert_eq!(
        store.run(&b.active_run_id).unwrap().status,
        RunStatus::Queued,
        "another project still waits for a slot"
    );
}

#[test]
fn a_failed_export_does_not_block_the_research_run() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let project = create(&store, "导出失败");
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store
        .enqueue_manual_task(&new_id(), &project.id, "export_project", json!({}))
        .unwrap();
    let (export, export_attempt) = store.claim_task().unwrap().unwrap();
    assert_eq!(export.kind, "export_project");
    store
        .fail_task(
            &export.id,
            &export_attempt.id,
            "完整性审计未通过",
            false,
            Usage::default(),
        )
        .unwrap();
    assert_eq!(
        store.run(&project.active_run_id).unwrap().status,
        RunStatus::Running,
        "an export failure is not a research-stage failure"
    );
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (stage, stage_attempt) = store.claim_task().unwrap().unwrap();
    store
        .fail_task(
            &stage.id,
            &stage_attempt.id,
            "stage failed",
            false,
            Usage::default(),
        )
        .unwrap();
    assert_eq!(
        store.run(&project.active_run_id).unwrap().status,
        RunStatus::Blocked
    );
}

#[test]
fn create_project_uses_settings_default_run_mode() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let default_proj = create(&store, "默认快速");
    assert_eq!(default_proj.run_mode, RunMode::Fast);

    let mut settings = store.settings().unwrap();
    settings.run_mode_for_new_project = RunMode::Full;
    store.save_settings(&new_id(), settings).unwrap();
    let full_proj = create(&store, "配置默认完整");
    assert_eq!(full_proj.run_mode, RunMode::Full);

    let override_proj: Project = serde_json::from_value(
        store
            .create_project_with_mode(&new_id(), "覆盖快速", "研究描述", RunMode::Fast)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(override_proj.run_mode, RunMode::Fast);
}

#[test]
fn duplicate_source_refs_are_stored_once() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let project = create(&store, "重复依赖");
    let first = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(project.active_run_id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "research_context".into(),
        title: "来源".into(),
        body: json!({}),
        evidence_kind: EvidenceKind::Inference,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: now(),
    };
    store.insert_record(&first).unwrap();
    let duplicated = ObjectRef {
        id: first.id.clone(),
        revision: first.revision,
    };
    store
        .insert_record(&Record {
            id: new_id(),
            project_id: project.id.clone(),
            run_id: Some(project.active_run_id.clone()),
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "theory_package".into(),
            title: "重复引用".into(),
            body: json!({}),
            evidence_kind: EvidenceKind::Theoretical,
            applicability: Applicability::Current,
            source_refs: vec![duplicated.clone(), duplicated],
            attempt_id: None,
            created_at: now(),
        })
        .unwrap();
}

#[test]
fn a_reconciled_run_reserves_its_own_manifest_shards() {
    // After a restart the run is RUNNING again and the old manifest's shards hold
    // the concurrency slots. A recovered attempt has a different manifest, so its
    // shards must still be reservable or the loop dispatches nothing forever.
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let project = create(&store, "恢复派发");
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    let target = ComputeTarget {
        id: "t".into(),
        name: "t".into(),
        host: "h".into(),
        port: 22,
        user: "u".into(),
        auth_method: "key".into(),
        credential_ref: None,
        known_host_key: None,
        work_directory: "/home/u/projects/haopaper".into(),
        backend: "direct".into(),
        jump_target: None,
        max_jobs: 20,
        cpus_per_job: 8,
        memory_mb: 16384,
        gpu_devices: vec!["GPU-3".into()],
        runtime_profiles: vec![],
    };
    let manifest = |id: &str, shard: &str| SimulationManifest {
        contract_version: CONTRACT_VERSION,
        id: id.into(),
        project_id: project.id.clone(),
        run_id: run.id.clone(),
        attempt_id: attempt.id.clone(),
        research_revision: run.research_revision,
        theory_ref: ObjectRef { id: "t".into(), revision: 1 },
        experiment_ref: ObjectRef { id: "e".into(), revision: 1 },
        code_ref: ObjectRef { id: "c".into(), revision: 1 },
        git_commit: None,
        purpose: "validation".into(),
        proof_obligation_refs: vec![],
        language: "python".into(),
        target_id: target.id.clone(),
        runtime_profile_id: "python313".into(),
        runtime_version: "3.13".into(),
        executable: "python".into(),
        uv_executable: None,
        environment_directory: "/tmp/env".into(),
        environment_setup_revision: 1,
        dependencies: vec![],
        dependency_snapshot: "none".into(),
        required_toolboxes: vec![],
        entrypoint: "main.py".into(),
        test_entrypoint: "test.py".into(),
        parameter_space: json!({}),
        seeds: vec![1],
        baseline_implementations: vec![],
        shards: vec![SimulationShard {
            id: shard.into(),
            seed: 1,
            parameters: json!({}),
            experiment_id: "e1".into(),
            baseline: None,
        }],
        metrics: vec![],
        cpu: 8,
        memory_mb: 16384,
        gpu_devices: vec!["GPU-3".into()],
        expected_outputs: vec!["result.json".into()],
        operation_timeout_seconds: 45,
        heartbeat_seconds: 3,
        result_schema: 1,
        owner: JobOwner {
            run_id: run.id.clone(),
            instance_id: run.owner_id.clone(),
            generation: run.owner_generation,
        },
    };
    // The old manifest holds every slot with a job that is still "running".
    let stale = manifest("00000000-0000-4000-8000-0000000000a1", "00000000-0000-4000-8000-0000000000b1");
    assert!(store
        .reserve_remote_job(&stale, &stale.shards[0], &target, 20)
        .unwrap());
    let receipt = JobReceipt {
        contract_version: CONTRACT_VERSION,
        manifest_id: stale.id.clone(),
        run_id: run.id.clone(),
        attempt_id: attempt.id.clone(),
        shard_id: stale.shards[0].id.clone(),
        owner: stale.owner.clone(),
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
        elapsed_seconds: 1.0,
        error: None,
        output_directory: "/tmp/out".into(),
        artifacts: vec![],
    };
    store.save_remote_receipt(&receipt).unwrap();
    // A second manifest for the same run and revision must get its shard reserved,
    // even though the old manifest's job still holds the target's only slot.
    let current = manifest("00000000-0000-4000-8000-0000000000a2", "00000000-0000-4000-8000-0000000000b2");
    assert!(
        store
            .reserve_remote_job(&current, &current.shards[0], &target, 20)
            .unwrap(),
        "the recovered manifest's shard was never reserved"
    );
    assert_eq!(
        store.remote_job_state(&current.shards[0].id).unwrap().unwrap().0,
        "submitted"
    );
}
