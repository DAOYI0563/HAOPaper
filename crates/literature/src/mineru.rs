use crate::{checked_json, url_path};

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct SubmissionUnknown(pub String);
use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use haopaper_domain::{ServiceConfig, new_id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParseOptions {
    pub model: String,
    pub ocr: bool,
    pub language: String,
    pub pages: Option<String>,
}

impl ParseOptions {
    pub fn validate(&self) -> Result<()> {
        if !["vlm", "pipeline"].contains(&self.model.as_str()) {
            bail!("精确解析只接受 vlm 或 pipeline 模型");
        }
        if self.language.trim().is_empty() {
            bail!("必须指定文档实际语言");
        }
        if self.model == "vlm" && !self.ocr {
            bail!("复杂学术文档的 vlm 模式需要启用 OCR");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadBatch {
    pub batch_id: String,
    pub upload_url: String,
    pub data_id: String,
    pub options: ParseOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParseStatus {
    pub state: String,
    pub data_id: String,
    pub zip_url: Option<String>,
    pub error: Option<String>,
    pub progress: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanonicalBlock {
    pub id: String,
    pub page: u32,
    pub kind: String,
    pub text: String,
    pub raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParseQuality {
    pub checked: bool,
    pub passed_automatic_checks: bool,
    pub requires_review: bool,
    pub issues: Vec<String>,
    pub headings: usize,
    pub formulas: usize,
    pub tables: usize,
    pub first_excerpt: String,
    pub last_excerpt: String,
    pub references_tail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanonicalDocument {
    pub markdown: String,
    pub blocks: Vec<CanonicalBlock>,
    pub assets: Vec<String>,
    pub quality: ParseQuality,
}

#[derive(Clone)]
pub struct MinerUClient {
    http: reqwest::Client,
    base: String,
}

impl MinerUClient {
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

    /// Persist the returned batch identity before uploading. Upload automatically starts extraction.
    pub async fn prepare_upload(
        &self,
        name: &str,
        data_id: &str,
        options: &ParseOptions,
        key: &str,
    ) -> Result<UploadBatch> {
        options.validate()?;
        if data_id.is_empty()
            || data_id.len() > 128
            || !data_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        {
            bail!("解析数据标识不合法");
        }
        let mut file = json!({"name":name,"data_id":data_id,"is_ocr":options.ocr});
        if let Some(pages) = &options.pages {
            file["page_ranges"] = json!(pages);
        }
        let body = json!({"files":[file],"model_version":options.model,"language":options.language,"enable_formula":true,"enable_table":true});
        let response = self
            .http
            .post(url_path(&self.base, &["file-urls", "batch"])?)
            .bearer_auth(key)
            .json(&body)
            .send()
            .await
            .map_err(|e| {
                SubmissionUnknown(format!("申请解析任务的结果待核对：{}", e.without_url()))
            })?;
        let raw = checked_json(response).await?;
        check_code(&raw)?;
        let batch_id = raw
            .pointer("/data/batch_id")
            .and_then(Value::as_str)
            .ok_or_else(|| SubmissionUnknown("MinerU 未返回 batch_id".into()))?
            .into();
        let upload_url = raw
            .pointer("/data/file_urls/0")
            .and_then(Value::as_str)
            .ok_or_else(|| SubmissionUnknown("MinerU 未返回上传地址".into()))?
            .into();
        Ok(UploadBatch {
            batch_id,
            upload_url,
            data_id: data_id.into(),
            options: options.clone(),
        })
    }

    pub async fn upload(&self, batch: &UploadBatch, path: &Path) -> Result<()> {
        let url = url::Url::parse(&batch.upload_url)?;
        if url.scheme() != "https" {
            bail!("MinerU 上传地址必须使用 HTTPS");
        }
        let file = tokio::fs::File::open(path).await?;
        let length = file.metadata().await?.len();
        if length > 200 * 1024 * 1024 {
            bail!("文件超过 MinerU 单文件 200 MB 接口限制");
        }
        let stream = tokio_util::io::ReaderStream::new(file);
        // Signed object-storage URLs receive only the PDF; never forward the service token.
        let response = self
            .http
            .put(url)
            .header(reqwest::header::CONTENT_LENGTH, length)
            .body(reqwest::Body::wrap_stream(stream))
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("上传回执未知，先查询原批次：{}", e.without_url()))?;
        if !response.status().is_success() {
            bail!("PDF 上传失败（HTTP {}）", response.status());
        }
        Ok(())
    }

    pub async fn status(&self, batch_id: &str, data_id: &str, key: &str) -> Result<ParseStatus> {
        let response = self
            .http
            .get(url_path(
                &self.base,
                &["extract-results", "batch", batch_id],
            )?)
            .bearer_auth(key)
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("解析状态暂时无法读取：{}", e.without_url()))?;
        let raw = checked_json(response).await?;
        check_code(&raw)?;
        let items = raw
            .pointer("/data/extract_result")
            .and_then(Value::as_array)
            .context("解析响应缺少结果列表")?;
        let item = items
            .iter()
            .find(|v| v["data_id"].as_str() == Some(data_id))
            .context("原批次中没有找到对应文档，不能重复提交")?;
        Ok(ParseStatus {
            state: item["state"].as_str().context("解析状态缺失")?.into(),
            data_id: data_id.into(),
            zip_url: item["full_zip_url"].as_str().map(Into::into),
            error: item["err_msg"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(Into::into),
            progress: item.get("extract_progress").cloned(),
        })
    }

    pub async fn download(&self, url: &str, destination: &Path) -> Result<()> {
        let url = url::Url::parse(url)?;
        if url.scheme() != "https" {
            bail!("解析结果下载地址必须使用 HTTPS");
        }
        let response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("无法获取解析结果：{}", e.without_url()))?;
        if !response.status().is_success() {
            bail!("解析结果下载失败（HTTP {}）", response.status());
        }
        if let Some(parent) = destination.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let temp = destination.with_extension(format!("{}.partial", new_id()));
        let mut file = tokio::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)
            .await?;
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            file.write_all(&chunk.map_err(|e| anyhow::anyhow!("下载中断：{}", e.without_url()))?)
                .await?;
        }
        file.sync_all().await?;
        drop(file);
        tokio::fs::rename(temp, destination).await?;
        Ok(())
    }
}

fn check_code(raw: &Value) -> Result<()> {
    if raw["code"].as_i64() != Some(0) {
        bail!("MinerU 返回服务错误，代码 {}", raw["code"]);
    }
    Ok(())
}

/// Extract to a new directory only. No overwrite, traversal, or archive symlinks.
pub fn unpack(archive: &Path, destination: &Path) -> Result<CanonicalDocument> {
    if destination.exists() {
        bail!("解析输出目录已存在，不覆盖历史版本");
    }
    let parent = destination.parent().context("解析输出路径无效")?;
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(".parse-{}", new_id()));
    fs::create_dir(&temp)?;
    let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
    let mut assets = vec![];
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let relative = entry.enclosed_name().context("解析归档包含越界路径")?;
        if entry.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            bail!("解析归档不允许符号链接");
        }
        if relative
            .components()
            .any(|c| c.as_os_str().to_string_lossy().contains(':'))
        {
            bail!("解析归档包含非法 Windows 路径");
        }
        total = total
            .checked_add(entry.size())
            .context("解析归档大小无效")?;
        if total > 4 * 1024 * 1024 * 1024 {
            bail!("解析归档超过单文档展开大小限制");
        }
        let path = temp.join(&relative);
        if entry.is_dir() {
            fs::create_dir_all(&path)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut output = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)?;
        std::io::copy(&mut entry, &mut output)?;
        output.sync_all()?;
        assets.push(relative.to_string_lossy().replace('\\', "/"));
    }
    let md = assets
        .iter()
        .find(|p| p.ends_with("full.md"))
        .or_else(|| assets.iter().find(|p| p.ends_with(".md")))
        .context("解析归档未包含 Markdown")?;
    let markdown = fs::read_to_string(temp.join(md))?;
    let content_path = assets.iter().find(|p| p.ends_with("content_list.json"));
    let mut blocks = vec![];
    if let Some(path) = content_path {
        let content: Value = serde_json::from_reader(File::open(temp.join(path))?)?;
        for (i, block) in content
            .as_array()
            .context("解析内容列表格式不正确")?
            .iter()
            .enumerate()
        {
            let text = block["text"]
                .as_str()
                .or_else(|| block["table_body"].as_str())
                .or_else(|| block["latex"].as_str())
                .unwrap_or("")
                .to_owned();
            let page = block["page_idx"]
                .as_u64()
                .context("解析块缺少页码，无法建立原文定位")?;
            blocks.push(CanonicalBlock {
                id: format!("p{}-b{}", page + 1, i + 1),
                page: u32::try_from(page + 1)?,
                kind: block["type"].as_str().unwrap_or("unknown").into(),
                text,
                raw: block.clone(),
            });
        }
    }
    let quality = inspect_quality(
        &markdown,
        &blocks,
        &temp.join(md).parent().unwrap_or(&temp).to_path_buf(),
    );
    fs::rename(temp, destination)?;
    Ok(CanonicalDocument {
        markdown,
        blocks,
        assets,
        quality,
    })
}

pub fn inspect_quality(
    markdown: &str,
    blocks: &[CanonicalBlock],
    resource_root: &PathBuf,
) -> ParseQuality {
    let mut issues = vec![];
    if markdown.trim().len() < 100 {
        issues.push("解析文本过短，需要与原文核对".into());
    }
    if blocks.is_empty() {
        issues.push("缺少带页码的内容块，不能用于精确证据定位".into());
    }
    if markdown.contains('\u{fffd}') {
        issues.push("文本包含字符替换符，需要检查 OCR 或字体映射".into());
    }
    let headings = markdown
        .lines()
        .filter(|line| line.starts_with('#'))
        .count();
    if headings == 0 {
        issues.push("未识别标题层级".into());
    }
    let pattern = regex::Regex::new(r"!\[[^\]]*\]\(([^)]+)\)").expect("static regex");
    for capture in pattern.captures_iter(markdown) {
        let path = capture[1].trim();
        if path.starts_with("http:") || path.starts_with("https:") {
            issues.push(format!("图片未随包保存：{path}"));
        } else if path.contains("..")
            || Path::new(path).is_absolute()
            || !resource_root.join(path).is_file()
        {
            issues.push(format!("图片引用缺失或越界：{path}"));
        }
    }
    if markdown.matches("$$").count() % 2 != 0 {
        issues.push("块公式分隔符未配对".into());
    }
    let lines = markdown.lines().collect::<Vec<_>>();
    let references = lines.iter().position(|l| {
        let s = l.trim_start_matches('#').trim().to_lowercase();
        s == "references" || s == "bibliography" || s == "参考文献"
    });
    let references_tail = references.map(|start| {
        let level = lines[start].chars().take_while(|c| *c == '#').count();
        let end = lines
            .iter()
            .enumerate()
            .skip(start + 1)
            .find_map(|(index, line)| {
                let heading = line.chars().take_while(|c| *c == '#').count();
                (heading > 0 && (level == 0 || heading <= level)).then_some(index)
            })
            .unwrap_or(lines.len());
        lines[start..end]
            .iter()
            .copied()
            .collect::<Vec<_>>()
            .join("\n")
            .chars()
            .rev()
            .take(1200)
            .collect::<String>()
            .chars()
            .rev()
            .collect()
    });
    if references.is_none() {
        issues.push("未定位参考文献章节，需要核对文档类型与末页".into());
    }
    ParseQuality {
        checked: true,
        passed_automatic_checks: issues.is_empty(),
        requires_review: true,
        issues,
        headings,
        formulas: blocks.iter().filter(|b| b.kind == "equation").count(),
        tables: blocks.iter().filter(|b| b.kind == "table").count(),
        first_excerpt: markdown.chars().take(1200).collect(),
        last_excerpt: markdown
            .chars()
            .rev()
            .take(1200)
            .collect::<String>()
            .chars()
            .rev()
            .collect(),
        references_tail,
    }
}
