use anyhow::{Context, Result};
use haopaper_domain::*;
use haopaper_orchestrator::Engine;
use haopaper_storage::{CredentialStore, Store};
use serde_json::json;
use std::{path::PathBuf, sync::Arc};

#[tokio::main]
async fn main() -> Result<()> {
    let args = std::env::args().collect::<Vec<_>>();
    let value = |key: &str| {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
            .cloned()
            .context(format!("missing {key}"))
    };
    let store = Arc::new(Store::open(
        PathBuf::from(value("--workspace")?).join("workspace"),
    )?);
    let settings = store.settings()?;
    if args.iter().any(|a| a == "--list") {
        println!("{}",json!(settings.providers.iter().map(|p|json!({"provider":p.id,"protocol":p.protocol,"models":p.models.iter().map(|m|&m.id).collect::<Vec<_>>()})).collect::<Vec<_>>()));
        return Ok(());
    }
    let directory = directories::ProjectDirs::from("com", "HAOPaper", "HAOPaper")
        .context("Windows user directory unavailable")?
        .data_local_dir()
        .join("credentials");
    let engine = Engine::new(store, Arc::new(CredentialStore::new(directory)?))?;
    let model = ModelRef {
        provider_id: value("--provider")?,
        model: value("--model")?,
    };
    for capability in value("--capabilities")?.split(',') {
        let result = engine
            .dispatch(CommandEnvelope {
                version: CONTRACT_VERSION,
                request_id: new_id(),
                command: Command::ProbeModel {
                    model: model.clone(),
                    capability: capability.into(),
                },
            })
            .await;
        match result {
            Ok(result) => {
                let check = &result["probe"];
                println!(
                    "{}",
                    json!({"protocol":check["protocol"],"model":check["model"],"capability":check["capability"],"passed":check["passed"],"actual_models":check["actual_models"],"calls":check["usage"]["model_calls"],"explanation":check["explanation"]})
                );
            }
            Err(error) => println!(
                "{}",
                json!({"model":model.model,"capability":capability,"error":error.to_string()})
            ),
        }
    }
    Ok(())
}
