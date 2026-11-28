use anyhow::{Context, Result, bail};
use haopaper_domain::CommandEnvelope;
use haopaper_orchestrator::Engine;
use haopaper_storage::{CredentialStore, Store};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::{
    sync::{Semaphore, mpsc},
    task::JoinSet,
};

#[derive(Deserialize)]
struct Request {
    id: String,
    envelope: CommandEnvelope,
}

fn send(output: &Mutex<io::Stdout>, value: &Value) -> Result<()> {
    let mut output = output.lock().map_err(|_| anyhow::anyhow!("输出锁异常"))?;
    serde_json::to_writer(&mut *output, value)?;
    output.write_all(b"\n")?;
    output.flush()?;
    Ok(())
}

fn argument(name: &str) -> Result<PathBuf> {
    let mut args = std::env::args_os();
    while let Some(arg) = args.next() {
        if arg == name {
            return args.next().map(PathBuf::from).context("参数缺少路径");
        }
    }
    bail!("缺少参数 {name}")
}

#[tokio::main]
async fn main() -> Result<()> {
    let root = argument("--data-dir")?;
    let credentials = argument("--credentials-dir")?;
    let resources = argument("--resource-dir")?;
    let store = Arc::new(Store::open(root)?);
    let credentials = Arc::new(CredentialStore::new(credentials)?);
    store.recover()?;
    let engine = Engine::new(store, credentials)?;
    engine.set_runner_binary(resources.join("binaries/haopaper-job-runner-linux-x64"));
    engine.set_reading_assets(resources.join("reading-assets"));

    #[cfg(windows)]
    if std::env::args_os().any(|arg| arg == "--enable-browser") {
        let browser = haopaper_orchestrator::browser::BrowserBroker::new(
            engine.store.clone(),
            std::env::current_exe()?,
            resources.join("binaries/haopaper-browser-host.exe"),
        );
        engine.set_browser(browser.clone());
        if let Err(error) = browser.setup() {
            eprintln!("浏览器组件等待配置：{error}");
        }
        tokio::spawn(async move {
            if let Err(error) = browser.run().await {
                eprintln!("浏览器连接服务不可用：{error}");
            }
        });
    }

    let output = Arc::new(Mutex::new(io::stdout()));
    let mut updates = engine.updates.subscribe();
    let event_output = output.clone();
    let event_task = tokio::spawn(async move {
        loop {
            let event = match updates.recv().await {
                Ok(event) => event,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    json!({"type":"state_changed"})
                }
                Err(_) => break,
            };
            if send(&event_output, &json!({"event": event})).is_err() {
                break;
            }
        }
    });
    let background = tokio::spawn(engine.clone().run());
    send(&output, &json!({"ready": true, "protocol": 1}))?;

    let (tx, mut rx) = mpsc::channel::<String>(32);
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            match line {
                Ok(line) => {
                    if tx.blocking_send(line).is_err() {
                        break;
                    }
                }
                _ => break,
            }
        }
    });

    let mut requests = JoinSet::new();
    let slots = Arc::new(Semaphore::new(16));
    while let Some(line) = rx.recv().await {
        let value = serde_json::from_str::<Value>(&line).unwrap_or(Value::Null);
        let request_id = value
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty() && id.len() <= 128)
            .map(str::to_owned);
        let request = match serde_json::from_value::<Request>(value) {
            Ok(request) if !request.id.is_empty() && request.id.len() <= 128 => request,
            _ => {
                send(
                    &output,
                    &json!({"id": request_id, "error": {"code": "invalid_request", "message": "请求格式无效"}}),
                )?;
                continue;
            }
        };
        let permit = slots.clone().acquire_owned().await?;
        let engine = engine.clone();
        let output = output.clone();
        requests.spawn(async move {
            let _permit = permit;
            let reply = match engine.dispatch(request.envelope).await {
                Ok(result) => json!({"id": request.id, "result": result}),
                Err(error) => json!({"id": request.id, "error": error}),
            };
            let _ = send(&output, &reply);
        });
        while requests.try_join_next().is_some() {}
    }
    engine.stop();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(6), async {
        while requests.join_next().await.is_some() {}
        let _ = background.await;
    })
    .await;
    requests.abort_all();
    event_task.abort();
    Ok(())
}
