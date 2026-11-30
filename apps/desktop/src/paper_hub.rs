#![cfg(windows)]

use haopaper_domain::{AppError, AppResult, new_id};
use haopaper_literature::{
    hub::{
        self, HubDownloadOutcome, HubDownloadRequest, HubEnvironment, HubPaper, HubReadRequest,
        HubReadResponse, HubRelationsRequest, HubSearchRequest, HubSearchResponse, JournalMetric,
    },
    sciverse::{self, SciVerseClient},
};
use haopaper_orchestrator::Engine;
use serde_json::{Value, json};
use std::sync::Arc;

fn resolve_sciverse(engine: &Engine) -> Option<(String, String)> {
    if let Ok(settings) = engine.store.settings() {
        if let Some(svc) = settings
            .services
            .iter()
            .find(|s| s.kind == "sciverse" && s.enabled)
        {
            if let Some(cred_ref) = svc.credential_ref.as_deref() {
                if let Ok(secret) = engine.credentials.get(cred_ref) {
                    if !secret.trim().is_empty() {
                        if let Ok(base) = sciverse::validate_sciverse_base(&svc.base_url) {
                            return Some((base, secret));
                        }
                    }
                }
            }
        }
    }
    sciverse::resolve_local_credentials()
}

fn current_proxy(engine: &Engine) -> Option<String> {
    engine.store.settings().ok().and_then(|s| s.proxy.url())
}

#[tauri::command]
pub async fn paper_hub_env(engine: tauri::State<'_, Arc<Engine>>) -> AppResult<HubEnvironment> {
    let configured = resolve_sciverse(engine.inner()).is_some();
    Ok(hub::detect_environment(configured))
}

#[tauri::command]
pub async fn paper_hub_search(
    engine: tauri::State<'_, Arc<Engine>>,
    request: HubSearchRequest,
) -> AppResult<HubSearchResponse> {
    let cred = resolve_sciverse(engine.inner());
    let proxy = current_proxy(engine.inner());
    hub::hub_search(&request, cred, proxy.as_deref())
        .await
        .map_err(|e| AppError::new("paper_hub_search_failed", e.to_string()))
}

#[tauri::command]
pub async fn paper_hub_journal_metrics(
    engine: tauri::State<'_, Arc<Engine>>,
    journals: Vec<String>,
) -> AppResult<Vec<JournalMetric>> {
    let proxy = current_proxy(engine.inner());
    hub::hub_journal_metrics(&journals, proxy.as_deref())
        .await
        .map_err(|e| AppError::new("paper_hub_metrics_failed", e.to_string()))
}

#[tauri::command]
pub async fn paper_hub_relations(
    engine: tauri::State<'_, Arc<Engine>>,
    request: HubRelationsRequest,
) -> AppResult<Vec<HubPaper>> {
    let cred = resolve_sciverse(engine.inner());
    let proxy = current_proxy(engine.inner());
    hub::hub_relations(&request, cred, proxy.as_deref())
        .await
        .map_err(|e| AppError::new("paper_hub_relations_failed", e.to_string()))
}

#[tauri::command]
pub async fn paper_hub_read_online(
    engine: tauri::State<'_, Arc<Engine>>,
    request: HubReadRequest,
) -> AppResult<HubReadResponse> {
    let cred = resolve_sciverse(engine.inner());
    let proxy = current_proxy(engine.inner());
    hub::hub_read_online(&request, cred, proxy.as_deref())
        .await
        .map_err(|e| AppError::new("paper_hub_read_failed", e.to_string()))
}

#[tauri::command]
pub async fn paper_hub_read_resource(
    engine: tauri::State<'_, Arc<Engine>>,
    file_name: String,
) -> AppResult<String> {
    let (base, token) = resolve_sciverse(engine.inner())
        .ok_or_else(|| AppError::new("sciverse_unconfigured", "未找到 SciVerse 凭据"))?;
    let proxy = current_proxy(engine.inner());
    let client = SciVerseClient::from_base_with_proxy(&base, proxy.as_deref())
        .map_err(|e| AppError::new("sciverse_client_failed", e.to_string()))?;
    let (media, bytes) = client
        .resource(&file_name, &token)
        .await
        .map_err(|e| AppError::new("sciverse_resource_failed", e.to_string()))?;
    let encoded = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes);
    Ok(format!("data:{media};base64,{encoded}"))
}

#[tauri::command]
pub async fn paper_hub_download(
    engine: tauri::State<'_, Arc<Engine>>,
    project_id: String,
    request: HubDownloadRequest,
) -> AppResult<Value> {
    if project_id.trim().is_empty() {
        return Err(AppError::new(
            "no_project",
            "请先选择或创建一个科研项目再下载入库",
        ));
    }
    let proxy = current_proxy(engine.inner());
    let save_dir = std::env::temp_dir()
        .join("haopaper-downloads")
        .join(new_id());
    let outcome = hub::hub_download_pdf(&request, &save_dir, proxy.as_deref())
        .await
        .map_err(|e| AppError::new("paper_hub_download_failed", e.to_string()))?;

    match outcome {
        HubDownloadOutcome::Downloaded {
            path,
            filename,
            bytes,
            via,
        } => {
            let store = engine.store.clone();
            let pid = project_id.clone();
            let import_path = path.clone();
            let imported = tokio::task::spawn_blocking(move || {
                store.import_papers(&new_id(), &pid, &[import_path])
            })
            .await
            .map_err(|e| AppError::new("import_failed", e.to_string()))?
            .map_err(|e| AppError::new("import_failed", e.to_string()))?;

            let artifact_id = imported
                .as_array()
                .and_then(|arr| arr.first())
                .and_then(|item| item["id"].as_str())
                .map(str::to_owned);

            Ok(json!({
                "status": "downloaded",
                "filename": filename,
                "bytes": bytes,
                "via": via,
                "artifact_id": artifact_id,
            }))
        }
        HubDownloadOutcome::NeedsInstitutional {
            landing_url,
            las_url,
            vendor,
            reason,
        } => Ok(json!({
            "status": "needs_institutional",
            "landing_url": landing_url,
            "las_url": las_url,
            "vendor": vendor,
            "reason": reason,
        })),
    }
}

#[tauri::command]
pub async fn paper_hub_open_url(url: String, prefer_ego: bool) -> AppResult<String> {
    let parsed = url::Url::parse(url.trim())
        .map_err(|_| AppError::new("invalid_url", "目标链接格式无效"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(AppError::new(
            "invalid_url",
            "仅允许打开 http 或 https 链接",
        ));
    }
    let clean_url = parsed.to_string();
    if prefer_ego {
        if let Some(ego) = hub::find_ego_browser() {
            if std::process::Command::new(&ego)
                .arg(&clean_url)
                .spawn()
                .is_ok()
            {
                return Ok("ego-browser".into());
            }
        }
    }
    open::that(&clean_url).map_err(|e| AppError::new("open_url_failed", e.to_string()))?;
    Ok("system-browser".into())
}

#[tauri::command]
pub async fn open_workflow_export(
    engine: tauri::State<'_, Arc<Engine>>,
    project_id: String,
    filename: String,
) -> AppResult<()> {
    let trimmed = filename.trim();
    if trimmed.is_empty()
        || trimmed.contains(['/', '\\'])
        || trimmed.contains("..")
        || trimmed.starts_with('.')
    {
        return Err(AppError::new("invalid_filename", "导出文件名无效"));
    }
    let dir = engine
        .store
        .project_directory(&project_id)
        .map_err(|e| AppError::new("project_not_found", e.to_string()))?
        .join("exports");
    let canonical_dir = std::fs::canonicalize(&dir)
        .map_err(|_| AppError::new("export_missing", "导出目录尚不存在"))?;
    let target = std::fs::canonicalize(canonical_dir.join(trimmed))
        .map_err(|_| AppError::new("export_missing", "找不到对应的导出文件"))?;
    if !target.starts_with(&canonical_dir) || !target.is_file() {
        return Err(AppError::new("invalid_path", "导出文件路径越界"));
    }
    open::that(&target).map_err(|e| AppError::new("open_failed", e.to_string()))?;
    Ok(())
}
