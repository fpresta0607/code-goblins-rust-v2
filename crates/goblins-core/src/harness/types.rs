use crate::{resources::ResourceRequest, session::SessionError, state::StateError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, path::PathBuf};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, HarnessError>;

#[derive(Debug, Error)]
pub enum HarnessError {
    #[error("invalid harness request: {0}")]
    Invalid(String),
    #[error("harness request conflicts with durable state: {0}")]
    Conflict(String),
    #[error("chat or turn does not exist: {0}")]
    NotFound(String),
    #[error("{0}")]
    AccountsHeld(String),
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error(transparent)]
    State(#[from] StateError),
    #[error(transparent)]
    Environment(#[from] crate::environment::EnvironmentError),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}
impl From<std::io::Error> for HarnessError {
    fn from(value: std::io::Error) -> Self {
        Self::Other(value.into())
    }
}
impl From<serde_json::Error> for HarnessError {
    fn from(value: serde_json::Error) -> Self {
        Self::Other(value.into())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HarnessKind {
    ClaudeCode,
    Codex,
    Pi,
    Acp,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentMode {
    /// Preserve Herdr's existing account/login environment, then apply overrides.
    #[default]
    InheritCore,
    /// Clear the actual provider child's environment, copying only named keys.
    Allowlist,
}

/// Values in `set` are declared nonsecret. Credentials must be referenced by
/// owner-only files and are resolved only inside the Herdr-owned wrapper.
/// This is environment hygiene, not a filesystem/network security boundary.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChildEnvironment {
    #[serde(default)]
    pub mode: EnvironmentMode,
    #[serde(default)]
    pub inherit: Vec<String>,
    #[serde(default)]
    pub set: BTreeMap<String, String>,
    #[serde(default)]
    pub unset: Vec<String>,
    #[serde(default)]
    pub secret_files: BTreeMap<String, PathBuf>,
    /// target child key -> source key inherited by the wrapper. Values are
    /// resolved in the actual execution environment, before allowlist clearing.
    #[serde(default)]
    pub secret_environment: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum CodexSandbox {
    ReadOnly,
    #[default]
    WorkspaceWrite,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ClaudePermissionMode {
    #[default]
    Default,
    AcceptEdits,
    Plan,
}

/// Server-owned local bridge invocation. Contains no prompt or secret values.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpBridgeConfig {
    pub command: PathBuf,
    pub args: Vec<String>,
}

/// Plan, the sandbox, and working outside it; outside needs the owner's grant
/// for the chat. Whether the agent asks first is the separate `ApprovalMode`.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SandboxMode {
    ProjectReadonly,
    #[default]
    ProjectWrite,
    OutsideSandbox,
}

/// When an agent must ask the owner before it acts, named as in T3 Code.
/// Only the owner chooses it; an agent never can.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    /// Asks before commands and file changes.
    #[default]
    Supervised,
    /// Asks before commands, and before file changes outside its folder.
    AutoAcceptEdits,
    /// Never asks.
    FullAccess,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutsideSandboxGrant {
    pub chat_id: String,
    pub cwd: PathBuf,
    pub granted_at_ms: i64,
    pub ends_at_ms: i64,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SandboxNetwork {
    #[default]
    Shared,
    Disabled,
}

/// A filesystem boundary whose mounts come only from the engine's own records.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SandboxPolicy {
    #[serde(default)]
    pub mode: SandboxMode,
    #[serde(default)]
    pub network: SandboxNetwork,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Containment {
    Bubblewrap {
        program: PathBuf,
        readable: Vec<PathBuf>,
        home: Option<PathBuf>,
        #[serde(default)]
        tools: ToolMounts,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen: Option<PathBuf>,
    },
    Uncontained,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolMounts {
    pub folders: Vec<PathBuf>,
    pub hidden: Vec<PathBuf>,
    pub bins: Vec<PathBuf>,
    pub variables: BTreeMap<String, PathBuf>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HarnessOptions {
    /// Arguments frozen by the owner-configured ACP catalog profile.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acp_arguments: Vec<String>,

    /// Opt in to the installed Pi adapter's documented RPC transport.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pi_rpc: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<crate::delivery_policy::Effort>,
    /// Restrict planning or independent review. Native drivers constrain
    /// tool and configuration discovery; ACP requires read-only containment.
    /// Network policy remains part of the sandbox configuration.
    #[serde(default)]
    pub restricted_review: bool,
    #[serde(default)]
    pub mcp_bridge: Option<McpBridgeConfig>,
    #[serde(default)]
    pub sandbox: SandboxPolicy,
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
    #[serde(default)]
    pub codex_sandbox: CodexSandbox,
    #[serde(default)]
    pub claude_permission_mode: ClaudePermissionMode,
    #[serde(default)]
    pub claude_mcp_config: Option<PathBuf>,
    #[serde(default)]
    pub claude_strict_mcp: bool,
    #[serde(default)]
    pub pi_provider: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatCreateRequest {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    pub kind: HarnessKind,
    pub executable: PathBuf,
    pub cwd: PathBuf,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub resources: ResourceRequest,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub environment: ChildEnvironment,
    #[serde(default)]
    pub options: HarnessOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TurnRequest {
    pub id: String,
    pub text: String,
}

/// A command the owner typed into a chat's composer. It runs in the chat's
/// folder under the chat's sandbox and never reaches the agent.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandRequest {
    pub id: String,
    pub command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CommandRecord {
    pub id: String,
    pub chat_id: String,
    pub command: String,
    pub cwd: PathBuf,
    pub sandbox: SandboxMode,
    pub session_id: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SteerState {
    Pending,
    Accepted,
    Rejected,
    NotSent,
    Uncertain,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteerRecord {
    pub id: String,
    pub turn_id: String,
    pub state: SteerState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveSteering {
    pub turn_id: String,
    pub available: bool,
    pub operations: Vec<SteerRecord>,
}

/// A message waiting for a safe turn boundary, separate from a scheduled process.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MessageQueueState {
    Pending,
    Dispatched,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueuedMessage {
    pub id: String,
    pub text: String,
    pub state: MessageQueueState,
    pub revision: i64,
    pub priority: i64,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub blocked_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum QueueAction {
    Edit {
        expected_revision: i64,
        text: String,
    },
    Cancel {
        expected_revision: i64,
    },
    SendNext {
        expected_revision: i64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeoverRequest {
    pub operation_id: String,
}

/// An interactive invocation of the saved provider conversation. Completion
/// means the terminal invocation ended, not that its edits passed verification.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TakeoverRecord {
    pub operation_id: String,
    pub session_id: String,
    pub provider_session_id: String,
    pub state: TurnState,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TurnState {
    Queued,
    Running,
    Cancelling,
    Cancelled,
    Completed,
    Failed,
    Uncertain,
}
impl TurnState {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Cancelled | Self::Completed | Self::Failed)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnRecord {
    pub id: String,
    pub session_id: String,
    pub state: TurnState,
    pub text: String,
    pub provider_session_id: Option<String>,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
    /// Why the turn failed, when the agent or its provider said why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<crate::agents::AgentFailure>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TurnPosition {
    pub updated_at_ms: i64,
    pub chat_id: String,
    pub ordinal: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnAccount {
    #[default]
    StoredBeforeAccounts,
    Account(String),
    NoAccount,
}

impl TurnAccount {
    pub(crate) fn home(&self) -> &str {
        match self {
            Self::Account(account) => account,
            Self::StoredBeforeAccounts | Self::NoAccount => crate::agents::FIRST_ACCOUNT,
        }
    }

    pub(crate) fn is_named(&self) -> bool {
        matches!(self, Self::Account(account) if account != crate::agents::FIRST_ACCOUNT)
    }
}

/// A finished turn that failed for a stated reason, with the program it ran.
#[derive(Debug, Clone)]
pub struct FinishedTurn {
    pub position: TurnPosition,
    pub turn_id: String,
    pub executable: PathBuf,
    pub account: TurnAccount,
    pub failure: Option<crate::agents::AgentFailure>,
}

#[derive(Debug, Clone)]
pub(crate) struct TurnRow {
    pub position: TurnPosition,
    pub record: TurnRecord,
    pub program: PathBuf,
    pub account: TurnAccount,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct UsageCost {
    pub amount: f64,
    pub currency: String,
}

/// The latest context window and cost figures an agent reported, named like
/// the `context_usage` journal event. They are the agent's own numbers, not a
/// quota, an allowance or a bill.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChatUsage {
    pub turn_id: String,
    pub used: u64,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<UsageCost>,
    pub reported_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChatCompaction {
    pub turn_id: String,
    pub compacted_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatActivity {
    pub turn_id: String,
    pub label: String,
    pub reported_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PlanReport {
    pub turn_id: String,
    pub entries: usize,
    pub done: usize,
    pub next: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatRecord {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub title: Option<String>,
    pub kind: HarnessKind,
    pub cwd: PathBuf,
    pub model: Option<String>,
    pub sandbox: SandboxMode,
    pub permissions: super::permission::ChatPermissions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<ChatUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<ChatActivity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction: Option<ChatCompaction>,
    pub turns: Vec<TurnRecord>,
    #[serde(default)]
    pub takeovers: Vec<TakeoverRecord>,
    #[serde(default)]
    pub message_queue: Vec<QueuedMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_steering: Option<LiveSteering>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

/// Public projection of a provider event. Raw protocol records, environment
/// and provider metadata are deliberately not copied here. ACP turns carry
/// bounded thought text and tool content; native turns carry neither.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatEvent {
    pub seq: u64,
    pub turn_id: String,
    pub kind: String,
    pub text: Option<String>,
    pub data: Value,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct LaunchDescriptor {
    pub version: u32,
    #[serde(default)]
    pub interactive: bool,
    pub turn_id: String,
    pub kind: HarnessKind,
    pub executable: PathBuf,
    pub cwd: PathBuf,
    pub text: String,
    pub model: Option<String>,
    pub resume_id: Option<String>,
    pub pi_session_file: PathBuf,
    pub environment: ChildEnvironment,
    #[serde(default)]
    pub delivered: crate::environment::Delivery,
    pub options: HarnessOptions,
    pub containment: Containment,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<crate::attachments::SentFile>,
}

impl LaunchDescriptor {
    pub(super) fn attached_path(&self, file: &crate::attachments::SentFile) -> PathBuf {
        file.path_for_agent(!matches!(self.containment, Containment::Uncontained))
    }

    pub(super) fn text_with_attachments(&self) -> String {
        let listed: String = self
            .attachments
            .iter()
            .filter(|file| file.is_current)
            .map(|file| {
                format!(
                    "\n- {}: {}",
                    serde_json::Value::String(file.name.clone()),
                    self.attached_path(file).display()
                )
            })
            .collect();
        if listed.is_empty() {
            return self.text.clone();
        }
        format!("{}\n\nAttached files, read-only:{listed}", self.text)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct TurnReceipt {
    pub version: u32,
    pub turn_id: String,
    pub state: TurnState,
    pub provider_session_id: Option<String>,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
}
