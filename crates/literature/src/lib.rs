pub mod mineru;
pub mod pdf;
pub mod sciverse;
pub mod search;

use anyhow::{Result, bail};
use std::time::Duration;

pub fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(120))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("HAOPaper/0.1 (research workbench)")
        .build()?)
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
