use crate::state::{Result, Schema, StateStore};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

pub(crate) const SCHEMA: Schema = Schema {
    module: "decided_by",
    migrations: &["CREATE TABLE IF NOT EXISTS decided_by_v1(
            kind TEXT NOT NULL CHECK(kind IN ('question','permission','approval','proposal')),
            subject TEXT NOT NULL,
            client TEXT NOT NULL CHECK(json_valid(client)),
            decided_at_ms INTEGER NOT NULL,
            PRIMARY KEY(kind,subject));"],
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

fn subject(keys: &[&str]) -> String {
    keys.join("/")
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
            subject(keys),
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
            params![decision.kind(), subject(keys)],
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
                    subject(&keys),
                    serde_json::to_string(&client)?,
                    clock.now_ms()
                ],
            )?;
            Ok(())
        })
        .await
}
