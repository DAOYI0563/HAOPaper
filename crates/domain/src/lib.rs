mod api;
mod backup;
mod browser;
mod config;
mod experiment;
mod integrity;
mod policy;
pub mod publication_assets;
mod research;
mod science;
mod simulation;
pub mod workflow_export;

pub use api::*;
pub use backup::*;
pub use browser::*;
pub use config::*;
pub use experiment::*;
pub use integrity::*;
pub use policy::*;
pub use research::*;
pub use science::*;
pub use simulation::*;

pub const CONTRACT_VERSION: u32 = 1;
pub const SCHEMA_VERSION: u32 = 7;

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, thiserror::Error)]
#[error("{message}")]
pub struct AppError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

impl AppError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            retryable: false,
        }
    }
}

pub type AppResult<T> = Result<T, AppError>;
