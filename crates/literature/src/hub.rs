//! Unified Paper Hub integrating `/paper-search`, `/paper-sci` (SciVerse),
//! `/paper-read` (online full-text reading), and `/paper-download` (verified PDF download
//! + institutional LAS/ego-browser handoff).

use crate::{
    sciverse::{self, SciVerseClient},
    search::{Paper, PaperSearchService, normalize_doi},
};
use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};
use tokio::process::Command;

pub const LAS_PORTAL_URL: &str = "https://www.las.ac.cn/front/dataCenter/literatureAcquisition";
pub const MIN_VALID_PDF_BYTES: u64 = 20_480;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubEnvironment {
    pub paper_search_cli: Option<String>,
    pub sciverse_ready: bool,
    pub ego_browser_path: Option<String>,
    pub las_portal_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VendorHint {
    pub name: String,
    pub las_tile: String,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubPaper {
    pub id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<u32>,
    pub journal: String,
    pub doi: Option<String>,
    pub pmid: Option<String>,
    pub arxiv_id: Option<String>,
    pub doc_id: Option<String>,
    pub unique_id: Option<String>,
    pub url: String,
    pub pdf_url: Option<String>,
    pub abstract_text: String,
    pub snippet: Option<String>,
    pub offset: Option<u64>,
    pub page_no: Option<u32>,
    pub citation_count: Option<u64>,
    pub source: String,
    pub is_content_accessible: bool,
    pub vendor: Option<VendorHint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubSearchRequest {
    pub query: String,
    /// `"search"` | `"sciverse_semantic"` | `"sciverse_meta"` | `"snippets"`
    #[serde(default = "default_mode")]
    pub mode: String,
    /// Platform for `"search"` (e.g. `"auto"`, `"crossref"`, `"openalex"`, `"arxiv"`, `"pubmed"`, `"semantic_scholar"`, `"ieee"`, `"springer"`, `"dblp"`, `"openreview"`, `"scopus"`, `"core"`),
    /// or collection for `"sciverse_meta"` (`"papers"`, `"patents"`, `"authors"`, `"sources"`),
    /// or speed mode for `"sciverse_semantic"` (`"balanced"`, `"fast"`, `"quality"`).
    #[serde(default = "default_source")]
    pub source: String,
    #[serde(default)]
    pub year: String,
    #[serde(default = "default_limit")]
    pub limit: u32,
}

fn default_mode() -> String {
    "search".into()
}
fn default_source() -> String {
    "auto".into()
}
fn default_limit() -> u32 {
    10
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubSearchResponse {
    pub mode: String,
    pub engine: String,
    pub total: usize,
    pub papers: Vec<HubPaper>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalMetric {
    pub journal: String,
    pub status: String,
    pub impact_factor: Option<String>,
    pub impact_factor_5y: Option<String>,
    pub jcr_quartile: Option<String>,
    pub jci: Option<String>,
    pub cas_upgraded: Option<String>,
    pub cas_top: Option<String>,
    pub cas_zone: Option<String>,
    pub esi: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubRelationsRequest {
    /// `"citations"` | `"references"` | `"related"`
    pub relation: String,
    pub doi: Option<String>,
    pub paper_id: Option<String>,
    pub arxiv_id: Option<String>,
    pub unique_id: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubReadRequest {
    pub title: String,
    pub doc_id: Option<String>,
    pub doi: Option<String>,
    pub arxiv_id: Option<String>,
    pub url: Option<String>,
    #[serde(default)]
    pub offset: u64,
    #[serde(default = "default_read_limit")]
    pub limit: u32,
}

fn default_read_limit() -> u32 {
    16384
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubReadResponse {
    /// `"sciverse"` | `"arxiv_html"` | `"institutional_required"`
    pub mode: String,
    pub title: String,
    pub doc_id: Option<String>,
    pub text: String,
    pub offset: u64,
    pub next_offset: Option<u64>,
    pub more: bool,
    pub landing_url: String,
    pub las_url: String,
    pub vendor: Option<VendorHint>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubDownloadRequest {
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<u32>,
    pub doi: Option<String>,
    pub paper_id: Option<String>,
    pub arxiv_id: Option<String>,
    pub source: Option<String>,
    pub pdf_url: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum HubDownloadOutcome {
    Downloaded {
        path: String,
        filename: String,
        bytes: u64,
        via: String,
    },
    NeedsInstitutional {
        landing_url: String,
        las_url: String,
        vendor: Option<VendorHint>,
        reason: String,
    },
}

/// Detect installed local tools (`paper-search.cmd`, SciVerse token, `ego-browser.exe`).
pub fn detect_environment(configured_sciverse: bool) -> HubEnvironment {
    HubEnvironment {
        paper_search_cli: find_paper_search_cli(),
        sciverse_ready: configured_sciverse || sciverse::resolve_local_credentials().is_some(),
        ego_browser_path: find_ego_browser(),
        las_portal_url: LAS_PORTAL_URL.to_owned(),
    }
}

pub fn find_paper_search_cli() -> Option<String> {
    let names: &[&str] = if cfg!(windows) {
        &["paper-search.cmd", "paper-search.exe"]
    } else {
        &["paper-search"]
    };
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for name in names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate.to_string_lossy().into_owned());
                }
            }
        }
    }
    if cfg!(windows) {
        for var in ["NVM_SYMLINK", "APPDATA"] {
            if let Some(base) = std::env::var_os(var) {
                let candidate = if var == "APPDATA" {
                    PathBuf::from(base).join("npm").join("paper-search.cmd")
                } else {
                    PathBuf::from(base).join("paper-search.cmd")
                };
                if candidate.is_file() {
                    return Some(candidate.to_string_lossy().into_owned());
                }
            }
        }
    }
    None
}

pub fn find_ego_browser() -> Option<String> {
    let names: &[&str] = if cfg!(windows) {
        &["ego-browser.exe"]
    } else {
        &["ego-browser"]
    };
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for name in names {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate.to_string_lossy().into_owned());
                }
            }
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        let candidate = PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("ego")
            .join("active_version_dir")
            .join(if cfg!(windows) {
                "ego-browser.exe"
            } else {
                "ego-browser"
            });
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

/// Identify publisher & CAS LAS portal tile from landing URL / DOI / journal (from `paper-download/references/vendors.md`).
pub fn match_vendor(url: &str, doi: Option<&str>, journal: &str) -> Option<VendorHint> {
    let u = url.to_ascii_lowercase();
    let d = doi.unwrap_or_default().to_ascii_lowercase();
    let j = journal.to_ascii_lowercase();
    let check = |needles: &[&str]| {
        needles
            .iter()
            .any(|n| u.contains(n) || d.contains(n) || j.contains(n))
    };

    if check(&["sciencedirect.com", "elsevier", "10.1016/"]) {
        return Some(VendorHint {
            name: "Elsevier ScienceDirect".into(),
            las_tile: "Elsevier ScienceDirect".into(),
            hint: "在 LAS 页面选择 Elsevier ScienceDirect 登录后，同一 CSTCloud 会话通常会自动覆盖 Springer；在可见浏览器中完成验证后保存 PDF 并导入即可。".into(),
        });
    }
    if check(&["link.springer.com", "springer", "10.1007/"]) {
        return Some(VendorHint {
            name: "Springer".into(),
            las_tile: "Springer".into(),
            hint: "若已通过 Elsevier 建立 CSTCloud 会话，Springer 常直接带国科大授权；否则在 LAS 页面点 Springer 进入。".into(),
        });
    }
    if check(&["ieeexplore.ieee.org", "10.1109/", "ieee"]) {
        return Some(VendorHint {
            name: "IEEE Xplore".into(),
            las_tile: "IEEE/IEE Electronic library".into(),
            hint: "在 LAS 页面点 IEEE/IEE Electronic library 完成机构授权，回到论文页点 PDF 即可下载。".into(),
        });
    }
    if check(&["onlinelibrary.wiley.com", "10.1002/", "10.1111/", "wiley"]) {
        return Some(VendorHint {
            name: "Wiley".into(),
            las_tile: "Wiley-Blacwell现刊数据库(集团刊)".into(),
            hint: "如自动下载未触发 Wiley TDM，可在 LAS 页面点 Wiley-Blacwell 现刊数据库完成认证后下载 ePDF。".into(),
        });
    }
    if check(&["nature.com", "10.1038/"]) {
        return Some(VendorHint {
            name: "Nature".into(),
            las_tile: "Nature".into(),
            hint: "开放获取文章通常可直接阅读；订阅文章请在 LAS 页面点 Nature 跳转授权。".into(),
        });
    }
    if check(&["science.org", "10.1126/"]) {
        return Some(VendorHint {
            name: "Science".into(),
            las_tile: "Science".into(),
            hint: "在 LAS 页面点 Science 跳转机构授权后下载 PDF。".into(),
        });
    }
    if check(&["pubs.acs.org", "10.1021/"]) {
        return Some(VendorHint {
            name: "ACS Publications".into(),
            las_tile: "ACS Publications".into(),
            hint: "在 LAS 页面点 ACS Publications 完成授权后下载 PDF。".into(),
        });
    }
    if check(&["iopscience.iop.org", "10.1088/"]) {
        return Some(VendorHint {
            name: "IOP".into(),
            las_tile: "IOP Electronic Journals".into(),
            hint: "在 LAS 页面点 IOP Electronic Journals 完成授权。".into(),
        });
    }
    if check(&["academic.oup.com", "10.1093/"]) {
        return Some(VendorHint {
            name: "Oxford".into(),
            las_tile: "OXFORD".into(),
            hint: "在 LAS 页面点 OXFORD 完成授权。".into(),
        });
    }
    if check(&["tandfonline.com", "10.1080/"]) {
        return Some(VendorHint {
            name: "Taylor & Francis".into(),
            las_tile: "Taylor".into(),
            hint: "在 LAS 页面点 Taylor 完成授权。".into(),
        });
    }
    if check(&["pubs.rsc.org", "10.1039/"]) {
        return Some(VendorHint {
            name: "RSC".into(),
            las_tile: "RSC".into(),
            hint: "在 LAS 页面点 RSC 完成授权。".into(),
        });
    }
    if check(&["journals.aps.org", "10.1103/"]) {
        return Some(VendorHint {
            name: "APS".into(),
            las_tile: "APS".into(),
            hint: "在 LAS 页面点 APS 完成授权。".into(),
        });
    }
    if check(&["dl.acm.org", "10.1145/"]) {
        return Some(VendorHint {
            name: "ACM".into(),
            las_tile: "ACM".into(),
            hint: "在 LAS 页面点 ACM 完成机构授权。".into(),
        });
    }
    if check(&["arxiv.org", "10.48550/arxiv"]) {
        return Some(VendorHint {
            name: "arXiv".into(),
            las_tile: "".into(),
            hint: "arXiv 为开放获取预印本，支持直接在线读 HTML 与免认证下载 PDF。".into(),
        });
    }
    None
}

pub fn extract_arxiv_id(input: &str) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?i)(?:arxiv(?:\.org/(?:abs|pdf|html)/|:)|10\.48550/arxiv\.)(\d{4}\.\d{4,5}(?:v\d+)?)")
            .expect("valid arxiv regex")
    });
    re.captures(input)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_owned())
}

pub fn looks_like_doi(input: &str) -> Option<String> {
    let cleaned = normalize_doi(input);
    if cleaned.starts_with("10.") && cleaned.contains('/') && !cleaned.contains(' ') {
        Some(cleaned)
    } else {
        None
    }
}

pub fn build_pdf_filename(
    authors: &[String],
    year: Option<u32>,
    title: &str,
    doi: Option<&str>,
) -> String {
    let first_author = authors
        .first()
        .map(|a| {
            let trimmed = a.trim();
            let last = trimmed
                .split(',')
                .next()
                .unwrap_or(trimmed)
                .split_whitespace()
                .last()
                .unwrap_or("Paper");
            sanitize_segment(last, 24)
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Paper".into());
    let yr = year.map(|y| y.to_string()).unwrap_or_default();
    let short_title = sanitize_segment(title, 48);
    let stem = if !short_title.is_empty() {
        format!("{first_author}{yr}_{short_title}")
    } else if let Some(d) = doi {
        sanitize_segment(d, 48)
    } else {
        format!("{first_author}{yr}_paper")
    };
    format!("{stem}.pdf")
}

fn sanitize_segment(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_sep = true;
    for ch in raw.chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
            prev_sep = false;
        } else if !prev_sep && (ch.is_whitespace() || ch == '-' || ch == '_') {
            out.push('_');
            prev_sep = true;
        }
        if out.chars().count() >= max_chars {
            break;
        }
    }
    out.trim_matches('_').to_owned()
}

pub fn validate_pdf_file(path: &Path) -> Result<u64> {
    let meta =
        std::fs::metadata(path).with_context(|| format!("找不到下载文件：{}", path.display()))?;
    let bytes = meta.len();
    if bytes < MIN_VALID_PDF_BYTES {
        bail!("文件体积过小（仅 {bytes} 字节），很可能是登录墙或错误页而非正文 PDF");
    }
    let mut file = std::fs::File::open(path)?;
    let mut head = [0u8; 8];
    use std::io::Read;
    let n = file.read(&mut head)?;
    if n < 5 || &head[..5] != b"%PDF-" {
        bail!("文件头不是合法 %PDF-，目标链接可能需要机构登录授权");
    }
    Ok(bytes)
}

/// Multi-source PDF fallback walks several providers (each may time out at 30 s)
/// before Unpaywall succeeds, so it needs a longer budget than plain searches.
fn paper_search_cli_timeout(args: &[String]) -> u64 {
    if args.iter().any(|a| a == "download_with_fallback") {
        180
    } else {
        75
    }
}

async fn run_paper_search_cli(args: &[String], proxy: Option<&str>) -> Result<Value> {
    let cli = find_paper_search_cli()
        .context("本机未检测到 paper-search CLI，请先运行 npm install -g paper-search-cli")?;
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(&cli).args(args);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        c
    } else {
        let mut c = Command::new(&cli);
        c.args(args);
        c
    };
    if let Some(p) = proxy.filter(|s| !s.trim().is_empty()) {
        cmd.env("HTTP_PROXY", p).env("HTTPS_PROXY", p);
    }
    let budget = paper_search_cli_timeout(args);
    let output = tokio::time::timeout(Duration::from_secs(budget), cmd.output())
        .await
        .with_context(|| format!("paper-search CLI 执行超时（{budget}s）"))?
        .context("启动 paper-search CLI 失败")?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if let Some(json_str) = extract_json_object(&stdout) {
        if let Ok(parsed) = serde_json::from_str::<Value>(json_str) {
            if parsed["ok"] == json!(false) {
                let msg = parsed["error"]
                    .as_str()
                    .or_else(|| parsed["message"].as_str())
                    .unwrap_or("paper-search 返回失败");
                bail!("{msg}");
            }
            return Ok(parsed);
        }
    }
    if !output.status.success() {
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        bail!("paper-search 执行失败：{detail}");
    }
    bail!("无法解析 paper-search 输出")
}

fn extract_json_object(raw: &str) -> Option<&str> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    (end >= start).then(|| &raw[start..=end])
}

fn split_authors(raw: &Value) -> Vec<String> {
    if let Some(arr) = raw.as_array() {
        return arr
            .iter()
            .filter_map(|v| {
                v.as_str()
                    .or_else(|| v["name"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .collect();
    }
    if let Some(s) = raw.as_str() {
        return s
            .split([';', ','])
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect();
    }
    Vec::new()
}

fn cli_paper_list(raw: &Value, default_source: &str) -> Vec<HubPaper> {
    let data = &raw["data"];
    if let Some(arr) = data["papers"]
        .as_array()
        .or_else(|| data["data"].as_array())
        .or_else(|| data["results"].as_array())
        .or_else(|| data.as_array())
    {
        return arr
            .iter()
            .filter_map(|item| parse_cli_paper(item, default_source))
            .collect();
    }
    if data.is_object() {
        return parse_cli_paper(data, default_source).into_iter().collect();
    }
    Vec::new()
}

fn parse_openalex_work(w: &Value) -> Option<HubPaper> {
    let title = w["title"]
        .as_str()
        .or_else(|| w["display_name"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let doi = w["doi"]
        .as_str()
        .map(normalize_doi)
        .filter(|s| !s.is_empty());
    let id = w["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| doi.clone())
        .unwrap_or_else(haopaper_domain::new_id);
    let authors = w["authorships"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a["author"]["display_name"].as_str().map(str::trim))
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let journal = w["primary_location"]["source"]["display_name"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_owned();
    let url = w["primary_location"]["landing_page_url"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| doi.as_ref().map(|d| format!("https://doi.org/{d}")))
        .unwrap_or_default();
    let pdf_url = w["open_access"]["oa_url"]
        .as_str()
        .or_else(|| w["primary_location"]["pdf_url"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let arxiv_id = extract_arxiv_id(&url).or_else(|| doi.as_deref().and_then(extract_arxiv_id));
    let vendor = match_vendor(&url, doi.as_deref(), &journal);
    Some(HubPaper {
        id,
        title,
        authors,
        year: w["publication_year"].as_u64().map(|y| y as u32),
        journal,
        doi,
        pmid: None,
        arxiv_id,
        doc_id: None,
        unique_id: None,
        url,
        pdf_url,
        abstract_text: String::new(),
        snippet: None,
        offset: None,
        page_no: None,
        citation_count: w["cited_by_count"].as_u64(),
        source: "openalex".into(),
        is_content_accessible: false,
        vendor,
    })
}

async fn openalex_relations(doi: &str, relation: &str, limit: u32, proxy: Option<&str>) -> Vec<HubPaper> {
    let Ok(client) = crate::client_with_proxy(proxy) else {
        return Vec::new();
    };
    let clean = normalize_doi(doi);
    if clean.is_empty() {
        return Vec::new();
    }
    let work_url = format!("https://api.openalex.org/works/https://doi.org/{clean}");
    let Ok(resp) = client
        .get(&work_url)
        .timeout(std::time::Duration::from_secs(12))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(work) = resp.json::<Value>().await else {
        return Vec::new();
    };
    let query_url = if relation == "references" {
        let ids: Vec<String> = work["referenced_works"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(|u| u.rsplit('/').next())
            .take(limit as usize)
            .map(str::to_owned)
            .collect();
        if ids.is_empty() {
            return Vec::new();
        }
        format!(
            "https://api.openalex.org/works?filter=openalex:{}&per-page={limit}",
            ids.join("|")
        )
    } else {
        let Some(short_id) = work["id"].as_str().and_then(|u| u.rsplit('/').next()) else {
            return Vec::new();
        };
        format!(
            "https://api.openalex.org/works?filter=cites:{short_id}&sort=cited_by_count:desc&per-page={limit}"
        )
    };
    let Ok(rel_resp) = client
        .get(&query_url)
        .timeout(std::time::Duration::from_secs(12))
        .send()
        .await
    else {
        return Vec::new();
    };
    if !rel_resp.status().is_success() {
        return Vec::new();
    }
    let Ok(body) = rel_resp.json::<Value>().await else {
        return Vec::new();
    };
    body["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(parse_openalex_work)
        .collect()
}

fn parse_cli_paper(v: &Value, default_source: &str) -> Option<HubPaper> {
    let title = v["title"]
        .as_str()
        .or_else(|| v["paper"]["title"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let obj = if v["paper"].is_object() {
        &v["paper"]
    } else {
        v
    };
    let doi = obj["doi"]
        .as_str()
        .or_else(|| obj["externalIds"]["DOI"].as_str())
        .map(normalize_doi)
        .filter(|s| !s.is_empty());
    let pmid = obj["pmid"]
        .as_str()
        .or_else(|| obj["externalIds"]["PubMed"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let url = obj["url"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| doi.as_ref().map(|d| format!("https://doi.org/{d}")))
        .unwrap_or_default();
    let pdf_url = obj["pdf_url"]
        .as_str()
        .or_else(|| obj["openAccessPdf"]["url"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let arxiv_id = obj["arxiv_id"]
        .as_str()
        .or_else(|| obj["externalIds"]["ArXiv"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| extract_arxiv_id(&url))
        .or_else(|| doi.as_deref().and_then(extract_arxiv_id));
    let journal = obj["journal"]
        .as_str()
        .or_else(|| obj["venue"].as_str())
        .unwrap_or("")
        .trim()
        .to_owned();
    let year = obj["year"].as_u64().map(|y| y as u32).or_else(|| {
        obj["published_date"]
            .as_str()
            .and_then(|s| s.get(..4))
            .and_then(|s| s.parse().ok())
    });
    let source = obj["source"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(default_source)
        .to_owned();
    let id = obj["paper_id"]
        .as_str()
        .or_else(|| obj["paperId"].as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| doi.clone())
        .unwrap_or_else(haopaper_domain::new_id);
    let snippet = v["snippet"]["text"]
        .as_str()
        .or_else(|| v["snippet"].as_str())
        .or_else(|| v["chunk"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let vendor = match_vendor(&url, doi.as_deref(), &journal);
    Some(HubPaper {
        id,
        title,
        authors: split_authors(&obj["authors"]),
        year,
        journal,
        doi,
        pmid,
        arxiv_id,
        doc_id: None,
        unique_id: None,
        url,
        pdf_url,
        abstract_text: obj["abstract"].as_str().unwrap_or("").trim().to_owned(),
        snippet,
        offset: None,
        page_no: None,
        citation_count: obj["citation_count"]
            .as_u64()
            .or_else(|| obj["citationCount"].as_u64()),
        source,
        is_content_accessible: false,
        vendor,
    })
}

fn parse_sciverse_hit(v: &Value, is_semantic: bool) -> Option<HubPaper> {
    let title = v["title"]
        .as_str()
        .or_else(|| v["display_name"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let doc_id = v["doc_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let unique_id = v["unique_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let doi = v["doi"]
        .as_str()
        .map(normalize_doi)
        .filter(|s| !s.is_empty());
    let landing = v["locations"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|loc| {
            loc["landing_page_url"]
                .as_str()
                .or_else(|| loc["url"].as_str())
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| doi.as_ref().map(|d| format!("https://doi.org/{d}")))
        .unwrap_or_default();
    let pdf_url = v["locations"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|loc| {
            loc["pdf_url"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .map(str::to_owned);
    let arxiv_id = extract_arxiv_id(&landing).or_else(|| doi.as_deref().and_then(extract_arxiv_id));
    let journal = v["publication_venue_name_unified"]
        .as_str()
        .or_else(|| v["source"].as_str())
        .unwrap_or("")
        .trim()
        .to_owned();
    let is_content_accessible = is_semantic
        || v["is_content_accessible"].as_bool().unwrap_or(false)
        || (doc_id.is_some() && v["is_content_accessible"].is_null());
    let vendor = match_vendor(&landing, doi.as_deref(), &journal);
    Some(HubPaper {
        id: doc_id
            .clone()
            .or_else(|| unique_id.clone())
            .or_else(|| doi.clone())
            .unwrap_or_else(haopaper_domain::new_id),
        title,
        authors: split_authors(&v["author"]),
        year: v["publication_published_year"].as_u64().map(|y| y as u32),
        journal,
        doi,
        pmid: None,
        arxiv_id,
        doc_id,
        unique_id,
        url: landing,
        pdf_url,
        abstract_text: v["abstract"].as_str().unwrap_or("").trim().to_owned(),
        snippet: v["chunk"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        offset: v["offset"].as_u64(),
        page_no: v["page_no"].as_u64().map(|p| p as u32),
        citation_count: v["citation_count"].as_u64(),
        source: if is_semantic {
            "sciverse_semantic".into()
        } else {
            "sciverse".into()
        },
        is_content_accessible,
        vendor,
    })
}

fn from_builtin_paper(p: Paper) -> HubPaper {
    let arxiv_id = extract_arxiv_id(&p.url)
        .or_else(|| extract_arxiv_id(&p.source_id))
        .or_else(|| p.doi.as_deref().and_then(extract_arxiv_id));
    let journal = p.venue.clone().unwrap_or_default();
    let vendor = match_vendor(&p.url, p.doi.as_deref(), &journal);
    HubPaper {
        id: p.source_id,
        title: p.title,
        authors: p.authors,
        year: p.year,
        journal,
        doi: p.doi,
        pmid: p.pmid,
        arxiv_id,
        doc_id: None,
        unique_id: None,
        url: p.url,
        pdf_url: p.pdf_urls.into_iter().next(),
        abstract_text: p.abstract_text.unwrap_or_default(),
        snippet: None,
        offset: None,
        page_no: None,
        citation_count: None,
        source: p.source,
        is_content_accessible: false,
        vendor,
    }
}

/// Unified search across `/paper-search` CLI, `/paper-sci` (SciVerse), and built-in Rust fallback.
pub async fn hub_search(
    req: &HubSearchRequest,
    sciverse_cred: Option<(String, String)>,
    proxy: Option<&str>,
) -> Result<HubSearchResponse> {
    let query = req.query.trim();
    if query.is_empty() {
        bail!("请输入检索关键词、自然语言问题或 DOI");
    }
    let limit = req.limit.clamp(1, 30);

    match req.mode.as_str() {
        "sciverse_semantic" => {
            let (base, token) = sciverse_cred
                .or_else(sciverse::resolve_local_credentials)
                .context(
                    "未找到 SciVerse API Token（请配置环境变量 SCIVERSE_API_TOKEN 或 ~/.dsh/.env）",
                )?;
            let client = SciVerseClient::from_base_with_proxy(&base, proxy)?;
            let mode = match req.source.as_str() {
                "fast" | "balanced" | "quality" => req.source.as_str(),
                _ => "balanced",
            };
            let raw = client
                .semantic_with_options(query, limit, mode, &token)
                .await?;
            let papers: Vec<HubPaper> = raw["hits"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| parse_sciverse_hit(item, true))
                .collect();
            let total = papers.len();
            Ok(HubSearchResponse {
                mode: req.mode.clone(),
                engine: "SciVerse 语义 RAG".into(),
                total,
                papers,
                note: Some("命中条目均带原文偏移量，点「在线精读」可直接展开完整正文".into()),
            })
        }
        "sciverse_meta" => {
            let (base, token) = sciverse_cred
                .or_else(sciverse::resolve_local_credentials)
                .context("未找到 SciVerse API Token")?;
            let client = SciVerseClient::from_base_with_proxy(&base, proxy)?;
            let collection = match req.source.as_str() {
                "patents" | "authors" | "sources" => req.source.as_str(),
                _ => "papers",
            };
            let mut body = json!({
                "collection": collection,
                "page_size": limit,
            });
            if let Some(doi) = looks_like_doi(query) {
                body["filters"] = json!([{
                    "field": "doi",
                    "operator": "FILTER_OP_EQ",
                    "value": doi
                }]);
            } else {
                body["query"] = json!(query);
                if !req.year.trim().is_empty() {
                    if let Ok(yr) = req.year.trim().parse::<u32>() {
                        body["filters"] = json!([{
                            "field": "publication_published_year",
                            "operator": "FILTER_OP_GTE",
                            "value": yr
                        }]);
                    }
                }
            }
            let raw = client.search(body, &token).await?;
            let papers: Vec<HubPaper> = raw["results"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| parse_sciverse_hit(item, false))
                .collect();
            let total = raw["total_count"]
                .as_u64()
                .map(|n| n as usize)
                .unwrap_or(papers.len());
            Ok(HubSearchResponse {
                mode: req.mode.clone(),
                engine: format!("SciVerse 元数据 ({collection})"),
                total,
                papers,
                note: None,
            })
        }
        "snippets" => {
            let mut args = vec![
                "run".into(),
                "search_semantic_snippets".into(),
                "--arg".into(),
                format!("query={query}"),
                "--arg".into(),
                format!("limit={limit}"),
            ];
            if !req.year.trim().is_empty() {
                args.push("--arg".into());
                args.push(format!("year={}", req.year.trim()));
            }
            let raw = run_paper_search_cli(&args, proxy).await?;
            let arr = raw["data"]
                .as_array()
                .or_else(|| raw["data"]["data"].as_array())
                .cloned()
                .unwrap_or_default();
            let papers: Vec<HubPaper> = arr
                .iter()
                .filter_map(|item| parse_cli_paper(item, "semantic_scholar"))
                .collect();
            let total = papers.len();
            Ok(HubSearchResponse {
                mode: req.mode.clone(),
                engine: "Semantic Scholar 正文片段索引".into(),
                total,
                papers,
                note: Some(
                    "展示开放获取论文正文里的方法学与参数片段，可用于 Methods 写法对照".into(),
                ),
            })
        }
        _ => {
            // Standard multi-source academic search (`paper-search` CLI first, built-in Rust fallback)
            if find_paper_search_cli().is_some() {
                let mut args: Vec<String> = if let Some(doi) = looks_like_doi(query) {
                    vec![
                        "run".into(),
                        "get_paper_by_doi".into(),
                        "--arg".into(),
                        format!("doi={doi}"),
                    ]
                } else {
                    let mut v = vec![
                        "search".into(),
                        query.to_owned(),
                        "--max-results".into(),
                        limit.to_string(),
                    ];
                    if req.source.is_empty() || req.source == "auto" {
                        v.push("--sources".into());
                        v.push("crossref,openalex,semantic_scholar,arxiv".into());
                    } else {
                        v.push("--platform".into());
                        v.push(req.source.clone());
                    }
                    if !req.year.trim().is_empty() {
                        v.push("--year".into());
                        v.push(req.year.trim().to_owned());
                    }
                    v
                };
                let _ = &mut args;
                let raw = run_paper_search_cli(&args, proxy).await?;
                let papers = deduplicate_hub_papers(cli_paper_list(&raw, &req.source));
                let total = papers.len();
                return Ok(HubSearchResponse {
                    mode: "search".into(),
                    engine: format!("paper-search ({})", req.source),
                    total,
                    papers,
                    note: None,
                });
            }
            // Fallback: built-in Rust PaperSearchService (works even on machines without paper-search CLI)
            let svc = PaperSearchService::new_with_proxy(vec![], BTreeMap::new(), proxy)?;
            let sources = if req.source.is_empty() || req.source == "auto" {
                vec!["crossref".into(), "openalex".into(), "arxiv".into()]
            } else {
                vec![req.source.clone()]
            };
            let traces = svc.search(query, &sources, limit).await;
            let papers = deduplicate_hub_papers(
                traces
                    .into_iter()
                    .flat_map(|t| t.papers)
                    .map(from_builtin_paper)
                    .collect(),
            );
            let total = papers.len();
            Ok(HubSearchResponse {
                mode: "search".into(),
                engine: "内置学术检索".into(),
                total,
                papers,
                note: Some(
                    "未检测到 paper-search CLI，已回退使用内置 Crossref / OpenAlex / arXiv 检索（已按 DOI 与标题去重）"
                        .into(),
                ),
            })
        }
    }
}

/// Deduplicate papers across heterogeneous academic sources using unified canonical identity:
/// normalized DOI > normalized arXiv ID > normalized lowercase title.
/// Keeps the richer record (preferring open-access PDF URL / abstract / citation count).
pub fn deduplicate_hub_papers(papers: Vec<HubPaper>) -> Vec<HubPaper> {
    let mut seen_doi = BTreeMap::<String, usize>::new();
    let mut seen_arxiv = BTreeMap::<String, usize>::new();
    let mut seen_title = BTreeMap::<String, usize>::new();
    let mut out: Vec<HubPaper> = Vec::with_capacity(papers.len());

    let richness = |p: &HubPaper| -> u32 {
        (if p.pdf_url.as_deref().is_some_and(|u| !u.trim().is_empty()) { 4 } else { 0 })
            + (if p.doi.as_deref().is_some_and(|d| !d.trim().is_empty()) { 2 } else { 0 })
            + (if !p.abstract_text.trim().is_empty() { 2 } else { 0 })
            + (if p.citation_count.is_some() { 1 } else { 0 })
            + (if !p.authors.is_empty() { 1 } else { 0 })
    };

    for paper in papers {
        let doi_key = paper
            .doi
            .as_deref()
            .map(normalize_doi)
            .filter(|s| !s.is_empty());
        let arxiv_key = paper
            .arxiv_id
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        let title_key: String = paper
            .title
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(|c| c.to_lowercase())
            .collect();

        let existing = doi_key
            .as_ref()
            .and_then(|k| seen_doi.get(k).copied())
            .or_else(|| arxiv_key.as_ref().and_then(|k| seen_arxiv.get(k).copied()))
            .or_else(|| {
                (!title_key.is_empty())
                    .then(|| seen_title.get(&title_key).copied())
                    .flatten()
            });

        if let Some(idx) = existing {
            if richness(&paper) > richness(&out[idx]) {
                out[idx] = paper;
            }
            if let Some(k) = doi_key {
                seen_doi.insert(k, idx);
            }
            if let Some(k) = arxiv_key {
                seen_arxiv.insert(k, idx);
            }
            if !title_key.is_empty() {
                seen_title.insert(title_key, idx);
            }
        } else {
            let idx = out.len();
            if let Some(k) = doi_key {
                seen_doi.insert(k, idx);
            }
            if let Some(k) = arxiv_key {
                seen_arxiv.insert(k, idx);
            }
            if !title_key.is_empty() {
                seen_title.insert(title_key, idx);
            }
            out.push(paper);
        }
    }
    out
}

/// EasyScholar journal metrics lookup via `paper-search journal-metrics`.
pub async fn hub_journal_metrics(
    journals: &[String],
    proxy: Option<&str>,
) -> Result<Vec<JournalMetric>> {
    let clean: Vec<String> = journals
        .iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .take(10)
        .collect();
    if clean.is_empty() {
        bail!("请输入至少一个期刊名称");
    }
    let mut args = vec!["journal-metrics".to_owned()];
    args.extend(clean);
    let raw = run_paper_search_cli(&args, proxy).await?;
    let mut out = Vec::new();
    for item in raw["data"].as_array().into_iter().flatten() {
        let core = &item["core"];
        out.push(JournalMetric {
            journal: item["journal"].as_str().unwrap_or("").to_owned(),
            status: item["status"].as_str().unwrap_or("unknown").to_owned(),
            impact_factor: core["impact_factor"].as_str().map(str::to_owned),
            impact_factor_5y: core["impact_factor_5y"].as_str().map(str::to_owned),
            jcr_quartile: core["jcr_quartile"].as_str().map(str::to_owned),
            jci: core["jci"].as_str().map(str::to_owned),
            cas_upgraded: core["cas_upgraded"]
                .as_str()
                .or_else(|| core["cas_base"].as_str())
                .map(str::to_owned),
            cas_top: core["cas_top"].as_str().map(str::to_owned),
            cas_zone: core["cas_zone"].as_str().map(str::to_owned),
            esi: core["esi"].as_str().map(str::to_owned),
        });
    }
    Ok(out)
}

/// Expand citations / references / related works via `paper-search` CLI or SciVerse.
pub async fn hub_relations(
    req: &HubRelationsRequest,
    sciverse_cred: Option<(String, String)>,
    proxy: Option<&str>,
) -> Result<Vec<HubPaper>> {
    let limit = req.limit.clamp(1, 30);
    let cred = sciverse_cred.or_else(sciverse::resolve_local_credentials);
    let rel_sciverse = match req.relation.as_str() {
        "references" => "REFERENCES",
        "related" => "RELATED_WORKS",
        _ => "CITATIONS",
    };

    // 1. Prefer SciVerse relations when unique_id is already known
    if let Some(uid) = req.unique_id.as_deref().filter(|s| !s.is_empty()) {
        if let Some((base, token)) = cred.as_ref() {
            if let Ok(client) = SciVerseClient::from_base_with_proxy(base, proxy) {
                if let Ok(raw) = client
                    .relations(
                        json!({"unique_id": uid, "relation": rel_sciverse, "page": 1, "page_size": limit}),
                        token,
                    )
                    .await
                {
                    let list: Vec<HubPaper> = raw["results"]
                        .as_array()
                        .or_else(|| raw["papers"].as_array())
                        .into_iter()
                        .flatten()
                        .filter_map(|item| parse_sciverse_hit(item, false))
                        .collect();
                    if !list.is_empty() {
                        return Ok(list);
                    }
                }
            }
        }
    }

    // 2. Try paper-search CLI (Semantic Scholar)
    let tool = if req.relation == "references" {
        "get_paper_references"
    } else {
        "get_paper_citations"
    };
    let mut args = vec![
        "run".into(),
        tool.into(),
        "--arg".into(),
        format!("limit={limit}"),
    ];
    let norm_doi = req
        .doi
        .as_deref()
        .map(normalize_doi)
        .filter(|s| !s.is_empty());
    if let Some(doi) = norm_doi.as_deref() {
        args.push("--arg".into());
        args.push(format!("doi={doi}"));
    } else if let Some(aid) = req.arxiv_id.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push("--arg".into());
        args.push(format!("arxivId={aid}"));
    } else if let Some(pid) = req.paper_id.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push("--arg".into());
        args.push(format!("paperId={pid}"));
    } else {
        bail!("需要已知的 DOI、arXiv ID 或 paperId 才能查询引文关系");
    }
    if let Ok(raw) = run_paper_search_cli(&args, proxy).await {
        let papers = cli_paper_list(&raw, "semantic_scholar");
        if !papers.is_empty() {
            return Ok(papers);
        }
    }

    // 3. Fallback when Semantic Scholar rate-limits/403s: SciVerse DOI -> unique_id -> relations, then OpenAlex
    if let Some(doi) = norm_doi.as_deref() {
        if let Some((base, token)) = cred.as_ref() {
            if let Ok(client) = SciVerseClient::from_base_with_proxy(base, proxy) {
                if let Ok(meta) = client
                    .search(
                        json!({
                            "collection": "papers",
                            "page_size": 1,
                            "filters": [{"field": "doi", "operator": "FILTER_OP_EQ", "value": doi}]
                        }),
                        token,
                    )
                    .await
                {
                    if let Some(uid) = meta["results"]
                        .as_array()
                        .and_then(|a| a.first())
                        .and_then(|r| r["unique_id"].as_str())
                        .filter(|s| !s.is_empty())
                    {
                        if let Ok(raw) = client
                            .relations(
                                json!({"unique_id": uid, "relation": rel_sciverse, "page": 1, "page_size": limit}),
                                token,
                            )
                            .await
                        {
                            let list: Vec<HubPaper> = raw["results"]
                                .as_array()
                                .or_else(|| raw["papers"].as_array())
                                .into_iter()
                                .flatten()
                                .filter_map(|item| parse_sciverse_hit(item, false))
                                .collect();
                            if !list.is_empty() {
                                return Ok(list);
                            }
                        }
                    }
                }
            }
        }
        let oa = openalex_relations(doi, &req.relation, limit, proxy).await;
        if !oa.is_empty() {
            return Ok(oa);
        }
    }
    Ok(Vec::new())
}

/// Online full-text reader (`/paper-read` + `/paper-sci`):
/// 1) SciVerse `read_content` (direct by `doc_id`, or auto-lookup `doc_id` via DOI)
/// 2) Open-access arXiv HTML (`https://arxiv.org/html/<id>`)
/// 3) Subscription handoff metadata (`landing_url` + LAS portal + matched publisher hint — never bypasses CAPTCHA)
pub async fn hub_read_online(
    req: &HubReadRequest,
    sciverse_cred: Option<(String, String)>,
    proxy: Option<&str>,
) -> Result<HubReadResponse> {
    let landing_url = req
        .url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| {
            req.doi
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|d| format!("https://doi.org/{}", normalize_doi(d)))
        })
        .unwrap_or_default();
    let vendor = match_vendor(&landing_url, req.doi.as_deref(), "");
    let cred = sciverse_cred.or_else(sciverse::resolve_local_credentials);

    // 1. Resolve SciVerse doc_id (directly provided or auto-looked up by DOI)
    if let Some((base, token)) = cred {
        if let Ok(client) = SciVerseClient::from_base_with_proxy(&base, proxy) {
            let mut resolved_doc_id = req
                .doc_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            if resolved_doc_id.is_none() {
                if let Some(doi) = req
                    .doi
                    .as_deref()
                    .map(normalize_doi)
                    .filter(|s| !s.is_empty())
                {
                    if let Ok(meta) = client
                        .search(
                            json!({
                                "collection": "papers",
                                "page_size": 1,
                                "filters": [{"field": "doi", "operator": "FILTER_OP_EQ", "value": doi}]
                            }),
                            &token,
                        )
                        .await
                    {
                        if let Some(first) = meta["results"].as_array().and_then(|a| a.first()) {
                            let accessible = first["is_content_accessible"].as_bool().unwrap_or(false);
                            if accessible {
                                resolved_doc_id = first["doc_id"]
                                    .as_str()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_owned);
                            }
                        }
                    }
                }
            }
            if let Some(doc_id) = resolved_doc_id {
                if let Ok(res) = client
                    .content_in(
                        "papers",
                        &doc_id,
                        req.offset,
                        req.limit.clamp(1024, 32768),
                        &token,
                    )
                    .await
                {
                    if let Some(text) = res["text"].as_str() {
                        return Ok(HubReadResponse {
                            mode: "sciverse".into(),
                            title: req.title.clone(),
                            doc_id: Some(doc_id),
                            text: text.to_owned(),
                            offset: req.offset,
                            next_offset: res["next_offset"].as_u64(),
                            more: res["more"].as_bool().unwrap_or(false),
                            landing_url,
                            las_url: LAS_PORTAL_URL.to_owned(),
                            vendor,
                            note: "通过 SciVerse API 直读全文 Markdown（免浏览器授权）".into(),
                        });
                    }
                }
            }
        }
    }

    // 2. Open-access arXiv HTML direct extraction
    let arxiv_id = req
        .arxiv_id
        .clone()
        .or_else(|| extract_arxiv_id(&landing_url))
        .or_else(|| req.doi.as_deref().and_then(extract_arxiv_id));
    if let Some(aid) = arxiv_id {
        let html_url = format!("https://arxiv.org/html/{aid}");
        if let Ok(client) = build_redirect_client(proxy) {
            if let Ok(resp) = client.get(&html_url).send().await {
                if resp.status().is_success() {
                    if let Ok(html) = resp.text().await {
                        let plain = html_to_readable_text(&html);
                        if plain.len() > 400 {
                            let chars: Vec<char> = plain.chars().collect();
                            let start = (req.offset as usize).min(chars.len());
                            let end =
                                (start + req.limit.clamp(2048, 32768) as usize).min(chars.len());
                            let slice: String = chars[start..end].iter().collect();
                            return Ok(HubReadResponse {
                                mode: "arxiv_html".into(),
                                title: req.title.clone(),
                                doc_id: None,
                                text: slice,
                                offset: req.offset,
                                next_offset: (end < chars.len()).then_some(end as u64),
                                more: end < chars.len(),
                                landing_url: html_url,
                                las_url: LAS_PORTAL_URL.to_owned(),
                                vendor,
                                note: "通过 arXiv HTML 开放全文直读".into(),
                            });
                        }
                    }
                }
            }
        }
    }

    // 3. Subscription-walled paper -> clean institutional handoff (no CAPTCHA bypass)
    let hint_note = match &vendor {
        Some(v) => format!("检测到出版商「{}」。该论文暂无 SciVerse/开放直读正文，点击下方按钮在可见浏览器中打开论文页或中科院 LAS 所外获取页完成机构登录后在线阅读。", v.name),
        None => "该论文暂无 SciVerse/开放直读正文，请在可见浏览器中打开原文落地页或通过中科院 LAS「资源所外获取」完成机构授权阅读。".into(),
    };
    Ok(HubReadResponse {
        mode: "institutional_required".into(),
        title: req.title.clone(),
        doc_id: None,
        text: String::new(),
        offset: 0,
        next_offset: None,
        more: false,
        landing_url,
        las_url: LAS_PORTAL_URL.to_owned(),
        vendor,
        note: hint_note,
    })
}

/// Download verified PDF (`/paper-download` + `/paper-search`):
/// 1) Direct verified PDF URL / arXiv PDF
/// 2) `paper-search` CLI `download_with_fallback`
/// 3) Subscription handoff (`NeedsInstitutional`) with publisher LAS hint (never bypasses CAPTCHA)
pub async fn hub_download_pdf(
    req: &HubDownloadRequest,
    save_dir: &Path,
    proxy: Option<&str>,
) -> Result<HubDownloadOutcome> {
    std::fs::create_dir_all(save_dir)?;
    let filename = build_pdf_filename(&req.authors, req.year, &req.title, req.doi.as_deref());
    let target_path = save_dir.join(&filename);
    let landing_url = req
        .url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| {
            req.doi
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|d| format!("https://doi.org/{}", normalize_doi(d)))
        })
        .unwrap_or_default();
    let vendor = match_vendor(&landing_url, req.doi.as_deref(), "");
    let mut failure_reasons: Vec<String> = Vec::new();

    // 1. Direct PDF URL or arXiv PDF
    let mut direct_candidates = Vec::new();
    if let Some(u) = req
        .pdf_url
        .as_deref()
        .map(str::trim)
        .filter(|s| s.starts_with("http"))
    {
        direct_candidates.push(("元数据直链", u.to_owned()));
    }
    if let Some(aid) = req
        .arxiv_id
        .clone()
        .or_else(|| extract_arxiv_id(&landing_url))
        .or_else(|| req.doi.as_deref().and_then(extract_arxiv_id))
    {
        direct_candidates.push(("arXiv", format!("https://arxiv.org/pdf/{aid}.pdf")));
    }

    if !direct_candidates.is_empty() {
        if let Ok(client) = build_redirect_client(proxy) {
            for (via, url) in direct_candidates {
                match fetch_and_validate_pdf(&client, &url, &target_path).await {
                    Ok(bytes) => {
                        return Ok(HubDownloadOutcome::Downloaded {
                            path: target_path.to_string_lossy().into_owned(),
                            filename,
                            bytes,
                            via: via.into(),
                        });
                    }
                    Err(e) => failure_reasons.push(format!("{via}: {e}")),
                }
            }
        }
    }

    // 2. `paper-search` CLI `download_with_fallback`
    if find_paper_search_cli().is_some() {
        let cli_dir = save_dir.join(format!("ps_{}", haopaper_domain::new_id()));
        let _ = std::fs::create_dir_all(&cli_dir);
        let mut args = vec![
            "run".into(),
            "download_with_fallback".into(),
            "--arg".into(),
            format!("savePath={}", cli_dir.to_string_lossy()),
        ];
        if let Some(doi) = req
            .doi
            .as_deref()
            .map(normalize_doi)
            .filter(|s| !s.is_empty())
        {
            args.push("--arg".into());
            args.push(format!("doi={doi}"));
        }
        if let Some(pid) = req.paper_id.as_deref().filter(|s| !s.trim().is_empty()) {
            args.push("--arg".into());
            args.push(format!("paperId={pid}"));
        }
        if let Some(src) = req
            .source
            .as_deref()
            .filter(|s| !s.trim().is_empty() && !s.starts_with("sciverse"))
        {
            args.push("--arg".into());
            args.push(format!("source={src}"));
        }
        if !req.title.trim().is_empty() {
            args.push("--arg".into());
            args.push(format!("title={}", req.title.trim()));
        }
        match run_paper_search_cli(&args, proxy).await {
            Ok(val) => {
                // Locate saved PDF either from returned filePath or inside cli_dir
                let candidate = val["data"]["filePath"]
                    .as_str()
                    .or_else(|| val["data"]["path"].as_str())
                    .or_else(|| val["data"]["file_path"].as_str())
                    .map(PathBuf::from)
                    .filter(|p| p.is_file())
                    .or_else(|| find_largest_pdf_in(&cli_dir));
                if let Some(found) = candidate {
                    match validate_pdf_file(&found) {
                        Ok(bytes) => {
                            let _ = std::fs::copy(&found, &target_path);
                            let final_path = if target_path.is_file() {
                                target_path
                            } else {
                                found
                            };
                            return Ok(HubDownloadOutcome::Downloaded {
                                path: final_path.to_string_lossy().into_owned(),
                                filename,
                                bytes,
                                via: "paper-search 多源回退".into(),
                            });
                        }
                        Err(e) => failure_reasons.push(format!("paper-search 校验未通过: {e}")),
                    }
                } else {
                    failure_reasons.push("paper-search 未找到可直接下载的 PDF".into());
                }
            }
            Err(e) => failure_reasons.push(format!("paper-search: {e}")),
        }
    }

    // 3. Institutional handoff (visible ego-browser / browser + LAS portal)
    let reason = if failure_reasons.is_empty() {
        "该论文可能需要机构订阅授权".into()
    } else {
        failure_reasons.join("；")
    };
    Ok(HubDownloadOutcome::NeedsInstitutional {
        landing_url,
        las_url: LAS_PORTAL_URL.to_owned(),
        vendor,
        reason,
    })
}

fn build_redirect_client(proxy: Option<&str>) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::limited(6))
        .user_agent("HAOPaper/0.1 (research workbench)");
    if let Some(url) = proxy.filter(|u| !u.trim().is_empty()) {
        builder = builder.proxy(reqwest::Proxy::all(url)?);
    }
    builder.build().map_err(Into::into)
}

async fn fetch_and_validate_pdf(client: &reqwest::Client, url: &str, dest: &Path) -> Result<u64> {
    let resp = client
        .get(url)
        .header("accept", "application/pdf,*/*;q=0.8")
        .send()
        .await
        .map_err(|e| anyhow::anyhow!("网络错误：{}", e.without_url()))?;
    if !resp.status().is_success() {
        bail!("HTTP {}", resp.status());
    }
    let bytes = resp.bytes().await?;
    if (bytes.len() as u64) < MIN_VALID_PDF_BYTES || bytes.len() < 5 || &bytes[..5] != b"%PDF-" {
        bail!("返回内容不是有效 PDF（可能命中登录墙或跳转页）");
    }
    std::fs::write(dest, &bytes)?;
    Ok(bytes.len() as u64)
}

fn find_largest_pdf_in(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(u64, PathBuf)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            if let Ok(meta) = entry.metadata() {
                if best.as_ref().is_none_or(|(sz, _)| meta.len() > *sz) {
                    best = Some((meta.len(), path));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

fn html_to_readable_text(html: &str) -> String {
    static RE_NOISE: OnceLock<Regex> = OnceLock::new();
    static RE_BLOCK: OnceLock<Regex> = OnceLock::new();
    static RE_TAGS: OnceLock<Regex> = OnceLock::new();
    static RE_BLANKS: OnceLock<Regex> = OnceLock::new();

    let noise = RE_NOISE.get_or_init(|| {
        Regex::new(r"(?is)<(script|style|nav|header|footer|noscript|form|dialog)[^>]*>.*?</(script|style|nav|header|footer|noscript|form|dialog)>").unwrap()
    });
    let block = RE_BLOCK.get_or_init(|| {
        Regex::new(r"(?i)</?(p|div|section|article|h[1-6]|li|br|tr)[^>]*>").unwrap()
    });
    let tags = RE_TAGS.get_or_init(|| Regex::new(r"(?s)<[^>]+>").unwrap());
    let blanks = RE_BLANKS.get_or_init(|| Regex::new(r"\n{3,}").unwrap());

    let scoped = html
        .find("<article")
        .and_then(|start| {
            html[start..]
                .rfind("</article>")
                .map(|end| &html[start..start + end + "</article>".len()])
        })
        .unwrap_or(html);
    let s = noise.replace_all(scoped, " ");
    let s = block.replace_all(&s, "\n");
    let s = tags.replace_all(&s, "");
    let s = s
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"");
    let cleaned = s.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    blanks.replace_all(cleaned.trim(), "\n\n").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_major_publishers_and_las_tiles() {
        let sd = match_vendor(
            "https://www.sciencedirect.com/science/article/pii/S1",
            None,
            "",
        )
        .unwrap();
        assert_eq!(sd.las_tile, "Elsevier ScienceDirect");
        let ieee = match_vendor("", Some("10.1109/TIT.2024.12345"), "").unwrap();
        assert_eq!(ieee.las_tile, "IEEE/IEE Electronic library");
        let sp = match_vendor("https://link.springer.com/article/10.1007/s001", None, "").unwrap();
        assert_eq!(sp.las_tile, "Springer");
        let arx = match_vendor("https://arxiv.org/abs/2401.12345", None, "").unwrap();
        assert_eq!(arx.name, "arXiv");
    }

    #[test]
    fn extracts_arxiv_and_builds_clean_filename() {
        assert_eq!(
            extract_arxiv_id("https://arxiv.org/abs/2403.01234v2").as_deref(),
            Some("2403.01234v2")
        );
        assert_eq!(
            extract_arxiv_id("10.48550/arXiv.2305.09876").as_deref(),
            Some("2305.09876")
        );
        let name = build_pdf_filename(
            &["Emil Björnson".into(), "Other".into()],
            Some(2024),
            "Massive MIMO: A Clean Survey!",
            None,
        );
        assert!(name.ends_with(".pdf"));
        assert!(name.contains("2024_Massive_MIMO"));
    }

    #[test]
    fn validates_pdf_header_and_minimum_size() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("login.pdf");
        std::fs::write(&bad, b"<html>Sign in</html>").unwrap();
        assert!(validate_pdf_file(&bad).is_err());

        let small = dir.path().join("tiny.pdf");
        std::fs::write(&small, b"%PDF-1.7 tiny").unwrap();
        assert!(validate_pdf_file(&small).is_err());

        let good = dir.path().join("good.pdf");
        let mut buf = b"%PDF-1.7\n".to_vec();
        buf.resize(25_000, b'a');
        std::fs::write(&good, &buf).unwrap();
        assert_eq!(validate_pdf_file(&good).unwrap(), 25_000);
    }

    #[test]
    fn rejects_non_sciverse_base_url() {
        assert!(sciverse::validate_sciverse_base("https://api.sciverse.space").is_ok());
        assert!(sciverse::validate_sciverse_base("https://evil.example.com").is_err());
    }

    #[test]
    fn parses_multi_source_paper_search_wrapper() {
        let raw = json!({
            "ok": true,
            "data": {
                "query": "VMD",
                "total": 2,
                "papers": [
                    {"paper_id": "W1", "title": "Variational Mode Decomposition", "authors": "K. Dragomiretskiy; D. Zosso", "year": 2014, "doi": "10.1109/tsp.2013.2288675", "source": "openalex"},
                    {"paper_id": "W2", "title": "Successive VMD", "authors": "M. Nazari", "year": 2020, "source": "crossref"}
                ]
            }
        });
        let items = cli_paper_list(&raw, "auto");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].doi.as_deref(), Some("10.1109/tsp.2013.2288675"));
        assert_eq!(items[0].authors.len(), 2);
    }

    #[test]
    fn deduplicates_across_doi_arxiv_and_title_preferring_richer_record() {
        let mk = |id: &str, title: &str, doi: Option<&str>, pdf: Option<&str>| HubPaper {
            id: id.into(),
            title: title.into(),
            authors: vec![],
            year: Some(2024),
            journal: "IEEE".into(),
            doi: doi.map(str::to_owned),
            pmid: None,
            arxiv_id: None,
            doc_id: None,
            unique_id: None,
            url: "https://example.org".into(),
            pdf_url: pdf.map(str::to_owned),
            abstract_text: String::new(),
            snippet: None,
            offset: None,
            page_no: None,
            citation_count: None,
            source: "crossref".into(),
            is_content_accessible: false,
            vendor: None,
        };
        let deduped = deduplicate_hub_papers(vec![
            mk("1", "Semantic Receiver", Some("https://doi.org/10.1109/ABC.1"), None),
            mk("2", "Semantic Receiver", Some("10.1109/abc.1"), Some("https://arxiv.org/pdf/2401.00001.pdf")),
            mk("3", "semantic-receiver!", None, None),
            mk("4", "Distinct Paper", Some("10.1109/XYZ.2"), None),
        ]);
        assert_eq!(deduped.len(), 2);
        assert_eq!(
            deduped[0].pdf_url.as_deref(),
            Some("https://arxiv.org/pdf/2401.00001.pdf")
        );
    }

    #[test]
    fn download_fallback_gets_a_longer_cli_budget_than_search() {
        let download = vec!["run".into(), "download_with_fallback".into()];
        let search = vec!["run".into(), "search".into()];
        assert_eq!(paper_search_cli_timeout(&download), 180);
        assert_eq!(paper_search_cli_timeout(&search), 75);
    }
}
