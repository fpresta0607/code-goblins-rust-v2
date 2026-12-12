use crate::{resources::ResourceRequest, session::SessionStartRequest, state::StateError};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, IntegrationError>;

#[derive(Debug, Error)]
pub enum IntegrationError {
    #[error("invalid integration configuration: {0}")]
    Invalid(String),
    #[error("integration record does not exist: {0}")]
    NotFound(String),
    #[error("integration configuration changed; reload before applying this request")]
    Conflict,
    #[error("no eligible harness matches this request; inspect its routing decision")]
    NoEligibleHarness,
    #[error(transparent)]
    State(#[from] StateError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CatalogDocument {
    pub harnesses: Vec<HarnessProfile>,
    pub auth_profiles: Vec<AuthProfile>,
    pub environments: Vec<EnvironmentProfile>,
    pub mcp_servers: Vec<McpServerDefinition>,
    pub browsers: Vec<BrowserProfile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogSnapshot {
    pub schema_version: u32,
    pub revision: u64,
    pub document: CatalogDocument,
    pub runtime: RuntimeSupport,
    /// What the last probe established about each installed registry agent,
    /// by profile ID. Server-owned like `runtime`, never part of the document.
    #[serde(default)]
    pub agents: BTreeMap<String, AgentReadiness>,
}

/// Whether an installed agent's last probe passed, and why not when it did not.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentReadiness {
    pub ready: bool,
    pub reason: String,
    #[serde(default)]
    pub program: Option<PathBuf>,
    #[serde(default)]
    pub offered: Offered,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offered {
    #[serde(default)]
    pub models: Option<Vec<String>>,
    #[serde(default)]
    pub efforts: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort_model: Option<String>,
}

impl Offered {
    pub fn efforts_for(&self, model: &str) -> Option<&[String]> {
        let read_for_model = model.is_empty()
            || self
                .effort_model
                .as_deref()
                .is_some_and(|read| read == model);
        self.efforts.as_deref().filter(|_| read_for_model)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessVendor {
    ClaudeCode,
    Codex,
    Pi,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessProtocol {
    Terminal,
    JsonLines,
    JsonRpc,
    Acp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Terminal,
    Coding,
    Review,
    StructuredChat,
    Streaming,
    Resume,
    McpTools,
    BrowserControl,
    Approvals,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ArgumentTemplate {
    Literal { value: String },
    ProjectDir,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HarnessProfile {
    pub id: String,
    pub label: String,
    pub vendor: HarnessVendor,
    #[serde(default)]
    pub enabled: bool,
    pub executable: PathBuf,
    #[serde(default)]
    pub arguments: Vec<ArgumentTemplate>,
    pub protocol: HarnessProtocol,
    #[serde(default)]
    pub capabilities: BTreeSet<Capability>,
    #[serde(default)]
    pub rank: i32,
    #[serde(default)]
    pub project_roots: Vec<PathBuf>,
    #[serde(default)]
    pub environment_id: Option<String>,
    #[serde(default)]
    pub auth_profile_id: Option<String>,
    #[serde(default)]
    pub mcp_server_ids: Vec<String>,
    #[serde(default)]
    pub browser_profile_id: Option<String>,
}

/// References only. Neither catalog persistence nor routing reads their values.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SecretReference {
    File { path: PathBuf },
    Environment { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthKind {
    ExternalLogin,
    Environment,
    BearerToken,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthReadiness {
    #[default]
    Unchecked,
    DeclaredReady,
    NeedsLogin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthProfile {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub enabled: bool,
    pub kind: AuthKind,
    #[serde(default)]
    pub readiness: AuthReadiness,
    #[serde(default)]
    pub credential: Option<SecretReference>,
    #[serde(default)]
    pub environment_variable: Option<String>,
    #[serde(default)]
    pub login_url: Option<String>,
    #[serde(default)]
    pub project_roots: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentBackend {
    LocalHerdr,
    Ssh,
    Container,
    Sprites,
    Daytona,
    E2b,
    ManagedAgentCloud,
}

/// A constraint on placement. Auto preserves a caller's existing routing rules.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionTarget {
    #[default]
    Auto,
    Local,
    Remote,
    Cloud,
}

impl EnvironmentBackend {
    pub fn target(self) -> ExecutionTarget {
        match self {
            Self::LocalHerdr | Self::Container => ExecutionTarget::Local,
            Self::Ssh => ExecutionTarget::Remote,
            Self::Sprites | Self::Daytona | Self::E2b | Self::ManagedAgentCloud => {
                ExecutionTarget::Cloud
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentMode {
    #[default]
    InheritCore,
    Allowlist,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EnvironmentValue {
    /// Explicit public configuration; sensitive names require a reference.
    Literal {
        value: String,
    },
    Secret {
        reference: SecretReference,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentProfile {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub enabled: bool,
    pub backend: EnvironmentBackend,
    #[serde(default)]
    pub mode: EnvironmentMode,
    #[serde(default)]
    pub inherit: Vec<String>,
    #[serde(default)]
    pub set: BTreeMap<String, EnvironmentValue>,
    #[serde(default)]
    pub unset: Vec<String>,
    #[serde(default)]
    pub project_roots: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpTransportKind {
    Stdio,
    Http,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum McpTransport {
    Stdio {
        executable: PathBuf,
        #[serde(default)]
        arguments: Vec<ArgumentTemplate>,
    },
    Http {
        url: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpServerDefinition {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub enabled: bool,
    pub transport: McpTransport,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_registry_import: bool,
    #[serde(default)]
    pub environment_id: Option<String>,
    #[serde(default)]
    pub auth_profile_id: Option<String>,
    #[serde(default)]
    pub project_roots: Vec<PathBuf>,
    /// Exact tool names; omission or an empty list permits no tool calls.
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    #[serde(default = "approval_required_default")]
    pub approval_required: bool,
}

fn approval_required_default() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserKind {
    ExternalUrl,
    Preview,
    Controlled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserControlProtocol {
    Cdp,
    WebDriver,
    Mcp,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserProfile {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub enabled: bool,
    pub kind: BrowserKind,
    pub url: String,
    #[serde(default)]
    pub control_protocol: Option<BrowserControlProtocol>,
    #[serde(default)]
    pub mcp_server_id: Option<String>,
    #[serde(default)]
    pub auth_profile_id: Option<String>,
    #[serde(default)]
    pub project_roots: Vec<PathBuf>,
}

/// Actual server-registered implementations, never accepted in route requests.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriverSupport {
    pub vendor: HarnessVendor,
    pub protocol: HarnessProtocol,
    pub capabilities: BTreeSet<Capability>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeSupport {
    pub harness_drivers: Vec<DriverSupport>,
    pub environment_profiles: bool,
    pub secret_files: bool,
    pub inherited_secret_variables: bool,
    pub mcp_transports: BTreeSet<McpTransportKind>,
    pub browser_controls: BTreeSet<BrowserControlProtocol>,
}

impl Default for RuntimeSupport {
    fn default() -> Self {
        Self {
            harness_drivers: [
                HarnessVendor::ClaudeCode,
                HarnessVendor::Codex,
                HarnessVendor::Pi,
                HarnessVendor::Custom,
            ]
            .into_iter()
            .map(|vendor| DriverSupport {
                vendor,
                protocol: HarnessProtocol::Terminal,
                capabilities: BTreeSet::from([
                    Capability::Terminal,
                    Capability::Coding,
                    Capability::Review,
                    Capability::Streaming,
                ]),
            })
            .collect(),
            environment_profiles: false,
            secret_files: false,
            inherited_secret_variables: false,
            mcp_transports: BTreeSet::new(),
            browser_controls: BTreeSet::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum RouteSelection {
    #[default]
    Auto,
    Explicit {
        profile_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteRequest {
    pub project_dir: PathBuf,
    #[serde(default)]
    pub selection: RouteSelection,
    #[serde(default)]
    pub execution_target: ExecutionTarget,
    #[serde(default)]
    pub required_capabilities: BTreeSet<Capability>,
    #[serde(default)]
    pub required_mcp_server_ids: Vec<String>,
    #[serde(default)]
    pub browser_profile_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasonSeverity {
    Blocker,
    Warning,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteReasonCode {
    Disabled,
    ExecutableMissing,
    NotRequested,
    AgentNotReady,
    ProjectScope,
    CapabilityMissing,
    DriverUnavailable,
    AuthUnchecked,
    AuthNeedsLogin,
    AuthDeclared,
    CredentialUnavailable,
    EnvironmentUnavailable,
    McpUnavailable,
    BrowserUnavailable,
    DeclaredCapabilities,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteReason {
    pub code: RouteReasonCode,
    pub severity: ReasonSeverity,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteCandidate {
    pub profile_id: String,
    pub label: String,
    pub vendor: HarnessVendor,
    pub protocol: HarnessProtocol,
    pub eligible: bool,
    pub rank: i32,
    pub executable: Option<PathBuf>,
    pub declared_capabilities: BTreeSet<Capability>,
    pub effective_capabilities: BTreeSet<Capability>,
    pub reasons: Vec<RouteReason>,
    #[serde(default)]
    pub offered: Offered,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteDecision {
    pub catalog_revision: u64,
    pub project_dir: PathBuf,
    pub selected_profile_id: Option<String>,
    pub candidates: Vec<RouteCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolveRequest {
    pub catalog_revision: u64,
    pub session_id: String,
    pub route: RouteRequest,
    #[serde(default)]
    pub resources: ResourceRequest,
    #[serde(default)]
    pub priority: i32,
}

/// Canonical base invocation plus explicit driver configuration. Dispatchers
/// must apply the selected driver/environment; this is not an auth-success receipt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedIntegration {
    pub catalog_revision: u64,
    pub session: SessionStartRequest,
    pub harness: HarnessProfile,
    pub environment: Option<EnvironmentProfile>,
    pub auth: Option<AuthProfile>,
    pub mcp_servers: Vec<McpServerDefinition>,
    pub browser: Option<BrowserProfile>,
    pub warnings: Vec<RouteReason>,
}
