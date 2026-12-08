use super::{EnvironmentError, EnvironmentService, Result, agent_id};
use crate::{
    integrations::{plain_variable, sensitive_variable_name, variable_loads_code, variable_name},
    secrets::{SecretAddress, SecretValue},
    state::now_ms,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Deserializer, Serialize, Serializer, ser::SerializeMap};
use serde_json::json;
use std::collections::BTreeSet;

const MAX_AGENTS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    AllProjects,
    Project(String),
}

impl Scope {
    pub fn key(&self) -> String {
        match self {
            Self::AllProjects => "all_projects".into(),
            Self::Project(id) => format!("project:{id}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VariableKind {
    Plain { value: String },
    Secret,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variable {
    pub scope: String,
    pub name: String,
    pub kind: VariableKind,
    pub agent_ids: Vec<String>,
    pub updated_at_ms: i64,
}

impl Variable {
    pub fn is_secret(&self) -> bool {
        self.kind == VariableKind::Secret
    }

    pub fn reaches(&self, agent: Option<&str>) -> bool {
        self.agent_ids.is_empty()
            || agent.is_some_and(|agent| self.agent_ids.iter().any(|id| id == agent))
    }
}

impl Serialize for Variable {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("name", &self.name)?;
        map.serialize_entry("updated_at_ms", &self.updated_at_ms)?;
        map.serialize_entry("agent_ids", &self.agent_ids)?;
        map.serialize_entry("is_secret", &self.is_secret())?;
        if let VariableKind::Plain { value } = &self.kind {
            map.serialize_entry("value", value)?;
        }
        map.end()
    }
}

pub enum WrittenValue {
    Plain(String),
    Secret(SecretValue),
}

pub struct VariableWrite {
    pub is_secret: bool,
    pub value: Option<WrittenValue>,
    pub agent_ids: Vec<String>,
}

impl<'de> Deserialize<'de> for VariableWrite {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Incoming {
            is_secret: bool,
            #[serde(default)]
            value: Option<String>,
            agent_ids: Vec<String>,
        }
        let incoming = Incoming::deserialize(deserializer)?;
        let value = match incoming.value {
            None => None,
            Some(value) if incoming.is_secret => Some(WrittenValue::Secret(
                SecretValue::new(value).map_err(|_| {
                    serde::de::Error::custom("a secret value must be 1 to 32768 bytes without NUL")
                })?,
            )),
            Some(value) => Some(WrittenValue::Plain(value)),
        };
        Ok(Self {
            is_secret: incoming.is_secret,
            value,
            agent_ids: incoming.agent_ids,
        })
    }
}

fn row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<(String, String, bool, Option<String>, String, i64)> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
    ))
}

fn variable(
    (scope, name, is_secret, value, agent_ids, updated_at_ms): (
        String,
        String,
        bool,
        Option<String>,
        String,
        i64,
    ),
) -> std::result::Result<Variable, crate::state::StateError> {
    Ok(Variable {
        scope,
        name,
        kind: match (is_secret, value) {
            (false, Some(value)) => VariableKind::Plain { value },
            _ => VariableKind::Secret,
        },
        agent_ids: serde_json::from_str(&agent_ids)?,
        updated_at_ms,
    })
}

fn checked_agents(agent_ids: Vec<String>) -> Result<Vec<String>> {
    if agent_ids.len() > MAX_AGENTS {
        return Err(EnvironmentError::Invalid(format!(
            "a variable can name at most {MAX_AGENTS} agents"
        )));
    }
    let mut seen = BTreeSet::new();
    for id in &agent_ids {
        agent_id(id)?;
        if !seen.insert(id.as_str()) {
            return Err(EnvironmentError::Invalid(format!(
                "the agent {id} is named twice"
            )));
        }
    }
    Ok(agent_ids)
}

impl EnvironmentService {
    async fn checked_scope(&self, scope: &Scope) -> Result<()> {
        if let Scope::Project(id) = scope {
            self.projects
                .get(id)
                .await
                .map_err(|_| EnvironmentError::NotFound(format!("project {id}")))?;
        }
        Ok(())
    }

    pub(super) async fn scope_variables(&self, scopes: Vec<String>) -> Result<Vec<Variable>> {
        Ok(self
            .store
            .call(move |connection, _| {
                let mut statement = connection.prepare(
                    "SELECT scope,name,is_secret,value,agent_ids,updated_at_ms FROM environment_variables WHERE scope=?1 ORDER BY name",
                )?;
                let mut found = Vec::new();
                for scope in scopes {
                    for fields in statement.query_map([scope], row)? {
                        found.push(variable(fields?)?);
                    }
                }
                Ok(found)
            })
            .await?)
    }

    pub async fn variables(&self, scope: &Scope) -> Result<Vec<Variable>> {
        self.checked_scope(scope).await?;
        self.scope_variables(vec![scope.key()]).await
    }

    async fn stored_variable(&self, scope: &Scope, name: &str) -> Result<Option<Variable>> {
        let (scope, name) = (scope.key(), name.to_owned());
        Ok(self
            .store
            .call(move |connection, _| {
                connection
                    .query_row(
                        "SELECT scope,name,is_secret,value,agent_ids,updated_at_ms FROM environment_variables WHERE scope=?1 AND name=?2",
                        params![scope, name],
                        row,
                    )
                    .optional()?
                    .map(variable)
                    .transpose()
            })
            .await?)
    }

    pub async fn set_variable(
        &self,
        scope: &Scope,
        name: &str,
        write: VariableWrite,
    ) -> Result<Variable> {
        self.checked_scope(scope).await?;
        variable_name(name).map_err(|error| EnvironmentError::Invalid(error.to_string()))?;
        if variable_loads_code(name) {
            return Err(EnvironmentError::Invalid(format!(
                "{name} can change which program a child runs or what it loads, so it cannot be set here"
            )));
        }
        if !write.is_secret && sensitive_variable_name(name) {
            return Err(EnvironmentError::Invalid(format!(
                "{name} looks sensitive, so it can only be saved as a secret"
            )));
        }
        let agent_ids = checked_agents(write.agent_ids)?;
        let _writing = self.writes.lock().await;
        let stored = self.stored_variable(scope, name).await?;
        let address = SecretAddress::variable(&scope.key(), name);
        let kind = match (write.value, &stored) {
            (Some(WrittenValue::Plain(value)), _) => {
                plain_variable(name, &value).map_err(|_| {
                    EnvironmentError::Invalid(format!(
                        "the value of {name} looks like a credential or is not bounded public text; save it as a secret"
                    ))
                })?;
                VariableKind::Plain { value }
            }
            (Some(WrittenValue::Secret(value)), _) => {
                self.writable().await?;
                self.secrets.write(&address, &value).await?;
                VariableKind::Secret
            }
            (None, Some(stored)) if stored.is_secret() == write.is_secret => stored.kind.clone(),
            (
                None,
                Some(Variable {
                    kind: VariableKind::Plain { value },
                    ..
                }),
            ) => {
                let value = SecretValue::new(value.clone()).map_err(|_| {
                    EnvironmentError::Invalid(format!("{name} has no value to keep as a secret"))
                })?;
                self.writable().await?;
                self.secrets.write(&address, &value).await?;
                VariableKind::Secret
            }
            (None, Some(_)) => {
                return Err(EnvironmentError::Invalid(format!(
                    "{name} is a secret; a plain value must be entered to make it plain"
                )));
            }
            (None, None) => {
                return Err(EnvironmentError::Invalid(format!(
                    "{name} is new, so it needs a value"
                )));
            }
        };
        if matches!(kind, VariableKind::Plain { .. })
            && stored.as_ref().is_some_and(Variable::is_secret)
        {
            self.writable().await?;
            self.secrets.delete(&address).await?;
        }
        let saved = Variable {
            scope: scope.key(),
            name: name.to_owned(),
            kind,
            agent_ids,
            updated_at_ms: now_ms(),
        };
        let record = saved.clone();
        self.store
            .call(move |connection, _| {
                let (is_secret, value) = match &record.kind {
                    VariableKind::Plain { value } => (false, Some(value.clone())),
                    VariableKind::Secret => (true, None),
                };
                connection.execute(
                    "INSERT INTO environment_variables(scope,name,is_secret,value,agent_ids,updated_at_ms) VALUES(?1,?2,?3,?4,?5,?6)
                     ON CONFLICT(scope,name) DO UPDATE SET is_secret=excluded.is_secret,value=excluded.value,agent_ids=excluded.agent_ids,updated_at_ms=excluded.updated_at_ms",
                    params![
                        record.scope,
                        record.name,
                        is_secret,
                        value,
                        serde_json::to_string(&record.agent_ids)?,
                        record.updated_at_ms
                    ],
                )?;
                Ok(())
            })
            .await?;
        self.journal(
            "variable.saved",
            format!("{}/{name}", scope.key()),
            json!({"is_secret": saved.is_secret(), "agent_ids": saved.agent_ids}),
        )
        .await?;
        Ok(saved)
    }

    pub async fn remove_variable(&self, scope: &Scope, name: &str) -> Result<()> {
        self.checked_scope(scope).await?;
        let _writing = self.writes.lock().await;
        let stored = self
            .stored_variable(scope, name)
            .await?
            .ok_or_else(|| EnvironmentError::NotFound(format!("variable {name}")))?;
        if stored.is_secret() {
            self.writable().await?;
            self.secrets
                .delete(&SecretAddress::variable(&scope.key(), name))
                .await?;
        }
        let (scope_key, owned) = (scope.key(), name.to_owned());
        self.store
            .call(move |connection, _| {
                connection.execute(
                    "DELETE FROM environment_variables WHERE scope=?1 AND name=?2",
                    params![scope_key, owned],
                )?;
                Ok(())
            })
            .await?;
        self.journal(
            "variable.removed",
            format!("{}/{name}", scope.key()),
            json!({"was_secret": stored.is_secret()}),
        )
        .await
    }
}

impl EnvironmentService {
    pub(super) async fn secret_addresses(&self) -> Result<Vec<SecretAddress>> {
        Ok(self
            .store
            .call(|connection, _| {
                let mut statement = connection.prepare(
                    "SELECT scope,name FROM environment_variables WHERE is_secret=1 ORDER BY scope,name",
                )?;
                let rows = statement
                    .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                Ok(rows
                    .into_iter()
                    .map(|(scope, name)| SecretAddress::variable(&scope, &name))
                    .collect())
            })
            .await?)
    }
}
