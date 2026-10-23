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
    let merged: ResearchBranch = serde_json::from_value(
        store
            .merge_branch(&new_id(), &project.id, &second.id, "held-out passed")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(merged.status, BranchStatus::Merged);
    assert_eq!(merged.merge_reason.as_deref(), Some("held-out passed"));

    let snapshot = store.snapshot(&project.id).unwrap();
    assert_eq!(snapshot.branches.len(), 3);
    assert_eq!(
        store
            .prune_branch(&new_id(), &project.id, &second.id, "late")
            .unwrap_err()
            .to_string(),
        "当前分支状态不能剪枝"
    );
}
