//! The installation has one owner-selected CEO conversation. Existing task and
//! chat services retain ownership of provider sessions and execution policy.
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
}
