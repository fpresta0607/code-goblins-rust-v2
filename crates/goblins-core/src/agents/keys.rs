use super::{AgentService, AgentState, AgentStatus, FIRST_ACCOUNT, InstallRecord, Result, safe_id};
use crate::environment::Provider;

impl AgentService {
    fn reads(&self, agent_id: &str, provider: &Provider) -> bool {
        self.variables_read.get(agent_id).is_some_and(|names| {
            provider
                .variables
                .iter()
                .any(|variable| names.contains(variable))
        })
    }

    pub async fn sign_in_with_key(&self, provider_id: &str) -> Result<Vec<AgentStatus>> {
        let _guard = self.mutations.lock().await;
        let provider = self.environment.provider(provider_id)?.clone();
        let signed = self.environment.signed_in_by(provider_id).await?;
        let refused = self.environment.refused_agents(provider_id).await?;
        let mut changed = Vec::new();
        for status in self.statuses().await? {
            let recorded = signed.contains(&status.id);
            let offered = status.version.is_some()
                && self.reads(&status.id, &provider)
                && !refused.contains(&status.id)
                && (recorded || status.state == AgentState::NeedsSignIn);
            if !offered {
                continue;
            }
            let (status, record) = self.active(&status.id).await?;
            let outcome = self
                .negotiate_with(&record, None, Some(provider_id), FIRST_ACCOUNT)
                .await?;
            let signs_in = outcome.state() == AgentState::Ready;
            if signs_in && !recorded {
                self.environment
                    .record_sign_in(provider_id, &status.id)
                    .await?;
            }
            if signs_in || recorded {
                changed.push(self.probed(record, outcome).await?);
            }
        }
        Ok(changed)
    }

    pub(super) async fn sign_in_with_stored_keys(
        &self,
        status: &AgentStatus,
        record: &InstallRecord,
    ) -> Result<Option<AgentStatus>> {
        for provider in self.environment.providers() {
            if !self.reads(&status.id, provider) {
                continue;
            }
            let id = provider.id.as_str();
            let decided = self
                .environment
                .signed_in_by(id)
                .await?
                .contains(&status.id)
                || self
                    .environment
                    .refused_agents(id)
                    .await?
                    .contains(&status.id);
            if decided || !self.environment.key(id).await?.is_set {
                continue;
            }
            let outcome = self
                .negotiate_with(record, None, Some(id), FIRST_ACCOUNT)
                .await?;
            if outcome.state() == AgentState::Ready {
                self.environment.record_sign_in(id, &status.id).await?;
                return Ok(Some(self.probed(record.clone(), outcome).await?));
            }
        }
        Ok(None)
    }

    pub async fn take_key_away(&self, provider: &str, agent_id: &str) -> Result<AgentStatus> {
        safe_id(agent_id)?;
        let _guard = self.mutations.lock().await;
        self.environment.take_away(provider, agent_id).await?;
        self.probe_locked(agent_id).await
    }

    pub async fn probe_agents(&self, agent_ids: &[String]) -> Result<Vec<AgentStatus>> {
        let _guard = self.mutations.lock().await;
        let mut probed = Vec::new();
        for id in agent_ids {
            let installed = self
                .load_status(id)
                .await?
                .is_some_and(|status| status.version.is_some());
            if installed {
                probed.push(self.probe_locked(id).await?);
            }
        }
        Ok(probed)
    }
}
