//! The application composition root. Runtime implementations, not client
//! declarations, determine which integration capabilities can be routed.

use anyhow::{Context, Result};
use aws_lc_rs::{
    constant_time::verify_slices_are_equal,
    digest::{Digest, SHA256, digest},
    rand::{SecureRandom, SystemRandom},
};
use goblins_core::{
    agents::{AgentConfig, AgentService},
    bridge::{BridgeScope, BridgeService},
    checking::{CheckingTier, TierRequest, tier_at_creation},
    decision_model::{DecisionService, Settling, settle, tier_classes},
    delivery_policy::{
        DispatchChoice, DispatchPolicy, Effort, SkillSummary, TaskClass, adversary_exclusions,
        assess, available_skills, freeze_skills,
    },
    environment::EnvironmentService,
    gates::{GateService, RunGate},
    github_reads::GitHubReads,
    harness::{
        ChatCreateRequest, ChatService, HarnessOptions, McpBridgeConfig, Sandbox, SandboxPolicy,
    },
    integrations::{
        BrowserControlProtocol, Capability, DriverSupport, HarnessProtocol, HarnessVendor,
        IntegrationService, McpTransportKind, ResolveRequest, RouteRequest, RouteSelection,
        RuntimeSupport,
    },
    mcp::McpService,
    projects::ProjectService,
    resources::ResourceRequest,
    secrets::{Host, SecretStore, StoreChoice},
    session::SessionService,
    state::{Clock, SystemClock},
    tasks::{CreateTask, FollowUp, RepairBudget, TaskService, TaskStepKind},
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::Instant,
};
use tokio::sync::Mutex;

const LAUNCH_CODE_LIFETIME_MS: i64 = 60_000;
const OUTSTANDING_LAUNCH_CODES: usize = 8;

pub struct Application {
    pub machine: crate::setup::Machine,
    pub projects: Arc<ProjectService>,
    pub portfolio: goblins_core::portfolio::Portfolio,
    pub portfolio_queue: goblins_core::portfolio_queue::PortfolioQueue,
    pub ceo_wake: goblins_core::ceo_wake::CeoWake,
    pub away: goblins_core::away::Away,
    pub questions: goblins_core::questions::QuestionInbox,
    pub mobile: goblins_core::mobile::MobileService,
    pub phone: crate::phone_listener::PhoneListener,
    pub phone_devices: goblins_core::phone_devices::PhoneDevices,
    pub phone_sessions: crate::phone_sessions::PhoneSessions,
    pub catalog: Arc<IntegrationService>,
    pub agents: Arc<AgentService>,
    pub environment: Arc<EnvironmentService>,
    pub ssh: goblins_core::integrations::ssh::SshConnections,
    pub workers: goblins_core::worker_ledger::WorkerLedger,
    pub chats: Arc<ChatService>,
    pub gates: Arc<GateService>,
    pub mcp: Arc<McpService>,
    pub bridge: Arc<BridgeService>,
    pub orchestration: Arc<goblins_core::orchestration::Orchestration>,
    pub tasks: Arc<TaskService>,
    pub shows: goblins_core::shows::ShowsService,
    pub speech: goblins_core::speech::SpeechService,
    pub key_requests: goblins_core::owner_cards::KeyRequests,
    pub attachments: goblins_core::attachments::AttachmentService,
    pub computer: Arc<goblins_core::computer::ComputerService>,
    pub storage: Arc<goblins_core::storage::Storage>,
    pub housekeeping: goblins_core::housekeeping::Housekeeping,
    pub engine_stop: crate::engine_api::EngineStop,
    pub backups: crate::storage_backup::Backups,
    pub(crate) tickets: Mutex<BTreeMap<String, TerminalTicket>>,
    pub(crate) screen_tickets: crate::frame_socket::Tickets<String>,
    pub(crate) screen_viewers: crate::frame_socket::Viewers<String>,
    pub sites: Arc<goblins_core::sites::SiteService>,
    pub site_tabs: goblins_core::site_tabs::SiteTabs,
    pub(crate) browser_tickets: crate::frame_socket::Tickets<String>,
    pub(crate) browser_viewers: crate::frame_socket::Viewers<String>,
    pub(crate) launch_codes: LaunchCodes,
    executable: PathBuf,
    dispatch_policy_path: PathBuf,
    pub decision_model: Arc<DecisionService>,
    pub update_checks: goblins_core::auto_update::CheckSchedule,
    pub automatic_refusals: goblins_core::updates::AutomaticRefusals,
    pub last_app_update: goblins_core::updates::LastAppUpdate,
    pub stop_when_quiet: goblins_core::engine_stop::StopWhenQuiet,
    pub github: GitHubReads,
}

pub(crate) struct TerminalTicket {
    pub session_id: String,
    pub expires: Instant,
    pub observe: bool,
    pub cols: u16,
    pub rows: u16,
    pub phone: Option<goblins_core::phone_devices::PhoneDevice>,
}

pub(crate) struct LaunchCodes {
    clock: Arc<dyn Clock>,
    outstanding: Mutex<VecDeque<(Digest, i64)>>,
}

impl LaunchCodes {
    pub(crate) fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            outstanding: Mutex::new(VecDeque::new()),
        }
    }

    pub(crate) async fn mint(&self) -> Result<String> {
        let mut random = [0_u8; 32];
        SystemRandom::new()
            .fill(&mut random)
            .map_err(|_| anyhow::anyhow!("the system random source gave no launch code"))?;
        let code = hex::encode(random);
        let now = self.clock.now_ms();
        let mut outstanding = self.outstanding.lock().await;
        outstanding.retain(|(_, expires_at_ms)| now < *expires_at_ms);
        if outstanding.len() == OUTSTANDING_LAUNCH_CODES {
            outstanding.pop_front();
        }
        outstanding.push_back((
            digest(&SHA256, code.as_bytes()),
            now + LAUNCH_CODE_LIFETIME_MS,
        ));
        Ok(code)
    }

    pub(crate) async fn redeem(&self, code: &str) -> bool {
        let presented = digest(&SHA256, code.as_bytes());
        let now = self.clock.now_ms();
        let mut outstanding = self.outstanding.lock().await;
        outstanding.retain(|(_, expires_at_ms)| now < *expires_at_ms);
        let found = outstanding.iter().position(|(kept, _)| {
            verify_slices_are_equal(kept.as_ref(), presented.as_ref()).is_ok()
        });
        found.and_then(|index| outstanding.remove(index)).is_some()
    }

    pub(crate) async fn holds(&self, code_sha256: &[u8]) -> bool {
        let now = self.clock.now_ms();
        let mut outstanding = self.outstanding.lock().await;
        outstanding.retain(|(_, expires_at_ms)| now < *expires_at_ms);
        outstanding
            .iter()
            .any(|(kept, _)| verify_slices_are_equal(kept.as_ref(), code_sha256).is_ok())
    }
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
    pub effort: Option<Effort>,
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
    pub effort: Option<Effort>,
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
    pub stage: Option<goblins_core::playbooks::StageIntent>,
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
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub touches: Vec<String>,
    #[serde(default)]
    pub class: Option<TaskClass>,
    #[serde(default)]
    pub tier_floor: Option<CheckingTier>,
    #[serde(default)]
    pub parent: Option<String>,
}
impl TaskRequest {
    pub(crate) fn missing_stage_skills(
        &self,
        policy: Option<&DispatchPolicy>,
    ) -> Result<Vec<String>> {
        let Some(stage) = &self.stage else {
            return Ok(Vec::new());
        };
        stage.validate(&self.skills).map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            Some(stage.requested_lane) == self.class,
            "stage lane must match its task class"
        );
        let available = available_skills(policy, &self.project_id);
        let mut missing = Vec::new();
        for name in &self.skills {
            if !available
                .iter()
                .any(|skill| skill.name == *name && skill.stages.contains(&stage.role))
            {
                missing.push(format!("{} / {} ({:?})", self.project_id, name, stage.role));
            }
        }
        Ok(missing)
    }
}

impl TaskAgent {
    fn automatic(&self) -> bool {
        matches!(&self.selection, RouteSelection::Auto)
            && self.model.is_none()
            && self.effort.is_none()
    }
    fn chat(self, id: String, project_id: String) -> CreateChat {
        CreateChat {
            id,
            project_id,
            title: None,
            selection: self.selection,
            execution_target: self.execution_target,
            model: self.model,
            effort: self.effort,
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
        let git = crate::setup::version_of(std::path::Path::new("git")).await;
        goblins_core::gates::train_git_version(git.as_deref())?;
        let secrets = StoreChoice::Recorded {
            fallback: sessions.state_dir.join("secrets"),
            record: sessions.state_dir.join("secret-store.json"),
            host: Host::running().context("read which kernel the engine runs on")?,
        };
        Self::open_with_agents(
            sessions,
            executable,
            origin,
            AgentConfig::default(),
            secrets,
        )
        .await
    }

    /// The same composition with a chosen agent source, so a test can supply
    /// a local registry and package fixture in place of the network.
    pub async fn open_with_agents(
        sessions: Arc<SessionService>,
        executable: PathBuf,
        origin: String,
        agent_config: AgentConfig,
        secrets: StoreChoice,
    ) -> Result<Arc<Self>> {
        let machine = crate::setup::Machine::running()
            .context("read which system the engine prepares programs on")?;
        Self::open_with_machine(sessions, executable, origin, agent_config, secrets, machine).await
    }

    pub async fn open_with_machine(
        sessions: Arc<SessionService>,
        executable: PathBuf,
        origin: String,
        agent_config: AgentConfig,
        secrets: StoreChoice,
        machine: crate::setup::Machine,
    ) -> Result<Arc<Self>> {
        let chromium = goblins_core::browser::Chromium::new(&sessions.state_dir);
        Self::open_with_chromium(
            sessions,
            executable,
            origin,
            agent_config,
            secrets,
            machine,
            chromium,
        )
        .await
    }

    #[cfg(feature = "test-support")]
    pub async fn open_with_browser(
        sessions: Arc<SessionService>,
        executable: PathBuf,
        origin: String,
        agent_config: AgentConfig,
        secrets: StoreChoice,
        machine: crate::setup::Machine,
        chromium: goblins_core::browser::Chromium,
    ) -> Result<Arc<Self>> {
        Self::open_with_chromium(
            sessions,
            executable,
            origin,
            agent_config,
            secrets,
            machine,
            chromium,
        )
        .await
    }

    async fn open_with_chromium(
        sessions: Arc<SessionService>,
        executable: PathBuf,
        origin: String,
        agent_config: AgentConfig,
        secrets: StoreChoice,
        machine: crate::setup::Machine,
        chromium: goblins_core::browser::Chromium,
    ) -> Result<Arc<Self>> {
        let projects =
            ProjectService::open(sessions.store.clone(), sessions.state_dir.clone()).await?;
        let catalog = IntegrationService::open(sessions.store.clone()).await?;
        let secret_store = Arc::new(SecretStore::new(secrets));
        let ssh = goblins_core::integrations::ssh::SshConnections::open(
            projects.clone(),
            sessions.clone(),
        )
        .await?;
        let workers =
            goblins_core::worker_ledger::WorkerLedger::open(sessions.store.clone()).await?;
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
        for vendor in [
            HarnessVendor::ClaudeCode,
            HarnessVendor::Codex,
            HarnessVendor::Pi,
            HarnessVendor::Custom,
        ] {
            support.harness_drivers.push(DriverSupport {
                vendor,
                protocol: HarnessProtocol::Acp,
                capabilities: BTreeSet::from([
                    // TaskService enforces read-only plan/review and scoped
                    // worktree writes for ACP stages. Routing still requires
                    // explicit selection of an enabled local adapter profile.
                    Capability::Coding,
                    Capability::Review,
                    Capability::StructuredChat,
                    Capability::Streaming,
                    Capability::Resume,
                    Capability::McpTools,
                ]),
            });
        }

        support.harness_drivers.push(DriverSupport {
            vendor: HarnessVendor::Pi,
            protocol: HarnessProtocol::JsonRpc,
            capabilities: BTreeSet::from([
                Capability::StructuredChat,
                Capability::Streaming,
                Capability::Resume,
                Capability::McpTools,
                Capability::BrowserControl,
            ]),
        });
        support.environment_profiles = true;
        support.secret_files = cfg!(unix);
        support.inherited_secret_variables = true;
        support.mcp_transports = BTreeSet::from([McpTransportKind::Stdio, McpTransportKind::Http]);
        support.browser_controls = BTreeSet::from([BrowserControlProtocol::Mcp]);
        catalog.set_runtime_support(support)?;
        let owner_home = std::env::var_os("HOME")
            .context("HOME is not set, so the engine cannot find your tool stores")?;
        let sandbox = Sandbox::start(std::path::Path::new("bwrap"), owner_home.into()).await;
        let chats =
            ChatService::open(sessions.clone(), executable.clone(), sandbox.clone()).await?;
        let environment = EnvironmentService::open(
            sessions.store.clone(),
            secret_store.clone(),
            projects.clone(),
            &sessions.state_dir,
        )
        .await?;
        chats.attach_environment(environment.clone())?;
        let agents = AgentService::open(
            sessions.clone(),
            chats.clone(),
            catalog.clone(),
            environment.clone(),
            agent_config,
        )
        .await?;
        let gates = GateService::open(sessions.clone(), projects.clone(), chats.clone()).await?;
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
        let screens = goblins_core::screens::ScreenService::new(
            sessions.store.clone(),
            &sessions.state_dir,
            sandbox,
            vec![executable.to_string_lossy().into_owned(), "screen".into()],
            goblins_core::screens::DisplayName::hold(goblins_core::screens::GOBLIN_DISPLAY),
        )?;
        let computer = goblins_core::computer::ComputerService::open(
            sessions.store.clone(),
            projects.clone(),
            screens,
        )
        .await?;
        bridge.attach_computer(computer.clone())?;
        let portfolio = goblins_core::portfolio::Portfolio::open(sessions.store.clone()).await?;
        let questions =
            goblins_core::questions::QuestionInbox::open(sessions.store.clone()).await?;
        let mobile = goblins_core::mobile::MobileService::open(sessions.store.clone()).await?;
        let portfolio_queue =
            goblins_core::portfolio_queue::PortfolioQueue::open(sessions.store.clone()).await?;
        let dispatch_policy_path = sessions.state_dir.join("dispatch-policy.json");
        let decision_model =
            Arc::new(DecisionService::open(sessions.store.clone(), secret_store).await?);
        bridge.attach_decision_model(decision_model.clone())?;
        let tasks = TaskService::open(
            sessions.clone(),
            chats.clone(),
            gates.clone(),
            projects.clone(),
            bridge.clone(),
        )
        .await?;
        let orchestration = Arc::new(
            goblins_core::orchestration::Orchestration::open(sessions.store.clone()).await?,
        );
        bridge.attach_orchestration(orchestration.clone())?;
        let ceo_wake = goblins_core::ceo_wake::CeoWake::open(sessions.store.clone()).await?;
        let disk_floor_bytes = sessions.resources().await?.policy.disk_floor_bytes;
        let housekeeping = goblins_core::housekeeping::Housekeeping::new(
            sessions.store.clone(),
            &sessions.state_dir.canonicalize()?,
            projects.clone(),
            tasks.clone(),
            disk_floor_bytes,
        );
        let away = goblins_core::away::Away::open(sessions.store.clone()).await?;
        let speech =
            goblins_core::speech::SpeechService::open(sessions.store.clone(), &sessions.state_dir)
                .await?;
        let shows =
            goblins_core::shows::ShowsService::new(sessions.store.clone(), projects.clone());
        let key_requests = goblins_core::owner_cards::KeyRequests::new(
            sessions.store.clone(),
            projects.clone(),
            &sessions.state_dir,
        );
        let attachments = goblins_core::attachments::AttachmentService::open(
            sessions.store.clone(),
            &sessions.state_dir,
        )
        .await?;
        let storage = Arc::new(
            goblins_core::storage::Storage::open(
                sessions.store.clone(),
                &sessions.state_dir,
                disk_floor_bytes,
            )
            .await?,
        );
        let sites = goblins_core::sites::SiteService::new(
            sessions.store.clone(),
            sessions.clone(),
            projects.clone(),
            chromium,
        );
        let engine_stop = crate::engine_api::EngineStop::new(&sessions.store);
        Ok(Arc::new(Self {
            github: GitHubReads::new(sessions.store.clone(), projects.clone()),
            site_tabs: goblins_core::site_tabs::SiteTabs::new(sites.clone()),
            sites,
            machine,
            projects,
            portfolio,
            portfolio_queue,
            ceo_wake,
            away,
            questions,
            mobile,
            phone: crate::phone_listener::PhoneListener::new(sessions.store.clone()),
            phone_devices: goblins_core::phone_devices::PhoneDevices::new(sessions.store.clone()),
            phone_sessions: crate::phone_sessions::PhoneSessions::new(
                Arc::new(SystemClock),
                engine_stop.clone(),
            ),
            catalog,
            agents,
            environment,
            ssh,
            workers,
            chats,
            gates,
            mcp,
            bridge,
            orchestration,
            tasks,
            shows,
            speech,
            key_requests,
            attachments,
            computer,
            storage,
            housekeeping,
            engine_stop,
            backups: Default::default(),
            executable,
            dispatch_policy_path,
            decision_model,
            tickets: Mutex::new(BTreeMap::new()),
            update_checks: goblins_core::auto_update::CheckSchedule::default(),
            automatic_refusals: goblins_core::updates::AutomaticRefusals::default(),
            last_app_update: goblins_core::updates::LastAppUpdate::default(),
            stop_when_quiet: goblins_core::engine_stop::StopWhenQuiet::default(),
            screen_tickets: crate::frame_socket::Tickets::default(),
            screen_viewers: crate::frame_socket::Viewers::new(
                crate::frame_socket::VIEWERS_PER_TARGET,
                crate::frame_socket::VIEWERS,
            ),
            browser_tickets: crate::frame_socket::Tickets::default(),
            browser_viewers: crate::frame_socket::Viewers::new(
                crate::frame_socket::VIEWERS_PER_TARGET,
                crate::frame_socket::VIEWERS,
            ),
            launch_codes: LaunchCodes::new(Arc::new(SystemClock)),
        }))
    }

    pub async fn revoke_phone(
        &self,
        id: String,
    ) -> Result<Option<goblins_core::phone_devices::PhoneDevice>> {
        let revoked = self.phone_devices.revoke(id.clone()).await?;
        self.phone_sessions.end(&id);
        self.tickets
            .lock()
            .await
            .retain(|_, ticket| ticket.phone.as_ref().is_none_or(|phone| phone.id != id));
        Ok(revoked)
    }

    /// Freeze an eligible route into a typed native request. The browser never
    /// supplies executable argv, credentials, or a controller bearer token.
    pub async fn resolve_chat(&self, request: CreateChat) -> Result<ChatCreateRequest> {
        self.resolve_chat_for(request, None, None).await
    }

    async fn route_request(
        &self,
        request: &CreateChat,
        capability: Option<Capability>,
    ) -> Result<RouteRequest> {
        let project = self.projects.get(&request.project_id).await?;
        let mut required_capabilities = BTreeSet::from([Capability::StructuredChat]);
        required_capabilities.extend(capability);
        Ok(RouteRequest {
            project_dir: project.cwd,
            selection: request.selection.clone(),
            execution_target: request.execution_target,
            required_capabilities,
            required_mcp_server_ids: request.required_mcp_server_ids.clone(),
            browser_profile_id: request.browser_profile_id.clone(),
        })
    }

    async fn resolve_chat_for(
        &self,
        request: CreateChat,
        capability: Option<Capability>,
        expected_revision: Option<u64>,
    ) -> Result<ChatCreateRequest> {
        let route = self.route_request(&request, capability).await?;
        let decision = self.catalog.route(&route).await?;
        anyhow::ensure!(
            expected_revision.is_none_or(|revision| revision == decision.catalog_revision),
            "integration catalog changed during task routing; retry admission"
        );
        anyhow::ensure!(
            request.effort.is_none() || request.model.is_some(),
            "explicit effort requires an explicit model"
        );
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
        anyhow::ensure!(
            request.effort.is_none()
                || resolved.harness.protocol == HarnessProtocol::Acp
                || matches!(
                    resolved.harness.vendor,
                    HarnessVendor::Codex | HarnessVendor::ClaudeCode
                ),
            "effort is unavailable on this harness profile"
        );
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
        let options = HarnessOptions {
            effort: request.effort,
            mcp_bridge: Some(McpBridgeConfig {
                command: self.executable.clone(),
                args: vec![
                    "mcp".into(),
                    "--bridge".into(),
                    descriptor.to_string_lossy().into_owned(),
                ],
            }),
            sandbox: request.sandbox,
            timeout_seconds: request.timeout_seconds,
            claude_strict_mcp: resolved.harness.protocol == HarnessProtocol::JsonLines
                && resolved.harness.vendor == HarnessVendor::ClaudeCode,
            ..HarnessOptions::default()
        };
        Ok(resolved.to_chat_request(request.id, request.title, request.model, options)?)
    }

    pub async fn tick(&self) -> Result<()> {
        self.start_index_upkeep();
        let steps = [
            ("held permissions", self.hold_permissions().await),
            (
                "chats",
                self.chats.tick().await.map_err(anyhow::Error::from),
            ),
            ("gates", self.gates.tick().await),
            (
                "owner keys",
                self.key_requests
                    .cards(&self.environment)
                    .await
                    .map(drop)
                    .map_err(anyhow::Error::from),
            ),
            ("tasks", self.tasks.tick().await),
            ("landing", self.tasks.tick_landing().await),
            ("portfolio", self.dispatch_portfolio().await),
            ("away", self.away.tick().await.map_err(anyhow::Error::from)),
            ("decision model", self.decision_model.housekeep().await),
            (
                "attachments",
                self.attachments.sweep(goblins_core::state::now_ms()).await,
            ),
            ("computer", self.computer.tick().await),
            (
                "ceo wake",
                match self.portfolio.ceo().await {
                    Ok(ceo) => self.ceo_wake.tick(&self.chats, ceo.as_ref()).await,
                    Err(error) => Err(error.into()),
                },
            ),
            (
                "storage",
                self.storage
                    .tick(goblins_core::state::now_ms())
                    .await
                    .map_err(anyhow::Error::from),
            ),
            (
                "housekeeping",
                self.housekeeping
                    .tick(goblins_core::state::now_ms())
                    .await
                    .map_err(anyhow::Error::from),
            ),
        ];
        let failures = steps
            .into_iter()
            .filter_map(|(step, result)| result.err().map(|error| format!("{step}: {error:#}")))
            .collect::<Vec<_>>();
        anyhow::ensure!(failures.is_empty(), "{}", failures.join("; "));
        Ok(())
    }

    fn start_index_upkeep(&self) {
        let projects = self.projects.clone();
        self.engine_stop.tasks.spawn(async move {
            if let Err(error) = projects.run_index_upkeep().await {
                eprintln!("index upkeep: {error:#}");
            }
        });
    }

    async fn hold_permissions(&self) -> Result<()> {
        let held = self.chats.hold_permissions().await?;
        self.away.note_held_permissions(held).await?;
        Ok(())
    }

    async fn dispatch_portfolio(&self) -> Result<()> {
        if let Some(mut dispatch) = self.portfolio_queue.advance(self.tasks.observer()?).await? {
            let started = self
                .tasks
                .start_from_predecessors(&self.portfolio_queue, &mut dispatch)
                .await;
            let result = match (started, dispatch.follows) {
                (Ok(false), _) => Ok(()),
                (Err(error), _) => Err(error),
                (Ok(true), follows) => match follows {
                    Some(held) => match (
                        dispatch.task["project_id"].as_str(),
                        dispatch.task["instruction"].as_str(),
                    ) {
                        (Some(project_id), Some(instruction)) => {
                            self.tasks
                                .follow_up(
                                    &held,
                                    FollowUp {
                                        id: dispatch.task_id.clone(),
                                        project_id: project_id.into(),
                                        instruction: instruction.into(),
                                    },
                                )
                                .await
                        }
                        _ => Err(anyhow::anyhow!(
                            "follow-up node has no project or instruction"
                        )),
                    },
                    None => match serde_json::from_value::<TaskRequest>(dispatch.task) {
                        Ok(request) => {
                            self.create_task_with_predecessors(
                                request,
                                dispatch
                                    .after
                                    .into_iter()
                                    .map(|stage| stage.task_id)
                                    .collect(),
                            )
                            .await
                        }
                        Err(error) => Err(error.into()),
                    },
                }
                .map(|_| ()),
            };
            if let Err(error) = result {
                self.portfolio_queue
                    .dispatch_error(dispatch.plan_id, dispatch.task_id, error.to_string())
                    .await?;
            }
        }
        Ok(())
    }

    /// Auto routing is optional and owner-managed. Resolve all stages before
    /// worktree creation, retaining the chosen policy evidence with the task.
    async fn resolve_task_agent(
        &self,
        mut chat: CreateChat,
        capability: Capability,
        policy: Option<(&DispatchPolicy, &[String], &[DispatchChoice])>,
    ) -> Result<(ChatCreateRequest, Option<DispatchChoice>)> {
        if let Some((policy, order, exclude)) = policy {
            let route = self.route_request(&chat, Some(capability)).await?;
            let approved_profiles = policy.approved_profiles(order)?;
            let decision = self
                .catalog
                .route_for_policy(&route, &approved_profiles)
                .await?;
            let choice = policy.choose(
                order,
                &decision.candidates,
                goblins_core::state::now_ms(),
                exclude,
            )?;
            chat.selection = RouteSelection::Explicit {
                profile_id: choice.profile_id.clone(),
            };
            chat.model = Some(choice.model.clone());
            chat.effort = choice.effort;
            let request = self
                .resolve_chat_for(chat, Some(capability), Some(decision.catalog_revision))
                .await?;
            Ok((request, Some(choice)))
        } else {
            Ok((
                self.resolve_chat_for(chat, Some(capability), None).await?,
                None,
            ))
        }
    }

    pub async fn import_v1_routing(
        &self,
        routing: &serde_json::Value,
        is_dry_run: bool,
        is_unbounded_model_allowed: bool,
    ) -> Result<goblins_core::v1_import::ImportReport> {
        let registered: BTreeSet<String> = self
            .projects
            .list()
            .await?
            .into_iter()
            .map(|project| project.id)
            .collect();
        let converted = goblins_core::v1_import::convert(
            routing,
            goblins_core::v1_import::harnesses(),
            self.decision_model.catalog(),
            &registered,
        )?;
        goblins_core::v1_import::apply(
            &self.dispatch_policy_path,
            &self.decision_model,
            &converted,
            is_dry_run,
            is_unbounded_model_allowed,
        )
        .await
    }

    pub fn dispatch_policy(&self) -> Result<Option<DispatchPolicy>> {
        DispatchPolicy::load(&self.dispatch_policy_path)
    }

    pub fn account_quota_status(
        &self,
    ) -> Result<Vec<goblins_core::delivery_policy::AccountQuotaStatus>> {
        Ok(DispatchPolicy::load(&self.dispatch_policy_path)?
            .map(|policy| policy.quota_status(goblins_core::state::now_ms()))
            .unwrap_or_default())
    }

    pub async fn task_skills(&self, project_id: &str) -> Result<Vec<SkillSummary>> {
        self.projects.get(project_id).await?;
        let policy = DispatchPolicy::load(&self.dispatch_policy_path)?;
        Ok(available_skills(policy.as_ref(), project_id))
    }

    pub async fn create_task(
        &self,
        request: TaskRequest,
    ) -> Result<goblins_core::tasks::TaskRecord> {
        self.create_task_with_predecessors(request, Vec::new())
            .await
    }

    async fn create_task_with_predecessors(
        &self,
        request: TaskRequest,
        predecessors: Vec<String>,
    ) -> Result<goblins_core::tasks::TaskRecord> {
        let policy = DispatchPolicy::load(&self.dispatch_policy_path)?;
        let missing = request.missing_stage_skills(policy.as_ref())?;
        anyhow::ensure!(
            missing.is_empty(),
            "approve these project skills before dispatch: {}",
            missing.join(", ")
        );
        let skills = freeze_skills(policy.as_ref(), &request.project_id, &request.skills)?;
        let auto_worker = request.worker.automatic();
        // Resolve the registered project before allowing any optional model call.
        self.projects.get(&request.project_id).await?;
        anyhow::ensure!(
            !request.title.trim().is_empty()
                && request.title.len() <= 128
                && !request.instruction.trim().is_empty()
                && request.instruction.len() <= 64 * 1024
                && !request.gate.argv.is_empty(),
            "task requires a bounded title, instruction, and verification command"
        );
        let rules = assess(&request.instruction);
        let asked = self
            .decision_model
            .ask_kind(&request.id, &request.project_id, &request.instruction)
            .await?;
        let risk_paths = policy
            .as_ref()
            .map(|policy| policy.risk_paths.clone())
            .unwrap_or_default();
        let creation_classes: Vec<TaskClass> =
            request.class.into_iter().chain(asked.class).collect();
        let parent_tier = self
            .tasks
            .lineage_tier(
                &request.project_id,
                request.parent.as_deref(),
                &predecessors,
            )
            .await?
            .map(|(_, tier)| tier);
        let settled = settle(Settling {
            rules,
            declared: request.class,
            answered: asked.class,
            lane_may_go_down: self.decision_model.settings().await?.lane_may_go_down,
            tier: tier_at_creation(
                rules.class,
                &creation_classes,
                &request.touches,
                request.tier_floor.max(parent_tier),
                &risk_paths,
            )
            .tier,
            policy: policy.as_ref(),
        });
        self.decision_model
            .record_route(
                asked.call_id,
                rules.class,
                settled.assessment.class,
                settled.effect,
            )
            .await?;
        let lead_order = policy
            .as_ref()
            .map(|p| p.lead_order(settled.assessment))
            .unwrap_or_default();
        let auto_reviewer = request.reviewer.automatic();
        let worker_policy = policy
            .as_ref()
            .filter(|_| auto_worker)
            .map(|p| (p, lead_order.as_slice(), &[][..]));
        let (worker, lead) = self
            .resolve_task_agent(
                request.worker.clone().chat(
                    format!("{}-worker-template", request.id),
                    request.project_id.clone(),
                ),
                Capability::Coding,
                worker_policy,
            )
            .await?;
        let mut routing = BTreeMap::new();
        let mut implementer = None;
        let mut repairer = None;
        if let (Some(policy), Some(lead)) = (policy.as_ref(), lead.as_ref()) {
            routing.insert("plan".into(), lead.clone());
            for (stage, name, target) in [
                (TaskStepKind::Implement, "implement", &mut implementer),
                (TaskStepKind::Repair, "repair", &mut repairer),
            ] {
                let order = policy.role_order(lead, stage);
                let (agent, choice) = self
                    .resolve_task_agent(
                        request.worker.clone().chat(
                            format!("{}-{name}-template", request.id),
                            request.project_id.clone(),
                        ),
                        Capability::Coding,
                        Some((policy, &order, &[])),
                    )
                    .await?;
                *target = Some(agent);
                if let Some(choice) = choice {
                    routing.insert(name.into(), choice);
                }
            }
        }
        // Independent review excludes the lead and every writer chosen by the
        // policy. Explicit user choices retain the prior separate read-only
        // review semantics and are not silently overridden.
        let mut review_order = policy
            .as_ref()
            .map(|p| {
                if let Some(lead) = lead.as_ref() {
                    p.role_order(lead, TaskStepKind::Review)
                } else {
                    let mut order = vec![p.review_lane.clone()];
                    order.extend(
                        p.fallbacks
                            .get(&p.review_lane)
                            .into_iter()
                            .flatten()
                            .cloned(),
                    );
                    order
                }
            })
            .unwrap_or_default();
        let build_models = if request
            .stage
            .as_ref()
            .is_some_and(|stage| stage.role == TaskStepKind::Review)
        {
            self.tasks.build_models(&predecessors).await?
        } else {
            BTreeSet::new()
        };
        let wanted_review = review_order.first().cloned();
        if !build_models.is_empty()
            && auto_reviewer
            && let Some(policy) = &policy
        {
            policy.exclude_build_models(&mut review_order, &build_models)?;
        }
        let adversary_template = request.reviewer.clone();
        let exclude = routing.values().cloned().collect::<Vec<_>>();
        let reviewer_policy = policy
            .as_ref()
            .filter(|_| auto_reviewer)
            .map(|p| (p, review_order.as_slice(), exclude.as_slice()));
        let (reviewer, review_choice) = self
            .resolve_task_agent(
                request.reviewer.chat(
                    format!("{}-reviewer-template", request.id),
                    request.project_id.clone(),
                ),
                Capability::Review,
                reviewer_policy,
            )
            .await?;
        if !build_models.is_empty() {
            let model = reviewer
                .model
                .as_deref()
                .filter(|model| goblins_core::delivery_policy::is_known_model(model))
                .context("independent critique requires a known reviewer model")?;
            anyhow::ensure!(
                !build_models.contains(&model.to_ascii_lowercase()),
                "critique requires a different model from every writer of the build"
            );
        }
        if let Some(mut choice) = review_choice {
            if let Some(wanted) = wanted_review
                && choice.wanted != wanted
            {
                choice.wanted = wanted;
                choice.notes.push("Skipped the requested lane to keep critique independent of build and repair models.".into());
            }
            routing.insert("review".into(), choice);
        }
        let mut adversary = None;
        let mut adversary_unresolved = None;
        if let Some(policy) = policy.as_ref().filter(|_| auto_reviewer) {
            let order = policy.adversary_order();
            let checked = adversary_exclusions(&routing);
            match self
                .resolve_task_agent(
                    adversary_template.chat(
                        format!("{}-adversary-template", request.id),
                        request.project_id.clone(),
                    ),
                    Capability::Review,
                    Some((policy, &order, &checked)),
                )
                .await
            {
                Ok((agent, choice)) => {
                    adversary = Some(agent);
                    if let Some(choice) = choice {
                        for stage in ["security_review", "adversarial_test"] {
                            routing.insert(stage.into(), choice.clone());
                        }
                    }
                }
                Err(error) => adversary_unresolved = Some(format!("{error:#}")),
            }
        }
        let gate = RunGate {
            id: "verify".into(),
            argv: request.gate.argv,
            resources: request.gate.resources,
            priority: request.gate.priority,
            environment_digest: request.gate.environment_digest,
        };
        let tiering = TierRequest {
            classes: tier_classes(request.class, settled.assessment.class, asked.class),
            touches: request.touches,
            floor: request.tier_floor,
            risk_paths,
            parent: request.parent,
        };
        self.tasks
            .create_with_predecessors(
                CreateTask {
                    stage: request.stage,
                    id: request.id,
                    project_id: request.project_id,
                    title: request.title,
                    instruction: request.instruction,
                    base: request.base,
                    worker,
                    reviewer,
                    implementer,
                    repairer,
                    adversary,
                    adversary_unresolved,
                    skills,
                    routing,
                    gate,
                    repair_budget: request.repair_budget,
                    tiering,
                },
                predecessors,
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};

    struct TestClock(AtomicI64);
    impl Clock for TestClock {
        fn now_ms(&self) -> i64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    const MINTED_AT_MS: i64 = 1_000;

    fn launch_codes() -> (Arc<TestClock>, LaunchCodes) {
        let clock = Arc::new(TestClock(AtomicI64::new(MINTED_AT_MS)));
        (clock.clone(), LaunchCodes::new(clock))
    }

    async fn mint(codes: &LaunchCodes) -> String {
        codes.mint().await.unwrap()
    }

    #[tokio::test]
    async fn a_launch_code_is_thirty_two_random_bytes_in_lowercase_hex() {
        let (_, codes) = launch_codes();

        let mut minted = BTreeSet::new();
        for _ in 0..OUTSTANDING_LAUNCH_CODES {
            minted.insert(mint(&codes).await);
        }

        assert_eq!(minted.len(), OUTSTANDING_LAUNCH_CODES);
        for code in &minted {
            assert_eq!(code.len(), 64, "{code}");
            assert!(
                code.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
                "{code}"
            );
        }
    }

    #[tokio::test]
    async fn a_launch_code_expires_sixty_seconds_after_it_is_minted() {
        let (clock, codes) = launch_codes();
        let early = mint(&codes).await;
        let late = mint(&codes).await;

        clock.0.store(MINTED_AT_MS + 59_999, Ordering::SeqCst);
        let just_before = codes.redeem(&early).await;
        clock.0.store(MINTED_AT_MS + 60_000, Ordering::SeqCst);
        let at_expiry = codes.redeem(&late).await;

        assert!(just_before);
        assert!(!at_expiry);
    }

    #[tokio::test]
    async fn only_a_live_unspent_code_is_held() {
        let (clock, codes) = launch_codes();
        let live = mint(&codes).await;
        let spent = mint(&codes).await;
        assert!(codes.redeem(&spent).await);
        let held = |code: &str| digest(&SHA256, code.as_bytes()).as_ref().to_vec();

        let is_live_held = codes.holds(&held(&live)).await;
        let is_spent_held = codes.holds(&held(&spent)).await;
        let is_unknown_held = codes.holds(&held("never minted")).await;
        clock.0.store(MINTED_AT_MS + 60_000, Ordering::SeqCst);
        let is_expired_held = codes.holds(&held(&live)).await;

        assert!(is_live_held);
        assert!(!is_spent_held && !is_unknown_held && !is_expired_held);
    }

    #[tokio::test]
    async fn an_expired_code_is_purged_by_the_next_mint_or_redemption() {
        for is_minting in [true, false] {
            let (clock, codes) = launch_codes();
            let expired = mint(&codes).await;
            clock.0.store(MINTED_AT_MS + 70_000, Ordering::SeqCst);
            if is_minting {
                mint(&codes).await;
            } else {
                codes.redeem(&"0123456789abcdef".repeat(4)).await;
            }

            clock.0.store(MINTED_AT_MS + 30_000, Ordering::SeqCst);
            let redeemed = codes.redeem(&expired).await;

            assert!(!redeemed, "minting: {is_minting}");
        }
    }

    #[tokio::test]
    async fn the_ninth_outstanding_launch_code_drops_the_first() {
        let (_, codes) = launch_codes();
        let mut minted = Vec::new();
        for _ in 0..9 {
            minted.push(mint(&codes).await);
        }

        let mut redeemed = Vec::new();
        for code in &minted {
            redeemed.push(codes.redeem(code).await);
        }

        assert_eq!(
            redeemed,
            [false, true, true, true, true, true, true, true, true]
        );
    }

    #[tokio::test]
    async fn wrong_used_and_expired_launch_codes_are_refused_alike() {
        let (clock, codes) = launch_codes();
        let used = mint(&codes).await;
        assert!(codes.redeem(&used).await);
        let expired = mint(&codes).await;
        clock.0.store(MINTED_AT_MS + 60_000, Ordering::SeqCst);
        let wrong = "0123456789abcdef".repeat(4);

        let refusals = [
            codes.redeem(&wrong).await,
            codes.redeem(&used).await,
            codes.redeem(&expired).await,
        ];

        assert_eq!(refusals, [false; 3]);
    }
}
