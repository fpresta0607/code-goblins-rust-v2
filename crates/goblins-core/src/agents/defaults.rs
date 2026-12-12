use super::{AgentError, AgentService, AgentStatus, ConfigOption, InstallRecord, Result};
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

pub(super) fn startable_effort(id: &str) -> Option<Effort> {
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

fn reported_options_in(
    connection: &Connection,
    agent_id: &str,
) -> std::result::Result<Vec<ConfigOption>, StateError> {
    let status: Option<String> = connection
        .query_row(
            "SELECT record FROM agent_status WHERE agent_id=?1",
            [agent_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(version) = status
        .map(|status| serde_json::from_str::<AgentStatus>(&status))
        .transpose()?
        .and_then(|status| status.version)
    else {
        return Ok(Vec::new());
    };
    let record: Option<String> = connection
        .query_row(
            "SELECT record FROM agent_installs WHERE agent_id=?1 AND version=?2",
            params![agent_id, version],
            |row| row.get(0),
        )
        .optional()?;
    Ok(record
        .map(|record| serde_json::from_str::<InstallRecord>(&record))
        .transpose()?
        .and_then(|record| record.report)
        .and_then(|report| report.config_options)
        .unwrap_or_default())
}

fn offers(options: &[ConfigOption], category: &str, value: &str) -> bool {
    options.iter().any(|option| {
        option.category == category && option.choices.iter().any(|choice| choice.value == value)
    })
}

fn selected<'a>(options: &'a [ConfigOption], category: &str) -> Option<&'a str> {
    options
        .iter()
        .find(|option| option.category == category)
        .map(|option| option.selected.as_str())
}

pub(crate) fn offered_model_in(
    connection: &Connection,
    agent_id: &str,
    chosen: Option<String>,
) -> std::result::Result<Option<String>, StateError> {
    if chosen.is_some() {
        return Ok(chosen);
    }
    let options = reported_options_in(connection, agent_id)?;
    Ok(stored(connection, agent_id)?
        .model
        .filter(|model| offers(&options, "model", model))
        .or_else(|| selected(&options, "model").map(str::to_owned)))
}

fn confirmed_effort(
    options: &[ConfigOption],
    model: Option<&str>,
    effort: Option<Effort>,
) -> Option<Effort> {
    effort.filter(|level| {
        model.is_some_and(|model| {
            selected(options, "model") == Some(model)
                && offers(options, "model", model)
                && offers(options, "thought_level", level.as_str())
        })
    })
}

pub(crate) fn launch_effort_in(
    db: &Connection,
    agent: &str,
    model: Option<&str>,
    effort: Option<Effort>,
) -> std::result::Result<Option<Effort>, StateError> {
    Ok(confirmed_effort(
        &reported_options_in(db, agent)?,
        model,
        effort,
    ))
}

pub(crate) async fn defaults_for_new_session(
    store: &StateStore,
    agent_id: String,
    model: Option<String>,
    effort: Option<Effort>,
) -> std::result::Result<(Option<String>, Option<Effort>), StateError> {
    store
        .call(move |connection, _| {
            let defaults = stored(connection, &agent_id)?;
            let options = reported_options_in(connection, &agent_id)?;
            let model = model.or_else(|| {
                defaults
                    .model
                    .clone()
                    .filter(|model| offers(&options, "model", model))
            });
            let effort = effort.or_else(|| {
                if model.is_some() && model == defaults.model {
                    defaults.effort.as_deref().and_then(startable_effort)
                } else {
                    None
                }
            });
            let effort = confirmed_effort(&options, model.as_deref(), effort);
            Ok((model, effort))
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
        if chosen.model.is_none() && chosen.effort.is_some() {
            return Err(AgentError::Invalid(
                "Choose a model before choosing its effort".into(),
            ));
        }
        if let Some(level) = &chosen.effort
            && !(offered.efforts.iter().any(|choice| &choice.id == level)
                && startable_effort(level).is_some())
        {
            return Err(AgentError::Invalid(format!(
                "{agent_id} cannot be started at the effort {level}"
            )));
        }
        if let (Some(model), Some(_)) = (&chosen.model, &chosen.effort)
            && offered.selected.model.as_ref() != Some(model)
        {
            return Err(AgentError::Invalid(format!(
                "{agent_id} reported its effort levels only for the model it has selected, so the model {model} is saved without an effort"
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
}
