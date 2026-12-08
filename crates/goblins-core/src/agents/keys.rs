use super::{AgentService, AgentState, AgentStatus, Result};

impl AgentService {
    pub async fn sign_in_with_key(&self, provider: &str) -> Result<Vec<AgentStatus>> {
        let _guard = self.mutations.lock().await;
        let signed = self.environment.signed_in_by(provider).await?;
        let mut changed = Vec::new();
        for status in self.statuses().await? {
            let recorded = signed.contains(&status.id);
            if status.version.is_none() || !(recorded || status.state == AgentState::NeedsSignIn)
            {
                continue;
            }
            let (status, record) = self.active(&status.id).await?;
            let outcome = self.negotiate_with(&record, None, Some(provider)).await?;
            let signs_in = outcome.state == AgentState::Ready;
            if signs_in && !recorded {
                self.environment
                    .record_sign_in(provider, &status.id)
                    .await?;
            }
            if signs_in || recorded {
                changed.push(self.apply(status, record, outcome).await?);
            }
        }
        Ok(changed)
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
