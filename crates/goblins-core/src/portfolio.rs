//! The installation has one owner-selected CEO conversation at a time. Existing
//! task and chat services retain ownership of provider sessions and execution
//! policy. A conversation that can take no more turns is succeeded, never
//! extended or deleted, so its history stays readable.
use crate::state::{Result, StateError, StateStore};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CeoBinding {
    pub project_id: String,
    pub chat_id: String,
}

pub struct Portfolio(StateStore);

impl Portfolio {
    pub async fn open(store: StateStore) -> Result<Self> {
        store
            .call(|db, _| {
                db.execute_batch(
                    "CREATE TABLE IF NOT EXISTS portfolio_ceo_v1 (
                singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                project_id TEXT NOT NULL REFERENCES projects_v1(id),
                chat_id TEXT NOT NULL REFERENCES harness_chats(id)
            );
            CREATE TABLE IF NOT EXISTS portfolio_ceo_history_v1 (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                project_id TEXT NOT NULL,
                chat_id TEXT NOT NULL,
                replaced_at_ms INTEGER NOT NULL
            );",
                )?;
                Ok(())
            })
            .await?;
        Ok(Self(store))
    }

    pub async fn ceo(&self) -> Result<Option<CeoBinding>> {
        self.0
            .call(|db, _| {
                Ok(db
                    .query_row(
                        "SELECT project_id, chat_id FROM portfolio_ceo_v1 WHERE singleton=1",
                        [],
                        |r| {
                            Ok(CeoBinding {
                                project_id: r.get(0)?,
                                chat_id: r.get(1)?,
                            })
                        },
                    )
                    .optional()?)
            })
            .await
    }

    pub async fn bind(&self, binding: CeoBinding) -> Result<CeoBinding> {
        self.0
            .call(move |db, _| {
                let tx = db.transaction()?;
                tx.execute(
                    "INSERT INTO portfolio_ceo_v1(singleton,project_id,chat_id) VALUES(1,?1,?2)
                        ON CONFLICT(singleton) DO NOTHING",
                    params![binding.project_id, binding.chat_id],
                )?;
                let existing = tx.query_row(
                    "SELECT project_id,chat_id FROM portfolio_ceo_v1 WHERE singleton=1",
                    [],
                    |r| {
                        Ok(CeoBinding {
                            project_id: r.get(0)?,
                            chat_id: r.get(1)?,
                        })
                    },
                )?;
                if existing != binding {
                    return Err(StateError::InvalidInput(
                        "a different CEO conversation is already assigned".into(),
                    ));
                }
                tx.commit()?;
                Ok(existing)
            })
            .await
    }

    /// Hand the CEO role to another conversation of the same project. The
    /// caller names the conversation being replaced, so a stale request or a
    /// second client cannot hand over twice. The earlier conversation is kept
    /// and recorded; it holds no CEO authority afterwards.
    pub async fn succeed(
        &self,
        current: CeoBinding,
        successor_chat_id: String,
    ) -> Result<CeoBinding> {
        if current.chat_id == successor_chat_id {
            return Err(StateError::InvalidInput(
                "a CEO conversation cannot succeed itself".into(),
            ));
        }
        self.0
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let existing = tx
                    .query_row(
                        "SELECT project_id,chat_id FROM portfolio_ceo_v1 WHERE singleton=1",
                        [],
                        |r| {
                            Ok(CeoBinding {
                                project_id: r.get(0)?,
                                chat_id: r.get(1)?,
                            })
                        },
                    )
                    .optional()?
                    .ok_or_else(|| StateError::InvalidInput("no CEO is assigned".into()))?;
                let successor = CeoBinding {
                    project_id: current.project_id.clone(),
                    chat_id: successor_chat_id,
                };
                let last_replaced: Option<String> = tx
                    .query_row(
                        "SELECT chat_id FROM portfolio_ceo_history_v1 ORDER BY seq DESC LIMIT 1",
                        [],
                        |r| r.get(0),
                    )
                    .optional()?;
                if existing == successor && last_replaced.as_ref() == Some(&current.chat_id) {
                    return Ok(existing);
                }
                if existing != current {
                    return Err(StateError::InvalidInput(
                        "the CEO assignment changed; refresh before handing it over".into(),
                    ));
                }
                tx.execute(
                    "UPDATE portfolio_ceo_v1 SET chat_id=?1 WHERE singleton=1",
                    [&successor.chat_id],
                )?;
                tx.execute(
                    "INSERT INTO portfolio_ceo_history_v1(project_id,chat_id,replaced_at_ms) VALUES(?1,?2,?3)",
                    params![current.project_id, current.chat_id, clock.now_ms()],
                )?;
                tx.commit()?;
                Ok(successor)
            })
            .await
    }

    /// Earlier CEO conversations, most recently replaced first.
    pub async fn predecessors(&self) -> Result<Vec<String>> {
        self.0
            .call(|db, _| {
                let mut statement =
                    db.prepare("SELECT chat_id FROM portfolio_ceo_history_v1 ORDER BY seq DESC")?;
                Ok(statement
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await
    }
}
