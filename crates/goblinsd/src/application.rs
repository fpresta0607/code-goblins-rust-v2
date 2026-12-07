//! The application composition root. Runtime implementations, not client
//! declarations, determine which integration capabilities can be routed.

use anyhow::Result;
use goblins_core::{
    bridge::{BridgeScope, BridgeService},
    gates::{GateService, RunGate},
    harness::{ChatCreateRequest, ChatService, HarnessOptions, McpBridgeConfig, SandboxPolicy},
    integrations::{
        BrowserControlProtocol, Capability, DriverSupport, HarnessProtocol, HarnessVendor,
        IntegrationService, McpTransportKind, ResolveRequest, RouteRequest, RouteSelection,
        RuntimeSupport,
    },
    mcp::McpService,
    projects::ProjectService,
    resources::ResourceRequest,
    session::SessionService,
    tasks::{CreateTask, RepairBudget, TaskService},
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::Arc,
    time::Instant,
};
use tokio::sync::Mutex;

pub struct Application {
    pub projects: Arc<ProjectService>,
    pub portfolio: goblins_core::portfolio::Portfolio,
    pub portfolio_queue: goblins_core::portfolio_queue::PortfolioQueue,
    pub questions: goblins_core::questions::QuestionInbox,
    pub mobile: goblins_core::mobile::MobileService,
    pub mobile_origin: std::sync::OnceLock<String>,
    pub catalog: Arc<IntegrationService>,
    pub chats: Arc<ChatService>,
    pub gates: Arc<GateService>,
    pub mcp: Arc<McpService>,
    pub bridge: Arc<BridgeService>,
    pub tasks: Arc<TaskService>,
    pub(crate) tickets: Mutex<BTreeMap<String, TerminalTicket>>,
    executable: PathBuf,
}

pub(crate) struct TerminalTicket {
    pub session_id: String,
    pub expires: Instant,
    pub observe: bool,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateChat {
    pub id: String,
    pub project_id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub selection: RouteSelection,
    #[serde(default)]
    pub execution_target: goblins_core::integrations::ExecutionTarget,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub resources: ResourceRequest,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub required_mcp_server_ids: Vec<String>,
    #[serde(default)]
    pub browser_profile_id: Option<String>,
    #[serde(default)]
    pub sandbox: SandboxPolicy,
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskAgent {
    #[serde(default)]
    pub selection: RouteSelection,
    #[serde(default)]
    pub execution_target: goblins_core::integrations::ExecutionTarget,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub resources: ResourceRequest,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub required_mcp_server_ids: Vec<String>,
    #[serde(default)]
    pub browser_profile_id: Option<String>,
    #[serde(default)]
    pub sandbox: SandboxPolicy,
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskGate {
    pub argv: Vec<String>,
    #[serde(default)]
    pub resources: ResourceRequest,
    #[serde(default)]
    pub priority: i32,
    #[serde(default = "default_environment")]
    pub environment_digest: String,
}
fn default_environment() -> String {
    "local-default-v1".into()
}
fn default_base() -> String {
    "HEAD".into()
}
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskRequest {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub instruction: String,
    #[serde(default = "default_base")]
    pub base: String,
    pub worker: TaskAgent,
    pub reviewer: TaskAgent,
    pub gate: TaskGate,
    #[serde(default)]
    pub repair_budget: RepairBudget,
}
impl TaskAgent {
    fn chat(self, id: String, project_id: String) -> CreateChat {
        CreateChat {
            id,
            project_id,
            title: None,
            selection: self.selection,
            execution_target: self.execution_target,
            model: self.model,
            resources: self.resources,
            priority: self.priority,
            required_mcp_server_ids: self.required_mcp_server_ids,
            browser_profile_id: self.browser_profile_id,
            sandbox: self.sandbox,
            timeout_seconds: self.timeout_seconds,
        }
    }
}

impl Application {
    pub async fn open(
        sessions: Arc<SessionService>,
        executable: PathBuf,
        origin: String,
    ) -> Result<Arc<Self>> {
        let projects =
            ProjectService::open(sessions.store.clone(), sessions.state_dir.clone()).await?;
        let catalog = IntegrationService::open(sessions.store.clone()).await?;
        let mut support = RuntimeSupport::default();
        for vendor in [
            HarnessVendor::ClaudeCode,
            HarnessVendor::Codex,
            HarnessVendor::Pi,
        ] {
            support.harness_drivers.push(DriverSupport {
                vendor,
                protocol: HarnessProtocol::JsonLines,
                capabilities: BTreeSet::from([
                    Capability::Coding,
                    Capability::Review,
                    Capability::StructuredChat,
                    Capability::Streaming,
                    Capability::Resume,
                    Capability::McpTools,
                    Capability::BrowserControl,
                ]),
            });
        }
        support.environment_profiles = true;
        support.secret_files = cfg!(unix);
        support.inherited_secret_variables = true;
        support.mcp_transports = BTreeSet::from([McpTransportKind::Stdio, McpTransportKind::Http]);
        support.browser_controls = BTreeSet::from([BrowserControlProtocol::Mcp]);
        catalog.set_runtime_support(support)?;
        let chats = ChatService::open(sessions.clone(), executable.clone()).await?;
        let gates = GateService::open(sessions.clone(), projects.clone()).await?;
        let mcp =
            McpService::open(sessions.store.clone(), catalog.clone(), projects.clone()).await?;
        let bridge = BridgeService::open(
            sessions.store.clone(),
            projects.clone(),
            mcp.clone(),
            &sessions.state_dir,
            origin,
        )
        .await?;
        let portfolio = goblins_core::portfolio::Portfolio::open(sessions.store.clone()).await?;
        let questions =
            goblins_core::questions::QuestionInbox::open(sessions.store.clone()).await?;
        let mobile = goblins_core::mobile::MobileService::open(sessions.store.clone()).await?;
        let portfolio_queue = goblins_core::portfolio_queue::PortfolioQueue::open(sessions.store.clone()).await?;
        let tasks = TaskService::open(
            sessions,
            chats.clone(),
            gates.clone(),
            projects.clone(),
            bridge.clone(),
        )
        .await?;
        Ok(Arc::new(Self {
            projects,
            portfolio,
            portfolio_queue,
            questions,
            mobile,
            mobile_origin: std::sync::OnceLock::new(),
            catalog,
            chats,
            gates,
            mcp,
            bridge,
            tasks,
            executable,
            tickets: Mutex::new(BTreeMap::new()),
        }))
    }

    /// Freeze an eligible route into a typed native request. The browser never
    /// supplies executable argv, credentials, or a controller bearer token.
    pub async fn resolve_chat(&self, request: CreateChat) -> Result<ChatCreateRequest> {
        let project = self.projects.get(&request.project_id).await?;
        let route = RouteRequest {
            project_dir: project.cwd,
            selection: request.selection,
            execution_target: request.execution_target,
            required_capabilities: BTreeSet::from([Capability::StructuredChat]),
            required_mcp_server_ids: request.required_mcp_server_ids,
            browser_profile_id: request.browser_profile_id,
        };
        let decision = self.catalog.route(&route).await?;
        let resolved = self
            .catalog
            .resolve(&ResolveRequest {
                catalog_revision: decision.catalog_revision,
                session_id: request.id.clone(),
                route,
                resources: request.resources,
                priority: request.priority,
            })
            .await?;
        let descriptor = self
            .bridge
            .prepare(BridgeScope {
                chat_id: request.id.clone(),
                project_id: request.project_id,
                server_ids: resolved.mcp_servers.iter().map(|s| s.id.clone()).collect(),
                browser_ids: resolved.browser.iter().map(|b| b.id.clone()).collect(),
                read_only: false,
            })
            .await?;
        let mut sandbox = request.sandbox;
        sandbox
            .runtime_readonly_paths
            .push(descriptor.parent().unwrap().to_owned());
        let options = HarnessOptions {
            mcp_bridge: Some(McpBridgeConfig {
                command: self.executable.clone(),
                args: vec![
                    "mcp".into(),
                    "--bridge".into(),
                    descriptor.to_string_lossy().into_owned(),
                ],
            }),
            sandbox,
            timeout_seconds: request.timeout_seconds,
            claude_strict_mcp: resolved.harness.vendor == HarnessVendor::ClaudeCode,
            ..HarnessOptions::default()
        };
        Ok(resolved.to_chat_request(request.id, request.title, request.model, options)?)
    }

    pub async fn tick(&self) -> Result<()> {
        self.chats.tick().await?;
        self.gates.tick().await?;
        self.tasks.tick().await?;
        let observed = self.tasks.list().await?.into_iter().map(|task| (task.id, task.state)).collect();
        if let Some(dispatch) = self.portfolio_queue.advance(observed).await? {
            let result = match serde_json::from_value::<TaskRequest>(dispatch.task) {
                Ok(request) => self.create_task(request).await,
                Err(error) => Err(error.into()),
            };
            if let Err(error) = result {
                self.portfolio_queue.dispatch_error(dispatch.plan_id, dispatch.task_id, error.to_string()).await?;
            }
        }
        Ok(())
    }

    pub async fn create_task(
        &self,
        request: TaskRequest,
    ) -> Result<goblins_core::tasks::TaskRecord> {
        let worker = self
            .resolve_chat(request.worker.chat(
                format!("{}-worker-template", request.id),
                request.project_id.clone(),
            ))
            .await?;
        let reviewer = self
            .resolve_chat(request.reviewer.chat(
                format!("{}-reviewer-template", request.id),
                request.project_id.clone(),
            ))
            .await?;
        let gate = RunGate {
            id: "verify".into(),
            argv: request.gate.argv,
            resources: request.gate.resources,
            priority: request.gate.priority,
            environment_digest: request.gate.environment_digest,
        };
        self.tasks
            .create(CreateTask {
                id: request.id,
                project_id: request.project_id,
                title: request.title,
                instruction: request.instruction,
                base: request.base,
                worker,
                reviewer,
                gate,
                repair_budget: request.repair_budget,
            })
            .await
    }
}
