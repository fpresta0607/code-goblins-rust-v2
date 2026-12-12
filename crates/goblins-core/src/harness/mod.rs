//! Structured native harness turns over the existing Herdr session scheduler.
//!
//! Herdr owns process lifetime. The small one-shot wrapper is only a protocol
//! bridge: private stdin, bounded JSONL decoding, and an immutable receipt.
//! A missing receipt is uncertainty, never permission to repeat an agent turn.

mod agent_context;
mod goblin_names;
mod launcher;
pub use goblin_names::{choose_goblin_name, goblin_names};
mod mcp_config;
mod permission;
pub use permission::{
    PermissionCard, PermissionDecision, PermissionKind, PermissionOption, PermissionRequest,
};
pub mod qualification;
mod sandbox;
pub(crate) use sandbox::{
    AgentRun, LINK_OUTBOX, MAX_PRODUCT_FOLDERS, SandboxedCommand, agent_home, agent_links, bind,
    namespace_arguments, only_root_can_replace, run_product_command, upgrade_stored_sandboxes,
};
pub use sandbox::{Sandbox, SandboxStatus};
mod service;
mod steering;
#[cfg(all(test, target_os = "linux"))]
mod terminal;
mod tool_stores;
pub use tool_stores::{ToolStore, ToolStoreSource};
mod types;
mod wrapper;
pub use service::ChatService;
pub(crate) use service::{SCHEMA, chat_executable};
pub use types::*;
pub(crate) use wrapper::acp::{SessionSettings, client_capabilities, current_mode};
pub(crate) use wrapper::read_private_bytes;
pub use wrapper::{run_interactive, run_wrapper};

pub(crate) const MAX_PROMPT: usize = 256 * 1024;
pub(crate) const MAX_DESCRIPTOR: usize = 2 * 1024 * 1024;
pub(crate) const MAX_EVENT_LINE: usize = 1024 * 1024;
pub(crate) const MAX_JOURNAL: usize = 32 * 1024 * 1024;
/// Written by the wrapper beside a turn's journal, read by the controller.
pub(crate) const USAGE_FILE: &str = "usage.json";
/// Written by the ACP wrapper when a turn failed for a reason it can state.
pub(crate) const FAILURE_FILE: &str = "failure.json";
pub(crate) const ACTIVITY_FILE: &str = "activity.json";
pub(crate) const COMPACTION_FILE: &str = "compaction.json";
pub(crate) const PLAN_FILE: &str = "plan.json";
pub(crate) const PICTURE_FILE: &str = "picture-";
pub(crate) const MAX_ACTIVITY_LABEL: usize = 120;

fn validate_id(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 96
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        || value == "."
        || value == ".."
    {
        return Err(HarnessError::Invalid(
            "ID must be 1–96 letters, digits, -, _ or .".into(),
        ));
    }
    Ok(())
}

pub(crate) fn digest(value: &impl serde::Serialize) -> Result<String> {
    use sha2::{Digest, Sha256};
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(value)?)))
}
