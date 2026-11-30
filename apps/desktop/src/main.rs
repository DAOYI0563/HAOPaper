#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::{Context, Result};
use haopaper_orchestrator::Engine;
use haopaper_storage::{CredentialStore, Store};
use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::Path,
    sync::{Arc, Mutex},
};
use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

#[derive(Clone)]
struct LogWriter(Arc<Mutex<File>>);

impl Write for LogWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .map_err(|_| std::io::Error::other("日志文件锁异常"))?
            .write(buffer)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0
            .lock()
            .map_err(|_| std::io::Error::other("日志文件锁异常"))?
            .flush()
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogWriter {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn main() {
    let directories = match directories::ProjectDirs::from("com", "HAOPaper", "HAOPaper") {
        Some(directories) => directories,
        None => {
            eprintln!("HAOPaper: 无法确定当前用户的数据目录");
            std::process::exit(1);
        }
    };
    let root = data_root(&directories);
    let credential_directory = if custom_data_root() {
        root.join("credentials")
    } else {
        directories.data_local_dir().join("credentials")
    };
    #[cfg(windows)]
    // SAFETY: set before any thread or WebView2 initialization.
    unsafe {
        std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", root.join("webview"));
    }
    if let Err(error) = init_logging(&root) {
        eprintln!("HAOPaper: 无法初始化日志：{error:#}");
    }
    install_panic_hook();
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        data_directory = %root.display(),
        "HAOPaper starting"
    );
    if let Err(error) = start(root, credential_directory) {
        tracing::error!("{error:#}");
        eprintln!("HAOPaper: {error:#}");
        std::process::exit(1);
    }
}

fn portable_root() -> Option<std::path::PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let directory = executable.parent()?;
    directory
        .join("portable.txt")
        .is_file()
        .then(|| directory.join("data"))
}

fn custom_data_root() -> bool {
    let args: Vec<_> = std::env::args().collect();
    args.iter().any(|a| a == "--data-dir")
        || std::env::var_os("HAOPAPER_DATA_DIR").is_some()
        || portable_root().is_some()
}

fn data_root(directories: &directories::ProjectDirs) -> std::path::PathBuf {
    let args: Vec<_> = std::env::args().collect();
    args.iter()
        .position(|a| a == "--data-dir")
        .and_then(|i| args.get(i + 1))
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HAOPAPER_DATA_DIR").map(Into::into))
        .or_else(portable_root)
        .unwrap_or_else(|| directories.data_local_dir().join("workspace"))
}

fn init_logging(root: &Path) -> Result<()> {
    let directory = root.join("logs");
    std::fs::create_dir_all(&directory)?;
    let path = directory.join("haopaper.log");
    if std::fs::metadata(&path).is_ok_and(|metadata| metadata.len() > 20 * 1024 * 1024) {
        let previous = directory.join("haopaper.log.1");
        let _ = std::fs::remove_file(&previous);
        std::fs::rename(&path, &previous)?;
    }
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let writer = LogWriter(Arc::new(Mutex::new(file)));
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("haopaper=info,warn"));
    let file_layer = tracing_subscriber::fmt::layer()
        .with_writer(writer)
        .with_ansi(false);
    let stderr_layer = tracing_subscriber::fmt::layer().with_writer(std::io::stderr);
    tracing_subscriber::registry()
        .with(filter)
        .with(file_layer)
        .with(stderr_layer)
        .try_init()?;
    Ok(())
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map(|location| {
                format!(
                    "{}:{}:{}",
                    location.file(),
                    location.line(),
                    location.column()
                )
            })
            .unwrap_or_else(|| "unknown".into());
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|message| (*message).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".into());
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!(
            panic = %message,
            location = %location,
            backtrace = %backtrace,
            "unhandled panic"
        );
        eprintln!("HAOPaper panic: {message} ({location})");
    }));
}

fn start(root: std::path::PathBuf, credential_directory: std::path::PathBuf) -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    if args.iter().any(|a| a == "--import-settings-stdin") {
        let store = Arc::new(Store::open(&root)?);
        let credentials = Arc::new(CredentialStore::new(&credential_directory)?);
        // Development/bootstrap helper: secrets are accepted only through stdin and encrypted immediately.
        let value: serde_json::Value = serde_json::from_reader(std::io::stdin().lock())?;
        if let Some(secrets) = value.get("secrets").and_then(serde_json::Value::as_object) {
            for (reference, secret) in secrets {
                credentials.set(reference, secret.as_str().context("凭据格式错误")?)?;
            }
        }
        let mut settings: haopaper_domain::Settings =
            serde_json::from_value(value.get("settings").context("缺少设置")?.clone())?;
        settings.revision = store.settings()?.revision;
        store.save_settings(&haopaper_domain::new_id(), settings)?;
        println!("Settings imported; credentials protected for the current Windows user.");
        return Ok(());
    }
    if args.iter().any(|a| a == "--command-stdin") {
        let store = Arc::new(Store::open(&root)?);
        let credentials = Arc::new(CredentialStore::new(&credential_directory)?);
        let engine = Engine::new(store, credentials)?;
        let envelope = serde_json::from_reader(std::io::stdin().lock())?;
        let runtime = tokio::runtime::Runtime::new()?;
        let result = runtime.block_on(engine.dispatch(envelope));
        serde_json::to_writer(std::io::stdout().lock(), &result)?;
        return Ok(());
    }
    #[cfg(windows)]
    {
        desktop::run(root, credential_directory)?;
    }
    #[cfg(not(windows))]
    {
        anyhow::bail!("HAOPaper 桌面版需要 Windows，请编译 x86_64-pc-windows-msvc 目标");
    }
    #[allow(unreachable_code)]
    Ok(())
}

#[cfg(windows)]
mod paper_hub;

#[cfg(windows)]
mod desktop {
    use super::*;
    use haopaper_domain::*;
    use tauri::{
        Emitter, Manager,
        menu::{Menu, MenuItem},
        tray::TrayIconBuilder,
    };
    use tauri_plugin_dialog::DialogExt;

    #[tauri::command]
    async fn dispatch(
        engine: tauri::State<'_, Arc<Engine>>,
        envelope: CommandEnvelope,
    ) -> AppResult<serde_json::Value> {
        engine.inner().dispatch(envelope).await
    }

    #[tauri::command]
    async fn pick_papers(app: tauri::AppHandle, directory: bool) -> AppResult<Vec<String>> {
        tauri::async_runtime::spawn_blocking(move || {
            let dialog = app.dialog().file();
            if directory {
                Ok(dialog
                    .blocking_pick_folder()
                    .map(|p| vec![p.to_string()])
                    .unwrap_or_default())
            } else {
                Ok(dialog
                    .add_filter("PDF 论文", &["pdf"])
                    .blocking_pick_files()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| p.to_string())
                    .collect())
            }
        })
        .await
        .map_err(|e| AppError::new("dialog_failed", e.to_string()))?
    }

    #[tauri::command]
    async fn pick_markdown(app: tauri::AppHandle, directory: bool) -> AppResult<Vec<String>> {
        tauri::async_runtime::spawn_blocking(move || {
            let dialog = app.dialog().file();
            if directory {
                Ok(dialog
                    .blocking_pick_folder()
                    .map(|p| vec![p.to_string()])
                    .unwrap_or_default())
            } else {
                Ok(dialog
                    .add_filter("Markdown 全文", &["md", "markdown"])
                    .blocking_pick_files()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| p.to_string())
                    .collect())
            }
        })
        .await
        .map_err(|e| AppError::new("dialog_failed", e.to_string()))?
    }

    #[tauri::command]
    async fn pick_backup_path(app: tauri::AppHandle, mode: String) -> AppResult<Option<String>> {
        tauri::async_runtime::spawn_blocking(move || {
            let dialog = app.dialog().file();
            let path = match mode.as_str() {
                "restore" => dialog
                    .add_filter("HAOPaper 迁移包", &["haopaper", "zip"])
                    .blocking_pick_file(),
                "export" => dialog
                    .set_file_name("research.haopaper")
                    .add_filter("HAOPaper 迁移包", &["haopaper"])
                    .blocking_save_file(),
                "directory" => dialog.blocking_pick_folder(),
                _ => return Err(AppError::new("invalid_dialog", "未知的文件选择方式")),
            };
            Ok(path.map(|p| p.to_string()))
        })
        .await
        .map_err(|e| AppError::new("dialog_failed", e.to_string()))?
    }

    #[tauri::command]
    fn open_browser_bundle(app: tauri::AppHandle) -> AppResult<()> {
        let directory = app
            .path()
            .resolve("browser-extension", tauri::path::BaseDirectory::Resource)
            .map_err(|e| AppError::new("missing_extension", e.to_string()))?;
        if !directory.is_dir() {
            return Err(AppError::new(
                "missing_extension",
                "安装资源中的浏览器扩展包缺失",
            ));
        }
        open::that(directory).map_err(|e| AppError::new("open_failed", e.to_string()))
    }

    #[tauri::command]
    async fn open_artifact(
        engine: tauri::State<'_, Arc<Engine>>,
        project_id: String,
        artifact_id: String,
    ) -> AppResult<()> {
        let path = engine
            .store
            .artifact_path(&project_id, &artifact_id)
            .map_err(|e| AppError::new("artifact_missing", e.to_string()))?;
        open::that(path).map_err(|e| AppError::new("open_failed", e.to_string()))
    }

    #[tauri::command]
    async fn open_artifact_page(
        engine: tauri::State<'_, Arc<Engine>>,
        project_id: String,
        artifact_id: String,
        page: u32,
    ) -> AppResult<()> {
        let artifact = engine
            .store
            .artifact(&project_id, &artifact_id)
            .map_err(|e| AppError::new("artifact_missing", e.to_string()))?;
        if artifact.media_type != "application/pdf" || page == 0 {
            return Err(AppError::new(
                "invalid_pdf_location",
                "请选择 PDF 和有效页码",
            ));
        }
        let path = engine
            .store
            .artifact_path(&project_id, &artifact_id)
            .map_err(|e| AppError::new("artifact_missing", e.to_string()))?;
        let mut url = url::Url::from_file_path(&path)
            .map_err(|_| AppError::new("invalid_pdf_location", "无法定位 PDF 文件"))?;
        url.set_fragment(Some(&format!("page={page}")));
        open::that(url.as_str()).map_err(|e| AppError::new("open_failed", e.to_string()))
    }

    #[tauri::command]
    async fn read_artifact_bytes(
        engine: tauri::State<'_, Arc<Engine>>,
        project_id: String,
        artifact_id: String,
    ) -> AppResult<String> {
        let path = engine
            .store
            .artifact_path(&project_id, &artifact_id)
            .map_err(|e| AppError::new("artifact_missing", e.to_string()))?;
        let bytes = tauri::async_runtime::spawn_blocking(move || std::fs::read(path))
            .await
            .map_err(|e| AppError::new("read_failed", e.to_string()))?
            .map_err(|e| AppError::new("read_failed", e.to_string()))?;
        Ok(base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            &bytes,
        ))
    }

    #[tauri::command]
    fn open_research_artifact(
        engine: tauri::State<'_, Arc<Engine>>,
        project_id: String,
        reference: ObjectRef,
    ) -> AppResult<()> {
        let record = engine
            .store
            .record(&project_id, &reference)
            .map_err(|error| AppError::new("artifact_missing", error.to_string()))?;
        let directory = record.body["directory"]
            .as_str()
            .ok_or_else(|| AppError::new("artifact_missing", "artifact 记录缺少目录"))?;
        open::that(std::path::Path::new(directory).join("PAPER.md"))
            .map_err(|e| AppError::new("open_failed", e.to_string()))
    }

    #[tauri::command]
    fn quit_application(app: tauri::AppHandle, engine: tauri::State<'_, Arc<Engine>>) {
        engine.stop();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(6)).await;
            app.exit(0);
        });
    }

    #[tauri::command]
    fn open_export(
        engine: tauri::State<'_, Arc<Engine>>,
        project_id: String,
        reference: ObjectRef,
    ) -> AppResult<()> {
        let path = engine
            .store
            .export_directory(&project_id, &reference)
            .map_err(|e| AppError::new("missing_export", e.to_string()))?
            .join("index.html");
        open::that(path).map_err(|e| AppError::new("open_failed", e.to_string()))
    }

    fn show_main(app: &tauri::AppHandle) -> tauri::Result<()> {
        if let Some(window) = app.get_webview_window("main") {
            window.show()?;
            window.unminimize()?;
            window.set_focus()?;
        } else {
            tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::App("index.html".into()),
            )
            .title("HAOPaper · 科研工作台")
            .inner_size(1440.0, 900.0)
            .min_inner_size(960.0, 640.0)
            .center()
            .build()?;
        }
        Ok(())
    }

    pub fn run(root: std::path::PathBuf, credential_directory: std::path::PathBuf) -> Result<()> {
        use std::io::Write;
        std::fs::create_dir_all(&root)?;
        let identity_path = root.join("workspace.instance");
        match std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&identity_path)
        {
            Ok(mut file) => {
                file.write_all(new_id().as_bytes())?;
                file.sync_all()?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        let workspace_id = std::fs::read_to_string(identity_path)?;
        if workspace_id.len() != 36
            || !workspace_id
                .chars()
                .all(|c| c.is_ascii_hexdigit() || c == '-')
        {
            anyhow::bail!("工作区实例标识损坏");
        }
        let mut context = tauri::generate_context!();
        context.config_mut().identifier = format!("com.haopaper.desktop.{workspace_id}");
        let app = tauri::Builder::default()
            .plugin(tauri_plugin_single_instance::init(|app, _, _| {
                let _ = show_main(app);
            }))
            .plugin(tauri_plugin_dialog::init())
            .invoke_handler(tauri::generate_handler![
                dispatch,
                pick_papers,
                pick_markdown,
                pick_backup_path,
                open_artifact,
                open_artifact_page,
                read_artifact_bytes,
                open_browser_bundle,
                open_research_artifact,
                open_export,
                quit_application,
                crate::paper_hub::paper_hub_env,
                crate::paper_hub::paper_hub_search,
                crate::paper_hub::paper_hub_journal_metrics,
                crate::paper_hub::paper_hub_relations,
                crate::paper_hub::paper_hub_read_online,
                crate::paper_hub::paper_hub_read_resource,
                crate::paper_hub::paper_hub_download,
                crate::paper_hub::paper_hub_open_url,
                crate::paper_hub::open_workflow_export
            ])
            .setup(move |app| {
                // Single-instance forwarding runs before opening the exclusive database lock.
                let store = Arc::new(Store::open(&root)?);
                let credentials = Arc::new(CredentialStore::new(&credential_directory)?);
                store.recover()?;
                let background = Engine::new(store, credentials)?;
                background.set_runner_binary(app.path().resolve(
                    "binaries/haopaper-job-runner-linux-x64",
                    tauri::path::BaseDirectory::Resource,
                )?);
                background.set_reading_assets(
                    app.path()
                        .resolve("reading-assets", tauri::path::BaseDirectory::Resource)?,
                );
                let browser = haopaper_orchestrator::browser::BrowserBroker::new(
                    background.store.clone(),
                    std::env::current_exe()?,
                    app.path().resolve(
                        "binaries/haopaper-browser-host.exe",
                        tauri::path::BaseDirectory::Resource,
                    )?,
                );
                background.set_browser(browser.clone());
                if let Err(error) = browser.setup() {
                    tracing::warn!("浏览器组件等待配置：{error}");
                }
                tauri::async_runtime::spawn(async move {
                    if let Err(error) = browser.run().await {
                        tracing::error!("浏览器连接服务不可用：{error}");
                    }
                });
                app.manage(background.clone());
                let open = MenuItem::with_id(app, "open", "打开科研工作台", true, None::<&str>)?;
                let quit = MenuItem::with_id(app, "quit", "退出应用", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&open, &quit])?;
                let app_engine = background.clone();
                TrayIconBuilder::new()
                    .icon(tauri::image::Image::from_bytes(include_bytes!(
                        "../icons/icon.png"
                    ))?)
                    .tooltip("HAOPaper · 科研工作台")
                    .menu(&menu)
                    .show_menu_on_left_click(true)
                    .on_menu_event(move |app, event| match event.id().as_ref() {
                        "open" => {
                            let _ = show_main(app);
                        }
                        "quit" => {
                            app_engine.stop();
                            let app = app.clone();
                            tauri::async_runtime::spawn(async move {
                                tokio::time::sleep(std::time::Duration::from_secs(6)).await;
                                app.exit(0);
                            });
                        }
                        _ => {}
                    })
                    .build(app)?;
                let handle = app.handle().clone();
                let mut updates = background.updates.subscribe();
                tauri::async_runtime::spawn(async move {
                    loop {
                        match updates.recv().await {
                            Ok(payload) => {
                                let _ = handle.emit("research-update", payload);
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                                let _ = handle.emit(
                                    "research-update",
                                    serde_json::json!({"type":"state_changed"}),
                                );
                            }
                            Err(_) => break,
                        }
                    }
                });
                tauri::async_runtime::spawn(background.clone().run());
                Ok(())
            })
            .on_window_event(|window, event| {
                if matches!(event, tauri::WindowEvent::Focused(true)) {
                    if let Some(engine) = window.try_state::<Arc<Engine>>() {
                        engine.focus_browser();
                    }
                }
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    // Rust state outlives the WebView. UI selection/drafts are persisted locally.
                    let _ = window.destroy();
                }
            })
            .build(context)?;
        app.run(move |app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                if let Some(engine) = app.try_state::<Arc<Engine>>() {
                    if !engine.is_stopping() {
                        api.prevent_exit();
                    }
                }
            }
        });
        Ok(())
    }
}
