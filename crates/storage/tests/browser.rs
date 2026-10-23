use haopaper_domain::*;
use haopaper_storage::Store;
use serde_json::json;

#[test]
fn browser_receipts_are_durable_and_old_connection_loss_does_not_poison_reconnection() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path()).unwrap();
    let project: Project = serde_json::from_value(
        store
            .create_project(&new_id(), "Browser fixture", "Transport test only")
            .unwrap(),
    )
    .unwrap();
    let session = new_id();
    let previous = new_id();
    let current = new_id();
    let submit = |url: &str| {
        store
            .enqueue_manual_task(
                &new_id(),
                &project.id,
                "browser_action",
                json!({"action":{"type":"navigate","url":url}}),
            )
            .unwrap();
        store.claim_task().unwrap().unwrap()
    };
    let (first, attempt) = submit("https://example.org/first");
    store
        .reserve_browser_action(
            &first,
            &attempt,
            &project.active_run_id,
            &session,
            &previous,
            &BrowserAction::Navigate {
                url: "https://example.org/first".into(),
            },
        )
        .unwrap();
    let (second, next) = submit("https://example.org/second");
    store
        .reserve_browser_action(
            &second,
            &next,
            &project.active_run_id,
            &session,
            &current,
            &BrowserAction::Navigate {
                url: "https://example.org/second".into(),
            },
        )
        .unwrap();
    store
        .mark_browser_unknown(&session, &previous, "old socket closed")
        .unwrap();
    assert_eq!(
        store
            .browser_action(&project.id, &first.id)
            .unwrap()
            .unwrap()
            .state,
        "unknown"
    );
    assert_eq!(
        store
            .browser_action(&project.id, &second.id)
            .unwrap()
            .unwrap()
            .state,
        "dispatching"
    );
    let receipt = json!({"id":first.id,"task_id":project.active_run_id,"session_id":session,"state":"completed","result":{"tab_id":42}});
    assert!(
        store
            .save_browser_receipt(&new_id(), &first.id, &receipt)
            .is_err()
    );
    store
        .save_browser_receipt(&session, &first.id, &receipt)
        .unwrap();
    store
        .save_browser_receipt(&session, &first.id, &receipt)
        .unwrap();
    let mut different = receipt.clone();
    different["result"]["tab_id"] = json!(99);
    assert!(
        store
            .save_browser_receipt(&session, &first.id, &different)
            .is_err()
    );
    store
        .fail_task(
            &first.id,
            &attempt.id,
            "lost foreground response",
            true,
            Usage::default(),
        )
        .unwrap();
    let (recovered, same_attempt) = store.claim_browser_recovery().unwrap().unwrap();
    assert_eq!(recovered.id, first.id);
    assert_eq!(same_attempt.id, attempt.id);
}
