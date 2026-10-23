use haopaper_domain::*;
use haopaper_storage::Store;
use std::time::Instant;

#[test]
fn large_tree_snapshot_and_export_remain_responsive() {
    let directory = tempfile::tempdir().unwrap();
    let store = Store::open(directory.path()).unwrap();
    let project: Project = serde_json::from_value(
        store
            .create_project(&new_id(), "Performance project", "Large tree")
            .unwrap(),
    )
    .unwrap();
    let roots = store.branches(&project.id).unwrap();
    let root = roots[0].id.clone();
    for index in 0..100 {
        let branch: ResearchBranch = serde_json::from_value(
            store
                .create_branch(
                    &new_id(),
                    &project.id,
                    Some(root.clone()),
                    &format!("branch {index}"),
                    "A measurable hypothesis",
                    "A falsifier",
                )
                .unwrap(),
        )
        .unwrap();
        store
            .activate_branch(&new_id(), &project.id, &branch.id)
            .unwrap();
    }
    for index in 0..1000 {
        store
            .insert_record(&Record {
                id: format!("perf-{index}"),
                project_id: project.id.clone(),
                run_id: Some(project.active_run_id.clone()),
                branch_id: Some(root.clone()),
                revision: 1,
                research_revision: 1,
                kind: "note".into(),
                title: format!("note {index}"),
                body: serde_json::json!({"index": index}),
                evidence_kind: EvidenceKind::Inference,
                applicability: Applicability::Current,
                source_refs: vec![],
                attempt_id: None,
                created_at: "2026-01-01T00:00:00Z".into(),
            })
            .unwrap();
    }
    let started = Instant::now();
    let branches = store.branches(&project.id).unwrap();
    let snapshot = store.snapshot(&project.id).unwrap();
    let archive = store.export_snapshot(&project.id).unwrap();
    let elapsed = started.elapsed();
    eprintln!(
        "perf: branches={} snapshot_records={} archive_records={} elapsed_ms={}",
        branches.len(),
        snapshot.records.len(),
        archive.records.len(),
        elapsed.as_millis()
    );
    assert_eq!(branches.len(), 101);
    assert_eq!(archive.records.len(), 1000);
    assert!(
        elapsed.as_secs() < 10,
        "tree/snapshot/export took {elapsed:?}"
    );
}
