use crate::api;
use crate::app::{Icon, Ui};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local};
use serde::Deserialize;
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

/// 打开内置阅读器的请求：证据定位、论文列表「阅读」按钮共用。
#[derive(Clone, Debug, PartialEq)]
pub struct ReaderRequest {
    pub project_id: String,
    pub artifact_id: String,
    pub page: u32,
}

#[derive(Clone, Debug, PartialEq)]
struct SelectionMenu {
    x: f64,
    y: f64,
    quote: String,
    rect: [f32; 4],
}

#[derive(Clone, Debug, PartialEq)]
struct NoteDraft {
    quote: String,
    rect: [f32; 4],
    x: f64,
    y: f64,
}

#[derive(Clone, Debug, PartialEq)]
struct Translation {
    quote: String,
    text: String,
    model: String,
    route: String,
    page: u32,
    rect: [f32; 4],
}

#[derive(Deserialize)]
struct RenderInfo {
    width: f64,
    height: f64,
    #[allow(dead_code)]
    viewport: [f64; 4],
}

/// 高亮配色：默认黄 + 红/绿两色。
const HIGHLIGHT_COLORS: [(&str, &str); 3] = [
    ("#ffe08a", "黄色高亮"),
    ("#ff9a9a", "红色高亮"),
    ("#b7e4b0", "绿色高亮"),
];

#[wasm_bindgen(
    inline_js = "export function haoPdfBeginSession(){if(!window.HaoPdf)return 0;return window.HaoPdf.beginSession()} export async function haoPdfLoad(b64,sid){if(!window.HaoPdf)throw new Error('PDF 阅读组件未加载');return window.HaoPdf.load(b64,sid)} export async function haoPdfRender(canvas,page,scale,sid){return window.HaoPdf.render(canvas,page,scale,sid)} export async function haoPdfRenderText(div,page,scale,sid){return window.HaoPdf.renderTextLayer(div,page,scale,sid)} export async function haoPdfClose(sid){if(!window.HaoPdf)return;return window.HaoPdf.close(sid)} export function haoPdfClear(container){return window.HaoPdf.clear(container)} export function haoPdfReadSelection(){return window.HaoPdf.readSelection()} export function haoPdfRectFromSelection(pageEl){return window.HaoPdf.rectFromSelection(pageEl)} export function haoPdfPositionPopover(el,x,y){if(window.HaoPdf&&window.HaoPdf.positionPopover)window.HaoPdf.positionPopover(el,x,y)}"
)]
extern "C" {
    fn haoPdfBeginSession() -> u32;
    #[wasm_bindgen(catch)]
    async fn haoPdfLoad(b64: &str, sid: u32) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn haoPdfRender(
        canvas: &JsValue,
        page: u32,
        scale: f64,
        sid: u32,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn haoPdfRenderText(
        div: &JsValue,
        page: u32,
        scale: f64,
        sid: u32,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn haoPdfClose(sid: u32) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    fn haoPdfClear(container: &JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    fn haoPdfReadSelection() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    fn haoPdfRectFromSelection(page_el: &JsValue) -> Result<JsValue, JsValue>;
    fn haoPdfPositionPopover(el: &JsValue, x: f64, y: f64);
}

fn js_error(e: JsValue) -> String {
    e.as_string().unwrap_or_else(|| "PDF 阅读组件异常".into())
}

fn clear_selection() {
    if let Some(window) = web_sys::window() {
        if let Ok(Some(selection)) = window.get_selection() {
            let _ = selection.remove_all_ranges();
        }
    }
}

/// 跳页并短暂强调对应批注矩形。
fn jump_to(annotation: &Annotation, page: RwSignal<u32>, flash: RwSignal<Option<[f32; 4]>>) {
    page.set(annotation.page);
    flash.set(Some(annotation.rect));
    let rect = annotation.rect;
    spawn_local(async move {
        gloo_timers::future::TimeoutFuture::new(1600).await;
        flash.update(|f| {
            if *f == Some(rect) {
                *f = None;
            }
        });
    });
}

/// 内置 PDF 阅读器：左画布 + 右批注侧栏，支持划选高亮/批注/翻译。
#[component]
pub fn PdfReader(project_id: String, artifact_id: String, initial_page: u32) -> impl IntoView {
    let ui = expect_context::<Ui>();
    let project = StoredValue::new(project_id);
    let artifact = StoredValue::new(artifact_id);
    let loading = RwSignal::new(true);
    let loaded = RwSignal::new(false);
    let total = RwSignal::new(0u32);
    let page = RwSignal::new(1u32);
    let zoom = RwSignal::new(1.2f64);
    let render_size = RwSignal::new(None::<(f64, f64)>);
    let render_gen = RwSignal::new(0u64);
    let annotations = RwSignal::new(Vec::<Annotation>::new());
    let visible_annotations = Memo::new(move |_| {
        annotations
            .get()
            .into_iter()
            .filter(|a| !a.deleted)
            .collect::<Vec<_>>()
    });
    let menu = RwSignal::new(None::<SelectionMenu>);
    let note = RwSignal::new(None::<NoteDraft>);
    let note_text = RwSignal::new(String::new());
    let translating = RwSignal::new(false);
    let translation = RwSignal::new(None::<Translation>);
    let flash = RwSignal::new(None::<[f32; 4]>);
    let reader_error = RwSignal::new(String::new());
    let page_el = NodeRef::<leptos::html::Div>::new();
    let canvas_el = NodeRef::<leptos::html::Canvas>::new();
    let text_el = NodeRef::<leptos::html::Div>::new();
    // node_ref= 属性会移动原件，闭包各自持有克隆。
    let page_el_mouse = page_el.clone();
    let page_el_render = page_el.clone();
    let canvas_el_render = canvas_el.clone();
    let text_el_render = text_el.clone();

    // 阅读器内的失败既要浮层内可见，也写入全局错误（关闭后仍可回看）。
    let report_error = move |message: String| {
        reader_error.set(message.clone());
        ui.error.set(message);
    };

    let reload = move || {
        let project_id = project.get_value();
        let paper_id = artifact.get_value();
        spawn_local(async move {
            match api::rpc::<Vec<Annotation>>(Command::AnnotationList {
                project_id,
                paper_id,
            })
            .await
            {
                Ok(list) => annotations.set(list),
                Err(e) => report_error(e),
            }
        });
    };

    let add_highlight = move |m: SelectionMenu, color: &'static str| {
        let project_id = project.get_value();
        let paper_id = artifact.get_value();
        let page_number = page.get_untracked();
        spawn_local(async move {
            match api::rpc::<Annotation>(Command::AnnotationAdd {
                project_id,
                paper_id,
                page: page_number,
                rect: m.rect,
                quote: m.quote,
                text: String::new(),
                color: color.to_string(),
            })
            .await
            {
                Ok(_) => reload(),
                Err(e) => report_error(e),
            }
        });
        menu.set(None);
        clear_selection();
    };

    let open_note = move |m: SelectionMenu| {
        note_text.set(String::new());
        note.set(Some(NoteDraft {
            quote: m.quote,
            rect: m.rect,
            x: m.x,
            y: m.y,
        }));
        menu.set(None);
    };

    let save_note = move |n: NoteDraft| {
        let text = note_text.get_untracked().trim().to_string();
        if text.is_empty() {
            reader_error.set("批注内容不能为空".into());
            return;
        }
        let project_id = project.get_value();
        let paper_id = artifact.get_value();
        let page_number = page.get_untracked();
        spawn_local(async move {
            match api::rpc::<Annotation>(Command::AnnotationAdd {
                project_id,
                paper_id,
                page: page_number,
                rect: n.rect,
                quote: n.quote,
                text,
                color: "#ffe08a".to_string(),
            })
            .await
            {
                Ok(_) => reload(),
                Err(e) => report_error(e),
            }
        });
        note.set(None);
        clear_selection();
    };

    let translate = move |m: SelectionMenu| {
        translating.set(true);
        menu.set(None);
        let project_id = project.get_value();
        let page_number = page.get_untracked();
        spawn_local(async move {
            match api::rpc::<Value>(Command::TranslateText {
                project_id: Some(project_id),
                text: m.quote.clone(),
                target: "中文".into(),
            })
            .await
            {
                Ok(value) => translation.set(Some(Translation {
                    quote: m.quote.clone(),
                    text: value["translation"].as_str().unwrap_or_default().to_owned(),
                    model: value["model"].as_str().unwrap_or_default().to_owned(),
                    route: value["route"].as_str().unwrap_or_default().to_owned(),
                    page: page_number,
                    rect: m.rect,
                })),
                Err(e) => report_error(e),
            }
            translating.set(false);
        });
    };

    let pin = move |t: Translation| {
        let project_id = project.get_value();
        let paper_id = artifact.get_value();
        spawn_local(async move {
            match api::rpc::<Annotation>(Command::AnnotationAdd {
                project_id,
                paper_id,
                page: t.page,
                rect: t.rect,
                quote: t.quote,
                text: t.text,
                color: "#d8ecff".to_string(),
            })
            .await
            {
                Ok(_) => {
                    ui.notice.set("译文已钉为批注".into());
                    reload();
                }
                Err(e) => report_error(e),
            }
        });
        translation.set(None);
    };

    let on_mouseup = move |ev: web_sys::MouseEvent| {
        let Some(page_div) = page_el_mouse.get() else {
            return;
        };
        let quote = haoPdfReadSelection()
            .ok()
            .and_then(|v| v.as_string())
            .unwrap_or_default();
        let quote = quote.trim().to_string();
        if quote.is_empty() {
            menu.set(None);
            return;
        }
        let page_js: JsValue = page_div.clone().into();
        let rect = haoPdfRectFromSelection(&page_js)
            .ok()
            .and_then(|v| serde_wasm_bindgen::from_value::<Vec<f64>>(v).ok())
            .and_then(|v| {
                if v.len() == 4 {
                    Some([v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32])
                } else {
                    None
                }
            });
        let Some(rect) = rect else {
            menu.set(None);
            return;
        };
        let (vw, vh) = web_sys::window()
            .map(|w| {
                (
                    w.inner_width()
                        .ok()
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1280.0),
                    w.inner_height()
                        .ok()
                        .and_then(|v| v.as_f64())
                        .unwrap_or(800.0),
                )
            })
            .unwrap_or((1280.0, 800.0));
        let raw_x = ev.client_x() as f64;
        let raw_y = ev.client_y() as f64;
        // 按浮层尺寸预留边距，靠近右侧/底部时自动收紧或向上展开
        let x = raw_x.clamp(12.0, (vw - 332.0).max(12.0));
        let y = if raw_y + 180.0 > vh {
            (raw_y - 68.0).clamp(12.0, (vh - 180.0).max(12.0))
        } else {
            raw_y.clamp(12.0, (vh - 64.0).max(12.0))
        };
        menu.set(Some(SelectionMenu { x, y, quote, rect }));
    };

    let session_id = haoPdfBeginSession();
    let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let menu_el = NodeRef::<leptos::html::Div>::new();
    let note_el = NodeRef::<leptos::html::Div>::new();

    // 浮层挂载或尺寸变化时按实际宽高钳制到视口内
    Effect::new(move |_| {
        if let Some(m) = menu.get() {
            if let Some(el) = menu_el.get() {
                haoPdfPositionPopover(&JsValue::from(el), m.x, m.y);
            }
        }
    });
    Effect::new(move |_| {
        if let Some(n) = note.get() {
            if let Some(el) = note_el.get() {
                haoPdfPositionPopover(&JsValue::from(el), n.x, n.y);
            }
        }
    });

    // 打开后取 PDF 字节并加载 pdfjs（读文件前已分配 session_id，关旧开新互不抢占）。
    let alive_load = alive.clone();
    Effect::new(move |_| {
        let project_id = project.get_value();
        let artifact_id = artifact.get_value();
        let alive_flag = alive_load.clone();
        spawn_local(async move {
            match api::invoke::<String>(
                "read_artifact_bytes",
                &json!({"projectId": project_id, "artifactId": artifact_id}),
            )
            .await
            {
                Ok(b64) => {
                    if !alive_flag.load(std::sync::atomic::Ordering::Relaxed) {
                        return;
                    }
                    match haoPdfLoad(&b64, session_id).await {
                        Ok(value) => {
                            if !alive_flag.load(std::sync::atomic::Ordering::Relaxed) {
                                return;
                            }
                            let count = value.as_f64().unwrap_or(0.0) as u32;
                            if count > 0 {
                                total.set(count);
                                loaded.set(true);
                                page.set(initial_page.clamp(1, count.max(1)));
                            }
                        }
                        Err(e) => {
                            if alive_flag.load(std::sync::atomic::Ordering::Relaxed) {
                                reader_error.set(js_error(e));
                            }
                        }
                    }
                }
                Err(e) => {
                    if alive_flag.load(std::sync::atomic::Ordering::Relaxed) {
                        reader_error.set(e);
                    }
                }
            }
            if alive_flag.load(std::sync::atomic::Ordering::Relaxed) {
                loading.set(false);
            }
        });
    });

    // 页码/缩放变化 → 重绘画布与文本层（携带 session_id，JS 侧同时校验 renderSeq）。
    let alive_render = alive.clone();
    Effect::new(move |_| {
        if !loaded.get() {
            return;
        }
        let current = page.get();
        let scale = zoom.get();
        let Some(canvas) = canvas_el_render.get() else {
            return;
        };
        let Some(text_div) = text_el_render.get() else {
            return;
        };
        let Some(page_div) = page_el_render.get() else {
            return;
        };
        let container: JsValue = page_div.clone().into();
        let _ = haoPdfClear(&container);
        let generation = render_gen.get_untracked() + 1;
        render_gen.set(generation);
        let alive_flag = alive_render.clone();
        spawn_local(async move {
            let canvas_js: JsValue = canvas.clone().into();
            match haoPdfRender(&canvas_js, current, scale, session_id).await {
                Ok(value) if value.is_null() || value.is_undefined() => {
                    return;
                }
                Ok(value) => {
                    if !alive_flag.load(std::sync::atomic::Ordering::Relaxed)
                        || render_gen.get_untracked() != generation
                    {
                        return;
                    }
                    match serde_wasm_bindgen::from_value::<RenderInfo>(value) {
                        Ok(info) => render_size.set(Some((info.width, info.height))),
                        Err(e) => reader_error.set(format!("渲染结果解析失败：{e}")),
                    }
                }
                Err(e) => {
                    if alive_flag.load(std::sync::atomic::Ordering::Relaxed)
                        && render_gen.get_untracked() == generation
                    {
                        reader_error.set(js_error(e));
                    }
                    return;
                }
            }
            if !alive_flag.load(std::sync::atomic::Ordering::Relaxed)
                || render_gen.get_untracked() != generation
            {
                return;
            }
            let text_js: JsValue = text_div.clone().into();
            if let Err(e) = haoPdfRenderText(&text_js, current, scale, session_id).await {
                if alive_flag.load(std::sync::atomic::Ordering::Relaxed)
                    && render_gen.get_untracked() == generation
                {
                    reader_error.set(js_error(e));
                }
            }
        });
    });

    // 加载完成后拉取批注列表。
    Effect::new(move |_| {
        if loaded.get() {
            reload();
        }
    });

    let alive_close = alive.clone();
    on_cleanup(move || {
        alive_close.store(false, std::sync::atomic::Ordering::Relaxed);
        spawn_local(async move {
            let _ = haoPdfClose(session_id).await;
        });
    });

    view! {
        <div class="modal-backdrop" style:z-index="100" on:click=move |_| ui.reader.set(None)>
            <section class="app-dialog pdf-reader" role="dialog" aria-modal="true" aria-label="论文阅读" on:click=|e| e.stop_propagation()>
                <div class="dialog-header">
                    <div>
                        <h2>"论文阅读"</h2>
                        <span class="small muted mono">{artifact.get_value()}</span>
                    </div>
                    <button class="icon-button" aria-label="关闭阅读器" on:click=move |_| ui.reader.set(None) autofocus><Icon name="close"/></button>
                </div>
                <div class="dialog-content">
                    <Show when=move||!reader_error.get().is_empty()>
                        <div class="alert error hp-reader-alert"><Icon name="info"/><span>{move||reader_error.get()}</span><button class="text-link" on:click=move |_| reader_error.set(String::new())>"关闭"</button></div>
                    </Show>
                    <div class="hp-reader-body">
                        <div class="hp-main">
                            <div class="hp-toolbar">
                                <button class="button" disabled=move||page.get()<=1 on:click=move |_| page.update(|p| *p = p.saturating_sub(1).max(1))>"‹ 上一页"</button>
                                <input type="number" class="hp-page-input" aria-label="页码" min="1" prop:value=move||page.get().to_string() on:change=move |ev| {
                                    let value = event_target_value(&ev);
                                    if let Ok(n) = value.parse::<u32>() {
                                        let limit = total.get_untracked().max(1);
                                        page.set(n.clamp(1, limit));
                                    }
                                }/>
                                <span class="small muted">{move||format!("/ {}", total.get().max(1))}</span>
                                <button class="button" disabled=move||page.get()>=total.get().max(1) on:click=move |_| page.update(|p| { let limit = total.get_untracked().max(1); *p = (*p + 1).min(limit); })>"下一页 ›"</button>
                                <span class="hp-sep"></span>
                                <button class="button" aria-label="缩小" disabled=move||zoom.get()<=0.6 on:click=move |_| zoom.update(|z| *z = (*z - 0.25).max(0.6))>"−"</button>
                                <span class="small muted mono">{move||format!("{:.0}%", zoom.get() * 100.0)}</span>
                                <button class="button" aria-label="放大" disabled=move||zoom.get()>=2.5 on:click=move |_| zoom.update(|z| *z = (*z + 0.25).min(2.5))>"＋"</button>
                                <button class="button quiet" on:click=move |_| zoom.set(1.2)>"适应"</button>
                            </div>
                            <div class="hp-viewport">
                                <Show when=move||loading.get()>
                                    <div class="hp-loading"><span class="empty-note">"正在加载论文…"</span></div>
                                </Show>
                                <div class="hp-page" node_ref=page_el on:mouseup=on_mouseup
                                    style:width=move||render_size.get().map(|(w, _)| format!("{w}px")).unwrap_or_default()
                                    style:height=move||render_size.get().map(|(_, h)| format!("{h}px")).unwrap_or_default()>
                                    <canvas node_ref=canvas_el></canvas>
                                    <div class="hp-text-layer" node_ref=text_el></div>
                                    <div class="hp-highlights">
                                        {move || {
                                            let current = page.get();
                                            annotations.get().into_iter()
                                                .filter(|a| !a.deleted && a.page == current)
                                                .map(|a| {
                                                    let [x, y, w, h] = a.rect;
                                                    view! {
                                                        <div class="hp-hl"
                                                            style:left=format!("{}%", x * 100.0)
                                                            style:top=format!("{}%", y * 100.0)
                                                            style:width=format!("{}%", w * 100.0)
                                                            style:height=format!("{}%", h * 100.0)
                                                            style:background-color=a.color></div>
                                                    }.into_any()
                                                })
                                                .collect_view()
                                        }}
                                        {move || flash.get().map(|[x, y, w, h]| view! {
                                            <div class="hp-hl hp-flash"
                                                style:left=format!("{}%", x * 100.0)
                                                style:top=format!("{}%", y * 100.0)
                                                style:width=format!("{}%", w * 100.0)
                                                style:height=format!("{}%", h * 100.0)></div>
                                        })}
                                    </div>
                                </div>
                            </div>
                        </div>
                        <aside class="hp-sidebar">
                            <div class="hp-sidebar-head">
                                <h3>"批注"</h3>
                                <span class="small muted">{move||format!("{} 条", visible_annotations.get().len())}</span>
                            </div>
                            <div class="hp-annotations">
                                <Show when=move||!visible_annotations.get().is_empty() fallback=||view!{<p class="empty-note">"在左侧划选文字，可高亮、写批注或翻译"</p>}>
                                    <For each=move||visible_annotations.get() key=|a|a.id.clone() children=move|annotation|{
                                        let jump_annotation = annotation.clone();
                                        let delete_id = annotation.id.clone();
                                        let quote = annotation.quote.clone();
                                        let text = annotation.text.clone();
                                        let color = annotation.color.clone();
                                        let page_number = annotation.page;
                                        let quote_when = quote.clone();
                                        let text_when = text.clone();
                                        let q_ask = quote.clone();
                                        let t_ask = text.clone();
                                        let q_lim = quote.clone();
                                        let t_lim = text.clone();
                                        view! {
                                            <div class="hp-anno" on:click=move |_| jump_to(&jump_annotation, page, flash)>
                                                <div class="hp-anno-meta">
                                                    <span class="hp-color-dot" style:background-color=color.clone()></span>
                                                    <span>{format!("第 {} 页", page_number)}</span>
                                                    <span style="margin-left:auto" class="hp-anno-actions">
                                                        <button class="text-link" on:click=move |ev| {
                                                            ev.stop_propagation();
                                                            ui.reader.set(None);
                                                            ui.ask_assistant(format!("请解读我在当前 PDF 第 {page_number} 页的批注：\n原文：{q_ask}\n批注：{t_ask}\n\n请指出隐含前提、方法取舍或潜在改进切入点。"));
                                                        }>"问助手"</button>
                                                        <button class="text-link" on:click=move |ev| {
                                                            ev.stop_propagation();
                                                            let project_id = project.get_value();
                                                            let desc = if t_lim.is_empty() { q_lim.clone() } else { t_lim.clone() };
                                                            let title = format!("PDF 第 {page_number} 页瓶颈：{}", desc.chars().take(36).collect::<String>());
                                                            let body = json!({
                                                                "bottleneck": desc,
                                                                "affected_methods": artifact.get_value(),
                                                                "evidence_quote": q_lim,
                                                            });
                                                            spawn_local(async move {
                                                                match api::rpc::<Record>(Command::SaveWorkflowCard {
                                                                    project_id,
                                                                    kind: "research_limitation".into(),
                                                                    record_id: None,
                                                                    title,
                                                                    body,
                                                                    source_refs: vec![],
                                                                }).await {
                                                                    Ok(_) => { ui.notice.set("已从 PDF 批注沉淀为「选题思路」中的研究瓶颈".into()); ui.refresh(); }
                                                                    Err(e) => report_error(e),
                                                                }
                                                            });
                                                        }>"记瓶颈"</button>
                                                        <button class="text-link" aria-label="删除批注" on:click=move |ev| {
                                                            ev.stop_propagation();
                                                            let id = delete_id.clone();
                                                            let project_id = project.get_value();
                                                            spawn_local(async move {
                                                                match api::rpc::<Value>(Command::AnnotationDelete { project_id, annotation_id: id }).await {
                                                                    Ok(_) => reload(),
                                                                    Err(e) => report_error(e),
                                                                }
                                                            });
                                                        }>"删除"</button>
                                                    </span>
                                                </div>
                                                <Show when=move||!quote_when.is_empty()><p class="hp-anno-quote">{quote.clone()}</p></Show>
                                                <Show when=move||!text_when.is_empty()><p class="hp-anno-text">{text.clone()}</p></Show>
                                            </div>
                                        }
                                    }/>
                                </Show>
                            </div>
                        </aside>
                    </div>
                </div>
                <Show when=move||menu.get().is_some()>
                    {move || menu.get().map(|m| {
                        let x = m.x;
                        let y = m.y;
                        let note_m = m.clone();
                        let translate_m = m.clone();
                        let ask_quote = m.quote.clone();
                        view! {
                            <div class="hp-menu" node_ref=menu_el style:left=format!("{}px", x) style:top=format!("{}px", y)>
                                {HIGHLIGHT_COLORS.into_iter().map(|(color, title)| {
                                    let mm = m.clone();
                                    view! {
                                        <button class="hp-swatch" aria-label=title title=title style:background-color=color on:click=move |_| add_highlight(mm.clone(), color)></button>
                                    }.into_any()
                                }).collect_view()}
                                <span class="hp-menu-sep"></span>
                                <button class="button" on:click=move |_| open_note(note_m.clone())>"批注"</button>
                                <button class="button" disabled=move||translating.get() on:click=move |_| translate(translate_m.clone())>"翻译"</button>
                                <button class="button" on:click=move |_| {
                                    let p = page.get_untracked();
                                    menu.set(None);
                                    clear_selection();
                                    ui.reader.set(None);
                                    ui.ask_assistant(format!("请深入解读我在论文第 {p} 页选中的这段原文：\n「{ask_quote}」\n\n请用通俗直观的方式解释核心机制，并指出它依赖的隐含前提或局限。"));
                                }>"问助手"</button>
                            </div>
                        }
                    })}
                </Show>
                <Show when=move||note.get().is_some()>
                    {move || note.get().map(|n| {
                        let x = n.x;
                        let y = n.y;
                        let save_n = n.clone();
                        view! {
                            <div class="hp-note" node_ref=note_el style:left=format!("{}px", x) style:top=format!("{}px", y)>
                                <textarea aria-label="批注内容" placeholder="写下批注…" prop:value=move||note_text.get() on:input=move|e|note_text.set(event_target_value(&e))></textarea>
                                <div class="button-row">
                                    <button class="button primary" on:click=move |_| save_note(save_n.clone())>"保存批注"</button>
                                    <button class="button quiet" on:click=move |_| note.set(None)>"取消"</button>
                                </div>
                            </div>
                        }
                    })}
                </Show>
                <Show when=move||translating.get()||translation.get().is_some()>
                    <div class="hp-translate">
                        <div class="hp-translate-head">
                            <h3>{move||if translating.get(){"正在翻译"}else{"翻译结果"}}</h3>
                            <button class="icon-button" aria-label="关闭翻译" on:click=move |_| translation.set(None)><Icon name="close"/></button>
                        </div>
                        {move || if let Some(t) = translation.get() {
                            view! {
                                <blockquote>{t.quote.clone()}</blockquote>
                                <p class="hp-translate-body">{t.text.clone()}</p>
                                <p class="small muted">{format!("模型 {} · 路由 {}", t.model, t.route)}</p>
                                <div class="button-row">
                                    <button class="button primary" on:click=move |_| pin(t.clone())>"钉为批注"</button>
                                    <button class="button quiet" on:click=move |_| translation.set(None)>"关闭"</button>
                                </div>
                            }.into_any()
                        } else {
                            view! {<p class="small muted">"正在翻译所选文本…"</p>}.into_any()
                        }}
                    </div>
                </Show>
            </section>
        </div>
    }
}
