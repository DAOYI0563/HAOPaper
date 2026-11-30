use crate::{
    api,
    app::{Icon, Ui},
    reader::ReaderRequest,
};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(
    inline_js = "export async function copyToClipboard(text){if(navigator.clipboard&&navigator.clipboard.writeText){await navigator.clipboard.writeText(text);return true;}const ta=document.createElement('textarea');ta.value=text;ta.style.position='fixed';ta.style.opacity='0';document.body.appendChild(ta);ta.select();const ok=document.execCommand('copy');ta.remove();if(!ok)throw new Error('剪贴板写入失败');return true;}"
)]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn copyToClipboard(text: &str) -> Result<JsValue, JsValue>;
}

fn collapse_latest(records: Vec<Record>) -> Vec<Record> {
    let mut map: BTreeMap<String, Record> = BTreeMap::new();
    for r in records {
        match map.get(&r.id) {
            Some(cur) if cur.revision > r.revision => {}
            _ => {
                map.insert(r.id.clone(), r);
            }
        }
    }
    let mut out: Vec<Record> = map
        .into_values()
        .filter(|r| {
            r.applicability != Applicability::Superseded
                && r.body.get("deleted").and_then(Value::as_bool) != Some(true)
        })
        .collect();
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    out
}

fn str_at<'a>(val: &'a Value, keys: &[&str]) -> &'a str {
    for k in keys {
        if let Some(s) = val.get(*k).and_then(Value::as_str) {
            let t = s.trim();
            if !t.is_empty() {
                return t;
            }
        }
    }
    ""
}

fn decision_badge(code: &str) -> (&'static str, &'static str) {
    match code {
        "keep" => ("保留精读", "tag live"),
        "baseline" => ("核心基线", "tag"),
        "maybe" => ("待定", "tag amber"),
        "skip" => ("排除", "tag neutral"),
        _ => ("未筛选", "tag neutral"),
    }
}

fn idea_status_badge(code: &str) -> (&'static str, &'static str) {
    match code {
        "testing" => ("最小诊断中", "tag amber"),
        "kept" => ("保留主线", "tag live"),
        "dropped" => ("已证伪/放弃", "tag neutral"),
        _ => ("草稿", "tag"),
    }
}

/// 文献横向对比矩阵 + 精读批注与摘录流（Elicit / Systematic Review 模式）
#[component]
pub fn LiteratureMatrix() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let papers = RwSignal::new(Vec::<Record>::new());
    let notes = RwSignal::new(Vec::<Record>::new());
    let annotations = RwSignal::new(Vec::<Record>::new());
    let loading = RwSignal::new(true);
    let filter_decision = RwSignal::new("all".to_owned());
    let editing_id = RwSignal::new(None::<String>);
    let f_decision = RwSignal::new("keep".to_owned());
    let f_problem = RwSignal::new(String::new());
    let f_method = RwSignal::new(String::new());
    let f_limitation = RwSignal::new(String::new());
    let f_baseline = RwSignal::new(String::new());
    let f_takeaway = RwSignal::new(String::new());
    let saving = RwSignal::new(false);

    // 添加手写文献条目表单（不依赖检索也能手动录入）
    let show_add = RwSignal::new(false);
    let new_title = RwSignal::new(String::new());
    let new_authors = RwSignal::new(String::new());
    let new_year = RwSignal::new(String::new());
    let new_journal = RwSignal::new(String::new());
    let new_doi = RwSignal::new(String::new());

    let reload_seq = RwSignal::new(0u64);
    Effect::new(move |_| {
        let project_id = ui.selected.get();
        let _ = ui.project.get().map(|p| p.last_event);
        let _ = reload_seq.get();
        if project_id.is_empty() {
            return;
        }
        loading.set(true);
        spawn_local(async move {
            let p_res = api::rpc::<Page<Record>>(Command::Records {
                project_id: project_id.clone(),
                kind: Some("prior_work".into()),
                query: String::new(),
                offset: 0,
                limit: 100,
            })
            .await;
            let n_res = api::rpc::<Page<Record>>(Command::Records {
                project_id: project_id.clone(),
                kind: Some("reading_note".into()),
                query: String::new(),
                offset: 0,
                limit: 100,
            })
            .await;
            let a_res = api::rpc::<Page<Record>>(Command::Records {
                project_id: project_id.clone(),
                kind: Some("annotation".into()),
                query: String::new(),
                offset: 0,
                limit: 100,
            })
            .await;
            if ui.selected.get_untracked() != project_id {
                return;
            }
            if let Ok(page) = p_res {
                papers.set(collapse_latest(page.items));
            }
            if let Ok(page) = n_res {
                notes.set(collapse_latest(page.items));
            }
            if let Ok(page) = a_res {
                annotations.set(collapse_latest(page.items));
            }
            loading.set(false);
        });
    });

    let open_editor = move |rec: &Record| {
        let m = rec.body.get("matrix").unwrap_or(&Value::Null);
        let dec = str_at(m, &["decision"]);
        f_decision.set(if dec.is_empty() {
            "keep".into()
        } else {
            dec.to_owned()
        });
        f_problem.set(str_at(m, &["problem"]).to_owned());
        f_method.set(str_at(m, &["method"]).to_owned());
        f_limitation.set(str_at(m, &["limitation", "assumption"]).to_owned());
        f_baseline.set(str_at(m, &["baseline"]).to_owned());
        f_takeaway.set(str_at(m, &["takeaway"]).to_owned());
        editing_id.set(Some(rec.id.clone()));
    };

    let save_matrix = move |rec: Record| {
        if saving.get_untracked() {
            return;
        }
        let project_id = ui.selected.get_untracked();
        let mut body = rec.body.clone();
        if !body.is_object() {
            body = json!({});
        }
        body["matrix"] = json!({
            "decision": f_decision.get_untracked(),
            "problem": f_problem.get_untracked().trim(),
            "method": f_method.get_untracked().trim(),
            "limitation": f_limitation.get_untracked().trim(),
            "baseline": f_baseline.get_untracked().trim(),
            "takeaway": f_takeaway.get_untracked().trim(),
        });
        saving.set(true);
        spawn_local(async move {
            match api::rpc::<Record>(Command::SaveWorkflowCard {
                project_id,
                kind: "prior_work".into(),
                record_id: Some(rec.id),
                title: rec.title,
                body,
                source_refs: vec![],
            })
            .await
            {
                Ok(_) => {
                    ui.notice.set("文献对比矩阵已更新，右侧研究助手可即时引用".into());
                    editing_id.set(None);
                    reload_seq.update(|n| *n += 1);
                    ui.refresh();
                }
                Err(e) => ui.error.set(e),
            }
            saving.set(false);
        });
    };

    let add_manual_paper = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        if saving.get_untracked() {
            return;
        }
        let title = new_title.get_untracked().trim().to_owned();
        if title.is_empty() {
            ui.error.set("请输入论文标题".into());
            return;
        }
        let project_id = ui.selected.get_untracked();
        let authors: Vec<String> = new_authors
            .get_untracked()
            .split([',', ';', '，', '；'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        let yr = new_year.get_untracked().trim().parse::<u32>().ok();
        let journal = new_journal.get_untracked().trim().to_owned();
        let doi = new_doi.get_untracked().trim().to_owned();
        saving.set(true);
        spawn_local(async move {
            match api::rpc::<Record>(Command::SaveWorkflowCard {
                project_id,
                kind: "prior_work".into(),
                record_id: None,
                title: title.clone(),
                body: json!({
                    "title": title,
                    "authors": authors,
                    "year": yr,
                    "journal": journal,
                    "doi": if doi.is_empty() { Value::Null } else { json!(doi) },
                    "source": "manual",
                    "matrix": { "decision": "keep" }
                }),
                source_refs: vec![],
            })
            .await
            {
                Ok(_) => {
                    new_title.set(String::new());
                    new_authors.set(String::new());
                    new_year.set(String::new());
                    new_journal.set(String::new());
                    new_doi.set(String::new());
                    show_add.set(false);
                    ui.notice.set("文献已加入项目对比矩阵".into());
                    reload_seq.update(|n| *n += 1);
                    ui.refresh();
                }
                Err(e) => ui.error.set(e),
            }
            saving.set(false);
        });
    };

    let copy_bibtex = move |_| {
        let project_id = ui.selected.get_untracked();
        spawn_local(async move {
            match api::rpc::<Value>(Command::WorkflowExport {
                project_id,
                kind: "bibtex".into(),
                write_file: false,
            })
            .await
            {
                Ok(val) => {
                    let text = val["content"].as_str().unwrap_or_default().to_owned();
                    let count = val["count"].as_u64().unwrap_or(0);
                    match copyToClipboard(&text).await {
                        Ok(_) => ui.notice.set(format!("已复制 {count} 条真实 BibTeX 引用到剪贴板")),
                        Err(_) => ui.error.set("剪贴板不可用，请在「成果资料」页保存为 .bib 文件".into()),
                    }
                }
                Err(e) => ui.error.set(e),
            }
        });
    };

    let compare_with_ai = move |_| {
        let count = papers.get_untracked().len();
        ui.ask_assistant(format!(
            "请基于当前项目文献库中的 {count} 篇文献与我的精读批注，从第一性原理做一次横向对比：\n1. 按「核心问题 / 方法机制 / 关键隐含假设 / 最强基线与指标 / 尚未解决的共同瓶颈」梳理差异；\n2. 明确区分哪些来自已保存原文证据，哪些属于待核实缺口；\n3. 指出最值得切入的 2 个高价值突破口。"
        ));
    };

    let filtered_papers = move || {
        let f = filter_decision.get();
        papers
            .get()
            .into_iter()
            .filter(|r| {
                if f == "all" {
                    return true;
                }
                let dec = r
                    .body
                    .get("matrix")
                    .and_then(|m| m.get("decision"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                dec == f
            })
            .collect::<Vec<_>>()
    };

    view! {
        <div class="view">
            <div class="button-row">
                <button class="button primary" type="button" on:click=move |_| ui.papers_tab.set("hub".into())><Icon name="search"/>"去搜论文并入库"</button>
                <button class="button" type="button" on:click=move |_| show_add.update(|v| *v = !*v)><Icon name="plus"/>"手动登记文献"</button>
                <button class="button" type="button" on:click=compare_with_ai><Icon name="idea"/>"AI 横向对比文献"</button>
                <button class="button quiet" type="button" on:click=copy_bibtex>"复制 BibTeX"</button>
            </div>

            <Show when=move||show_add.get()>
                <section class="panel">
                    <div class="panel-top"><h2>"手动登记文献到矩阵"</h2><span class="small muted">"填 DOI 或标题即可生成 BibTeX 并纳入横向对比"</span></div>
                    <div class="panel-body">
                        <form on:submit=add_manual_paper>
                            <div class="field"><label for="manual-title">"论文标题 *"</label><input id="manual-title" required prop:value=move||new_title.get() on:input=move|e|new_title.set(event_target_value(&e)) placeholder="例如：Attention Is All You Need"/></div>
                            <div class="form-grid">
                                <div class="field"><label for="manual-authors">"作者（逗号分隔）"</label><input id="manual-authors" prop:value=move||new_authors.get() on:input=move|e|new_authors.set(event_target_value(&e)) placeholder="Ashish Vaswani, Noam Shazeer"/></div>
                                <div class="field"><label for="manual-year">"年份"</label><input id="manual-year" prop:value=move||new_year.get() on:input=move|e|new_year.set(event_target_value(&e)) placeholder="2025"/></div>
                                <div class="field"><label for="manual-journal">"期刊 / 会议"</label><input id="manual-journal" prop:value=move||new_journal.get() on:input=move|e|new_journal.set(event_target_value(&e)) placeholder="IEEE Trans. Signal Processing"/></div>
                                <div class="field"><label for="manual-doi">"DOI（推荐填写）"</label><input id="manual-doi" prop:value=move||new_doi.get() on:input=move|e|new_doi.set(event_target_value(&e)) placeholder="10.1109/..."/></div>
                            </div>
                            <div class="button-row mt-12">
                                <button class="button primary" type="submit" disabled=move||saving.get()>"保存到文献矩阵"</button>
                                <button class="button quiet" type="button" on:click=move |_| show_add.set(false)>"取消"</button>
                            </div>
                        </form>
                    </div>
                </section>
            </Show>

            <section class="panel">
                <div class="panel-top">
                    <div>
                        <h2>"文献横向对比矩阵"</h2>
                        <span class="small muted">"按「问题 · 方法取舍 · 隐含假设与局限 · 最强基线」沉淀每篇关键文献，随时导出 Markdown 与 BibTeX"</span>
                    </div>
                    <div class="wf-filter-row">
                        {[("all","全部"),("keep","保留精读"),("baseline","核心基线"),("maybe","待定"),("skip","排除")].into_iter().map(|(id,label)| view! {
                            <button type="button" class="wf-chip" class:active=move||filter_decision.get()==id on:click=move |_| filter_decision.set(id.into())>{label}</button>
                        }).collect_view()}
                    </div>
                </div>
                {move || {
                    let list = filtered_papers();
                    if loading.get() {
                        view! { <div class="panel-body"><p class="empty-note">"正在读取项目文献矩阵…"</p></div> }.into_any()
                    } else if list.is_empty() {
                        view! {
                            <div class="panel-body empty-state">
                                <Icon name="book"/>
                                <h3>"文献对比矩阵还没有条目"</h3>
                                <p>"切到「搜论文 · 精读 · 下载」搜到相关论文后，点「加入文献库」即可直接收入此表；无需先下载 PDF。"</p>
                            </div>
                        }.into_any()
                    } else {
                        view! {
                            <div class="wf-matrix-list">
                                {list.into_iter().map(|rec| {
                                    let rec_id = rec.id.clone();
                                    let rec_edit = rec.clone();
                                    let rec_save = rec.clone();
                                    let rec_detail = rec.clone();
                                    let title = {
                                        let t = str_at(&rec.body, &["title"]);
                                        if t.is_empty() { rec.title.clone() } else { t.to_owned() }
                                    };
                                    let year = rec.body.get("year").and_then(|v| v.as_u64().map(|n| n.to_string()).or_else(|| v.as_str().map(str::to_owned))).unwrap_or_default();
                                    let journal = str_at(&rec.body, &["journal", "venue"]).to_owned();
                                    let doi = str_at(&rec.body, &["doi"]).to_owned();
                                    let metrics = str_at(&rec.body, &["metrics_badge"]).to_owned();
                                    let m = rec.body.get("matrix").cloned().unwrap_or(Value::Null);
                                    let dec = str_at(&m, &["decision"]).to_owned();
                                    let (dec_label, dec_class) = decision_badge(&dec);
                                    let problem = str_at(&m, &["problem"]).to_owned();
                                    let method = str_at(&m, &["method"]).to_owned();
                                    let limitation = str_at(&m, &["limitation", "assumption"]).to_owned();
                                    let baseline = str_at(&m, &["baseline"]).to_owned();
                                    let takeaway = str_at(&m, &["takeaway"]).to_owned();
                                    let ask_title = title.clone();
                                    let ask_doi = doi.clone();
                                    let rec_id_click = rec_id.clone();
                                    let rec_id_lbl = rec_id.clone();
                                    let rec_id_show = rec_id.clone();

                                    view! {
                                        <article class="wf-matrix-card">
                                            <div class="wf-card-head">
                                                <div>
                                                    <h3>{title.clone()}</h3>
                                                    <div class="wf-meta-line">
                                                        {(!year.is_empty()).then(|| view!{<span>{year}</span>})}
                                                        {(!journal.is_empty()).then(|| view!{<em>{journal}</em>})}
                                                        {(!metrics.is_empty()).then(|| view!{<span class="tag live">{metrics}</span>})}
                                                        {(!doi.is_empty()).then(|| view!{<span class="mono">{format!("DOI: {doi}")}</span>})}
                                                    </div>
                                                </div>
                                                <div class="button-row">
                                                    <span class=dec_class>{dec_label}</span>
                                                    <button class="button quiet" type="button" on:click=move |_| {
                                                        if editing_id.get_untracked().as_deref() == Some(rec_id_click.as_str()) { editing_id.set(None); } else { open_editor(&rec_edit); }
                                                    }>{move || if editing_id.get().as_deref() == Some(rec_id_lbl.as_str()) { "收起" } else { "填写矩阵" }}</button>
                                                    <button class="button quiet" type="button" on:click=move |_| {
                                                        ui.ask_assistant(format!(
                                                            "请针对我文献库中的这篇论文《{ask_title}》{}，帮我提炼：\n1. 核心方法取舍与隐含假设\n2. 最强可比基线与评价指标\n3. 它的明显局限以及和我当前研究问题的衔接点。",
                                                            if ask_doi.is_empty() { String::new() } else { format!("（DOI: {ask_doi}）") }
                                                        ));
                                                    }>"问助手"</button>
                                                    <button class="text-link" type="button" on:click=move |_| ui.open_record(rec_detail.clone())>"详情"</button>
                                                </div>
                                            </div>
                                            {if !problem.is_empty() || !method.is_empty() || !limitation.is_empty() || !baseline.is_empty() || !takeaway.is_empty() {
                                                view! {
                                                    <div class="wf-kv-grid mt-12">
                                                        {(!problem.is_empty()).then(|| view!{<div class="wf-kv"><small>"核心问题"</small><p>{problem}</p></div>})}
                                                        {(!method.is_empty()).then(|| view!{<div class="wf-kv"><small>"方法与取舍"</small><p>{method}</p></div>})}
                                                        {(!limitation.is_empty()).then(|| view!{<div class="wf-kv"><small>"假设与局限"</small><p>{limitation}</p></div>})}
                                                        {(!baseline.is_empty()).then(|| view!{<div class="wf-kv"><small>"最强基线"</small><p>{baseline}</p></div>})}
                                                        {(!takeaway.is_empty()).then(|| view!{<div class="wf-kv wf-kv-wide"><small>"我的评注"</small><p>{takeaway}</p></div>})}
                                                    </div>
                                                }.into_any()
                                            } else {
                                                view! { <p class="small muted mt-12">"点击「填写矩阵」补齐这篇论文的核心问题、方法取舍、局限与最强基线。"</p> }.into_any()
                                            }}
                                            <Show when=move || editing_id.get().as_deref() == Some(rec_id_show.as_str())>
                                                <div class="wf-editor mt-12">
                                                    <div class="form-grid">
                                                        <div class="field">
                                                            <label>"筛选状态"</label>
                                                            <select prop:value=move||f_decision.get() on:change=move|e|f_decision.set(event_target_value(&e))>
                                                                <option value="keep">"保留精读"</option>
                                                                <option value="baseline">"核心基线（必对比）"</option>
                                                                <option value="maybe">"待定"</option>
                                                                <option value="skip">"排除"</option>
                                                            </select>
                                                        </div>
                                                        <div class="field"><label>"最强基线 / 关键指标"</label><input prop:value=move||f_baseline.get() on:input=move|e|f_baseline.set(event_target_value(&e)) placeholder="例如：OMP / LASSO · SNR=0dB NMSE"/></div>
                                                        <div class="field"><label>"核心问题"</label><input prop:value=move||f_problem.get() on:input=move|e|f_problem.set(event_target_value(&e)) placeholder="它到底在解决什么痛点？"/></div>
                                                        <div class="field"><label>"方法与关键取舍"</label><input prop:value=move||f_method.get() on:input=move|e|f_method.set(event_target_value(&e)) placeholder="核心机制是什么？牺牲了什么换取收益？"/></div>
                                                    </div>
                                                    <div class="field mt-12"><label>"隐含假设与局限（潜在突破口）"</label><textarea rows="2" prop:value=move||f_limitation.get() on:input=move|e|f_limitation.set(event_target_value(&e)) placeholder="在什么条件下会失效？哪些假设过于理想？"/></div>
                                                    <div class="field mt-12"><label>"个人评注 / 与本项目的关系"</label><textarea rows="2" prop:value=move||f_takeaway.get() on:input=move|e|f_takeaway.set(event_target_value(&e)) placeholder="能否直接复现？是否与我们的思路重合？"/></div>
                                                    <div class="button-row mt-12">
                                                        <button class="button primary" type="button" disabled=move||saving.get() on:click={
                                                            let rs = rec_save.clone();
                                                            move |_| save_matrix(rs.clone())
                                                        }>"保存矩阵笔记"</button>
                                                        <button class="button quiet" type="button" on:click=move |_| editing_id.set(None)>"取消"</button>
                                                    </div>
                                                </div>
                                            </Show>
                                        </article>
                                    }
                                }).collect_view()}
                            </div>
                        }.into_any()
                    }
                }}
            </section>

            // 统一精读批注与原文摘录流（汇总 PDF 划选批注 + 在线精读笔记）
            <section class="panel">
                <div class="panel-top">
                    <div>
                        <h2>"精读批注与原文摘录"</h2>
                        <span class="small muted">"汇总所有本地 PDF 批注与在线精读摘录；一键发给助手追问或转为研究瓶颈"</span>
                    </div>
                    <span class="tag neutral">{move || format!("{} 条", annotations.get().len() + notes.get().len())}</span>
                </div>
                {move || {
                    let anns = annotations.get();
                    let nts = notes.get();
                    let artifacts = ui.project.get().map(|p| p.artifacts).unwrap_or_default();
                    if anns.is_empty() && nts.is_empty() {
                        view! { <div class="panel-body"><p class="empty-note">"在本地 PDF 阅读器划选文字，或在线精读弹窗点击「存为精读笔记」后，所有带页码/DOI 的摘录会集中在此。"</p></div> }.into_any()
                    } else {
                        view! {
                            <div class="wf-notes-list">
                                {nts.into_iter().map(|n| {
                                    let tag = str_at(&n.body, &["tag"]).to_owned();
                                    let paper = str_at(&n.body, &["paper_title"]).to_owned();
                                    let quote = str_at(&n.body, &["quote"]).to_owned();
                                    let takeaway = str_at(&n.body, &["takeaway", "text"]).to_owned();
                                    let title = n.title.clone();
                                    let q_ask = quote.clone();
                                    let t_ask = takeaway.clone();
                                    let p_ask = paper.clone();
                                    let q_lim = quote.clone();
                                    let t_lim = if takeaway.is_empty() { title.clone() } else { takeaway.clone() };
                                    let p_lim = paper.clone();
                                    let ref_obj = ObjectRef { id: n.id.clone(), revision: n.revision };
                                    view! {
                                        <div class="wf-note-row">
                                            <div class="wf-note-head">
                                                <span class="tag">{if tag.is_empty() { "精读笔记".into() } else { tag }}</span>
                                                <strong>{title}</strong>
                                                {(!paper.is_empty()).then(|| view!{<span class="small muted">{paper}</span>})}
                                                <div class="button-row" style="margin-left:auto">
                                                    <button class="text-link" type="button" on:click=move |_| {
                                                        ui.ask_assistant(format!("请结合我的精读笔记深入分析：\n来源：{p_ask}\n原文摘录：{q_ask}\n我的笔记：{t_ask}\n\n请指出这里的隐含前提、潜在反例和可检验的改进方向。"));
                                                    }>"问助手"</button>
                                                    <button class="text-link" type="button" on:click=move |_| {
                                                        let pid = ui.selected.get_untracked();
                                                        let ttl = format!("瓶颈：{}", t_lim.chars().take(48).collect::<String>());
                                                        let body = json!({
                                                            "bottleneck": t_lim,
                                                            "affected_methods": p_lim,
                                                            "evidence_quote": q_lim,
                                                        });
                                                        let refs = vec![ref_obj.clone()];
                                                        spawn_local(async move {
                                                            match api::rpc::<Record>(Command::SaveWorkflowCard {
                                                                project_id: pid,
                                                                kind: "research_limitation".into(),
                                                                record_id: None,
                                                                title: ttl,
                                                                body,
                                                                source_refs: refs,
                                                            }).await {
                                                                Ok(_) => { ui.notice.set("已沉淀为「选题思路」中的研究瓶颈".into()); ui.refresh(); }
                                                                Err(e) => ui.error.set(e),
                                                            }
                                                        });
                                                    }>"记为瓶颈"</button>
                                                </div>
                                            </div>
                                            {(!quote.is_empty()).then(|| view!{<blockquote class="hub-snippet"><p>{quote}</p></blockquote>})}
                                            {(!takeaway.is_empty()).then(|| view!{<p class="small preserve-lines">{takeaway}</p>})}
                                        </div>
                                    }
                                }).collect_view()}
                                {anns.into_iter().map(|a| {
                                    let pid_art = str_at(&a.body, &["paper_id"]).to_owned();
                                    let page = a.body.get("page").and_then(Value::as_u64).unwrap_or(1) as u32;
                                    let quote = str_at(&a.body, &["quote"]).to_owned();
                                    let text = str_at(&a.body, &["text"]).to_owned();
                                    let name = artifacts.iter().find(|art| art.id == pid_art).map(|art| art.original_name.clone()).unwrap_or_else(|| pid_art.clone());
                                    let q_ask = quote.clone();
                                    let t_ask = text.clone();
                                    let name_ask = name.clone();
                                    let pid_jump = pid_art.clone();
                                    view! {
                                        <div class="wf-note-row">
                                            <div class="wf-note-head">
                                                <span class="tag neutral">{format!("PDF · 第 {page} 页")}</span>
                                                <strong>{name}</strong>
                                                <div class="button-row" style="margin-left:auto">
                                                    <button class="text-link" type="button" on:click=move |_| {
                                                        ui.reader.set(Some(ReaderRequest { project_id: ui.selected.get_untracked(), artifact_id: pid_jump.clone(), page }));
                                                    }>"定位原文"</button>
                                                    <button class="text-link" type="button" on:click=move |_| {
                                                        ui.ask_assistant(format!("请解读我在《{name_ask}》第 {page} 页的划选与批注：\n原文：{q_ask}\n批注：{t_ask}\n\n它隐含了什么关键假设或技术取舍？"));
                                                    }>"问助手"</button>
                                                </div>
                                            </div>
                                            {(!quote.is_empty()).then(|| view!{<blockquote class="hub-snippet"><p>{quote}</p></blockquote>})}
                                            {(!text.is_empty()).then(|| view!{<p class="small preserve-lines">{text}</p>})}
                                        </div>
                                    }
                                }).collect_view()}
                            </div>
                        }.into_any()
                    }
                }}
            </section>
        </div>
    }
}

fn tier_badge_class(tier: &str) -> &'static str {
    if tier.contains("强烈推荐") || tier.contains("高性价比") {
        "tag ok"
    } else if tier.contains("冲刺") || tier.contains("高创新") {
        "tag accent"
    } else if tier.contains("稳妥") || tier.contains("保底") {
        "tag neutral"
    } else {
        "tag amber"
    }
}

fn score_bar_class(score: u64, invert_good: bool) -> &'static str {
    if invert_good {
        match score {
            0..=4 => "wf-meter-fill ok",
            5..=7 => "wf-meter-fill mid",
            _ => "wf-meter-fill warn",
        }
    } else {
        match score {
            8..=10 => "wf-meter-fill ok",
            5..=7 => "wf-meter-fill mid",
            _ => "wf-meter-fill low",
        }
    }
}

fn str_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// 选题假设与最小诊断工作台（多方向创新性/难度对比评估 + 第一性原理 + 最强基线 + Keep/Drop 选定）
#[component]
pub fn IdeaWorkbench() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let ideas = RwSignal::new(Vec::<Record>::new());
    let limitations = RwSignal::new(Vec::<Record>::new());
    let loading = RwSignal::new(true);
    let form_mode = RwSignal::new("none".to_owned()); // "none" | "idea" | "limitation"
    let saving = RwSignal::new(false);
    let reload_seq = RwSignal::new(0u64);
    let focus_input = RwSignal::new(String::new());
    let sort_mode = RwSignal::new("recommended".to_owned()); // "recommended" | "novelty" | "difficulty" | "kept"

    // 假设卡表单字段
    let i_title = RwSignal::new(String::new());
    let i_question = RwSignal::new(String::new());
    let i_assumption = RwSignal::new(String::new());
    let i_mechanism = RwSignal::new(String::new());
    let i_baseline = RwSignal::new(String::new());
    let i_pilot = RwSignal::new(String::new());
    let i_continue = RwSignal::new(String::new());
    let i_falsifier = RwSignal::new(String::new());

    // 瓶颈卡表单字段
    let l_title = RwSignal::new(String::new());
    let l_bottleneck = RwSignal::new(String::new());
    let l_methods = RwSignal::new(String::new());
    let l_quote = RwSignal::new(String::new());

    let proposing_active = move || {
        ui.project.get().is_some_and(|p| {
            p.tasks.iter().any(|t| {
                t.kind == "propose_directions"
                    && matches!(
                        t.status,
                        TaskStatus::Queued | TaskStatus::Dispatching | TaskStatus::Running
                    )
            })
        })
    };
    let parsed_doc_count = move || {
        ui.project
            .get()
            .and_then(|p| p.record_counts.get("canonical_document").copied())
            .unwrap_or(0)
    };

    Effect::new(move |_| {
        let project_id = ui.selected.get();
        let _ = ui.project.get().map(|p| p.last_event);
        let _ = reload_seq.get();
        if project_id.is_empty() {
            return;
        }
        loading.set(true);
        spawn_local(async move {
            let i_res = api::rpc::<Page<Record>>(Command::Records {
                project_id: project_id.clone(),
                kind: Some("candidate_idea".into()),
                query: String::new(),
                offset: 0,
                limit: 100,
            })
            .await;
            let l_res = api::rpc::<Page<Record>>(Command::Records {
                project_id: project_id.clone(),
                kind: Some("research_limitation".into()),
                query: String::new(),
                offset: 0,
                limit: 100,
            })
            .await;
            if ui.selected.get_untracked() != project_id {
                return;
            }
            if let Ok(page) = i_res {
                ideas.set(collapse_latest(page.items));
            }
            if let Ok(page) = l_res {
                limitations.set(collapse_latest(page.items));
            }
            loading.set(false);
        });
    });

    let save_idea = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        if saving.get_untracked() {
            return;
        }
        let title = i_title.get_untracked().trim().to_owned();
        let mechanism = i_mechanism.get_untracked().trim().to_owned();
        if title.is_empty() || mechanism.is_empty() {
            ui.error.set("请至少填写假设标题与核心新机制".into());
            return;
        }
        let project_id = ui.selected.get_untracked();
        let body = json!({
            "status": "draft",
            "novelty_status": "unverified",
            "idea": {
                "title": title,
                "research_question": i_question.get_untracked().trim(),
                "challenged_assumption": i_assumption.get_untracked().trim(),
                "new_mechanism": mechanism,
                "strongest_baseline": i_baseline.get_untracked().trim(),
                "minimum_pilot": i_pilot.get_untracked().trim(),
                "continue_signal": i_continue.get_untracked().trim(),
                "falsifier": i_falsifier.get_untracked().trim(),
            }
        });
        saving.set(true);
        spawn_local(async move {
            match api::rpc::<Record>(Command::SaveWorkflowCard {
                project_id,
                kind: "candidate_idea".into(),
                record_id: None,
                title,
                body,
                source_refs: vec![],
            })
            .await
            {
                Ok(_) => {
                    i_title.set(String::new());
                    i_question.set(String::new());
                    i_assumption.set(String::new());
                    i_mechanism.set(String::new());
                    i_baseline.set(String::new());
                    i_pilot.set(String::new());
                    i_continue.set(String::new());
                    i_falsifier.set(String::new());
                    form_mode.set("none".into());
                    ui.notice.set("选题假设卡已保存，可点击「AI 压力测试」核查近邻重合与证伪路径".into());
                    reload_seq.update(|n| *n += 1);
                    ui.refresh();
                }
                Err(e) => ui.error.set(e),
            }
            saving.set(false);
        });
    };

    let save_limitation = move |ev: web_sys::SubmitEvent| {
        ev.prevent_default();
        if saving.get_untracked() {
            return;
        }
        let title = l_title.get_untracked().trim().to_owned();
        let bottleneck = l_bottleneck.get_untracked().trim().to_owned();
        if title.is_empty() || bottleneck.is_empty() {
            ui.error.set("请填写瓶颈标题与具体描述".into());
            return;
        }
        let project_id = ui.selected.get_untracked();
        let body = json!({
            "bottleneck": bottleneck,
            "affected_methods": l_methods.get_untracked().trim(),
            "evidence_quote": l_quote.get_untracked().trim(),
        });
        saving.set(true);
        spawn_local(async move {
            match api::rpc::<Record>(Command::SaveWorkflowCard {
                project_id,
                kind: "research_limitation".into(),
                record_id: None,
                title,
                body,
                source_refs: vec![],
            })
            .await
            {
                Ok(_) => {
                    l_title.set(String::new());
                    l_bottleneck.set(String::new());
                    l_methods.set(String::new());
                    l_quote.set(String::new());
                    form_mode.set("none".into());
                    ui.notice.set("研究瓶颈已记录，可围绕它创建针对性假设".into());
                    reload_seq.update(|n| *n += 1);
                    ui.refresh();
                }
                Err(e) => ui.error.set(e),
            }
            saving.set(false);
        });
    };

    let update_status = move |rec: Record, next_status: &'static str| {
        let project_id = ui.selected.get_untracked();
        let mut body = rec.body.clone();
        if !body.is_object() {
            body = json!({});
        }
        body["status"] = json!(next_status);
        spawn_local(async move {
            match api::rpc::<Record>(Command::SaveWorkflowCard {
                project_id,
                kind: "candidate_idea".into(),
                record_id: Some(rec.id),
                title: rec.title,
                body,
                source_refs: vec![],
            })
            .await
            {
                Ok(_) => {
                    ui.notice.set(format!("假设状态已更新为「{}」", idea_status_badge(next_status).0));
                    reload_seq.update(|n| *n += 1);
                    ui.refresh();
                }
                Err(e) => ui.error.set(e),
            }
        });
    };

    let sorted_ideas = move || {
        let mode = sort_mode.get();
        let mut list = ideas.get();
        if mode == "kept" {
            list.retain(|r| {
                let st = str_at(&r.body, &["status"]);
                st == "kept" || st == "testing"
            });
        }
        list.sort_by(|a, b| {
            let a_nov = a.body["assessment"]["novelty_score"].as_u64().unwrap_or(0);
            let b_nov = b.body["assessment"]["novelty_score"].as_u64().unwrap_or(0);
            let a_diff = a.body["assessment"]["difficulty_score"].as_u64().unwrap_or(99);
            let b_diff = b.body["assessment"]["difficulty_score"].as_u64().unwrap_or(99);
            let a_kept = u8::from(str_at(&a.body, &["status"]) == "kept");
            let b_kept = u8::from(str_at(&b.body, &["status"]) == "kept");
            match mode.as_str() {
                "novelty" => b_nov.cmp(&a_nov).then_with(|| a_diff.cmp(&b_diff)),
                "difficulty" => a_diff.cmp(&b_diff).then_with(|| b_nov.cmp(&a_nov)),
                _ => {
                    // Recommended: kept first, then highest (novelty*2 - difficulty) balance score
                    let a_val = (a_nov as i64) * 2 - (a_diff.min(10) as i64);
                    let b_val = (b_nov as i64) * 2 - (b_diff.min(10) as i64);
                    b_kept
                        .cmp(&a_kept)
                        .then_with(|| b_val.cmp(&a_val))
                        .then_with(|| b.created_at.cmp(&a.created_at))
                }
            }
        });
        list
    };

    view! {
        <div class="view">
            <div class="button-row">
                <button class="button primary" type="button" disabled=proposing_active on:click=move |_| {
                    let focus = focus_input.get_untracked().trim().to_owned();
                    let focus_opt = (!focus.is_empty()).then_some(focus);
                    ui.propose_directions(focus_opt, Some(4), false);
                }><Icon name="idea"/>{move || if proposing_active() { "正在分析研究方向…" } else { "从已解析全文生成研究方向" }}</button>
                <input class="wf-focus-input" aria-label="研究方向聚焦角度" placeholder="可选聚焦方向，例如：强噪声低信噪比 / 硬件可实现性" prop:value=move||focus_input.get() on:input=move|e|focus_input.set(event_target_value(&e))/>
                <button class="button" type="button" on:click=move |_| form_mode.update(|m| *m = if m == "idea" { "none".into() } else { "idea".into() })><Icon name="plus"/>"手动新建假设卡"</button>
                <button class="button" type="button" on:click=move |_| form_mode.update(|m| *m = if m == "limitation" { "none".into() } else { "limitation".into() })>"记录研究瓶颈"</button>
                <button class="button quiet" type="button" on:click=move |_| {
                    ui.ask_assistant("请结合当前项目的已解析全文、文献矩阵与研究瓶颈，对比已生成的候选方向，帮我挑选最值得优先做最小诊断的 1 个主线方向并给出具体实验步骤。".into());
                }>"让助手帮我决策"</button>
            </div>

            <Show when=proposing_active>
                <div class="alert">
                    <Icon name="clock"/>
                    <span>{move || format!("正在深度阅读项目内已入库的 {} 篇全文与笔记，自动提炼多个差异化研究方向并评估创新性（1-10）与实现难度（1-10）…完成后将自动刷新。", parsed_doc_count())}</span>
                </div>
            </Show>

            <Show when=move||form_mode.get()=="idea">
                <section class="panel">
                    <div class="panel-top">
                        <div>
                            <h2>"新建选题假设与最小诊断卡"</h2>
                            <span class="small muted">"先写清最强基线与放弃信号，再投入大算力实验"</span>
                        </div>
                    </div>
                    <div class="panel-body">
                        <form on:submit=save_idea>
                            <div class="form-grid">
                                <div class="field"><label for="idea-title">"假设标题 *"</label><input id="idea-title" required prop:value=move||i_title.get() on:input=move|e|i_title.set(event_target_value(&e)) placeholder="例如：利用自适应门控抑制脉冲噪声离群梯度"/></div>
                                <div class="field"><label for="idea-baseline">"最强可比基线 (Strongest Baseline)"</label><input id="idea-baseline" prop:value=move||i_baseline.get() on:input=move|e|i_baseline.set(event_target_value(&e)) placeholder="例如：Huber-ADMM + 2025 SOTA 方法"/></div>
                            </div>
                            <div class="field"><label for="idea-q">"一句话研究问题"</label><input id="idea-q" prop:value=move||i_question.get() on:input=move|e|i_question.set(event_target_value(&e)) placeholder="在什么具体条件/边界下解决什么失效问题？"/></div>
                            <div class="form-grid">
                                <div class="field"><label for="idea-assump">"挑战的旧假设"</label><textarea id="idea-assump" rows="2" prop:value=move||i_assumption.get() on:input=move|e|i_assumption.set(event_target_value(&e)) placeholder="现有论文默认成立、但实际常被打破的前提"/></div>
                                <div class="field"><label for="idea-mech">"核心新机制 *"</label><textarea id="idea-mech" required rows="2" prop:value=move||i_mechanism.get() on:input=move|e|i_mechanism.set(event_target_value(&e)) placeholder="你打算改动的关键结构/公式/机制（非简单堆参数）"/></div>
                            </div>
                            <div class="field"><label for="idea-pilot">"最小诊断实验 (Minimal Diagnostic)"</label><textarea id="idea-pilot" rows="2" prop:value=move||i_pilot.get() on:input=move|e|i_pilot.set(event_target_value(&e)) placeholder="用最小成本（如 1 小时合成/小数据集实验）区分竞争假设的验证方案"/></div>
                            <div class="form-grid">
                                <div class="field"><label for="idea-cont">"继续信号 (Keep)"</label><input id="idea-cont" prop:value=move||i_continue.get() on:input=move|e|i_continue.set(event_target_value(&e)) placeholder="出现什么量化现象就值得继续投入？"/></div>
                                <div class="field"><label for="idea-fail">"放弃 / 证伪信号 (Drop / Falsifier)"</label><input id="idea-fail" prop:value=move||i_falsifier.get() on:input=move|e|i_falsifier.set(event_target_value(&e)) placeholder="出现什么负结果就果断转向，避免沉没成本？"/></div>
                            </div>
                            <div class="button-row mt-12">
                                <button class="button primary" type="submit" disabled=move||saving.get()>"保存假设卡"</button>
                                <button class="button quiet" type="button" on:click=move |_| form_mode.set("none".into())>"取消"</button>
                            </div>
                        </form>
                    </div>
                </section>
            </Show>

            <Show when=move||form_mode.get()=="limitation">
                <section class="panel">
                    <div class="panel-top"><h2>"记录研究瓶颈 / 未解决问题"</h2><span class="small muted">"好的创新来自已读文献里的真实失效点"</span></div>
                    <div class="panel-body">
                        <form on:submit=save_limitation>
                            <div class="form-grid">
                                <div class="field"><label for="lim-title">"瓶颈名称 *"</label><input id="lim-title" required prop:value=move||l_title.get() on:input=move|e|l_title.set(event_target_value(&e)) placeholder="例如：高稀疏度下传统凸松弛收敛极慢"/></div>
                                <div class="field"><label for="lim-methods">"涉及方法 / 论文"</label><input id="lim-methods" prop:value=move||l_methods.get() on:input=move|e|l_methods.set(event_target_value(&e)) placeholder="ADMM / FISTA / Paper A (2024)"/></div>
                            </div>
                            <div class="field"><label for="lim-desc">"瓶颈与失效机理 *"</label><textarea id="lim-desc" required rows="3" prop:value=move||l_bottleneck.get() on:input=move|e|l_bottleneck.set(event_target_value(&e)) placeholder="在什么条件下表现退化？背后的第一性原因是什么？"/></div>
                            <div class="field"><label for="lim-quote">"原文或实验依据（可选）"</label><textarea id="lim-quote" rows="2" prop:value=move||l_quote.get() on:input=move|e|l_quote.set(event_target_value(&e)) placeholder="粘贴论文原句、图表结论或异常实验现象"/></div>
                            <div class="button-row mt-12">
                                <button class="button primary" type="submit" disabled=move||saving.get()>"保存研究瓶颈"</button>
                                <button class="button quiet" type="button" on:click=move |_| form_mode.set("none".into())>"取消"</button>
                            </div>
                        </form>
                    </div>
                </section>
            </Show>

            // 候选研究方向对比总览表（有创新性/难度评分时自动展现）
            <Show when=move||ideas.get().iter().any(|r|r.body.get("assessment").is_some_and(Value::is_object))>
                <section class="panel">
                    <div class="panel-top">
                        <div>
                            <h2>"研究方向创新性与难度对比"</h2>
                            <span class="small muted">"一眼比较各方向的推荐档位、创新性、三维难度与预计周期，点击右侧直接选定为主线方向"</span>
                        </div>
                        <div class="wf-filter-row">
                            {[("recommended","综合推荐"),("novelty","创新性高→低"),("difficulty","难度低→高"),("kept","仅看已选/诊断中")].into_iter().map(|(id,label)| view! {
                                <button type="button" class="wf-chip" class:active=move||sort_mode.get()==id on:click=move |_| sort_mode.set(id.into())>{label}</button>
                            }).collect_view()}
                        </div>
                    </div>
                    <div class="table-wrap">
                        <table>
                            <thead>
                                <tr>
                                    <th class="wf-title-col">"研究方向"</th>
                                    <th class="wf-nowrap">"推荐档位"</th>
                                    <th class="wf-nowrap">"创新性"</th>
                                    <th class="wf-nowrap">"综合难度"</th>
                                    <th class="wf-nowrap">"理 / 工 / 算"</th>
                                    <th class="wf-nowrap">"周期"</th>
                                    <th class="wf-nowrap">"选择"</th>
                                </tr>
                            </thead>
                            <tbody>
                                {move || sorted_ideas().into_iter().filter(|r|r.body.get("assessment").is_some_and(Value::is_object)).map(|rec| {
                                    let a = &rec.body["assessment"];
                                    let nov = a["novelty_score"].as_u64().unwrap_or(0);
                                    let nov_lvl = str_at(a, &["novelty_level"]).to_owned();
                                    let diff = a["difficulty_score"].as_u64().unwrap_or(0);
                                    let diff_lvl = str_at(a, &["difficulty_level"]).to_owned();
                                    let tier = str_at(a, &["recommendation_tier"]).to_owned();
                                    let tier_cls = tier_badge_class(&tier);
                                    let bd = &a["difficulty_breakdown"];
                                    let t_d = bd["theory_difficulty"].as_u64().unwrap_or(0);
                                    let e_d = bd["engineering_difficulty"].as_u64().unwrap_or(0);
                                    let c_d = bd["data_compute_difficulty"].as_u64().unwrap_or(0);
                                    let cycle = str_at(bd, &["estimated_cycle"]).to_owned();
                                    let status_code = str_at(&rec.body, &["status"]).to_owned();
                                    let is_kept = status_code == "kept";
                                    let title = rec.title.clone();
                                    let rec_select = rec.clone();
                                    let nov_w = format!("width:{}%", (nov.min(10)) * 10);
                                    let diff_w = format!("width:{}%", (diff.min(10)) * 10);
                                    let nov_cls = score_bar_class(nov, false);
                                    let diff_cls = score_bar_class(diff, true);
                                    view! {
                                        <tr>
                                            <td class="wf-title-col"><div class="paper-title">{title}</div></td>
                                            <td><span class=tier_cls>{tier}</span></td>
                                            <td>
                                                <div class="wf-score-cell">
                                                    <strong>{format!("{nov}/10")}</strong>" "<span class="small muted">{nov_lvl}</span>
                                                    <div class="wf-meter"><span class=nov_cls style=nov_w></span></div>
                                                </div>
                                            </td>
                                            <td>
                                                <div class="wf-score-cell">
                                                    <strong>{format!("{diff}/10")}</strong>" "<span class="small muted">{diff_lvl}</span>
                                                    <div class="wf-meter"><span class=diff_cls style=diff_w></span></div>
                                                </div>
                                            </td>
                                            <td class="small muted mono wf-nowrap">{format!("{t_d}/{e_d}/{c_d}")}</td>
                                            <td class="small muted wf-nowrap">{if cycle.is_empty() { "—".into() } else { cycle }}</td>
                                            <td class="wf-nowrap">
                                                <button type="button" class=if is_kept { "button" } else { "text-link" } on:click=move |_| update_status(rec_select.clone(), if is_kept { "draft" } else { "kept" })>
                                                    {if is_kept { "★ 已选主线" } else { "选定主线" }}
                                                </button>
                                            </td>
                                        </tr>
                                    }
                                }).collect_view()}
                            </tbody>
                        </table>
                    </div>
                </section>
            </Show>

            // 假设与最小诊断卡片流
            <section class="panel">
                <div class="panel-top">
                    <div>
                        <h2>"候选研究方向详情与最小诊断卡"</h2>
                        <span class="small muted">"每个方向均附带创新性拆解、难度风险、证据层次标注与 Keep / Drop 判据"</span>
                    </div>
                    <span class="tag neutral">{move || format!("{} 个方向", sorted_ideas().len())}</span>
                </div>
                {move || {
                    let list = sorted_ideas();
                    if loading.get() {
                        view! { <div class="panel-body"><p class="empty-note">"正在加载候选研究方向…"</p></div> }.into_any()
                    } else if list.is_empty() {
                        view! {
                            <div class="panel-body empty-state">
                                <Icon name="idea"/>
                                <h3>"还没有候选研究方向"</h3>
                                <p>"用 OXR 解析 PDF 或导入 Markdown 全文后，点击上方「从已解析全文生成研究方向」，即可自动生成多个方向并评估每个的创新性与难度。"</p>
                            </div>
                        }.into_any()
                    } else {
                        view! {
                            <div class="wf-matrix-list">
                                {list.into_iter().map(|rec| {
                                    let idea = rec.body.get("idea").cloned().unwrap_or_else(|| rec.body.clone());
                                    let assessment = rec.body.get("assessment").filter(|v| v.is_object()).cloned();
                                    let status_code = str_at(&rec.body, &["status"]).to_owned();
                                    let (st_label, st_class) = idea_status_badge(&status_code);
                                    let title = rec.title.clone();
                                    let question = str_at(&idea, &["research_question"]).to_owned();
                                    let assumption = str_at(&idea, &["challenged_assumption"]).to_owned();
                                    let mechanism = str_at(&idea, &["new_mechanism"]).to_owned();
                                    let contrib = str_at(&idea, &["expected_contribution"]).to_owned();
                                    let baseline = str_at(&idea, &["strongest_baseline"]).to_owned();
                                    let pilot = str_at(&idea, &["minimum_pilot"]).to_owned();
                                    let cont = str_at(&idea, &["continue_signal"]).to_owned();
                                    let falsifier = str_at(&idea, &["falsifier"]).to_owned();
                                    let source_papers = str_list(&idea, "source_papers");
                                    let nov_rationale = assessment.as_ref().map(|a| str_at(a, &["novelty_rationale"]).to_owned()).unwrap_or_default();
                                    let feas_summary = assessment.as_ref().map(|a| str_at(a, &["feasibility_summary"]).to_owned()).unwrap_or_default();
                                    let main_risks = assessment.as_ref().map(|a| str_at(&a["difficulty_breakdown"], &["main_risks"]).to_owned()).unwrap_or_default();
                                    let ev_est = assessment.as_ref().map(|a| str_list(&a["evidence_basis"], "established_evidence")).unwrap_or_default();
                                    let ev_inf = assessment.as_ref().map(|a| str_list(&a["evidence_basis"], "reasonable_inference")).unwrap_or_default();
                                    let ev_unv = assessment.as_ref().map(|a| str_list(&a["evidence_basis"], "unverified_assumptions")).unwrap_or_default();
                                    let has_ledger = !ev_est.is_empty() || !ev_inf.is_empty() || !ev_unv.is_empty();
                                    let rec_detail = rec.clone();
                                    let search_q = title.clone();
                                    let stress_prompt = format!(
                                        "请对这个候选研究方向《{title}》做一次严格的审稿人级压力测试（从第一性原理出发，不客套）：\n- 研究问题：{question}\n- 挑战旧假设：{assumption}\n- 核心新机制：{mechanism}\n- 最强可比基线：{baseline}\n- 最小诊断实验：{pilot}\n- 继续信号：{cont}\n- 放弃/证伪信号：{falsifier}\n\n请分别给出：\n1. 思路合理性与潜在致命漏洞\n2. 最接近工作下的真实新颖性（若与已有工作重合，拆解核心机制与剩余新增价值）\n3. 可验证的实际贡献与更尖锐的最小诊断实验\n并明确标记每条判断属于【已有证据】【合理推测】还是【待验证假设】。"
                                    );
                                    view! {
                                        <article class="wf-matrix-card">
                                            <div class="wf-card-head">
                                                <div>
                                                    <h3>{title}</h3>
                                                    {(!question.is_empty()).then(|| view!{<p class="small muted">{question}</p>})}
                                                    {(!source_papers.is_empty()).then(|| view!{
                                                        <div class="wf-meta-line mt-4">
                                                            <span>"依据论文："</span>
                                                            {source_papers.into_iter().map(|sp| view!{<span class="tag neutral">{sp}</span>}).collect_view()}
                                                        </div>
                                                    })}
                                                </div>
                                                <div class="button-row">
                                                    <span class=st_class>{st_label}</span>
                                                    <button class="button primary" type="button" on:click=move |_| ui.ask_assistant(stress_prompt.clone())>"AI 压力测试"</button>
                                                    <button class="button quiet" type="button" on:click=move |_| {
                                                        ui.hub_query.set(Some(search_q.clone()));
                                                        ui.papers_tab.set("hub".into());
                                                        ui.navigate("papers");
                                                    }>"搜近邻文献"</button>
                                                    <button class="text-link" type="button" on:click=move |_| ui.open_record(rec_detail.clone())>"修订详情"</button>
                                                </div>
                                            </div>
                                            {assessment.map(|a| {
                                                let nov = a["novelty_score"].as_u64().unwrap_or(0);
                                                let nov_lvl = str_at(&a, &["novelty_level"]).to_owned();
                                                let diff = a["difficulty_score"].as_u64().unwrap_or(0);
                                                let diff_lvl = str_at(&a, &["difficulty_level"]).to_owned();
                                                let tier = str_at(&a, &["recommendation_tier"]).to_owned();
                                                let tier_cls = tier_badge_class(&tier);
                                                let bd = &a["difficulty_breakdown"];
                                                let t_d = bd["theory_difficulty"].as_u64().unwrap_or(0);
                                                let e_d = bd["engineering_difficulty"].as_u64().unwrap_or(0);
                                                let c_d = bd["data_compute_difficulty"].as_u64().unwrap_or(0);
                                                let cycle = str_at(bd, &["estimated_cycle"]).to_owned();
                                                let nov_w = format!("width:{}%", (nov.min(10)) * 10);
                                                let diff_w = format!("width:{}%", (diff.min(10)) * 10);
                                                let nov_cls = score_bar_class(nov, false);
                                                let diff_cls = score_bar_class(diff, true);
                                                view! {
                                                    <div class="wf-eval-strip mt-12">
                                                        <span class=tier_cls>{tier}</span>
                                                        <div class="wf-score-pill">
                                                            <span class="small muted">"创新性"</span>
                                                            <strong>{format!("{nov}/10")}</strong>
                                                            <span class="small muted">{nov_lvl}</span>
                                                            <div class="wf-meter"><span class=nov_cls style=nov_w></span></div>
                                                        </div>
                                                        <div class="wf-score-pill">
                                                            <span class="small muted">"难度"</span>
                                                            <strong>{format!("{diff}/10")}</strong>
                                                            <span class="small muted">{diff_lvl}</span>
                                                            <div class="wf-meter"><span class=diff_cls style=diff_w></span></div>
                                                        </div>
                                                        <span class="small muted mono">{format!("理论 {t_d}/5 · 工程 {e_d}/5 · 算力 {c_d}/5")}</span>
                                                        {(!cycle.is_empty()).then(|| view!{<span class="tag neutral">{format!("周期：{cycle}")}</span>})}
                                                    </div>
                                                }
                                            })}
                                            <div class="wf-kv-grid mt-12">
                                                {(!assumption.is_empty()).then(|| view!{<div class="wf-kv"><small>"挑战的旧假设"</small><p>{assumption}</p></div>})}
                                                {(!mechanism.is_empty()).then(|| view!{<div class="wf-kv"><small>"核心新机制"</small><p>{mechanism}</p></div>})}
                                                {(!nov_rationale.is_empty()).then(|| view!{<div class="wf-kv"><small>"创新性评估（最接近工作对比）"</small><p>{nov_rationale}</p></div>})}
                                                {(!contrib.is_empty()).then(|| view!{<div class="wf-kv"><small>"可验证的实际贡献"</small><p>{contrib}</p></div>})}
                                                {(!baseline.is_empty()).then(|| view!{<div class="wf-kv"><small>"最强可比基线"</small><p>{baseline}</p></div>})}
                                                {(!pilot.is_empty()).then(|| view!{<div class="wf-kv"><small>"最小诊断实验"</small><p>{pilot}</p></div>})}
                                                {(!feas_summary.is_empty() || !main_risks.is_empty()).then(|| {
                                                    let combined = [feas_summary, main_risks].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n主要风险：");
                                                    view!{<div class="wf-kv wf-kv-wide"><small>"思路合理性与主要难度风险"</small><p>{combined}</p></div>}
                                                })}
                                                {(!cont.is_empty()).then(|| view!{<div class="wf-kv wf-kv-ok"><small>"继续信号 (Keep)"</small><p>{cont}</p></div>})}
                                                {(!falsifier.is_empty()).then(|| view!{<div class="wf-kv wf-kv-warn"><small>"放弃 / 证伪信号 (Drop)"</small><p>{falsifier}</p></div>})}
                                            </div>
                                            {has_ledger.then(|| view!{
                                                <div class="wf-evidence-ledger mt-12">
                                                    {(!ev_est.is_empty()).then(|| view!{<div><span class="tag ok">"已有证据"</span>" "<span class="small">{ev_est.join("；")}</span></div>})}
                                                    {(!ev_inf.is_empty()).then(|| view!{<div><span class="tag neutral">"合理推测"</span>" "<span class="small">{ev_inf.join("；")}</span></div>})}
                                                    {(!ev_unv.is_empty()).then(|| view!{<div><span class="tag amber">"待验证假设"</span>" "<span class="small">{ev_unv.join("；")}</span></div>})}
                                                </div>
                                            })}
                                            <div class="wf-status-bar mt-12">
                                                <span class="small muted">"推进选择："</span>
                                                {[("draft","草稿"),("testing","最小诊断中"),("kept","选定主线"),("dropped","暂不采纳")].into_iter().map(|(code, label)| {
                                                    let rec_up = rec.clone();
                                                    let active = status_code == code || (status_code.is_empty() && code == "draft");
                                                    view! {
                                                        <button type="button" class="wf-chip" class:active=active on:click=move |_| update_status(rec_up.clone(), code)>{label}</button>
                                                    }
                                                }).collect_view()}
                                            </div>
                                        </article>
                                    }
                                }).collect_view()}
                            </div>
                        }.into_any()
                    }
                }}
            </section>

            // 已记录的研究瓶颈列表
            <Show when=move||!limitations.get().is_empty()>
                <section class="panel">
                    <div class="panel-top">
                        <h2>"已记录的研究瓶颈"</h2>
                        <span class="tag neutral">{move || format!("{} 条", limitations.get().len())}</span>
                    </div>
                    <div class="wf-notes-list">
                        {move || limitations.get().into_iter().map(|lim| {
                            let bottleneck = str_at(&lim.body, &["bottleneck", "summary", "text"]).to_owned();
                            let methods = str_at(&lim.body, &["affected_methods"]).to_owned();
                            let quote = str_at(&lim.body, &["evidence_quote"]).to_owned();
                            let title = lim.title.clone();
                            let prefill_assump = bottleneck.clone();
                            let prefill_base = methods.clone();
                            let ask_text = format!("针对这个研究瓶颈「{title}」：\n描述：{bottleneck}\n涉及方法：{methods}\n依据：{quote}\n\n请从第一性原理拆解为什么现有方法会在这里失效，并给出 2 个可验证的破局机制。");
                            view! {
                                <div class="wf-note-row">
                                    <div class="wf-note-head">
                                        <span class="tag amber">"研究瓶颈"</span>
                                        <strong>{title}</strong>
                                        {(!methods.is_empty()).then(|| view!{<span class="small muted">{methods}</span>})}
                                        <div class="button-row" style="margin-left:auto">
                                            <button class="text-link" type="button" on:click=move |_| {
                                                i_assumption.set(prefill_assump.clone());
                                                i_baseline.set(prefill_base.clone());
                                                form_mode.set("idea".into());
                                            }>"围绕此瓶颈建假设"</button>
                                            <button class="text-link" type="button" on:click=move |_| ui.ask_assistant(ask_text.clone())>"问助手拆解"</button>
                                        </div>
                                    </div>
                                    {(!bottleneck.is_empty()).then(|| view!{<p class="small preserve-lines">{bottleneck}</p>})}
                                    {(!quote.is_empty()).then(|| view!{<blockquote class="hub-snippet"><p>{quote}</p></blockquote>})}
                                </div>
                            }
                        }).collect_view()}
                    </div>
                </section>
            </Show>
        </div>
    }
}

/// 成果资料页：即时科研导出（BibTeX / 对比矩阵 / 批注笔记 / 完整研究简报）+ 正式导出内联审批解除死锁
#[component]
pub fn InstantExports() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let busy_kind = RwSignal::new(None::<String>);
    let preview = RwSignal::new(None::<(String, String, Option<String>)>);
    let approving = RwSignal::new(false);

    let pending_export_pivot = Memo::new(move |_| {
        ui.project.get().and_then(|p| {
            p.pivot_decisions
                .into_iter()
                .find(|d| d.kind == "export_complete" && d.status == "pending")
                .map(|d| d.id)
        })
    });

    let run_export = move |kind: &'static str, label: &'static str, write_file: bool| {
        if busy_kind.get_untracked().is_some() {
            return;
        }
        let project_id = ui.selected.get_untracked();
        if project_id.is_empty() {
            return;
        }
        busy_kind.set(Some(kind.into()));
        spawn_local(async move {
            match api::rpc::<Value>(Command::WorkflowExport {
                project_id: project_id.clone(),
                kind: kind.into(),
                write_file,
            })
            .await
            {
                Ok(val) => {
                    let content = val["content"].as_str().unwrap_or_default().to_owned();
                    let filename = val["filename"].as_str().unwrap_or_default().to_owned();
                    let saved_path = val["path"].as_str().map(str::to_owned);
                    let count = val["count"].as_u64().unwrap_or(0);
                    preview.set(Some((format!("{label}（{filename}）"), content.clone(), saved_path.clone())));
                    if write_file {
                        ui.notice.set(format!("已保存 {filename}（共 {count} 条内容）"));
                        if !filename.is_empty() {
                            let _ = api::invoke::<()>(
                                "open_workflow_export",
                                &json!({"projectId": project_id, "filename": filename}),
                            )
                            .await;
                        }
                    } else {
                        match copyToClipboard(&content).await {
                            Ok(_) => ui.notice.set(format!("已复制「{label}」（{count} 条）到剪贴板")),
                            Err(_) => ui.notice.set(format!("已生成「{label}」，请在下方预览区复制或点保存文件")),
                        }
                    }
                }
                Err(e) => ui.error.set(e),
            }
            busy_kind.set(None);
        });
    };

    let approve_and_export = move |_| {
        let Some(decision_id) = pending_export_pivot.get_untracked() else {
            return;
        };
        if approving.get_untracked() {
            return;
        }
        let project_id = ui.selected.get_untracked();
        approving.set(true);
        spawn_local(async move {
            let res = async {
                let _: PivotDecision = api::rpc(Command::ResolvePivot {
                    project_id: project_id.clone(),
                    decision_id,
                    approve: true,
                    reason: "研究者已在成果资料页确认当前研究范围与已知限制".into(),
                })
                .await?;
                let receipt: CommandReceipt = api::rpc(Command::ExportProject {
                    project_id,
                    destination: None,
                })
                .await?;
                Ok::<String, String>(receipt.message)
            }
            .await;
            match res {
                Ok(msg) => {
                    ui.notice.set(format!("已确认范围并启动正式导出：{msg}"));
                    ui.refresh();
                }
                Err(e) => ui.error.set(e),
            }
            approving.set(false);
        });
    };

    let cards: [(&str, &str, &str); 4] = [
        ("bibtex", "BibTeX 参考文献", "按已核验真实 DOI / arXiv / 期刊生成 references.bib，可直接导入 Overleaf / Zotero"),
        ("matrix", "文献横向对比矩阵", "导出 Markdown 对比表（问题、方法取舍、局限、最强基线与筛选状态）"),
        ("notes", "精读批注与摘录汇编", "按 PDF 页码与 DOI 汇总全部本地划选批注与在线精读笔记"),
        ("dossier", "完整科研工作简报", "一键打包研究问题、瓶颈、假设最小诊断计划、文献矩阵与 BibTeX"),
    ];

    view! {
        <div class="view">
            <Show when=move||pending_export_pivot.get().is_some()>
                <div class="alert">
                    <Icon name="info"/>
                    <span>"正式科研资料包导出需要你确认当前研究范围与已知限制（无需切专业模式，在此直接批准即可继续）。"</span>
                    <button class="button primary" type="button" disabled=move||approving.get() on:click=approve_and_export>
                        {move || if approving.get() { "正在批准并导出…" } else { "确认范围并正式导出" }}
                    </button>
                </div>
            </Show>

            <section class="panel">
                <div class="panel-top">
                    <div>
                        <h2>"即时科研导出"</h2>
                        <span class="small muted">"纯本地确定性生成、零模型幻觉，日常写论文和整理笔记随时复制或落盘"</span>
                    </div>
                </div>
                <div class="panel-body wf-export-grid">
                    {cards.into_iter().map(|(kind, label, desc)| view! {
                        <div class="wf-export-card">
                            <strong>{label}</strong>
                            <p class="small muted">{desc}</p>
                            <div class="button-row mt-12">
                                <button class="button primary" type="button" disabled=move||busy_kind.get().is_some() on:click=move |_| run_export(kind, label, false)>"复制内容"</button>
                                <button class="button" type="button" disabled=move||busy_kind.get().is_some() on:click=move |_| run_export(kind, label, true)>"保存并打开"</button>
                            </div>
                        </div>
                    }).collect_view()}
                </div>
            </section>

            <Show when=move||preview.get().is_some()>
                {move || preview.get().map(|(title, content, path)| view! {
                    <section class="panel">
                        <div class="panel-top">
                            <div>
                                <h2>{title}</h2>
                                {path.map(|p| view!{<span class="small muted mono">{p}</span>})}
                            </div>
                            <button class="text-link" type="button" on:click=move |_| preview.set(None)>"收起预览"</button>
                        </div>
                        <div class="panel-body">
                            <pre class="wf-export-preview">{content}</pre>
                        </div>
                    </section>
                })}
            </Show>
        </div>
    }
}
