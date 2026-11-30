use crate::api;
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local};
use serde_json::{Value, json};
use wasm_bindgen::{JsCast, closure::Closure};

pub const PAGES: [(&str, &str, &str); 11] = [
    // V1 轻研核心 4 页
    ("overview", "研究总览", "grid"),
    ("papers", "文献与 PDF", "book"),
    ("ideas", "选题思路", "idea"),
    ("reports", "成果资料", "folder"),
    // 进阶科研流水线（专业模式展开）
    ("theory", "理论工作台", "theory"),
    ("simulation", "仿真中心", "chart"),
    ("branches", "研究分支", "tree"),
    ("policies", "策略归档", "policy"),
    // 工作区管理
    ("projects", "项目管理", "folder"),
    ("backups", "备份与历史", "clock"),
    ("settings", "设置", "settings"),
];

pub fn is_pro_only_page(page: &str) -> bool {
    matches!(
        page,
        "theory" | "simulation" | "branches" | "policies" | "backups"
    )
}

/// 六小节谱线：页脚走带与总览谱条共用同一定义，避免两处各自数到第几小节
const STAFF_STAGES: [Stage; 6] = [
    Stage::ProjectIntake,
    Stage::PaperIngestion,
    Stage::IdeaGeneration,
    Stage::TheoryFormulation,
    Stage::SimulationExecution,
    Stage::ResearchPackage,
];

#[derive(Clone, Default)]
pub struct PaperMetaState {
    pub project_id: String,
    pub loaded: bool,
    pub generation: u64,
    pub items: Vec<PaperMeta>,
}

#[derive(Clone, Copy)]
pub struct Ui {
    pub workspace: RwSignal<Option<WorkspaceSnapshot>>,
    pub project: RwSignal<Option<ProjectSnapshot>>,
    pub selected: RwSignal<String>,
    pub page: RwSignal<String>,
    pub history: RwSignal<Vec<String>>,
    pub error: RwSignal<String>,
    pub notice: RwSignal<String>,
    pub loading: RwSignal<bool>,
    pub modal: RwSignal<String>,
    pub detail: RwSignal<Option<Record>>,
    pub stream: RwSignal<String>,
    pub settings: RwSignal<Settings>,
    pub command_query: RwSignal<String>,
    pub nav_open: RwSignal<bool>,
    pub side_collapsed: RwSignal<bool>,
    pub chat_collapsed: RwSignal<bool>,
    pub pro_mode: RwSignal<bool>,
    pub auto_sync_models: RwSignal<bool>,
    pub paper_meta: RwSignal<PaperMetaState>,
    pub reader: RwSignal<Option<crate::reader::ReaderRequest>>,
    pub online_reader: RwSignal<Option<crate::paper_hub::OnlineReaderState>>,
    pub chat_prefill: RwSignal<Option<String>>,
    pub papers_tab: RwSignal<String>,
    pub hub_query: RwSignal<Option<String>>,
}

impl Ui {
    pub fn open_record(self, record: Record) {
        let project_id = record.project_id.clone();
        let reference = ObjectRef {
            id: record.id.clone(),
            revision: record.revision,
        };
        self.detail.set(Some(record));
        spawn_local(async move {
            match api::rpc::<Record>(Command::Record {
                project_id,
                reference: reference.clone(),
            })
            .await
            {
                Ok(record) => {
                    if self
                        .detail
                        .get_untracked()
                        .is_some_and(|r| r.id == reference.id && r.revision == reference.revision)
                    {
                        self.detail.set(Some(record));
                    }
                }
                Err(e) => self.error.set(e),
            }
        });
    }
    pub fn refresh(self) {
        spawn_local(async move {
            match api::rpc::<WorkspaceSnapshot>(Command::Workspace).await {
                Ok(workspace) => {
                    if self.selected.get_untracked().is_empty() {
                        if let Some(project) = workspace.projects.iter().find(|p| !p.archived) {
                            self.selected.set(project.id.clone());
                        }
                    }
                    self.workspace.set(Some(workspace));
                }
                Err(error) => self.error.set(error),
            }
            let id = self.selected.get_untracked();
            if !id.is_empty() {
                match api::rpc(Command::Project {
                    project_id: id.clone(),
                })
                .await
                {
                    Ok(project) => {
                        if self.selected.get_untracked() == id {
                            self.project.set(Some(project));
                        }
                    }
                    Err(error) => self.error.set(error),
                }
            }
            self.loading.set(false);
        });
    }
    pub fn select(self, id: String) {
        self.project.set(None);
        self.paper_meta.update(|m| {
            m.project_id = id.clone();
            m.loaded = false;
            m.generation += 1;
            m.items.clear();
        });
        self.selected.set(id.clone());
        self.stream.set(String::new());
        api::local_set("haopaper-project", &id);
        self.refresh();
    }
    pub fn reload_paper_meta(self, project_id: String) {
        if project_id.is_empty() {
            return;
        }
        let mut generation = 0_u64;
        self.paper_meta.update(|m| {
            m.generation += 1;
            generation = m.generation;
            if m.project_id != project_id {
                m.project_id = project_id.clone();
                m.loaded = false;
                m.items.clear();
            }
        });
        spawn_local(async move {
            match api::rpc::<Vec<PaperMeta>>(Command::PaperMetaList {
                project_id: project_id.clone(),
            })
            .await
            {
                Ok(list) => {
                    self.paper_meta.update(|m| {
                        if m.project_id == project_id
                            && m.generation == generation
                            && self.selected.get_untracked() == project_id
                        {
                            m.items = list;
                            m.loaded = true;
                        }
                    });
                }
                Err(e) => {
                    if self.selected.get_untracked() == project_id {
                        self.error.set(e);
                    }
                }
            }
        });
    }
    pub fn navigate(self, page: &str) {
        if !self.pro_mode.get_untracked() && is_pro_only_page(page) {
            self.set_pro_mode(true);
        }
        let current = self.page.get_untracked();
        if current != page && !current.is_empty() {
            self.history.update(|stack| {
                if stack.last().map(String::as_str) != Some(current.as_str()) {
                    stack.push(current);
                    if stack.len() > 24 {
                        stack.remove(0);
                    }
                }
            });
        }
        self.page.set(page.into());
        self.nav_open.set(false);
        api::local_set("haopaper-page", page);
    }
    pub fn set_pro_mode(self, enabled: bool) {
        self.pro_mode.set(enabled);
        api::local_set("haopaper-pro-mode", if enabled { "1" } else { "0" });
        if !enabled {
            self.history
                .update(|stack| stack.retain(|p| !is_pro_only_page(p)));
            if is_pro_only_page(&self.page.get_untracked()) {
                self.page.set("overview".into());
                api::local_set("haopaper-page", "overview");
            }
        }
    }
    pub fn go_back(self) {
        let prev = self.history.try_update(|stack| stack.pop()).flatten();
        if let Some(target) = prev {
            self.page.set(target.clone());
            self.nav_open.set(false);
            api::local_set("haopaper-page", &target);
        }
    }
    pub fn toggle_sidebar(self) {
        let next = !self.side_collapsed.get_untracked();
        self.side_collapsed.set(next);
        api::local_set("haopaper-side-collapsed", if next { "1" } else { "0" });
    }
    pub fn toggle_chat(self) {
        let next = !self.chat_collapsed.get_untracked();
        self.chat_collapsed.set(next);
        api::local_set("haopaper-chat-collapsed", if next { "1" } else { "0" });
    }
    pub fn ask_assistant(self, prompt: String) {
        if self.selected.get_untracked().is_empty() {
            self.error.set("请先创建或打开一个科研项目再向研究助手提问".into());
            return;
        }
        if self.chat_collapsed.get_untracked() {
            self.chat_collapsed.set(false);
            api::local_set("haopaper-chat-collapsed", "0");
        }
        self.chat_prefill.set(Some(prompt));
        self.notice
            .set("已将问题填入右侧研究助手，可按需修改后按 Enter 发送".into());
    }
    pub fn control(self, action: RunControl) {
        let project_id = self.selected.get_untracked();
        if project_id.is_empty() {
            return;
        }
        spawn_local(async move {
            match api::rpc::<CommandReceipt>(Command::ControlRun { project_id, action }).await {
                Ok(receipt) => {
                    self.notice.set(receipt.message);
                    self.refresh();
                }
                Err(error) => self.error.set(error),
            }
        });
    }
    pub fn import(self, directory: bool) {
        let project_id = self.selected.get_untracked();
        if project_id.is_empty() {
            return;
        }
        spawn_local(async move {
            let result = async {
                let paths: Vec<String> =
                    api::invoke("pick_papers", &json!({"directory":directory})).await?;
                if paths.is_empty() {
                    return Ok::<_, String>(None);
                }
                let artifacts: Vec<Artifact> =
                    api::rpc(Command::ImportPapers { project_id, paths }).await?;
                Ok(Some(artifacts.len()))
            }
            .await;
            match result {
                Ok(Some(count)) => {
                    self.notice
                        .set(format!("已导入 {count} 篇论文，原始文件已保存"));
                    self.refresh();
                }
                Ok(None) => {}
                Err(error) => self.error.set(error),
            }
        });
    }
    pub fn import_markdown(self, directory: bool, source_pdf_id: Option<String>) {
        let project_id = self.selected.get_untracked();
        if project_id.is_empty() {
            return;
        }
        spawn_local(async move {
            let result = async {
                let paths: Vec<String> =
                    api::invoke("pick_markdown", &json!({"directory":directory})).await?;
                if paths.is_empty() {
                    return Ok::<_, String>(None);
                }
                let reply: Value = api::rpc(Command::ImportMarkdown {
                    project_id,
                    paths,
                    source_pdf_id,
                })
                .await?;
                Ok(Some(reply))
            }
            .await;
            match result {
                Ok(Some(reply)) => {
                    let count = reply["count"].as_u64().unwrap_or(0);
                    let linked = reply["linked_pdfs"].as_u64().unwrap_or(0);
                    let auto_dir = reply["auto_directions_task_id"].as_str().is_some();
                    let msg = match (linked > 0, auto_dir) {
                        (true, true) => format!(
                            "已导入 {count} 篇 Markdown 全文（{linked} 篇已自动关联 PDF），正在后台生成多方向选题与创新性/难度评估，可切到「选题思路」查看"
                        ),
                        (false, true) => format!(
                            "已导入 {count} 篇 Markdown 全文，正在后台生成多方向选题与创新性/难度评估，可切到「选题思路」查看"
                        ),
                        (true, false) => format!(
                            "已导入 {count} 篇 Markdown 全文（其中 {linked} 篇已自动关联同目录 PDF），研究助手现可直接读取公式与表格"
                        ),
                        (false, false) => {
                            format!("已导入 {count} 篇 Markdown 全文，研究助手现可直接读取公式与表格")
                        }
                    };
                    self.notice.set(msg);
                    self.refresh();
                }
                Ok(None) => {}
                Err(error) => self.error.set(error),
            }
        });
    }
    pub fn propose_directions(self, focus: Option<String>, count: Option<u32>, jump: bool) {
        let project_id = self.selected.get_untracked();
        if project_id.is_empty() {
            return;
        }
        spawn_local(async move {
            match api::rpc::<CommandReceipt>(Command::ProposeDirections {
                project_id,
                document_ids: vec![],
                focus,
                count,
            })
            .await
            {
                Ok(receipt) => {
                    self.notice.set(format!(
                        "{}：完成后将在「选题思路」展示多个研究方向及创新性/难度评分",
                        receipt.message
                    ));
                    self.refresh();
                    if jump {
                        self.navigate("ideas");
                    }
                }
                Err(error) => self.error.set(error),
            }
        });
    }
}

#[component]
pub fn Icon(#[prop(into)] name: String) -> impl IntoView {
    let path = match name.as_str() {
        "grid" => "M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z",
        "book" => "M3 4h7l2 2 2-2h7v16h-7l-2 2-2-2H3z M12 6v16",
        "idea" => "M9 18h6 M9 21h6 M8 14a7 7 0 1 1 8 0l-1 3H9z",
        "theory" => "M19 4H7l7 8-7 8h12 M5 4H3 M5 20H3",
        "chart" => "M4 3v17h17 M7 15l4-5 4 2 5-7",
        "folder" => "M3 6h7l2 3h9v11H3z M3 6V4h7l2 2h7v3",
        "settings" => {
            "M9 3h6l1 3 3 1-1 3 2 2-2 2 1 3-3 1-1 3H9l-1-3-3-1 1-3-2-2 2-2-1-3 3-1z M9 12a3 3 0 1 0 6 0 3 3 0 1 0-6 0"
        }
        "clock" => "M12 3a9 9 0 1 0 0 18 9 9 0 1 0 0-18 M12 7v5l3 2",
        "plus" => "M12 4v16 M4 12h16",
        "arrow" => "M5 12h14 M13 6l6 6-6 6",
        "moon" => "M20 14A8 8 0 0 1 10 4a9 9 0 1 0 10 10",
        "sun" => {
            "M12 3v2 M12 19v2 M3 12h2 M19 12h2 M5.6 5.6l1.4 1.4 M17 17l1.4 1.4 M18.4 5.6L17 7 M7 17l-1.4 1.4 M12 8a4 4 0 1 0 0 8 4 4 0 1 0 0-8"
        }
        "search" => "M10 3a7 7 0 1 0 0 14 7 7 0 1 0 0-14 M15 15l6 6",
        "menu" => "M4 7h16 M4 12h16 M4 17h16",
        "send" => "M4 10l16-7-7 17-2-8z M11 12l9-9",
        "pause" => "M8 5v14 M16 5v14",
        "close" => "M6 6l12 12 M6 18L18 6",
        "file" => "M5 3h9l5 5v13H5z M14 3v6h5 M8 13h8 M8 17h5",
        "tree" => {
            "M6 4v16 M6 8h6a3 3 0 0 1 3 3v1 M6 16h6a3 3 0 0 0 3-3v-1 M15 5a3 3 0 1 0 0 6 3 3 0 1 0 0-6 M6 3a2 2 0 1 0 0 4 2 2 0 1 0 0-4 M6 17a2 2 0 1 0 0 4 2 2 0 1 0 0-4"
        }
        "download" => "M12 3v12 M7 10l5 5 5-5 M4 16v5h16v-5",
        "back" => "M15 6l-6 6 6 6",
        "policy" => "M12 3l7 3v5c0 4.5-3 8.2-7 10-4-1.8-7-5.5-7-10V6z M9.5 12l2 2 3.5-4",
        _ => "M12 3a9 9 0 1 0 0 18 9 9 0 1 0 0-18 M12 11v6 M12 7v1",
    };
    view! {<svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><path d=path/></svg>}
}

#[component]
fn PaneToggleIcon(right: bool) -> impl IntoView {
    let rect_x = if right { "9.5" } else { "2.5" };
    let divider_x = if right { "9.25" } else { "6.75" };
    view! {
        <svg class="icon pane-icon" viewBox="0 0 16 16" aria-hidden="true">
            <rect class="pane-fill" x=rect_x y="3.5" width="4" height="9" rx="1"/>
            <rect x="1.75" y="2.75" width="12.5" height="10.5" rx="2.25"/>
            <path d=format!("M{divider_x} 2.75v10.5")/>
        </svg>
    }
}

#[component]
pub fn App() -> impl IntoView {
    let pro_mode_init = api::local_get("haopaper-pro-mode").as_deref() == Some("1");
    let initial_page = api::local_get("haopaper-page")
        .filter(|p| PAGES.iter().any(|v| v.0 == p) && (pro_mode_init || !is_pro_only_page(p)))
        .unwrap_or_else(|| "overview".into());
    let ui = Ui {
        workspace: RwSignal::new(None),
        project: RwSignal::new(None),
        selected: RwSignal::new(api::local_get("haopaper-project").unwrap_or_default()),
        page: RwSignal::new(initial_page),
        history: RwSignal::new(Vec::new()),
        error: RwSignal::new(String::new()),
        notice: RwSignal::new(String::new()),
        loading: RwSignal::new(true),
        modal: RwSignal::new(String::new()),
        detail: RwSignal::new(None),
        stream: RwSignal::new(String::new()),
        settings: RwSignal::new(Settings::default()),
        command_query: RwSignal::new(String::new()),
        nav_open: RwSignal::new(false),
        side_collapsed: RwSignal::new(
            api::local_get("haopaper-side-collapsed").as_deref() == Some("1"),
        ),
        chat_collapsed: RwSignal::new(
            api::local_get("haopaper-chat-collapsed").as_deref() == Some("1"),
        ),
        pro_mode: RwSignal::new(pro_mode_init),
        auto_sync_models: RwSignal::new(
            api::local_get("haopaper-auto-sync").as_deref() != Some("0"),
        ),
        paper_meta: RwSignal::new(PaperMetaState::default()),
        reader: RwSignal::new(None),
        online_reader: RwSignal::new(None),
        chat_prefill: RwSignal::new(None),
        papers_tab: RwSignal::new("local".into()),
        hub_query: RwSignal::new(None),
    };
    provide_context(ui);
    ui.refresh();
    let has_project = Memo::new(move |_| ui.project.get().is_some());
    let dialog_open = Memo::new(move |_| !ui.modal.get().is_empty() || ui.detail.get().is_some());
    let reader_open =
        Memo::new(move |_| ui.reader.get().is_some() || ui.online_reader.get().is_some());
    let overlay_open = Memo::new(move |_| dialog_open.get() || reader_open.get());
    let dialog_prev_focus = StoredValue::new_local(None::<web_sys::HtmlElement>);
    let reader_prev_focus = StoredValue::new_local(None::<web_sys::HtmlElement>);
    let was_dialog = StoredValue::new_local(false);
    let was_reader = StoredValue::new_local(false);
    spawn_local(async move {
        if let Ok(settings) = api::rpc::<Settings>(Command::ReadSettings).await {
            ui.settings.set(settings);
        }
    });
    let dark = Memo::new(move |_| {
        let theme = ui.settings.get().theme;
        theme == "dark"
            || theme == "system"
                && web_sys::window()
                    .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
                    .is_some_and(|m| m.matches())
    });
    Effect::new(move |_| {
        if let Some(document) = web_sys::window().and_then(|w| w.document()) {
            if let Some(root) = document.document_element() {
                let _ = root.set_attribute("data-theme", if dark.get() { "dark" } else { "light" });
                let _ = root.set_attribute("data-page", &ui.page.get());
                let _ = root.set_attribute("data-pro", if ui.pro_mode.get() { "1" } else { "0" });
            }
        }
    });
    Effect::new(move |_| {
        let d_open = dialog_open.get();
        let r_open = reader_open.get();
        let prev_d = was_dialog.get_value();
        let prev_r = was_reader.get_value();
        was_dialog.set_value(d_open);
        was_reader.set_value(r_open);
        if let Some(document) = web_sys::window().and_then(|w| w.document()) {
            let capture_active = || {
                document
                    .active_element()
                    .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
            };
            if d_open && !prev_d {
                dialog_prev_focus.set_value(capture_active());
            }
            if r_open && !prev_r {
                reader_prev_focus.set_value(capture_active());
            }
            if !r_open && prev_r {
                if let Some(el) = reader_prev_focus.get_value() {
                    if el.is_connected() {
                        let _ = el.focus();
                    }
                }
                reader_prev_focus.set_value(None);
            } else if !d_open && prev_d && !r_open {
                if let Some(el) = dialog_prev_focus.get_value() {
                    if el.is_connected() {
                        let _ = el.focus();
                    }
                }
                dialog_prev_focus.set_value(None);
            }
            if let Some(body) = document.body() {
                let style = body.style();
                if d_open || r_open {
                    let _ = style.set_property("overflow", "hidden");
                } else {
                    let _ = style.remove_property("overflow");
                }
            }
        }
    });
    let tauri_cb = StoredValue::new_local(None::<Closure<dyn Fn(wasm_bindgen::JsValue)>>);
    let tauri_unlisten = StoredValue::new_local(None::<js_sys::Function>);
    // 独立于 Leptos arena 的存活标志，避免卸载后迟到的异步回调访问已释放的 StoredValue
    let mounted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let mounted_sub = mounted.clone();
    let mounted_cleanup = mounted.clone();
    let callback = Closure::<dyn Fn(wasm_bindgen::JsValue)>::new(move |value| {
        if let Ok(value) = serde_wasm_bindgen::from_value::<Value>(value) {
            if value["type"] == "model_delta" {
                if value["project_id"].as_str() == Some(&ui.selected.get_untracked())
                    && value["task_kind"] == "chat"
                {
                    if let Some(text) = value["text"].as_str() {
                        ui.stream.update(|s| s.push_str(text));
                    }
                }
            } else if value["type"] == "task_finished" {
                if value["project_id"].as_str() == Some(&ui.selected.get_untracked())
                    && value["task_kind"] == "chat"
                {
                    ui.stream.set(String::new());
                }
                ui.refresh();
            } else if value["type"] == "state_changed" {
                ui.refresh();
            } else if let Some(message) = value["message"].as_str() {
                ui.error.set(message.into());
            }
        }
    });
    let cb_fn: js_sys::Function = callback
        .as_ref()
        .unchecked_ref::<js_sys::Function>()
        .clone();
    tauri_cb.set_value(Some(callback));
    spawn_local(async move {
        match api::subscribe(&cb_fn).await {
            Ok(unlisten) => {
                if let Ok(un_fn) = unlisten.dyn_into::<js_sys::Function>() {
                    if mounted_sub.load(std::sync::atomic::Ordering::Relaxed) {
                        tauri_unlisten.set_value(Some(un_fn));
                    } else {
                        let _ = un_fn.call0(&wasm_bindgen::JsValue::NULL);
                    }
                }
            }
            Err(_) => {
                if mounted_sub.load(std::sync::atomic::Ordering::Relaxed) {
                    tauri_cb.set_value(None);
                }
            }
        }
    });
    let keyboard =
        Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(move |event: web_sys::KeyboardEvent| {
            if event.is_composing() || event.default_prevented() {
                return;
            }
            let accel = event.ctrl_key() || event.meta_key();
            if accel && event.key().eq_ignore_ascii_case("k") {
                event.prevent_default();
                ui.command_query.set(String::new());
                ui.modal.set("commands".into());
            } else if accel && event.key() == "," {
                event.prevent_default();
                ui.navigate("settings");
            } else if accel
                && event.shift_key()
                && !event.repeat()
                && event.key().eq_ignore_ascii_case("s")
            {
                event.prevent_default();
                ui.toggle_sidebar();
            } else if accel
                && event.shift_key()
                && !event.repeat()
                && event.key().eq_ignore_ascii_case("a")
            {
                event.prevent_default();
                ui.toggle_chat();
            } else if event.key() == "Escape" {
                // 仅关闭最上层浮层，避免一次按键清空多层状态
                if ui.online_reader.get_untracked().is_some() {
                    ui.online_reader.set(None);
                } else if ui.reader.get_untracked().is_some() {
                    ui.reader.set(None);
                } else if ui.detail.get_untracked().is_some() {
                    ui.detail.set(None);
                } else if !ui.modal.get_untracked().is_empty() {
                    ui.modal.set(String::new());
                } else if ui.nav_open.get_untracked() {
                    ui.nav_open.set(false);
                }
            }
        });
    let key_attached = web_sys::window()
        .and_then(|window| {
            window
                .add_event_listener_with_callback("keydown", keyboard.as_ref().unchecked_ref())
                .ok()
        })
        .is_some();
    let key_cb = StoredValue::new_local(if key_attached { Some(keyboard) } else { None });
    on_cleanup(move || {
        mounted_cleanup.store(false, std::sync::atomic::Ordering::Relaxed);
        if let Some(un_fn) = tauri_unlisten.get_value() {
            let _ = un_fn.call0(&wasm_bindgen::JsValue::NULL);
        }
        tauri_unlisten.set_value(None);
        tauri_cb.set_value(None);
        key_cb.update_value(|slot| {
            if let Some(cb) = slot.take() {
                if let Some(window) = web_sys::window() {
                    let _ = window.remove_event_listener_with_callback(
                        "keydown",
                        cb.as_ref().unchecked_ref(),
                    );
                }
            }
        });
    });
    view! {
        <div class="app" prop:inert=move||overlay_open.get() class:side-collapsed=move||ui.side_collapsed.get() class:chat-collapsed=move||ui.chat_collapsed.get()>
            <a class="skip-link" href="#workspace-main">"跳转到研究内容"</a>
            <header class="topbar">
                <button class="icon-button mobile-menu" aria-label="打开导航" aria-controls="primary-navigation" aria-expanded=move||if ui.nav_open.get(){"true"}else{"false"} on:click=move |_|ui.nav_open.update(|open|*open=!*open)><Icon name="menu"/></button>
                <div class="brand"><span class="mark"><Icon name="book"/></span>"HAOPaper"</div>
                <button class="icon-button pane-toggle desktop-only" class:active=move||!ui.side_collapsed.get() aria-label="折叠或展开左侧导航" title="折叠/展开侧栏 (Ctrl+Shift+S)" aria-pressed=move||if !ui.side_collapsed.get(){"true"}else{"false"} on:click=move |_|ui.toggle_sidebar()><PaneToggleIcon right=false/></button>
                <Show when=move||!ui.history.get().is_empty()><button class="icon-button nav-back" aria-label="返回上一页" title="返回上一页" on:click=move |_|ui.go_back()><Icon name="back"/></button></Show>
                <div class="crumb">
                    <span>"/"</span>
                    <button class="crumb-button" title="切换或新建项目" on:click=move |_|ui.navigate("projects")>
                        <span>{move||ui.project.get().map(|p|p.project.title).unwrap_or_else(||"选择或新建项目".into())}</span>
                    </button>
                </div>
                <div class="top-actions">
                    <button class="search-button" on:click=move |_|{ui.command_query.set(String::new());ui.modal.set("commands".into());}><Icon name="search"/><span>"搜索或跳转"</span><kbd>"Ctrl K"</kbd></button>
                    <button class="icon-button pane-toggle desktop-only" class:active=move||!ui.chat_collapsed.get() aria-label="折叠或展开研究助手" title="折叠/展开研究助手 (Ctrl+Shift+A)" aria-pressed=move||if !ui.chat_collapsed.get(){"true"}else{"false"} on:click=move |_|ui.toggle_chat()><PaneToggleIcon right=true/></button>
                    <button class="icon-button" aria-label="切换明暗主题" title="切换明暗主题" on:click=move |_|{
                        let mut settings=ui.settings.get_untracked();settings.theme=if settings.theme=="dark"{"light"}else{"dark"}.into();
                        spawn_local(async move{match api::rpc(Command::SaveSettings{settings}).await{Ok(settings)=>ui.settings.set(settings),Err(e)=>ui.error.set(e)}});
                    }><Show when=move||dark.get() fallback=||view!{<Icon name="moon"/>}><Icon name="sun"/></Show></button>
                </div>
            </header>
            <div class="shell" class:nav-open=move||ui.nav_open.get()><Show when=move||ui.nav_open.get()><button class="nav-scrim" aria-label="关闭导航" on:click=move |_|ui.nav_open.set(false)></button></Show><aside class="sidebar" prop:inert=move||ui.side_collapsed.get() && !ui.nav_open.get()>
                <button class="workspace-switch" on:click=move |_|ui.navigate("projects")><span class="workspace-initial">"H"</span><span><strong>{move||ui.project.get().map(|p|p.project.title).unwrap_or_else(||"我的研究空间".into())}</strong><small>{move||format!("{} 个科研项目 · 点击切换",ui.workspace.get().map(|w|w.projects.len()).unwrap_or(0))}</small></span></button>
                <nav id="primary-navigation" class="side-scroll" aria-label="研究工作区">
                    <div class="nav-group"><div class="nav-label">"核心工作区"</div><div class="nav-list">{PAGES[..4].iter().map(|(id,label,icon)|{
                        let id=*id;view!{<button class="nav-item" aria-current=move||if ui.page.get()==id {Some("page")}else{None} on:click=move |_|ui.navigate(id)><Icon name=*icon/><span class="nav-text">{*label}</span></button>}
                    }).collect_view()}</div></div>
                    <Show when=move||ui.pro_mode.get()>
                        <div class="nav-group"><div class="nav-label">"进阶科研流水线"</div><div class="nav-list">{PAGES[4..8].iter().map(|(id,label,icon)|{
                            let id=*id;view!{<button class="nav-item pro-nav-item" aria-current=move||if ui.page.get()==id {Some("page")}else{None} on:click=move |_|ui.navigate(id)><Icon name=*icon/><span class="nav-text">{*label}</span></button>}
                        }).collect_view()}</div></div>
                    </Show>
                </nav>
                <div class="sidebar-bottom">
                    <div class="nav-list">
                        <Show when=move||ui.pro_mode.get()>
                            <button class="nav-item pro-nav-item" aria-current=move||if ui.page.get()=="projects" {Some("page")}else{None} on:click=move |_|ui.navigate("projects")><Icon name="folder"/><span class="nav-text">"项目管理"</span><span class="nav-count">{move||ui.workspace.get().map(|w|w.projects.len()).unwrap_or(0)}</span></button>
                            <button class="nav-item pro-nav-item" aria-current=move||if ui.page.get()=="backups" {Some("page")}else{None} on:click=move |_|ui.navigate("backups")><Icon name="clock"/><span class="nav-text">"备份与历史"</span></button>
                        </Show>
                        <button class="nav-item" aria-current=move||if ui.page.get()=="settings" {Some("page")}else{None} on:click=move |_|ui.navigate("settings")><Icon name="settings"/><span class="nav-text">"设置"</span><span class="nav-count">"Ctrl ,"</span></button>
                    </div>
                    <Show when=move||ui.pro_mode.get()>
                        <div class="connection-note"><span class="dot" class:active=move||ui.project.get().is_some_and(|p|matches!(p.run.status,RunStatus::Running|RunStatus::Queued))></span><span>{move||ui.project.get().map(|p|format!("本地 · {}",p.run.status.label())).unwrap_or_else(||"本地自动保存".into())}</span></div>
                    </Show>
                </div>
                <div class="pane-edge side-edge" data-edge="side" role="separator" aria-orientation="vertical" aria-label="调整左侧导航宽度" tabindex="0" title="拖动或使用方向键调整侧栏宽度，双击/Home 重置"></div>
            </aside>
            <div class="main-layout"><main class="workspace-main" id="workspace-main" tabindex="-1">
                <div class="page-heading"><div class="page-heading-inner">
                    <div class="heading-title">
                        <h1>{move||PAGES.iter().find(|p|p.0==ui.page.get()).map(|p|p.1).unwrap_or("研究总览")}</h1>
                        <p class="subtitle">{move||ui.project.get().map(|p|p.project.title).unwrap_or_else(||"轻量、专注的本地科研工作台".into())}</p>
                        <Show when=move||ui.pro_mode.get() && ui.project.get().is_some()>
                            <span class="heading-cue"><span class="dot" class:active=move||ui.project.get().is_some_and(|p|matches!(p.run.status,RunStatus::Running|RunStatus::Queued))></span>{move||ui.project.get().map(|p|format!("{} · 第 {} 次修订",p.run.stage.label(),p.project.revision)).unwrap_or_default()}</span>
                        </Show>
                    </div>
                    <Show when=move||ui.pro_mode.get() && ui.project.get().is_some() && !matches!(ui.page.get().as_str(),"settings"|"projects"|"backups")><RunButtons/></Show>
                </div></div>
                <Show when=move||!ui.error.get().is_empty()><div class="alert error" role="alert"><Icon name="info"/><span>{move||ui.error.get()}</span><button class="text-link" on:click=move |_|ui.error.set(String::new())>"关闭"</button></div></Show>
                <Show when=move||!ui.notice.get().is_empty()><div class="alert" role="status" aria-live="polite"><span>{move||ui.notice.get()}</span><button class="text-link" on:click=move |_|ui.notice.set(String::new())>"关闭"</button></div></Show>
                <Show when=move||ui.loading.get()><p class="empty-note" role="status">"正在读取本地工作区…"</p></Show>
                <div class="page-stage">{move||match ui.page.get().as_str(){
                    "settings"=>view!{<crate::settings::SettingsPage/>}.into_any(),
                    "projects"=>view!{<Projects/>}.into_any(),
                    "backups"=>view!{<crate::backups::BackupsView/>}.into_any(),
                    _ if !has_project.get()=>{
                        if ui.page.get()=="overview"{view!{<Welcome/>}.into_any()}
                        else{view!{<NoProject page=ui.page.get()/>}.into_any()}
                    },
                    "overview"=>view!{<Overview/>}.into_any(),
                    "papers"=>view!{<Papers/>}.into_any(),
                    "ideas"=>view!{<IdeasPage/>}.into_any(),
                    "theory"=>view!{<RecordsView kinds=vec![("theory_package","理论包"),("proof_obligation","待证明事项"),("experiment_claim_map","主张与实验"),("research_context","研究理解")]/>}.into_any(),
                    "simulation"=>view!{<Simulation/>}.into_any(),
                    "reports"=>view!{<Reports/>}.into_any(),
                    "branches"=>view!{<Branches/>}.into_any(),
                    "policies"=>view!{<Policies/>}.into_any(),
                    _=>view!{<Overview/>}.into_any(),
                }}</div>
            </main><Chat/></div></div>
            <footer class="footer"><div class="footer-left"><span class="dot" class:active=move||ui.project.get().is_some_and(|p|matches!(p.run.status,RunStatus::Running|RunStatus::Queued))></span><span>{move||ui.project.get().map(|p|if ui.pro_mode.get(){format!("{} · {}",p.run.stage.label(),p.run.status.label())}else{format!("{} · 就绪",p.project.title)}).unwrap_or_else(||"本地资料已就绪".into())}</span></div><Show when=move||ui.pro_mode.get()><FooterStaff/></Show><button class="footer-mode-btn" title="一键切换简洁版与专业模式（高级功能始终保留）" on:click=move |_|{let next=!ui.pro_mode.get_untracked();ui.set_pro_mode(next);ui.notice.set(if next{"已开启专业模式，完整科研流水线与高级设置已展开".into()}else{"已切回简洁版，高级功能随时可在设置或页脚恢复".into()});}>{move||if ui.pro_mode.get(){"专业模式 · 切回简洁版"}else{"简洁版 · 开启专业模式"}}</button></footer>
        </div>
        <Show when=move||!ui.modal.get().is_empty()||ui.detail.get().is_some()><div class="modal-backdrop" prop:inert=move||reader_open.get() on:click=move |_|{ui.modal.set(String::new());ui.detail.set(None);}>
            <section class="app-dialog" role="dialog" aria-modal="true" aria-label="工作区对话框" on:click=|e|e.stop_propagation()>
                <div class="dialog-header"><h2>{move||if ui.detail.get().is_some(){"研究资料"}else if ui.modal.get()=="create"{"新建科研项目"}else if ui.modal.get()=="revise"{"修订研究条件"}else if ui.modal.get()=="recheck"{"重审研究阶段"}else if ui.modal.get()=="tags"{"管理标签"}else{"搜索或跳转"}}</h2><button class="icon-button" aria-label="关闭对话框" on:click=move |_|{ui.modal.set(String::new());ui.detail.set(None);} autofocus><Icon name="close"/></button></div>
                <div class="dialog-content">{move||if let Some(record)=ui.detail.get(){view!{<RecordTools record=record.clone()/><h3>{record.title.clone()}</h3><p class="small muted">{format!("{} · 修订 {} · {:?}",record.id,record.research_revision,record.evidence_kind)}</p><crate::evidence::EvidenceDetail record=record/>}.into_any()}
                else{match ui.modal.get().as_str(){"create"=>view!{<CreateProject/>}.into_any(),"revise"=>view!{<ReviseProject/>}.into_any(),"recheck"=>view!{<RecheckStage/>}.into_any(),"tags"=>view!{<TagManager project_id=ui.selected.get_untracked()/>}.into_any(),_=>view!{<Commands/>}.into_any()}}}</div>
            </section></div></Show>
        <Show when=move||ui.reader.get().is_some()>
            {move||ui.reader.get().map(|r|view!{<crate::reader::PdfReader project_id=r.project_id artifact_id=r.artifact_id initial_page=r.page/>})}
        </Show>
        <crate::paper_hub::OnlineReaderModal/>
    }
}

#[component]
fn RecordTools(record: Record) -> impl IntoView {
    let ui = expect_context::<Ui>();
    let is_paper = record.kind == "prior_work";
    let reference = StoredValue::new(ObjectRef {
        id: record.id,
        revision: record.revision,
    });
    let project = StoredValue::new(record.project_id);
    view! {<Show when=move||is_paper><div class="button-row mb-16"><button class="button" on:click=move |_|spawn_local(async move{
        match api::rpc::<CommandReceipt>(Command::AcquirePaper{project_id:project.get_value(),reference:reference.get_value()}).await{
            Ok(receipt)=>{ui.notice.set(receipt.message);ui.refresh();},Err(error)=>ui.error.set(error),
        }
    })>"获取原文 PDF"</button></div></Show>}
}

#[component]
fn RunButtons() -> impl IntoView {
    let ui = expect_context::<Ui>();
    view! {<div class="button-row">{move||{
        let status=ui.project.get().map(|p|p.run.status).unwrap_or(RunStatus::Paused);
        if matches!(status,RunStatus::Running|RunStatus::Queued){view!{<button class="button" on:click=move |_|ui.control(RunControl::Pause)><Icon name="pause"/>"暂停研究"</button>}.into_any()}
        else if !matches!(status,RunStatus::Closed|RunStatus::Cancelled|RunStatus::CancelRequested){view!{<button class="button primary" on:click=move |_|ui.control(RunControl::Resume)><Icon name="arrow"/>"继续研究"</button>}.into_any()}
        else{view!{<span class="tag neutral">{status.label()}</span>}.into_any()}
    }}<button class="button" on:click=move |_|ui.navigate("reports")><Icon name="download"/>"成果资料"</button><button class="button danger" disabled=move||ui.project.get().is_none_or(|p|!p.run.status.can_control(RunControl::Cancel)) on:click=move |_|ui.control(RunControl::Cancel)>"取消研究"</button></div>}
}

#[component]
fn Welcome() -> impl IntoView {
    let ui = expect_context::<Ui>();
    view! {<section class="panel welcome"><h2>"你的下一个研究问题是什么？"</h2><p class="welcome-lead">"从模糊问题到可复核、可导出的完整科研证据链"</p><p>"写下想法、实际问题或已有方案，导入论文，与研究助手一起建立证据、推导理论并验证结果。"</p><button class="button primary" on:click=move |_|ui.modal.set("create".into())><Icon name="plus"/>"创建第一个项目"</button><div class="welcome-steps"><span>"01  描述问题"</span><span>"02  添加论文"</span><span>"03  配置服务"</span><span>"04  开始研究"</span></div></section>}
}

/// 没有科研项目时，每个页面显示各自的引导空状态（而不是同一张欢迎页）。
#[component]
fn NoProject(#[prop(into)] page: String) -> impl IntoView {
    let ui = expect_context::<Ui>();
    let label = PAGES
        .iter()
        .find(|p| p.0 == page)
        .map(|p| p.1)
        .unwrap_or("研究总览");
    view! {<section class="panel welcome"><h2>{format!("{} · 还没有科研项目", label)}</h2><p>"HAOPaper 围绕一个科研项目组织论文、证据、理论与仿真。先创建项目，" {label} "的工作内容会在这里展开。"</p><button class="button primary" on:click=move |_|ui.modal.set("create".into())><Icon name="plus"/>"创建科研项目"</button><div class="welcome-steps"><span>"01  描述问题"</span><span>"02  添加论文"</span><span>"03  配置服务"</span><span>"04  开始研究"</span></div></section>}
}

#[component]
fn Projects() -> impl IntoView {
    let ui = expect_context::<Ui>();
    view! {<div class="view"><div class="button-row"><button class="button primary" on:click=move |_|ui.modal.set("create".into())><Icon name="plus"/>"新建项目"</button></div>
        <For each=move||ui.workspace.get().map(|w|w.projects).unwrap_or_default() key=|p|p.id.clone() children=move|project|{
            let id=project.id.clone();let archive_id=id.clone();let archived=project.archived;
            view!{<section class="panel"><div class="panel-top"><div><h2>{project.title}</h2><span class="small muted">{format!("第 {} 次修订{}",project.revision,if archived{" · 已归档"}else{""})}</span></div><div class="button-row"><button class="button" on:click=move |_|{ui.select(id.clone());ui.navigate("overview");}>"打开项目"</button><button class="button quiet" on:click=move |_|{let project_id=archive_id.clone();spawn_local(async move{match api::rpc::<Value>(Command::ArchiveProject{project_id,archived:!archived}).await{Ok(_)=>ui.refresh(),Err(e)=>ui.error.set(e)}});}>
                {if archived{"恢复项目"}else{"归档"}}</button></div></div><div class="panel-body"><p class="muted">{project.brief}</p></div></section>}
        }/>
    </div>}
}

#[component]
fn CreateProject() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let title = RwSignal::new(String::new());
    let brief = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(String::new());
    let request_id = new_id();
    view! {<form on:submit=move|event|{event.prevent_default();if busy.get_untracked(){return;}busy.set(true);let request_id=request_id.clone();spawn_local(async move{
        match api::rpc_with_id::<Project>(Command::CreateProject{title:title.get_untracked(),brief:brief.get_untracked()},request_id).await{
            Ok(project)=>{ui.modal.set(String::new());ui.select(project.id);ui.navigate("overview");},Err(e)=>error.set(e),
        }busy.set(false);
    });}><p>"不必提前确定学科或选题。保留你的原始想法，研究过程将结合论文逐步细化。"</p><div class="field"><label for="project-title">"项目名称"</label><input id="project-title" required maxlength="160" prop:value=move||title.get() on:input=move|e|title.set(event_target_value(&e)) placeholder="例如：复杂环境下的稳健估计"/></div>
        <div class="field"><label for="project-brief">"研究描述"</label><textarea id="project-brief" rows="7" required prop:value=move||brief.get() on:input=move|e|brief.set(event_target_value(&e)) placeholder="我想研究…目前遇到的问题是…已有的想法或限制是…"/></div><p class="form-error">{move||error.get()}</p><button class="button primary mt-16" type="submit" disabled=move||busy.get()>{move||if busy.get(){"正在创建…"}else{"创建项目"}}</button></form>}
}

#[component]
fn ReviseProject() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let brief = RwSignal::new(
        ui.project
            .get_untracked()
            .map(|p| p.project.brief)
            .unwrap_or_default(),
    );
    let reason = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    view! {<form on:submit=move|event|{event.prevent_default();if busy.get_untracked(){return;}busy.set(true);spawn_local(async move{match api::rpc::<Value>(Command::ReviseBrief{project_id:ui.selected.get_untracked(),brief:brief.get_untracked(),reason:reason.get_untracked()}).await{Ok(_)=>{ui.modal.set(String::new());ui.refresh();},Err(e)=>ui.error.set(e)}busy.set(false);});}>
    <p>"修订将保存为新版本，并检查对现有理论和任务的影响。历史材料继续保留。"</p><div class="field"><label for="revised-brief">"研究目标与条件"</label><textarea id="revised-brief" rows="8" required prop:value=move||brief.get() on:input=move|e|brief.set(event_target_value(&e))/></div><div class="field"><label for="revision-reason">"修改原因"</label><input id="revision-reason" required on:input=move|e|reason.set(event_target_value(&e))/></div><button class="button primary mt-16" disabled=move||busy.get()>"保存新修订"</button></form>}
}

#[component]
fn RecheckStage() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let current = ui
        .project
        .get_untracked()
        .map(|p| p.run.stage)
        .unwrap_or(Stage::ProjectIntake);
    let stage = RwSignal::new(serde_json::to_string(&current).unwrap());
    let reason = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let end = Stage::SIMULATION
        .iter()
        .position(|s| *s == current)
        .unwrap_or(0);
    view! {<form on:submit=move|e|{e.prevent_default();if busy.get_untracked(){return;}busy.set(true);spawn_local(async move{
        let result=async{let stage=serde_json::from_str(&stage.get_untracked()).map_err(|e|e.to_string())?;
            let receipt:CommandReceipt=api::rpc(Command::RecheckStage{project_id:ui.selected.get_untracked(),stage,reason:reason.get_untracked()}).await?;
            ui.notice.set(receipt.message);ui.modal.set(String::new());ui.refresh();Ok::<(),String>(())}.await;
        if let Err(e)=result{ui.error.set(e);}let _=busy.try_set(false);
    });}>
        <p>"从指定阶段重新评审，保存新研究修订及重审原因。此前的理论、代码、结果和反对意见继续保留。暂停中的研究完成重审准备后仍保持暂停。"</p>
        <div class="field"><label for="recheck-stage">"重新开始的阶段"</label><select id="recheck-stage" prop:value=move||stage.get() on:change=move|e|stage.set(event_target_value(&e))>{Stage::SIMULATION.into_iter().take(end+1).filter(|s|*s!=Stage::Closed).map(|s|view!{<option value=serde_json::to_string(&s).unwrap()>{s.label()}</option>}).collect_view()}</select></div>
        <div class="field"><label for="recheck-reason">"重审原因"</label><textarea id="recheck-reason" required rows="3" prop:value=move||reason.get() on:input=move|e|reason.set(event_target_value(&e))/></div>
        <button class="button primary mt-16" disabled=move||busy.get()>"保存修订并重审"</button>
    </form>}
}

#[component]
fn FooterStaff() -> impl IntoView {
    let ui = expect_context::<Ui>();
    // 页脚谱线：六格走带，走完转灰，现行是 teal，要人接手转朱批
    let progress = Memo::new(move |_| {
        let project = ui.project.get()?;
        let index = STAFF_STAGES
            .iter()
            .position(|stage| *stage == project.run.stage)?;
        let cue = project.stage_progress.iter().any(|item| {
            matches!(
                item.status,
                StageProgressStatus::AwaitingReview
                    | StageProgressStatus::Blocked
                    | StageProgressStatus::Failed
            )
        });
        Some((index, cue))
    });
    view! {<div class="footer-staff" aria-hidden="true">{(0..STAFF_STAGES.len()).into_iter().map(|slot|view!{<span class="staff-tick" class:done=move||progress.get().is_some_and(|(index,_)| index>slot) class:now=move||progress.get().is_some_and(|(index,cue)| index==slot&&!cue) class:cue=move||progress.get().is_some_and(|(index,cue)| index==slot&&cue)></span>}).collect_view()}</div>}
}

#[component]
fn Overview() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let current_index = Memo::new(move |_| {
        ui.project
            .get()
            .and_then(|project| {
                STAFF_STAGES
                    .iter()
                    .position(|stage| *stage == project.run.stage)
            })
            .unwrap_or(0)
    });
    let simple_step = Memo::new(move |_| {
        let pdfs = ui
            .project
            .get()
            .map(|p| {
                p.artifacts
                    .iter()
                    .filter(|a| a.kind == "source_pdf")
                    .count() as u64
            })
            .unwrap_or(0);
        let lit_total = pdfs + count(ui, "prior_work");
        let notes_total =
            count(ui, "annotation") + count(ui, "reading_note") + count(ui, "evidence_claim");
        let ideas_total = count(ui, "candidate_idea") + count(ui, "research_limitation");
        if lit_total == 0 {
            0
        } else if notes_total == 0 && ideas_total == 0 {
            1
        } else if ideas_total == 0 {
            2
        } else if count(ui, "research_package") == 0 {
            3
        } else {
            4
        }
    });
    view! {
        <Show when=move||ui.pro_mode.get() fallback=move||view!{
            <div class="view">
                <div class="stage-strip" aria-label="轻研四步闭环">
                    {[("发现与入库", "papers", "hub"), ("精读与矩阵", "papers", "matrix"), ("假设与诊断", "ideas", ""), ("溯源与导出", "reports", "")].into_iter().enumerate().map(|(i, (label, target_page, tab))| view! {
                        <button type="button" class="stage stage-link" class:done=move||{simple_step.get()>i} class:now=move||{simple_step.get()==i} aria-current=move||(simple_step.get()==i).then_some("step") on:click=move |_| {
                            if !tab.is_empty() { ui.papers_tab.set(tab.into()); }
                            ui.navigate(target_page);
                        }>
                            <span class="stage-no">{i + 1}</span>{label}
                        </button>
                        <span class="stage-connector" class:done=move||{simple_step.get()>i}></span>
                    }).collect_view()}
                </div>
                <section class="panel question">
                    <div class="panel-top">
                        <h2>"当前研究"</h2>
                        <span class="tag neutral">{move||ui.project.get().map(|p|format!("第 {} 次修订",p.project.revision)).unwrap_or_default()}</span>
                    </div>
                    <div class="panel-body">
                        <h3 class="question-title">{move||ui.project.get().map(|p|p.project.title).unwrap_or_default()}</h3>
                        <p class="preserve-lines">{move||ui.project.get().map(|p|p.project.brief).unwrap_or_default()}</p>
                        <div class="stats">
                            <div class="stat"><small>"文献库"</small><strong>{move||ui.project.get().map(|p|p.artifacts.iter().filter(|a|a.kind=="source_pdf").count() as u64).unwrap_or(0) + count(ui,"prior_work")}</strong><span>"篇"</span></div>
                            <div class="stat"><small>"批注与笔记"</small><strong>{move||count(ui,"annotation") + count(ui,"reading_note") + count(ui,"evidence_claim")}</strong><span>"条"</span></div>
                            <div class="stat"><small>"假设与瓶颈"</small><strong>{move||count(ui,"candidate_idea") + count(ui,"research_limitation")}</strong><span>"个"</span></div>
                        </div>
                    </div>
                    <div class="panel-footer">
                        <div class="button-row">
                            <button class="button primary" on:click=move |_|{ui.papers_tab.set("hub".into());ui.navigate("papers");}><Icon name="search"/>"搜论文 / 在线精读"</button>
                            <button class="button" on:click=move |_|ui.import(false)><Icon name="plus"/>"导入本地 PDF"</button>
                            <button class="button" on:click=move |_|ui.modal.set("revise".into())>"修改描述"</button>
                            <button class="button quiet" on:click=move |_|ui.navigate("projects")>"切换 / 新建项目"</button>
                        </div>
                    </div>
                </section>
                <div class="quick-grid">
                    <button class="quick-card" on:click=move |_|{ui.papers_tab.set("matrix".into());ui.navigate("papers");}>
                        <span class="quick-card-ic"><Icon name="book"/></span>
                        <strong>"文献矩阵与 PDF 精读"</strong>
                        <span>"多源检索、在线精读、PDF 划线批注，沉淀横向对比矩阵与真实 BibTeX"</span>
                    </button>
                    <button class="quick-card" on:click=move |_|ui.navigate("ideas")>
                        <span class="quick-card-ic"><Icon name="idea"/></span>
                        <strong>"假设与最小诊断卡"</strong>
                        <span>"记录瓶颈、最强基线与继续/放弃信号，一键调用右侧助手做压力测试"</span>
                    </button>
                    <button class="quick-card" on:click=move |_|ui.navigate("reports")>
                        <span class="quick-card-ic"><Icon name="download"/></span>
                        <strong>"溯源导出成果资料"</strong>
                        <span>"随时复制或落盘 BibTeX、对比矩阵、批注汇编与完整研究简报"</span>
                    </button>
                </div>
                <Show when=move||ui.project.get().is_some_and(|p|!p.tasks.is_empty())>
                    <details>
                        <summary>{move||format!("近期后台任务（{}）", ui.project.get().map(|p|p.tasks.len()).unwrap_or(0))}</summary>
                        <Tasks/>
                    </details>
                </Show>
            </div>
        }>
            <div class="view"><crate::actions::NextActions/><div class="stage-strip" aria-label="研究阶段进度">{STAFF_STAGES.into_iter().enumerate().map(|(i,stage)|view!{<div class="stage" class:done=move||{current_index.get()>i} class:now=move||ui.project.get().is_some_and(|p|p.run.stage==stage) aria-current=move||ui.project.get().is_some_and(|p|p.run.stage==stage).then_some("step")><span class="stage-no">{i+1}</span>{stage.label()}</div><span class="stage-connector" class:done=move||{current_index.get()>i}></span>}).collect_view()}</div>
                <section class="panel question"><div class="panel-top"><h2>"当前研究问题"</h2><span class="tag neutral">{move||ui.project.get().map(|p|format!("第 {} 次修订",p.project.revision)).unwrap_or_default()}</span></div><div class="panel-body"><h3 class="question-title">{move||ui.project.get().map(|p|p.project.title).unwrap_or_default()}</h3><p class="preserve-lines">{move||ui.project.get().map(|p|p.project.brief).unwrap_or_default()}</p><div class="stats"><div class="stat"><small>"论文材料"</small><strong>{move||count(ui,"source_paper")}</strong><span>"篇"</span></div><div class="stat"><small>"研究证据"</small><strong>{move||count(ui,"evidence_claim")}</strong><span>"条"</span></div><div class="stat"><small>"研究迭代"</small><strong>{move||ui.project.get().map(|p|p.run.iteration_count).unwrap_or(0)}</strong><span>"次"</span></div></div></div>
                    <div class="panel-footer"><div class="button-row"><button class="button" on:click=move |_|ui.modal.set("revise".into())>"修订条件"</button><button class="button" on:click=move |_|ui.import(false)>"添加论文"</button><button class="button quiet" on:click=move |_|ui.modal.set("recheck".into())>"重审阶段"</button></div></div>
                </section>
                <Show when=move||ui.project.get().is_some_and(|p|p.run.reason.is_some())><div class="alert"><Icon name="info"/><span>{move||ui.project.get().and_then(|p|p.run.reason).unwrap_or_default()}</span></div></Show>
                <ScopeDecision/>
                <section class="panel"><div class="panel-top"><h2>"阶段进度"</h2><span class="small muted">"按实际执行状态更新"</span></div><div class="stage-board">{Stage::SIMULATION.into_iter().filter(|s|*s!=Stage::Closed).map(|stage|view!{<button class="stage-card" class:done=move||ui.project.get().is_some_and(|p|p.stage_progress.iter().any(|progress|progress.stage==stage&&matches!(progress.status,StageProgressStatus::Completed|StageProgressStatus::Reused))) class:now=move||ui.project.get().is_some_and(|p|p.run.stage==stage) class:cue=move||ui.project.get().is_some_and(|p|p.stage_progress.iter().any(|progress|progress.stage==stage&&matches!(progress.status,StageProgressStatus::AwaitingReview|StageProgressStatus::Blocked|StageProgressStatus::Failed))) on:click=move |_|{ui.notice.set(format!("已选中{}，可在右侧继续讨论",stage.label()));}>
                    <span>{stage.label()}</span><span class="small muted">{move||ui.project.get().and_then(|p|p.stage_progress.iter().find(|progress|progress.stage==stage).map(|progress|progress.status.label().to_owned())).unwrap_or_else(||"未开始".into())}</span></button>}).collect_view()}</div></section>
                <Tasks/>
            </div>
        </Show>
    }
}

#[component]
fn IdeasPage() -> impl IntoView {
    let ui = expect_context::<Ui>();
    view! {
        <div class="view">
            <crate::workflow::IdeaWorkbench/>
            <Show when=move||ui.pro_mode.get() fallback=||view!{
                <details>
                    <summary>"查看底层候选、瓶颈与近邻文献记录"</summary>
                    <div class="mt-12"><RecordsView kinds=vec![("candidate_idea","候选选题"),("research_limitation","研究瓶颈"),("prior_work","近邻文献")]/></div>
                </details>
            }>
                <RecordsView kinds=vec![("candidate_idea","候选选题"),("research_limitation","研究瓶颈"),("pilot_comparison","探索比较"),("debate","多模型辩论"),("novelty_review","创新核查"),("prior_work","近邻工作")]/>
            </Show>
        </div>
    }
}

#[component]
fn ScopeDecision() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let proposal = Memo::new(move |_| {
        ui.project.get().and_then(|project| {
            project
                .records
                .into_iter()
                .filter(|record| {
                    record.kind == "scope_change_proposal"
                        && record.research_revision == project.project.revision
                        && record.body["state"] == json!("awaiting_user_decision")
                })
                .max_by_key(|record| record.created_at.clone())
                .map(|record| {
                    (
                        ObjectRef {
                            id: record.id,
                            revision: record.revision,
                        },
                        record.title,
                        record.body["proposed_changes"].clone(),
                        record.body["reason"].clone(),
                    )
                })
        })
    });
    let busy = RwSignal::new(false);
    view! {<Show when=move||proposal.get().is_some()>
        <section class="panel"><div class="panel-top"><div><h2>{move||proposal.get().map(|record|record.1).unwrap_or_else(||"研究边界需要决定".into())}</h2><span class="small muted">"用户原始目标保持不变，直到作出决定"</span></div><span class="tag amber">"等待决定"</span></div><div class="panel-body">
            <p class="small muted">"建议变化"</p><p class="preserve-lines">{move||proposal.get().map(|record|scope_value(&record.2)).unwrap_or_default()}</p>
            <Show when=move||proposal.get().is_some_and(|record|!record.3.is_null())><p class="small muted mt-16">"依据"</p><p class="preserve-lines">{move||proposal.get().map(|record|scope_value(&record.3)).unwrap_or_default()}</p></Show>
            <div class="button-row mt-16"><button class="button primary" disabled=move||busy.get() on:click=move |_|{
                let Some(proposal_record)=proposal.get_untracked() else{return;};
                let proposal_ref=proposal_record.0;
                busy.set(true);
                let project_id=ui.selected.get_untracked();
                spawn_local(async move{
                    let result=async{
                        let _:Value=api::rpc(Command::ResolveScopeChange{project_id:project_id.clone(),proposal:proposal_ref,accept:false,reason:"保持用户原始目标；模型建议不改变明确研究范围".into()}).await?;
                        Ok::<(),String>(())
                    }.await;
                    match result{Ok(())=>{ui.notice.set("已记录决定，研究目标保持不变并准备重审。".into());ui.refresh();},Err(e)=>ui.error.set(e)}
                    busy.set(false);
                });
            }>"保持原始目标并继续"</button><button class="button" disabled=move||busy.get() on:click=move |_|ui.modal.set("revise".into())>"打开修订研究条件"</button></div>
        </div></section>
    </Show>}
}

fn scope_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(scope_value)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        _ => serde_json::to_string_pretty(value).unwrap_or_default(),
    }
}

fn count(ui: Ui, kind: &str) -> u64 {
    ui.project
        .get()
        .and_then(|p| p.record_counts.get(kind).copied())
        .unwrap_or(0)
}

fn can_acknowledge_unknown(kind: &str) -> bool {
    matches!(
        kind,
        "stage"
            | "idea_novelty"
            | "idea_debate"
            | "evidence_extract"
            | "document_review"
            | "idea_search"
            | "novelty_review"
    )
}

#[component]
fn Tasks() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let acknowledging = RwSignal::new(false);
    let acknowledge = move |_| {
        if acknowledging.get_untracked() {
            return;
        }
        let project_id = ui.selected.get_untracked();
        if project_id.is_empty() {
            return;
        }
        acknowledging.set(true);
        spawn_local(async move {
            match api::rpc::<Value>(Command::AcknowledgeResearchUnknown { project_id }).await {
                Ok(value) => {
                    let count = value["acknowledged"].as_u64().unwrap_or(0);
                    ui.notice.set(format!(
                        "已确认 {count} 个未知模型结果；继续研究时将重新执行"
                    ));
                    ui.refresh();
                }
                Err(error) => ui.error.set(error),
            }
            acknowledging.set(false);
        });
    };
    view! {<section class="panel"><div class="panel-top"><h2>"近期任务"</h2><span class="small muted">"保留原始尝试与失败记录"</span></div><div class="panel-body">
    <Show when=move||ui.project.get().is_some_and(|p|p.tasks.iter().any(|t|t.status==TaskStatus::Unknown&&can_acknowledge_unknown(&t.kind)))>
        <div class="alert"><Icon name="info"/><span>{move||ui.project.get().map(|p|format!("{} 个模型或证据任务没有取得上次回执。确认后不会复用未知结果，继续研究时会建立新尝试。",p.tasks.iter().filter(|t|t.status==TaskStatus::Unknown&&can_acknowledge_unknown(&t.kind)).count())).unwrap_or_default()}</span><button class="button" disabled=move||acknowledging.get() on:click=acknowledge>{move||if acknowledging.get(){"正在确认…"}else{"确认并重新执行"}}</button></div>
    </Show>
    <Show when=move||ui.project.get().is_some_and(|p|p.tasks.iter().any(|t|t.status==TaskStatus::Unknown&&!can_acknowledge_unknown(&t.kind)))>
        <div class="alert"><Icon name="info"/><span>{move||ui.project.get().map(|p|p.tasks.iter().filter(|t|t.status==TaskStatus::Unknown&&!can_acknowledge_unknown(&t.kind)).map(|t|format!("{} · 任务 {}：{}",task_label(t),t.id,t.reason.as_deref().unwrap_or("外部结果未知，需要核对原任务回执"))).collect::<Vec<_>>().join("；")).unwrap_or_default()}</span></div>
    </Show>
    <Show when=move||ui.project.get().is_some_and(|p|!p.tasks.is_empty()) fallback=||view!{<p class="muted">"尚未派发任务。添加材料、配置模型后即可开始研究。"</p>}>
    <For each=move||ui.project.get().map(|p|p.tasks).unwrap_or_default() key=|t|(t.id.clone(),format!("{:?}",t.status)) children=move|task|view!{<div class="activity-row"><span class="activity-icon"><Icon name="clock"/></span><div class="activity-copy"><strong>{format!("{} · {}",task_label(&task),task_status(task.status))}</strong><p>{task.reason.unwrap_or_else(||format!("任务 {}",task.id))}</p></div><span class="activity-rev">{format!("REV {:02}",task.research_revision)}</span></div>}/>
    </Show></div></section>}
}

fn task_label(task: &ResearchTask) -> &'static str {
    match task.kind.as_str() {
        "chat" => "项目讨论",
        "parse_paper" => "OXR 解析论文",
        "propose_directions" => "生成研究方向与评估",
        "document_review" => "复核解析质量",
        "evidence_extract" => "提取原文证据",
        "paper_acquire" => "获取近邻原文",
        "paper_full_text" => "核对近邻全文",
        "idea_search" => "候选文献检索",
        "idea_novelty" => "候选创新核查",
        "idea_debate" => "候选正式辩论",
        "idea_evolution" => "候选试验反馈演化",
        "browser_action" => "研究网页操作",
        "recheck_stage" => "重审阶段准备",
        _ => task.stage.label(),
    }
}

pub fn task_status(s: TaskStatus) -> &'static str {
    match s {
        TaskStatus::Queued => "排队中",
        TaskStatus::Dispatching => "派发中",
        TaskStatus::Running => "执行中",
        TaskStatus::Succeeded => "已完成",
        TaskStatus::Failed => "失败",
        TaskStatus::Unknown => "结果待核对",
        TaskStatus::CancelRequested => "正在取消",
        TaskStatus::Cancelled => "已取消",
        TaskStatus::Superseded => "已被新修订替代",
    }
}

#[component]
fn Papers() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let subtab = ui.papers_tab;
    Effect::new(move |_| {
        let _ = ui.project.get().map(|p| p.last_event);
        let project_id = ui.selected.get();
        if !project_id.is_empty() {
            ui.reload_paper_meta(project_id);
        }
    });
    let canonical_docs = move || {
        ui.project
            .get()
            .map(|p| {
                p.records
                    .into_iter()
                    .filter(|r| r.kind == "canonical_document")
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    view! {
        <div class="view">
            <div class="tabs" role="group" aria-label="文献工作区切换">
                <button type="button" aria-pressed=move||if subtab.get()=="local"{"true"}else{"false"} on:click=move |_|subtab.set("local".into())>"本地论文库"</button>
                <button type="button" aria-pressed=move||if subtab.get()=="matrix"{"true"}else{"false"} on:click=move |_|subtab.set("matrix".into())>"文献对比矩阵"</button>
                <button type="button" aria-pressed=move||if subtab.get()=="hub"{"true"}else{"false"} on:click=move |_|subtab.set("hub".into())>"搜论文 · 精读 · 下载"</button>
            </div>
            {move || match subtab.get().as_str() {
                "hub" => view! { <crate::paper_hub::PaperHub/> }.into_any(),
                "matrix" => view! { <crate::workflow::LiteratureMatrix/> }.into_any(),
                _ => view! {
                <div class="view">
                    <div class="button-row">
                        <button class="button primary" on:click=move |_|ui.import(false)><Icon name="plus"/>"导入 PDF"</button>
                        <button class="button" on:click=move |_|ui.import(true)>"导入 PDF 文件夹"</button>
                        <button class="button" on:click=move |_|ui.import_markdown(false, None)>"导入 Markdown 全文"</button>
                        <button class="button" on:click=move |_|ui.import_markdown(true, None)>"导入 MD 文件夹"</button>
                        <button class="button quiet" on:click=move |_|ui.modal.set("tags".into())>"管理标签"</button>
                        <button class="button quiet" on:click=move |_|subtab.set("matrix".into())><Icon name="book"/>"文献对比矩阵"</button>
                        <button class="button quiet" on:click=move |_|subtab.set("hub".into())><Icon name="search"/>"去联网搜论文 / 在线精读"</button>
                    </div>
                    <Show when=move||ui.pro_mode.get()>
                        <PaperSearch/>
                        <crate::evidence::LiteratureRepairQueue project_id=ui.selected.get_untracked()/>
                    </Show>
                    <section class="panel">
                        <div class="panel-top">
                            <h2>"本地论文"</h2>
                            <span class="small muted">"点击「OXR 解析」自动转公式与表格；已有 .md 可直接「导入 Markdown 全文」或点击行内「关联 .md」"</span>
                        </div>
                        <Show when=move||ui.project.get().is_some_and(|p|p.artifacts.iter().any(|a|a.kind=="source_pdf")) fallback=||view!{
                            <div class="panel-body empty-state"><Icon name="book"/><h3>"还没有导入 PDF 论文"</h3><p>"点击上方「导入 PDF」或直接「导入 Markdown 全文」，也可切到「搜论文 · 精读 · 下载」联网检索并加入文献矩阵。"</p></div>
                        }>
                            <div class="table-wrap"><table><thead><tr><th>"文献"</th><th>"大小"</th><th>"操作"</th></tr></thead><tbody>
                                <For each=move||ui.project.get().map(|p|p.artifacts.into_iter().filter(|a|a.kind=="source_pdf").collect::<Vec<_>>()).unwrap_or_default() key=|a|(a.project_id.clone(),a.id.clone()) children=move|artifact|{
                                    view!{<PaperRow artifact=artifact/>}
                                }/>
                            </tbody></table></div>
                        </Show>
                    </section>
                    <Show when=move||!canonical_docs().is_empty()>
                        <section class="panel">
                            <div class="panel-top">
                                <div>
                                    <h2>"已入库全文（OXR / Markdown）"</h2>
                                    <span class="small muted">"解析完成后自动分析多个研究方向（含创新性与难度评分），也可随时点击右侧重新生成"</span>
                                </div>
                                <div class="button-row">
                                    <Show when=move||ui.project.get().is_some_and(|p|p.tasks.iter().any(|t|t.kind=="propose_directions"&&matches!(t.status,TaskStatus::Queued|TaskStatus::Dispatching|TaskStatus::Running)))>
                                        <span class="tag amber">"正在生成研究方向…"</span>
                                    </Show>
                                    <button class="button primary" type="button" on:click=move |_| ui.propose_directions(None, Some(4), true)><Icon name="idea"/>"生成研究方向（评创新/难度）"</button>
                                    <button class="button quiet" type="button" on:click=move |_| ui.navigate("ideas")>"查看选题思路"</button>
                                </div>
                            </div>
                            <div class="table-wrap"><table><thead><tr><th>"全文标题"</th><th>"来源与结构"</th><th>"操作"</th></tr></thead><tbody>
                                <For each=canonical_docs key=|r|(r.id.clone(), r.revision) children=move|doc|{
                                    let title = doc.title.clone();
                                    let model = doc.body["model"].as_str().unwrap_or("oxr").to_owned();
                                    let formulas = doc.body["quality"]["formulas"].as_u64().unwrap_or(0);
                                    let tables = doc.body["quality"]["tables"].as_u64().unwrap_or(0);
                                    let headings = doc.body["quality"]["headings"].as_u64().unwrap_or(0);
                                    let source_label = match model.as_str() {
                                        "local_markdown" => "本地 Markdown",
                                        "oxr" => "OXR 自部署解析",
                                        other => other,
                                    }.to_owned();
                                    let prompt_title = title.clone();
                                    view!{
                                        <tr>
                                            <td><div class="paper-title">{title}</div></td>
                                            <td><span class="tag ok">{source_label}</span>" "<span class="small muted">{format!("标题 {headings} · 公式 {formulas} · 表格 {tables}")}</span></td>
                                            <td><div class="button-row">
                                                <button class="text-link" on:click=move |_| ui.ask_assistant(format!("请结合已入库全文《{prompt_title}》，提炼其核心公式、方法假设与局限性，并给出可验证的改进切入点。"))>"问助手"</button>
                                            </div></td>
                                        </tr>
                                    }
                                }/>
                            </tbody></table></div>
                        </section>
                    </Show>
                    <Show when=move||ui.pro_mode.get() fallback=||view!{
                        <details>
                            <summary>"已保存的联网文献与解析证据"</summary>
                            <div class="mt-12"><RecordsView kinds=vec![("prior_work","联网文献"),("reading_note","精读笔记"),("canonical_document","解析结果"),("evidence_claim","证据摘录")]/></div>
                        </details>
                    }>
                        <RecordsView kinds=vec![("prior_work","联网文献"),("reading_note","精读笔记"),("source_paper","论文状态"),("paper_download","原文获取"),("prior_work_reading","近邻全文"),("canonical_document","解析结果"),("evidence_claim","证据地图"),("research_landscape","领域地图"),("search_trace","检索记录")]/>
                    </Show>
                </div>
            }.into_any()
            }}
        </div>
    }
}

/// 论文行：阅读入口、OXR 解析、关联本地 Markdown、标签 chips、收藏与已读。
#[component]
fn PaperRow(artifact: Artifact) -> impl IntoView {
    let ui = expect_context::<Ui>();
    let project = StoredValue::new(artifact.project_id.clone());
    let paper_id = StoredValue::new(artifact.id.clone());
    let tag_input = RwSignal::new(String::new());
    let parsed_badge = move || {
        ui.project.get().and_then(|p| {
            let pid = paper_id.get_value();
            p.records.into_iter().rev().find(|r| {
                r.kind == "canonical_document"
                    && r.body["source_pdf"].as_str() == Some(pid.as_str())
            })
        }).map(|r| match r.body["model"].as_str() {
            Some("local_markdown") => "已关联 Markdown",
            Some("oxr") => "OXR 已解析",
            _ => "已解析",
        })
    };
    let meta_ready = move || {
        let state = ui.paper_meta.get();
        state.loaded && state.project_id == project.get_value()
    };
    let current = move || {
        let state = ui.paper_meta.get();
        if state.loaded && state.project_id == project.get_value() {
            state
                .items
                .into_iter()
                .find(|m| m.paper_id == paper_id.get_value())
        } else {
            None
        }
        .unwrap_or(PaperMeta {
            paper_id: paper_id.get_value(),
            tags: Vec::new(),
            favorite: false,
            is_read: false,
        })
    };
    let save = move |mut m: PaperMeta| {
        let project_id = project.get_value();
        let state = ui.paper_meta.get_untracked();
        if !state.loaded || state.project_id != project_id {
            return;
        }
        spawn_local(async move {
            let tags = std::mem::take(&mut m.tags);
            match api::rpc::<PaperMeta>(Command::PaperMetaSet {
                project_id: project_id.clone(),
                paper_id: m.paper_id,
                tags,
                favorite: m.favorite,
                is_read: m.is_read,
            })
            .await
            {
                Ok(_) => ui.reload_paper_meta(project_id),
                Err(e) => ui.error.set(e),
            }
        });
    };
    view! {<tr><td>
        <div class="paper-title">{artifact.original_name}{move || parsed_badge().map(|label| view!{" "<span class="tag ok">{label}</span>})}</div>
        <div class="paper-sub mono">{artifact.id}</div>
        <div class="hp-tags">
            {move || current().tags.into_iter().map(|tag| {
                let remove = tag.clone();
                view! {
                    <button class="tag" disabled=move||!meta_ready() title="点击删除标签" on:click=move |_| {
                        let mut m = current();
                        m.tags.retain(|t| *t != remove);
                        save(m);
                    }>{tag} " ×"</button>
                }.into_any()
            }).collect_view()}
            <input class="hp-tag-input" aria-label="添加标签" placeholder="＋ 标签" disabled=move||!meta_ready() prop:value=move||tag_input.get()
                on:input=move|e|tag_input.set(event_target_value(&e))
                on:keydown=move|ev|{
                    if ev.key() == "Enter" && !ev.is_composing() && meta_ready() {
                        ev.prevent_default();
                        let tag = tag_input.get_untracked().trim().to_string();
                        if tag.is_empty() { return; }
                        let mut m = current();
                        if !m.tags.contains(&tag) { m.tags.push(tag); }
                        tag_input.set(String::new());
                        save(m);
                    }
                }/>
        </div>
    </td><td>{format!("{:.1} MB",artifact.size as f64/1048576.0)}</td><td><div class="button-row">
        <button class="text-link" on:click=move |_|ui.reader.set(Some(crate::reader::ReaderRequest{project_id:project.get_value(),artifact_id:paper_id.get_value(),page:1}))>"阅读"</button>
        <button class="text-link" on:click=move |_|{let id=paper_id.get_value();let project_id=project.get_value();spawn_local(async move{if let Err(e)=api::invoke::<()>("open_artifact",&json!({"projectId":project_id,"artifactId":id})).await{ui.error.set(e)}});}>"打开原文"</button>
        <button class="text-link" on:click=move |_|{let command=Command::ParsePaper{project_id:project.get_value(),artifact_id:paper_id.get_value(),model:"oxr".into(),language:"auto".into()};spawn_local(async move{match api::rpc::<CommandReceipt>(command).await{Ok(receipt)=>{ui.notice.set(receipt.message);ui.refresh();},Err(e)=>ui.error.set(e)}});}>"OXR 解析"</button>
        <button class="text-link" on:click=move |_|ui.import_markdown(false, Some(paper_id.get_value()))>"关联 .md"</button>
        <button class="hp-star" class:active=move||current().favorite disabled=move||!meta_ready() aria-label="收藏" title="收藏" on:click=move |_|{let mut m=current();m.favorite=!m.favorite;save(m);}>{move||if current().favorite{"★"}else{"☆"}}</button>
        <label class="hp-read-toggle"><input type="checkbox" aria-label="已读" disabled=move||!meta_ready() prop:checked=move||current().is_read on:change=move |_|{let mut m=current();m.is_read=!m.is_read;save(m);}/><span>"已读"</span></label>
    </div></td></tr>}
}

/// 标签管理：行内重命名，联动项目内全部论文（承载于顶层工作区对话框内，共享 inert 与 Escape）。
#[component]
fn TagManager(project_id: String) -> impl IntoView {
    let ui = expect_context::<Ui>();
    let project = StoredValue::new(project_id);
    let editing = RwSignal::new(None::<String>);
    let edit_value = RwSignal::new(String::new());
    let error = RwSignal::new(String::new());
    let reload = move || ui.reload_paper_meta(project.get_value());
    let scoped_items = move || {
        let state = ui.paper_meta.get();
        if state.loaded && state.project_id == project.get_value() {
            state.items
        } else {
            Vec::new()
        }
    };
    let all_tags = move || {
        let mut tags: Vec<String> = Vec::new();
        for m in scoped_items() {
            for tag in m.tags {
                if !tags.contains(&tag) {
                    tags.push(tag);
                }
            }
        }
        tags.sort();
        tags
    };
    let count_of = move |tag: &str| {
        scoped_items()
            .into_iter()
            .filter(|m| m.tags.iter().any(|t| t == tag))
            .count()
    };
    let save_rename = move |from: String| {
        let to = edit_value.get_untracked().trim().to_string();
        if to.is_empty() {
            error.set("新标签名不能为空".into());
            return;
        }
        if to == from {
            editing.set(None);
            return;
        }
        let project_id = project.get_value();
        spawn_local(async move {
            match api::rpc::<Value>(Command::TagRename {
                project_id,
                from: from.clone(),
                to: to.clone(),
            })
            .await
            {
                Ok(value) => {
                    let renamed = value["renamed"].as_u64().unwrap_or(0);
                    ui.notice.set(format!(
                        "标签「{from}」已重命名为「{to}」，{renamed} 篇论文同步更新"
                    ));
                    editing.set(None);
                    reload();
                }
                Err(e) => error.set(e),
            }
        });
    };
    view! {
        <p class="muted">"重命名后，项目内引用该标签的论文会同步更新。"</p>
        <p class="form-error">{move||error.get()}</p>
        <Show when=move||all_tags().is_empty() fallback=move||view!{
            {move || all_tags().into_iter().map(|tag| {
                let t = tag.clone();
                view! {
                    <div class="hp-tag-row">
                        {if editing.get() == Some(t.clone()) {
                            let t_enter = t.clone();
                            let t_save = t.clone();
                            view! {
                                <input aria-label="新标签名" prop:value=move||edit_value.get() on:input=move|e|edit_value.set(event_target_value(&e)) on:keydown=move|ev|{if ev.key()=="Enter" && !ev.is_composing(){ev.prevent_default();save_rename(t_enter.clone());}}/>
                                <button class="button" on:click=move |_|save_rename(t_save.clone())>"保存"</button>
                                <button class="button quiet" on:click=move |_|editing.set(None)>"取消"</button>
                            }.into_any()
                        } else {
                            view! {
                                <span class="tag">{tag}</span>
                                <span class="small muted">{format!("{} 篇论文", count_of(&t))}</span>
                                <button class="text-link" on:click=move |_|{editing.set(Some(t.clone()));edit_value.set(t.clone());}>"重命名"</button>
                            }.into_any()
                        }}
                    </div>
                }.into_any()
            }).collect_view()}
        }>
            <p class="empty-note">"还没有标签。在「原始论文」列表给论文添加标签后，可在此统一管理。"</p>
        </Show>
    }
}

#[component]
fn PaperSearch() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let query = RwSignal::new(String::new());
    let source = RwSignal::new("crossref".to_owned());
    let busy = RwSignal::new(false);
    view! {<form class="panel" on:submit=move |event|{event.prevent_default();if busy.get_untracked(){return;}busy.set(true);spawn_local(async move{
        match api::rpc::<CommandReceipt>(Command::SearchPapers{project_id:ui.selected.get_untracked(),query:query.get_untracked(),sources:if source.get_untracked()=="multiple"{vec!["crossref".into(),"openalex".into(),"sciverse".into(),"semantic_scholar".into()]}else{vec![source.get_untracked()]}}).await {
            Ok(receipt)=>{ui.notice.set(format!("{}，结果将保存在检索记录与近邻工作中",receipt.message));ui.refresh();},Err(e)=>ui.error.set(e),
        }busy.set(false);
    });}><div class="panel-top"><h2>"联网检索"</h2><span class="small muted">"保存查询、来源与原始响应"</span></div><div class="panel-body"><div class="button-row"><input aria-label="论文检索词" required placeholder="研究问题、方法名称或论文标题…" prop:value=move||query.get() on:input=move|e|query.set(event_target_value(&e))/><select aria-label="文献源" prop:value=move||source.get() on:change=move|e|source.set(event_target_value(&e))><option value="crossref">"Crossref"</option><option value="openalex">"OpenAlex"</option><option value="sciverse">"SciVerse"</option><option value="semantic_scholar">"Semantic Scholar"</option><option value="arxiv">"arXiv"</option><option value="europepmc">"Europe PMC"</option><option value="dblp">"DBLP"</option><option value="multiple">"多源检索"</option></select><button class="button" disabled=move||busy.get()><Icon name="search"/>"开始检索"</button></div></div></form>}
}

#[component]
pub fn RecordsView(kinds: Vec<(&'static str, &'static str)>) -> impl IntoView {
    let ui = expect_context::<Ui>();
    let can_rank_papers = kinds.iter().any(|(id, _)| *id == "prior_work");
    let kind = RwSignal::new(kinds[0].0.to_owned());
    let query = RwSignal::new(String::new());
    let offset = RwSignal::new(0u32);
    let data = RwSignal::new(None::<Page<Record>>);
    let loading = RwSignal::new(false);
    let ranking = RwSignal::new(false);
    let generation = RwSignal::new(0u64);
    Effect::new(move |_| {
        let project_id = ui.selected.get();
        let selected_kind = kind.get();
        let query = query.get();
        let offset = offset.get();
        let _ = ui.project.get().map(|p| p.last_event);
        let request_generation = generation.get_untracked() + 1;
        generation.set(request_generation);
        loading.set(true);
        spawn_local(async move {
            gloo_timers::future::TimeoutFuture::new(160).await;
            if generation.try_get_untracked() != Some(request_generation)
                || project_id != ui.selected.get_untracked()
                || selected_kind != kind.get_untracked()
            {
                return;
            }
            match api::rpc(Command::Records {
                project_id: project_id.clone(),
                kind: Some(selected_kind.clone()),
                query,
                offset,
                limit: 30,
            })
            .await
            {
                Ok(page) => {
                    if generation.try_get_untracked() == Some(request_generation)
                        && project_id == ui.selected.get_untracked()
                        && selected_kind == kind.get_untracked()
                    {
                        data.set(Some(page));
                    }
                }
                Err(e) => ui.error.set(e),
            }
            if generation.try_get_untracked() == Some(request_generation) {
                loading.set(false);
            }
        });
    });
    view! {<div class="view"><div class="tabs" role="group" aria-label="资料类型">{kinds.into_iter().map(|(id,label)|view!{<button type="button" aria-pressed=move||if kind.get()==id{"true"}else{"false"} on:click=move |_|{kind.set(id.into());offset.set(0);}>{label}</button>}).collect_view()}</div>
        <Show when=move||can_rank_papers&&kind.get()=="prior_work"&&ui.settings.get().judgment_providers.iter().any(|provider|provider.enabled&&provider.literature_ranking)><div class="button-row mb-16"><button class="button" disabled=move||ranking.get()||data.get().is_none_or(|page|page.items.is_empty()) on:click=move |_|{
            if ranking.get_untracked(){return;}let references=data.get_untracked().map(|page|page.items.into_iter().filter(|record|record.kind=="prior_work").take(20).map(|record|ObjectRef{id:record.id,revision:record.revision}).collect::<Vec<_>>()).unwrap_or_default();if references.is_empty(){return;}ranking.set(true);let project_id=ui.selected.get_untracked();spawn_local(async move{match api::rpc::<Value>(Command::RankLiterature{project_id,references}).await{Ok(value)=>{let done=value["rankings"].as_array().map(|items|items.iter().filter(|item|item["state"]=="completed").count()).unwrap_or(0);ui.notice.set(format!("结构化判断已为当前页 {} 篇文献生成排序建议，原始候选与检索记录保留。",done));ui.refresh();},Err(error)=>ui.error.set(error)}ranking.set(false);});
        }>{move||if ranking.get(){"正在判断当前页文献…"}else{"按结构化判断建议排序当前页（最多 20 篇）"}}</button><span class="small muted">"排序只调整阅读优先级，不排除文献或形成新颖性结论"</span></div></Show>
        <div class="search-field"><Icon name="search"/><input aria-label="筛选研究资料" placeholder="搜索标题或内容…" prop:value=move||query.get() on:input=move|e|{query.set(event_target_value(&e));offset.set(0);}/><span class="small muted">{move||data.get().map(|d|format!("{} 条记录",d.total)).unwrap_or_default()}</span></div>
        <section class="panel"><Show when=move||data.get().is_some_and(|p|!p.items.is_empty()) fallback=move||view!{<div class="panel-body empty-state"><Icon name="file"/><h3>{move||if loading.get(){"正在读取资料…"}else{"暂无符合条件的研究资料"}}</h3><p>"研究执行后产生的材料会出现在这里，并保留其来源、修订和复核状态。"</p></div>}>
            <For each=move||data.get().map(|d|d.items).unwrap_or_default() key=|r|(r.id.clone(),r.revision) children=move|record|{
                let detail=record.clone();view!{<button class="record-row" on:click=move |_|ui.open_record(detail.clone())><div><h3>{record.title}</h3><p>{record_preview(&record.body)}</p><div class="record-meta"><span>{format!("REV {}",record.research_revision)}</span><span>{format!("{:?}",record.evidence_kind)}</span><span>{match record.applicability{Applicability::Current=>"当前适用",Applicability::NeedsReview=>"适用性待复核",Applicability::Superseded=>"历史版本"}}</span></div></div><Icon name="arrow"/></button>}
            }/>
        </Show></section><div class="pagination"><button class="button" disabled=move||offset.get()==0 on:click=move |_|offset.update(|v|*v=v.saturating_sub(30))>"上一页"</button><span class="small muted">{move||format!("第 {} 页",offset.get()/30+1)}</span><button class="button" disabled=move||data.get().is_none_or(|p|(offset.get() as u64+30)>=p.total) on:click=move |_|offset.update(|v|*v+=30)>"下一页"</button></div>
    </div>}
}

#[component]
fn Simulation() -> impl IntoView {
    view! {<div class="view"><div class="empty-note">"仿真结果按理论版本、冻结配置与运行环境关联。探索性数值证据和数学证明分别记录。"</div><crate::experiments::ExperimentDashboard/><Tasks/><RecordsView kinds=vec![("simulation_manifest","冻结配置"),("simulation_result","结果"),("baseline_implementation","对比方法"),("simulation_review","复核结论")]/></div>}
}

fn flatten_branches(branches: &[ResearchBranch]) -> Vec<(ResearchBranch, usize)> {
    fn walk(
        parent: Option<&str>,
        depth: usize,
        branches: &[ResearchBranch],
        output: &mut Vec<(ResearchBranch, usize)>,
    ) {
        for branch in branches
            .iter()
            .filter(|branch| branch.parent_id.as_deref() == parent)
        {
            output.push((branch.clone(), depth));
            walk(Some(&branch.id), depth + 1, branches, output);
        }
    }
    let mut output = Vec::new();
    walk(None, 0, branches, &mut output);
    if output.len() < branches.len() {
        for branch in branches {
            if !output.iter().any(|(known, _)| known.id == branch.id) {
                output.push((branch.clone(), 0));
            }
        }
    }
    output
}

#[component]
fn Branches() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let title = RwSignal::new(String::new());
    let hypothesis = RwSignal::new(String::new());
    let falsifier = RwSignal::new(String::new());
    let parent = RwSignal::new(String::new());
    let compare = RwSignal::new(Vec::<String>::new());
    let pivot_kind = RwSignal::new("change_theory".to_owned());
    let pivot_target = RwSignal::new(String::new());
    let pivot_reason = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let create = move |_| {
        let project_id = ui.selected.get_untracked();
        let title_value = title.get_untracked().trim().to_owned();
        let hypothesis_value = hypothesis.get_untracked().trim().to_owned();
        let falsifier_value = falsifier.get_untracked().trim().to_owned();
        let parent_id = parent.get_untracked();
        if project_id.is_empty()
            || title_value.is_empty()
            || hypothesis_value.is_empty()
            || falsifier_value.is_empty()
        {
            ui.error.set("分支标题、假设和反驳条件都必须填写".into());
            return;
        }
        busy.set(true);
        spawn_local(async move {
            match api::rpc::<ResearchBranch>(Command::CreateBranch {
                project_id,
                parent_id: if parent_id.is_empty() {
                    None
                } else {
                    Some(parent_id)
                },
                title: title_value,
                hypothesis: hypothesis_value,
                falsifier: falsifier_value,
            })
            .await
            {
                Ok(branch) => {
                    ui.notice.set(format!("已创建分支：{}", branch.title));
                    title.set(String::new());
                    hypothesis.set(String::new());
                    falsifier.set(String::new());
                    ui.refresh();
                }
                Err(error) => ui.error.set(error),
            }
            busy.set(false);
        });
    };
    let request_pivot = move |_| {
        let project_id = ui.selected.get_untracked();
        let kind = pivot_kind.get_untracked();
        let target = pivot_target.get_untracked().trim().to_owned();
        let reason = pivot_reason.get_untracked().trim().to_owned();
        if project_id.is_empty() || reason.is_empty() {
            ui.error.set("请选择项目并填写 pivot 理由".into());
            return;
        }
        spawn_local(async move {
            match api::rpc::<PivotDecision>(Command::RequestPivot {
                project_id,
                kind,
                target_id: if target.is_empty() {
                    None
                } else {
                    Some(target)
                },
                reason,
            })
            .await
            {
                Ok(_) => {
                    ui.notice.set("Pivot 请求已创建，等待决定".into());
                    pivot_reason.set(String::new());
                    ui.refresh();
                }
                Err(error) => ui.error.set(error),
            }
        });
    };
    view! {<div class="view"><crate::branch_tools::BranchWorkbench/>
        <section class="panel"><div class="panel-top"><div><h2>"新建研究分支"</h2><span class="small muted">"每个分支必须有可反驳的假设；合并/剪枝需要理由"</span></div></div><div class="panel-body">
            <div class="form-grid"><div class="field"><label for="branch-parent">"父分支"</label><select id="branch-parent" prop:value=move||parent.get() on:change=move|e|parent.set(event_target_value(&e))><option value="">"默认：主线"</option>{move||ui.project.get().map(|p|p.branches.into_iter().filter(|b|matches!(b.status,BranchStatus::Active|BranchStatus::Proposed|BranchStatus::Blocked)).map(|b|view!{<option value=b.id.clone()>{format!("{} · {}",b.title,b.status.label())}</option>}).collect_view()).unwrap_or_default()}</select></div>
                <div class="field"><label for="branch-title">"分支标题"</label><input id="branch-title" maxlength="120" prop:value=move||title.get() on:input=move|e|title.set(event_target_value(&e)) placeholder="例如：用鲁棒损失替换平方损失"/></div></div>
            <div class="field"><label for="branch-hypothesis">"可检验假设"</label><textarea id="branch-hypothesis" rows="3" prop:value=move||hypothesis.get() on:input=move|e|hypothesis.set(event_target_value(&e)) placeholder="如果…那么在…条件下指标应…"/></div>
            <div class="field"><label for="branch-falsifier">"什么结果会反驳它"</label><textarea id="branch-falsifier" rows="2" prop:value=move||falsifier.get() on:input=move|e|falsifier.set(event_target_value(&e)) placeholder="明确写出失败条件或负结果"/></div>
            <button class="button primary mt-16" disabled=move||busy.get() on:click=create><Icon name="plus"/>"创建分支"</button>
        </div></section>
        <section class="panel"><div class="panel-top"><h2>"假设树"</h2><span class="small muted">{move||ui.project.get().map(|p|format!("{} 个分支",p.branches.len())).unwrap_or_default()}</span></div><div class="panel-body">
            <Show when=move||ui.project.get().is_some_and(|p|p.branches.is_empty()) fallback=||view!{}><p class="muted">"还没有分支。先创建主线，再从主线分出可比较的假设。"</p></Show>
            <For each=move||ui.project.get().map(|p|flatten_branches(&p.branches)).unwrap_or_default() key=|(branch,_)|(branch.id.clone(),branch.updated_at.clone()) children=move|(branch,depth)|{
                let project_id=branch.project_id.clone();let branch_id=branch.id.clone();let branch_status=branch.status;let can_activate=matches!(branch_status,BranchStatus::Proposed|BranchStatus::Blocked);let can_close=matches!(branch_status,BranchStatus::Active|BranchStatus::Proposed|BranchStatus::Blocked)&&branch.parent_id.is_some();let can_evaluate=branch.pilot.is_none()&&branch.test_locked_at.is_none();let can_merge=branch.pilot.is_none();let status_class=if matches!(branch_status,BranchStatus::Merged){"tag"}else if matches!(branch_status,BranchStatus::Pruned){"tag neutral"}else{"tag neutral"};
                let activate={let project_id=project_id.clone();let branch_id=branch_id.clone();move |_|{let project_id=project_id.clone();let branch_id=branch_id.clone();spawn_local(async move{match api::rpc::<ResearchBranch>(Command::ActivateBranch{project_id,branch_id}).await{Ok(_)=>{ui.notice.set("分支已激活".into());ui.refresh();},Err(e)=>ui.error.set(e)}});}};
                let assign_refs=ui.project.get_untracked().map(|p|{let mut refs=Vec::new();if let Some(record)=p.records.iter().filter(|r|r.kind=="simulation_result").max_by_key(|r|r.created_at.clone()){refs.push(ObjectRef{id:record.id.clone(),revision:record.revision});}if let Some(record)=p.records.iter().filter(|r|r.kind=="integrity_report").max_by_key(|r|r.created_at.clone()){refs.push(ObjectRef{id:record.id.clone(),revision:record.revision});}refs}).unwrap_or_default();
                let assign={let project_id=project_id.clone();let branch_id=branch_id.clone();let refs=assign_refs.clone();move |_|{if refs.is_empty(){ui.error.set("当前项目还没有可关联的仿真结果或完整性报告".into());return;}let project_id=project_id.clone();let branch_id=branch_id.clone();let refs=refs.clone();spawn_local(async move{match api::rpc::<ResearchBranch>(Command::AssignBranch{project_id,branch_id,references:refs}).await{Ok(_)=>{ui.notice.set("仿真结果与完整性报告已归属该分支".into());ui.refresh();},Err(e)=>ui.error.set(e)}});}};
                let evaluate={let project_id=project_id.clone();let branch_id=branch_id.clone();move |_|{let Some(raw)=web_sys::window().and_then(|w|w.prompt_with_message("输入 test,trunk,margin，例如 0.9,0.8,0.05").ok().flatten())else{return;};let values=raw.split(',').filter_map(|value|value.trim().parse::<f64>().ok()).collect::<Vec<_>>();if values.len()!=3{ui.error.set("需要三个数字：test,trunk,margin".into());return;}let project_id=project_id.clone();let branch_id=branch_id.clone();spawn_local(async move{match api::rpc::<ResearchBranch>(Command::RecordBranchEvaluation{project_id,branch_id,metric:Some("task_success".into()),score:Some(values[0]),dev_metric:None,test_metric:Some(values[0]),trunk_metric:Some(values[1]),merge_margin:Some(values[2]),held_out_ref:None}).await{Ok(_)=>{ui.notice.set("分支指标已保存；合并将检查 held-out margin".into());ui.refresh();},Err(e)=>ui.error.set(e)}});}};
                let compare_id=branch_id.clone();let compare_button={let compare_id=compare_id.clone();move |_|{let mut selected=compare.get_untracked();if let Some(index)=selected.iter().position(|id|id==&compare_id){selected.remove(index);}else{if selected.len()>=4{selected.remove(0);}selected.push(compare_id.clone());}compare.set(selected);}};
                let prune={let project_id=project_id.clone();let branch_id=branch_id.clone();move |_|{let Some(reason)=web_sys::window().and_then(|w|w.prompt_with_message("剪枝理由（会保留全部证据）").ok().flatten())else{return;};if reason.trim().is_empty(){return;}let project_id=project_id.clone();let branch_id=branch_id.clone();spawn_local(async move{match api::rpc::<PivotDecision>(Command::RequestPivot{project_id,kind:"prune_branch".into(),target_id:Some(branch_id),reason}).await{Ok(_)=>{ui.notice.set("剪枝请求已创建，等待决定".into());ui.refresh();},Err(e)=>ui.error.set(e)}});}};
                let merge={let project_id=project_id.clone();let branch_id=branch_id.clone();move |_|{let Some(reason)=web_sys::window().and_then(|w|w.prompt_with_message("合并理由（需人类确认）").ok().flatten())else{return;};if reason.trim().is_empty(){return;}let project_id=project_id.clone();let branch_id=branch_id.clone();spawn_local(async move{match api::rpc::<PivotDecision>(Command::RequestPivot{project_id,kind:"merge_branch".into(),target_id:Some(branch_id),reason}).await{Ok(_)=>{ui.notice.set("合并请求已创建，等待批准".into());ui.refresh();},Err(e)=>ui.error.set(e)}});}};
                view!{<div class="file-row" style=format!("padding-left:{}px",12+depth*24)><div class="branch-main"><div class="button-row"><strong>{branch.title.clone()}</strong><span class=status_class>{branch.status.label()}</span>{branch.metric.clone().map(|m|view!{<span class="tag neutral">{format!("{} {}",m,branch.score.map(|s|format!("{s:.3}")).unwrap_or_default())}</span>})}</div><p class="small muted preserve-lines">{branch.hypothesis.clone()}</p><p class="small muted preserve-lines">{format!("反驳条件：{}",branch.falsifier)}</p><p class="small muted">{format!("证据 {} 条 · 修订 {}{}{}",branch.evidence_refs.len(),branch.research_revision,branch.test_metric.map(|v|format!(" · 验证 {v:.3}")).unwrap_or_default(),branch.trunk_metric.map(|v|format!(" · 对照 {v:.3}")).unwrap_or_default())}{branch.pilot.as_ref().map(|p|if p.completed_at.is_some(){" · 探索试验已复核"}else{" · 探索试验"}).unwrap_or_default()}{branch.test_locked_at.clone().map(|_|" · 验证结果已锁定（隔离待核验）").unwrap_or_default()}{branch.prune_reason.clone().map(|r|format!(" · 剪枝：{r}")).unwrap_or_default()}{branch.merge_reason.clone().map(|r|format!(" · 合并：{r}")).unwrap_or_default()}</p></div><div class="button-row">{if can_activate{view!{<button class="button quiet" on:click=activate>"激活"</button>}.into_any()}else{view!{}.into_any()}}{if can_close{view!{<button class="button quiet" disabled=move||!can_evaluate on:click=evaluate>"手工指标备注"</button><button class="button quiet" on:click=assign disabled=true title="请使用上方真实结果绑定，避免关联到其他分支的结果">"结果请在上方绑定"</button>}.into_any()}else{view!{}.into_any()}}<button class="button quiet" on:click=compare_button>"对比"</button>{if can_close{view!{<button class="button quiet" disabled=move||!can_merge title="探索试验需要独立的后续验证" on:click=merge>"请求合并"</button><button class="button quiet" on:click=prune>"请求剪枝"</button>}.into_any()}else{view!{}.into_any()}}</div></div>}
            }/>
        </div></section>
        <Show when=move||!compare.get().is_empty() fallback=||view!{}><section class="panel"><div class="panel-top"><h2>"分支对比"</h2><button class="button quiet" on:click=move |_|compare.set(Vec::new())>"清空"</button></div><div class="panel-body"><div class="table-wrap"><table><thead><tr><th>"分支"</th><th>"状态"</th><th>"test"</th><th>"trunk"</th><th>"margin"</th><th>"证据"</th></tr></thead><tbody>{move||{let selected=compare.get();ui.project.get().map(|p|p.branches.into_iter().filter(|b|selected.iter().any(|id|id==&b.id)).map(|b|view!{<tr><td>{b.title.clone()}</td><td>{b.status.label()}</td><td>{b.test_metric.map(|v|format!("{v:.4}")).unwrap_or_default()}</td><td>{b.trunk_metric.map(|v|format!("{v:.4}")).unwrap_or_default()}</td><td>{b.merge_margin.map(|v|format!("{v:.4}")).unwrap_or_default()}</td><td>{b.evidence_refs.len()}</td></tr>}).collect_view()).unwrap_or_default()}}</tbody></table></div>
            <div class="form-grid mt-16">{move||{let selected=compare.get();ui.project.get().map(|p|selected.iter().filter_map(|id|p.branches.iter().find(|branch|&branch.id==id)).map(|branch|{let theory=p.records.iter().filter(|record|record.kind=="theory_package"&&record.branch_id.as_deref()==Some(branch.id.as_str())).max_by_key(|record|record.created_at.clone());let code=p.records.iter().filter(|record|record.kind=="simulation_code"&&record.branch_id.as_deref()==Some(branch.id.as_str())).max_by_key(|record|record.created_at.clone());view!{<div class="panel"><div class="panel-top"><h3>{branch.title.clone()}</h3><span class="small muted">{branch.status.label()}</span></div><div class="panel-body"><p class="small muted">"理论"</p><pre class="document-content">{theory.map(|record|pretty_record(&record.body).chars().take(900).collect::<String>()).unwrap_or_else(||"该分支暂无理论记录".into())}</pre><p class="small muted mt-16">"仿真代码"</p><pre class="document-content">{code.map(|record|pretty_record(&record.body).chars().take(900).collect::<String>()).unwrap_or_else(||"该分支暂无仿真代码记录".into())}</pre></div></div>}}).collect_view()).unwrap_or_default()}}</div>
        </div></section></Show>
        <section class="panel"><div class="panel-top"><h2>"待处理决策"</h2><span class="small muted">"change theory / expand scope / export complete / resume unknown"</span></div><div class="panel-body">
            <div class="form-grid"><div class="field"><label for="pivot-kind">"Pivot 类型"</label><select id="pivot-kind" prop:value=move||pivot_kind.get() on:change=move|e|pivot_kind.set(event_target_value(&e))><option value="change_theory">"修改理论假设"</option><option value="expand_scope">"扩大研究范围"</option><option value="export_complete">"导出并标记完成"</option><option value="resume_unknown">"重试未知结果"</option></select></div><div class="field"><label for="pivot-target">"目标对象（可选）"</label><input id="pivot-target" prop:value=move||pivot_target.get() on:input=move|e|pivot_target.set(event_target_value(&e))/></div></div>
            <div class="field"><label for="pivot-reason">"请求理由"</label><textarea id="pivot-reason" rows="2" prop:value=move||pivot_reason.get() on:input=move|e|pivot_reason.set(event_target_value(&e))/></div>
            <button class="button primary mt-16" on:click=request_pivot>"发起 Pivot"</button>
            <Show when=move||ui.project.get().is_some_and(|p|p.pivot_decisions.is_empty()) fallback=||view!{}><p class="muted mt-16">"还没有决策记录。"</p></Show>
            <For each=move||ui.project.get().map(|p|p.pivot_decisions).unwrap_or_default() key=|d|(d.id.clone(),d.decided_at.clone()) children=move|decision|{
                let target=decision.target_id.clone().unwrap_or_default();
                let pending=decision.status=="pending";
                let project_id=decision.project_id.clone();let decision_id=decision.id.clone();
                let approve={let project_id=project_id.clone();let decision_id=decision_id.clone();move |_|{let Some(reason)=web_sys::window().and_then(|w|w.prompt_with_message("批准理由（可选）").ok().flatten())else{return;};let project_id=project_id.clone();let decision_id=decision_id.clone();spawn_local(async move{match api::rpc::<PivotDecision>(Command::ResolvePivot{project_id,decision_id,approve:true,reason}).await{Ok(_)=>{ui.notice.set("Pivot 已批准".into());ui.refresh();},Err(e)=>ui.error.set(e)}});}};
                let reject={let project_id=project_id.clone();let decision_id=decision_id.clone();move |_|{let Some(reason)=web_sys::window().and_then(|w|w.prompt_with_message("拒绝理由（必填）").ok().flatten())else{return;};if reason.trim().is_empty(){return;}let project_id=project_id.clone();let decision_id=decision_id.clone();spawn_local(async move{match api::rpc::<PivotDecision>(Command::ResolvePivot{project_id,decision_id,approve:false,reason}).await{Ok(_)=>{ui.notice.set("Pivot 已拒绝".into());ui.refresh();},Err(e)=>ui.error.set(e)}});}};
                view!{<div class="file-row"><Icon name="tree"/><div><strong>{format!("{} · {}",decision.kind,decision.choice)}</strong><small>{format!("目标 {} · {} · {}",target,decision.actor,decision.decided_at.clone().unwrap_or_default())}</small><p class="small muted preserve-lines">{decision.reason.clone()}</p></div><div class="button-row"><span class="tag">{decision.status.clone()}</span>{if pending{view!{<button class="button quiet" on:click=approve>"批准"</button><button class="button quiet" on:click=reject>"拒绝"</button>}.into_any()}else{view!{}.into_any()}}</div></div>}
            }/>
        </div></section>
    </div>}
}

#[component]
fn Policies() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let policies = RwSignal::new(Vec::<PolicyVariant>::new());
    let kind = RwSignal::new("theory_prompt".to_owned());
    let name = RwSignal::new(String::new());
    let content = RwSignal::new(String::new());
    let baseline = RwSignal::new(String::new());
    let compare = RwSignal::new(Vec::<String>::new());
    let load = move || {
        spawn_local(async move {
            match api::rpc::<Vec<PolicyVariant>>(Command::Policies).await {
                Ok(items) => policies.set(items),
                Err(error) => ui.error.set(error),
            }
        });
    };
    load();
    let create = move |_| {
        let kind = kind.get_untracked();
        let name = name.get_untracked().trim().to_owned();
        let content = content.get_untracked().trim().to_owned();
        let baseline = baseline.get_untracked().trim().to_owned();
        if name.is_empty() || content.is_empty() {
            ui.error.set("政策名称和内容不能为空".into());
            return;
        }
        spawn_local(async move {
            match api::rpc::<PolicyVariant>(Command::CreatePolicyDraft {
                kind,
                name,
                content,
                baseline: if baseline.is_empty() {
                    None
                } else {
                    Some(baseline)
                },
            })
            .await
            {
                Ok(_) => {
                    ui.notice.set("政策草稿已保存".into());
                    load();
                }
                Err(error) => ui.error.set(error),
            }
        });
    };
    view! {<div class="view"><crate::policy_eval::PolicyEvaluationPanel/>
        <section class="panel"><div class="panel-top"><div><h2>"策略归档"</h2><span class="small muted">"版本、实际评测与回滚；手填或外部导入仅作记录，晋升需要本地实际评测完成"</span></div><button class="button quiet" on:click=move |_|load()>"刷新"</button></div><div class="panel-body">
            <div class="form-grid"><div class="field"><label for="policy-kind">"策略类型"</label><select id="policy-kind" prop:value=move||kind.get() on:change=move|e|kind.set(event_target_value(&e))>{haopaper_domain::POLICY_KINDS.into_iter().map(|kind|view!{<option value=kind>{kind}</option>}).collect_view()}</select></div><div class="field"><label for="policy-name">"变体名称"</label><input id="policy-name" prop:value=move||name.get() on:input=move|e|name.set(event_target_value(&e)) placeholder="例如：theory prompt v2"/></div></div>
            <div class="field"><label for="policy-content">"内容"</label><textarea id="policy-content" rows="6" prop:value=move||content.get() on:input=move|e|content.set(event_target_value(&e)) placeholder="完整 prompt / 配置 / 代码片段"/></div>
            <div class="field"><label for="policy-baseline">"对照基线（可选）"</label><input id="policy-baseline" prop:value=move||baseline.get() on:input=move|e|baseline.set(event_target_value(&e)) placeholder="v0.1.0 或 baseline run id"/></div>
            <button class="button primary mt-16" on:click=create><Icon name="plus"/>"保存草稿"</button>
        </div></section>
        <section class="panel"><div class="panel-top"><h2>"变体"</h2><span class="small muted">{move||format!("{} 个",policies.get().len())}</span></div><div class="panel-body">
            <Show when=move||policies.get().is_empty() fallback=||view!{}><p class="muted">"还没有策略变体。先保存草稿，再从上方运行基线与候选的实际评测。"</p></Show>
            <For each=move || policies.get() key=|policy| policy.id.clone() children=move |policy| {
                let policy_id=policy.id.clone();
                let evaluate={let policy_id=policy_id.clone();move |_|{let Some(raw)=web_sys::window().and_then(|w|w.prompt_with_message("评测结果 JSON，例如 {\"passed\":true,\"task_success\":0.8}").ok().flatten())else{return;};let Ok(metrics)=serde_json::from_str::<Value>(&raw)else{ui.error.set("评测结果不是有效 JSON".into());return;};let policy_id=policy_id.clone();spawn_local(async move{match api::rpc::<PolicyVariant>(Command::EvaluatePolicy{policy_id,metrics}).await{Ok(_)=>{ui.notice.set("评测结果已保存".into());load();},Err(e)=>ui.error.set(e)}});}};
                let import_eval={let policy_id=policy_id.clone();move |_|{let Some(path)=web_sys::window().and_then(|w|w.prompt_with_message("eval 结果路径，例如 eval/runs/<id>/result.json").ok().flatten())else{return;};if path.trim().is_empty(){return;}let policy_id=policy_id.clone();spawn_local(async move{match api::rpc::<PolicyVariant>(Command::ImportPolicyEvaluation{policy_id,path}).await{Ok(_)=>{ui.notice.set("已从 eval 结果导入评测".into());load();},Err(e)=>ui.error.set(e)}});}};
                let promote={let policy_id=policy_id.clone();move |_|{let Some(reason)=web_sys::window().and_then(|w|w.prompt_with_message("晋升理由").ok().flatten())else{return;};if reason.trim().is_empty(){return;}let policy_id=policy_id.clone();spawn_local(async move{match api::rpc::<PolicyVariant>(Command::PromotePolicy{policy_id,reason}).await{Ok(_)=>{ui.notice.set("策略已晋升".into());load();},Err(e)=>ui.error.set(e)}});}};
                let rollback={let policy_id=policy_id.clone();move |_|{let Some(reason)=web_sys::window().and_then(|w|w.prompt_with_message("回滚理由").ok().flatten())else{return;};if reason.trim().is_empty(){return;}let policy_id=policy_id.clone();spawn_local(async move{match api::rpc::<PolicyVariant>(Command::RollbackPolicy{policy_id,reason}).await{Ok(_)=>{ui.notice.set("策略已回滚".into());load();},Err(e)=>ui.error.set(e)}});}};
                let status_class=if matches!(policy.status,PolicyStatus::Promoted){"tag"}else if matches!(policy.status,PolicyStatus::RolledBack){"tag red"}else{"tag neutral"};
                let can_promote=matches!(policy.status,PolicyStatus::Evaluated);
                let can_rollback=matches!(policy.status,PolicyStatus::Promoted);
                view!{<div class="file-row"><Icon name="policy"/><div><div class="button-row"><strong>{policy.name.clone()}</strong><span class=status_class>{policy.status.label()}</span><span class="tag neutral">{policy.kind.clone()}</span>{policy.baseline.clone().map(|b|view!{<span class="small muted">{format!("基线 {b}")}</span>})}</div><p class="small muted preserve-lines">{policy.content.chars().take(240).collect::<String>()}</p><p class="small muted">{format!("评测：{} · 更新 {}",serde_json::to_string(&policy.metrics).unwrap_or_default(),policy.updated_at)}</p><p class="small muted preserve-lines">{policy.notes.clone()}</p></div><div class="button-row"><button class="button quiet" on:click=import_eval>"从 eval 导入"</button><button class="button quiet" on:click=evaluate>"记录评测"</button><button class="button quiet" on:click=move |_|{let id=policy_id.clone();let mut selected=compare.get_untracked();if let Some(index)=selected.iter().position(|known|known==&id){selected.remove(index);}else{if selected.len()>=2{selected.remove(0);}selected.push(id);}compare.set(selected);}>"对比"</button>{if can_promote{view!{<button class="button quiet" on:click=promote>"晋升"</button>}.into_any()}else{view!{}.into_any()}}{if can_rollback{view!{<button class="button quiet" on:click=rollback>"回滚"</button>}.into_any()}else{view!{}.into_any()}}</div></div>}
            }/>
        </div></section>
        <Show when=move||!compare.get().is_empty() fallback=||view!{}><section class="panel"><div class="panel-top"><h2>"策略对比"</h2><button class="button quiet" on:click=move |_|compare.set(Vec::new())>"清空"</button></div><div class="panel-body"><div class="table-wrap"><table><thead><tr><th>"名称"</th><th>"状态"</th><th>"类型"</th><th>"指标"</th><th>"晋升时间"</th></tr></thead><tbody>{move||{let selected=compare.get();policies.get().into_iter().filter(|policy|selected.iter().any(|id|id==&policy.id)).map(|policy|view!{<tr><td>{policy.name.clone()}</td><td>{policy.status.label()}</td><td>{policy.kind.clone()}</td><td>{serde_json::to_string(&policy.metrics).unwrap_or_default()}</td><td>{policy.promoted_at.clone().unwrap_or_default()}</td></tr>}).collect_view()}}</tbody></table></div></div></section></Show>
    </div>}
}

#[component]
fn IntegrityPanel() -> impl IntoView {
    let ui = expect_context::<Ui>();
    view! {<section class="panel"><div class="panel-top"><h2>"科研完整性"</h2><span class="small muted">"导出前自动审计"</span></div><div class="panel-body">
        <Show when=move||ui.project.get().is_some_and(|p|p.records.iter().any(|r|r.kind=="integrity_report")) fallback=||view!{<p class="muted">"尚未生成审计报告。导出时会检查主张、证明、文献身份、执行回执和材料路径。"</p>}>
            <For each=move||ui.project.get().map(|p|p.records.into_iter().filter(|r|r.kind=="integrity_report").take(1).collect::<Vec<_>>()).unwrap_or_default() key=|r|(r.id.clone(),r.revision) children=move|record|{
                let passed=record.body["passed"].as_bool().unwrap_or(false);
                let findings=record.body["findings"].as_array().cloned().unwrap_or_default();
                let total=findings.len();
                let visible:Vec<Value>=findings.iter().take(10).cloned().collect();
                let visible_count=visible.len();
                let show_more=visible_count>10;
                let critical=record.body["counts"]["critical"].as_u64().unwrap_or(0);
                let major=record.body["counts"]["major"].as_u64().unwrap_or(0);
                let panel_class=if passed{"empty-note"}else{"alert error"};
                view!{<div class=panel_class><strong>{if passed{"完整性审计通过"}else{"完整性审计未通过"}}</strong><p class="small preserve-lines">{format!("Critical {} · Major {} · 共 {} 条发现",critical,major,total)}</p>
                    <For each=move||visible.clone() key=|f|(f["check"].as_str().unwrap_or("").to_owned(),f["message"].as_str().unwrap_or("").to_owned()) children=move|finding|{
                        let severity=finding["severity"].as_str().unwrap_or("minor").to_owned();
                        let finding_class=if severity=="critical"{"alert error"}else{"empty-note"};
                        view!{<div class=finding_class><strong>{format!("{} · {}",severity,finding["check"].as_str().unwrap_or(""))}</strong><p class="small preserve-lines">{finding["message"].as_str().unwrap_or("").to_owned()}</p><p class="small muted preserve-lines">{finding["remediation"].as_str().unwrap_or("").to_owned()}</p></div>}
                    }/>
                    <Show when=move||show_more><p class="small muted">"仅显示前 10 条；完整报告见资料记录。"</p></Show>
                </div>}
            }/>
        </Show>
    </div></section>}
}

#[component]
fn Reports() -> impl IntoView {
    let ui = expect_context::<Ui>();
    view! {<div class="view"><crate::workflow::InstantExports/><section class="panel"><div class="panel-top"><h2>"正式科研资料包"</h2><span class="tag neutral">"仿真阶段 · 含完整性审计"</span></div><div class="panel-body"><p class="muted">"从同一冻结研究版本导出离线 HTML、可编辑 Markdown、references.bib 与原始材料。尚未完成的证明、对比和验证会列明状态。"</p><div class="button-row mt-16"><button class="button primary" on:click=move |_|{let project_id=ui.selected.get_untracked();spawn_local(async move{match api::rpc::<CommandReceipt>(Command::ExportProject{project_id,destination:None}).await{Ok(r)=>{ui.notice.set(format!("{}，完成后可打开离线报告",r.message));ui.refresh();},Err(e)=>{ui.error.set(e);ui.refresh();}}});}>
    <Icon name="download"/>"导出正式成果包"</button></div><p class="small muted mt-16">"真实硬件验证：本版本未纳入。"</p>
    <For each=move||ui.project.get().map(|p|p.records.into_iter().filter(|r|r.kind=="research_package").collect::<Vec<_>>()).unwrap_or_default() key=|r|(r.id.clone(),r.revision) children=move|record|{
        let project=record.project_id.clone();let reference=ObjectRef{id:record.id.clone(),revision:record.revision};view!{<div class="file-row mt-16"><Icon name="folder"/><div><strong>{format!("研究修订 {}",record.research_revision)}</strong><small>{record.body["directory"].as_str().unwrap_or("").to_owned()}</small></div><button class="button" on:click=move |_|{let project=project.clone();let reference=reference.clone();spawn_local(async move{if let Err(e)=api::invoke::<()>("open_export",&json!({"projectId":project,"reference":reference})).await{ui.error.set(e)}});}>"打开离线报告"</button></div>}
    }/>
    <For each=move||ui.project.get().map(|p|p.records.into_iter().filter(|r|r.kind=="research_artifact").collect::<Vec<_>>()).unwrap_or_default() key=|r|(r.id.clone(),r.revision) children=move|record|{
        let project=record.project_id.clone();let reference=ObjectRef{id:record.id.clone(),revision:record.revision};let directory=record.body["directory"].as_str().unwrap_or("").to_owned();let files=record.body["manifest"]["files"].as_array().map(|items|items.len()).unwrap_or(0);let valid=record.body["validation"]["passed"].as_bool().unwrap_or(false);view!{<div class="file-row mt-16"><Icon name="folder"/><div><strong>{format!("机器可读 Artifact · {} 个文件",files)}</strong><small>{directory}</small><small>{if valid{"校验通过"}else{"校验未通过"}}</small></div><button class="button" on:click=move |_|{let project=project.clone();let reference=reference.clone();spawn_local(async move{if let Err(e)=api::invoke::<()>("open_research_artifact",&json!({"projectId":project,"reference":reference})).await{ui.error.set(e)}});}>"打开 PAPER.md"</button></div>}
    }/></div></section>
    <Show when=move||ui.pro_mode.get() fallback=||view!{
        <details>
            <summary>"查看导出记录与历史资料"</summary>
            <div class="mt-12"><RecordsView kinds=vec![("research_package","成果导出"),("research_artifact","Markdown 稿件")]/></div>
        </details>
    }>
        <IntegrityPanel/>
        <RecordsView kinds=vec![("research_package","成果导出"),("research_artifact","机器可读 Artifact"),("final_validation","最终复核"),("failure_report","失败记录")]/>
    </Show></div>}
}

fn pretty_record(value: &Value) -> String {
    value
        .get("markdown")
        .and_then(Value::as_str)
        .or_else(|| value.get("text").and_then(Value::as_str))
        .map(Into::into)
        .unwrap_or_else(|| serde_json::to_string_pretty(value).unwrap_or_default())
}
fn record_preview(value: &Value) -> String {
    value
        .get("summary")
        .and_then(Value::as_str)
        .or_else(|| value.get("understanding").and_then(Value::as_str))
        .or_else(|| value.get("text").and_then(Value::as_str))
        .unwrap_or("查看完整内容、来源与执行记录")
        .chars()
        .take(140)
        .collect()
}

#[component]
fn Commands() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let input_ref = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        if let Some(input) = input_ref.get() {
            let _ = input.focus();
        }
    });
    let actions: [(&str, &str, &str, &str); 5] = [
        ("create", "新建科研项目", "plus", "新建"),
        ("toggle-pro", "切换简洁版 / 专业模式", "settings", "模式"),
        ("toggle-side", "折叠 / 展开左侧导航", "menu", "Ctrl+Shift+S"),
        ("toggle-chat", "折叠 / 展开研究助手", "idea", "Ctrl+Shift+A"),
        ("toggle-theme", "切换明暗主题", "moon", "主题"),
    ];
    view! {
        <input node_ref=input_ref class="command-input" aria-label="搜索页面" autofocus placeholder="搜索页面或快捷操作…" prop:value=move||ui.command_query.get() on:input=move|e|ui.command_query.set(event_target_value(&e))/>
        <div class="command-section-label">"快捷操作"</div>
        {move||{
            let q = ui.command_query.get();
            actions.iter().filter(|a|q.is_empty()||a.1.contains(&q)||a.0.contains(&q)).map(|(id,label,icon,hint)|{
                let id=*id;
                view!{<button class="command-result" on:click=move |_|{
                    ui.modal.set(String::new());
                    match id {
                        "create" => ui.modal.set("create".into()),
                        "toggle-pro" => {
                            let next = !ui.pro_mode.get_untracked();
                            ui.set_pro_mode(next);
                        }
                        "toggle-side" => ui.toggle_sidebar(),
                        "toggle-chat" => ui.toggle_chat(),
                        "toggle-theme" => {
                            let mut settings = ui.settings.get_untracked();
                            settings.theme = if settings.theme == "dark" { "light" } else { "dark" }.into();
                            spawn_local(async move {
                                match api::rpc(Command::SaveSettings { settings }).await {
                                    Ok(settings) => ui.settings.set(settings),
                                    Err(e) => ui.error.set(e),
                                }
                            });
                        }
                        _ => {}
                    }
                }><Icon name=*icon/><span>{*label}</span><kbd class="command-hint">{*hint}</kbd></button>}
            }).collect_view()
        }}
        <div class="command-section-label">"页面跳转"</div>
        {move||{
            let q = ui.command_query.get();
            let pro = ui.pro_mode.get();
            PAGES.iter().filter(|p|(pro || !is_pro_only_page(p.0)) && (q.is_empty()||p.1.contains(&q)||p.0.contains(&q))).map(|(id,label,icon)|{
                let id=*id;
                view!{<button class="command-result" on:click=move |_|{ui.navigate(id);ui.modal.set(String::new());}><Icon name=*icon/><span>{*label}</span></button>}
            }).collect_view()
        }}
    }
}

#[component]
fn Chat() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let draft = RwSignal::new(String::new());
    let sending = RwSignal::new(false);
    let retry_id = RwSignal::new(None::<String>);
    let input_ref = NodeRef::<leptos::html::Textarea>::new();
    Effect::new(move |_| {
        let id = ui.selected.get();
        draft.set(api::local_get(&format!("draft-{id}")).unwrap_or_default());
        retry_id.set(None);
    });
    Effect::new(move |_| {
        if let Some(prompt) = ui.chat_prefill.get() {
            let id = ui.selected.get_untracked();
            draft.set(prompt.clone());
            retry_id.set(None);
            if !id.is_empty() {
                api::local_set(&format!("draft-{id}"), &prompt);
            }
            ui.chat_prefill.set(None);
            if let Some(el) = input_ref.get_untracked() {
                let _ = el.focus();
            }
        }
    });
    let page_recipes = Memo::new(move |_| -> Vec<(&'static str, &'static str)> {
        match ui.page.get().as_str() {
            "papers" => vec![
                ("横向对比文献", "请基于当前项目文献库与精读批注，按「问题/方法取舍/隐含假设与局限/最强基线」生成横向对比，并标出证据缺口。"),
                ("提炼共同瓶颈", "请从我已保存的文献与批注中提炼 2-3 个尚未解决的共同技术瓶颈，只引用真实记录。"),
                ("起草 Related Work", "请仅基于当前项目已保存的真实文献起草一段 Related Work 综述，按方法演进对比，不编造引用。"),
            ],
            "ideas" => vec![
                ("犀利批判选题", "请从第一性原理犀利审视我当前的选题假设：分别评估思路合理性、最近邻重合度与真实新增价值，区分已有证据/合理推测/待验证假设。"),
                ("设计最小诊断", "请为当前选题设计一个最小成本诊断实验（区分竞争假设），写明最强可比基线、继续信号和放弃信号。"),
                ("核查近邻重合", "结合当前文献库，指出我的假设与最接近工作在核心机制上的重合与差异。"),
            ],
            "reports" => vec![
                ("核对论证缺口", "请通读当前项目的文献矩阵、批注与假设卡，找出支撑论点最薄弱的 3 处证据或基线缺口。"),
                ("提炼摘要与贡献", "请基于已有真实记录整理一段结构化论文摘要草稿（背景-瓶颈-核心机制-预期验证），不夸大未完成的实验。"),
                ("当前进度", "当前进度"),
            ],
            _ => vec![
                ("梳理下一步", "请结合当前项目的文献、批注与假设卡，给我最聚焦的下一步科研行动建议（按投入产出比排序）。"),
                ("诊断证据缺口", "当前研究在文献对比、最强基线和可证伪假设上还缺少哪些关键证据？"),
                ("当前进度", "当前进度"),
            ],
        }
    });
    let send = move || {
        if sending.get_untracked()
            || draft.get_untracked().trim().is_empty()
            || ui.selected.get_untracked().is_empty()
        {
            return;
        }
        let project_id = ui.selected.get_untracked();
        let content = draft.get_untracked();
        let request = retry_id.get_untracked().unwrap_or_else(new_id);
        retry_id.set(Some(request.clone()));
        sending.set(true);
        ui.stream.set(String::new());
        let stage = ui.project.get_untracked().map(|p| p.run.stage);
        spawn_local(async move {
            match api::rpc_with_id::<CommandReceipt>(
                Command::SendMessage {
                    project_id: project_id.clone(),
                    content,
                    stage,
                    attachments: vec![],
                },
                request,
            )
            .await
            {
                Ok(_) => {
                    api::local_set(&format!("draft-{project_id}"), "");
                    if ui.selected.get_untracked() == project_id {
                        draft.set(String::new());
                        retry_id.set(None);
                    }
                    ui.refresh();
                }
                Err(e) => ui.error.set(e),
            }
            sending.set(false);
        });
    };
    view! {<aside class="chat" prop:inert=move||ui.chat_collapsed.get() aria-label="项目研究助手"><div class="pane-edge chat-edge" data-edge="chat" role="separator" aria-orientation="vertical" aria-label="调整右侧研究助手宽度" tabindex="0" title="拖动或使用方向键调整助手宽度，双击/Home 重置"></div><div class="chat-head"><div class="chat-title"><Icon name="idea"/><div><h2>"研究助手"</h2><p>"关联文献矩阵、批注与假设卡"</p></div></div><span class="tag neutral">"Copilot"</span></div><div class="chat-body">
        <div class="chat-context"><span class="dot"></span>{move||ui.project.get().map(|p|format!("{} · 修订 {}",p.run.stage.label(),p.project.revision)).unwrap_or_else(||"创建或打开项目后开始讨论".into())}</div>
        <For each=move||ui.project.get().map(|p|p.messages).unwrap_or_default() key=|m|(m.id.clone(),m.state.clone()) children=move|message|view!{
            <article class="message" class:from-user=message.role=="user"><div class="speaker"><span class="avatar" class:user=message.role=="user">{if message.role=="user"{"你"}else{"H"}}</span>{if message.role=="user"{"研究者"}else{"研究助手"}}</div><crate::chat_sources::ChatContent content=message.content/><span class="small muted">{match message.state.as_str(){"queued"=>"消息已受理","historical"=>"历史修订下的回复","interrupted"=>"回复中断，其余内容待核对",_=>""}}</span></article>
        }/>
        <Show when=move||!ui.stream.get().is_empty()><article class="message"><div class="speaker"><span class="avatar">"H"</span>"正在生成"</div><p class="preserve-lines">{move||ui.stream.get()}</p><span class="small muted">"以保存后的任务回执为准"</span></article></Show>
    </div><form class="chat-compose" on:submit=move|e|{e.prevent_default();send();}><div class="suggestions">{move||page_recipes.get().into_iter().map(|(label, prompt)| view! {
        <button type="button" on:click=move |_| {
            draft.set(prompt.into());
            if let Some(el) = input_ref.get_untracked() { let _ = el.focus(); }
        }>{label}</button>
    }).collect_view()}</div><div class="compose-box"><label class="sr-only" for="chat-input">"项目消息"</label><textarea node_ref=input_ref id="chat-input" rows="3" placeholder="补充想法，或点击上方科研指令…" disabled=move||ui.selected.get().is_empty() prop:value=move||draft.get() on:input=move|e|{let value=event_target_value(&e);draft.set(value.clone());retry_id.set(None);api::local_set(&format!("draft-{}",ui.selected.get_untracked()),&value);} on:keydown=move|event|{if event.key()=="Enter"&&!event.shift_key()&&!event.is_composing(){event.prevent_default();send();}}/>
        <div class="compose-toolbar"><span>"Enter 发送 · Shift Enter 换行"</span><button type="submit" aria-label="发送消息" disabled=move||sending.get()||draft.get().trim().is_empty()><Icon name="send"/></button></div></div><p class="compose-footnote">"结论关联真实证据，拒绝伪造文献与结果"</p></form></aside>}
}
