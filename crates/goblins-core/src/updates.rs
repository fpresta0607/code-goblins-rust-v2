use crate::{
    agents::{AgentError, AgentService, CandidateStage, InstalledAgent, UpdateOutcome},
    browser::CHROMIUM_VARIABLE,
    herdr::PINNED_VERSION,
};
use serde::Serialize;
use sha2::{Digest, Sha256};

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
    pub is_current: bool,
}

pub struct Sources<'a> {
    pub app_version: &'a str,
    pub agents: &'a [InstalledAgent],
    pub registry_source: &'a str,
    pub terminal_service: Result<String, String>,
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
        let part = |part, reason| {
            let installed = (part == Part::Adapter).then_some(agent.version.as_str());
            unchecked(Kind::Agent, &agent.id, &agent.name, part, installed, reason)
        };
        match agent_update(agent) {
            Some(update) => updates.push(update),
            None if agent.offered_version.is_none() => parts.push(part(Part::Adapter, NOT_LISTED)),
            None if !is_live => parts.push(part(Part::Adapter, STARTER_REGISTRY)),
            None => {}
        }
        parts.push(part(Part::Program, PROGRAM_NOT_TRACKED));
        parts.push(part(Part::Packages, PACKAGES_NOT_TRACKED));
    }
    match sources.terminal_service {
        Ok(version) if version == PINNED_VERSION => {}
        Ok(version) => updates.push(PendingUpdate {
            kind: Kind::TerminalService,
            id: TERMINAL_SERVICE_ID.to_owned(),
            name: "Herdr Core".to_owned(),
            installed_version: version,
            available_version: PINNED_VERSION.to_owned(),
            summary: String::new(),
            state: UpdateState::Ready,
            reason: None,
            is_restart_required: true,
        }),
        Err(error) => parts.push(unchecked(
            Kind::TerminalService,
            TERMINAL_SERVICE_ID,
            "Herdr Core",
            Part::Program,
            None,
            &format!("Herdr Core did not answer: {error}"),
        )),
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
            "Goblins installs no browser, and the one {CHROMIUM_VARIABLE} names is not checked"
        ),
    ));
    UpdatesReport {
        app_version: sources.app_version.to_owned(),
        checked_at_ms: None,
        updates,
        unchecked: parts,
    }
}

pub fn agent_update(agent: &InstalledAgent) -> Option<PendingUpdate> {
    let (available, state, reason) = match &agent.candidate {
        Some(candidate) => match &candidate.stage {
            CandidateStage::Pending => (candidate.version.clone(), UpdateState::Applying, None),
            CandidateStage::WaitingForQuiet { .. } => {
                (candidate.version.clone(), UpdateState::Waiting, None)
            }
            CandidateStage::WaitingForSignIn { .. } => (
                candidate.version.clone(),
                UpdateState::Waiting,
                Some(NEEDS_SIGN_IN.to_owned()),
            ),
        },
        None => {
            let offered = agent
                .offered_version
                .as_ref()
                .filter(|offered| **offered != agent.version)?;
            let refused = agent.update.as_ref().filter(|record| {
                record.version == *offered
                    && matches!(
                        record.outcome,
                        UpdateOutcome::RolledBack | UpdateOutcome::Returned
                    )
            });
            match refused {
                Some(record) => (
                    offered.clone(),
                    UpdateState::Failed,
                    Some(
                        record
                            .reason
                            .as_ref()
                            .map(|reason| reason.message.trim())
                            .filter(|message| !message.is_empty())
                            .unwrap_or(DID_NOT_TAKE_OVER)
                            .to_owned(),
                    ),
                ),
                None => (offered.clone(), UpdateState::Ready, None),
            }
        }
    };
    Some(PendingUpdate {
        kind: Kind::Agent,
        id: agent.id.clone(),
        name: agent.name.clone(),
        installed_version: agent.version.clone(),
        available_version: available,
        summary: String::new(),
        state,
        reason,
        is_restart_required: false,
    })
}

fn applied(agent: &InstalledAgent) -> Applied {
    match agent_update(agent) {
        Some(update) => Applied {
            update,
            is_current: false,
        },
        None => Applied {
            update: PendingUpdate {
                kind: Kind::Agent,
                id: agent.id.clone(),
                name: agent.name.clone(),
                installed_version: agent.version.clone(),
                available_version: agent.version.clone(),
                summary: String::new(),
                state: UpdateState::Ready,
                reason: None,
                is_restart_required: false,
            },
            is_current: true,
        },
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
    overview
        .agents
        .iter()
        .find(|agent| agent.id == agent_id)
        .map(applied)
        .ok_or_else(|| AgentError::NotFound(format!("{agent_id} is not installed")))
}

pub async fn apply_all(agents: &AgentService, operation_id: &str) -> Result<(), AgentError> {
    valid_operation(operation_id)?;
    let overview = agents.overview().await?;
    let applicable: Vec<String> = overview
        .agents
        .iter()
        .filter_map(agent_update)
        .filter(|update| matches!(update.state, UpdateState::Ready | UpdateState::Failed))
        .map(|update| update.id)
        .collect();
    for agent_id in applicable {
        let operation = part_operation(operation_id, &agent_id)?;
        agents.update(&agent_id, &operation).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{
        AgentFailure, AgentState, Candidate, FailureCategory, Stage, UpdateRecord,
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
        }
    }

    fn report(
        agents: &[InstalledAgent],
        registry: &str,
        herdr: Result<&str, &str>,
    ) -> UpdatesReport {
        check(Sources {
            app_version: "2.0.0",
            agents,
            registry_source: registry,
            terminal_service: herdr.map(str::to_owned).map_err(str::to_owned),
        })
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
        let checked = report(&[agent("1.0.0", Some("1.0.0"))], "live", Ok(PINNED_VERSION));

        assert!(checked.updates.is_empty());
        assert_eq!(
            parts_of(&checked, "codex"),
            [(Part::Program, None), (Part::Packages, None)]
        );
        assert_eq!(checked.checked_at_ms, None);
        assert_eq!(parts_of(&checked, APP_ID), [(Part::Release, Some("2.0.0"))]);
        for kind in [Kind::Connector, Kind::Browser] {
            assert!(checked.unchecked.iter().any(|part| part.kind == kind));
        }
    }

    #[test]
    fn a_newer_adapter_is_one_ready_update_with_both_versions() {
        let checked = report(&[agent("1.0.0", Some("1.1.0"))], "live", Ok(PINNED_VERSION));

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
        let unlisted = report(&[agent("1.0.0", None)], "live", Ok(PINNED_VERSION));
        let starter = report(
            &[agent("1.0.0", Some("1.0.0"))],
            "starter",
            Ok(PINNED_VERSION),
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

            let update = agent_update(&waiting).unwrap();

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

            let failed = agent_update(&refused).unwrap();
            let offered = agent_update(&newer).unwrap();

            assert_eq!(failed.state, UpdateState::Failed);
            assert_eq!(failed.reason.as_deref(), Some("exited at start"));
            assert_eq!((offered.state, offered.reason), (UpdateState::Ready, None));
        }
    }

    #[test]
    fn herdr_core_off_its_pin_is_pending_and_one_that_did_not_answer_is_unchecked() {
        let moved = report(&[], "live", Ok("0.0.1"));
        let silent = report(&[], "live", Err("no reply"));

        assert_eq!(moved.updates[0].kind, Kind::TerminalService);
        assert_eq!(moved.updates[0].installed_version, "0.0.1");
        assert_eq!(moved.updates[0].available_version, PINNED_VERSION);
        assert!(moved.updates[0].is_restart_required);
        assert!(silent.updates.is_empty());
        let reason = &silent
            .unchecked
            .iter()
            .find(|part| part.id == TERMINAL_SERVICE_ID)
            .unwrap()
            .reason;
        assert!(reason.contains("no reply"), "{reason}");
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
