//! Updating an installed agent without risking the version that works.
//!
//! The newer version is installed beside the running one and probed where it
//! lies. Only a version whose probe passed takes over, and only at a moment
//! when no turn of that agent is queued or running. A version that cannot be
//! fetched or does not pass never takes over: the agent keeps running what it
//! ran, and the update's record says why. Older versions stay on disk.

use super::{
    AgentError, AgentFailure, AgentService, AgentState, AgentStatus, FailureCategory, Result,
    safe_id,
};
use crate::state::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateOutcome {
    /// The newer version passed its probe and the catalog now runs it.
    Switched,
    /// The newer version passed its probe and takes over when no turn of the
    /// agent is queued or running.
    WaitingForTurn,
    /// The newer version did not take over. The agent runs what it ran before.
    RolledBack,
}

/// What the last update of an agent did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateRecord {
    pub version: String,
    pub from_version: String,
    pub outcome: UpdateOutcome,
    /// Why the newer version did not take over.
    pub reason: Option<AgentFailure>,
    pub at_ms: i64,
}

/// A probed newer version and the state its probe found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingUpdate {
    pub version: String,
    pub state: AgentState,
    pub reason: Option<AgentFailure>,
}

impl AgentService {
    /// Move an installed agent to the version the registry offers. The
    /// operation ID is the owner's one request: repeating it returns the agent
    /// as it is and installs nothing again.
    pub async fn update(&self, agent_id: &str, operation_id: &str) -> Result<AgentStatus> {
        safe_id(agent_id)?;
        let _guard = self.mutations.lock().await;
        if let Some(recorded) = self
            .begin(operation_id, agent_id, "update", json!({}))
            .await?
        {
            recorded?;
            return self.status(agent_id).await;
        }
        let result = self.update_locked(agent_id).await;
        self.finish(operation_id, result.as_ref().map(|_| Value::Null))
            .await?;
        result
    }

    async fn update_locked(&self, agent_id: &str) -> Result<AgentStatus> {
        let (mut status, current) = self.active(agent_id).await?;
        let registry = self.registry().await?;
        let offered = registry
            .agents
            .iter()
            .find(|agent| agent.id == agent_id)
            .ok_or_else(|| {
                AgentError::NotFound(format!("the registry does not list {agent_id}"))
            })?;
        if offered.version == current.version {
            return Ok(status);
        }
        let record = |outcome, reason| UpdateRecord {
            version: offered.version.clone(),
            from_version: current.version.clone(),
            outcome,
            reason,
            at_ms: now_ms(),
        };
        let newer = match self.install_version(offered, registry.source).await {
            Ok(newer) => newer,
            Err(AgentError::Install(message)) => {
                let reason = AgentFailure::new(FailureCategory::InstallFailed, &message);
                status.update = Some(record(UpdateOutcome::RolledBack, Some(reason)));
                status.updated_at_ms = now_ms();
                self.save_status(&status).await?;
                return Ok(status);
            }
            Err(error) => return Err(error),
        };
        // The newer version is probed where it lies. The catalog still runs
        // the current one, so a failure here costs the agent nothing.
        let found = self.negotiate(&newer, None).await?;
        let (state, failure) = (found.state, found.failure.clone());
        self.keep_probe(newer, &found).await?;
        let passed = state == AgentState::Ready
            || (state == AgentState::NeedsSignIn && status.state != AgentState::Ready);
        if !passed {
            let reason = failure.unwrap_or_else(|| {
                AgentFailure::new(
                    FailureCategory::Other,
                    "the newer version did not pass its probe",
                )
            });
            status.update = Some(record(UpdateOutcome::RolledBack, Some(reason)));
            status.updated_at_ms = now_ms();
            self.save_status(&status).await?;
            return Ok(status);
        }
        status.pending_update = Some(PendingUpdate {
            version: offered.version.clone(),
            state,
            reason: failure,
        });
        status.update = Some(record(UpdateOutcome::WaitingForTurn, None));
        status.updated_at_ms = now_ms();
        self.save_status(&status).await?;
        self.switch_when_quiet(status).await
    }

    /// Point the catalog at a probed newer version, unless a turn of this
    /// agent is queued or running. Such a turn keeps the version it started
    /// on, and the switch waits for the controller's next look.
    async fn switch_when_quiet(&self, mut status: AgentStatus) -> Result<AgentStatus> {
        let Some(pending) = status.pending_update.clone() else {
            return Ok(status);
        };
        let home = self.directory.join(&status.id);
        let busy = self
            .chats
            .active_executables()
            .await?
            .iter()
            .any(|program| program.starts_with(&home));
        if busy {
            return Ok(status);
        }
        let from_version = status.version.clone().unwrap_or_default();
        let switched = match self.install_record(&status.id, &pending.version).await? {
            Some(newer) => self.point_catalog_at(&newer).await,
            None => Err(AgentError::NotFound(format!(
                "{} {}",
                status.id, pending.version
            ))),
        };
        status.pending_update = None;
        let (outcome, reason) = match switched {
            Ok(()) => {
                status.previous_version = status.version.replace(pending.version.clone());
                status.state = pending.state;
                status.reason = pending.reason;
                (UpdateOutcome::Switched, None)
            }
            // The catalog did not change, so the agent still runs what it ran.
            Err(error) => (
                UpdateOutcome::RolledBack,
                Some(AgentFailure::new(
                    FailureCategory::Other,
                    &error.to_string(),
                )),
            ),
        };
        status.update = Some(UpdateRecord {
            version: pending.version,
            from_version,
            outcome,
            reason,
            at_ms: now_ms(),
        });
        status.updated_at_ms = now_ms();
        self.save_status(&status).await?;
        Ok(status)
    }

    /// Let a waiting update take over once its agent has no turn in flight.
    pub(super) async fn finish_updates(&self) -> Result<()> {
        for status in self.statuses().await? {
            if status.pending_update.is_some() {
                self.switch_when_quiet(status).await?;
            }
        }
        Ok(())
    }
}
