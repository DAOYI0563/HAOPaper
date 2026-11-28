use crate::{checked_json, url_path};
use anyhow::{Result, bail};
use haopaper_domain::{ServiceConfig, new_id};
use serde_json::{Value, json};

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
        self.post("agentic-search", json!({"query":query}), key)
            .await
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
    pub async fn content(
        &self,
        doc_id: &str,
        offset: u64,
        length: u32,
        key: &str,
    ) -> Result<Value> {
        if doc_id.trim().is_empty() {
            bail!("论文没有全文 doc_id，不能读取正文");
        }
        // Offsets are UTF-8 bytes from the service, never character positions.
        checked_json(
            self.authorize(self.http.get(url_path(&self.base, &["content"])?), key)
                .query(&[
                    ("doc_id", doc_id.to_owned()),
                    ("offset", offset.to_string()),
                    ("length", length.to_string()),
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
