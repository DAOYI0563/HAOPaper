use crate::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupJob {
    pub id: String,
    pub project_id: String,
    pub state: String,
    pub created_at: String,
    pub trigger_id: Option<String>,
    pub destination: Option<String>,
    pub handoff: bool,
    pub snapshot_at: Option<String>,
    pub research_revision: Option<u32>,
    pub stage: Option<Stage>,
    pub directory: Option<String>,
    pub copied_bytes: u64,
    pub total_bytes: u64,
    pub gaps: Vec<String>,
    pub error: Option<String>,
    pub next_retry_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupFile {
    /// Path relative to the project's directory in a restored workspace.
    pub path: String,
    /// Path relative to this recovery point; only the generated objects prefix may escape it.
    pub stored_path: String,
    pub size: u64,
    pub artifact: Option<ObjectRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupManifest {
    pub format_version: u32,
    pub schema_version: u32,
    pub id: String,
    pub project_id: String,
    pub run_id: String,
    pub source_instance_id: String,
    pub created_at: String,
    pub research_revision: u32,
    pub stage: Stage,
    pub handoff: bool,
    pub files: Vec<BackupFile>,
    pub gaps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecoveryState {
    pub project_id: String,
    pub source_instance_id: String,
    pub backup_id: String,
    pub handoff: bool,
    pub pending: bool,
    pub imported_at: String,
    pub gaps: Vec<String>,
    pub settings: Settings,
    pub original_runs: Vec<ResearchRun>,
}
