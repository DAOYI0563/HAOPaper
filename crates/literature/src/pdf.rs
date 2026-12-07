use crate::search::{Paper, PaperSearchService, normalize_doi};
use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeSet, path::Path};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfCandidate {
    pub url: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetrievalAttempt {
    pub source: String,
    pub url: String,
    pub state: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PdfDiscovery {
    pub candidates: Vec<PdfCandidate>,
    pub attempts: Vec<RetrievalAttempt>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfDownload {
    pub source_url: String,
    pub final_url: String,
    pub bytes: u64,
    pub retrieved_at: String,
    pub attempts: Vec<RetrievalAttempt>,
    /// Download validity alone does not verify the identity or contents of a paper.
    pub identity_state: String,
}

/// Last-resort parser availability, resolved the same way the desk resolves tools:
/// an explicit override, then PATH. `None` means no local text extraction is possible.
pub fn pdftotext_executable() -> Option<std::path::PathBuf> {
    if let Ok(path) = std::env::var("HAOPAPER_PDFTOTEXT") {
        let path = path.trim();
        if !path.is_empty() && Path::new(path).is_file() {
            return Some(Path::new(path).to_path_buf());
        }
    }
    for name in ["pdftotext", "pdftotext.exe"] {
        if let Ok(output) = std::process::Command::new(name).arg("-v").output() {
            // pdftotext prints its version banner on stderr and exits non-zero for -v.
            let banner = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            if banner.to_lowercase().contains("pdftotext") || output.status.success() {
                return Some(std::path::PathBuf::from(name));
            }
        }
    }
    None
}

/// Extract the PDF's own text layer with `pdftotext -layout`. Returns `None` when the
/// document has no text layer at all (a scan), which plain text cannot repair.
pub fn extract_text_layer(
    executable: &Path,
    source: &Path,
    destination: &Path,
) -> Result<Option<String>> {
    let output = std::process::Command::new(executable)
        .arg("-q")
        .arg("-layout")
        .arg(source)
        .arg(destination)
        .output()
        .with_context(|| format!("无法运行 {}", executable.display()))?;
    if !output.status.success() {
        bail!(
            "pdftotext 抽取失败：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let text = std::fs::read_to_string(destination).unwrap_or_default();
    if text.trim().len() < 100 {
        return Ok(None);
    }
    Ok(Some(text))
}

/// Wrap plain extracted text as a canonical document. Structure is absent by design,
/// so the quality gate reports it as needing review instead of pretending otherwise.
pub fn plain_text_document(
    text: &str,
    resource_root: &Path,
) -> Result<crate::mineru::CanonicalDocument> {
    use crate::mineru::{CanonicalBlock, inspect_quality};
    let markdown = text.to_owned();
    let blocks = vec![CanonicalBlock {
        id: "text-1".into(),
        page: 1,
        kind: "text".into(),
        text: markdown.chars().take(200_000).collect(),
        raw: serde_json::json!({"source": "pdftotext"}),
    }];
    let mut quality = inspect_quality(&markdown, &blocks, &resource_root.to_path_buf());
    quality.issues.push(
        "仅使用 PDF 文本层（pdftotext）：无版面、公式与表格结构，需要与原文核对".into(),
    );
    quality.passed_automatic_checks = false;
    Ok(crate::mineru::CanonicalDocument {
        markdown,
        blocks,
        assets: vec![],
        quality,
    })
}

impl PaperSearchService {
    pub async fn discover_pdf(&self, paper: &Paper) -> Result<PdfDiscovery> {
        if !paper.identity_verified || paper.title.trim().is_empty() || paper.source_id.is_empty() {
            bail!("先核对论文身份，再获取原文");
        }
        let mut result = PdfDiscovery::default();
        let mut seen = BTreeSet::new();
        for url in &paper.pdf_urls {
            add_candidate(
                &mut result,
                &mut seen,
                url,
                &format!("{} metadata", paper.source),
            );
        }
        // Native repository URLs are derived only from verified repository identifiers.
        if paper.source == "arxiv" {
            if let Ok(url) = url::Url::parse(&paper.source_id) {
                if matches!(url.host_str(), Some("arxiv.org" | "export.arxiv.org")) {
                    if let Some(id) = url.path().strip_prefix("/abs/") {
                        add_candidate(
                            &mut result,
                            &mut seen,
                            &format!("https://arxiv.org/pdf/{id}"),
                            "arxiv",
                        );
                    }
                }
            }
        }
        if let Some(doi) = &paper.doi {
            let doi = normalize_doi(doi);
            if let Some(service) = self.services.get("unpaywall") {
                if let Some(email) = service
                    .options
                    .get("email")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                {
                    let endpoint = crate::url_path(&service.base_url, &[&doi])?;
                    match self
                        .get("unpaywall", endpoint.clone(), &[("email", email.into())])
                        .await
                    {
                        Ok(raw)
                            if raw["doi"].as_str().map(normalize_doi).as_deref()
                                == Some(doi.as_str()) =>
                        {
                            if let Some(url) = raw
                                .pointer("/best_oa_location/url_for_pdf")
                                .and_then(Value::as_str)
                            {
                                add_candidate(&mut result, &mut seen, url, "unpaywall");
                            }
                            for location in raw["oa_locations"].as_array().into_iter().flatten() {
                                if let Some(url) = location["url_for_pdf"].as_str() {
                                    add_candidate(&mut result, &mut seen, url, "unpaywall");
                                }
                            }
                            result.attempts.push(RetrievalAttempt {
                                source: "unpaywall".into(),
                                url: public_url(endpoint.as_str()),
                                state: "completed".into(),
                                reason: None,
                            });
                        }
                        Ok(_) => result.attempts.push(RetrievalAttempt {
                            source: "unpaywall".into(),
                            url: public_url(endpoint.as_str()),
                            state: "failed".into(),
                            reason: Some("解析结果 DOI 与目标论文不一致".into()),
                        }),
                        Err(error) => result.attempts.push(RetrievalAttempt {
                            source: "unpaywall".into(),
                            url: public_url(endpoint.as_str()),
                            state: "failed".into(),
                            reason: Some(error.to_string()),
                        }),
                    }
                } else {
                    result.attempts.push(RetrievalAttempt {
                        source: "unpaywall".into(),
                        url: String::new(),
                        state: "unconfigured".into(),
                        reason: Some("Unpaywall DOI 解析需要在服务选项中配置 email".into()),
                    });
                }
            }
            // Repository discovery uses an exact DOI filter, never a guessed title match.
            if paper.source != "arxiv" || result.candidates.is_empty() {
                let endpoint = crate::url_path(
                    self.base("openalex", "https://api.openalex.org"),
                    &["works"],
                )?;
                match self
                    .get(
                        "openalex",
                        endpoint.clone(),
                        &[
                            ("filter", format!("doi:https://doi.org/{doi}")),
                            ("per-page", "1".into()),
                        ],
                    )
                    .await
                {
                    Ok(raw) => {
                        for work in raw["results"].as_array().into_iter().flatten() {
                            if work["doi"].as_str().map(normalize_doi).as_deref()
                                != Some(doi.as_str())
                            {
                                continue;
                            }
                            for location in work["locations"].as_array().into_iter().flatten() {
                                if let Some(url) = location["pdf_url"].as_str() {
                                    add_candidate(&mut result, &mut seen, url, "openalex");
                                }
                            }
                        }
                        result.attempts.push(RetrievalAttempt {
                            source: "openalex".into(),
                            url: public_url(endpoint.as_str()),
                            state: "completed".into(),
                            reason: None,
                        });
                    }
                    Err(error) => result.attempts.push(RetrievalAttempt {
                        source: "openalex".into(),
                        url: public_url(endpoint.as_str()),
                        state: "failed".into(),
                        reason: Some(error.to_string()),
                    }),
                }
            }
        }
        Ok(result)
    }
}

fn add_candidate(
    result: &mut PdfDiscovery,
    seen: &mut BTreeSet<String>,
    value: &str,
    source: &str,
) {
    if let Ok(mut url) = download_url(value) {
        if matches!(url.host_str(), Some("arxiv.org" | "export.arxiv.org")) {
            let _ = url.set_scheme("https");
        }
        if seen.insert(url.to_string()) {
            result.candidates.push(PdfCandidate {
                url: url.to_string(),
                source: source.into(),
            });
        }
    }
}
fn download_url(value: &str) -> Result<url::Url> {
    let url = url::Url::parse(value)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("下载地址必须是无内嵌认证信息的 HTTP / HTTPS URL");
    }
    Ok(url)
}
fn public_url(value: &str) -> String {
    match url::Url::parse(value) {
        Ok(mut url) => {
            url.set_query(None);
            url.set_fragment(None);
            url.to_string()
        }
        Err(_) => String::new(),
    }
}

/// Streams to a temporary file; HTML responses and partial downloads are never published.
pub async fn download_pdf(
    discovery: &PdfDiscovery,
    destination: &Path,
    max_bytes: u64,
) -> Result<PdfDownload> {
    if destination.exists() {
        bail!("下载目标已存在，请先核对已有材料");
    }
    let client = crate::client()?;
    let mut attempts = discovery.attempts.clone();
    for candidate in &discovery.candidates {
        let partial = destination.with_extension("download-partial");
        let outcome = async {
            let mut url = download_url(&candidate.url)?;
            let mut redirects = BTreeSet::new();
            let response = loop {
                if !redirects.insert(url.to_string()) || redirects.len() > 10 {
                    bail!("下载地址循环重定向或跳转过多");
                }
                let response = client
                    .get(url.clone())
                    .send()
                    .await
                    .map_err(|e| anyhow::anyhow!("下载连接失败：{}", e.without_url()))?;
                if response.status().is_redirection() {
                    let next = response
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .context("下载重定向缺少目标")?
                        .to_str()?;
                    url = download_url(url.join(next)?.as_str())?;
                    continue;
                }
                if !response.status().is_success() {
                    bail!("原文服务返回 HTTP {}", response.status());
                }
                if response
                    .content_length()
                    .is_some_and(|size| size > max_bytes)
                {
                    bail!("论文超过配置的单文件大小上限");
                }
                break response;
            };
            if let Some(parent) = destination.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            let mut file = tokio::fs::File::create(&partial).await?;
            let mut stream = response.bytes_stream();
            let mut size = 0u64;
            let mut prefix = Vec::<u8>::new();
            while let Some(chunk) = stream.next().await {
                let chunk =
                    chunk.map_err(|e| anyhow::anyhow!("PDF 传输中断：{}", e.without_url()))?;
                size += chunk.len() as u64;
                if size > max_bytes {
                    bail!("论文超过配置的单文件大小上限");
                }
                if prefix.len() < 5 {
                    prefix.extend(chunk.iter().take(5 - prefix.len()));
                    if prefix.len() == 5 && prefix != b"%PDF-" {
                        bail!("服务返回的不是 PDF，可能需要登录或跳转到出版页面");
                    }
                }
                file.write_all(&chunk).await?;
            }
            if prefix != b"%PDF-" {
                bail!("PDF 文件内容不完整");
            }
            file.sync_all().await?;
            drop(file);
            tokio::fs::rename(&partial, destination).await?;
            Ok::<_, anyhow::Error>((size, public_url(url.as_str())))
        }
        .await;
        match outcome {
            Ok((bytes, final_url)) => {
                attempts.push(RetrievalAttempt {
                    source: candidate.source.clone(),
                    url: public_url(&candidate.url),
                    state: "downloaded".into(),
                    reason: None,
                });
                return Ok(PdfDownload {
                    source_url: public_url(&candidate.url),
                    final_url,
                    bytes,
                    retrieved_at: haopaper_domain::now(),
                    attempts,
                    identity_state: "metadata_verified_content_pending".into(),
                });
            }
            Err(error) => {
                let _ = tokio::fs::remove_file(&partial).await;
                attempts.push(RetrievalAttempt {
                    source: candidate.source.clone(),
                    url: public_url(&candidate.url),
                    state: "failed".into(),
                    reason: Some(error.to_string()),
                });
            }
        }
    }
    bail!("未能获取目标 PDF：{}", serde_json::to_string(&attempts)?)
}
