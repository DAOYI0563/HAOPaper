use crate::{
    api,
    app::{Icon, Ui},
    reader::ReaderRequest,
};
use haopaper_domain::{Command, Record};
use leptos::{prelude::*, task::spawn_local};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct HubEnvironment {
    paper_search_cli: Option<String>,
    sciverse_ready: bool,
    ego_browser_path: Option<String>,
    las_portal_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VendorHint {
    pub name: String,
    pub las_tile: String,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct HubPaper {
    id: String,
    title: String,
    authors: Vec<String>,
    year: Option<u32>,
    journal: String,
    doi: Option<String>,
    pmid: Option<String>,
    arxiv_id: Option<String>,
    doc_id: Option<String>,
    unique_id: Option<String>,
    url: String,
    pdf_url: Option<String>,
    abstract_text: String,
    snippet: Option<String>,
    offset: Option<u64>,
    page_no: Option<u32>,
    citation_count: Option<u64>,
    source: String,
    is_content_accessible: bool,
    vendor: Option<VendorHint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct HubSearchResponse {
    mode: String,
    engine: String,
    total: usize,
    papers: Vec<HubPaper>,
    note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JournalMetric {
    journal: String,
    status: String,
    impact_factor: Option<String>,
    impact_factor_5y: Option<String>,
    jcr_quartile: Option<String>,
    jci: Option<String>,
    cas_upgraded: Option<String>,
    cas_top: Option<String>,
    cas_zone: Option<String>,
    esi: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct HubReadResponse {
    mode: String,
    title: String,
    doc_id: Option<String>,
    text: String,
    offset: u64,
    next_offset: Option<u64>,
    more: bool,
    landing_url: String,
    las_url: String,
    vendor: Option<VendorHint>,
    note: String,
}

#[derive(Debug, Clone)]
pub struct OnlineReaderState {
    pub title: String,
    pub mode: String,
    pub doc_id: Option<String>,
    pub doi: Option<String>,
    pub arxiv_id: Option<String>,
    pub landing_url: String,
    pub las_url: String,
    pub vendor: Option<VendorHint>,
    pub note: String,
    pub text: String,
    pub next_offset: Option<u64>,
    pub more: bool,
    pub loading_more: bool,
}

#[derive(Debug, Clone)]
struct InstitutionalCard {
    paper_id: String,
    landing_url: String,
    las_url: String,
    vendor: Option<VendorHint>,
    reason: String,
}

#[derive(Debug, Clone)]
struct DownloadedBanner {
    paper_id: String,
    filename: String,
    via: String,
    bytes: u64,
    artifact_id: Option<String>,
}

fn open_external_url(ui: Ui, url: String, prefer_ego: bool) {
    if url.trim().is_empty() {
        ui.error.set("该论文缺少可打开的链接".into());
        return;
    }
    spawn_local(async move {
        match api::invoke::<String>(
            "paper_hub_open_url",
            &json!({"url": url, "preferEgo": prefer_ego}),
        )
        .await
        {
            Ok(via) => ui
                .notice
                .set(format!("已在 {via} 中打开页面，完成验证或下载后可一键导入")),
            Err(e) => ui.error.set(e),
        }
    });
}

fn format_metric_badge(m: &JournalMetric) -> String {
    if m.status != "found" {
        return "未查到期刊指标".into();
    }
    let mut parts = Vec::new();
    if let Some(if_val) = m.impact_factor.as_deref().filter(|s| !s.is_empty()) {
        parts.push(format!("IF {if_val}"));
    }
    if let Some(q) = m.jcr_quartile.as_deref().filter(|s| !s.is_empty()) {
        parts.push(q.to_owned());
    }
    if let Some(cas) = m.cas_upgraded.as_deref().filter(|s| !s.is_empty()) {
        parts.push(cas.to_owned());
    }
    if let Some(top) = m.cas_top.as_deref().filter(|s| !s.is_empty()) {
        parts.push(top.to_owned());
    }
    if parts.is_empty() {
        "已查到（无核心指标）".into()
    } else {
        parts.join(" · ")
    }
}

/// 统一文献检索、期刊指标、在线精读、下载入库工作台（整合 paper-search / paper-sci / paper-read / paper-download）
#[component]
pub fn PaperHub() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let env = RwSignal::new(None::<HubEnvironment>);
    let mode = RwSignal::new("search".to_owned());
    let source = RwSignal::new("auto".to_owned());
    let query = RwSignal::new(String::new());
    let year = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let results = RwSignal::new(None::<HubSearchResponse>);
    let metric_results = RwSignal::new(Vec::<JournalMetric>::new());
    let inline_metrics = RwSignal::new(BTreeMap::<String, JournalMetric>::new());
    let metric_loading = RwSignal::new(None::<String>);
    let downloading_id = RwSignal::new(None::<String>);
    let downloaded_banner = RwSignal::new(None::<DownloadedBanner>);
    let institutional = RwSignal::new(None::<InstitutionalCard>);
    let reading_id = RwSignal::new(None::<String>);
    let relations_for = RwSignal::new(None::<(String, String, Vec<HubPaper>)>);
    let relations_loading = RwSignal::new(None::<String>);
    let saved_ids = RwSignal::new(BTreeSet::<String>::new());
    let saving_id = RwSignal::new(None::<String>);

    // 启动检测本机 paper-search / SciVerse / ego-browser 环境
    Effect::new(move |_| {
        spawn_local(async move {
            if let Ok(info) = api::invoke::<HubEnvironment>("paper_hub_env", &json!({})).await {
                env.set(Some(info));
            }
        });
    });

    // 支持从「选题思路」等页面带词跳转检索近邻文献
    Effect::new(move |_| {
        if let Some(q) = ui.hub_query.get() {
            query.set(q);
            mode.set("search".into());
            ui.hub_query.set(None);
        }
    });

    let save_to_library = move |paper: HubPaper| {
        let project_id = ui.selected.get_untracked();
        if project_id.is_empty() {
            ui.error.set("请先创建或打开一个科研项目再加入文献库".into());
            return;
        }
        if saving_id.get_untracked().is_some() {
            return;
        }
        let pid = paper.id.clone();
        saving_id.set(Some(pid.clone()));
        let metrics_badge = inline_metrics
            .get_untracked()
            .get(&paper.journal)
            .map(format_metric_badge)
            .filter(|b| !b.is_empty() && b != "未查到期刊指标");
        let body = json!({
            "title": paper.title,
            "authors": paper.authors,
            "year": paper.year,
            "journal": paper.journal,
            "doi": paper.doi,
            "pmid": paper.pmid,
            "arxiv_id": paper.arxiv_id,
            "doc_id": paper.doc_id,
            "url": paper.url,
            "pdf_url": paper.pdf_url,
            "abstract": paper.abstract_text,
            "snippet": paper.snippet,
            "citation_count": paper.citation_count,
            "source": paper.source,
            "metrics_badge": metrics_badge,
            "matrix": { "decision": "keep" }
        });
        let title = paper.title.clone();
        spawn_local(async move {
            match api::rpc::<Record>(Command::SaveWorkflowCard {
                project_id,
                kind: "prior_work".into(),
                record_id: None,
                title,
                body,
                source_refs: vec![],
            })
            .await
            {
                Ok(_) => {
                    saved_ids.update(|s| {
                        s.insert(pid);
                    });
                    ui.notice
                        .set("已加入「文献对比矩阵」，随时可补齐对比笔记或导出 BibTeX".into());
                    ui.refresh();
                }
                Err(e) => ui.error.set(e),
            }
            saving_id.set(None);
        });
    };

    let run_search = move || {
        let q = query.get_untracked().trim().to_owned();
        if q.is_empty() || busy.get_untracked() {
            return;
        }
        let m = mode.get_untracked();
        let src = source.get_untracked();
        let yr = year.get_untracked();
        busy.set(true);
        institutional.set(None);
        relations_for.set(None);
        spawn_local(async move {
            if m == "metrics" {
                let journals: Vec<String> = q
                    .split([',', '，', ';', '；', '\n'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                match api::invoke::<Vec<JournalMetric>>(
                    "paper_hub_journal_metrics",
                    &json!({"journals": journals}),
                )
                .await
                {
                    Ok(list) => {
                        metric_results.set(list);
                        results.set(None);
                    }
                    Err(e) => ui.error.set(e),
                }
            } else {
                match api::invoke::<HubSearchResponse>(
                    "paper_hub_search",
                    &json!({
                        "request": {
                            "query": q,
                            "mode": m,
                            "source": src,
                            "year": yr,
                            "limit": 12
                        }
                    }),
                )
                .await
                {
                    Ok(resp) => {
                        metric_results.set(Vec::new());
                        results.set(Some(resp));
                    }
                    Err(e) => ui.error.set(e),
                }
            }
            busy.set(false);
        });
    };

    let open_online_read = move |paper: HubPaper| {
        if reading_id.get_untracked().is_some() {
            return;
        }
        let pid = paper.id.clone();
        reading_id.set(Some(pid));
        let start_offset = paper.offset.unwrap_or(0);
        spawn_local(async move {
            match api::invoke::<HubReadResponse>(
                "paper_hub_read_online",
                &json!({
                    "request": {
                        "title": paper.title,
                        "doc_id": paper.doc_id,
                        "doi": paper.doi,
                        "arxiv_id": paper.arxiv_id,
                        "url": paper.url,
                        "offset": start_offset,
                        "limit": 16384
                    }
                }),
            )
            .await
            {
                Ok(resp) => {
                    ui.online_reader.set(Some(OnlineReaderState {
                        title: resp.title,
                        mode: resp.mode,
                        doc_id: resp.doc_id,
                        doi: paper.doi,
                        arxiv_id: paper.arxiv_id,
                        landing_url: resp.landing_url,
                        las_url: resp.las_url,
                        vendor: resp.vendor,
                        note: resp.note,
                        text: resp.text,
                        next_offset: resp.next_offset,
                        more: resp.more,
                        loading_more: false,
                    }));
                }
                Err(e) => ui.error.set(e),
            }
            reading_id.set(None);
        });
    };

    let trigger_download = move |paper: HubPaper| {
        if downloading_id.get_untracked().is_some() {
            return;
        }
        let project_id = ui.selected.get_untracked();
        if project_id.is_empty() {
            ui.error.set("请先创建或打开一个科研项目再下载论文".into());
            return;
        }
        let pid = paper.id.clone();
        downloading_id.set(Some(pid.clone()));
        institutional.set(None);
        downloaded_banner.set(None);
        spawn_local(async move {
            match api::invoke::<Value>(
                "paper_hub_download",
                &json!({
                    "projectId": project_id,
                    "request": {
                        "title": paper.title,
                        "authors": paper.authors,
                        "year": paper.year,
                        "doi": paper.doi,
                        "paper_id": paper.id,
                        "arxiv_id": paper.arxiv_id,
                        "source": paper.source,
                        "pdf_url": paper.pdf_url,
                        "url": paper.url
                    }
                }),
            )
            .await
            {
                Ok(val) => {
                    if val["status"] == "downloaded" {
                        let filename = val["filename"].as_str().unwrap_or("paper.pdf").to_owned();
                        let via = val["via"].as_str().unwrap_or("自动下载").to_owned();
                        let bytes = val["bytes"].as_u64().unwrap_or(0);
                        let artifact_id = val["artifact_id"].as_str().map(str::to_owned);
                        ui.notice.set(format!("已下载并导入当前项目：{filename}"));
                        downloaded_banner.set(Some(DownloadedBanner {
                            paper_id: pid,
                            filename,
                            via,
                            bytes,
                            artifact_id,
                        }));
                        ui.refresh();
                    } else {
                        let vendor =
                            serde_json::from_value::<VendorHint>(val["vendor"].clone()).ok();
                        institutional.set(Some(InstitutionalCard {
                            paper_id: pid,
                            landing_url: val["landing_url"].as_str().unwrap_or("").to_owned(),
                            las_url: val["las_url"].as_str().unwrap_or("").to_owned(),
                            vendor,
                            reason: val["reason"]
                                .as_str()
                                .unwrap_or("需要机构授权下载")
                                .to_owned(),
                        }));
                    }
                }
                Err(e) => ui.error.set(e),
            }
            downloading_id.set(None);
        });
    };

    let fetch_relations = move |paper: HubPaper, relation: &'static str| {
        if relations_loading.get_untracked().is_some() {
            return;
        }
        let pid = paper.id.clone();
        let label = if relation == "references" {
            "参考文献"
        } else {
            "施引文献"
        };
        relations_loading.set(Some(pid.clone()));
        spawn_local(async move {
            match api::invoke::<Vec<HubPaper>>(
                "paper_hub_relations",
                &json!({
                    "request": {
                        "relation": relation,
                        "doi": paper.doi,
                        "paper_id": paper.id,
                        "arxiv_id": paper.arxiv_id,
                        "unique_id": paper.unique_id,
                        "limit": 10
                    }
                }),
            )
            .await
            {
                Ok(items) => {
                    relations_for.set(Some((pid, label.to_owned(), items)));
                }
                Err(e) => ui.error.set(e),
            }
            relations_loading.set(None);
        });
    };

    let lookup_inline_metric = move |journal: String| {
        if journal.trim().is_empty() || metric_loading.get_untracked().is_some() {
            return;
        }
        metric_loading.set(Some(journal.clone()));
        spawn_local(async move {
            match api::invoke::<Vec<JournalMetric>>(
                "paper_hub_journal_metrics",
                &json!({"journals": [journal.clone()]}),
            )
            .await
            {
                Ok(mut list) => {
                    if let Some(item) = list.pop() {
                        inline_metrics.update(|map| {
                            map.insert(journal, item);
                        });
                    }
                }
                Err(e) => ui.error.set(e),
            }
            metric_loading.set(None);
        });
    };

    view! {
        <div class="view">
            // 顶部极简环境胶囊：零配置感知本机 paper-search / SciVerse / ego-browser
            <div class="hub-env-bar">
                <div class="hub-env-pills">
                    <span class="hub-env-pill" class:ready=move||env.get().and_then(|e|e.paper_search_cli).is_some()>
                        <span class="dot" class:active=move||env.get().and_then(|e|e.paper_search_cli).is_some()></span>
                        "paper-search"
                    </span>
                    <span class="hub-env-pill" class:ready=move||env.get().is_some_and(|e|e.sciverse_ready)>
                        <span class="dot" class:active=move||env.get().is_some_and(|e|e.sciverse_ready)></span>
                        "SciVerse 全文"
                    </span>
                    <span class="hub-env-pill" class:ready=move||env.get().and_then(|e|e.ego_browser_path).is_some()>
                        <span class="dot" class:active=move||env.get().and_then(|e|e.ego_browser_path).is_some()></span>
                        "ego-browser"
                    </span>
                </div>
                <button class="text-link" type="button" on:click=move |_|{
                    let url = env.get_untracked().map(|e|e.las_portal_url).unwrap_or_else(||"https://www.las.ac.cn/front/dataCenter/literatureAcquisition".into());
                    open_external_url(ui, url, true);
                }>"打开中科院 LAS 所外获取 ↗"</button>
            </div>

            // 模式分段切换 + 统一搜索卡
            <section class="panel">
                <div class="panel-top">
                    <div class="tabs" role="group" aria-label="检索模式">
                        {[
                            ("search", "多源搜论文"),
                            ("sciverse_semantic", "SciVerse 语义精读"),
                            ("sciverse_meta", "SciVerse 元数据"),
                            ("snippets", "正文方法片段"),
                            ("metrics", "查期刊 IF / 分区"),
                        ].into_iter().map(|(id, label)| view! {
                            <button type="button" aria-pressed=move||if mode.get()==id{"true"}else{"false"} on:click=move |_|{
                                mode.set(id.into());
                                source.set(match id {
                                    "sciverse_semantic" => "balanced".into(),
                                    "sciverse_meta" => "papers".into(),
                                    _ => "auto".into(),
                                });
                            }>{label}</button>
                        }).collect_view()}
                    </div>
                </div>
                <form class="panel-body" on:submit=move|e|{e.prevent_default();run_search();}>
                    <div class="hub-search-row">
                        <input
                            class="hub-search-input"
                            aria-label="学术检索输入"
                            required
                            prop:value=move||query.get()
                            on:input=move|e|query.set(event_target_value(&e))
                            placeholder=move||match mode.get().as_str() {
                                "sciverse_semantic" => "输入自然语言研究问题（如 How does massive MIMO handle pilot contamination?）…",
                                "sciverse_meta" => "输入关键词或精确 DOI（10.xxxx/...）…",
                                "snippets" => "搜索论文正文中的 Methods / 参数设置 / 写法线索…",
                                "metrics" => "输入期刊名称（多个用逗号分隔，如 Nature, IEEE Transactions on Communications）…",
                                _ => "输入论文关键词、标题或 DOI（10.xxxx/...）…",
                            }
                        />
                        <Show when=move||mode.get()=="search">
                            <select class="hub-source-select" aria-label="检索平台" prop:value=move||source.get() on:change=move|e|source.set(event_target_value(&e))>
                                <option value="auto">"自动多源"</option>
                                <option value="crossref">"Crossref"</option>
                                <option value="openalex">"OpenAlex"</option>
                                <option value="semantic_scholar">"Semantic Scholar"</option>
                                <option value="arxiv">"arXiv"</option>
                                <option value="ieee">"IEEE Xplore"</option>
                                <option value="springer">"Springer"</option>
                                <option value="scopus">"Scopus / Elsevier"</option>
                                <option value="pubmed">"PubMed"</option>
                                <option value="europepmc">"Europe PMC"</option>
                                <option value="dblp">"DBLP"</option>
                                <option value="openreview">"OpenReview"</option>
                                <option value="acm">"ACM"</option>
                                <option value="core">"CORE"</option>
                            </select>
                            <input class="hub-year-input" aria-label="年份过滤" placeholder="年份(可选)" prop:value=move||year.get() on:input=move|e|year.set(event_target_value(&e))/>
                        </Show>
                        <Show when=move||mode.get()=="sciverse_semantic">
                            <select class="hub-source-select" aria-label="语义召回模式" prop:value=move||source.get() on:change=move|e|source.set(event_target_value(&e))>
                                <option value="balanced">"均衡模式 (Hybrid)"</option>
                                <option value="fast">"极速模式 (ES)"</option>
                                <option value="quality">"深度模式 (多子查询)"</option>
                            </select>
                        </Show>
                        <Show when=move||mode.get()=="sciverse_meta">
                            <select class="hub-source-select" aria-label="实体类型" prop:value=move||source.get() on:change=move|e|source.set(event_target_value(&e))>
                                <option value="papers">"论文 (Papers)"</option>
                                <option value="patents">"专利 (Patents)"</option>
                                <option value="authors">"学者 (Authors)"</option>
                                <option value="sources">"期刊来源 (Sources)"</option>
                            </select>
                        </Show>
                        <button class="button primary" type="submit" disabled=move||busy.get()>
                            <Icon name="search"/>
                            {move||if busy.get(){"检索中…"}else{"搜索"}}
                        </button>
                    </div>
                </form>
            </section>

            // 期刊指标查询结果（EasyScholar）
            <Show when=move||!metric_results.get().is_empty()>
                <section class="panel">
                    <div class="panel-top"><h2>"期刊指标（EasyScholar）"</h2><span class="small muted">{move||format!("{} 本期刊", metric_results.get().len())}</span></div>
                    <div class="panel-body hub-metric-grid">
                        <For each=move||metric_results.get() key=|m|m.journal.clone() children=move|m|{
                            let found = m.status == "found";
                            view! {
                                <div class="hub-metric-card">
                                    <div class="button-row">
                                        <strong>{m.journal.clone()}</strong>
                                        <span class=if found {"tag live"} else {"tag neutral"}>{if found {"已收录"} else {"未找到"}}</span>
                                    </div>
                                    <Show when=move||found>
                                        <div class="hub-metric-tags mt-12">
                                            {m.impact_factor.clone().map(|v| view!{<span class="tag">{format!("IF {v}")}</span>})}
                                            {m.impact_factor_5y.clone().map(|v| view!{<span class="tag neutral">{format!("5年 IF {v}")}</span>})}
                                            {m.jcr_quartile.clone().map(|v| view!{<span class="tag live">{format!("JCR {v}")}</span>})}
                                            {m.cas_upgraded.clone().map(|v| view!{<span class="tag">{v}</span>})}
                                            {m.cas_top.clone().map(|v| view!{<span class="tag amber">{v}</span>})}
                                            {m.jci.clone().map(|v| view!{<span class="tag neutral">{format!("JCI {v}")}</span>})}
                                            {m.esi.clone().map(|v| view!{<span class="tag neutral">{format!("ESI {v}")}</span>})}
                                        </div>
                                    </Show>
                                </div>
                            }
                        }/>
                    </div>
                </section>
            </Show>

            // 论文检索 / 语义精读 / 正文片段结果列表
            <Show when=move||results.get().is_some()>
                {move || results.get().map(|resp| {
                    let note = resp.note.clone();
                    let engine_name = resp.engine.clone();
                    let papers = resp.papers.clone();
                    let count = papers.len();
                    view! {
                        <section class="panel">
                            <div class="panel-top">
                                <h2>{format!("检索结果（{count} 篇）")}</h2>
                                <span class="small muted">{engine_name}</span>
                            </div>
                            {note.map(|n| view!{
                                <div class="panel-body" style:padding-bottom="0">
                                    <div class="empty-note">{n}</div>
                                </div>
                            })}
                            {if papers.is_empty() {
                                view! {
                                    <div class="panel-body empty-state"><Icon name="search"/><h3>"没有找到匹配的文献"</h3><p>"可以尝试改用英文关键词、放宽年份过滤，或切换「SciVerse 语义精读」。"</p></div>
                                }.into_any()
                            } else {
                                view! {
                                    <div class="hub-paper-list">
                                        {papers.into_iter().map(|paper| {
                                        let p_read = paper.clone();
                                        let p_dl = paper.clone();
                                        let p_save = paper.clone();
                                        let p_ask = paper.clone();
                                        let p_cite = paper.clone();
                                        let p_ref = paper.clone();
                                        let pid_dl = paper.id.clone();
                                        let pid_dl_lbl = paper.id.clone();
                                        let pid_save = paper.id.clone();
                                        let pid_save_lbl = paper.id.clone();
                                        let pid_saved_chk = paper.id.clone();
                                        let pid_read = paper.id.clone();
                                        let pid_read_lbl = paper.id.clone();
                                        let pid_rel = paper.id.clone();
                                        let pid_rel_ref = paper.id.clone();
                                        let pid_banner = paper.id.clone();
                                        let pid_inst = paper.id.clone();
                                        let pid_rel_view = paper.id.clone();
                                        let journal_name = paper.journal.clone();
                                        let journal_lookup = paper.journal.clone();
                                        let journal_key = paper.journal.clone();
                                        let journal_btn_key = paper.journal.clone();
                                        let can_fast_read = paper.is_content_accessible || paper.arxiv_id.is_some();
                                        let authors_line = if paper.authors.is_empty() {
                                            String::new()
                                        } else {
                                            let take: Vec<_> = paper.authors.iter().take(4).cloned().collect();
                                            let suffix = if paper.authors.len() > 4 { " 等" } else { "" };
                                            format!("{}{suffix}", take.join(", "))
                                        };
                                        let url_open = if !paper.url.is_empty() {
                                            paper.url.clone()
                                        } else {
                                            paper.doi.as_ref().map(|d| format!("https://doi.org/{d}")).unwrap_or_default()
                                        };
                                        let las_fallback = env.get_untracked().map(|e|e.las_portal_url).unwrap_or_else(||"https://www.las.ac.cn/front/dataCenter/literatureAcquisition".into());
                                        let vendor_badge = paper.vendor.as_ref().map(|v| v.name.clone());

                                        view! {
                                            <article class="hub-paper-card">
                                                <div class="hub-paper-head">
                                                    <h3>{paper.title.clone()}</h3>
                                                    <div class="hub-paper-badges">
                                                        {paper.year.map(|y| view!{<span class="tag neutral">{y.to_string()}</span>})}
                                                        {paper.citation_count.map(|c| view!{<span class="tag neutral">{format!("引用 {c}")}</span>})}
                                                        {vendor_badge.map(|v| view!{<span class="tag neutral">{v}</span>})}
                                                        <span class="tag">{paper.source.clone()}</span>
                                                    </div>
                                                </div>
                                                <div class="hub-paper-meta">
                                                    {(!authors_line.is_empty()).then(|| view!{<span>{authors_line}</span>})}
                                                    {(!journal_name.is_empty()).then(|| {
                                                        let j_for_check = journal_key.clone();
                                                        let j_for_btn = journal_btn_key.clone();
                                                        let j_for_click = journal_lookup.clone();
                                                        view! {
                                                            <span class="hub-journal-inline">
                                                                <em>{journal_name.clone()}</em>
                                                                {move || {
                                                                    if let Some(m) = inline_metrics.get().get(&j_for_check) {
                                                                        view! { <span class="tag live">{format_metric_badge(m)}</span> }.into_any()
                                                                    } else {
                                                                        let is_busy = metric_loading.get().as_deref() == Some(j_for_btn.as_str());
                                                                        let j_click = j_for_click.clone();
                                                                        view! {
                                                                            <button class="hub-mini-btn" type="button" disabled=is_busy on:click=move |_| lookup_inline_metric(j_click.clone())>
                                                                                {if is_busy { "查询中…" } else { "查 IF/分区" }}
                                                                            </button>
                                                                        }.into_any()
                                                                    }
                                                                }}
                                                            </span>
                                                        }
                                                    })}
                                                    {paper.doi.clone().map(|d| view!{<span class="mono">{format!("DOI: {d}")}</span>})}
                                                </div>
                                                {paper.snippet.clone().map(|s| view!{
                                                    <blockquote class="hub-snippet">
                                                        <span class="small muted mono">{format!("匹配正文片段{}", paper.page_no.map(|p| format!(" · 第 {p} 页")).unwrap_or_default())}</span>
                                                        <p>{s}</p>
                                                    </blockquote>
                                                })}
                                                {(!paper.abstract_text.is_empty() && paper.snippet.is_none()).then(|| {
                                                    let short: String = paper.abstract_text.chars().take(240).collect();
                                                    let suffix = if paper.abstract_text.chars().count() > 240 { "…" } else { "" };
                                                    view! { <p class="hub-abstract">{format!("{short}{suffix}")}</p> }
                                                })}

                                                // 核心动作：在线精读 / 加入文献矩阵 / 下载 PDF 入库 / 问助手解读 / 施引参考 / 机构获取(LAS)
                                                <div class="button-row mt-12">
                                                    <button
                                                        class=if can_fast_read { "button primary" } else { "button" }
                                                        type="button"
                                                        disabled=move||reading_id.get().as_deref()==Some(pid_read.as_str())
                                                        on:click=move |_| open_online_read(p_read.clone())
                                                    >
                                                        <Icon name="book"/>
                                                        {move||if reading_id.get().as_deref()==Some(pid_read_lbl.as_str()) {"读取正文中…"} else if can_fast_read {"在线精读全文"} else {"在线阅读"}}
                                                    </button>
                                                    <button
                                                        class="button"
                                                        type="button"
                                                        disabled=move||saving_id.get().as_deref()==Some(pid_save.as_str())
                                                        on:click=move |_| save_to_library(p_save.clone())
                                                    >
                                                        <Icon name="plus"/>
                                                        {move||if saving_id.get().as_deref()==Some(pid_save_lbl.as_str()) {"入库中…"} else if saved_ids.get().contains(&pid_saved_chk) {"已入矩阵 ✓"} else {"加入文献库"}}
                                                    </button>
                                                    <button
                                                        class="button"
                                                        type="button"
                                                        disabled=move||downloading_id.get().as_deref()==Some(pid_dl.as_str())
                                                        on:click=move |_| trigger_download(p_dl.clone())
                                                    >
                                                        <Icon name="download"/>
                                                        {move||if downloading_id.get().as_deref()==Some(pid_dl_lbl.as_str()) {"下载校验中…"} else {"下载 PDF 入库"}}
                                                    </button>
                                                    <button
                                                        class="button quiet"
                                                        type="button"
                                                        on:click=move |_| {
                                                            let snippet_or_abs = p_ask
                                                                .snippet
                                                                .as_deref()
                                                                .filter(|s| !s.is_empty())
                                                                .unwrap_or(&p_ask.abstract_text);
                                                            let excerpt: String = snippet_or_abs.chars().take(600).collect();
                                                            ui.ask_assistant(format!(
                                                                "请帮我快速精读并评估这篇搜到的论文与我当前项目的关系：\n标题：{}\n年份/期刊：{} {}\nDOI：{}\n摘要/片段：{excerpt}\n\n请拆解：1) 核心方法取舍；2) 隐含假设与局限；3) 是否可作为最强基线或近邻对照。",
                                                                p_ask.title,
                                                                p_ask.year.map(|y| y.to_string()).unwrap_or_default(),
                                                                p_ask.journal,
                                                                p_ask.doi.as_deref().unwrap_or("无"),
                                                            ));
                                                        }
                                                    >"问助手"</button>
                                                    <button
                                                        class="button quiet"
                                                        type="button"
                                                        disabled=move||relations_loading.get().as_deref()==Some(pid_rel.as_str())
                                                        on:click=move |_| fetch_relations(p_cite.clone(), "citations")
                                                    >"施引"</button>
                                                    <button
                                                        class="button quiet"
                                                        type="button"
                                                        disabled=move||relations_loading.get().as_deref()==Some(pid_rel_ref.as_str())
                                                        on:click=move |_| fetch_relations(p_ref.clone(), "references")
                                                    >"参考文献"</button>
                                                    {(!url_open.is_empty()).then(|| {
                                                        let u_ego = url_open.clone();
                                                        let u_las = las_fallback.clone();
                                                        view! {
                                                            <button class="button quiet" type="button" on:click=move |_| open_external_url(ui, u_ego.clone(), true)>"机构页 (ego)"</button>
                                                            <button class="button quiet" type="button" on:click=move |_| open_external_url(ui, u_las.clone(), true)>"LAS 所外获取"</button>
                                                        }
                                                    })}
                                                </div>

                                                // 下载入库成功横幅：一键直开内置 PDF 批注阅读器！
                                                {move || downloaded_banner.get().filter(|b| b.paper_id == pid_banner).map(|b| {
                                                    let art_id = b.artifact_id.clone();
                                                    let proj_id = ui.selected.get_untracked();
                                                    view! {
                                                        <div class="hub-inline-ok mt-12">
                                                            <span>{format!("已通过 {} 下载 {}（{:.1} KB）并导入当前项目", b.via, b.filename, b.bytes as f64 / 1024.0)}</span>
                                                            {art_id.map(|aid| view! {
                                                                <button class="button primary" type="button" on:click=move |_| ui.reader.set(Some(ReaderRequest { project_id: proj_id.clone(), artifact_id: aid.clone(), page: 1 }))>"立即阅读并批注"</button>
                                                            })}
                                                        </div>
                                                    }
                                                })}

                                                // 订阅墙论文：清晰移交给可见 ego-browser + 中科院 LAS 所外获取（绝不绕过验证码）
                                                {move || institutional.get().filter(|c| c.paper_id == pid_inst).map(|c| {
                                                    let u_land = c.landing_url.clone();
                                                    let u_las = c.las_url.clone();
                                                    view! {
                                                        <div class="hub-inst-box mt-12">
                                                            <strong>{c.vendor.as_ref().map(|v| format!("需要机构订阅授权 · {}（LAS 入口：{}）", v.name, v.las_tile)).unwrap_or_else(|| "需要机构订阅授权".into())}</strong>
                                                            <p class="small muted">{c.vendor.as_ref().map(|v| v.hint.clone()).unwrap_or_else(|| c.reason.clone())}</p>
                                                            <div class="button-row mt-12">
                                                                {(!u_land.is_empty()).then(|| view!{
                                                                    <button class="button primary" type="button" on:click=move |_| open_external_url(ui, u_land.clone(), true)>"用 ego-browser 打开论文页"</button>
                                                                })}
                                                                <button class="button" type="button" on:click=move |_| open_external_url(ui, u_las.clone(), true)>"打开 LAS 所外获取"</button>
                                                                <button class="button quiet" type="button" on:click=move |_| ui.import(false)>"已下载？点此导入 PDF"</button>
                                                            </div>
                                                        </div>
                                                    }
                                                })}

                                                // 施引 / 参考文献内联展开
                                                {move || relations_for.get().filter(|(id, _, _)| id == &pid_rel_view).map(|(_, label, items)| view! {
                                                    <div class="hub-rel-box mt-12">
                                                        <div class="button-row" style:justify-content="space-between">
                                                            <strong class="small">{format!("{label}（{} 篇）", items.len())}</strong>
                                                            <button class="text-link" type="button" on:click=move |_| relations_for.set(None)>"收起"</button>
                                                        </div>
                                                        {if items.is_empty() {
                                                            view!{<p class="small muted">"暂未查到相关引文条目。"</p>}.into_any()
                                                        } else {
                                                            items.into_iter().map(|rel| {
                                                                let r_read = rel.clone();
                                                                let r_dl = rel.clone();
                                                                view! {
                                                                    <div class="hub-rel-row">
                                                                        <div>
                                                                            <strong>{rel.title.clone()}</strong>
                                                                            <span class="small muted">{format!("{}{}", rel.year.map(|y| format!("{y} · ")).unwrap_or_default(), rel.journal)}</span>
                                                                        </div>
                                                                        <div class="button-row">
                                                                            <button class="text-link" type="button" on:click=move |_| open_online_read(r_read.clone())>"精读"</button>
                                                                            <button class="text-link" type="button" on:click=move |_| trigger_download(r_dl.clone())>"下载"</button>
                                                                        </div>
                                                                    </div>
                                                                }
                                                            }).collect_view().into_any()
                                                        }}
                                                    </div>
                                                })}
                                            </article>
                                        }
                                    }).collect_view()}
                                    </div>
                                }.into_any()
                            }}
                        </section>
                    }
                })}
            </Show>
        </div>
    }
}

/// 顶层在线全文精读弹窗（挂载在 `.app` 外层，共享 `inert` 焦点隔离与 `Esc` 关闭）
#[component]
pub fn OnlineReaderModal() -> impl IntoView {
    let ui = expect_context::<Ui>();
    let note_tag = RwSignal::new("方法取舍".to_owned());
    let note_quote = RwSignal::new(String::new());
    let note_takeaway = RwSignal::new(String::new());
    let saving_note = RwSignal::new(false);

    let save_reading_note = move |title: String, doi: Option<String>, url: String| {
        if saving_note.get_untracked() {
            return;
        }
        let takeaway = note_takeaway.get_untracked().trim().to_owned();
        let quote = note_quote.get_untracked().trim().to_owned();
        if takeaway.is_empty() && quote.is_empty() {
            ui.error.set("请填写精读笔记或原文摘录".into());
            return;
        }
        let project_id = ui.selected.get_untracked();
        if project_id.is_empty() {
            ui.error.set("请先打开一个科研项目再保存笔记".into());
            return;
        }
        let tag = note_tag.get_untracked();
        let card_title = if takeaway.is_empty() {
            format!("{} · 原文摘录", title.chars().take(36).collect::<String>())
        } else {
            takeaway.chars().take(48).collect::<String>()
        };
        saving_note.set(true);
        spawn_local(async move {
            match api::rpc::<Record>(Command::SaveWorkflowCard {
                project_id,
                kind: "reading_note".into(),
                record_id: None,
                title: card_title,
                body: json!({
                    "paper_title": title,
                    "doi": doi,
                    "url": url,
                    "tag": tag,
                    "quote": quote,
                    "takeaway": takeaway,
                }),
                source_refs: vec![],
            })
            .await
            {
                Ok(_) => {
                    note_quote.set(String::new());
                    note_takeaway.set(String::new());
                    ui.notice.set("精读笔记已保存，已同步进入「文献对比矩阵」与导出汇编".into());
                    ui.refresh();
                }
                Err(e) => ui.error.set(e),
            }
            saving_note.set(false);
        });
    };

    let load_more_online = move |_| {
        let Some(cur) = ui.online_reader.get_untracked() else {
            return;
        };
        let Some(next_off) = cur.next_offset else {
            return;
        };
        if cur.loading_more {
            return;
        }
        ui.online_reader.update(|slot| {
            if let Some(s) = slot {
                s.loading_more = true;
            }
        });
        spawn_local(async move {
            match api::invoke::<HubReadResponse>(
                "paper_hub_read_online",
                &json!({
                    "request": {
                        "title": cur.title,
                        "doc_id": cur.doc_id,
                        "doi": cur.doi,
                        "arxiv_id": cur.arxiv_id,
                        "url": cur.landing_url,
                        "offset": next_off,
                        "limit": 16384
                    }
                }),
            )
            .await
            {
                Ok(resp) => {
                    ui.online_reader.update(|slot| {
                        if let Some(s) = slot {
                            s.text.push_str(&resp.text);
                            s.next_offset = resp.next_offset;
                            s.more = resp.more;
                            s.loading_more = false;
                        }
                    });
                }
                Err(e) => {
                    ui.error.set(e);
                    ui.online_reader.update(|slot| {
                        if let Some(s) = slot {
                            s.loading_more = false;
                        }
                    });
                }
            }
        });
    };

    view! {
        <Show when=move||ui.online_reader.get().is_some()>
            {move || ui.online_reader.get().map(|st| {
                let is_inst = st.mode == "institutional_required";
                let u_land = st.landing_url.clone();
                let u_las = st.las_url.clone();
                view! {
                    <div class="modal-backdrop" style:z-index="110" on:click=move |_| ui.online_reader.set(None)>
                        <section class="app-dialog hub-online-dialog" role="dialog" aria-modal="true" aria-label="在线全文阅读" on:click=|e| e.stop_propagation()>
                            <div class="dialog-header">
                                <div>
                                    <h2>{st.title.clone()}</h2>
                                    <span class="small muted">{st.note.clone()}</span>
                                </div>
                                <button class="icon-button" aria-label="关闭在线阅读" on:click=move |_| ui.online_reader.set(None) autofocus><Icon name="close"/></button>
                            </div>
                            <div class="dialog-content">
                                {if is_inst {
                                    view! {
                                        <div class="hub-inst-box">
                                            <strong>{st.vendor.as_ref().map(|v| format!("出版商：{} · LAS 入口：{}", v.name, v.las_tile)).unwrap_or_else(|| "需要机构授权在线阅读".into())}</strong>
                                            <p class="mt-12">{st.vendor.as_ref().map(|v| v.hint.clone()).unwrap_or_else(|| st.note.clone())}</p>
                                            <div class="button-row mt-16">
                                                {(!u_land.is_empty()).then(|| view!{
                                                    <button class="button primary" type="button" on:click=move |_| open_external_url(ui, u_land.clone(), true)>"用 ego-browser 打开论文页"</button>
                                                })}
                                                <button class="button" type="button" on:click=move |_| open_external_url(ui, u_las.clone(), true)>"打开中科院 LAS 所外获取"</button>
                                                <button class="button quiet" type="button" on:click=move |_| { ui.online_reader.set(None); ui.import(false); }>"已保存 PDF？导入阅读"</button>
                                            </div>
                                        </div>
                                    }.into_any()
                                } else {
                                    let u_open = st.landing_url.clone();
                                    let has_more = st.more;
                                    let loading_more = st.loading_more;
                                    let note_paper = st.title.clone();
                                    let note_doi = st.doi.clone();
                                    let note_url = st.landing_url.clone();
                                    let ask_paper = st.title.clone();
                                    let ask_doi = st.doi.clone();
                                    let ask_excerpt: String = st.text.chars().take(1200).collect();
                                    view! {
                                        <div class="hub-note-bar mb-12">
                                            <div class="button-row" style:justify-content="space-between">
                                                <strong class="small">"边读边记（自动锚定 DOI / 标题进入项目笔记流）"</strong>
                                                <button class="button quiet" type="button" on:click=move |_| {
                                                    ui.online_reader.set(None);
                                                    ui.ask_assistant(format!(
                                                        "我正在精读论文《{ask_paper}》{}，以下是正文前段节选：\n{ask_excerpt}\n\n请帮我提炼它的核心机制、隐含假设、最强对比基线以及值得怀疑的薄弱点。",
                                                        ask_doi.as_deref().map(|d| format!("（DOI: {d}）")).unwrap_or_default()
                                                    ));
                                                }><Icon name="idea"/>"发给右侧助手解读"</button>
                                            </div>
                                            <div class="form-grid mt-12">
                                                <div class="field">
                                                    <label>"笔记标签"</label>
                                                    <select prop:value=move||note_tag.get() on:change=move|e|note_tag.set(event_target_value(&e))>
                                                        <option value="方法取舍">"方法取舍"</option>
                                                        <option value="局限/瓶颈">"局限/瓶颈"</option>
                                                        <option value="证据">"原文证据"</option>
                                                        <option value="反例">"反例/异议"</option>
                                                    </select>
                                                </div>
                                                <div class="field">
                                                    <label>"核心收获 / 批注"</label>
                                                    <input prop:value=move||note_takeaway.get() on:input=move|e|note_takeaway.set(event_target_value(&e)) placeholder="一句总结关键发现或局限…"/>
                                                </div>
                                            </div>
                                            <div class="button-row mt-12">
                                                <input style:flex="1" prop:value=move||note_quote.get() on:input=move|e|note_quote.set(event_target_value(&e)) placeholder="可选：粘贴下方关键原文片段作为溯源引文"/>
                                                <button class="button primary" type="button" disabled=move||saving_note.get() on:click=move |_| save_reading_note(note_paper.clone(), note_doi.clone(), note_url.clone())>
                                                    {move||if saving_note.get(){"保存中…"}else{"存为精读笔记"}}
                                                </button>
                                            </div>
                                        </div>
                                        <div class="hub-online-text">{st.text.clone()}</div>
                                        <div class="button-row mt-16">
                                            {has_more.then(|| view!{
                                                <button class="button primary" type="button" disabled=loading_more on:click=load_more_online>
                                                    {if loading_more { "正在加载下一段…" } else { "继续加载下一段全文" }}
                                                </button>
                                            })}
                                            {(!u_open.is_empty()).then(|| view!{
                                                <button class="button quiet" type="button" on:click=move |_| open_external_url(ui, u_open.clone(), true)>"在浏览器打开原页 ↗"</button>
                                            })}
                                        </div>
                                    }.into_any()
                                }}
                            </div>
                        </section>
                    </div>
                }
            })}
        </Show>
    }
}
