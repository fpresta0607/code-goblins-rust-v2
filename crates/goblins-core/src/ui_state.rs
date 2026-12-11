use crate::state::{StateError, StateStore};
use rusqlite::params;
use std::collections::BTreeMap;
use thiserror::Error;

const PREFIX: &str = "ui:";
pub const MAX_ENTRIES: usize = 256;
pub const MAX_KEY_BYTES: usize = 64;
pub const MAX_VALUE_BYTES: usize = 512 * 1024;

pub type Result<T> = std::result::Result<T, UiStateError>;

#[derive(Debug, Error)]
pub enum UiStateError {
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    State(#[from] StateError),
}

impl From<rusqlite::Error> for UiStateError {
    fn from(error: rusqlite::Error) -> Self {
        Self::State(error.into())
    }
}

impl From<serde_json::Error> for UiStateError {
    fn from(error: serde_json::Error) -> Self {
        Self::State(error.into())
    }
}

#[derive(Clone)]
pub struct UiState {
    store: StateStore,
}

fn checked_key(key: &str) -> Result<()> {
    let is_named = !key.is_empty()
        && key.len() <= MAX_KEY_BYTES
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte));
    if is_named {
        Ok(())
    } else {
        Err(UiStateError::Invalid(format!(
            "a Home entry is named with up to {MAX_KEY_BYTES} letters, digits, dots, dashes or underscores"
        )))
    }
}

impl UiState {
    pub fn new(store: StateStore) -> Self {
        Self { store }
    }

    pub async fn entries(&self) -> Result<BTreeMap<String, String>> {
        let rows = self
            .store
            .call(|db, _| {
                let mut statement = db.prepare(
                    "SELECT substr(key,4),value FROM owner_settings_v1 WHERE substr(key,1,3)=?1",
                )?;
                let rows = statement
                    .query_map([PREFIX], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .await?;
        rows.into_iter()
            .map(|(key, value)| Ok((key, serde_json::from_str(&value)?)))
            .collect()
    }

    pub async fn put(&self, key: &str, value: &str) -> Result<()> {
        checked_key(key)?;
        if value.is_empty() {
            let key = format!("{PREFIX}{key}");
            self.store
                .call(move |db, _| {
                    db.execute("DELETE FROM owner_settings_v1 WHERE key=?1", params![key])?;
                    Ok(())
                })
                .await?;
            return Ok(());
        }
        if value.len() > MAX_VALUE_BYTES {
            return Err(UiStateError::Invalid(format!(
                "a Home entry holds at most {MAX_VALUE_BYTES} bytes"
            )));
        }
        let key = format!("{PREFIX}{key}");
        let value = serde_json::to_string(value)?;
        let is_full = self
            .store
            .call(move |db, clock| {
                let kept: i64 = db.query_row(
                    "SELECT count(*) FROM owner_settings_v1 WHERE substr(key,1,3)=?1 AND key<>?2",
                    params![PREFIX, key],
                    |row| row.get(0),
                )?;
                if kept >= MAX_ENTRIES as i64 {
                    return Ok(true);
                }
                db.execute(
                    "INSERT INTO owner_settings_v1(key,value,updated_at_ms) VALUES(?1,?2,?3)
                     ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at_ms=excluded.updated_at_ms",
                    params![key, value, clock.now_ms()],
                )?;
                Ok(false)
            })
            .await?;
        if is_full {
            return Err(UiStateError::Invalid(format!(
                "Home keeps at most {MAX_ENTRIES} entries"
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept() -> (tempfile::TempDir, UiState) {
        let directory = tempfile::tempdir().unwrap();
        let store = StateStore::open(directory.path().join("state.sqlite3")).unwrap();
        (directory, UiState::new(store))
    }

    #[tokio::test]
    async fn an_entry_is_kept_and_replaced() {
        let (_directory, state) = kept();

        state.put("goblins-drafts", "[1]").await.unwrap();
        state.put("goblins-drafts", "[2]").await.unwrap();
        state.put("goblins-tiles", "{}").await.unwrap();

        let entries = state.entries().await.unwrap();
        assert_eq!(
            entries,
            BTreeMap::from([
                ("goblins-drafts".to_string(), "[2]".to_string()),
                ("goblins-tiles".to_string(), "{}".to_string()),
            ])
        );
    }

    #[tokio::test]
    async fn an_empty_value_forgets_the_entry_and_leaves_the_others() {
        let (_directory, state) = kept();
        state.put("draft.one", "[1]").await.unwrap();
        state.put("draft.two", "[2]").await.unwrap();

        state.put("draft.one", "").await.unwrap();
        state.put("draft.never-kept", "").await.unwrap();

        assert_eq!(
            state.entries().await.unwrap(),
            BTreeMap::from([("draft.two".to_string(), "[2]".to_string())])
        );
    }

    #[tokio::test]
    async fn entries_never_read_the_owner_settings_beside_them() {
        let (_directory, state) = kept();
        state
            .store
            .call(|db, _| {
                db.execute(
                    "INSERT INTO owner_settings_v1(key,value,updated_at_ms) VALUES('retention','{}',0)",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        assert!(state.entries().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_bad_name_an_oversized_value_and_one_entry_too_many_are_refused() {
        let (_directory, state) = kept();
        for key in 0..MAX_ENTRIES {
            state.put(&format!("entry-{key}"), "x").await.unwrap();
        }

        let refusals = [
            state.put("../escape", "x").await,
            state.put("", "x").await,
            state.put("big", &"x".repeat(MAX_VALUE_BYTES + 1)).await,
            state.put("one-too-many", "x").await,
        ];

        for refusal in refusals {
            assert!(
                matches!(refusal, Err(UiStateError::Invalid(_))),
                "{refusal:?}"
            );
        }
        state.put("entry-0", "replaced").await.unwrap();
        assert_eq!(state.entries().await.unwrap().len(), MAX_ENTRIES);
    }
}
