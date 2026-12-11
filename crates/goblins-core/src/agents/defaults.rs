use super::{AgentError, AgentService, AgentStatus, InstallRecord, Result, accounts::Billing};
use crate::{delivery_policy::Effort, state::StateError, state::StateStore};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AgentDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PricedChoice {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_price: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_price: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AccountModels {
    pub agent_id: String,
    pub account_id: String,
    pub billing: Billing,
    pub models: Vec<PricedChoice>,
    pub modes: Vec<super::ReportedChoice>,
    pub efforts: Vec<super::ReportedChoice>,
    pub settable_efforts: Vec<String>,
    pub defaults: AgentDefaults,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_list: Option<super::prices::PriceList>,
    pub reported_at_ms: Option<i64>,
}

fn effort(id: &str) -> Option<Effort> {
    [Effort::Low, Effort::Medium, Effort::High, Effort::Xhigh]
        .into_iter()
        .find(|effort| effort.as_str() == id)
}

fn stored(
    connection: &Connection,
    agent_id: &str,
) -> std::result::Result<AgentDefaults, StateError> {
    Ok(connection
        .query_row(
            "SELECT model,effort FROM agent_defaults_v1 WHERE agent_id=?1",
            [agent_id],
            |row| {
                Ok(AgentDefaults {
                    model: row.get(0)?,
                    effort: row.get(1)?,
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

pub(crate) async fn defaults_for_new_session(
    store: &StateStore,
    agent_id: String,
) -> std::result::Result<(Option<String>, Option<Effort>), StateError> {
    store
        .call(move |connection, _| {
            let defaults = stored(connection, &agent_id)?;
            if defaults == AgentDefaults::default() {
                return Ok((None, None));
            }
            let status: Option<String> = connection
                .query_row(
                    "SELECT record FROM agent_status WHERE agent_id=?1",
                    [&agent_id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(version) = status
                .map(|status| serde_json::from_str::<AgentStatus>(&status))
                .transpose()?
                .and_then(|status| status.version)
            else {
                return Ok((None, None));
            };
            let record: Option<String> = connection
                .query_row(
                    "SELECT record FROM agent_installs WHERE agent_id=?1 AND version=?2",
                    params![agent_id, version],
                    |row| row.get(0),
                )
                .optional()?;
            let options = record
                .map(|record| serde_json::from_str::<InstallRecord>(&record))
                .transpose()?
                .and_then(|record| record.report)
                .and_then(|report| report.config_options)
                .unwrap_or_default();
            let offers = |category: &str, value: &str| {
                options.iter().any(|option| {
                    option.category == category
                        && option.choices.iter().any(|choice| choice.value == value)
                })
            };
            Ok((
                defaults.model.filter(|model| offers("model", model)),
                defaults
                    .effort
                    .filter(|chosen| offers("thought_level", chosen))
                    .and_then(|chosen| effort(&chosen)),
            ))
        })
        .await
}

impl AgentService {
    pub async fn defaults(&self, agent_id: &str) -> Result<AgentDefaults> {
        super::safe_id(agent_id)?;
        let agent_id = agent_id.to_owned();
        Ok(self
            .store
            .call(move |connection, _| stored(connection, &agent_id))
            .await?)
    }

    pub async fn set_defaults(
        &self,
        agent_id: &str,
        chosen: AgentDefaults,
    ) -> Result<AgentDefaults> {
        let offered = self.models(agent_id).await?;
        if let Some(model) = &chosen.model
            && !offered.models.iter().any(|choice| &choice.id == model)
        {
            return Err(AgentError::Invalid(format!(
                "{agent_id} did not offer the model {model}"
            )));
        }
        if let Some(level) = &chosen.effort
            && !(offered.efforts.iter().any(|choice| &choice.id == level)
                && effort(level).is_some())
        {
            return Err(AgentError::Invalid(format!(
                "{agent_id} cannot be started at the effort {level}"
            )));
        }
        let (agent_id, saved) = (agent_id.to_owned(), chosen.clone());
        self.store
            .call(move |connection, clock| {
                if saved == AgentDefaults::default() {
                    connection.execute(
                        "DELETE FROM agent_defaults_v1 WHERE agent_id=?1",
                        [&agent_id],
                    )?;
                } else {
                    connection.execute(
                        "INSERT INTO agent_defaults_v1(agent_id,model,effort,changed_at_ms) VALUES(?1,?2,?3,?4)
                         ON CONFLICT(agent_id) DO UPDATE SET model=excluded.model,effort=excluded.effort,changed_at_ms=excluded.changed_at_ms",
                        params![agent_id, saved.model, saved.effort, clock.now_ms()],
                    )?;
                }
                Ok(())
            })
            .await?;
        Ok(chosen)
    }

    pub async fn account_models(&self, agent_id: &str, account_id: &str) -> Result<AccountModels> {
        let account = self
            .accounts()
            .await?
            .into_iter()
            .find(|account| account.agent_id == agent_id && account.id == account_id)
            .ok_or_else(|| {
                AgentError::NotFound(format!("{agent_id} has no account {account_id}"))
            })?;
        let reported = self.models(agent_id).await?;
        let catalog = self.price_catalog().await?;
        let models: Vec<PricedChoice> = reported
            .models
            .into_iter()
            .map(|choice| {
                let listed = catalog.find(&choice.id, &choice.name, &account.provider);
                PricedChoice {
                    context_tokens: listed.map(|model| model.context),
                    input_price: listed.map(|model| model.input),
                    output_price: listed.map(|model| model.output),
                    id: choice.id,
                    name: choice.name,
                }
            })
            .collect();
        let is_priced = models.iter().any(|model| model.input_price.is_some());
        Ok(AccountModels {
            agent_id: agent_id.to_owned(),
            account_id: account.id,
            billing: account.billing,
            settable_efforts: reported
                .efforts
                .iter()
                .filter(|choice| effort(&choice.id).is_some())
                .map(|choice| choice.id.clone())
                .collect(),
            models,
            modes: reported.modes,
            efforts: reported.efforts,
            defaults: self.defaults(agent_id).await?,
            price_list: is_priced.then(|| catalog.price_list()),
            reported_at_ms: reported.reported_at_ms,
        })
    }
}
