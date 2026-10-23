use crate::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserConfig {
    pub enabled: bool,
    pub chromium_extension_ids: Vec<String>,
    pub selected_profile_id: Option<String>,
}
impl BrowserConfig {
    pub fn validate(&self) -> AppResult<()> {
        if self
            .chromium_extension_ids
            .iter()
            .any(|id| id.len() != 32 || !id.bytes().all(|b| (b'a'..=b'p').contains(&b)))
        {
            return Err(AppError::new(
                "invalid_extension",
                "Chrome / Edge 扩展标识必须是 32 位 a—p 字母",
            ));
        }
        if let Some(id) = &self.selected_profile_id {
            stable_id(id)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserSession {
    pub session_id: String,
    pub profile_id: String,
    pub browser: String,
    pub extension_id: String,
    pub extension_version: String,
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub origins: Vec<String>,
    pub state: String,
    pub connected_at: String,
    pub last_seen: String,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BrowserAction {
    Navigate {
        url: String,
    },
    Snapshot {
        tab_id: u64,
        #[serde(default)]
        text_offset: u32,
        #[serde(default = "snapshot_length")]
        text_length: u32,
        #[serde(default)]
        node_offset: u32,
    },
    Click {
        tab_id: u64,
        document_id: String,
        #[serde(rename = "ref")]
        reference: String,
    },
    Fill {
        tab_id: u64,
        document_id: String,
        #[serde(rename = "ref")]
        reference: String,
        value: String,
    },
    CloseTask,
    Reconcile {
        request_id: String,
    },
}
fn snapshot_length() -> u32 {
    60000
}
impl BrowserAction {
    pub fn capability(&self) -> &'static str {
        match self {
            Self::Navigate { .. } => "navigate",
            Self::Snapshot { .. } => "snapshot",
            Self::Click { .. } => "click",
            Self::Fill { .. } => "fill",
            Self::CloseTask => "close_task",
            Self::Reconcile { .. } => "reconcile",
        }
    }
    pub fn validate(&self) -> AppResult<()> {
        match self {
            Self::Navigate { url } => {
                let parsed = url::Url::parse(url)
                    .map_err(|_| AppError::new("invalid_url", "网页地址无效"))?;
                if !["https", "http"].contains(&parsed.scheme())
                    || parsed.host_str().is_none()
                    || !parsed.username().is_empty()
                    || parsed.password().is_some()
                {
                    return Err(AppError::new(
                        "invalid_url",
                        "仅支持不含认证信息的 HTTP / HTTPS 地址",
                    ));
                }
            }
            Self::Click {
                document_id,
                reference,
                ..
            }
            | Self::Fill {
                document_id,
                reference,
                ..
            } => {
                stable_id(document_id)?;
                if reference.is_empty() || !reference.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(AppError::new(
                        "stale_element",
                        "请使用最近页面快照中的元素标识",
                    ));
                }
            }
            Self::Snapshot { text_length, .. } if *text_length == 0 || *text_length > 100000 => {
                return Err(AppError::new(
                    "invalid_page_range",
                    "页面片段长度应为 1—100000 个字符",
                ));
            }
            Self::Reconcile { request_id } => stable_id(request_id)?,
            _ => {}
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserActionRecord {
    pub id: String,
    pub project_id: String,
    pub run_id: String,
    pub task_id: String,
    pub attempt_id: String,
    pub scope_id: String,
    pub session_id: String,
    #[serde(default)]
    pub connection_id: String,
    pub action: BrowserAction,
    pub state: String,
    pub created_at: String,
    pub updated_at: String,
    pub receipt: Option<Value>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserStatus {
    pub default_browser: String,
    pub default_progid: String,
    pub host_registered: bool,
    pub automation_ready: bool,
    pub selected_profile_id: Option<String>,
    pub sessions: Vec<BrowserSession>,
    pub reason: Option<String>,
}
