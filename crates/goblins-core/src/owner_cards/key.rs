use super::{
    CardError,
    run::{Asker, MAX_TEXT_BYTES},
    text::plain_line,
};
use crate::{
    environment::{EnvironmentService, Scope, known_provider},
    projects::{ProjectService, validate_id},
    state::{StateError, StateStore},
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Arc;

const MAX_OPEN_PER_CHAT: i64 = 8;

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
    ProjectSecret { variable: String },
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
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyCard {
    pub id: String,
    pub project_id: String,
    pub asked_by: Asker,
    pub need: KeyNeedView,
    pub why: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyState {
    Waiting,
    Saved,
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
}

fn card_id(chat_id: &str, request_id: &str) -> Result<String, CardError> {
    Ok(format!(
        "key-{}",
        hex::encode(Sha256::digest(
            serde_json::to_string(&(chat_id, request_id))?.as_bytes()
        ))
    ))
}

fn need(ask: &KeyAsk) -> Result<KeyNeed, CardError> {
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
            crate::integrations::variable_name(variable).map_err(|_| {
                CardError::Invalid("the secret needs a usable variable name".into())
            })?;
            Ok(KeyNeed::ProjectSecret {
                variable: variable.clone(),
            })
        }
        _ => Err(CardError::Invalid(
            "a key request names either a provider or a project secret".into(),
        )),
    }
}

impl KeyRequests {
    pub fn new(store: StateStore, projects: Arc<ProjectService>) -> Self {
        Self { store, projects }
    }

    pub async fn ask(
        &self,
        asker: Asker,
        ask: KeyAsk,
        own_project: Option<String>,
    ) -> Result<KeyReply, CardError> {
        validate_id(&ask.id).map_err(|_| CardError::Invalid("invalid request id".into()))?;
        plain_line("why", &ask.why, MAX_TEXT_BYTES)?;
        let need = need(&ask)?;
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
        let saved = self
            .store
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let existing: Option<(String, String, String, String, Option<i64>)> = tx
                    .query_row(
                        "SELECT asker,need,why,project_id,saved_at_ms FROM owner_key_requests_v1 WHERE id=?1",
                        [&id],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
                    )
                    .optional()?;
                let saved = match existing {
                    Some((asker, need, stored_why, project, saved_at_ms)) => {
                        if asker != stored_asker
                            || need != stored_need
                            || stored_why != why
                            || project != project_id
                        {
                            return Err(StateError::InvalidInput(
                                "this request id already names a different request".into(),
                            ));
                        }
                        saved_at_ms.is_some()
                    }
                    None => {
                        let open: i64 = tx.query_row(
                            "SELECT COUNT(*) FROM owner_key_requests_v1 WHERE chat_id=?1 AND saved_at_ms IS NULL",
                            [&chat_id],
                            |row| row.get(0),
                        )?;
                        if open >= MAX_OPEN_PER_CHAT {
                            return Err(StateError::InvalidInput(format!(
                                "{MAX_OPEN_PER_CHAT} key requests from this conversation already wait for the owner"
                            )));
                        }
                        tx.execute(
                            "INSERT INTO owner_key_requests_v1(id,chat_id,request_id,asker,need,why,project_id,created_at_ms)
                             VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                            params![id, chat_id, request_id, stored_asker, stored_need, why, project_id, clock.now_ms()],
                        )?;
                        false
                    }
                };
                tx.commit()?;
                Ok(saved)
            })
            .await
            .map_err(|error| match error {
                StateError::InvalidInput(message) => CardError::Invalid(message),
                other => other.into(),
            })?;
        Ok(KeyReply {
            id: reply_id,
            state: if saved {
                KeyState::Saved
            } else {
                KeyState::Waiting
            },
        })
    }

    async fn open(&self) -> Result<Vec<OpenKey>, CardError> {
        let rows: Vec<(String, String, String, String, String, i64)> = self
            .store
            .call(|db, _| {
                Ok(db
                    .prepare(
                        "SELECT id,project_id,asker,need,why,created_at_ms FROM owner_key_requests_v1
                         WHERE saved_at_ms IS NULL ORDER BY created_at_ms,id",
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

    async fn is_saved(environment: &EnvironmentService, key: &OpenKey) -> bool {
        match &key.need {
            KeyNeed::ProviderKey { provider } => environment
                .key(provider)
                .await
                .is_ok_and(|status| status.is_set),
            KeyNeed::ProjectSecret { variable } => {
                for scope in [Scope::Project(key.project_id.clone()), Scope::AllProjects] {
                    if environment.variables(&scope).await.is_ok_and(|variables| {
                        variables
                            .iter()
                            .any(|stored| &stored.name == variable && stored.is_secret())
                    }) {
                        return true;
                    }
                }
                false
            }
        }
    }

    pub async fn cards(&self, environment: &EnvironmentService) -> Result<Vec<KeyCard>, CardError> {
        let mut cards = Vec::new();
        for key in self.open().await? {
            if Self::is_saved(environment, &key).await {
                let id = key.id.clone();
                self.store
                    .call(move |db, clock| {
                        db.execute(
                            "UPDATE owner_key_requests_v1 SET saved_at_ms=?2 WHERE id=?1 AND saved_at_ms IS NULL",
                            params![id, clock.now_ms()],
                        )?;
                        Ok(())
                    })
                    .await?;
                continue;
            }
            let need = match key.need {
                KeyNeed::ProviderKey { provider } => KeyNeedView::ProviderKey {
                    provider_name: known_provider(&provider)
                        .map(|known| known.name)
                        .unwrap_or_else(|| provider.clone()),
                    provider,
                },
                KeyNeed::ProjectSecret { variable } => KeyNeedView::ProjectSecret { variable },
            };
            cards.push(KeyCard {
                id: key.id,
                project_id: key.project_id,
                asked_by: key.asker,
                need,
                why: key.why,
                created_at_ms: key.created_at_ms,
            });
        }
        Ok(cards)
    }
}
