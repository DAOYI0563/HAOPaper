use haopaper_domain::*;
use haopaper_storage::Store;

#[test]
fn root_branch_and_human_decisions_are_persisted() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path()).unwrap();
    let project: Project = serde_json::from_value(
        store
            .create_project(&new_id(), "Branch project", "Test the branch model")
            .unwrap(),
    )
    .unwrap();
    let roots = store.branches(&project.id).unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].title, "主线");
    assert!(roots[0].parent_id.is_none());
    assert_eq!(roots[0].status, BranchStatus::Active);

    let child: ResearchBranch = serde_json::from_value(
        store
            .create_branch(
                &new_id(),
                &project.id,
                Some(roots[0].id.clone()),
                "Robust loss",
                "A robust loss improves tail error",
                "Tail error does not improve",
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(child.status, BranchStatus::Proposed);
    assert_eq!(child.parent_id.as_deref(), Some(roots[0].id.as_str()));

    let active: ResearchBranch = serde_json::from_value(
        store
            .activate_branch(&new_id(), &project.id, &child.id)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(active.status, BranchStatus::Active);

    let evidence = Record {
        id: "branch-evidence".into(),
        project_id: project.id.clone(),
        run_id: Some(project.active_run_id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "simulation_result".into(),
        title: "Branch result".into(),
        body: serde_json::json!({"shards": []}),
        evidence_kind: EvidenceKind::Simulation,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: None,
        created_at: "2026-01-01T00:00:00Z".into(),
    };
    store.insert_record(&evidence).unwrap();
    let assigned: ResearchBranch = serde_json::from_value(
        store
            .assign_branch(
                &new_id(),
                &project.id,
                &child.id,
                vec![ObjectRef {
                    id: evidence.id.clone(),
                    revision: 1,
                }],
            )
            .unwrap(),
    )
    .unwrap();
    assert_eq!(assigned.evidence_refs.len(), 1);
    let stored = store
        .record(
            &project.id,
            &ObjectRef {
                id: evidence.id,
                revision: 1,
            },
        )
        .unwrap();
    assert_eq!(stored.branch_id.as_deref(), Some(child.id.as_str()));

    let pruned: ResearchBranch = serde_json::from_value(
        store
            .prune_branch(&new_id(), &project.id, &child.id, "negative result")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(pruned.status, BranchStatus::Pruned);
    assert_eq!(pruned.prune_reason.as_deref(), Some("negative result"));

    let second: ResearchBranch = serde_json::from_value(
        store
            .create_branch(
                &new_id(),
                &project.id,
                Some(roots[0].id.clone()),
                "Held-out replication",
                "The effect replicates on held-out data",
                "The effect disappears on held-out data",
            )
            .unwrap(),
    )
    .unwrap();
    store
        .activate_branch(&new_id(), &project.id, &second.id)
        .unwrap();
    for (id, kind, body) in [
        (
            "second-simulation",
            "simulation_result",
            serde_json::json!({"shards": [], "review_state": "reviewed"}),
        ),
        (
            "second-integrity",
            "integrity_report",
            serde_json::json!({"passed": true, "findings": []}),
        ),
    ] {
        store
            .insert_record(&Record {
                id: id.into(),
                project_id: project.id.clone(),
                run_id: Some(project.active_run_id.clone()),
                branch_id: Some(second.id.clone()),
                revision: 1,
                research_revision: 1,
                kind: kind.into(),
                title: kind.into(),
                body,
                evidence_kind: EvidenceKind::Inference,
                applicability: Applicability::Current,
                source_refs: vec![],
                attempt_id: None,
                created_at: "2026-01-01T00:00:00Z".into(),
            })
            .unwrap();
    }
    store
        .record_branch_evaluation(
            &new_id(),
            &project.id,
            &second.id,
            Some("task_success".into()),
            Some(0.9),
            None,
            Some(0.9),
            Some(0.8),
            Some(0.05),
            None,
        )
        .unwrap();
    assert!(
        store
            .record_branch_evaluation(
                &new_id(),
                &project.id,
                &second.id,
                None,
                None,
                None,
                Some(0.95),
                None,
                None,
                None,
            )
            .unwrap_err()
            .to_string()
            .contains("已锁定")
    );
    assert!(
        store
            .merge_branch(&new_id(), &project.id, &second.id, "held-out passed")
            .unwrap_err()
            .to_string()
            .contains("真实结果绑定")
    );

    let weak: ResearchBranch = serde_json::from_value(
        store
            .create_branch(
                &new_id(),
                &project.id,
                Some(roots[0].id.clone()),
                "Weak replication",
                "The effect is below the margin",
                "No margin",
            )
            .unwrap(),
    )
    .unwrap();
    store
        .activate_branch(&new_id(), &project.id, &weak.id)
        .unwrap();
    store
        .record_branch_evaluation(
            &new_id(),
            &project.id,
            &weak.id,
            Some("task_success".into()),
            Some(0.81),
            None,
            Some(0.81),
            Some(0.8),
            Some(0.05),
            None,
        )
        .unwrap();
    assert!(
        store
            .merge_branch(&new_id(), &project.id, &weak.id, "below margin")
            .unwrap_err()
            .to_string()
            .contains("真实结果绑定")
    );

    let export_request = store
        .request_pivot(
            &new_id(),
            &project.id,
            "export_complete",
            Some("revision-1".into()),
            "ready to export",
        )
        .unwrap();
    let export_id = export_request["id"].as_str().unwrap().to_owned();
    assert!(
        store
            .approved_pivot(&project.id, "export_complete", Some("revision-1"))
            .unwrap()
            .is_none()
    );
    store
        .resolve_pivot(&new_id(), &project.id, &export_id, true, "approved")
        .unwrap();
    assert!(
        store
            .approved_pivot(&project.id, "export_complete", Some("revision-1"))
            .unwrap()
            .is_some()
    );

    let snapshot = store.snapshot(&project.id).unwrap();
    assert_eq!(snapshot.branches.len(), 4);
    store
        .prune_branch(
            &new_id(),
            &project.id,
            &second.id,
            "manual evaluation remains pruneable",
        )
        .unwrap();
    assert!(
        store
            .prune_branch(&new_id(), &project.id, &second.id, "late")
            .is_err()
    );
}
