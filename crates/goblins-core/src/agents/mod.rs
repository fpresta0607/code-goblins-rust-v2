//! Agents installed from the ACP registry.
//!
//! Each version of an agent lives in its own folder under the private state
//! directory, `agents/<id>/<version>/`, and the catalog profile names the
//! absolute program inside it. An install record is written before anything
//! is fetched and says `installed` only once the files are in place; nothing
//! runs an agent's files before that. An interrupted or failed install stays
//! visible as failed and is repeated only when the owner asks again.
//!
//! An installed agent is probed before it gets work: `initialize`, then a
//! session setup with no prompt. What it reported is kept per version, and
//! `ready` is only ever the finding of a probe that passed.

mod accounts;
mod actions;
mod archive;
mod cards;
mod defaults;
mod elicitation;
mod failure;
mod install;
mod keys;
mod life;
mod login;
mod observe;
mod overview;
mod probe;
mod program_versions;
mod programs;
mod sign_in;
mod spend;
mod update;
pub(crate) use accounts::{AccountChoice, account_for_new_session};
pub use accounts::{AccountState, AccountView, AgentAccount, Billing, FIRST_ACCOUNT};
pub use actions::{ActionsReading, ActionsUsage, RepositoryMinutes, actions_by_repository};
pub(crate) use archive::{Packing, unpack as unpack_archive};
pub use cards::{ACCOUNT, SignInCard, SignInCause};
pub use defaults::AgentDefaults;
pub(crate) use defaults::{defaults_for_new_session, launch_effort_in, offered_model_in};
pub use elicitation::{ElicitationAnswer, ElicitationAsk, ElicitationCard};
pub use failure::{AgentFailure, FailureCategory, utc_time};
pub(crate) use failure::{TurnFailureReport, from_agent as from_agent_error, plain as plain_words};
pub use install::{Fetch, FetchFuture, HttpsFetch, unpack_tar_gz};
pub(crate) use install::{sha256, tree_digest};
pub use life::{Candidate, CandidateStage, Stage, UpdateOutcome, UpdateRecord, stage};
use life::{Event, Finding, TurnOutcome};
pub use login::{LOGIN_COMMAND, login_command};
pub use observe::AgentEvent;
pub use overview::{
    AccountModels, AgentModels, AgentOverview, AvailableAgent, InstalledAgent, PricedChoice,
    RegistrySource, ReportedChoice, SelectedOptions, priced,
};
pub use probe::{
    AgentReport, ConfigChoice, ConfigOption, ReportedCapabilities, SignInKind, SignInMethod,
};
pub(crate) use probe::{agent_process, async_agent_process};
pub use program_versions::{
    AgentProgram, PACKAGE_REGISTRY_URL, ProgramFinding, ProgramReading, ProgramSource,
    program_finding,
};
pub(crate) use programs::{CurrentProgram, current_program, installed_folder};
pub use sign_in::{
    AccountSignInLink, PendingSignIn, SignIn, SignInLink, SignInOutcome, hand_out_link,
};
pub(crate) use spend::{Decision, SpendGate, SpendTurn, decide_in, gate_in, task_of_chat};
pub use spend::{PerUse, PlanAtLimit, SpendCard, SpendRequest, SpendState, SpendView};

use crate::{
    controller::private_dir,
    environment::{EnvironmentError, EnvironmentService},
    harness::{ChatService, HarnessError},
    integrations::{
        AgentManifest, AgentReadiness, IntegrationError, IntegrationService, Offered,
        harness_profile, host_platform, parse_registry, seeded_agents,
    },
    session::{SessionError, SessionService},
    state::{Schema, StateError, StateStore, now_ms},
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use thiserror::Error;
use tokio::sync::Mutex;
use uuid::Uuid;

const AGENT_VARIABLES: &str = include_str!("../../catalog/agent-variables.json");
pub const REGISTRY_URL: &str =
    "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
pub(crate) const SCHEMA: Schema = Schema {
    module: "agent",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS agent_installs(agent_id TEXT NOT NULL,version TEXT NOT NULL,record TEXT NOT NULL CHECK(json_valid(record)),PRIMARY KEY(agent_id,version));
                         CREATE TABLE IF NOT EXISTS agent_status(agent_id TEXT PRIMARY KEY NOT NULL,record TEXT NOT NULL CHECK(json_valid(record)));
                         CREATE TABLE IF NOT EXISTS agent_operations(operation_id TEXT PRIMARY KEY NOT NULL,agent_id TEXT NOT NULL,kind TEXT NOT NULL,request TEXT NOT NULL CHECK(json_valid(request)),state TEXT NOT NULL CHECK(state IN ('running','succeeded','failed','uncertain')),outcome TEXT NOT NULL CHECK(json_valid(outcome)),created_at_ms INTEGER NOT NULL,updated_at_ms INTEGER NOT NULL);
                         CREATE TABLE IF NOT EXISTS agent_events(seq INTEGER PRIMARY KEY AUTOINCREMENT,agent_id TEXT NOT NULL,version TEXT,kind TEXT NOT NULL,data TEXT NOT NULL CHECK(json_valid(data)),created_at_ms INTEGER NOT NULL);
                         CREATE TRIGGER IF NOT EXISTS agent_events_no_update BEFORE UPDATE ON agent_events BEGIN SELECT RAISE(ABORT,'agent events are append-only'); END;
                         CREATE TRIGGER IF NOT EXISTS agent_events_no_delete BEFORE DELETE ON agent_events BEGIN SELECT RAISE(ABORT,'agent events are append-only'); END;",
        "CREATE TABLE IF NOT EXISTS agent_accounts(agent_id TEXT NOT NULL,account_id TEXT NOT NULL,record TEXT NOT NULL CHECK(json_valid(record)),PRIMARY KEY(agent_id,account_id));",
        "CREATE TABLE IF NOT EXISTS agent_programs_v1(agent_id TEXT PRIMARY KEY NOT NULL,record TEXT NOT NULL CHECK(json_valid(record)));",
        "CREATE TABLE agent_defaults_v1(agent_id TEXT PRIMARY KEY NOT NULL,model TEXT,effort TEXT,changed_at_ms INTEGER NOT NULL);
         CREATE TABLE actions_usage_v1(month TEXT PRIMARY KEY NOT NULL,usage TEXT CHECK(usage IS NULL OR json_valid(usage)),read_at_ms INTEGER,failure TEXT,asked_at_ms INTEGER NOT NULL);",
        spend::SPEND_REQUESTS,
        "CREATE TABLE IF NOT EXISTS agent_programs_v1(agent_id TEXT PRIMARY KEY NOT NULL,record TEXT NOT NULL CHECK(json_valid(record)));
         DELETE FROM spend_requests_v1 WHERE state='pending';
         CREATE TABLE spend_launches_v1(session_id TEXT PRIMARY KEY NOT NULL,binding TEXT NOT NULL CHECK(json_valid(binding)));
         CREATE INDEX spend_scope_v1 ON spend_requests_v1(task_id,agent_id,provider,credential_revision,model);
         CREATE INDEX spend_pending_v1 ON spend_requests_v1(chat_id) WHERE state='pending';
         ALTER TABLE spend_requests_v1 ADD COLUMN wake_stretch TEXT;
         CREATE INDEX spend_wakes_v1 ON spend_requests_v1(wake_stretch) WHERE wake_stretch IS NOT NULL AND state='pending';
         CREATE TRIGGER spend_while_away_v1 AFTER INSERT ON spend_requests_v1 WHEN NEW.state='pending'
         BEGIN
            UPDATE spend_requests_v1 SET wake_stretch=(
                SELECT json_extract(stored,'$.stretch.id') FROM away_switch_v1
                WHERE CASE WHEN json_valid(stored) THEN json_extract(stored,'$.state')='on' END
            ) WHERE id=NEW.id;
         END;",
    ],
};
const MAX_REGISTRY: u64 = 4 * 1024 * 1024;
const REGISTRY_TIMEOUT: Duration = Duration::from_secs(15);
const REGISTRY_RETRY: Duration = Duration::from_secs(60);

pub type Result<T> = std::result::Result<T, AgentError>;

#[derive(Debug, Error)]
pub enum AgentError {
    #[error("invalid agent request: {0}")]
    Invalid(String),
    #[error("agent does not exist: {0}")]
    NotFound(String),
    #[error("agent request conflicts with its current state: {0}")]
    Conflict(String),
    #[error("not supported yet: {0}")]
    Unsupported(String),
    #[error("agent install failed: {0}")]
    Install(String),
    /// The recorded failure of an earlier operation, in its own words.
    #[error("{0}")]
    Failed(String),
    #[error(transparent)]
    Integration(#[from] IntegrationError),
    #[error(transparent)]
    State(#[from] StateError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error(transparent)]
    Harness(#[from] HarnessError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Environment(#[from] EnvironmentError),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl AgentError {
    /// How an operation's failure is kept, so a repeat of the same operation
    /// ID is answered with the same error and nothing is done twice.
    fn recorded(&self) -> (&'static str, String) {
        match self {
            Self::Invalid(message) => ("invalid", message.clone()),
            Self::NotFound(message) => ("not_found", message.clone()),
            Self::Conflict(message) => ("conflict", message.clone()),
            Self::Unsupported(message) => ("unsupported", message.clone()),
            Self::Install(message) => ("install", message.clone()),
            other => ("failed", failure::plain(&other.to_string())),
        }
    }

    fn replay(kind: &str, message: String) -> Self {
        match kind {
            "invalid" => Self::Invalid(message),
            "not_found" => Self::NotFound(message),
            "conflict" => Self::Conflict(message),
            "unsupported" => Self::Unsupported(message),
            "install" => Self::Install(message),
            _ => Self::Failed(message),
        }
    }
}

/// Where the engine gets agents from, and how long it lets a step run.
#[derive(Clone)]
pub struct AgentConfig {
    /// The npm program, or its name on PATH. Looked up when an install runs.
    pub npm: PathBuf,
    pub registry_url: String,
    pub fetch: Arc<dyn Fetch>,
    /// How long a fetched registry is reused before it is fetched again.
    pub registry_max_age: Duration,
    pub install_timeout: Duration,
    /// How long an agent may take to answer one step of a probe.
    pub probe_timeout: Duration,
    /// How long an agent's own sign-in may take before it is given up on.
    pub sign_in_timeout: Duration,
    pub agent_variables: String,
    pub agent_programs: String,
    pub package_registry_url: String,
    pub gh: Arc<dyn crate::decision_model::GhReader>,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            npm: PathBuf::from("npm"),
            registry_url: REGISTRY_URL.into(),
            fetch: Arc::new(HttpsFetch),
            registry_max_age: Duration::from_secs(15 * 60),
            install_timeout: Duration::from_secs(600),
            probe_timeout: Duration::from_secs(15),
            sign_in_timeout: Duration::from_secs(110),
            agent_variables: AGENT_VARIABLES.into(),
            agent_programs: program_versions::AGENT_PROGRAMS.into(),
            package_registry_url: PACKAGE_REGISTRY_URL.into(),
            gh: actions::default_gh(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    NotInstalled,
    Installed,
    NeedsSignIn,
    Ready,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallState {
    Installing,
    Installed,
    Failed,
}

/// One version of one agent on disk, from the first intent to its outcome.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallRecord {
    pub agent_id: String,
    pub name: String,
    pub version: String,
    pub state: InstallState,
    /// `npx` or `binary`.
    pub distribution: String,
    /// The package or the archive address the registry named.
    pub source: String,
    /// `live` or `starter`: where the registry entry came from.
    pub registry: String,
    /// The SHA-256 the archive was checked against, when the registry gave one.
    pub checksum: Option<String>,
    pub directory: PathBuf,
    /// The absolute program, present once the install has finished.
    pub program: Option<PathBuf>,
    pub arguments: Vec<String>,
    pub environment: BTreeMap<String, String>,
    pub error: Option<String>,
    pub started_at_ms: i64,
    pub finished_at_ms: Option<i64>,
    /// What this version said about itself the last time it answered a probe.
    #[serde(default)]
    pub report: Option<AgentReport>,
    /// When this version was last probed, whatever the outcome.
    #[serde(default)]
    pub probed_at_ms: Option<i64>,
    #[serde(default)]
    pub digest: Option<String>,
}

/// What the owner sees for one agent.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentStatus {
    pub id: String,
    pub name: String,
    pub state: AgentState,
    /// The version the catalog profile runs.
    pub version: Option<String>,
    /// Why the agent is failed or needs a sign-in.
    pub reason: Option<AgentFailure>,
    /// The login terminal that is open for this agent, if one is.
    #[serde(default)]
    pub sign_in: Option<PendingSignIn>,
    #[serde(default)]
    pub unproven: bool,
    /// The version that ran before the last update. Its folder is kept.
    #[serde(default)]
    pub previous_version: Option<String>,
    #[serde(default)]
    pub candidate: Option<Candidate>,
    /// What the last update did.
    #[serde(default)]
    pub update: Option<UpdateRecord>,
    pub updated_at_ms: i64,
}

#[derive(Clone)]
struct RegistryView {
    agents: Vec<AgentManifest>,
    /// `live`, or `starter` when the registry could not be fetched.
    source: &'static str,
}

pub struct AgentService {
    store: StateStore,
    sessions: Arc<SessionService>,
    chats: Arc<ChatService>,
    catalog: Arc<IntegrationService>,
    environment: Arc<EnvironmentService>,
    variables_read: BTreeMap<String, BTreeSet<String>>,
    programs: BTreeMap<String, program_versions::ProgramSpec>,
    directory: PathBuf,
    config: AgentConfig,
    /// One install, update, probe or sign-in at a time.
    mutations: Mutex<()>,
    accounts_signing_in: Mutex<BTreeSet<(String, String)>>,
    elicitations: Arc<elicitation::Elicitations>,
    registry: Mutex<Option<(Instant, RegistryView)>>,
    /// The position of the newest finished turn the controller has looked at.
    turns_seen_until: Mutex<observe::TurnsSeen>,
    program_reads: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
    reading_actions: Mutex<()>,
}

fn safe_id(value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 64
        || !value.as_bytes()[0].is_ascii_alphanumeric()
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
    {
        return Err(AgentError::Invalid(
            "agent IDs are 1-64 letters, digits, underscores or hyphens".into(),
        ));
    }
    Ok(())
}

/// A version is a folder name, so it must be one plain path component.
fn safe_version(value: &str) -> Result<()> {
    let (release, build) = value.split_once('+').unwrap_or((value, ""));
    let (core, prerelease) = release.split_once('-').unwrap_or((release, ""));
    let numbers: Vec<&str> = core.split('.').collect();
    let label = |text: &str| {
        text.split('.').all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    };
    let exact = value.len() <= 64
        && numbers.len() == 3
        && numbers
            .iter()
            .all(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        && (prerelease.is_empty() || label(prerelease))
        && (build.is_empty() || label(build))
        && !(value.ends_with('-') || value.ends_with('+'));
    if !exact {
        return Err(AgentError::Invalid(
            "the registry version is not one exact version that can name an install folder".into(),
        ));
    }
    Ok(())
}

fn offered<'a>(registry: &'a RegistryView, agent_id: &str) -> Result<&'a AgentManifest> {
    let agent = registry
        .agents
        .iter()
        .find(|agent| agent.id == agent_id)
        .ok_or_else(|| AgentError::NotFound(format!("the registry does not list {agent_id}")))?;
    safe_version(&agent.version)?;
    install::plan(agent, &host_platform())?;
    Ok(agent)
}

fn reported_choices(options: Option<&[ConfigOption]>) -> Offered {
    let Some(options) = options else {
        return Offered::default();
    };
    let found = |category: &str| options.iter().find(|option| option.category == category);
    let listed = |category: &str| match found(category) {
        Some(option) if option.truncated => None,
        Some(option) => Some(
            option
                .choices
                .iter()
                .map(|choice| choice.value.clone())
                .collect(),
        ),
        None => None,
    };
    let efforts = listed("thought_level");
    Offered {
        models: listed("model"),
        effort_model: found("model")
            .filter(|_| efforts.is_some())
            .map(|option| option.selected.clone()),
        efforts,
    }
}

fn union_of(lists: Vec<Option<Vec<String>>>) -> Option<Vec<String>> {
    let mut union = Vec::new();
    for list in lists {
        for value in list? {
            if !union.contains(&value) {
                union.push(value);
            }
        }
    }
    Some(union)
}

fn offered_through(accounts: &[&AgentAccount]) -> Offered {
    let each: Vec<Offered> = accounts
        .iter()
        .map(|account| reported_choices(account.config_options.as_deref()))
        .collect();
    let Some(first) = each.first() else {
        return Offered::default();
    };
    let models = union_of(each.iter().map(|offered| offered.models.clone()).collect());
    let effort_model = first.effort_model.clone();
    let same_model = effort_model.is_some()
        && each
            .iter()
            .all(|offered| offered.effort_model == effort_model);
    let efforts = union_of(each.iter().map(|offered| offered.efforts.clone()).collect())
        .filter(|_| same_model);
    Offered {
        models,
        effort_model: effort_model.filter(|_| efforts.is_some()),
        efforts,
    }
}

impl AgentService {
    pub async fn open(
        sessions: Arc<SessionService>,
        chats: Arc<ChatService>,
        catalog: Arc<IntegrationService>,
        environment: Arc<EnvironmentService>,
        config: AgentConfig,
    ) -> Result<Arc<Self>> {
        let store = sessions.store.clone();
        let directory = sessions.state_dir.join("agents");
        private_dir(&directory)?;
        let directory = directory.canonicalize()?;
        store
            .call(|connection, _| {
                // One controller owns a state directory, so an operation
                // still marked running here belongs to a process that is
                // gone. What it did is not known, and it is not resumed.
                connection.execute(
                    "UPDATE agent_operations SET state='uncertain' WHERE state='running'",
                    [],
                )?;
                Ok(())
            })
            .await?;
        let variables_read: BTreeMap<String, BTreeSet<String>> =
            serde_json::from_str(&config.agent_variables).map_err(|error| {
                AgentError::Invalid(format!("the agent variable catalog: {error}"))
            })?;
        let programs = program_versions::catalog(&config.agent_programs)?;
        let service = Self {
            store,
            sessions,
            chats,
            catalog,
            environment,
            variables_read,
            programs,
            directory,
            config,
            mutations: Mutex::new(()),
            accounts_signing_in: Mutex::new(BTreeSet::new()),
            elicitations: Arc::default(),
            registry: Mutex::new(None),
            turns_seen_until: Mutex::new(observe::TurnsSeen::default()),
            program_reads: Mutex::new(BTreeMap::new()),
            reading_actions: Mutex::new(()),
        };
        service.turns_seen_until.lock().await.updated_at_ms =
            service.journaled_turns_until().await?;
        service.fail_interrupted_installs().await?;
        for status in service.statuses().await? {
            service
                .record_event(&status.id, &status.name, &Event::Restart)
                .await?;
        }
        service.publish().await?;
        Ok(Arc::new(service))
    }

    /// Every agent an install was ever started for, by ID.
    async fn statuses(&self) -> Result<Vec<AgentStatus>> {
        Ok(self
            .store
            .call(|connection, _| {
                let mut statement =
                    connection.prepare("SELECT record FROM agent_status ORDER BY agent_id")?;
                let rows = statement
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                rows.iter()
                    .map(|row| Ok(serde_json::from_str(row)?))
                    .collect()
            })
            .await?)
    }

    /// Tell routing what the probes found. An agent with a working version is
    /// listed; it is ready only when its last probe passed.
    async fn publish(&self) -> Result<()> {
        let refusal = self.chats.sandbox().refusal();
        let mut readiness = BTreeMap::new();
        for status in self.statuses().await? {
            let record = match life::catalog_version(&status) {
                Some(version) => self.install_record(&status.id, version).await?,
                None => None,
            };
            if let Some(record) = &record {
                self.point_catalog_at(record).await?;
            }
            let words = status
                .reason
                .as_ref()
                .map(|reason| format!(": {}", reason.message))
                .unwrap_or_default();
            let reason = match status.state {
                AgentState::NeedsSignIn => format!("the agent needs a sign-in{words}"),
                AgentState::Failed => format!("the agent failed its last check{words}"),
                AgentState::Ready if record.is_some() => String::new(),
                AgentState::Ready => {
                    "the agent has no installed version that passed a probe".into()
                }
                AgentState::Installed | AgentState::NotInstalled => {
                    "the agent has not passed a probe yet".into()
                }
            };
            let held = accounts::held_by_its_account(&status);
            let named = if held {
                self.named_accounts(&status.id).await?
            } else {
                Vec::new()
            };
            let through_another_account = named.iter().any(AgentAccount::is_available);
            let ready = record.is_some()
                && (life::routable(&status) || through_another_account)
                && refusal.is_none();
            let reason = match &refusal {
                Some(refusal) => format!("the agent cannot run in its sandbox: {refusal}"),
                None if held && !through_another_account => accounts::held_reason(&status, &named),
                None => reason,
            };
            let only_through_named = ready && !life::routable(&status);
            let offered = if only_through_named {
                let available: Vec<&AgentAccount> = named
                    .iter()
                    .filter(|account| account.is_available())
                    .collect();
                offered_through(&available)
            } else {
                reported_choices(
                    record
                        .as_ref()
                        .and_then(|record| record.report.as_ref())
                        .and_then(|report| report.config_options.as_deref()),
                )
            };
            readiness.insert(
                status.id,
                AgentReadiness {
                    ready,
                    reason,
                    offered,
                    program: record.and_then(|record| record.program).filter(|_| ready),
                },
            );
        }
        self.catalog.set_agent_readiness(readiness);
        Ok(())
    }

    async fn record_event(&self, agent_id: &str, name: &str, event: &Event) -> Result<AgentStatus> {
        let status = self.status_or_fresh(agent_id, name).await?;
        let mut next = life::next(&status, event, now_ms());
        if serde_json::to_value(&next)? == serde_json::to_value(&status)? {
            return Ok(next);
        }
        next.updated_at_ms = now_ms();
        self.save_status(&next).await?;
        Ok(next)
    }

    async fn probed(
        &self,
        record: InstallRecord,
        outcome: probe::Negotiation,
    ) -> Result<AgentStatus> {
        let (agent_id, name, version) = (
            record.agent_id.clone(),
            record.name.clone(),
            record.version.clone(),
        );
        self.keep_probe(record, &outcome).await?;
        let event = Event::Probed {
            version,
            finding: outcome.finding,
        };
        self.record_event(&agent_id, &name, &event).await
    }

    /// Probe the active version on demand: `initialize` and a session setup,
    /// with no prompt. The result replaces the agent's state.
    pub async fn probe(&self, agent_id: &str) -> Result<AgentStatus> {
        safe_id(agent_id)?;
        let _guard = self.mutations.lock().await;
        self.probe_locked(agent_id).await
    }

    async fn probe_locked(&self, agent_id: &str) -> Result<AgentStatus> {
        let (status, record) = self.active(agent_id).await?;
        let outcome = self.negotiate(&record, None).await?;
        let signed = match outcome.state() {
            AgentState::NeedsSignIn => self.sign_in_with_stored_keys(&status, &record).await?,
            _ => None,
        };
        let probed = match signed {
            Some(signed) => signed,
            None => self.probed(record.clone(), outcome).await?,
        };
        self.check_held_accounts(&record).await?;
        Ok(probed)
    }

    /// An agent's status and the install record of the version it runs.
    async fn active(&self, agent_id: &str) -> Result<(AgentStatus, InstallRecord)> {
        let status = self.status(agent_id).await?;
        let version = status
            .version
            .clone()
            .ok_or_else(|| AgentError::Conflict(format!("{agent_id} has no installed version")))?;
        let record = self
            .install_record(agent_id, &version)
            .await?
            .ok_or_else(|| AgentError::NotFound(format!("{agent_id} {version}")))?;
        Ok((status, record))
    }

    fn sandboxed(&self) -> Result<()> {
        match self.chats.sandbox().refusal() {
            Some(refusal) => Err(AgentError::Unsupported(format!(
                "agents cannot run in their sandbox: {refusal}"
            ))),
            None => Ok(()),
        }
    }

    /// Run the installed program of one version. Only a record that says
    /// `installed` names a program, so nothing else can be started here.
    async fn negotiate(
        &self,
        record: &InstallRecord,
        authenticate: Option<(&str, Duration)>,
    ) -> Result<probe::Negotiation> {
        self.negotiate_with(record, authenticate, None, FIRST_ACCOUNT)
            .await
    }

    async fn negotiate_with(
        &self,
        record: &InstallRecord,
        authenticate: Option<(&str, Duration)>,
        candidate_key: Option<&str>,
        account: &str,
    ) -> Result<probe::Negotiation> {
        let negotiation = self
            .run_negotiation(record, authenticate, candidate_key, account)
            .await?;
        Ok(negotiation.recorded_at(self.store.now_ms()))
    }

    async fn run_negotiation(
        &self,
        record: &InstallRecord,
        authenticate: Option<(&str, Duration)>,
        candidate_key: Option<&str>,
        account: &str,
    ) -> Result<probe::Negotiation> {
        self.sandboxed()?;
        let Some(program) = record
            .program
            .as_ref()
            .filter(|_| record.state == InstallState::Installed)
        else {
            return Ok(probe::Negotiation::failed(
                FailureCategory::NotInstalled,
                "this version is not installed",
            ));
        };
        let found = {
            let directory = record.directory.clone();
            let shutdown = self.store.drain_expired.clone();
            tokio::task::spawn_blocking(move || install::tree_digest(&directory, &shutdown))
                .await
                .map_err(|error| AgentError::Other(error.into()))?
        };
        let found = match found {
            Ok(found) => found,
            Err(error) => {
                return Ok(probe::Negotiation::failed(
                    FailureCategory::NotInstalled,
                    &format!("the installed files could not be read: {error}"),
                ));
            }
        };
        if record
            .digest
            .as_ref()
            .is_some_and(|expected| *expected != found)
        {
            return Ok(probe::Negotiation::failed(
                FailureCategory::NotInstalled,
                "the installed files are not the ones that were installed; install the agent again",
            ));
        }
        let launch = self.chats.sandbox().agent_launch(
            &self.directory,
            self.chats.wrapper_program(),
            &self.chats.tool_mounts().await?,
            crate::harness::AgentRun {
                is_terminal: false,
                agent: &record.agent_id,
                account,
                version: &record.directory,
                program,
                arguments: &record.arguments,
                environment: &record.environment,
            },
        )?;
        let cwd = crate::harness::agent_home(&self.directory, &record.agent_id, account);
        let owner = self
            .environment
            .agent_environment(&record.agent_id, candidate_key, account == FIRST_ACCOUNT)
            .await?;
        let asking = authenticate.map(|_| {
            elicitation::Asking::new(
                self.elicitations.clone(),
                &record.agent_id,
                &record.name,
                account,
            )
        });
        let mut negotiation = probe::negotiate(
            &probe::Launch {
                sandboxed: &launch,
                owner: &owner,
                cwd: &cwd,
            },
            self.config.probe_timeout,
            authenticate,
            asking,
        )
        .await;
        negotiation.digest = Some(found);
        Ok(negotiation)
    }

    /// Keep what a probe found about one version: its report, when it was
    /// probed, and one typed event when it failed.
    async fn keep_probe(
        &self,
        mut record: InstallRecord,
        outcome: &probe::Negotiation,
    ) -> Result<()> {
        if outcome.report.is_some() {
            record.report = outcome.report.clone();
        }
        if record.digest.is_none() {
            record.digest = outcome.digest.clone();
        }
        record.probed_at_ms = Some(self.store.now_ms());
        self.save_install(&record, "probe", json!({"state": outcome.state()}))
            .await?;
        if let Some(failure) = outcome.failure() {
            self.journal_failure(&record.agent_id, &record.version, failure, None)
                .await?;
        }
        Ok(())
    }

    /// An install that was still running when the controller stopped did not
    /// finish. It is shown as failed; only the owner's next request repeats it.
    async fn fail_interrupted_installs(&self) -> Result<()> {
        let interrupted: Vec<InstallRecord> = self
            .store
            .call(|connection, _| {
                let mut statement = connection.prepare(
                    "SELECT record FROM agent_installs WHERE json_extract(record,'$.state')='installing'",
                )?;
                let rows = statement
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                rows.iter()
                    .map(|row| Ok(serde_json::from_str(row)?))
                    .collect()
            })
            .await?;
        for mut record in interrupted {
            let home = self.directory.join(&record.agent_id);
            for entry in std::fs::read_dir(&home).into_iter().flatten().flatten() {
                if entry.file_name().to_string_lossy().starts_with(".staging-") {
                    std::fs::remove_dir_all(entry.path())?;
                }
            }
            self.fail_install(
                &mut record,
                "the install was interrupted before it finished and was not repeated",
            )
            .await?;
        }
        Ok(())
    }

    /// The live registry, or the starter data when it cannot be fetched. A
    /// fetched copy is reused for a while, and a failure is retried sooner.
    async fn registry(&self) -> Result<RegistryView> {
        let mut cached = self.registry.lock().await;
        if let Some((fetched, view)) = &*cached {
            let fresh = if view.source == "live" {
                self.config.registry_max_age
            } else {
                self.config.registry_max_age.min(REGISTRY_RETRY)
            };
            if fetched.elapsed() < fresh {
                return Ok(view.clone());
            }
        }
        let file = self.directory.join(format!(".registry-{}", Uuid::new_v4()));
        let fetched = tokio::time::timeout(
            REGISTRY_TIMEOUT,
            self.config
                .fetch
                .fetch(&self.config.registry_url, &file, MAX_REGISTRY),
        )
        .await;
        let live = match fetched {
            Ok(Ok(())) => std::fs::read(&file)
                .ok()
                .and_then(|bytes| parse_registry(&bytes).ok()),
            _ => None,
        };
        let _ = std::fs::remove_file(&file);
        let view = match live {
            Some(agents) => RegistryView {
                agents,
                source: "live",
            },
            None => RegistryView {
                agents: seeded_agents()?,
                source: "starter",
            },
        };
        *cached = Some((Instant::now(), view.clone()));
        Ok(view)
    }

    /// Install the version the registry offers into its own folder and put the
    /// agent in the catalog. Asking again for a version that is already
    /// installed fetches nothing.
    ///
    /// The operation ID is the owner's one request. Repeating it returns what
    /// that request did and never installs a second time.
    pub async fn install(&self, agent_id: &str, operation_id: &str) -> Result<AgentStatus> {
        safe_id(agent_id)?;
        let _guard = self.mutations.lock().await;
        let request = json!({});
        if let Some(recorded) = self
            .recorded(operation_id, agent_id, "install", &request)
            .await?
        {
            recorded?;
            return self.status(agent_id).await;
        }
        let registry = self.registry().await?;
        let agent = offered(&registry, agent_id)?;
        self.begin(operation_id, agent_id, "install", &request)
            .await?;
        let result = self.install_locked(agent, registry.source).await;
        self.finish(operation_id, result.as_ref().map(|_| Value::Null))
            .await?;
        result
    }

    async fn begin(
        &self,
        operation_id: &str,
        agent_id: &str,
        kind: &'static str,
        request: &Value,
    ) -> Result<()> {
        let row = (
            operation_id.to_owned(),
            agent_id.to_owned(),
            kind,
            request.to_string(),
        );
        Ok(self
            .store
            .call(move |connection, clock| {
                connection.execute(
                    "INSERT INTO agent_operations(operation_id,agent_id,kind,request,state,outcome,created_at_ms,updated_at_ms) VALUES(?1,?2,?3,?4,'running','null',?5,?5)",
                    params![row.0, row.1, row.2, row.3, clock.now_ms()],
                )?;
                Ok(())
            })
            .await?)
    }

    async fn recorded(
        &self,
        operation_id: &str,
        agent_id: &str,
        kind: &'static str,
        request: &Value,
    ) -> Result<Option<Result<Value>>> {
        if operation_id.is_empty()
            || operation_id.len() > 96
            || !operation_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        {
            return Err(AgentError::Invalid(
                "operation IDs are 1-96 letters, digits, hyphens, underscores or dots".into(),
            ));
        }
        let operation_id = operation_id.to_owned();
        let asked = (agent_id.to_owned(), kind.to_owned(), request.to_string());
        let known: Option<(bool, String, String)> = self
            .store
            .call(move |connection, _| {
                let known: Option<((String, String, String), String, String)> = connection
                    .query_row(
                        "SELECT agent_id,kind,request,state,outcome FROM agent_operations WHERE operation_id=?1",
                        [&operation_id],
                        |row| {
                            Ok((
                                (row.get(0)?, row.get(1)?, row.get(2)?),
                                row.get(3)?,
                                row.get(4)?,
                            ))
                        },
                    )
                    .optional()?;
                Ok(known.map(|(recorded, state, outcome)| (recorded == asked, state, outcome)))
            })
            .await?;
        let Some((same, state, outcome)) = known else {
            return Ok(None);
        };
        if !same {
            return Err(AgentError::Conflict(
                "this operation ID already describes a different request".into(),
            ));
        }
        let outcome: Value = serde_json::from_str(&outcome)?;
        Ok(Some(match state.as_str() {
            "succeeded" => Ok(outcome),
            "failed" => Err(AgentError::replay(
                outcome["kind"].as_str().unwrap_or_default(),
                outcome["message"].as_str().unwrap_or_default().to_owned(),
            )),
            _ => Err(AgentError::Conflict(
                "this operation was cut off and its outcome is uncertain; check the agent, then ask again with a new operation ID".into(),
            )),
        }))
    }

    async fn finish(
        &self,
        operation_id: &str,
        result: std::result::Result<Value, &AgentError>,
    ) -> Result<()> {
        let operation_id = operation_id.to_owned();
        let (state, outcome) = match result {
            Ok(value) => ("succeeded", value),
            Err(error) => {
                let (kind, message) = error.recorded();
                ("failed", json!({"kind": kind, "message": message}))
            }
        };
        let outcome = outcome.to_string();
        Ok(self
            .store
            .call(move |connection, clock| {
                connection.execute(
                    "UPDATE agent_operations SET state=?2,outcome=?3,updated_at_ms=?4 WHERE operation_id=?1",
                    params![operation_id, state, outcome, clock.now_ms()],
                )?;
                Ok(())
            })
            .await?)
    }

    async fn install_locked(
        &self,
        agent: &AgentManifest,
        registry: &'static str,
    ) -> Result<AgentStatus> {
        let agent_id = agent.id.as_str();
        if let Some(status) = self.load_status(agent_id).await?
            && let Some(active) = &status.version
        {
            if *active != agent.version {
                return Err(AgentError::Conflict(format!(
                    "{agent_id} is installed at {active}; update it to move to {}",
                    agent.version
                )));
            }
            // Installed and already probed: there is nothing left to do.
            if status.state != AgentState::Installed {
                return Ok(status);
            }
            return self.probe_locked(agent_id).await;
        }
        let record = self.install_version(agent, registry).await?;
        let installed = Event::Installed {
            version: record.version,
        };
        self.record_event(agent_id, &agent.name, &installed).await?;
        // A newly installed agent is probed before it can be given work.
        self.probe_locked(agent_id).await
    }

    async fn install_version(
        &self,
        agent: &AgentManifest,
        registry: &'static str,
    ) -> Result<InstallRecord> {
        safe_version(&agent.version)?;
        self.sandboxed()?;
        let plan = install::plan(agent, &host_platform())?;
        // The catalog must be able to hold the profile before anything is fetched.
        harness_profile(
            &agent.id,
            &agent.name,
            &self.directory,
            plan.arguments(),
            plan.environment(),
        )?;
        let home = self.directory.join(&agent.id);
        let directory = home.join(&agent.version);
        if let Some(existing) = self.install_record(&agent.id, &agent.version).await?
            && existing.state == InstallState::Installed
            && existing.program.as_ref().is_some_and(|path| path.is_file())
        {
            return Ok(existing);
        }
        private_dir(&home)?;
        let mut record = InstallRecord {
            agent_id: agent.id.clone(),
            name: agent.name.clone(),
            version: agent.version.clone(),
            state: InstallState::Installing,
            distribution: plan.distribution().into(),
            source: plan.source().into(),
            registry: registry.into(),
            checksum: None,
            directory: directory.clone(),
            program: None,
            arguments: plan.arguments().to_vec(),
            environment: plan.environment().clone(),
            error: None,
            started_at_ms: now_ms(),
            finished_at_ms: None,
            report: None,
            probed_at_ms: None,
            digest: None,
        };
        self.save_install(&record, "install.started", json!({"registry": registry}))
            .await?;
        let staging = home.join(format!(".staging-{}", Uuid::new_v4()));
        private_dir(&staging)?;
        let deadline = tokio::time::Instant::now() + self.config.install_timeout;
        let tools = self.chats.tool_mounts().await?;
        let fetched = install::fetch(
            &self.config,
            (self.chats.sandbox(), &tools),
            &plan,
            &agent.version,
            &staging,
            deadline,
            self.store.drain_expired.clone(),
        )
        .await;
        let placed = fetched.and_then(|fetched| {
            // A folder left here was never recorded as installed, or its program is gone.
            install::remove(&directory)?;
            std::fs::rename(&staging, &directory)?;
            let program = directory.join(&fetched.program);
            let resolved = crate::controller::executable_path(&program, &directory)
                .map_err(|_| AgentError::Install("the installed program cannot be run".into()))?;
            if !resolved.starts_with(&directory) {
                return Err(AgentError::Install(
                    "the installed program points outside its install folder".into(),
                ));
            }
            install::seal(&directory)?;
            Ok((
                program,
                fetched.checksum,
                install::tree_digest(&directory, &self.store.drain_expired)?,
            ))
        });
        match placed {
            Ok((program, checksum, digest)) => {
                record.state = InstallState::Installed;
                record.program = Some(program);
                record.checksum = checksum;
                record.digest = Some(digest);
                record.finished_at_ms = Some(now_ms());
                self.save_install(&record, "install.finished", json!({}))
                    .await?;
                Ok(record)
            }
            Err(error) => {
                for leftover in [&staging, &directory] {
                    install::remove(leftover)?;
                }
                let message = match &error {
                    AgentError::Install(message) => message.clone(),
                    other => failure::plain(&other.to_string()),
                };
                self.fail_install(&mut record, &message).await?;
                Err(AgentError::Install(message))
            }
        }
    }

    /// Record a failed install. An agent with no working version is shown as
    /// failed with the reason; one that still runs another version keeps it.
    async fn fail_install(&self, record: &mut InstallRecord, message: &str) -> Result<()> {
        record.state = InstallState::Failed;
        record.program = None;
        record.error = Some(message.to_owned());
        record.finished_at_ms = Some(now_ms());
        self.save_install(record, "install.failed", json!({"error": message}))
            .await?;
        let event = Event::InstallFailed {
            version: record.version.clone(),
            reason: AgentFailure::stated(FailureCategory::InstallFailed, message),
        };
        self.record_event(&record.agent_id, &record.name, &event)
            .await?;
        Ok(())
    }

    async fn status_or_fresh(&self, agent_id: &str, name: &str) -> Result<AgentStatus> {
        Ok(self
            .load_status(agent_id)
            .await?
            .unwrap_or_else(|| AgentStatus {
                id: agent_id.to_owned(),
                name: name.to_owned(),
                state: AgentState::NotInstalled,
                version: None,
                reason: None,
                sign_in: None,
                unproven: false,
                previous_version: None,
                candidate: None,
                update: None,
                updated_at_ms: now_ms(),
            }))
    }

    /// Make the catalog profile run a finished install.
    async fn point_catalog_at(&self, record: &InstallRecord) -> Result<()> {
        let program = record
            .program
            .as_ref()
            .filter(|_| record.state == InstallState::Installed)
            .ok_or_else(|| AgentError::Conflict("the install has not finished".into()))?;
        let (profile, environment) = harness_profile(
            &record.agent_id,
            &record.name,
            program,
            &record.arguments,
            &record.environment,
        )?;
        self.catalog.merge_agent(profile, environment).await?;
        Ok(())
    }

    /// The version folder a program belongs to, when it is one this service
    /// installed. A contained turn needs the whole folder, not one file of it.
    pub fn install_folder(&self, program: &Path) -> Option<PathBuf> {
        let mut inside = program.strip_prefix(&self.directory).ok()?.components();
        let (agent, version) = (inside.next()?, inside.next()?);
        inside.next()?;
        Some(self.directory.join(agent).join(version))
    }

    pub async fn status(&self, agent_id: &str) -> Result<AgentStatus> {
        safe_id(agent_id)?;
        self.load_status(agent_id)
            .await?
            .ok_or_else(|| AgentError::NotFound(agent_id.into()))
    }

    pub fn elicitation_cards(&self) -> Vec<ElicitationCard> {
        self.elicitations.cards()
    }

    pub fn answer_elicitation(&self, id: &str, answer: ElicitationAnswer) -> Result<()> {
        if self.elicitations.answer(id, answer) {
            Ok(())
        } else {
            Err(AgentError::Conflict(
                "no agent waits for that answer any more".into(),
            ))
        }
    }

    pub async fn install_record(
        &self,
        agent_id: &str,
        version: &str,
    ) -> Result<Option<InstallRecord>> {
        let (agent_id, version) = (agent_id.to_owned(), version.to_owned());
        Ok(self
            .store
            .call(move |connection, _| {
                let record: Option<String> = connection
                    .query_row(
                        "SELECT record FROM agent_installs WHERE agent_id=?1 AND version=?2",
                        params![agent_id, version],
                        |row| row.get(0),
                    )
                    .optional()?;
                record
                    .map(|record| Ok(serde_json::from_str(&record)?))
                    .transpose()
            })
            .await?)
    }

    /// Every version of an agent that an install was started for, oldest first.
    pub async fn installs(&self, agent_id: &str) -> Result<Vec<InstallRecord>> {
        safe_id(agent_id)?;
        let agent_id = agent_id.to_owned();
        Ok(self
            .store
            .call(move |connection, _| {
                let mut statement = connection.prepare(
                    "SELECT record FROM agent_installs WHERE agent_id=?1
                     ORDER BY json_extract(record,'$.started_at_ms'),version",
                )?;
                let rows = statement
                    .query_map([agent_id], |row| row.get::<_, String>(0))?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                rows.iter()
                    .map(|row| Ok(serde_json::from_str(row)?))
                    .collect()
            })
            .await?)
    }

    async fn save_install(&self, record: &InstallRecord, event: &str, data: Value) -> Result<()> {
        let encoded = serde_json::to_string(record)?;
        let (agent_id, version) = (record.agent_id.clone(), record.version.clone());
        let (event, data) = (event.to_owned(), data.to_string());
        Ok(self
            .store
            .call(move |connection, clock| {
                let tx = connection.transaction()?;
                tx.execute(
                    "INSERT INTO agent_installs(agent_id,version,record) VALUES(?1,?2,?3)
                     ON CONFLICT(agent_id,version) DO UPDATE SET record=excluded.record",
                    params![agent_id, version, encoded],
                )?;
                tx.execute(
                    "INSERT INTO agent_events(agent_id,version,kind,data,created_at_ms) VALUES(?1,?2,?3,?4,?5)",
                    params![agent_id, version, event, data, clock.now_ms()],
                )?;
                tx.commit()?;
                Ok(())
            })
            .await?)
    }

    async fn load_status(&self, agent_id: &str) -> Result<Option<AgentStatus>> {
        let agent_id = agent_id.to_owned();
        Ok(self
            .store
            .call(move |connection, _| {
                let record: Option<String> = connection
                    .query_row(
                        "SELECT record FROM agent_status WHERE agent_id=?1",
                        [agent_id],
                        |row| row.get(0),
                    )
                    .optional()?;
                record
                    .map(|record| Ok(serde_json::from_str(&record)?))
                    .transpose()
            })
            .await?)
    }

    async fn save_status(&self, status: &AgentStatus) -> Result<()> {
        let encoded = serde_json::to_string(status)?;
        let (agent_id, version) = (status.id.clone(), status.version.clone());
        let data = json!({"state": status.state}).to_string();
        self.store
            .call(move |connection, clock| {
                let tx = connection.transaction()?;
                tx.execute(
                    "INSERT INTO agent_status(agent_id,record) VALUES(?1,?2)
                     ON CONFLICT(agent_id) DO UPDATE SET record=excluded.record",
                    params![agent_id, encoded],
                )?;
                tx.execute(
                    "INSERT INTO agent_events(agent_id,version,kind,data,created_at_ms) VALUES(?1,?2,'agent.state',?3,?4)",
                    params![agent_id, version, data, clock.now_ms()],
                )?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        self.publish().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn option(category: &str, selected: &str, values: &[&str]) -> ConfigOption {
        ConfigOption {
            category: category.into(),
            selected: selected.into(),
            selected_name: selected.into(),
            choices: values
                .iter()
                .map(|value| ConfigChoice {
                    value: (*value).into(),
                    name: (*value).into(),
                })
                .collect(),
            truncated: false,
        }
    }

    fn strings(values: &[&str]) -> Option<Vec<String>> {
        Some(values.iter().map(|value| (*value).to_owned()).collect())
    }

    fn account(id: &str, options: Option<Vec<ConfigOption>>) -> AgentAccount {
        let mut account = AgentAccount::opened("fixture", id, 0);
        account.state = Some(AccountState::SignedIn);
        account.config_options = options;
        account
    }

    #[test]
    fn a_category_the_report_left_out_is_unknown_and_an_empty_one_offers_nothing() {
        let left_out = reported_choices(Some(&[option("mode", "plan", &["plan"])]));
        let empty = reported_choices(Some(&[
            option("model", "lead", &[]),
            option("thought_level", "high", &[]),
        ]));
        let mut cut = option("model", "lead", &["lead"]);
        cut.truncated = true;
        let truncated = reported_choices(Some(&[cut]));

        assert_eq!(left_out, Offered::default());
        assert_eq!(reported_choices(None), Offered::default());
        assert_eq!(empty.models, strings(&[]));
        assert_eq!(empty.efforts, strings(&[]));
        assert_eq!(empty.effort_model.as_deref(), Some("lead"));
        assert_eq!(truncated.models, None);
    }

    #[test]
    fn efforts_name_the_model_they_were_read_under() {
        let offered = reported_choices(Some(&[
            option("model", "lead", &["lead", "deep"]),
            option("thought_level", "high", &["medium", "high"]),
        ]));
        let without_model = reported_choices(Some(&[option("thought_level", "high", &["high"])]));

        assert_eq!(offered.effort_model.as_deref(), Some("lead"));
        assert_eq!(
            offered.efforts_for("lead"),
            Some(&strings(&["medium", "high"]).unwrap()[..])
        );
        assert_eq!(offered.efforts_for(""), offered.efforts.as_deref());
        assert_eq!(offered.efforts_for("deep"), None);
        assert_eq!(without_model.efforts_for("lead"), None);
    }

    #[test]
    fn a_passing_check_records_its_version_and_one_without_a_report_clears_the_old_options() {
        let mut named = account("work", None);
        let mut found = probe::Negotiation::failed(FailureCategory::Other, "unused");
        found.finding = Finding::Passed;
        found.report = Some(AgentReport {
            protocol_version: 1,
            agent_name: None,
            agent_version: None,
            capabilities: ReportedCapabilities::default(),
            sign_in_methods: Vec::new(),
            withheld_sign_in_methods: Vec::new(),
            config_options: Some(vec![option("model", "lead", &["lead"])]),
            reported_at_ms: 7,
        });
        named.checked(&found, "1.0.0", 10);
        let recorded = (named.config_options.clone(), named.reported_at_ms);
        let version = named.reported_version.clone();

        found.report = None;
        named.checked(&found, "1.1.0", 20);

        assert_eq!(
            recorded,
            (Some(vec![option("model", "lead", &["lead"])]), Some(7))
        );
        assert_eq!(version.as_deref(), Some("1.0.0"));
        assert_eq!(named.config_options, None);
        assert_eq!(named.reported_at_ms, None);
        assert_eq!(named.reported_version, None);
    }

    #[test]
    fn named_accounts_offer_the_union_of_what_each_reported() {
        let first = account(
            "work",
            Some(vec![
                option("model", "lead", &["lead"]),
                option("thought_level", "high", &["high"]),
            ]),
        );
        let second = account(
            "home",
            Some(vec![
                option("model", "lead", &["lead", "deep"]),
                option("thought_level", "medium", &["medium"]),
            ]),
        );
        let other_default = account(
            "lab",
            Some(vec![
                option("model", "deep", &["deep"]),
                option("thought_level", "xhigh", &["xhigh"]),
            ]),
        );
        let unreported = account("new", None);

        let both = offered_through(&[&first, &second]);
        let mixed_defaults = offered_through(&[&first, &other_default]);
        let with_unreported = offered_through(&[&first, &unreported]);

        assert_eq!(both.models, strings(&["lead", "deep"]));
        assert_eq!(both.efforts, strings(&["high", "medium"]));
        assert_eq!(both.effort_model.as_deref(), Some("lead"));
        assert_eq!(mixed_defaults.models, strings(&["lead", "deep"]));
        assert_eq!(mixed_defaults.efforts, None);
        assert_eq!(with_unreported, Offered::default());
        assert_eq!(offered_through(&[]), Offered::default());
    }
}
