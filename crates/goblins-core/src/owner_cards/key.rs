use super::{CardError, text::plain_line};
use crate::{
    environment::{EnvironmentService, Scope, Variable, agent_in, known_provider},
    harness::chat_executable,
    integrations::{variable_loads_code, variable_name},
    projects::{ProjectService, validate_id},
    state::{Result as StateResult, StateError, StateStore},
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

const MAX_TEXT_BYTES: usize = 240;
const MAX_OPEN_PER_CHAT: i64 = 3;
const MAX_OPEN: i64 = 16;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CredentialNames {
    names: Vec<String>,
    prefixes: Vec<String>,
}

fn is_credential_name(variable: &str) -> bool {
    static NAMES: OnceLock<CredentialNames> = OnceLock::new();
    let listed = NAMES.get_or_init(|| {
        serde_json::from_str(include_str!("../../catalog/credential-names.json"))
            .expect("the embedded credential names parse")
    });
    let upper = variable.to_ascii_uppercase();
    listed.names.contains(&upper)
        || listed
            .prefixes
            .iter()
            .any(|prefix| upper.starts_with(prefix))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case", deny_unknown_fields)]
pub enum Asker {
    Ceo {
        chat_id: String,
    },
    Goblin {
        chat_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task_id: Option<String>,
    },
}

impl Asker {
    fn chat_id(&self) -> &str {
        match self {
            Self::Ceo { chat_id } | Self::Goblin { chat_id, .. } => chat_id,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyAsk {
    pub id: String,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub variable: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum KeyNeed {
    ProviderKey { provider: String },
    ProjectSecret { variable: String, agent_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KeyNeedView {
    ProviderKey {
        provider: String,
        provider_name: String,
    },
    ProjectSecret {
        variable: String,
        agent_ids: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyCard {
    pub id: String,
    pub project_id: String,
    pub asked_by: Asker,
    pub need: KeyNeedView,
    pub receives: String,
    pub why: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyState {
    Waiting,
    Saved,
    Declined,
}

#[derive(Debug, Clone, Serialize)]
pub struct KeyReply {
    pub id: String,
    pub state: KeyState,
}

struct OpenKey {
    id: String,
    project_id: String,
    asker: Asker,
    need: KeyNeed,
    why: String,
    created_at_ms: i64,
}

#[derive(Clone)]
pub struct KeyRequests {
    store: StateStore,
    projects: Arc<ProjectService>,
    agents_directory: PathBuf,
}

fn card_id(chat_id: &str, request_id: &str) -> Result<String, CardError> {
    Ok(format!(
        "key-{}",
        hex::encode(Sha256::digest(
            serde_json::to_string(&(chat_id, request_id))?.as_bytes()
        ))
    ))
}

fn need(ask: &KeyAsk, asker_agent: Option<String>) -> Result<KeyNeed, CardError> {
    match (&ask.provider, &ask.variable) {
        (Some(provider), None) => {
            known_provider(provider).ok_or_else(|| {
                CardError::Invalid("the provider is not in the provider catalog".into())
            })?;
            Ok(KeyNeed::ProviderKey {
                provider: provider.clone(),
            })
        }
        (None, Some(variable)) => {
            variable_name(variable).map_err(|_| {
                CardError::Invalid("the secret needs a usable variable name".into())
            })?;
            if is_credential_name(variable) {
                return Err(CardError::Invalid(format!(
                    "{variable} is a well-known credential name, which a goblin does not ask for"
                )));
            }
            if variable_loads_code(variable) {
                return Err(CardError::Invalid(format!(
                    "{variable} changes which program runs or what it loads, so it cannot be saved"
                )));
            }
            Ok(KeyNeed::ProjectSecret {
                variable: variable.clone(),
                agent_id: asker_agent.ok_or_else(|| {
                    CardError::Invalid(
                        "a project secret is delivered by agent, and this conversation runs no installed agent to deliver it to".into(),
                    )
                })?,
            })
        }
        _ => Err(CardError::Invalid(
            "a key request names either a provider or a project secret".into(),
        )),
    }
}

impl KeyRequests {
    pub fn new(store: StateStore, projects: Arc<ProjectService>, state_dir: &Path) -> Self {
        Self {
            store,
            projects,
            agents_directory: state_dir.join("agents"),
        }
    }

    async fn agent_of_chat(&self, chat_id: &str) -> Result<Option<String>, CardError> {
        let chat_id = chat_id.to_owned();
        let executable = self
            .store
            .call(move |db, _| chat_executable(db, &chat_id))
            .await?;
        Ok(executable.and_then(|executable| agent_in(&self.agents_directory, &executable)))
    }

    pub async fn ask(
        &self,
        asker: Asker,
        ask: KeyAsk,
        own_project: Option<String>,
    ) -> Result<KeyReply, CardError> {
        validate_id(&ask.id).map_err(|_| CardError::Invalid("invalid request id".into()))?;
        plain_line("why", &ask.why, MAX_TEXT_BYTES)?;
        let need = need(&ask, self.agent_of_chat(asker.chat_id()).await?)?;
        let project_id = match (own_project, ask.project_id.clone()) {
            (Some(own), Some(named)) if own != named => {
                return Err(CardError::Invalid(
                    "a goblin asks only for a key of its own project".into(),
                ));
            }
            (Some(own), _) => own,
            (None, Some(named)) => named,
            (None, None) => {
                return Err(CardError::Invalid(
                    "a key request names the project it is for".into(),
                ));
            }
        };
        self.projects
            .get(&project_id)
            .await
            .map_err(|_| CardError::Invalid("the project is not registered".into()))?;
        let (chat_id, request_id) = (asker.chat_id().to_owned(), ask.id);
        let id = card_id(&chat_id, &request_id)?;
        let stored_asker = serde_json::to_string(&asker)?;
        let stored_need = serde_json::to_string(&need)?;
        let why = ask.why;
        let reply_id = request_id.clone();
        let state = self
            .store
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let existing: Option<(String, String, String, String, String)> = tx
                    .query_row(
                        "SELECT asker,need,why,project_id,
                                CASE WHEN saved_at_ms IS NOT NULL THEN 'saved' WHEN declined_at_ms IS NOT NULL THEN 'declined' ELSE 'waiting' END
                         FROM owner_key_requests_v1 WHERE id=?1",
                        [&id],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
                    )
                    .optional()?;
                let state = match existing {
                    Some((asker, need, stored_why, project, answered)) => {
                        if asker != stored_asker
                            || need != stored_need
                            || stored_why != why
                            || project != project_id
                        {
                            return Err(StateError::InvalidInput(
                                "this request id already names a different request".into(),
                            ));
                        }
                        match answered.as_str() {
                            "saved" => KeyState::Saved,
                            "declined" => KeyState::Declined,
                            _ => KeyState::Waiting,
                        }
                    }
                    None => {
                        let open: i64 = tx.query_row(
                            "SELECT COUNT(*) FROM owner_key_requests_v1 WHERE chat_id=?1 AND saved_at_ms IS NULL AND declined_at_ms IS NULL",
                            [&chat_id],
                            |row| row.get(0),
                        )?;
                        if open >= MAX_OPEN_PER_CHAT {
                            return Err(StateError::InvalidInput(format!(
                                "{MAX_OPEN_PER_CHAT} key requests from this conversation already wait for the owner"
                            )));
                        }
                        let every_open: i64 = tx.query_row(
                            "SELECT COUNT(*) FROM owner_key_requests_v1 WHERE saved_at_ms IS NULL AND declined_at_ms IS NULL",
                            [],
                            |row| row.get(0),
                        )?;
                        if every_open >= MAX_OPEN {
                            return Err(StateError::InvalidInput(format!(
                                "{MAX_OPEN} key requests already wait for the owner"
                            )));
                        }
                        tx.execute(
                            "INSERT INTO owner_key_requests_v1(id,chat_id,request_id,asker,need,why,project_id,created_at_ms)
                             VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                            params![id, chat_id, request_id, stored_asker, stored_need, why, project_id, clock.now_ms()],
                        )?;
                        KeyState::Waiting
                    }
                };
                tx.commit()?;
                Ok(state)
            })
            .await
            .map_err(|error| match error {
                StateError::InvalidInput(message) => CardError::Invalid(message),
                other => other.into(),
            })?;
        Ok(KeyReply {
            id: reply_id,
            state,
        })
    }

    pub async fn decline(&self, id: &str) -> Result<(), CardError> {
        let key = id.to_owned();
        let found = self
            .store
            .call(move |db, clock| {
                Ok(db.execute(
                    "UPDATE owner_key_requests_v1 SET declined_at_ms=COALESCE(declined_at_ms,?2) WHERE id=?1",
                    params![key, clock.now_ms()],
                )?)
            })
            .await?;
        if found == 0 {
            return Err(CardError::NotFound(id.into()));
        }
        Ok(())
    }

    async fn open(&self) -> Result<Vec<OpenKey>, CardError> {
        let rows: Vec<(String, String, String, String, String, i64)> = self
            .store
            .call(|db, _| {
                Ok(db
                    .prepare(
                        "SELECT id,project_id,asker,need,why,created_at_ms FROM owner_key_requests_v1
                         WHERE saved_at_ms IS NULL AND declined_at_ms IS NULL ORDER BY created_at_ms,id",
                    )?
                    .query_map([], |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await?;
        rows.into_iter()
            .map(|(id, project_id, asker, need, why, created_at_ms)| {
                Ok(OpenKey {
                    id,
                    project_id,
                    asker: serde_json::from_str(&asker)?,
                    need: serde_json::from_str(&need)?,
                    why,
                    created_at_ms,
                })
            })
            .collect()
    }

    async fn stored(
        environment: &EnvironmentService,
        project_id: &str,
        name: &str,
    ) -> (Option<Variable>, Option<Variable>) {
        let named = async |scope: Scope| {
            environment
                .variables(&scope)
                .await
                .ok()?
                .into_iter()
                .find(|stored| stored.name == name)
        };
        (
            named(Scope::Project(project_id.to_owned())).await,
            named(Scope::AllProjects).await,
        )
    }

    pub async fn cards(&self, environment: &EnvironmentService) -> Result<Vec<KeyCard>, CardError> {
        let mut cards = Vec::new();
        for key in self.open().await? {
            let (is_saved, need, receives) = match key.need {
                KeyNeed::ProviderKey { provider } => {
                    let is_saved = environment
                        .key(&provider)
                        .await
                        .is_ok_and(|status| status.is_set);
                    let provider_name = known_provider(&provider)
                        .map(|known| known.name)
                        .unwrap_or_else(|| provider.clone());
                    let receives = format!(
                        "Every agent signed in with {provider_name} receives it, in every project"
                    );
                    let need = KeyNeedView::ProviderKey {
                        provider,
                        provider_name,
                    };
                    (is_saved, need, receives)
                }
                KeyNeed::ProjectSecret { variable, agent_id } => {
                    let (own, shared) = Self::stored(environment, &key.project_id, &variable).await;
                    let replaced = match (&own, &shared) {
                        (Some(_), _) => ", in place of the value saved for this project",
                        (None, Some(_)) => ", in place of the value all projects share",
                        (None, None) => "",
                    };
                    let held = own.or(shared);
                    let is_saved = held.as_ref().is_some_and(|stored| {
                        stored.is_secret() && stored.reaches(Some(&agent_id))
                    });
                    let agent_ids: Vec<String> = match held {
                        Some(stored) if stored.agent_ids.is_empty() => Vec::new(),
                        held => held
                            .into_iter()
                            .flat_map(|stored| stored.agent_ids)
                            .chain([agent_id])
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .collect(),
                    };
                    let project = self
                        .projects
                        .get(&key.project_id)
                        .await
                        .map(|project| project.name)
                        .unwrap_or_else(|_| key.project_id.clone());
                    let who = if agent_ids.is_empty() {
                        "Every conversation".to_owned()
                    } else {
                        format!("Every {} conversation", agent_ids.join(" and "))
                    };
                    let receives = format!("{who} in {project} receives it{replaced}");
                    (
                        is_saved,
                        KeyNeedView::ProjectSecret {
                            variable,
                            agent_ids,
                        },
                        receives,
                    )
                }
            };
            if is_saved {
                self.store
                    .call(move |db, clock| {
                        db.execute(
                            "UPDATE owner_key_requests_v1 SET saved_at_ms=?2 WHERE id=?1 AND saved_at_ms IS NULL",
                            params![key.id, clock.now_ms()],
                        )?;
                        Ok(())
                    })
                    .await?;
                continue;
            }
            cards.push(KeyCard {
                id: key.id,
                project_id: key.project_id,
                asked_by: key.asker,
                need,
                receives,
                why: key.why,
                created_at_ms: key.created_at_ms,
            });
        }
        Ok(cards)
    }
}

pub(crate) fn close_for_task(
    db: &rusqlite::Connection,
    task_id: &str,
    chat_ids: &[String],
    now: i64,
) -> StateResult<()> {
    db.execute(
        "UPDATE owner_key_requests_v1 SET declined_at_ms=?3
         WHERE saved_at_ms IS NULL AND declined_at_ms IS NULL
           AND (json_extract(asker,'$.task_id')=?1 OR chat_id IN (SELECT value FROM json_each(?2)))",
        params![task_id, serde_json::to_string(chat_ids)?, now],
    )?;
    Ok(())
}
