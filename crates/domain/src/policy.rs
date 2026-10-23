use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyStatus {
    Draft,
    Evaluated,
    Promoted,
    Superseded,
    RolledBack,
}

impl PolicyStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Draft => "草稿",
            Self::Evaluated => "已评测",
            Self::Promoted => "已晋升",
            Self::Superseded => "已被替代",
            Self::RolledBack => "已回滚",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PolicyVariant {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub content: String,
    pub status: PolicyStatus,
    pub baseline: Option<String>,
    #[serde(default)]
    pub metrics: Value,
    #[serde(default)]
    pub evaluation: Option<Value>,
    pub notes: String,
    pub created_at: String,
    pub updated_at: String,
    pub promoted_at: Option<String>,
    pub rolled_back_at: Option<String>,
}

pub const POLICY_KINDS: [&str; 5] = [
    "theory_prompt",
    "context_compaction",
    "simulation_code",
    "route_policy",
    "tool_policy",
];
