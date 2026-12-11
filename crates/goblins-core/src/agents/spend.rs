use super::{
    AgentError, AgentService, Result,
    accounts::Billing,
    overview::{listed, listed_price},
    utc_time,
};
use crate::{
    away::{AwayError, owners_newest_message},
    decision_model::{ModelCatalog, PriceList},
};
use rusqlite::params;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct PerUse {
    pub agent_id: String,
    pub provider: String,
    pub provider_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_list: Option<PriceList>,
    pub is_allowed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanAtLimit {
    pub account_id: String,
    pub provider_name: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpendView {
    pub month: String,
    pub per_use: Vec<PerUse>,
    pub plans_at_limit: Vec<PlanAtLimit>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpendAllowance {
    pub agent_id: String,
    pub provider: String,
    pub month: String,
    pub owner_words: String,
}

fn month(at_ms: i64) -> String {
    utc_time(at_ms)[..7].to_owned()
}

impl AgentService {
    async fn allowed(&self, agent_id: &str, provider: &str, month: &str) -> Result<bool> {
        let key = (agent_id.to_owned(), provider.to_owned(), month.to_owned());
        Ok(self
            .store
            .call(move |connection, _| {
                Ok(connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM spend_allowances_v1 WHERE agent_id=?1 AND provider=?2 AND month=?3)",
                    params![key.0, key.1, key.2],
                    |row| row.get(0),
                )?)
            })
            .await?)
    }

    pub async fn spend(&self, catalog: &ModelCatalog) -> Result<SpendView> {
        let now = self.store.now_ms();
        let month = month(now);
        let mut per_use = Vec::new();
        let mut plans_at_limit = Vec::new();
        for account in self.accounts().await? {
            if account.billing == Billing::Plan {
                if let Some(limit) = account
                    .limit
                    .filter(|limit| limit.retry_at_ms.is_none_or(|resets| resets > now))
                {
                    plans_at_limit.push(PlanAtLimit {
                        account_id: account.id,
                        provider_name: account.provider_name,
                        message: limit.message,
                        resets_at_ms: limit.retry_at_ms,
                    });
                }
                continue;
            }
            let reported = self.models(&account.agent_id).await?;
            let model = self
                .defaults(&account.agent_id)
                .await?
                .model
                .or(reported.selected.model);
            let named = model.as_ref().and_then(|model| {
                reported
                    .models
                    .iter()
                    .find(|choice| &choice.id == model)
                    .map(|choice| choice.name.clone())
            });
            let price = model.as_ref().and_then(|model| {
                let (provider, listed) = listed(
                    catalog,
                    &account.provider,
                    model,
                    named.as_deref().unwrap_or_default(),
                )?;
                listed_price(provider, listed)
            });
            per_use.push(PerUse {
                is_allowed: self
                    .allowed(&account.agent_id, &account.provider, &month)
                    .await?,
                agent_id: account.agent_id,
                provider: account.provider,
                provider_name: account.provider_name,
                model,
                input_price: price.as_ref().map(|((input, _), _)| *input),
                output_price: price.as_ref().map(|((_, output), _)| *output),
                price_list: price.map(|(_, list)| list),
            });
        }
        Ok(SpendView {
            month,
            per_use,
            plans_at_limit,
        })
    }

    pub async fn allow_spend(&self, agent_id: &str, owner_words: &str) -> Result<SpendAllowance> {
        let account = self
            .accounts()
            .await?
            .into_iter()
            .find(|account| account.agent_id == agent_id && account.billing == Billing::PerUse)
            .ok_or_else(|| AgentError::Invalid(format!("{agent_id} is not charged per use")))?;
        let month = month(self.store.now_ms());
        let (agent, provider, words, kept_month) = (
            agent_id.to_owned(),
            account.provider.clone(),
            owner_words.to_owned(),
            month.clone(),
        );
        let quoted = self
            .store
            .call(move |connection, clock| {
                let message = match owners_newest_message(connection, &words, 0, |_, _| Ok(false)) {
                    Ok(message) => message,
                    Err(AwayError::State(error)) => return Err(error),
                    Err(refusal) => return Ok(Err(refusal.to_string())),
                };
                connection.execute(
                    "INSERT INTO spend_allowances_v1(agent_id,provider,month,owner_words,turn_id,allowed_at_ms) VALUES(?1,?2,?3,?4,?5,?6)
                     ON CONFLICT(agent_id,provider,month) DO NOTHING",
                    params![agent, provider, kept_month, message.words, message.turn_id, clock.now_ms()],
                )?;
                Ok(Ok(message.words))
            })
            .await?
            .map_err(AgentError::Invalid)?;
        Ok(SpendAllowance {
            agent_id: agent_id.to_owned(),
            provider: account.provider,
            month,
            owner_words: quoted,
        })
    }

    pub async fn spend_refusal(&self, executable: &Path) -> Result<Option<String>> {
        let Some(agent_id) = executable
            .strip_prefix(&self.directory)
            .ok()
            .and_then(|inside| inside.components().next())
            .and_then(|part| part.as_os_str().to_str())
        else {
            return Ok(None);
        };
        let month = month(self.store.now_ms());
        for account in self.accounts().await? {
            if account.agent_id == agent_id
                && account.billing == Billing::PerUse
                && !self.allowed(agent_id, &account.provider, &month).await?
            {
                return Ok(Some(format!(
                    "{agent_id} runs on the owner's {} key and is charged per use; the CEO tells him in the chat what it would cost and records his yes with goblins_spend_allow before a quest starts on it",
                    account.provider_name
                )));
            }
        }
        Ok(None)
    }
}
