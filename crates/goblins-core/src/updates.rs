use crate::{
    agents::{
        AgentError, AgentOverview, AgentService, CandidateStage, InstalledAgent, UpdateOutcome,
    },
    browser::PINNED_CHROMIUM,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;

pub const APP_ID: &str = "goblins";
pub const TERMINAL_SERVICE_ID: &str = "herdr_core";
const LIVE_REGISTRY: &str = "live";
const MAX_OPERATION_ID: usize = 96;
const APP_RELEASE_NOT_READ: &str =
    "the signed release manifest is read by the desktop updater, which this build does not run yet";
const PROGRAM_NOT_TRACKED: &str =
    "Goblins does not yet track the program this agent's adapter drives apart from the adapter";
const PACKAGES_NOT_TRACKED: &str =
    "Goblins does not yet track this agent's own packages and model lists";
const NOT_LISTED: &str = "the agent registry no longer lists this agent";
const STARTER_REGISTRY: &str = "the agent registry could not be fetched, so the adapter was compared only with the copy of the registry this build carries";
const NO_CONNECTORS: &str = "Goblins installs no connector yet, so none is checked";
const NEEDS_SIGN_IN: &str = "the new version needs a sign-in before it takes over";
const DID_NOT_TAKE_OVER: &str = "the new version did not pass its check";
const UNPROVEN: &str = "the installed version has not passed its check yet, so it cannot be updated until it is signed in or installed again";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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
pub struct UpdatesReport {
    pub app_version: String,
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
    pub registry_source: &'a str,
    pub terminal_service: TerminalService,
    pub checked_at_ms: i64,
}

#[derive(Debug)]
pub struct Refused {
    pub update: PendingUpdate,
    pub error: AgentError,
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
            (offered == installed).then_some(false)
        }
    }
}

pub fn check(sources: Sources<'_>) -> UpdatesReport {
    let mut updates = Vec::new();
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
            AdapterFinding::Current => {}
            AdapterFinding::Unchecked(reason) => parts.push(part(Part::Adapter, &reason)),
        }
        parts.push(part(Part::Program, PROGRAM_NOT_TRACKED));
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
    parts.push(unchecked(
        Kind::Connector,
        "connectors",
        "Connectors",
        Part::Program,
        None,
        NO_CONNECTORS,
    ));
    parts.push(unchecked(
        Kind::Browser,
        "browser",
        "Browser",
        Part::Program,
        None,
        &format!(
            "Goblins pins Chromium {} and changes it with engine releases",
            PINNED_CHROMIUM.version
        ),
    ));
    UpdatesReport {
        app_version: sources.app_version.to_owned(),
        checked_at_ms: Some(sources.checked_at_ms),
        updates,
        unchecked: parts,
    }
}

fn pending(agent: &InstalledAgent, available: &str, state: UpdateState) -> PendingUpdate {
    PendingUpdate {
        kind: Kind::Agent,
        id: agent.id.clone(),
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

pub fn part_operation(operation_id: &str, agent_id: &str) -> Result<String, AgentError> {
    valid_operation(operation_id)?;
    let mut digest = Sha256::new();
    digest.update(operation_id.as_bytes());
    digest.update([0]);
    digest.update(agent_id.as_bytes());
    Ok(format!("all.{}", &hex::encode(digest.finalize())[..32]))
}

pub async fn apply_agent(
    agents: &AgentService,
    agent_id: &str,
    operation_id: &str,
) -> Result<Applied, AgentError> {
    agents.update(agent_id, operation_id).await?;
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
) -> Result<Vec<Refused>, AgentError> {
    valid_operation(operation_id)?;
    let overview = agents.overview().await?;
    let mut refused = Vec::new();
    for update in ready_for_all(&overview) {
        let operation = part_operation(operation_id, &update.id)?;
        if let Err(error) = agents.update(&update.id, &operation).await {
            refused.push(Refused { update, error });
        }
    }
    Ok(refused)
}

pub fn note_refusals(report: &mut UpdatesReport, refused: Vec<Refused>) {
    for Refused { update, error } in refused {
        report.updates.retain(|row| row.id != update.id);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        agents::{
            AgentFailure, AgentState, Candidate, FailureCategory, RegistrySource, Stage,
            UpdateRecord,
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
        check(Sources {
            app_version: "2.0.0",
            agents,
            registry_source: registry,
            terminal_service: herdr,
            checked_at_ms: 42,
        })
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
        for kind in [Kind::Connector, Kind::Browser] {
            assert!(checked.unchecked.iter().any(|part| part.kind == kind));
        }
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
