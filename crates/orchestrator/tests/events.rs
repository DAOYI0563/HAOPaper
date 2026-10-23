use haopaper_domain::*;
use haopaper_orchestrator::Engine;
use haopaper_storage::{CredentialStore, Store};
use std::{sync::Arc, time::Duration};

#[tokio::test]
async fn reading_state_does_not_trigger_an_event_feedback_loop() {
    let root = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(root.path().join("workspace")).unwrap());
    let credentials = Arc::new(CredentialStore::new(root.path().join("credentials")).unwrap());
    let engine = Engine::new(store, credentials).unwrap();
    let mut updates = engine.updates.subscribe();
    let worker = tokio::spawn(engine.clone().run());
    tokio::time::timeout(Duration::from_secs(2), updates.recv())
        .await
        .unwrap()
        .unwrap();
    // Emulate the UI: every update causes a read. A read must not emit a new update.
    for _ in 0..8 {
        engine
            .dispatch(CommandEnvelope {
                version: CONTRACT_VERSION,
                request_id: new_id(),
                command: Command::Workspace,
            })
            .await
            .unwrap();
    }
    assert!(
        tokio::time::timeout(Duration::from_millis(200), updates.recv())
            .await
            .is_err()
    );
    engine.stop();
    worker.await.unwrap();
}
