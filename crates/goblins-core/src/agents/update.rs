use super::{
    AgentError, AgentService, AgentStatus, CandidateStage, Event, Result, life, offered, safe_id,
};
use crate::integrations::AgentManifest;
use serde_json::{Value, json};

impl AgentService {
    pub async fn update(&self, agent_id: &str, operation_id: &str) -> Result<AgentStatus> {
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
        self.begin(operation_id, agent_id, "update", &request)
            .await?;
        let result = self.update_locked(status, agent, registry.source).await;
        self.finish(operation_id, result.as_ref().map(|_| Value::Null))
            .await?;
        result
    }

    async fn update_locked(
        &self,
        status: AgentStatus,
        agent: &AgentManifest,
        registry: &'static str,
    ) -> Result<AgentStatus> {
        if status.version.as_deref() == Some(agent.version.as_str()) {
            return Ok(status);
        }
        let requested = Event::UpdateRequested {
            version: agent.version.clone(),
        };
        self.record_event(status, &requested).await?;
        let newer = match self.install_version(agent, registry).await {
            Ok(newer) => newer,
            Err(AgentError::Install(_)) => return self.status(&agent.id).await,
            Err(error) => return Err(error),
        };
        let found = self.negotiate(&newer, None).await?;
        let status = self.status(&agent.id).await?;
        self.probed(status, newer, found).await?;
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
                let status = self.status(agent_id).await?;
                self.record_event(status, &Event::Activity { waiting_for })
                    .await
            })
            .await
    }

    pub(super) async fn finish_updates(&self) -> Result<()> {
        for status in self.statuses().await? {
            self.switch_when_quiet(&status.id).await?;
        }
        Ok(())
    }
}
