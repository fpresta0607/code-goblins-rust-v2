use crate::{
    agents::{
        AgentError, AgentOverview, AgentService, CandidateStage, InstalledAgent, ProgramFinding,
        ProgramReading, UpdateOutcome, program_finding,
    },
    auto_update::{Activity, Pending, UpdateOf, UpdatePreference, may_apply_now},
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    cmp::Ordering,
    future::Future,
    sync::{Arc, Mutex, PoisonError},
};

pub mod app_report;
pub use app_report::{AppOutcome, AppReport, AppReportRefused, LastAppUpdate};

pub const APP_ID: &str = "goblins";
pub const TERMINAL_SERVICE_ID: &str = "herdr_core";
const LIVE_REGISTRY: &str = "live";
const MAX_OPERATION_ID: usize = 96;
const APP_RELEASE_NOT_READ: &str = "the signed release manifest is read by the desktop app's Update Code Goblins item, not by the engine";
const PROGRAM_NOT_READ: &str =
    "the version of the program this agent's adapter drives was not read in this check";
const PROGRAM_APART: &str =
    "Goblins does not yet install this program apart from the adapter that drives it";
const PACKAGES_NOT_TRACKED: &str =
    "Goblins does not yet track this agent's own packages and model lists";
const NOT_LISTED: &str = "the agent registry no longer lists this agent";
const STARTER_REGISTRY: &str = "the agent registry could not be fetched, so the adapter was compared only with the copy of the registry this build carries";
const NO_CONNECTORS: &str = "This connector has no verified installer";
const NEEDS_SIGN_IN: &str = "the new version needs a sign-in before it takes over";
const DID_NOT_TAKE_OVER: &str = "the new version did not pass its check";
const UNPROVEN: &str = "the installed version has not passed its check yet, so it cannot be updated until it is signed in or installed again";
const NOT_BY_ITSELF: &str = "Not updated by itself";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    App,
    Agent,
    Connector,
    TerminalService,
    Browser,
}

impl Kind {
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "app" => Self::App,
            "agent" => Self::Agent,
            "connector" => Self::Connector,
            "terminal_service" => Self::TerminalService,
            "browser" => Self::Browser,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    Ready,
    Applying,
    Waiting,
    Failed,
    Elsewhere,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Release,
    Adapter,
    Program,
    Packages,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PendingUpdate {
    pub kind: Kind,
    pub id: String,
    pub part: Part,
    pub name: String,
    pub installed_version: String,
    pub available_version: String,
    pub summary: String,
    pub state: UpdateState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub is_restart_required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unchecked {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    pub part: Part,
    pub installed_version: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CurrentPart {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    pub part: Part,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdatesReport {
    pub app_version: String,
    pub current: Vec<CurrentPart>,
    pub checked_at_ms: Option<i64>,
    pub updates: Vec<PendingUpdate>,
    pub unchecked: Vec<Unchecked>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Applied {
    pub update: PendingUpdate,
    pub is_adapter_current: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalService {
    Pinned,
    OtherVersion(String),
    Silent(String),
}

pub struct Sources<'a> {
    pub app_version: &'a str,
    pub agents: &'a [InstalledAgent],
    pub programs: &'a [ProgramReading],
    pub registry_source: &'a str,
    pub terminal_service: TerminalService,
    pub checked_at_ms: i64,
}

#[derive(Debug)]
pub struct Refused {
    pub update: PendingUpdate,
    pub error: AgentError,
}

#[derive(Debug, Default)]
pub struct AutomaticPass {
    pub applied: Vec<Applied>,
    pub refused: Vec<Refused>,
    pub stopped: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterFinding {
    Update(PendingUpdate),
    Current,
    Unchecked(String),
}

fn unchecked(
    kind: Kind,
    id: &str,
    name: &str,
    part: Part,
    installed_version: Option<&str>,
    reason: &str,
) -> Unchecked {
    Unchecked {
        kind,
        id: id.to_owned(),
        name: name.to_owned(),
        part,
        installed_version: installed_version.map(str::to_owned),
        reason: reason.to_owned(),
    }
}

fn release(version: &str) -> Option<(Vec<u64>, Option<&str>)> {
    let version = version.split('+').next()?;
    let (core, pre) = match version.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (version, None),
    };
    let numbers = core
        .split('.')
        .map(|part| part.parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    Some((numbers, pre))
}

pub fn is_newer(offered: &str, installed: &str) -> Option<bool> {
    let (offered_core, offered_pre) = release(offered)?;
    let (installed_core, installed_pre) = release(installed)?;
    let length = offered_core.len().max(installed_core.len());
    let digit = |core: &[u64], index: usize| core.get(index).copied().unwrap_or(0);
    let order = (0..length)
        .map(|index| digit(&offered_core, index).cmp(&digit(&installed_core, index)))
        .find(|order| order.is_ne())
        .unwrap_or(Ordering::Equal);
    match (order, offered_pre, installed_pre) {
        (Ordering::Greater, _, _) => Some(true),
        (Ordering::Less, _, _) => Some(false),
        (Ordering::Equal, None, Some(_)) => Some(true),
        (Ordering::Equal, _, None) => Some(false),
        (Ordering::Equal, Some(offered), Some(installed)) => {
            if offered == installed {
                return Some(false);
            }
            let number = |text: &str| {
                let value = text.parse::<u64>().ok()?;
                (value.to_string() == text).then_some(value)
            };
            Some(number(offered)? > number(installed)?)
        }
    }
}

pub fn check(sources: Sources<'_>) -> UpdatesReport {
    let mut updates = Vec::new();
    let mut current = Vec::new();
    let mut parts = vec![unchecked(
        Kind::App,
        APP_ID,
        "Goblins",
        Part::Release,
        Some(sources.app_version),
        APP_RELEASE_NOT_READ,
    )];
    let is_live = sources.registry_source == LIVE_REGISTRY;
    for agent in sources.agents {
        let part = |part, reason: &str| {
            let installed = (part == Part::Adapter).then_some(agent.version.as_str());
            unchecked(Kind::Agent, &agent.id, &agent.name, part, installed, reason)
        };
        match adapter(agent, is_live) {
            AdapterFinding::Update(update) => updates.push(update),
            AdapterFinding::Current => current.push(CurrentPart {
                kind: Kind::Agent,
                id: agent.id.clone(),
                name: agent.name.clone(),
                part: Part::Adapter,
                version: agent.version.clone(),
            }),
            AdapterFinding::Unchecked(reason) => parts.push(part(Part::Adapter, &reason)),
        }
        match program(agent, sources.programs, &mut current) {
            Some(Ok(update)) => updates.push(update),
            Some(Err(unread)) => parts.push(unread),
            None => {}
        }
        parts.push(part(Part::Packages, PACKAGES_NOT_TRACKED));
    }
    let terminal_service = match sources.terminal_service {
        TerminalService::Pinned => None,
        TerminalService::OtherVersion(detail) => Some(format!(
            "Herdr Core answered with a version this app does not use: {detail}"
        )),
        TerminalService::Silent(error) => Some(format!("Herdr Core did not answer: {error}")),
    };
    if let Some(reason) = terminal_service {
        parts.push(unchecked(
            Kind::TerminalService,
            TERMINAL_SERVICE_ID,
            "Herdr Core",
            Part::Program,
            None,
            &reason,
        ));
    }
    UpdatesReport {
        app_version: sources.app_version.to_owned(),
        current,
        checked_at_ms: Some(sources.checked_at_ms),
        updates,
        unchecked: parts,
    }
}

fn program(
    agent: &InstalledAgent,
    programs: &[ProgramReading],
    current: &mut Vec<CurrentPart>,
) -> Option<Result<PendingUpdate, Unchecked>> {
    let unread = |installed: Option<&str>, reason: &str| {
        Some(Err(unchecked(
            Kind::Agent,
            &agent.id,
            &agent.name,
            Part::Program,
            installed,
            reason,
        )))
    };
    let Some(reading) = programs.iter().find(|reading| reading.agent_id == agent.id) else {
        return unread(None, PROGRAM_NOT_READ);
    };
    let program = match &reading.program {
        Ok(program) => program,
        Err(error) => {
            return unread(
                None,
                &format!(
                    "the version of the program this agent's adapter drives could not be read: {error}"
                ),
            );
        }
    };
    match program_finding(program, &agent.version, is_newer) {
        ProgramFinding::SameAsAdapter => None,
        ProgramFinding::Current => {
            if let Some(version) = &program.installed_version {
                current.push(CurrentPart {
                    kind: Kind::Agent,
                    id: agent.id.clone(),
                    name: program.name.clone().unwrap_or_else(|| agent.name.clone()),
                    part: Part::Program,
                    version: version.clone(),
                });
            }
            None
        }
        ProgramFinding::Unchecked(reason) => unread(program.installed_version.as_deref(), &reason),
        ProgramFinding::Update {
            installed,
            offered,
            update_command,
        } => Some(Ok(PendingUpdate {
            kind: Kind::Agent,
            id: agent.id.clone(),
            part: Part::Program,
            name: program.name.clone().unwrap_or_else(|| agent.name.clone()),
            installed_version: installed,
            available_version: offered,
            summary: String::new(),
            state: UpdateState::Elsewhere,
            reason: Some(match update_command {
                Some(command) => format!(
                    "Goblins does not run this program's own update yet; it updates with: {}",
                    command.join(" ")
                ),
                None => PROGRAM_APART.to_owned(),
            }),
            is_restart_required: false,
        })),
    }
}

fn pending(agent: &InstalledAgent, available: &str, state: UpdateState) -> PendingUpdate {
    PendingUpdate {
        kind: Kind::Agent,
        id: agent.id.clone(),
        part: Part::Adapter,
        name: agent.name.clone(),
        installed_version: agent.version.clone(),
        available_version: available.to_owned(),
        summary: String::new(),
        state,
        reason: None,
        is_restart_required: false,
    }
}

pub fn adapter(agent: &InstalledAgent, is_live: bool) -> AdapterFinding {
    if let Some(candidate) = &agent.candidate {
        let (state, reason) = match &candidate.stage {
            CandidateStage::Pending => (UpdateState::Applying, None),
            CandidateStage::WaitingForQuiet { .. } => (UpdateState::Waiting, None),
            CandidateStage::WaitingForSignIn { .. } => {
                (UpdateState::Waiting, Some(NEEDS_SIGN_IN.to_owned()))
            }
        };
        return AdapterFinding::Update(PendingUpdate {
            reason,
            ..pending(agent, &candidate.version, state)
        });
    }
    let Some(offered) = &agent.offered_version else {
        return AdapterFinding::Unchecked(NOT_LISTED.to_owned());
    };
    if !is_live {
        return AdapterFinding::Unchecked(STARTER_REGISTRY.to_owned());
    }
    if *offered == agent.version {
        return AdapterFinding::Current;
    }
    if agent.unproven {
        return AdapterFinding::Unchecked(UNPROVEN.to_owned());
    }
    match is_newer(offered, &agent.version) {
        Some(true) => {}
        Some(false) => {
            return AdapterFinding::Unchecked(format!(
                "the agent registry offers {offered}, which is not newer than the installed version"
            ));
        }
        None => {
            return AdapterFinding::Unchecked(format!(
                "the installed version and the {offered} the agent registry offers could not be compared"
            ));
        }
    }
    let refused = agent.update.as_ref().filter(|record| {
        record.version == *offered
            && matches!(
                record.outcome,
                UpdateOutcome::RolledBack | UpdateOutcome::Returned
            )
    });
    AdapterFinding::Update(match refused {
        Some(record) => PendingUpdate {
            reason: Some(
                record
                    .reason
                    .as_ref()
                    .map(|reason| reason.message.trim())
                    .filter(|message| !message.is_empty())
                    .unwrap_or(DID_NOT_TAKE_OVER)
                    .to_owned(),
            ),
            ..pending(agent, offered, UpdateState::Failed)
        },
        None => pending(agent, offered, UpdateState::Ready),
    })
}

fn applied(agent: &InstalledAgent, is_live: bool) -> Applied {
    let (update, is_adapter_current) = match adapter(agent, is_live) {
        AdapterFinding::Update(update) => (update, false),
        AdapterFinding::Current => (pending(agent, &agent.version, UpdateState::Ready), true),
        AdapterFinding::Unchecked(reason) => (
            PendingUpdate {
                reason: Some(reason),
                ..pending(agent, &agent.version, UpdateState::Ready)
            },
            false,
        ),
    };
    Applied {
        update,
        is_adapter_current,
    }
}

fn valid_operation(operation_id: &str) -> Result<(), AgentError> {
    let is_valid = !operation_id.is_empty()
        && operation_id.len() <= MAX_OPERATION_ID
        && operation_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte));
    if is_valid {
        Ok(())
    } else {
        Err(AgentError::Invalid(
            "operation IDs are 1-96 letters, digits, hyphens, underscores or dots".into(),
        ))
    }
}

fn derived_operation(
    prefix: &str,
    operation_id: &str,
    agent_id: &str,
) -> Result<String, AgentError> {
    valid_operation(operation_id)?;
    let mut digest = Sha256::new();
    digest.update(operation_id.as_bytes());
    digest.update([0]);
    digest.update(agent_id.as_bytes());
    Ok(format!(
        "{prefix}.{}",
        &hex::encode(digest.finalize())[..32]
    ))
}

pub fn part_operation(operation_id: &str, agent_id: &str) -> Result<String, AgentError> {
    derived_operation("all", operation_id, agent_id)
}

pub fn automatic_operation(checked_at_ms: i64, agent_id: &str) -> Result<String, AgentError> {
    derived_operation("auto", &format!("automatic-{checked_at_ms}"), agent_id)
}

pub async fn apply_agent(
    agents: &AgentService,
    agent_id: &str,
    operation_id: &str,
    available_version: Option<&str>,
) -> Result<Applied, AgentError> {
    agents
        .update_offer(agent_id, operation_id, available_version)
        .await?;
    let overview = agents.overview().await?;
    let is_live = overview.registry.source == LIVE_REGISTRY;
    overview
        .agents
        .iter()
        .find(|agent| agent.id == agent_id)
        .map(|agent| applied(agent, is_live))
        .ok_or_else(|| AgentError::NotFound(format!("{agent_id} is not installed")))
}

pub fn ready_for_all(overview: &AgentOverview) -> Vec<PendingUpdate> {
    if overview.registry.source != LIVE_REGISTRY {
        return Vec::new();
    }
    overview
        .agents
        .iter()
        .filter_map(|agent| match adapter(agent, true) {
            AdapterFinding::Update(update) if update.state == UpdateState::Ready => Some(update),
            _ => None,
        })
        .collect()
}

pub async fn apply_all(
    agents: &AgentService,
    operation_id: &str,
    offers: &[PendingUpdate],
) -> Result<Vec<Refused>, AgentError> {
    valid_operation(operation_id)?;
    let mut refused = Vec::new();
    for update in offers.iter().filter(|row| {
        row.kind == Kind::Agent && row.part == Part::Adapter && row.state == UpdateState::Ready
    }) {
        let operation = part_operation(operation_id, &update.id)?;
        if let Err(error) = agents
            .update_offer(&update.id, &operation, Some(&update.available_version))
            .await
        {
            refused.push(Refused {
                update: update.clone(),
                error,
            });
        }
    }
    Ok(refused)
}

fn update_of(kind: Kind) -> UpdateOf {
    match kind {
        Kind::App => UpdateOf::App,
        Kind::Agent => UpdateOf::Agent,
        Kind::Connector => UpdateOf::Connector,
        Kind::TerminalService => UpdateOf::TerminalService,
        Kind::Browser => UpdateOf::Browser,
    }
}

pub fn chosen_automatically(
    report: &UpdatesReport,
    preference: UpdatePreference,
    activity: &Activity,
) -> Vec<PendingUpdate> {
    let pending: Vec<Pending> = report
        .updates
        .iter()
        .map(|update| Pending {
            of: update_of(update.kind),
            id: update.id.clone(),
            is_ready: update.state == UpdateState::Ready && update.part != Part::Program,
        })
        .collect();
    may_apply_now(preference, &pending, activity)
        .into_iter()
        .filter_map(|chosen| {
            report.updates.iter().find(|update| {
                update_of(update.kind) == chosen.of
                    && update.id == chosen.id
                    && update.state == UpdateState::Ready
                    && update.part != Part::Program
            })
        })
        .cloned()
        .collect()
}

pub async fn apply_automatically<Gate, Opened>(
    agents: &AgentService,
    report: &UpdatesReport,
    preference: UpdatePreference,
    mut may_go_on: Gate,
) -> AutomaticPass
where
    Gate: FnMut() -> Opened,
    Opened: Future<Output = Result<(), String>>,
{
    let mut pass = AutomaticPass::default();
    if !preference.is_automatic {
        return pass;
    }
    let checked_at_ms = report.checked_at_ms.unwrap_or_default();
    let activity = match agents.activity().await {
        Ok(activity) => activity,
        Err(error) => {
            pass.stopped = Some(unread_activity(&error));
            return pass;
        }
    };
    for update in chosen_automatically(report, preference, &activity) {
        if update.kind != Kind::Agent {
            pass.refused.push(Refused {
                update,
                error: AgentError::Unsupported(NO_CONNECTORS.into()),
            });
            continue;
        }
        let still_idle = Pending {
            of: UpdateOf::Agent,
            id: update.id.clone(),
            is_ready: true,
        };
        let now = match agents.activity().await {
            Ok(now) => now,
            Err(error) => {
                pass.stopped = Some(unread_activity(&error));
                break;
            }
        };
        if may_apply_now(preference, std::slice::from_ref(&still_idle), &now).is_empty() {
            continue;
        }
        if let Err(reason) = may_go_on().await {
            pass.stopped = Some(reason);
            break;
        }
        let applying = match automatic_operation(checked_at_ms, &update.id) {
            Ok(operation) => {
                apply_agent(
                    agents,
                    &update.id,
                    &operation,
                    Some(&update.available_version),
                )
                .await
            }
            Err(error) => Err(error),
        };
        match applying {
            Ok(applied) => pass.applied.push(applied),
            Err(error) => pass.refused.push(Refused { update, error }),
        }
    }
    pass
}

fn unread_activity(error: &AgentError) -> String {
    format!("which agents are in a turn could not be read: {error}")
}

pub fn note_refusals(report: &mut UpdatesReport, refused: Vec<Refused>) {
    for Refused { update, error } in refused {
        report.updates.retain(|row| {
            !(row.kind == update.kind && row.id == update.id && row.part == update.part)
        });
        match error {
            AgentError::Conflict(reason) => {
                report.unchecked.retain(|part| {
                    !(part.kind == Kind::Agent
                        && part.id == update.id
                        && part.part == Part::Adapter)
                });
                report.unchecked.push(unchecked(
                    Kind::Agent,
                    &update.id,
                    &update.name,
                    Part::Adapter,
                    Some(&update.installed_version),
                    &reason,
                ));
            }
            error => report.updates.push(PendingUpdate {
                state: UpdateState::Failed,
                reason: Some(error.to_string()),
                ..update
            }),
        }
    }
}

#[derive(Clone, Default)]
pub struct AutomaticRefusals(Arc<Mutex<Vec<PendingUpdate>>>);

impl AutomaticRefusals {
    pub fn record(&self, pass: &AutomaticPass) {
        let refused = pass
            .refused
            .iter()
            .map(|Refused { update, error }| PendingUpdate {
                state: UpdateState::Failed,
                reason: Some(format!("{NOT_BY_ITSELF}: {error}")),
                ..update.clone()
            })
            .collect();
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = refused;
    }

    pub fn note(&self, report: &mut UpdatesReport) {
        let mut refused = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        refused.retain(|failed| {
            let row = report.updates.iter_mut().find(|row| {
                row.kind == failed.kind
                    && row.id == failed.id
                    && row.part == failed.part
                    && row.installed_version == failed.installed_version
                    && row.available_version == failed.available_version
            });
            match row {
                Some(row) if row.state == UpdateState::Ready => {
                    row.state = UpdateState::Failed;
                    row.reason.clone_from(&failed.reason);
                    true
                }
                Some(_) => true,
                None => false,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        agents::{
            AgentFailure, AgentProgram, AgentState, Candidate, FailureCategory, ProgramSource,
            RegistrySource, Stage, UpdateRecord,
        },
        harness::SandboxStatus,
    };

    fn agent(version: &str, offered: Option<&str>) -> InstalledAgent {
        InstalledAgent {
            id: "codex".into(),
            name: "Codex".into(),
            description: None,
            state: AgentState::Ready,
            version: version.into(),
            offered_version: offered.map(str::to_owned),
            update_available: offered.is_some_and(|offered| offered != version),
            reason: None,
            sign_in: None,
            previous_version: None,
            stage: Stage::Ready,
            candidate: None,
            update: None,
            report: None,
            probed_at_ms: None,
            unproven: false,
        }
    }

    fn report(agents: &[InstalledAgent], registry: &str, herdr: TerminalService) -> UpdatesReport {
        with_programs(agents, &[], registry, herdr)
    }

    fn with_programs(
        agents: &[InstalledAgent],
        programs: &[ProgramReading],
        registry: &str,
        herdr: TerminalService,
    ) -> UpdatesReport {
        check(Sources {
            app_version: "2.0.0",
            agents,
            programs,
            registry_source: registry,
            terminal_service: herdr,
            checked_at_ms: 42,
        })
    }

    fn reading(
        source: ProgramSource,
        installed: Option<&str>,
        offered: Option<&str>,
    ) -> ProgramReading {
        ProgramReading {
            agent_id: "codex".into(),
            program: Ok(AgentProgram {
                agent_id: "codex".into(),
                name: Some("Codex CLI".into()),
                source,
                adapter_version: "1.0.0".into(),
                installed_version: installed.map(str::to_owned),
                installed_unread: installed.is_none().then(|| "not on the path".to_owned()),
                offered_version: offered.map(str::to_owned),
                offered_unread: offered.is_none().then(|| "registry offline".to_owned()),
                update_command: None,
                read_at_ms: 40,
            }),
        }
    }

    fn row(id: &str, part: Part, state: UpdateState) -> PendingUpdate {
        PendingUpdate {
            id: id.into(),
            part,
            state,
            ..pending(&agent("1.0.0", Some("1.1.0")), "1.1.0", state)
        }
    }

    fn with_rows(updates: Vec<PendingUpdate>) -> UpdatesReport {
        UpdatesReport {
            app_version: "2.0.0".into(),
            checked_at_ms: Some(42),
            updates,
            current: Vec::new(),
            unchecked: Vec::new(),
        }
    }

    fn ids(updates: &[PendingUpdate]) -> Vec<(&str, Part)> {
        updates
            .iter()
            .map(|update| (update.id.as_str(), update.part))
            .collect()
    }

    fn update_of(agent: &InstalledAgent) -> PendingUpdate {
        match adapter(agent, true) {
            AdapterFinding::Update(update) => update,
            other => panic!("{other:?}"),
        }
    }

    fn parts_of<'a>(report: &'a UpdatesReport, id: &str) -> Vec<(Part, Option<&'a str>)> {
        report
            .unchecked
            .iter()
            .filter(|part| part.id == id)
            .map(|part| (part.part, part.installed_version.as_deref()))
            .collect()
    }

    #[test]
    fn a_current_adapter_never_makes_its_agent_current() {
        let checked = report(
            &[agent("1.0.0", Some("1.0.0"))],
            "live",
            TerminalService::Pinned,
        );

        assert!(checked.updates.is_empty());
        assert_eq!(
            parts_of(&checked, "codex"),
            [(Part::Program, None), (Part::Packages, None)]
        );
        assert_eq!(checked.checked_at_ms, Some(42));
        assert_eq!(parts_of(&checked, APP_ID), [(Part::Release, Some("2.0.0"))]);
        assert!(
            checked
                .unchecked
                .iter()
                .all(|part| matches!(part.kind, Kind::Agent | Kind::App))
        );
    }

    #[test]
    fn a_newer_adapter_is_one_ready_update_with_both_versions() {
        let checked = report(
            &[agent("1.0.0", Some("1.1.0"))],
            "live",
            TerminalService::Pinned,
        );

        assert_eq!(
            checked.updates,
            [PendingUpdate {
                kind: Kind::Agent,
                id: "codex".into(),
                part: Part::Adapter,
                name: "Codex".into(),
                installed_version: "1.0.0".into(),
                available_version: "1.1.0".into(),
                summary: String::new(),
                state: UpdateState::Ready,
                reason: None,
                is_restart_required: false,
            }]
        );
    }

    #[test]
    fn an_adapter_the_registry_cannot_vouch_for_is_listed_as_unchecked() {
        let unlisted = report(&[agent("1.0.0", None)], "live", TerminalService::Pinned);
        let starter = report(
            &[agent("1.0.0", Some("1.0.0"))],
            "starter",
            TerminalService::Pinned,
        );

        for checked in [unlisted, starter] {
            assert!(checked.updates.is_empty());
            assert_eq!(
                parts_of(&checked, "codex")[0],
                (Part::Adapter, Some("1.0.0"))
            );
        }
    }

    #[test]
    fn an_update_in_flight_reads_as_applying_or_waiting_and_a_sign_in_is_not_a_failure() {
        let stages = [
            (CandidateStage::Pending, UpdateState::Applying, None),
            (
                CandidateStage::WaitingForQuiet {
                    waiting_for: vec!["chat-1".into()],
                },
                UpdateState::Waiting,
                None,
            ),
            (
                CandidateStage::WaitingForSignIn {
                    reason: AgentFailure::new(FailureCategory::NotSignedIn, "sign in"),
                },
                UpdateState::Waiting,
                Some(NEEDS_SIGN_IN.to_owned()),
            ),
        ];
        for (stage, state, reason) in stages {
            let mut waiting = agent("1.0.0", Some("1.0.0"));
            waiting.candidate = Some(Candidate {
                version: "1.1.0".into(),
                stage,
            });

            let update = update_of(&waiting);

            assert_eq!(update.available_version, "1.1.0");
            assert_eq!((update.state, update.reason), (state, reason));
        }
    }

    #[test]
    fn a_rolled_back_or_returned_version_is_failed_with_its_reason_until_another_is_offered() {
        for outcome in [UpdateOutcome::RolledBack, UpdateOutcome::Returned] {
            let mut refused = agent("1.0.0", Some("1.1.0"));
            refused.update = Some(UpdateRecord {
                version: "1.1.0".into(),
                from_version: "1.0.0".into(),
                outcome,
                reason: Some(AgentFailure::new(
                    FailureCategory::Crashed,
                    "exited at start",
                )),
                at_ms: 1,
            });
            let mut newer = refused.clone();
            newer.offered_version = Some("1.2.0".into());

            let failed = update_of(&refused);
            let offered = update_of(&newer);

            assert_eq!(failed.state, UpdateState::Failed);
            assert_eq!(failed.reason.as_deref(), Some("exited at start"));
            assert_eq!((offered.state, offered.reason), (UpdateState::Ready, None));
        }
    }

    #[test]
    fn herdr_core_on_another_version_or_silent_is_unchecked_with_the_reason() {
        let moved = report(
            &[],
            "live",
            TerminalService::OtherVersion("got version 0.0.1".into()),
        );
        let silent = report(&[], "live", TerminalService::Silent("no reply".into()));
        let pinned = report(&[], "live", TerminalService::Pinned);

        let reason = |checked: &UpdatesReport| {
            checked
                .unchecked
                .iter()
                .find(|part| part.id == TERMINAL_SERVICE_ID)
                .map(|part| part.reason.clone())
        };
        for checked in [&moved, &silent, &pinned] {
            assert!(checked.updates.is_empty());
        }
        let moved = reason(&moved).unwrap();
        assert!(
            moved.contains("answered with a version this app does not use")
                && moved.contains("0.0.1"),
            "{moved}"
        );
        assert!(reason(&silent).unwrap().contains("no reply"));
        assert_eq!(reason(&pinned), None);
    }

    #[test]
    fn the_starter_registry_never_offers_an_update_even_when_its_version_differs() {
        for offered in ["0.9.0", "1.1.0"] {
            let checked = report(
                &[agent("1.0.0", Some(offered))],
                "starter",
                TerminalService::Pinned,
            );

            assert!(checked.updates.is_empty(), "{offered}");
            let adapter = &checked.unchecked[1];
            assert_eq!(
                (adapter.id.as_str(), adapter.part, adapter.reason.as_str()),
                ("codex", Part::Adapter, STARTER_REGISTRY)
            );
        }
    }

    #[test]
    fn only_a_newer_offer_is_ready_and_an_older_or_unreadable_one_is_unchecked() {
        let newer = report(
            &[agent("1.9.0", Some("1.10.0"))],
            "live",
            TerminalService::Pinned,
        );
        assert_eq!(newer.updates[0].available_version, "1.10.0");
        for (installed, offered) in [
            ("1.2.0", "1.1.9"),
            ("1.0.0", "1.0.0-beta.1"),
            ("1.0", "next"),
        ] {
            let checked = report(
                &[agent(installed, Some(offered))],
                "live",
                TerminalService::Pinned,
            );

            assert!(checked.updates.is_empty(), "{offered}");
            assert_eq!(
                parts_of(&checked, "codex")[0],
                (Part::Adapter, Some(installed))
            );
        }
    }

    #[test]
    fn versions_compare_by_number_with_a_release_after_its_prerelease() {
        assert_eq!(is_newer("1.10.0", "1.9.9"), Some(true));
        assert_eq!(is_newer("2.0", "1.99.99"), Some(true));
        assert_eq!(is_newer("1.0.0", "1.0"), Some(false));
        assert_eq!(is_newer("1.0.0", "1.0.0-rc.1"), Some(true));
        assert_eq!(is_newer("1.0.0-rc.1", "1.0.0"), Some(false));
        assert_eq!(is_newer("1.0.1+build", "1.0.0"), Some(true));
        assert_eq!(is_newer("1.0.0-rc.2", "1.0.0-rc.1"), None);
        assert_eq!(is_newer("2.0.0-4", "2.0.0-3"), Some(true));
        assert_eq!(is_newer("2.0.0-10", "2.0.0-9"), Some(true));
        assert_eq!(is_newer("2.0.0-3", "2.0.0-4"), Some(false));
        assert_eq!(is_newer("latest", "1.0.0"), None);
        assert_eq!(is_newer("1..0", "1.0.0"), None);
    }

    #[test]
    fn an_unproven_install_is_unchecked_rather_than_ready() {
        let mut unproven = agent("1.0.0", Some("1.1.0"));
        unproven.unproven = true;

        let checked = report(&[unproven], "live", TerminalService::Pinned);

        assert!(checked.updates.is_empty());
        assert_eq!(checked.unchecked[1].reason, UNPROVEN);
    }

    #[test]
    fn apply_all_takes_only_ready_updates_from_a_live_registry() {
        let mut failed = agent("1.0.0", Some("1.1.0"));
        failed.id = "failed".into();
        failed.update = Some(UpdateRecord {
            version: "1.1.0".into(),
            from_version: "1.0.0".into(),
            outcome: UpdateOutcome::RolledBack,
            reason: None,
            at_ms: 1,
        });
        let mut waiting = agent("1.0.0", Some("1.1.0"));
        waiting.id = "waiting".into();
        waiting.candidate = Some(Candidate {
            version: "1.1.0".into(),
            stage: CandidateStage::Pending,
        });
        let agents = vec![agent("1.0.0", Some("1.1.0")), failed, waiting];
        let overview = |source| AgentOverview {
            agents: agents.clone(),
            available: Vec::new(),
            registry: RegistrySource { source },
            sandbox: SandboxStatus::Ready,
        };

        let live: Vec<String> = ready_for_all(&overview("live"))
            .into_iter()
            .map(|update| update.id)
            .collect();

        assert_eq!(live, ["codex"]);
        assert!(ready_for_all(&overview("starter")).is_empty());
    }

    #[test]
    fn an_automatic_refusal_shows_on_its_row_until_the_update_is_gone_or_the_next_pass_clears_it() {
        let checked = report(
            &[agent("1.0.0", Some("1.1.0"))],
            "live",
            TerminalService::Pinned,
        );
        let ready = checked.updates[0].clone();
        let refusals = AutomaticRefusals::default();
        refusals.record(&AutomaticPass {
            refused: vec![Refused {
                update: ready,
                error: AgentError::Failed("the probe crashed".into()),
            }],
            ..AutomaticPass::default()
        });

        let mut shown = checked.clone();
        refusals.note(&mut shown);
        let mut applied_by_hand = report(
            &[agent("1.1.0", Some("1.1.0"))],
            "live",
            TerminalService::Pinned,
        );
        refusals.note(&mut applied_by_hand);
        let mut offered_again = checked.clone();
        refusals.note(&mut offered_again);

        assert_eq!(shown.updates[0].state, UpdateState::Failed);
        assert_eq!(
            shown.updates[0].reason.as_deref(),
            Some("Not updated by itself: the probe crashed")
        );
        assert!(
            applied_by_hand
                .updates
                .iter()
                .all(|row| row.state != UpdateState::Failed)
        );
        assert_eq!(offered_again, checked);
    }

    #[test]
    fn a_pass_that_refuses_nothing_clears_what_the_last_one_refused() {
        let checked = report(
            &[agent("1.0.0", Some("1.1.0"))],
            "live",
            TerminalService::Pinned,
        );
        let refusals = AutomaticRefusals::default();
        refusals.record(&AutomaticPass {
            refused: vec![Refused {
                update: checked.updates[0].clone(),
                error: AgentError::Failed("the probe crashed".into()),
            }],
            ..AutomaticPass::default()
        });
        refusals.record(&AutomaticPass::default());

        let mut shown = checked.clone();
        refusals.note(&mut shown);

        assert_eq!(shown, checked);
    }

    #[test]
    fn a_refused_agent_is_failed_with_its_reason_or_unchecked_when_it_cannot_be_updated() {
        let mut checked = report(
            &[agent("1.0.0", Some("1.1.0"))],
            "live",
            TerminalService::Pinned,
        );
        let ready = checked.updates[0].clone();
        let mut other = ready.clone();
        other.id = "claude".into();

        note_refusals(
            &mut checked,
            vec![
                Refused {
                    update: ready,
                    error: AgentError::Conflict("no proven version".into()),
                },
                Refused {
                    update: other,
                    error: AgentError::Failed("the probe crashed".into()),
                },
            ],
        );

        assert_eq!(checked.updates.len(), 1);
        assert_eq!(checked.updates[0].id, "claude");
        assert_eq!(checked.updates[0].state, UpdateState::Failed);
        assert_eq!(
            checked.updates[0].reason.as_deref(),
            Some("the probe crashed")
        );
        let adapter = checked
            .unchecked
            .iter()
            .find(|part| part.id == "codex" && part.part == Part::Adapter)
            .unwrap();
        assert_eq!(adapter.reason, "no proven version");
        assert_eq!(adapter.installed_version.as_deref(), Some("1.0.0"));
    }

    #[test]
    fn is_adapter_current_needs_a_live_registry() {
        let same = agent("1.0.0", Some("1.0.0"));

        assert!(applied(&same, true).is_adapter_current);
        assert!(!applied(&same, false).is_adapter_current);
        assert!(!applied(&agent("1.0.0", Some("1.1.0")), true).is_adapter_current);
    }

    #[test]
    fn a_program_behind_its_offer_is_listed_beside_a_current_adapter_with_both_versions() {
        let checked = with_programs(
            &[agent("1.0.0", Some("1.0.0"))],
            &[reading(
                ProgramSource::Package,
                Some("0.172.0"),
                Some("0.177.1"),
            )],
            "live",
            TerminalService::Pinned,
        );

        assert_eq!(ids(&checked.updates), [("codex", Part::Program)]);
        let program = &checked.updates[0];
        assert_eq!(program.name, "Codex CLI");
        assert_eq!(
            (
                program.installed_version.as_str(),
                program.available_version.as_str()
            ),
            ("0.172.0", "0.177.1")
        );
        assert_eq!(program.state, UpdateState::Elsewhere);
        assert_eq!(program.reason.as_deref(), Some(PROGRAM_APART));
        assert_eq!(parts_of(&checked, "codex"), [(Part::Packages, None)]);
    }

    #[test]
    fn a_program_and_its_adapter_both_behind_are_two_rows_and_only_the_adapter_is_ready() {
        let checked = with_programs(
            &[agent("1.0.0", Some("1.1.0"))],
            &[reading(
                ProgramSource::Bundled,
                Some("2.1.0"),
                Some("2.2.0"),
            )],
            "live",
            TerminalService::Pinned,
        );

        assert_eq!(
            ids(&checked.updates),
            [("codex", Part::Adapter), ("codex", Part::Program)]
        );
        assert_eq!(
            checked
                .updates
                .iter()
                .map(|update| update.state)
                .collect::<Vec<_>>(),
            [UpdateState::Ready, UpdateState::Elsewhere]
        );
    }

    #[test]
    fn an_owner_program_names_the_command_that_updates_it() {
        let mut owned = reading(ProgramSource::Owner, Some("1.8.0"), Some("1.9.1"));
        if let Ok(program) = &mut owned.program {
            program.update_command = Some(vec!["pi".into(), "update".into()]);
        }

        let checked = with_programs(
            &[agent("1.0.0", Some("1.0.0"))],
            &[owned],
            "live",
            TerminalService::Pinned,
        );

        let reason = checked.updates[0].reason.clone().unwrap();
        assert!(reason.ends_with(": pi update"), "{reason}");
    }

    #[test]
    fn a_current_program_or_one_that_is_its_adapter_adds_no_row() {
        for source in [ProgramSource::Package, ProgramSource::Adapter] {
            let checked = with_programs(
                &[agent("1.0.0", Some("1.0.0"))],
                &[reading(source, Some("0.177.1"), Some("0.177.1"))],
                "live",
                TerminalService::Pinned,
            );

            assert!(checked.updates.is_empty(), "{source:?}");
            assert_eq!(checked.current[0].part, Part::Adapter);
            assert_eq!(checked.current[0].version, "1.0.0");
            if source == ProgramSource::Package {
                assert_eq!(checked.current[1].part, Part::Program);
                assert_eq!(checked.current[1].version, "0.177.1");
            } else {
                assert_eq!(checked.current.len(), 1);
            }
            assert_eq!(parts_of(&checked, "codex"), [(Part::Packages, None)]);
        }
    }

    #[test]
    fn a_program_unread_or_unreadable_is_unchecked_with_its_reason_and_installed_version() {
        let failed = ProgramReading {
            agent_id: "codex".into(),
            program: Err("codex is not installed".into()),
        };
        let offline = reading(ProgramSource::Package, Some("0.172.0"), None);

        let failed = with_programs(
            &[agent("1.0.0", Some("1.0.0"))],
            &[failed],
            "live",
            TerminalService::Pinned,
        );
        let offline = with_programs(
            &[agent("1.0.0", Some("1.0.0"))],
            &[offline],
            "live",
            TerminalService::Pinned,
        );

        let program = |checked: &UpdatesReport| {
            checked
                .unchecked
                .iter()
                .find(|part| part.id == "codex" && part.part == Part::Program)
                .cloned()
                .unwrap()
        };
        assert!(failed.updates.is_empty() && offline.updates.is_empty());
        assert!(program(&failed).reason.ends_with("codex is not installed"));
        assert_eq!(program(&failed).installed_version, None);
        assert_eq!(program(&offline).reason, "registry offline");
        assert_eq!(
            program(&offline).installed_version.as_deref(),
            Some("0.172.0")
        );
    }

    #[test]
    fn a_program_read_beside_another_adapter_version_is_unchecked() {
        let checked = with_programs(
            &[agent("1.1.0", Some("1.1.0"))],
            &[reading(
                ProgramSource::Package,
                Some("0.172.0"),
                Some("0.177.1"),
            )],
            "live",
            TerminalService::Pinned,
        );

        assert!(checked.updates.is_empty());
        assert_eq!(
            parts_of(&checked, "codex"),
            [(Part::Program, Some("0.172.0")), (Part::Packages, None)]
        );
    }

    #[test]
    fn only_a_ready_adapter_of_an_idle_agent_is_chosen_automatically() {
        let report = with_rows(vec![
            row("codex", Part::Adapter, UpdateState::Ready),
            row("claude", Part::Adapter, UpdateState::Ready),
            row("pi", Part::Program, UpdateState::Ready),
            row("gemini", Part::Adapter, UpdateState::Failed),
            row("opencode", Part::Adapter, UpdateState::Waiting),
            PendingUpdate {
                kind: Kind::App,
                part: Part::Release,
                ..row(APP_ID, Part::Release, UpdateState::Ready)
            },
        ]);
        let busy = Activity {
            agents_in_a_turn: ["claude".to_owned()].into(),
        };
        let on = UpdatePreference { is_automatic: true };

        let chosen = chosen_automatically(&report, on, &busy);
        let idle = chosen_automatically(&report, on, &Activity::default());
        let off = chosen_automatically(&report, UpdatePreference::default(), &Activity::default());

        assert_eq!(ids(&chosen), [("codex", Part::Adapter)]);
        assert_eq!(
            ids(&idle),
            [("codex", Part::Adapter), ("claude", Part::Adapter)]
        );
        assert!(off.is_empty());
    }

    #[test]
    fn an_agent_with_a_program_row_is_still_chosen_by_its_adapter_row_alone() {
        let report = with_rows(vec![
            row("codex", Part::Program, UpdateState::Elsewhere),
            row("codex", Part::Adapter, UpdateState::Ready),
        ]);

        let chosen = chosen_automatically(
            &report,
            UpdatePreference { is_automatic: true },
            &Activity::default(),
        );

        assert_eq!(ids(&chosen), [("codex", Part::Adapter)]);
    }

    #[test]
    fn a_refused_adapter_leaves_the_program_row_of_the_same_agent() {
        let mut report = with_rows(vec![
            row("codex", Part::Adapter, UpdateState::Ready),
            row("codex", Part::Program, UpdateState::Elsewhere),
        ]);

        note_refusals(
            &mut report,
            vec![Refused {
                update: row("codex", Part::Adapter, UpdateState::Ready),
                error: AgentError::Failed("the probe crashed".into()),
            }],
        );

        assert_eq!(
            ids(&report.updates),
            [("codex", Part::Program), ("codex", Part::Adapter)]
        );
        assert_eq!(report.updates[1].state, UpdateState::Failed);
    }

    #[test]
    fn a_refusal_takes_only_the_row_of_its_own_kind() {
        let connector = PendingUpdate {
            kind: Kind::Connector,
            ..row("codex", Part::Program, UpdateState::Ready)
        };
        let mut report = with_rows(vec![
            row("codex", Part::Program, UpdateState::Elsewhere),
            connector.clone(),
        ]);

        note_refusals(
            &mut report,
            vec![Refused {
                update: connector,
                error: AgentError::Unsupported(NO_CONNECTORS.into()),
            }],
        );

        assert_eq!(
            report
                .updates
                .iter()
                .map(|update| (update.kind, update.state))
                .collect::<Vec<_>>(),
            [
                (Kind::Agent, UpdateState::Elsewhere),
                (Kind::Connector, UpdateState::Failed)
            ]
        );
    }

    #[test]
    fn a_program_row_says_goblins_does_not_apply_it() {
        let checked = with_programs(
            &[agent("1.0.0", Some("1.0.0"))],
            &[reading(
                ProgramSource::Package,
                Some("0.172.0"),
                Some("0.177.1"),
            )],
            "live",
            TerminalService::Pinned,
        );

        let encoded = serde_json::to_value(&checked.updates[0]).unwrap();

        assert_eq!(
            (&encoded["part"], &encoded["state"]),
            (
                &serde_json::json!("program"),
                &serde_json::json!("elsewhere")
            )
        );
    }

    #[test]
    fn each_automatic_check_gives_each_agent_its_own_operation_apart_from_a_press() {
        let first = automatic_operation(42, "codex").unwrap();

        assert_eq!(first, automatic_operation(42, "codex").unwrap());
        assert_ne!(first, automatic_operation(43, "codex").unwrap());
        assert_ne!(first, automatic_operation(42, "claude").unwrap());
        assert_ne!(first, part_operation("automatic-42", "codex").unwrap());
        assert!(first.starts_with("auto.") && first.len() <= MAX_OPERATION_ID);
    }

    #[test]
    fn an_apply_all_press_gives_each_agent_its_own_repeatable_operation() {
        let first = part_operation("press-1", "codex").unwrap();

        assert_eq!(first, part_operation("press-1", "codex").unwrap());
        assert_ne!(first, part_operation("press-1", "claude-code").unwrap());
        assert_ne!(first, part_operation("press-2", "codex").unwrap());
        assert!(first.len() <= MAX_OPERATION_ID);
        assert!(part_operation("", "codex").is_err());
        assert!(part_operation("a/b", "codex").is_err());
    }
}
