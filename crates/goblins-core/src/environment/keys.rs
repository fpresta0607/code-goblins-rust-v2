use super::{EnvironmentError, EnvironmentService, Provider, Result, agent_id};
use crate::secrets::{SecretAddress, SecretValue};
use rusqlite::params;
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyStatus {
    pub provider: Provider,
    pub is_set: bool,
    pub is_ready: bool,
    pub updated_at_ms: Option<i64>,
    pub agent_ids: Vec<String>,
}

impl EnvironmentService {
    pub async fn keys(&self) -> Result<Vec<KeyStatus>> {
        let mut keys = Vec::new();
        for provider in &self.providers {
            keys.push(self.key_status(provider).await?);
        }
        Ok(keys)
    }

    pub async fn key(&self, provider: &str) -> Result<KeyStatus> {
        let provider = self.provider(provider)?;
        self.key_status(provider).await
    }

    async fn key_status(&self, provider: &Provider) -> Result<KeyStatus> {
        let address = SecretAddress::provider(&provider.id);
        let stored = self.secrets.find(&address).await?;
        let is_ready = self.store.call(move |db, _| {
            Ok(db.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM credential_generations_v1 WHERE address=?1 AND NOT ready)",
                [serde_json::to_string(&address)?],
                |row| row.get(0),
            )?)
        }).await?;
        Ok(KeyStatus {
            provider: provider.clone(),
            is_set: stored.is_some(),
            is_ready,
            updated_at_ms: stored.and_then(|stored| stored.modified_ms),
            agent_ids: self.signed_in_by(&provider.id).await?,
        })
    }

    pub async fn save_key(&self, provider: &str, secret: &SecretValue) -> Result<()> {
        let provider = self.provider(provider)?.id.clone();
        if !secret.is_single_word() {
            return Err(EnvironmentError::Invalid(
                "a key is one line with no spaces".into(),
            ));
        }
        let _writing = self.writes.lock().await;
        self.change_secret(&SecretAddress::provider(&provider), Some(secret))
            .await?;
        self.journal("key.saved", provider, json!({})).await
    }

    pub async fn remove_key(&self, provider: &str) -> Result<Vec<String>> {
        let provider = self.provider(provider)?.id.clone();
        let _writing = self.writes.lock().await;
        let removed = self
            .change_secret(&SecretAddress::provider(&provider), None)
            .await?;
        let owned = provider.clone();
        let agents: Vec<String> = self
            .store
            .call(move |connection, clock| {
                let tx = connection.transaction()?;
                let agents = tx
                    .prepare("SELECT agent_id FROM provider_key_agents WHERE provider=?1 ORDER BY agent_id")?
                    .query_map([&owned], |row| row.get(0))?
                    .collect::<std::result::Result<Vec<String>, _>>()?;
                tx.execute("DELETE FROM provider_key_agents WHERE provider=?1", [&owned])?;
                super::retire_spend(&tx, &SecretAddress::provider(&owned), clock.now_ms(), false)?;
                tx.commit()?;
                Ok(agents)
            })
            .await?;
        self.journal(
            "key.removed",
            provider,
            json!({"was_set": removed, "agent_ids": agents}),
        )
        .await?;
        Ok(agents)
    }

    pub async fn signed_in_by(&self, provider: &str) -> Result<Vec<String>> {
        let provider = provider.to_owned();
        Ok(self
            .store
            .call(move |connection, _| {
                Ok(connection
                    .prepare("SELECT agent_id FROM provider_key_agents WHERE provider=?1 ORDER BY agent_id")?
                    .query_map([provider], |row| row.get(0))?
                    .collect::<std::result::Result<Vec<String>, _>>()?)
            })
            .await?)
    }

    pub async fn refused_agents(&self, provider: &str) -> Result<Vec<String>> {
        let provider = provider.to_owned();
        Ok(self
            .store
            .call(move |connection, _| {
                Ok(connection
                    .prepare("SELECT agent_id FROM provider_key_refusals WHERE provider=?1 ORDER BY agent_id")?
                    .query_map([provider], |row| row.get(0))?
                    .collect::<std::result::Result<Vec<String>, _>>()?)
            })
            .await?)
    }

    pub async fn take_away(&self, provider: &str, agent: &str) -> Result<()> {
        let provider = self.provider(provider)?.id.clone();
        agent_id(agent)?;
        let owned = (provider.clone(), agent.to_owned());
        let removed = self
            .store
            .call(move |connection, clock| {
                let tx = connection.transaction()?;
                let removed = tx.execute(
                    "DELETE FROM provider_key_agents WHERE provider=?1 AND agent_id=?2",
                    params![owned.0, owned.1],
                )?;
                tx.execute(
                    "INSERT INTO provider_key_refusals(provider,agent_id,refused_at_ms) VALUES(?1,?2,?3)
                     ON CONFLICT(provider,agent_id) DO NOTHING",
                    params![owned.0, owned.1, clock.now_ms()],
                )?;
                super::retire_spend(&tx, &SecretAddress::provider(&owned.0), clock.now_ms(), false)?;
                tx.commit()?;
                Ok(removed > 0)
            })
            .await?;
        self.journal(
            "key.taken_away",
            provider,
            json!({"agent_id": agent, "was_signed_in": removed}),
        )
        .await
    }

    pub(super) async fn providers_signing_in(&self, agent: &str) -> Result<Vec<String>> {
        let agent = agent.to_owned();
        Ok(self
            .store
            .call(move |connection, _| {
                Ok(connection
                    .prepare("SELECT provider FROM provider_key_agents WHERE agent_id=?1 ORDER BY provider")?
                    .query_map([agent], |row| row.get(0))?
                    .collect::<std::result::Result<Vec<String>, _>>()?)
            })
            .await?)
    }

    pub async fn record_sign_in(&self, provider: &str, agent: &str) -> Result<()> {
        let provider = self.provider(provider)?.id.clone();
        agent_id(agent)?;
        let owned = (provider.clone(), agent.to_owned());
        self.store
            .call(move |connection, clock| {
                connection.execute(
                    "INSERT INTO provider_key_agents(provider,agent_id,signed_in_at_ms) VALUES(?1,?2,?3)
                     ON CONFLICT(provider,agent_id) DO UPDATE SET signed_in_at_ms=excluded.signed_in_at_ms",
                    params![owned.0, owned.1, clock.now_ms()],
                )?;
                Ok(())
            })
            .await?;
        self.journal("key.signed_in", provider, json!({"agent_id": agent}))
            .await
    }
}
