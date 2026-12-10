use crate::{herdr, resources::*, state::StateError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, SessionError>;

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("invalid request: {0}")]
    Invalid(String),
    #[error("request conflicts with durable state: {0}")]
    Conflict(String),
    #[error("record does not exist: {0}")]
    NotFound(String),
    #[error("execution infrastructure is unavailable: {0}")]
    Unavailable(String),
    #[error("operation outcome is uncertain; inspect it before retrying: {0}")]
    Uncertain(String),
    #[error(transparent)]
    State(#[from] StateError),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl From<ResourceError> for SessionError {
    fn from(error: ResourceError) -> Self {
        Self::Invalid(error.to_string())
    }
}
impl From<herdr::HerdrError> for SessionError {
    fn from(error: herdr::HerdrError) -> Self {
        Self::Unavailable(error.to_string())
    }
}
impl From<serde_json::Error> for SessionError {
    fn from(error: serde_json::Error) -> Self {
        Self::Other(error.into())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionStartRequest {
    pub id: String,
    pub cwd: PathBuf,
    pub argv: Vec<String>,
    #[serde(default)]
    pub resources: ResourceRequest,
    #[serde(default)]
    pub priority: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionSendRequest {
    pub operation_id: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionActionRequest {
    pub operation_id: String,
}

/// Prompt-free operation metadata, rebuilt from the durable operation ledger.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UnresolvedOperation {
    pub operation_id: String,
    pub kind: String,
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRecord {
    pub id: String,
    pub cwd: PathBuf,
    pub core_id: Option<String>,
    pub address: Option<String>,
    pub launch_state: String,
    pub resources: ResourceRequest,
    pub priority: i32,
    pub queue_reasons: Vec<WaitReason>,
    /// Output of terminal metadata, never argv, environment, or prompt text.
    pub terminal: Option<Value>,
    pub verification: String,
    pub reservation_held: bool,
    pub last_error: Option<String>,
    #[serde(default)]
    pub unresolved_operations: Vec<UnresolvedOperation>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceOverview {
    pub snapshot: ResourceSnapshot,
    pub policy: ResourcePolicy,
    pub budget: ResourceBudget,
    pub active_jobs: usize,
    pub queued_jobs: usize,
    pub enforcement: EnforcementCapabilities,
}

pub(super) type SavingFolders = Arc<Mutex<Vec<PathBuf>>>;

pub struct SavingMark {
    pub(super) folders: SavingFolders,
    pub(super) folder: PathBuf,
}

impl Drop for SavingMark {
    fn drop(&mut self) {
        let mut folders = self.folders.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(index) = folders.iter().position(|folder| *folder == self.folder) {
            folders.swap_remove(index);
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct StoredSession {
    pub request_digest: String,
    pub launch_id: String,
    pub request: SessionStartRequest,
    /// Variables the terminal is given over what Herdr's own environment holds.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub environment: BTreeMap<String, String>,
    pub run: Option<herdr::RunRequest>,
    pub record: SessionRecord,
}

impl StoredSession {
    pub fn identity(&self) -> Result<herdr::TerminalIdentity> {
        match (&self.record.core_id, &self.record.address) {
            (Some(core_id), Some(address)) => Ok(herdr::TerminalIdentity {
                core_id: core_id.clone(),
                address: address.clone(),
            }),
            _ => Err(SessionError::Conflict(format!(
                "{} has no confirmed terminal yet",
                self.record.id
            ))),
        }
    }
}
