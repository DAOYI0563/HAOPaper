use crate::sciverse::SciVerseClient;
use crate::{checked_json, url_path};
use anyhow::{Context, Result, bail};
use haopaper_domain::{ServiceConfig, new_id, now};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct ServiceWait {
    pub message: String,
    pub retry_after_seconds: u64,
}
#[derive(Default)]
struct RequestWindow {
    next: Option<Instant>,
    cooldown: Option<Instant>,
}
static REQUEST_WINDOWS: OnceLock<Mutex<BTreeMap<String, RequestWindow>>> = OnceLock::new();

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)] // 旧版种子文献记录缺少部分元数据字段
pub struct Paper {
    pub source: String,
    pub source_id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub year: Option<u32>,
    pub doi: Option<String>,
    pub pmid: Option<String>,
    pub url: String,
    pub abstract_text: Option<String>,
    pub pdf_urls: Vec<String>,
    pub venue: Option<String>,
    pub evidence_scope: String,
    pub retrieved_at: String,
    pub identity_verified: bool,
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchTrace {
    pub id: String,
    pub source: String,
    pub query: String,
    pub requested_at: String,
    pub state: String,
    pub papers: Vec<Paper>,
    pub error: Option<String>,
    pub raw: Option<Value>,
    #[serde(default)]
    pub retry_after_seconds: Option<u64>,
}

#[derive(Clone)]
pub struct PaperSearchService {
    http: reqwest::Client,
    pub(crate) services: BTreeMap<String, ServiceConfig>,
    keys: BTreeMap<String, String>,
    proxy: Option<String>,
}

impl PaperSearchService {
    pub fn new(services: Vec<ServiceConfig>, keys: BTreeMap<String, String>) -> Result<Self> {
        Self::new_with_proxy(services, keys, None)
    }

    pub fn new_with_proxy(
        services: Vec<ServiceConfig>,
        keys: BTreeMap<String, String>,
        proxy: Option<&str>,
    ) -> Result<Self> {
        Ok(Self {
            http: crate::client_with_proxy(proxy)?,
            services: services
                .into_iter()
                .filter(|s| s.enabled)
                .map(|s| (s.kind.clone(), s))
                .collect(),
            keys,
            proxy: proxy.map(str::to_owned),
        })
    }
    pub(crate) fn base<'a>(&'a self, source: &str, default: &'a str) -> &'a str {
        self.services
            .get(source)
            .map(|s| s.base_url.as_str())
            .unwrap_or(default)
    }
    fn authorize(&self, request: reqwest::RequestBuilder, source: &str) -> reqwest::RequestBuilder {
        if let Some(key) = self.keys.get(source) {
            if source == "semantic_scholar" {
                request.header("x-api-key", key)
            } else {
                request.bearer_auth(key)
            }
        } else {
            request
        }
    }
    pub async fn search(&self, query: &str, sources: &[String], limit: u32) -> Vec<SearchTrace> {
        futures_util::future::join_all(sources.iter().map(|source| async move {
            let id = new_id();
            let requested_at = now();
            let result = self.search_source(source, query, limit.clamp(1, 100)).await;
            match result {
                Ok((papers, raw)) => SearchTrace {
                    id,
                    source: source.clone(),
                    query: query.into(),
                    requested_at,
                    state: "completed".into(),
                    papers,
                    error: None,
                    raw: Some(raw),
                    retry_after_seconds: None,
                },
                Err(error) => SearchTrace {
                    id,
                    source: source.clone(),
                    query: query.into(),
                    requested_at,
                    state: if error.is::<ServiceWait>() {
                        "waiting"
                    } else {
                        "failed"
                    }
                    .into(),
                    papers: vec![],
                    error: Some(error.to_string()),
                    raw: None,
                    retry_after_seconds: error
                        .downcast_ref::<ServiceWait>()
                        .map(|e| e.retry_after_seconds),
                },
            }
        }))
        .await
    }
    pub(crate) async fn get(
        &self,
        source: &str,
        url: url::Url,
        query: &[(&str, String)],
    ) -> Result<Value> {
        let response = self.request(source, url, query).await?;
        checked_json(response).await
    }
    async fn request(
        &self,
        source: &str,
        url: url::Url,
        query: &[(&str, String)],
    ) -> Result<reqwest::Response> {
        let key = format!("{source}:{}", url.origin().ascii_serialization());
        let windows = REQUEST_WINDOWS.get_or_init(|| Mutex::new(BTreeMap::new()));
        let deadline = {
            let mut all = windows.lock().await;
            let window = all.entry(key.clone()).or_default();
            if let Some(until) = window.cooldown.filter(|t| *t > Instant::now()) {
                return Err(ServiceWait {
                    message: format!("{source} 等待服务限流恢复"),
                    retry_after_seconds: until.saturating_duration_since(Instant::now()).as_secs()
                        + 1,
                }
                .into());
            }
            let interval = if source == "arxiv" { 3000 } else { 1000 };
            let next = window.next.unwrap_or_else(Instant::now).max(Instant::now());
            window.next = Some(next + Duration::from_millis(interval));
            next
        };
        tokio::time::sleep(deadline.saturating_duration_since(Instant::now())).await;
        {
            let all = windows.lock().await;
            if let Some(until) = all
                .get(&key)
                .and_then(|w| w.cooldown)
                .filter(|t| *t > Instant::now())
            {
                return Err(ServiceWait {
                    message: format!("{source} 等待服务限流恢复"),
                    retry_after_seconds: until.saturating_duration_since(Instant::now()).as_secs()
                        + 1,
                }
                .into());
            }
        }
        let response = self
            .authorize(self.http.get(url), source)
            .query(query)
            .send()
            .await
            .map_err(|e| ServiceWait {
                message: format!("{source} 暂时不可连接：{}", e.without_url()),
                retry_after_seconds: 30,
            })?;
        if [408, 429, 500, 502, 503, 504].contains(&response.status().as_u16()) {
            let delay = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| {
                    v.parse::<u64>().ok().or_else(|| {
                        chrono::DateTime::parse_from_rfc2822(v).ok().map(|date| {
                            (date.with_timezone(&chrono::Utc) - chrono::Utc::now())
                                .num_seconds()
                                .max(1) as u64
                        })
                    })
                })
                .unwrap_or(60)
                .max(1);
            let mut all = windows.lock().await;
            all.entry(key).or_default().cooldown = Some(
                Instant::now()
                    .checked_add(Duration::from_secs(delay))
                    .context("服务返回的等待时间无效")?,
            );
            return Err(ServiceWait {
                message: format!(
                    "{source} 返回 {}，等待 {delay} 秒后继续原检索",
                    response.status()
                ),
                retry_after_seconds: delay,
            }
            .into());
        }
        Ok(response)
    }
    async fn search_source(
        &self,
        source: &str,
        query: &str,
        limit: u32,
    ) -> Result<(Vec<Paper>, Value)> {
        if query.trim().is_empty() {
            bail!("检索词不能为空");
        }
        if source == "sciverse" {
            return self.sciverse(query).await;
        }
        let (raw, items) = match source {
            "crossref" => {
                let raw = self
                    .get(
                        source,
                        url_path(self.base(source, "https://api.crossref.org"), &["works"])?,
                        &[
                            ("query.bibliographic", query.into()),
                            ("rows", limit.to_string()),
                        ],
                    )
                    .await?;
                let items = raw
                    .pointer("/message/items")
                    .and_then(Value::as_array)
                    .context("Crossref 结果格式错误")?
                    .clone();
                (raw, items)
            }
            "openalex" => {
                let raw = self
                    .get(
                        source,
                        url_path(self.base(source, "https://api.openalex.org"), &["works"])?,
                        &[("search", query.into()), ("per-page", limit.to_string())],
                    )
                    .await?;
                let items = raw["results"]
                    .as_array()
                    .context("OpenAlex 结果格式错误")?
                    .clone();
                (raw, items)
            }
            "europepmc" => {
                let raw = self
                    .get(
                        source,
                        url_path(
                            self.base(source, "https://www.ebi.ac.uk/europepmc/webservices/rest"),
                            &["search"],
                        )?,
                        &[
                            ("query", query.into()),
                            ("pageSize", limit.to_string()),
                            ("format", "json".into()),
                            ("resultType", "core".into()),
                        ],
                    )
                    .await?;
                let items = raw
                    .pointer("/resultList/result")
                    .and_then(Value::as_array)
                    .context("Europe PMC 结果格式错误")?
                    .clone();
                (raw, items)
            }
            "semantic_scholar" => {
                let raw=self.get(source,url_path(self.base(source,"https://api.semanticscholar.org/graph/v1"),&["paper","search"] )?,&[("query",query.into()),("limit",limit.to_string()),("fields","paperId,title,authors,year,abstract,venue,externalIds,url,openAccessPdf".into())]).await?;
                let items = raw["data"]
                    .as_array()
                    .context("Semantic Scholar 结果格式错误")?
                    .clone();
                (raw, items)
            }
            "dblp" => {
                let raw = self
                    .get(
                        source,
                        url_path(
                            self.base(source, "https://dblp.org"),
                            &["search", "publ", "api"],
                        )?,
                        &[
                            ("q", query.into()),
                            ("h", limit.to_string()),
                            ("format", "json".into()),
                        ],
                    )
                    .await?;
                let hits = &raw["result"]["hits"]["hit"];
                let items = if let Some(list) = hits.as_array() {
                    list.iter().map(|i| i["info"].clone()).collect()
                } else if hits.is_object() {
                    vec![hits["info"].clone()]
                } else {
                    vec![]
                };
                (raw, items)
            }
            "arxiv" => return self.arxiv(query, limit).await,
            other => bail!("文献源 {other} 尚未配置对应的 API 或浏览器连接"),
        };
        let papers = items
            .into_iter()
            .filter_map(|item| normalize(source, item).transpose())
            .collect::<Result<Vec<_>>>()?;
        Ok((papers, raw))
    }

    async fn sciverse(&self, query: &str) -> Result<(Vec<Paper>, Value)> {
        let config = self
            .services
            .get("sciverse")
            .context("SciVerse 服务尚未配置")?;
        let key = self
            .keys
            .get("sciverse")
            .context("SciVerse 服务凭据尚未绑定")?;
        let raw = SciVerseClient::new_with_proxy(config, self.proxy.as_deref())?
            .semantic(query, key)
            .await?;
        let papers = sciverse_items(&raw)
            .into_iter()
            .filter_map(|item| normalize("sciverse", item).transpose())
            .collect::<Result<Vec<_>>>()?;
        Ok((papers, raw))
    }
    async fn arxiv(&self, query: &str, limit: u32) -> Result<(Vec<Paper>, Value)> {
        let response = self
            .request(
                "arxiv",
                url_path(
                    self.base("arxiv", "https://export.arxiv.org"),
                    &["api", "query"],
                )?,
                &[
                    ("search_query", format!("all:{query}")),
                    ("start", "0".into()),
                    ("max_results", limit.to_string()),
                ],
            )
            .await?;
        if !response.status().is_success() {
            bail!("arXiv 返回 {}", response.status());
        }
        let xml = response.text().await?;
        let doc = roxmltree::Document::parse(&xml)?;
        let mut papers = vec![];
        for entry in doc.descendants().filter(|n| n.has_tag_name("entry")) {
            let field = |tag: &str| {
                entry
                    .children()
                    .find(|n| n.has_tag_name(tag))
                    .and_then(|n| n.text())
                    .unwrap_or("")
                    .trim()
                    .to_owned()
            };
            let title = field("title")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let id = field("id");
            let authors = entry
                .children()
                .filter(|n| n.has_tag_name("author"))
                .filter_map(|n| {
                    n.children()
                        .find(|v| v.has_tag_name("name"))
                        .and_then(|v| v.text())
                        .map(Into::into)
                })
                .collect();
            let pdf_urls = entry
                .children()
                .filter(|n| n.has_tag_name("link") && n.attribute("title") == Some("pdf"))
                .filter_map(|n| n.attribute("href").map(Into::into))
                .collect();
            let doi = entry
                .children()
                .find(|n| n.tag_name().name() == "doi")
                .and_then(|n| n.text())
                .map(normalize_doi);
            papers.push(Paper {
                source: "arxiv".into(),
                source_id: id.clone(),
                title,
                authors,
                year: field("published").get(..4).and_then(|v| v.parse().ok()),
                doi,
                pmid: None,
                url: id,
                abstract_text: Some(field("summary")),
                pdf_urls,
                venue: Some("arXiv".into()),
                evidence_scope: "metadata_and_abstract".into(),
                retrieved_at: now(),
                identity_verified: true,
                raw: json!({"entry":xml[entry.range()].to_owned()}),
            });
        }
        Ok((papers, json!({"xml":xml})))
    }
    pub async fn verify_doi(&self, doi: &str) -> Result<Paper> {
        let doi = normalize_doi(doi);
        if !doi.starts_with("10.") || !doi.contains('/') {
            bail!("DOI 格式无效");
        }
        let raw = self
            .get(
                "crossref",
                url_path(
                    self.base("crossref", "https://api.crossref.org"),
                    &["works", &doi],
                )?,
                &[],
            )
            .await?;
        let paper = normalize("crossref", raw["message"].clone())?
            .context("DOI 查询没有可核对的论文身份")?;
        if paper.doi.as_deref() != Some(&doi) {
            bail!("查询结果的 DOI 与请求不一致");
        }
        Ok(paper)
    }
    pub async fn citations(
        &self,
        paper_id: &str,
        relation: &str,
        offset: u32,
        limit: u32,
    ) -> Result<Value> {
        if !["citations", "references"].contains(&relation) {
            bail!("引用关系必须为 citations 或 references");
        }
        self.get(
            "semantic_scholar",
            url_path(
                self.base(
                    "semantic_scholar",
                    "https://api.semanticscholar.org/graph/v1",
                ),
                &["paper", paper_id, relation],
            )?,
            &[
                ("offset", offset.to_string()),
                ("limit", limit.clamp(1, 1000).to_string()),
                (
                    "fields",
                    "paperId,title,authors,year,externalIds,abstract,url,openAccessPdf".into(),
                ),
            ],
        )
        .await
    }
    pub async fn snippets(&self, query: &str, paper_ids: &[String], limit: u32) -> Result<Value> {
        if !self.keys.contains_key("semantic_scholar") {
            bail!("正文片段检索需要 Semantic Scholar API Key");
        }
        self.get(
            "semantic_scholar",
            url_path(
                self.base(
                    "semantic_scholar",
                    "https://api.semanticscholar.org/graph/v1",
                ),
                &["snippet", "search"],
            )?,
            &[
                ("query", query.into()),
                ("paperIds", paper_ids.join(",")),
                ("limit", limit.clamp(1, 1000).to_string()),
            ],
        )
        .await
    }
    pub async fn journal_metrics(&self, journal: &str) -> Result<Value> {
        let key = self
            .keys
            .get("easyscholar")
            .context("期刊指标查询需要 EasyScholar Key")?;
        let response = self
            .http
            .get(url_path(
                self.base("easyscholar", "https://www.easyscholar.cc"),
                &["open", "getPublicationRank"],
            )?)
            .query(&[("secretKey", key.as_str()), ("publicationName", journal)])
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("期刊指标请求失败：{}", e.without_url()))?;
        let raw = checked_json(response).await?;
        if raw["code"].as_i64() != Some(200) {
            bail!("EasyScholar 未返回有效指标，代码 {}", raw["code"]);
        }
        Ok(
            json!({"journal":journal,"retrieved_at":now(),"source":"easyscholar","data":raw["data"]}),
        )
    }
}

pub fn normalize_doi(value: &str) -> String {
    value
        .trim()
        .trim_start_matches("https://doi.org/")
        .trim_start_matches("http://doi.org/")
        .trim_start_matches("https://dx.doi.org/")
        .trim_start_matches("doi:")
        .trim()
        .to_lowercase()
}

pub fn normalize(source: &str, item: Value) -> Result<Option<Paper>> {
    let text = |key: &str| item.get(key).and_then(Value::as_str).map(ToOwned::to_owned);
    let mut paper = Paper {
        source: source.into(),
        source_id: String::new(),
        title: String::new(),
        authors: vec![],
        year: None,
        doi: None,
        pmid: None,
        url: String::new(),
        abstract_text: None,
        pdf_urls: vec![],
        venue: None,
        evidence_scope: "metadata".into(),
        retrieved_at: now(),
        identity_verified: true,
        raw: item.clone(),
    };
    match source {
        "crossref" => {
            paper.title = item["title"]
                .as_array()
                .and_then(|v| v.first())
                .and_then(Value::as_str)
                .unwrap_or("")
                .into();
            paper.doi = text("DOI").map(|s| normalize_doi(&s));
            paper.source_id = paper.doi.clone().unwrap_or_default();
            paper.url = text("URL").unwrap_or_default();
            paper.year = item
                .pointer("/published/date-parts/0/0")
                .or_else(|| item.pointer("/issued/date-parts/0/0"))
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            paper.authors = item["author"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .map(|a| {
                            format!(
                                "{} {}",
                                a["given"].as_str().unwrap_or(""),
                                a["family"].as_str().unwrap_or("")
                            )
                            .trim()
                            .to_owned()
                        })
                        .collect()
                })
                .unwrap_or_default();
            paper.abstract_text = text("abstract");
            paper.venue = item["container-title"]
                .get(0)
                .and_then(Value::as_str)
                .map(Into::into);
            if let Some(links) = item["link"].as_array() {
                paper.pdf_urls = links
                    .iter()
                    .filter(|l| l["content-type"] == "application/pdf")
                    .filter_map(|l| l["URL"].as_str().map(Into::into))
                    .collect();
            }
        }
        "openalex" => {
            paper.title = text("title").unwrap_or_default();
            paper.source_id = text("id").unwrap_or_default();
            paper.year = item["publication_year"].as_u64().map(|v| v as u32);
            paper.doi = text("doi").map(|s| normalize_doi(&s));
            paper.url = item
                .pointer("/primary_location/landing_page_url")
                .and_then(Value::as_str)
                .unwrap_or(&paper.source_id)
                .into();
            paper.authors = item["authorships"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(|a| {
                            a.pointer("/author/display_name")
                                .and_then(Value::as_str)
                                .map(Into::into)
                        })
                        .collect()
                })
                .unwrap_or_default();
            paper.venue = item
                .pointer("/primary_location/source/display_name")
                .and_then(Value::as_str)
                .map(Into::into);
            if let Some(locations) = item["locations"].as_array() {
                paper.pdf_urls = locations
                    .iter()
                    .filter_map(|l| l["pdf_url"].as_str().map(Into::into))
                    .collect();
            }
            if let Some(index) = item["abstract_inverted_index"].as_object() {
                let mut words = BTreeMap::new();
                for (word, positions) in index {
                    if let Some(positions) = positions.as_array() {
                        for position in positions {
                            if let Some(p) = position.as_u64() {
                                words.insert(p, word.clone());
                            }
                        }
                    }
                }
                paper.abstract_text = Some(words.into_values().collect::<Vec<_>>().join(" "));
            }
        }
        "semantic_scholar" => {
            paper.title = text("title").unwrap_or_default();
            paper.source_id = text("paperId").unwrap_or_default();
            paper.year = item["year"].as_u64().map(|v| v as u32);
            paper.url = text("url").unwrap_or_default();
            paper.abstract_text = text("abstract");
            paper.venue = text("venue");
            paper.doi = item
                .pointer("/externalIds/DOI")
                .and_then(Value::as_str)
                .map(normalize_doi);
            paper.pmid = item
                .pointer("/externalIds/PubMed")
                .and_then(Value::as_str)
                .map(Into::into);
            paper.authors = item["authors"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(|a| a["name"].as_str().map(Into::into))
                        .collect()
                })
                .unwrap_or_default();
            if let Some(pdf) = item.pointer("/openAccessPdf/url").and_then(Value::as_str) {
                paper.pdf_urls.push(pdf.into());
            }
        }
        "europepmc" => {
            paper.title = text("title").unwrap_or_default();
            paper.source_id = text("id").unwrap_or_default();
            paper.year = text("pubYear").and_then(|v| v.parse().ok());
            paper.doi = text("doi").map(|s| normalize_doi(&s));
            paper.pmid = if item["source"] == "MED" {
                Some(paper.source_id.clone())
            } else {
                None
            };
            paper.abstract_text = text("abstractText");
            paper.authors = text("authorString")
                .unwrap_or_default()
                .split(", ")
                .filter(|s| !s.is_empty())
                .map(Into::into)
                .collect();
            paper.url = format!(
                "https://europepmc.org/article/{}/{}",
                item["source"].as_str().unwrap_or("MED"),
                paper.source_id
            );
            paper.venue = item
                .pointer("/journalInfo/journal/title")
                .and_then(Value::as_str)
                .map(Into::into);
            if let Some(urls) = item
                .pointer("/fullTextUrlList/fullTextUrl")
                .and_then(Value::as_array)
            {
                paper.pdf_urls = urls
                    .iter()
                    .filter(|u| u["documentStyle"] == "pdf")
                    .filter_map(|u| u["url"].as_str().map(Into::into))
                    .collect();
            }
        }
        "dblp" => {
            paper.title = text("title").unwrap_or_default();
            paper.source_id = text("key").unwrap_or_default();
            paper.year = text("year").and_then(|v| v.parse().ok());
            paper.doi = text("doi").map(|s| normalize_doi(&s));
            paper.url = text("url").unwrap_or_default();
            paper.venue = text("venue");
            if let Some(authors) = item.pointer("/authors/author") {
                let list = authors
                    .as_array()
                    .cloned()
                    .unwrap_or_else(|| vec![authors.clone()]);
                paper.authors = list
                    .iter()
                    .filter_map(|a| a.as_str().or_else(|| a["text"].as_str()).map(Into::into))
                    .collect();
            }
        }
        "sciverse" => {
            paper.title = item
                .get("title")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            paper.source_id = item
                .get("doc_id")
                .or_else(|| item.get("paper_id"))
                .or_else(|| item.get("id"))
                .or_else(|| item.get("doi"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            paper.doi = item.get("doi").and_then(Value::as_str).map(normalize_doi);
            paper.year = item
                .get("year")
                .or_else(|| item.get("publication_year"))
                .and_then(|value| value.as_u64().or_else(|| value.as_str()?.parse().ok()))
                .map(|value| value as u32);
            paper.url = item
                .get("url")
                .or_else(|| item.get("landing_page_url"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            paper.abstract_text = item
                .get("abstract")
                .or_else(|| item.get("abstract_text"))
                .or_else(|| item.get("summary"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            paper.venue = item
                .get("venue")
                .or_else(|| item.get("journal"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            paper.authors = item
                .get("authors")
                .and_then(Value::as_array)
                .map(|authors| {
                    authors
                        .iter()
                        .filter_map(|author| {
                            author
                                .as_str()
                                .or_else(|| author.get("name").and_then(Value::as_str))
                                .map(ToOwned::to_owned)
                        })
                        .collect()
                })
                .unwrap_or_default();
            if let Some(pdf) = item
                .get("pdf_url")
                .or_else(|| item.get("pdf"))
                .and_then(Value::as_str)
            {
                paper.pdf_urls.push(pdf.to_owned());
            }
        }
        _ => bail!("没有 {source} 元数据映射"),
    }
    if paper.title.trim().is_empty() || paper.source_id.is_empty() {
        return Ok(None);
    }
    if paper.abstract_text.is_some() {
        paper.evidence_scope = "metadata_and_abstract".into();
    }
    Ok(Some(paper))
}

fn sciverse_items(raw: &Value) -> Vec<Value> {
    for key in ["results", "papers", "data", "documents", "items"] {
        if let Some(items) = raw.get(key).and_then(Value::as_array) {
            return items.clone();
        }
        if let Some(items) = raw
            .pointer(&format!("/result/{key}"))
            .and_then(Value::as_array)
        {
            return items.clone();
        }
    }
    vec![]
}

#[cfg(test)]
mod tests {
    use super::Paper;
    #[test]
    fn legacy_paper_record_without_new_fields_still_deserializes() {
        let paper: Paper = serde_json::from_value(serde_json::json!({
            "source": "arxiv", "title": "A legacy record", "url": "https://arxiv.org/abs/1234.5678"
        }))
        .unwrap();
        assert_eq!(paper.title, "A legacy record");
        assert_eq!(paper.source_id, "");
        assert!(paper.pdf_urls.is_empty());
    }
}
