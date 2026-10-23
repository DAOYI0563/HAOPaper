use haopaper_domain::*;
use haopaper_storage::Store;
use serde_json::json;
use std::collections::BTreeSet;

#[test]
fn reused_dependencies_point_to_the_corresponding_new_versions_and_keep_original_facts() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let project: Project = serde_json::from_value(
        store
            .create_project(&new_id(), "Version fixture", "Versioned dependency test")
            .unwrap(),
    )
    .unwrap();
    store
        .control_run(&new_id(), &project.id, RunControl::Start)
        .unwrap();
    let run = store.admit_projects(1).unwrap().remove(0);
    store.ensure_stage_task(&run, json!({})).unwrap();
    let (task, attempt) = store.claim_task().unwrap().unwrap();
    let candidate = Record {
        id: new_id(),
        project_id: project.id.clone(),
        run_id: Some(run.id.clone()),
        branch_id: None,
        revision: 1,
        research_revision: 1,
        kind: "candidate_idea".into(),
        title: "Stable hypothesis".into(),
        body: json!({"hypothesis":"unchanged"}),
        evidence_kind: EvidenceKind::Hypothesis,
        applicability: Applicability::Current,
        source_refs: vec![],
        attempt_id: Some(attempt.id.clone()),
        created_at: now(),
    };
    let reference = ObjectRef {
        id: candidate.id.clone(),
        revision: 1,
    };
    store.insert_record(&candidate).unwrap();
    let search = Record {
        id: new_id(),
        kind: "idea_search".into(),
        body: json!({"idea_ref":reference,"queries":["original query"]}),
        source_refs: vec![reference.clone()],
        ..candidate.clone()
    };
    store.insert_record(&search).unwrap();
    store
        .revise_route(
            &task,
            &attempt,
            Stage::NoveltyReview,
            "representation correction",
            &[reference.clone()],
            &BTreeSet::from(["candidate_idea".into(), "idea_search".into()]),
            Usage::default(),
        )
        .unwrap();
    let current = store
        .stage_records(&project.id, "idea_search", 2)
        .unwrap()
        .remove(0);
    assert_eq!(
        current.body["idea_ref"],
        json!({"id":candidate.id,"revision":2})
    );
    let original = store
        .record(
            &project.id,
            &ObjectRef {
                id: search.id,
                revision: 1,
            },
        )
        .unwrap();
    assert_eq!(original.body["idea_ref"], json!(reference));
    assert_eq!(current.body["queries"], original.body["queries"]);
    assert!(
        current.body["reuse_basis"]["reference_rebindings"]
            .as_array()
            .unwrap()
            .len()
            <= 2
    );
}
