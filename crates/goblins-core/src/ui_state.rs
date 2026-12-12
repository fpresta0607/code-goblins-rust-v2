use crate::state::{StateError, StateStore};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

const PREFIX: &str = "ui:";
pub const MAX_ENTRIES: usize = 256;
pub const MAX_KEY_BYTES: usize = 64;
pub const MAX_VALUE_BYTES: usize = 512 * 1024;

pub type Result<T> = std::result::Result<T, UiStateError>;

#[derive(Debug, Error)]
pub enum UiStateError {
    #[error("this entry has changed in another window")]
    Conflict,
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

#[derive(Serialize, Default)]
pub struct Snapshot {
    pub entries: BTreeMap<String, String>,
    pub revisions: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub key: String,
    pub value: String,
    pub base: String,
    pub writer: String,
    pub sequence: u64,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Stored {
    Legacy(String),
    Changed(Change),
}

impl Change {
    fn revision(&self) -> String {
        format!("{}:{}", self.writer, self.sequence)
    }

    fn replaces(&self, current: Option<&Stored>) -> bool {
        match current {
            None => self.base.is_empty(),
            Some(Stored::Legacy(_)) => self.base == "legacy",
            Some(Stored::Changed(previous)) if previous.writer == self.writer => {
                self.sequence > previous.sequence
                    && (self.base == previous.revision() || self.base == previous.base)
            }
            Some(Stored::Changed(previous)) => self.base == previous.revision(),
        }
    }
}

impl UiState {
    pub fn new(store: StateStore) -> Self {
        Self { store }
    }

    pub async fn snapshot(&self) -> Result<Snapshot> {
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
        let mut snapshot = Snapshot::default();
        for (key, raw) in rows {
            let (revision, value) = match serde_json::from_str(&raw)? {
                Stored::Legacy(value) => ("legacy".into(), value),
                Stored::Changed(change) => (change.revision(), change.value),
            };
            snapshot.revisions.insert(key.clone(), revision);
            if !value.is_empty() {
                snapshot.entries.insert(key, value);
            }
        }
        Ok(snapshot)
    }

    pub async fn put(&self, change: Change) -> Result<()> {
        checked_key(&change.key)?;
        checked_key(&change.writer)?;
        if change.base.len() > MAX_KEY_BYTES + 21 || change.sequence == 0 {
            return Err(UiStateError::Invalid("invalid Home revision".into()));
        }
        if change.value.len() > MAX_VALUE_BYTES {
            return Err(UiStateError::Invalid(format!(
                "a Home entry holds at most {MAX_VALUE_BYTES} bytes"
            )));
        }
        let key = format!("{PREFIX}{}", change.key);
        self.store.call(move |db, clock| {
            let transaction = db.transaction()?;
            let raw: Option<String> = transaction.query_row(
                "SELECT value FROM owner_settings_v1 WHERE key=?1", [&key], |row| row.get(0)
            ).optional()?;
            let current = raw.as_deref().map(serde_json::from_str).transpose()?;
            if !change.replaces(current.as_ref()) {
                return Ok(Err(UiStateError::Conflict));
            }
            if !change.value.is_empty() {
                let kept: i64 = transaction.query_row(
                    "SELECT count(*) FROM owner_settings_v1 WHERE substr(key,1,3)=?1 AND key<>?2
                     AND json_extract(value,'$.value') IS NOT ''",
                    params![PREFIX, key],
                    |row| row.get(0),
                )?;
                if kept >= MAX_ENTRIES as i64 {
                    return Ok(Err(UiStateError::Invalid(format!(
                        "Home keeps at most {MAX_ENTRIES} entries"
                    ))));
                }
            }
            transaction.execute(
                "INSERT INTO owner_settings_v1(key,value,updated_at_ms) VALUES(?1,?2,?3)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at_ms=excluded.updated_at_ms",
                params![key, serde_json::to_string(&change)?, clock.now_ms()],
            )?;
            transaction.commit()?;
            Ok(Ok(()))
        }).await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn put(state: &UiState, key: &str, value: &str) -> Result<()> {
        let base = state
            .snapshot()
            .await?
            .revisions
            .remove(key)
            .unwrap_or_default();
        state
            .put(Change {
                key: key.into(),
                value: value.into(),
                writer: uuid::Uuid::new_v4().to_string(),
                sequence: 1,
                base,
            })
            .await
    }

    fn kept() -> (tempfile::TempDir, UiState) {
        let directory = tempfile::tempdir().unwrap();
        let store = StateStore::open(directory.path().join("state.sqlite3")).unwrap();
        (directory, UiState::new(store))
    }

    #[tokio::test]
    async fn an_entry_is_kept_and_replaced() {
        let (_directory, state) = kept();

        put(&state, "goblins-drafts", "[1]").await.unwrap();
        put(&state, "goblins-drafts", "[2]").await.unwrap();
        put(&state, "goblins-tiles", "{}").await.unwrap();

        let entries = state.snapshot().await.unwrap().entries;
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
        put(&state, "draft.one", "[1]").await.unwrap();
        put(&state, "draft.two", "[2]").await.unwrap();

        put(&state, "draft.one", "").await.unwrap();
        put(&state, "draft.never-kept", "").await.unwrap();

        assert_eq!(
            state.snapshot().await.unwrap().entries,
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

        assert!(state.snapshot().await.unwrap().entries.is_empty());
    }

    #[tokio::test]
    async fn a_bad_name_an_oversized_value_and_one_entry_too_many_are_refused() {
        let (_directory, state) = kept();
        for key in 0..MAX_ENTRIES {
            put(&state, &format!("entry-{key}"), "x").await.unwrap();
        }

        let refusals = [
            put(&state, "../escape", "x").await,
            put(&state, "", "x").await,
            put(&state, "big", &"x".repeat(MAX_VALUE_BYTES + 1)).await,
            put(&state, "one-too-many", "x").await,
        ];

        for refusal in refusals {
            assert!(
                matches!(refusal, Err(UiStateError::Invalid(_))),
                "{refusal:?}"
            );
        }
        put(&state, "entry-0", "replaced").await.unwrap();
        assert_eq!(state.snapshot().await.unwrap().entries.len(), MAX_ENTRIES);
    }
}
