use haopaper_domain::{
    AppResult, Command, CommandEnvelope, CONTRACT_VERSION, ModelDefinition, ModelProtocol,
    ModelProvider, new_id,
};
use haopaper_orchestrator::Engine;
use haopaper_storage::{CredentialStore, Store};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::oneshot,
    task::JoinHandle,
    time::timeout,
};

const MODEL_LIST: &str = r#"{"data":[{"id":"available"},{"id":"new-remote"}]}"#;

enum Reply {
    Models,
    Unavailable,
    Truncated,
    Paused {
        requested: oneshot::Sender<()>,
        release: oneshot::Receiver<()>,
    },
}

async fn fixture(replies: Vec<Reply>) -> anyhow::Result<(SocketAddr, JoinHandle<anyhow::Result<()>>)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let server = tokio::spawn(async move {
        for reply in replies {
            let (mut socket, _) = timeout(Duration::from_secs(15), listener.accept()).await??;
            let mut request = Vec::new();
            let mut buffer = [0u8; 1024];
            loop {
                let size = timeout(Duration::from_secs(15), socket.read(&mut buffer)).await??;
                anyhow::ensure!(size > 0, "request ended before headers");
                request.extend_from_slice(&buffer[..size]);
                anyhow::ensure!(request.len() <= 16 * 1024, "request headers too large");
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            let request_line = request.split(|byte| *byte == b'\n').next().unwrap_or_default();
            anyhow::ensure!(
                request_line == b"GET /v1/models HTTP/1.1\r",
                "unexpected request: {}",
                String::from_utf8_lossy(request_line)
            );
            let (status, body, declared_size) = match reply {
                Reply::Models => ("200 OK", MODEL_LIST, MODEL_LIST.len()),
                Reply::Unavailable => ("503 Service Unavailable", "unavailable", 11),
                Reply::Truncated => {
                    let body = r#"{"data":[{"id":"not-saved"}"#;
                    ("200 OK", body, body.len() + 32)
                }
                Reply::Paused { requested, release } => {
                    requested
                        .send(())
                        .map_err(|_| anyhow::anyhow!("request observer dropped"))?;
                    timeout(Duration::from_secs(15), release).await??;
                    ("200 OK", MODEL_LIST, MODEL_LIST.len())
                }
            };
            let headers = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {declared_size}\r\nConnection: close\r\n\r\n"
            );
            socket.write_all(headers.as_bytes()).await?;
            socket.write_all(body.as_bytes()).await?;
            socket.shutdown().await?;
        }
        Ok(())
    });
    Ok((address, server))
}

fn setup(root: &Path, address: SocketAddr) -> anyhow::Result<(Arc<Engine>, Arc<Store>)> {
    let store = Arc::new(Store::open(root.join("workspace"))?);
    let credentials = Arc::new(CredentialStore::new(root.join("credentials"))?);
    let mut settings = store.settings()?;
    let models: Vec<ModelDefinition> = serde_json::from_value(json!([
        {
            "id": "available",
            "identity": "vendor/canonical-available",
            "aliases": ["available-alias", "old-name"],
            "capabilities": ["text", "vision"],
            "capability_checks": {"vision": {"verified": true, "note": "existing check"}},
            "context_limit": 131072,
            "parameters": {"temperature": 0.25}
        },
        {
            "id": "manual-only",
            "identity": "vendor/manual-model",
            "aliases": ["manual-alias"],
            "capabilities": ["text", "json_object"],
            "capability_checks": {"json_object": {"verified": true}},
            "context_limit": 32768,
            "parameters": {"top_p": 0.9}
        }
    ]))?;
    settings.providers.push(ModelProvider {
        id: "fixture".into(),
        name: "Fixture".into(),
        revision: 1,
        enabled: true,
        protocol: ModelProtocol::OpenaiChatCompletions,
        base_url: format!("http://{address}"),
        endpoint: None,
        credential_ref: None,
        auth_header: None,
        extra_headers: BTreeMap::new(),
        secret_headers: BTreeMap::new(),
        models,
        models_endpoint: None,
        anthropic_version: None,
    });
    store.save_settings(&new_id(), settings)?;
    Ok((Engine::new(store.clone(), credentials)?, store))
}

async fn sync(engine: &Arc<Engine>) -> AppResult<Value> {
    engine
        .dispatch(CommandEnvelope {
            version: CONTRACT_VERSION,
            request_id: new_id(),
            command: Command::SyncModels {
                provider_id: "fixture".into(),
            },
        })
        .await
}

#[tokio::test]
async fn sync_appends_models_preserves_metadata_and_is_idempotent() -> anyhow::Result<()> {
    let (address, server) = fixture(vec![Reply::Models, Reply::Models]).await?;
    let root = tempfile::tempdir()?;
    let (engine, store) = setup(root.path(), address)?;
    let before = store.settings()?;
    assert!(before.routes.is_empty());

    let result = timeout(Duration::from_secs(15), sync(&engine)).await??;
    assert_eq!(result["provider"], "fixture");
    assert_eq!(result["models"], json!(["available", "new-remote"]));
    let after = store.settings()?;
    assert_eq!(after.revision, before.revision + 1);
    assert_eq!(after.providers[0].revision, after.revision);
    let models = &after.providers[0].models;
    assert_eq!(models.len(), 3);
    assert_eq!(
        serde_json::to_value(&models[..2])?,
        serde_json::to_value(&before.providers[0].models)?
    );
    assert_eq!(models[2].id, "new-remote");
    assert_eq!(models[2].identity, "new-remote");

    let after_first = serde_json::to_value(&after)?;
    timeout(Duration::from_secs(15), sync(&engine)).await??;
    assert_eq!(serde_json::to_value(store.settings()?)?, after_first);
    server.await??;
    Ok(())
}

#[tokio::test]
async fn sync_rejects_provider_changes_made_while_request_is_in_flight() -> anyhow::Result<()> {
    let (requested_tx, requested_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let (address, server) = fixture(vec![Reply::Paused {
        requested: requested_tx,
        release: release_rx,
    }])
    .await?;
    let root = tempfile::tempdir()?;
    let (engine, store) = setup(root.path(), address)?;

    let pending_sync = tokio::spawn(async move { sync(&engine).await });
    timeout(Duration::from_secs(15), requested_rx).await??;
    let mut edited = store.settings()?;
    let provider = &mut edited.providers[0];
    provider.name = "Edited during sync".into();
    provider.models[0].aliases.push("new-alias".into());
    provider.models.push(ModelDefinition {
        id: "manual-during-sync".into(),
        identity: "vendor/manual-during-sync".into(),
        aliases: vec!["new-manual-alias".into()],
        context_limit: Some(65536),
        ..Default::default()
    });
    let saved = store.save_settings(&new_id(), edited)?;
    assert_eq!(saved["providers"][0]["name"], "Edited during sync");
    assert_eq!(
        saved["providers"][0]["models"][0]["aliases"],
        json!(["available-alias", "old-name", "new-alias"])
    );
    assert_eq!(saved["providers"][0]["models"][2]["id"], "manual-during-sync");
    assert_eq!(
        saved["providers"][0]["models"][2]["identity"],
        "vendor/manual-during-sync"
    );
    release_tx
        .send(())
        .map_err(|_| anyhow::anyhow!("fixture stopped before release"))?;

    let result = timeout(Duration::from_secs(15), pending_sync).await??;
    let error = result.expect_err("sync must reject the concurrent provider change");
    assert!(
        error.message.contains("提供商配置已更改"),
        "unexpected sync error: {error:?}"
    );
    assert_eq!(serde_json::to_value(store.settings()?)?, saved);
    server.await??;
    Ok(())
}

#[tokio::test]
async fn service_and_transport_failures_leave_settings_unchanged() -> anyhow::Result<()> {
    let (address, server) = fixture(vec![Reply::Unavailable, Reply::Truncated]).await?;
    let root = tempfile::tempdir()?;
    let (engine, store) = setup(root.path(), address)?;
    let before = serde_json::to_value(store.settings()?)?;

    for _ in 0..2 {
        let result = timeout(Duration::from_secs(15), sync(&engine)).await?;
        assert!(result.is_err());
        assert_eq!(serde_json::to_value(store.settings()?)?, before);
    }
    server.await??;
    Ok(())
}
