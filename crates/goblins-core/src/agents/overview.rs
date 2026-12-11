//! The one read behind the first-run screen and Settings: every installed
//! agent with its state, its version and the version the registry offers, and
//! every agent that could be installed. Both lists keep the registry's own
//! order, so the first starter agent is the first one shown.

use super::{
    AgentError, AgentFailure, AgentReport, AgentService, AgentState, Candidate, FailureCategory,
    PendingSignIn, Result, Stage, UpdateRecord, install, safe_id,
};
use crate::{harness::SandboxStatus, integrations::host_platform};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct AgentOverview {
    /// Agents with an installed version.
    pub agents: Vec<InstalledAgent>,
    /// Registry agents with no installed version.
    pub available: Vec<AvailableAgent>,
    pub registry: RegistrySource,
    pub sandbox: SandboxStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct RegistrySource {
    /// `live`, or `starter` when the registry could not be fetched.
    pub source: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstalledAgent {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub state: AgentState,
    /// The version the catalog profile runs.
    pub version: String,
    /// The version the registry lists now, when it lists this agent.
    pub offered_version: Option<String>,
    pub update_available: bool,
    pub reason: Option<AgentFailure>,
    pub sign_in: Option<PendingSignIn>,
    /// The version that ran before the last update, still on disk.
    pub previous_version: Option<String>,
    pub stage: Stage,
    pub candidate: Option<Candidate>,
    /// What the last update did, and why when it did not take over.
    pub update: Option<UpdateRecord>,
    /// What the running version said about itself at its last probe.
    pub report: Option<AgentReport>,
    pub probed_at_ms: Option<i64>,
    #[serde(skip)]
    pub unproven: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AvailableAgent {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub distributions: Vec<&'static str>,
    /// `not_installed`, or `failed` when the last install did not finish.
    pub state: AgentState,
    /// Whether this build can install the agent on this platform.
    pub installable: bool,
    pub unavailable_reason: Option<String>,
    /// Why the last install failed.
    pub reason: Option<AgentFailure>,
}

/// A model, mode or effort level as the agent named it.
#[derive(Debug, Clone, Serialize)]
pub struct ReportedChoice {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SelectedOptions {
    pub model: Option<String>,
    pub mode: Option<String>,
    pub effort: Option<String>,
}

/// What an installed agent offered when a session was last set up. Prices and
/// context sizes are not part of what an agent reports.
#[derive(Debug, Clone, Serialize)]
pub struct AgentModels {
    pub agent_id: String,
    pub version: String,
    pub models: Vec<ReportedChoice>,
    pub modes: Vec<ReportedChoice>,
    pub efforts: Vec<ReportedChoice>,
    pub selected: SelectedOptions,
    pub reported_at_ms: Option<i64>,
}

impl AgentService {
    pub async fn overview(&self) -> Result<AgentOverview> {
        let registry = self.registry().await?;
        let statuses = self.statuses().await?;
        let sandbox = self.chats.sandbox().status().clone();
        let held = match &sandbox {
            SandboxStatus::Unavailable { reason, .. } => {
                Some(AgentFailure::new(FailureCategory::NoSandbox, reason))
            }
            SandboxStatus::Ready => None,
        };
        let position = |id: &str| registry.agents.iter().position(|agent| agent.id == id);
        let mut agents = Vec::new();
        for status in &statuses {
            let Some(version) = &status.version else {
                continue;
            };
            let record = self.install_record(&status.id, version).await?;
            let listed = position(&status.id).map(|index| &registry.agents[index]);
            agents.push(InstalledAgent {
                id: status.id.clone(),
                name: status.name.clone(),
                description: listed.map(|agent| agent.description.clone()),
                state: if held.is_some() {
                    AgentState::Failed
                } else {
                    status.state
                },
                version: version.clone(),
                offered_version: listed.map(|agent| agent.version.clone()),
                update_available: listed.is_some_and(|agent| agent.version != *version),
                reason: held.clone().or_else(|| status.reason.clone()),
                sign_in: status.sign_in.clone(),
                previous_version: status.previous_version.clone(),
                stage: super::stage(status),
                candidate: status.candidate.clone(),
                update: status.update.clone(),
                report: record.as_ref().and_then(|record| record.report.clone()),
                probed_at_ms: record.and_then(|record| record.probed_at_ms),
                unproven: super::life::catalog_version(status).is_none(),
            });
        }
        // The registry's order, then any agent it no longer lists, by ID.
        agents.sort_by_key(|agent| position(&agent.id).unwrap_or(usize::MAX));
        let platform = host_platform();
        let available = registry
            .agents
            .iter()
            .filter(|agent| !agents.iter().any(|installed| installed.id == agent.id))
            .map(|agent| {
                let attempted = statuses.iter().find(|status| status.id == agent.id);
                let unavailable = install::plan(agent, &platform).err();
                AvailableAgent {
                    id: agent.id.clone(),
                    name: agent.name.clone(),
                    version: agent.version.clone(),
                    description: agent.description.clone(),
                    distributions: agent.distribution.kinds(),
                    state: match attempted {
                        Some(status) if status.state == AgentState::Failed => AgentState::Failed,
                        _ => AgentState::NotInstalled,
                    },
                    installable: unavailable.is_none(),
                    unavailable_reason: unavailable.map(|error| error.to_string()),
                    reason: attempted.and_then(|status| status.reason.clone()),
                }
            })
            .collect();
        Ok(AgentOverview {
            agents,
            available,
            registry: RegistrySource {
                source: registry.source,
            },
            sandbox,
        })
    }

    /// The models, modes and effort levels the running version reported, by
    /// the category of the session config option that listed them.
    pub async fn models(&self, agent_id: &str) -> Result<AgentModels> {
        safe_id(agent_id)?;
        let status = self.status(agent_id).await?;
        let version = status
            .version
            .ok_or_else(|| AgentError::NotFound(format!("{agent_id} is not installed")))?;
        let report = self
            .install_record(agent_id, &version)
            .await?
            .and_then(|record| record.report);
        let mut models = AgentModels {
            agent_id: agent_id.to_owned(),
            version,
            models: Vec::new(),
            modes: Vec::new(),
            efforts: Vec::new(),
            selected: SelectedOptions::default(),
            reported_at_ms: report.as_ref().map(|report| report.reported_at_ms),
        };
        for option in report
            .and_then(|report| report.config_options)
            .unwrap_or_default()
        {
            let (choices, selected) = match option.category.as_str() {
                "model" => (&mut models.models, &mut models.selected.model),
                "mode" => (&mut models.modes, &mut models.selected.mode),
                "thought_level" => (&mut models.efforts, &mut models.selected.effort),
                _ => continue,
            };
            *selected = Some(option.selected);
            *choices = option
                .choices
                .into_iter()
                .map(|choice| ReportedChoice {
                    id: choice.value,
                    name: choice.name,
                })
                .collect();
        }
        Ok(models)
    }
}
