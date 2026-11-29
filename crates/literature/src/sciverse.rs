use crate::{checked_json, url_path};
use anyhow::{Result, bail};
use haopaper_domain::{ServiceConfig, new_id};
use serde_json::{Value, json};
use std::path::PathBuf;

pub const DEFAULT_SCIVERSE_BASE_URL: &str = "https://api.sciverse.space";

/// 校验 SciVerse 基地址必须落在 `*.sciverse.space`，避免令牌泄露到任意第三方域名。
pub fn validate_sciverse_base(base: &str) -> Result<String> {
    let trimmed = base.trim().trim_end_matches('/');
    let parsed = url::Url::parse(trimmed).map_err(|_| anyhow::anyhow!("SciVerse 地址格式无效"))?;
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    if host != "sciverse.space" && !host.ends_with(".sciverse.space") {
        bail!("SCIVERSE_BASE_URL 必须指向 *.sciverse.space 域名");
    }
    Ok(trimmed.to_owned())
}

fn read_dotenv_value(path: &PathBuf, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map(str::trim).unwrap_or(line);
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k.trim() == key {
            let clean = v.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            if !clean.is_empty() {
                return Some(clean.to_owned());
            }
        }
    }
    None
}

fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

/// 按 `环境变量 -> ~/.dsh/.env -> ~/.sciverse/credentials.json` 顺序解析本机 SciVerse 凭据（与 paper-sci skill 对齐）。
pub fn resolve_local_credentials() -> Option<(String, String)> {
    let home = user_home_dir();
    let dsh_env = home.as_ref().map(|h| h.join(".dsh").join(".env"));

    let token = std::env::var("SCIVERSE_API_TOKEN")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            dsh_env
                .as_ref()
                .and_then(|p| read_dotenv_value(p, "SCIVERSE_API_TOKEN"))
        })
        .or_else(|| {
            let path = home.as_ref()?.join(".sciverse").join("credentials.json");
            let raw = std::fs::read_to_string(path).ok()?;
            let v: Value = serde_json::from_str(&raw).ok()?;
            ["token", "api_token", "apiKey"]
                .into_iter()
                .find_map(|k| v[k].as_str().map(str::trim).filter(|s| !s.is_empty()))
                .map(str::to_owned)
        })?;

    let base_raw = std::env::var("SCIVERSE_BASE_URL")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            dsh_env
                .as_ref()
                .and_then(|p| read_dotenv_value(p, "SCIVERSE_BASE_URL"))
        })
        .unwrap_or_else(|| DEFAULT_SCIVERSE_BASE_URL.to_owned());

    let base = validate_sciverse_base(&base_raw).ok()?;
    Some((base, token))
}

#[derive(Clone)]
pub struct SciVerseClient {
    http: reqwest::Client,
    base: String,
}

impl SciVerseClient {
    pub fn new(config: &ServiceConfig) -> Result<Self> {
        Self::new_with_proxy(config, None)
    }

    pub fn new_with_proxy(config: &ServiceConfig, proxy: Option<&str>) -> Result<Self> {
        haopaper_domain::request_url(&config.base_url, "")?;
        Ok(Self {
            http: crate::client_with_proxy(proxy)?,
            base: config.base_url.clone(),
        })
    }

    pub fn from_base_with_proxy(base_url: &str, proxy: Option<&str>) -> Result<Self> {
        let base = validate_sciverse_base(base_url)?;
        Ok(Self {
            http: crate::client_with_proxy(proxy)?,
            base,
        })
    }

    fn authorize(&self, request: reqwest::RequestBuilder, key: &str) -> reqwest::RequestBuilder {
        request
            .bearer_auth(key)
            .header("x-request-id", new_id())
            .header("x-sciverse-source", "windows-haopaper")
    }
    pub async fn catalog(&self, collection: &str, key: &str) -> Result<Value> {
        checked_json(
            self.authorize(self.http.get(url_path(&self.base, &["meta-catalog"])?), key)
                .query(&[
                    ("include_sample_values", "true"),
                    ("collection", collection),
                ])
                .send()
                .await
                .map_err(|e| anyhow::anyhow!("字段目录获取失败：{}", e.without_url()))?,
        )
        .await
    }
    pub async fn search(&self, filters: Value, key: &str) -> Result<Value> {
        self.post("meta-search", filters, key).await
    }
    pub async fn semantic(&self, query: &str, key: &str) -> Result<Value> {
        self.semantic_with_options(query, 10, "balanced", key).await
    }
    pub async fn semantic_with_options(
        &self,
        query: &str,
        top_k: u32,
        mode: &str,
        key: &str,
    ) -> Result<Value> {
        let mut body = json!({
            "query": query,
            "top_k": top_k.clamp(1, 50),
        });
        match mode {
            "fast" => {
                body["retrieval"] = json!("es");
            }
            "quality" => {
                body["retrieval"] = json!("hybrid");
                body["sub_queries"] = json!(3);
            }
            _ => {
                body["retrieval"] = json!("hybrid");
            }
        }
        self.post("agentic-search", body, key).await
    }
    pub async fn relations(&self, query: Value, key: &str) -> Result<Value> {
        self.post("meta-paper-relations", query, key).await
    }
    async fn post(&self, endpoint: &str, body: Value, key: &str) -> Result<Value> {
        checked_json(
            self.authorize(self.http.post(url_path(&self.base, &[endpoint])?), key)
                .json(&body)
                .send()
                .await
                .map_err(|e| anyhow::anyhow!("SciVerse 请求失败：{}", e.without_url()))?,
        )
        .await
    }
    pub async fn content(&self, doc_id: &str, offset: u64, limit: u32, key: &str) -> Result<Value> {
        self.content_in("papers", doc_id, offset, limit, key).await
    }
    pub async fn content_in(
        &self,
        collection: &str,
        doc_id: &str,
        offset: u64,
        limit: u32,
        key: &str,
    ) -> Result<Value> {
        if doc_id.trim().is_empty() {
            bail!("论文没有全文 doc_id，不能读取正文");
        }
        let col = if collection == "patents" {
            "patents"
        } else {
            "papers"
        };
        checked_json(
            self.authorize(self.http.get(url_path(&self.base, &["content"])?), key)
                .query(&[
                    ("collection", col.to_owned()),
                    ("doc_id", doc_id.to_owned()),
                    ("offset", offset.to_string()),
                    ("limit", limit.clamp(512, 65536).to_string()),
                ])
                .send()
                .await
                .map_err(|e| anyhow::anyhow!("正文读取失败：{}", e.without_url()))?,
        )
        .await
    }
    pub async fn resource(&self, name: &str, key: &str) -> Result<(String, Vec<u8>)> {
        if name.contains('\\') || name.split('/').any(|s| s == "..") || name.starts_with('/') {
            bail!("图片资源名称越界");
        }
        let response = self
            .authorize(self.http.get(url_path(&self.base, &["resource"])?), key)
            .query(&[("file_name", name)])
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("图片读取失败：{}", e.without_url()))?;
        if !response.status().is_success() {
            bail!("图片服务返回 {}", response.status());
        }
        let media = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_owned();
        if !media.starts_with("image/") {
            bail!("资源响应不是图片");
        }
        Ok((media, response.bytes().await?.to_vec()))
    }
}
