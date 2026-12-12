use super::{
    AgentError, AgentFailure, AgentService, AgentStatus, Candidate, CandidateStage, Event,
    FailureCategory, Finding, Result, life, offered, safe_id,
};
use crate::integrations::AgentManifest;
use serde_json::json;

impl AgentService {
    pub async fn update(&self, agent_id: &str, operation_id: &str) -> Result<AgentStatus> {
        self.update_offer(agent_id, operation_id, None).await
    }

    pub async fn update_offer(
        &self,
        agent_id: &str,
        operation_id: &str,
        available_version: Option<&str>,
    ) -> Result<AgentStatus> {
        safe_id(agent_id)?;
        let _guard = self.mutations.lock().await;
        let request = json!({});
        if let Some(recorded) = self
            .recorded(operation_id, agent_id, "update", &request)
            .await?
        {
            recorded?;
            return self.status(agent_id).await;
        }
        let (status, _) = self.active(agent_id).await?;
        if life::catalog_version(&status).is_none() {
            return Err(AgentError::Conflict(format!(
                "{agent_id} has no version that passed its probe yet; sign it in or install it again"
            )));
        }
        let registry = self.registry().await?;
        let agent = offered(&registry, agent_id)?;
        if let Some(expected) = available_version
            && (registry.source != "live" || agent.version != expected)
        {
            return Err(AgentError::Conflict(format!(
                "The offer for {agent_id} {expected} changed. Check for updates again."
            )));
        }
        self.begin(operation_id, agent_id, "update", &request)
            .await?;
        let result = self.update_locked(status, agent, registry.source).await;
        self.finish(
            operation_id,
            result.as_ref().map(|status| json!(status.update)),
        )
        .await?;
        result
    }

    async fn update_locked(
        &self,
        status: AgentStatus,
        agent: &AgentManifest,
        registry: &'static str,
    ) -> Result<AgentStatus> {
        let in_flight = status
            .candidate
            .as_ref()
            .is_some_and(|candidate| candidate.version == agent.version);
        if in_flight || status.version.as_deref() == Some(agent.version.as_str()) {
            return Ok(status);
        }
        let requested = Event::UpdateRequested {
            version: agent.version.clone(),
        };
        self.record_event(&status.id, &status.name, &requested)
            .await?;
        let newer = match self.install_version(agent, registry).await {
            Ok(newer) => newer,
            Err(AgentError::Install(_)) => return self.status(&agent.id).await,
            Err(error) => return Err(error),
        };
        let found = self.negotiate(&newer, None).await?;
        self.probed(newer, found).await?;
        self.switch_when_quiet(&agent.id).await
    }

    pub(super) async fn switch_when_quiet(&self, agent_id: &str) -> Result<AgentStatus> {
        let status = self.status(agent_id).await?;
        let waiting = status.candidate.as_ref().is_some_and(|candidate| {
            matches!(candidate.stage, CandidateStage::WaitingForQuiet { .. })
        });
        if !waiting {
            return Ok(status);
        }
        let home = self.directory.join(agent_id);
        self.chats
            .when_quiet(&home, |waiting_for| async move {
                self.record_event(agent_id, &status.name, &Event::Activity { waiting_for })
                    .await
            })
            .await
    }

    pub(super) async fn finish_update(&self, agent_id: &str) -> Result<AgentStatus> {
        let status = self.status(agent_id).await?;
        if let Some(Candidate {
            version,
            stage: CandidateStage::Pending,
        }) = status.candidate.clone()
        {
            match self.install_record(agent_id, &version).await? {
                Some(record) => {
                    let found = self.negotiate(&record, None).await?;
                    self.probed(record, found).await?;
                }
                None => {
                    let finding = Finding::Failed(AgentFailure::new(
                        FailureCategory::NotInstalled,
                        "this version was never installed",
                    ));
                    self.record_event(
                        &status.id,
                        &status.name,
                        &Event::Probed { version, finding },
                    )
                    .await?;
                }
            }
        }
        self.switch_when_quiet(agent_id).await
    }
}
