pub mod bibtex;
pub mod hub;
pub mod mineru;
pub mod oxr;
pub mod pdf;
pub mod sciverse;
pub mod search;

use anyhow::{Result, bail};
use std::time::Duration;

pub fn client() -> Result<reqwest::Client> {
    client_with_proxy(None)
}

/// Resolve an effective proxy URL: explicit HAOPaper setting > env vars > Windows system proxy.
pub fn effective_proxy(configured: Option<&str>) -> Option<String> {
    if let Some(url) = configured.map(str::trim).filter(|u| !u.is_empty()) {
        return Some(url.to_owned());
    }
    for key in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    windows_system_proxy()
}

#[cfg(windows)]
fn windows_system_proxy() -> Option<String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok()?;
    let enabled: u32 = key.get_value("ProxyEnable").ok()?;
    if enabled == 0 {
        return None;
    }
    let server: String = key.get_value("ProxyServer").ok()?;
    parse_windows_proxy_server(&server)
}

#[cfg(not(windows))]
fn windows_system_proxy() -> Option<String> {
    None
}

pub(crate) fn parse_windows_proxy_server(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains('=') {
        let mut fallback = None;
        for part in trimmed.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            if let Some((scheme, addr)) = part.split_once('=') {
                let addr = addr.trim();
                if addr.is_empty() {
                    continue;
                }
                let formatted = if addr.contains("://") {
                    addr.to_owned()
                } else {
                    format!("http://{addr}")
                };
                if scheme.eq_ignore_ascii_case("https") {
                    return Some(formatted);
                }
                if scheme.eq_ignore_ascii_case("http") && fallback.is_none() {
                    fallback = Some(formatted);
                }
            }
        }
        return fallback;
    }
    if trimmed.contains("://") {
        Some(trimmed.to_owned())
    } else {
        Some(format!("http://{trimmed}"))
    }
}

/// 可选 HTTP 代理（`http://host:port`）的文献服务客户端。
pub fn client_with_proxy(proxy_url: Option<&str>) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(120))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("HAOPaper/0.1 (research workbench)");
    if let Some(url) = proxy_url.filter(|u| !u.trim().is_empty()) {
        builder = builder.proxy(
            reqwest::Proxy::all(url)?
                .no_proxy(reqwest::NoProxy::from_string("localhost,127.0.0.1,::1")),
        );
    } else {
        builder = builder.no_proxy();
    }
    builder.build().map_err(Into::into)
}

pub async fn checked_json(response: reqwest::Response) -> Result<serde_json::Value> {
    if !response.status().is_success() {
        bail!("服务请求失败（HTTP {}）", response.status());
    }
    Ok(response
        .json()
        .await
        .map_err(|e| anyhow::anyhow!("服务响应不完整：{}", e.without_url()))?)
}

pub fn url_path(base: &str, segments: &[&str]) -> Result<url::Url> {
    let base = haopaper_domain::request_url(base, "")?;
    let mut url = url::Url::parse(&base)?;
    url.path_segments_mut()
        .map_err(|_| anyhow::anyhow!("服务地址不能包含此路径"))?
        .pop_if_empty()
        .extend(segments);
    Ok(url)
}
