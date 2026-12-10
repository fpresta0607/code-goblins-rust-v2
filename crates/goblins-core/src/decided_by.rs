use crate::state::{Result, Schema, StateStore};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub(crate) const SCHEMA: Schema = Schema {
    module: "decided_by",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS decided_by_v1(
            kind TEXT NOT NULL CHECK(kind IN ('question','permission','approval','proposal')),
            subject TEXT NOT NULL,
            client TEXT NOT NULL CHECK(json_valid(client)),
            decided_at_ms INTEGER NOT NULL,
            PRIMARY KEY(kind,subject));",
        "CREATE TABLE IF NOT EXISTS started_by_v1(
            session_id TEXT PRIMARY KEY,
            client TEXT NOT NULL CHECK(json_valid(client)),
            started_at_ms INTEGER NOT NULL);",
    ],
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "client", rename_all = "snake_case", deny_unknown_fields)]
pub enum Client {
    Desktop,
    Phone { device_id: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Question,
    Permission,
    Approval,
    Proposal,
}

impl Decision {
    fn kind(self) -> &'static str {
        match self {
            Self::Question => "question",
            Self::Permission => "permission",
            Self::Approval => "approval",
            Self::Proposal => "proposal",
        }
    }
}

fn subject(keys: &[&str]) -> Result<String> {
    Ok(serde_json::to_string(keys)?)
}

pub(crate) fn record(
    db: &Connection,
    decision: Decision,
    keys: &[&str],
    client: &Client,
    now: i64,
) -> Result<()> {
    db.execute(
        "INSERT INTO decided_by_v1(kind,subject,client,decided_at_ms) VALUES(?1,?2,?3,?4)
         ON CONFLICT(kind,subject) DO NOTHING",
        params![
            decision.kind(),
            subject(keys)?,
            serde_json::to_string(client)?,
            now
        ],
    )?;
    Ok(())
}

pub(crate) fn read(db: &Connection, decision: Decision, keys: &[&str]) -> Result<Option<Client>> {
    let client: Option<String> = db
        .query_row(
            "SELECT client FROM decided_by_v1 WHERE kind=?1 AND subject=?2",
            params![decision.kind(), subject(keys)?],
            |row| row.get(0),
        )
        .optional()?;
    Ok(client.as_deref().map(serde_json::from_str).transpose()?)
}

pub async fn recorded(
    store: &StateStore,
    decision: Decision,
    keys: &[&str],
) -> Result<Option<Client>> {
    let keys: Vec<String> = keys.iter().map(|key| (*key).to_owned()).collect();
    store
        .call(move |db, _| {
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            read(db, decision, &keys)
        })
        .await
}

pub(crate) fn record_start(
    db: &Connection,
    session_id: &str,
    client: &Client,
    now: i64,
) -> Result<()> {
    db.execute(
        "INSERT INTO started_by_v1(session_id,client,started_at_ms) VALUES(?1,?2,?3)
         ON CONFLICT(session_id) DO NOTHING",
        params![session_id, serde_json::to_string(client)?, now],
    )?;
    Ok(())
}

pub async fn sessions_started_by(store: &StateStore, client: &Client) -> Result<Vec<String>> {
    let client = serde_json::to_string(client)?;
    store
        .call(move |db, _| {
            Ok(db
                .prepare(
                    "SELECT session_id FROM started_by_v1 WHERE client=?1
                     ORDER BY started_at_ms,session_id",
                )?
                .query_map([client], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
}

pub(crate) async fn record_before_effect(
    store: &StateStore,
    decision: Decision,
    keys: &[&str],
    client: Client,
) -> Result<()> {
    let keys: Vec<String> = keys.iter().map(|key| (*key).to_owned()).collect();
    store
        .call(move |db, clock| {
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            db.execute(
                "INSERT INTO decided_by_v1(kind,subject,client,decided_at_ms) VALUES(?1,?2,?3,?4)
                 ON CONFLICT(kind,subject) DO UPDATE SET client=excluded.client,decided_at_ms=excluded.decided_at_ms",
                params![
                    decision.kind(),
                    subject(&keys)?,
                    serde_json::to_string(&client)?,
                    clock.now_ms()
                ],
            )?;
            Ok(())
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn key_lists_that_join_to_the_same_text_never_share_a_record() {
        let directory = tempfile::tempdir().unwrap();
        let store = StateStore::open(directory.path().join("state.sqlite3")).unwrap();
        let phone = Client::Phone {
            device_id: "phone-1".into(),
        };
        let first_decider = phone.clone();

        store
            .call(move |db, clock| {
                record(
                    db,
                    Decision::Question,
                    &["a/b", "c"],
                    &first_decider,
                    clock.now_ms(),
                )?;
                record(
                    db,
                    Decision::Question,
                    &["a", "b/c"],
                    &Client::Desktop,
                    clock.now_ms(),
                )
            })
            .await
            .unwrap();
        let first = recorded(&store, Decision::Question, &["a/b", "c"])
            .await
            .unwrap();
        let second = recorded(&store, Decision::Question, &["a", "b/c"])
            .await
            .unwrap();

        assert_eq!(first, Some(phone));
        assert_eq!(second, Some(Client::Desktop));
    }
}
