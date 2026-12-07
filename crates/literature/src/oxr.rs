use crate::{
    client_with_proxy, effective_proxy,
    mineru::{CanonicalBlock, CanonicalDocument, inspect_quality},
};
use anyhow::{Context, Result, bail};
use base64::Engine as _;
use haopaper_domain::new_id;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    io::Write,
    path::{Component, Path, PathBuf},
    sync::OnceLock,
};

pub const DEFAULT_OXR_BASE_URL: &str = "https://oxr.example.com/v1";
pub const OXR_KEY_ENV: &str = "local_API_KEY";
pub const MAX_OXR_UPLOAD_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_LOCAL_MARKDOWN_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct OxrSubmissionUnknown(pub String);

/// Transient OXR failures (502/503/504/timeouts) are retried a bounded number of
/// times; the final failure is reported so the caller can fall back to MinerU.
pub const OXR_MAX_ATTEMPTS: usize = 3;

/// True for gateway/timeout failures worth another attempt. Exposed so the
/// classification itself is testable.
pub fn is_transient_oxr_message(message: &str) -> bool {
    [
        "HTTP 502",
        "HTTP 503",
        "HTTP 504",
        "timed out",
        "timeout",
        "连接中断",
        "响应中断",
    ]
    .iter()
    .any(|needle| message.contains(needle))
}

async fn oxr_with_retry<F, Fut, T>(operation: &str, mut call: F) -> Result<T>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    let mut last = None;
    for attempt in 1..=OXR_MAX_ATTEMPTS {
        match call().await {
            Ok(value) => return Ok(value),
            Err(error) => {
                let message = error.to_string();
                if !is_transient_oxr_message(&message) || attempt == OXR_MAX_ATTEMPTS {
                    return Err(error);
                }
                last = Some(message);
                tokio::time::sleep(std::time::Duration::from_millis(400 * attempt as u64)).await;
            }
        }
    }
    bail!("{operation}在 {} 次尝试后仍失败：{}", OXR_MAX_ATTEMPTS, last.unwrap_or_default())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OxrHealth {
    pub status: String,
    pub model: Option<String>,
    pub api: bool,
    pub layout: bool,
    pub model_ready: bool,
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OxrPoll {
    pub status: String,
    pub result: Option<Value>,
    pub metadata: Option<Value>,
    pub error: Option<String>,
}

pub fn env_oxr_token_available() -> bool {
    std::env::var(OXR_KEY_ENV)
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
}

pub fn resolve_oxr_token(saved: Option<&str>) -> Option<(String, &'static str)> {
    if let Some(token) = saved.map(str::trim).filter(|s| !s.is_empty()) {
        return Some((token.to_owned(), "saved"));
    }
    std::env::var(OXR_KEY_ENV)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(|s| (s, "env"))
}

pub fn normalize_oxr_base(base: &str) -> Result<String> {
    let raw = if base.trim().is_empty() {
        DEFAULT_OXR_BASE_URL
    } else {
        base.trim()
    };
    let validated = haopaper_domain::request_url(raw, "")?;
    let trimmed = validated.trim_end_matches('/');
    let stripped = trimmed.strip_suffix("/v1").unwrap_or(trimmed);
    Ok(stripped.to_owned())
}

pub struct OxrClient {
    base: String,
    http: reqwest::Client,
}

impl OxrClient {
    pub fn new_with_proxy(base_url: &str, proxy_url: Option<&str>) -> Result<Self> {
        let base = normalize_oxr_base(base_url)?;
        // Follow oxr-selfhosted protocol: use system proxy by default unless HAOPaper overrides it.
        let proxy = effective_proxy(proxy_url);
        let http = client_with_proxy(proxy.as_deref())?;
        Ok(Self { base, http })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    pub async fn health(&self, token: &str) -> Result<OxrHealth> {
        let url = format!("{}/v1/oxr/health", self.base);
        let token = token.to_owned();
        oxr_with_retry("OXR 健康检查", || {
            let url = url.clone();
            let token = token.clone();
            async move {
                let response = self
                    .http
                    .get(&url)
                    .bearer_auth(&token)
                    .send()
                    .await
                    .map_err(|e| anyhow::anyhow!("无法连接 OXR 服务：{}", e.without_url()))?;
                let status_code = response.status();
                let text = response
                    .text()
                    .await
                    .map_err(|e| anyhow::anyhow!("读取 OXR 健康检查响应失败：{}", e.without_url()))?;
                if !status_code.is_success() {
                    bail!("OXR 健康检查失败（HTTP {}）", status_code.as_u16());
                }
                let raw: Value = serde_json::from_str(&text)
                    .with_context(|| "OXR 健康检查返回的不是有效 JSON")?;
                let components = &raw["components"];
                Ok(OxrHealth {
                    status: raw["status"].as_str().unwrap_or("unknown").to_owned(),
                    model: raw["model"].as_str().map(str::to_owned),
                    api: components["api"].as_bool().unwrap_or(false),
                    layout: components["layout"].as_bool().unwrap_or(false),
                    model_ready: components["model"].as_bool().unwrap_or(false),
                    raw,
                })
            }
        })
        .await
    }

    pub async fn submit_pdf(&self, path: &Path, token: &str) -> Result<String> {
        let meta = tokio::fs::metadata(path)
            .await
            .with_context(|| format!("无法读取待解析文件：{}", path.display()))?;
        if meta.len() >= MAX_OXR_UPLOAD_BYTES {
            bail!(
                "文件大小 {:.1} MiB 超过 OXR 64 MiB 网关上传限制（含表单封装开销）",
                meta.len() as f64 / (1024.0 * 1024.0)
            );
        }
        let filename = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("paper.pdf")
            .to_owned();
        let bytes = tokio::fs::read(path).await?;
        let make_part = || {
            reqwest::multipart::Part::bytes(bytes.clone())
                .file_name(filename.clone())
                .mime_str("application/pdf")
        };
        let url = format!("{}/v1/oxr/parse/async", self.base);
        let token = token.to_owned();
        // Only an explicit transient HTTP status is retried. A lost connection
        // after POSTing is still reported as submission-unknown, never retried.
        let mut last_transient = None;
        for attempt in 1..=OXR_MAX_ATTEMPTS {
            let part = make_part()?;
            let form = reqwest::multipart::Form::new()
                .part("file", part)
                .text("api_key", "local")
                .text("output_formats", "markdown")
                .text("output_formats", "json")
                .text("element_formats", r#"{"image":"base64"}"#);
            let response = self
                .http
                .post(&url)
                .bearer_auth(&token)
                .multipart(form)
                .send()
                .await
                .map_err(|e| {
                    anyhow::Error::new(OxrSubmissionUnknown(format!(
                        "OXR 提交连接中断，为避免重复提交未自动重试：{}",
                        e.without_url()
                    )))
                })?;
            let status = response.status();
            if matches!(status.as_u16(), 502 | 503 | 504) && attempt < OXR_MAX_ATTEMPTS {
                last_transient = Some(status.as_u16());
                tokio::time::sleep(std::time::Duration::from_millis(400 * attempt as u64)).await;
                continue;
            }
            let data = check_oxr_response(response, true).await?;
            let task_id = data["task_id"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| {
                    anyhow::Error::new(OxrSubmissionUnknown("OXR 提交响应缺少 task_id".into()))
                })?;
            return Ok(task_id.to_owned());
        }
        bail!(
            "OXR 提交在 {} 次尝试后仍返回瞬时错误（HTTP {}）",
            OXR_MAX_ATTEMPTS,
            last_transient.unwrap_or(0)
        )
    }

    pub async fn poll_task(&self, task_id: &str, token: &str) -> Result<OxrPoll> {
        let url = format!("{}/v1/oxr/parse/async_check", self.base);
        let task_id = task_id.to_owned();
        let token = token.to_owned();
        oxr_with_retry("OXR 状态查询", || {
            let url = url.clone();
            let task_id = task_id.clone();
            let token = token.clone();
            async move {
                let response = self
                    .http
                    .post(&url)
                    .bearer_auth(&token)
                    .form(&[("api_key", "local"), ("task_id", task_id.as_str())])
                    .send()
                    .await
                    .map_err(|e| anyhow::anyhow!("无法读取 OXR 任务状态：{}", e.without_url()))?;
                let data = check_oxr_response(response, false).await?;
                let status = data["status"]
                    .as_str()
                    .context("OXR 状态响应缺少 status 字段")?
                    .to_owned();
                Ok(OxrPoll {
                    status,
                    result: data.get("result").filter(|v| !v.is_null()).cloned(),
                    metadata: data.get("metadata").filter(|v| !v.is_null()).cloned(),
                    error: data
                        .get("error")
                        .and_then(|v| {
                            v.as_str()
                                .map(str::to_owned)
                                .or_else(|| (!v.is_null()).then(|| v.to_string()))
                        })
                        .filter(|s| !s.trim().is_empty()),
                })
            }
        })
        .await
    }
}

async fn check_oxr_response(response: reqwest::Response, submission: bool) -> Result<Value> {
    let status = response.status();
    let text = response.text().await.map_err(|e| {
        if submission {
            anyhow::Error::new(OxrSubmissionUnknown(format!(
                "OXR 提交后响应中断：{}",
                e.without_url()
            )))
        } else {
            anyhow::anyhow!("读取 OXR 响应失败：{}", e.without_url())
        }
    })?;
    if !status.is_success() {
        bail!("OXR 服务请求失败（HTTP {}）", status.as_u16());
    }
    let raw: Value = serde_json::from_str(&text).with_context(|| "OXR 响应不是有效 JSON")?;
    if raw["code"].as_i64() != Some(0) {
        let msg = raw["message"]
            .as_str()
            .or_else(|| raw["msg"].as_str())
            .or_else(|| raw["error"].as_str())
            .unwrap_or("未知错误");
        bail!("OXR 返回业务错误（code={}）：{msg}", raw["code"]);
    }
    Ok(raw["data"].clone())
}

fn data_image_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"data:image/([a-zA-Z0-9.+-]+);base64,([A-Za-z0-9+/=\r\n]+)")
            .expect("static data-image regex")
    })
}

fn md_image_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"!\[([^\]]*)\]\(([^)]+)\)").expect("static md-image regex"))
}

fn image_ext_for_mime(subtype: &str) -> &'static str {
    match subtype.to_ascii_lowercase().as_str() {
        "jpeg" | "jpg" => "jpg",
        "webp" => "webp",
        "gif" => "gif",
        "svg+xml" => "svg",
        _ => "png",
    }
}

fn extract_data_images(text: &str, root: &Path, counter: &mut usize, assets: &mut Vec<String>) -> Result<String> {
    let re = data_image_regex();
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    for caps in re.captures_iter(text) {
        let whole = caps.get(0).expect("match 0");
        out.push_str(&text[last..whole.start()]);
        let ext = image_ext_for_mime(&caps[1]);
        let payload: String = caps[2].chars().filter(|c| !c.is_whitespace()).collect();
        match base64::engine::general_purpose::STANDARD.decode(payload.as_bytes()) {
            Ok(bytes) => {
                *counter += 1;
                let rel = format!("images/fig_{:03}.{ext}", *counter);
                let target = root.join(&rel);
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut file = OpenOptions::new().create_new(true).write(true).open(&target)?;
                file.write_all(&bytes)?;
                file.sync_all()?;
                assets.push(rel.clone());
                out.push_str(&rel);
            }
            Err(_) => {
                out.push_str(whole.as_str());
            }
        }
        last = whole.end();
    }
    out.push_str(&text[last..]);
    Ok(out)
}

fn normalize_oxr_block_kind(kind: &str) -> String {
    match kind.trim().to_ascii_lowercase().as_str() {
        "formula" | "equation" | "interline_equation" | "display_formula" => "equation".into(),
        "table" => "table".into(),
        "picture" | "figure" | "image" => "image".into(),
        "title" | "heading" | "section_header" => "title".into(),
        "caption" => "caption".into(),
        "footnote" => "footnote".into(),
        "text" | "paragraph" => "text".into(),
        other if !other.is_empty() => other.to_owned(),
        _ => "text".into(),
    }
}

/// Convert an OXR async `result` (or `data` object containing `result`) into an on-disk bundle
/// (`full.md`, extracted `images/fig_*.png`, lightweight `oxr_result.json`) and a `CanonicalDocument`.
pub fn materialize_oxr_result(data: &Value, destination: &Path) -> Result<CanonicalDocument> {
    if destination.exists() {
        bail!("解析输出目录已存在，不覆盖历史版本");
    }
    let parent = destination.parent().context("解析输出路径无效")?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(".oxr-{}", new_id()));
    fs::create_dir(&temp)?;

    let outputs = data
        .get("outputs")
        .or_else(|| data.get("result").and_then(|r| r.get("outputs")))
        .context("OXR 解析结果缺少 outputs 字段")?;
    let raw_markdown = outputs["markdown"]
        .as_str()
        .context("OXR 解析结果缺少 Markdown 正文")?;

    let mut assets = Vec::new();
    let mut img_counter = 0usize;
    let markdown = extract_data_images(raw_markdown, &temp, &mut img_counter, &mut assets)?;

    let mut blocks = Vec::new();
    let mut block_seq = 0usize;
    if let Some(pages) = outputs
        .get("json")
        .and_then(|j| j.get("pages"))
        .and_then(Value::as_array)
    {
        for (page_idx, page) in pages.iter().enumerate() {
            let page_num = page
                .get("page_num")
                .and_then(Value::as_u64)
                .unwrap_or(page_idx as u64);
            let page_1 = u32::try_from(page_num + 1).unwrap_or(u32::MAX);
            let Some(page_blocks) = page.get("blocks").and_then(Value::as_array) else {
                continue;
            };
            for raw_block in page_blocks {
                block_seq += 1;
                let kind = normalize_oxr_block_kind(
                    raw_block["type"].as_str().unwrap_or("text"),
                );
                let raw_text = raw_block["content"]
                    .as_str()
                    .or_else(|| raw_block["text"].as_str())
                    .unwrap_or("");
                // Never keep megabytes of base64 image strings inside blocks/raw JSON.
                let text = if data_image_regex().is_match(raw_text) {
                    data_image_regex()
                        .replace_all(raw_text, "[embedded_image]")
                        .into_owned()
                } else {
                    raw_text.to_owned()
                };
                let mut slim_raw = raw_block.clone();
                if let Some(obj) = slim_raw.as_object_mut() {
                    if let Some(content) = obj.get("content").and_then(Value::as_str) {
                        if data_image_regex().is_match(content) {
                            obj.insert("content".into(), json!(text));
                        }
                    }
                }
                blocks.push(CanonicalBlock {
                    id: format!("p{page_1}-b{block_seq}"),
                    page: page_1,
                    kind,
                    text,
                    raw: slim_raw,
                });
            }
        }
    }
    if blocks.is_empty() {
        blocks = markdown_to_blocks(&markdown);
    }

    fs::write(temp.join("full.md"), markdown.as_bytes())?;
    assets.push("full.md".into());

    let meta_summary = json!({
        "engine": "oxr",
        "file_name": data.get("file_name").or_else(|| data.get("result").and_then(|r| r.get("file_name"))),
        "metadata": data.get("metadata"),
        "page_count": outputs.get("json").and_then(|j| j.get("pages")).and_then(Value::as_array).map(Vec::len),
        "block_count": blocks.len(),
        "image_count": img_counter,
    });
    fs::write(
        temp.join("oxr_meta.json"),
        serde_json::to_vec_pretty(&meta_summary)?,
    )?;
    assets.push("oxr_meta.json".into());

    let quality = inspect_quality(&markdown, &blocks, &temp);
    fs::rename(&temp, destination)?;
    Ok(CanonicalDocument {
        markdown,
        blocks,
        assets,
        quality,
    })
}

/// Split a Markdown paper into structured `CanonicalBlock`s (headings, display equations,
/// tables, images, and paragraphs) so imported `.md` files participate cleanly in quality checks,
/// evidence chunking, and assistant retrieval.
pub fn markdown_to_blocks(markdown: &str) -> Vec<CanonicalBlock> {
    let mut blocks = Vec::new();
    let lines: Vec<&str> = markdown.lines().collect();
    let mut i = 0usize;
    let mut page: u32 = 1;
    let mut seq = 0usize;

    let push_block = |blocks: &mut Vec<CanonicalBlock>, seq: &mut usize, page: u32, kind: &str, text: String| {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        *seq += 1;
        blocks.push(CanonicalBlock {
            id: format!("p{page}-b{}", *seq),
            page,
            kind: kind.to_owned(),
            text: trimmed.to_owned(),
            raw: json!({"source": "markdown", "kind": kind}),
        });
    };

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        if trimmed.contains('\x0c') {
            page = page.saturating_add(1);
        }
        // Display equation: $$ ... $$ (single-line or multi-line)
        if trimmed.starts_with("$$") {
            let mut buf = vec![trimmed];
            let closed_same_line = trimmed.len() > 2 && trimmed.ends_with("$$");
            i += 1;
            if !closed_same_line {
                while i < lines.len() {
                    let cur = lines[i].trim();
                    buf.push(cur);
                    i += 1;
                    if cur.ends_with("$$") {
                        break;
                    }
                }
            }
            push_block(&mut blocks, &mut seq, page, "equation", buf.join("\n"));
            continue;
        }
        // ATX heading
        if trimmed.starts_with('#') {
            push_block(&mut blocks, &mut seq, page, "title", trimmed.to_owned());
            i += 1;
            continue;
        }
        // Markdown pipe table
        if trimmed.starts_with('|') && trimmed.ends_with('|') {
            let mut buf = vec![trimmed];
            i += 1;
            while i < lines.len() {
                let cur = lines[i].trim();
                if cur.starts_with('|') {
                    buf.push(cur);
                    i += 1;
                } else {
                    break;
                }
            }
            push_block(&mut blocks, &mut seq, page, "table", buf.join("\n"));
            continue;
        }
        // HTML table
        if trimmed.to_ascii_lowercase().starts_with("<table") {
            let mut buf = vec![trimmed];
            let mut closed = trimmed.to_ascii_lowercase().contains("</table>");
            i += 1;
            while i < lines.len() && !closed {
                let cur = lines[i].trim();
                buf.push(cur);
                if cur.to_ascii_lowercase().contains("</table>") {
                    closed = true;
                }
                i += 1;
            }
            push_block(&mut blocks, &mut seq, page, "table", buf.join("\n"));
            continue;
        }
        // Image line
        if trimmed.starts_with("![") && trimmed.contains("](") {
            push_block(&mut blocks, &mut seq, page, "image", trimmed.to_owned());
            i += 1;
            continue;
        }
        // Regular paragraph until blank line or next structural element
        let mut buf = vec![trimmed];
        i += 1;
        while i < lines.len() {
            let cur = lines[i].trim();
            if cur.is_empty()
                || cur.starts_with('#')
                || cur.starts_with("$$")
                || cur.starts_with("![")
                || (cur.starts_with('|') && cur.ends_with('|'))
                || cur.to_ascii_lowercase().starts_with("<table")
            {
                break;
            }
            buf.push(cur);
            i += 1;
        }
        push_block(&mut blocks, &mut seq, page, "text", buf.join(" "));
    }
    blocks
}

pub fn extract_markdown_title(markdown: &str, fallback_stem: &str) -> String {
    for line in markdown.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('#') {
            let title = rest.trim_start_matches('#').trim();
            if !title.is_empty() {
                return title.chars().take(200).collect();
            }
        }
    }
    fallback_stem.to_owned()
}

fn is_safe_relative(rel: &Path) -> bool {
    !rel.is_absolute()
        && rel
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

/// Stage an existing local `.md` paper (plus any referenced relative local images under the same
/// directory, e.g. `assets/<paper>/*.png`, and any embedded data-URI images) into a fresh bundle
/// directory and return `(derived_title, CanonicalDocument)`.
pub fn stage_local_markdown(source_md: &Path, destination: &Path) -> Result<(String, CanonicalDocument)> {
    if destination.exists() {
        bail!("导入输出目录已存在，不覆盖历史版本");
    }
    let meta = fs::symlink_metadata(source_md)
        .with_context(|| format!("无法读取 Markdown 文件：{}", source_md.display()))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        bail!("Markdown 导入只接受普通文件，不允许符号链接");
    }
    if meta.len() > MAX_LOCAL_MARKDOWN_BYTES {
        bail!(
            "Markdown 文件超过 {} MiB 大小限制",
            MAX_LOCAL_MARKDOWN_BYTES / (1024 * 1024)
        );
    }
    let ext = source_md
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if !ext.eq_ignore_ascii_case("md") && !ext.eq_ignore_ascii_case("markdown") {
        bail!("只支持导入 .md 或 .markdown 文件");
    }
    let source_canonical = fs::canonicalize(source_md)?;
    let source_dir = source_canonical
        .parent()
        .context("Markdown 文件缺少父目录")?;
    let raw_markdown = fs::read_to_string(&source_canonical)
        .with_context(|| format!("Markdown 文件不是有效的 UTF-8：{}", source_md.display()))?;

    let parent = destination.parent().context("导入输出路径无效")?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(".md-import-{}", new_id()));
    fs::create_dir(&temp)?;

    let mut assets = Vec::new();
    let mut img_counter = 0usize;
    let markdown = extract_data_images(&raw_markdown, &temp, &mut img_counter, &mut assets)?;

    // Copy any safe relative local image references (e.g. `assets/Paper/01.png`) into the bundle.
    let mut copied = BTreeSet::new();
    for caps in md_image_regex().captures_iter(&markdown) {
        let raw_target = caps[2].trim();
        let target_clean = raw_target
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches(|c| c == '<' || c == '>');
        if target_clean.is_empty()
            || target_clean.starts_with("http://")
            || target_clean.starts_with("https://")
            || target_clean.starts_with("data:")
            || target_clean.starts_with("images/fig_")
        {
            continue;
        }
        let rel = PathBuf::from(target_clean.replace('\\', "/"));
        if !is_safe_relative(&rel) {
            continue;
        }
        let candidate = source_dir.join(&rel);
        let Ok(link_meta) = fs::symlink_metadata(&candidate) else {
            continue;
        };
        if link_meta.file_type().is_symlink() || !link_meta.is_file() {
            continue;
        }
        let Ok(resolved) = fs::canonicalize(&candidate) else {
            continue;
        };
        if !resolved.starts_with(source_dir) {
            continue;
        }
        let normalized_rel = rel.to_string_lossy().replace('\\', "/");
        if !copied.insert(normalized_rel.clone()) {
            continue;
        }
        let dest_asset = temp.join(&rel);
        if let Some(p) = dest_asset.parent() {
            fs::create_dir_all(p)?;
        }
        fs::copy(&resolved, &dest_asset)?;
        assets.push(normalized_rel);
    }

    fs::write(temp.join("full.md"), markdown.as_bytes())?;
    assets.push("full.md".into());

    let blocks = markdown_to_blocks(&markdown);
    let quality = inspect_quality(&markdown, &blocks, &temp);
    let stem = source_md
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("paper");
    let title = extract_markdown_title(&markdown, stem);
    fs::rename(&temp, destination)?;
    Ok((
        title,
        CanonicalDocument {
            markdown,
            blocks,
            assets,
            quality,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_windows_proxy_server;

    #[test]
    fn windows_proxy_parser_handles_plain_and_per_scheme() {
        assert_eq!(
            parse_windows_proxy_server("127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            parse_windows_proxy_server("http=127.0.0.1:8080;https=127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            parse_windows_proxy_server("http://127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(parse_windows_proxy_server(""), None);
    }

    #[test]
    fn normalize_oxr_base_strips_v1_suffix() {
        assert_eq!(
            normalize_oxr_base("https://oxr.example.com/v1").unwrap(),
            "https://oxr.example.com"
        );
        assert_eq!(
            normalize_oxr_base("https://oxr.example.com/v1/").unwrap(),
            "https://oxr.example.com"
        );
        assert_eq!(
            normalize_oxr_base("https://oxr.example.com").unwrap(),
            "https://oxr.example.com"
        );
    }

    #[test]
    fn materialize_oxr_result_decodes_base64_images_and_maps_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("out");
        let tiny_png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
        let sample = json!({
            "file_name": "demo.pdf",
            "metadata": {"page_num": 1},
            "result": {
                "file_name": "demo.pdf",
                "outputs": {
                    "markdown": format!(
                        "# Variational Mode Decomposition\n\n{}\n\n$$\nu_k(t) = A_k(t) \\cos(\\phi_k(t))\n$$\n\n![](data:image/png;base64,{})\n\n# References\n\n[1] Huang et al., 1998.\n",
                        "Detailed introduction text explaining mode decomposition and narrow-band variational priors for signal analysis. ".repeat(3),
                        tiny_png_b64
                    ),
                    "json": {
                        "pages": [
                            {
                                "page_num": 0,
                                "blocks": [
                                    {"idx": 0, "type": "Title", "content": "Variational Mode Decomposition"},
                                    {"idx": 1, "type": "Formula", "content": "u_k(t) = A_k(t) \\cos(\\phi_k(t))"},
                                    {"idx": 2, "type": "Picture", "content": format!("![](data:image/png;base64,{tiny_png_b64})")},
                                    {"idx": 3, "type": "Table", "content": "| Mode | Freq |\n|---|---|\n| 1 | 10 Hz |"}
                                ]
                            }
                        ]
                    }
                }
            }
        });

        let doc = materialize_oxr_result(&sample, &dest).unwrap();
        assert!(doc.markdown.contains("![](images/fig_001.png)"));
        assert!(!doc.markdown.contains("data:image/png;base64"));
        assert!(dest.join("images/fig_001.png").is_file());
        assert!(dest.join("full.md").is_file());
        assert_eq!(doc.blocks.len(), 4);
        assert_eq!(doc.blocks[0].kind, "title");
        assert_eq!(doc.blocks[1].kind, "equation");
        assert_eq!(doc.blocks[2].kind, "image");
        assert!(!doc.blocks[2].text.contains("base64"));
        assert_eq!(doc.blocks[3].kind, "table");
        assert_eq!(doc.quality.formulas, 1);
        assert_eq!(doc.quality.tables, 1);
        assert!(doc.quality.passed_automatic_checks, "issues: {:?}", doc.quality.issues);
    }

    #[test]
    fn stage_local_markdown_copies_assets_and_parses_blocks() {
        let dir = tempfile::tempdir().unwrap();
        let src_dir = dir.path().join("Markdown");
        let assets_dir = src_dir.join("assets").join("DemoPaper");
        fs::create_dir_all(&assets_dir).unwrap();
        fs::write(assets_dir.join("01.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        let md_path = src_dir.join("DemoPaper.md");
        fs::write(
            &md_path,
            format!(
                "# Demo Signal Paper\n\n{}\n\n$$\ny(t) = \\sum_{{k=1}}^K u_k(t)\n$$\n\n| Method | SNR |\n|---|---|\n| VMD | 21.4 dB |\n\n![](assets/DemoPaper/01.png)\n\n# References\n\n[1] Dragomiretskiy & Zosso, 2014.\n",
                "Signal decomposition over overlapping spectral bands requires careful variational regularization and ADMM updates. ".repeat(3)
            ),
        )
        .unwrap();

        let dest = dir.path().join("staged");
        let (title, doc) = stage_local_markdown(&md_path, &dest).unwrap();
        assert_eq!(title, "Demo Signal Paper");
        assert!(dest.join("full.md").is_file());
        assert!(dest.join("assets/DemoPaper/01.png").is_file());
        assert_eq!(doc.quality.formulas, 1);
        assert_eq!(doc.quality.tables, 1);
        assert!(doc.quality.passed_automatic_checks, "issues: {:?}", doc.quality.issues);
    }
}
