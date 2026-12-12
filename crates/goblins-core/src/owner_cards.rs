mod budget;
mod key;
mod text;

pub use budget::{BudgetCard, quest_cards};
pub(crate) use key::close_for_task;
pub use key::{Asker, KeyAsk, KeyCard, KeyNeedView, KeyReply, KeyRequests, KeyState};
pub(crate) use text::card_words;

use crate::{
    state::{Schema, StateError, StateStore},
    updates::{UpdateState, UpdatesReport},
};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use thiserror::Error;

pub const MAX_CARDS: usize = 64;

pub(crate) const SCHEMA: Schema = Schema {
    module: "owner_cards",
    migrations: &["CREATE TABLE IF NOT EXISTS owner_key_requests_v1(
            id TEXT PRIMARY KEY NOT NULL,
            chat_id TEXT NOT NULL,
            request_id TEXT NOT NULL,
            asker TEXT NOT NULL CHECK(json_valid(asker)),
            need TEXT NOT NULL CHECK(json_valid(need)),
            why TEXT NOT NULL,
            project_id TEXT NOT NULL,
            saved_at_ms INTEGER,
            declined_at_ms INTEGER,
            created_at_ms INTEGER NOT NULL,
            UNIQUE(chat_id,request_id));",
        "CREATE TABLE dismissed_notices_v1(id TEXT PRIMARY KEY);
         INSERT INTO dismissed_notices_v1(id)
            SELECT 'notice-landed-' || id FROM merge_train_v1 WHERE state='landed';
         CREATE TABLE ready_updates_v1(id TEXT PRIMARY KEY, name TEXT NOT NULL, version TEXT NOT NULL, created_at_ms INTEGER NOT NULL);",
    ],
};

#[derive(Debug, Error)]
pub enum CardError {
    #[error("invalid card request: {0}")]
    Invalid(String),
    #[error("card does not exist: {0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error(transparent)]
    State(#[from] StateError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Card {
    SignIn(crate::agents::SignInCard),
    Elicitation(crate::agents::ElicitationCard),
    Key(KeyCard),
    Spend(crate::agents::SpendCard),
    BudgetSpent(BudgetCard),
    MissingAcceptanceChecks(BudgetCard),
    Review {
        id: String,
        entry_id: String,
        project_id: String,
        task_id: String,
        title: String,
        head: String,
        gate_id: String,
        sha256: String,
        created_at_ms: i64,
    },
    Shipped {
        id: String,
        task_id: String,
        title: String,
        created_at_ms: i64,
    },
    CeoStopped {
        id: String,
        state: String,
        created_at_ms: i64,
    },
    UpdateReady {
        id: String,
        name: String,
        version: String,
        created_at_ms: i64,
    },
}

fn notice_id(source: &str, item: &str, revision: &str) -> String {
    let digest = Sha256::digest(format!("{source}:{item}:{revision}"));
    format!("notice-{digest:x}")
}

pub async fn record_updates(
    store: &StateStore,
    report: &UpdatesReport,
) -> crate::state::Result<()> {
    let ready = report
        .updates
        .iter()
        .filter(|update| update.state == UpdateState::Ready)
        .map(|update| {
            (
                notice_id(
                    &format!("{:?}-{:?}", update.kind, update.part),
                    &update.id,
                    &update.available_version,
                ),
                card_words(&update.name),
                card_words(&update.available_version),
            )
        })
        .collect::<Vec<_>>();
    store
        .call(move |db, clock| {
            let tx = db.transaction()?;
            let ids = ready.iter().map(|(id, _, _)| id).collect::<Vec<_>>();
            tx.execute(
                "DELETE FROM ready_updates_v1 WHERE id NOT IN (SELECT value FROM json_each(?1))",
                [serde_json::to_string(&ids)?],
            )?;
            for (id, name, version) in ready {
                tx.execute(
                    "INSERT OR IGNORE INTO ready_updates_v1 VALUES(?1,?2,?3,?4)",
                    params![id, name, version, clock.now_ms()],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await
}

pub async fn decisions(store: &StateStore) -> crate::state::Result<Vec<Card>> {
    store.call(|db, _| read_decisions(db)).await
}

fn read_decisions(db: &rusqlite::Connection) -> crate::state::Result<Vec<Card>> {
    let mut cards = Vec::new();
    let stopped = db.query_row(
            "SELECT chat_id,id,json_extract(stored,'$.record.state'),json_extract(stored,'$.record.updated_at_ms')
             FROM harness_turns WHERE chat_id=(SELECT chat_id FROM portfolio_ceo_v1 WHERE singleton=1)
             ORDER BY ordinal DESC LIMIT 1",
            [],
            |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,i64>(3)?))
        ).optional()?;
    if let Some((chat, turn, state, created_at_ms)) = stopped
        && matches!(state.as_str(), "failed" | "cancelled" | "uncertain")
    {
        let id = notice_id("stopped", &chat, &turn);
        let dismissed: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM dismissed_notices_v1 WHERE id=?1)",
            [&id],
            |row| row.get(0),
        )?;
        if !dismissed {
            cards.push(Card::CeoStopped {
                id,
                state,
                created_at_ms,
            });
        }
    }
    let mut entries = db.prepare(
        "SELECT m.id,m.project_id,m.task_id,json_extract(m.data,'$.title'),
                json_extract(m.data,'$.head'),json_extract(m.data,'$.gate_id'),
                COALESCE(json_extract(t.stored,'$.record.updated_at_ms'),0)
             FROM merge_train_v1 m LEFT JOIN autonomous_tasks_v1 t ON t.id=m.task_id
             WHERE m.state='awaiting_owner'
             ORDER BY m.position,m.id",
    )?;
    let mut rows = entries.query([])?;
    while let Some(row) = rows.next()? {
        let (Some(head), Some(gate_id)) = (
            row.get::<_, Option<String>>(4)?,
            row.get::<_, Option<String>>(5)?,
        ) else {
            continue;
        };
        let project_id: String = row.get(1)?;
        let task_id: String = row.get(2)?;
        let sha256 = crate::rules::critical_merge_digest(&project_id, &task_id, &gate_id, &head);
        let approved: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM rule_changes_v1 WHERE project_id=?1 AND sha256=?2)",
            params![project_id, sha256],
            |row| row.get(0),
        )?;
        if !approved {
            cards.push(Card::Review {
                id: format!("review-{sha256}"),
                entry_id: row.get(0)?,
                project_id,
                task_id,
                title: card_words(&row.get::<_, String>(3)?),
                head,
                gate_id,
                sha256,
                created_at_ms: row.get(6)?,
            });
        }
    }
    let mut updates = db.prepare(
        "SELECT id,name,version,created_at_ms FROM ready_updates_v1
             WHERE id NOT IN (SELECT id FROM dismissed_notices_v1) ORDER BY id LIMIT ?1",
    )?;
    for row in updates.query_map([MAX_CARDS as i64], |row| {
        Ok(Card::UpdateReady {
            id: row.get(0)?,
            name: row.get(1)?,
            version: row.get(2)?,
            created_at_ms: row.get(3)?,
        })
    })? {
        cards.push(row?);
    }
    let mut shipped = db.prepare(
            "SELECT 'notice-landed-'||m.id,m.task_id,json_extract(m.data,'$.title'),
                COALESCE(json_extract(t.stored,'$.record.updated_at_ms'),0)
             FROM merge_train_v1 m LEFT JOIN autonomous_tasks_v1 t ON t.id=m.task_id
             WHERE m.state='landed' AND 'notice-landed-'||m.id NOT IN (SELECT id FROM dismissed_notices_v1)
             ORDER BY m.rowid DESC LIMIT ?1"
        )?;
    for row in shipped.query_map([MAX_CARDS as i64], |row| {
        Ok(Card::Shipped {
            id: row.get(0)?,
            task_id: row.get(1)?,
            title: card_words(&row.get::<_, String>(2)?),
            created_at_ms: row.get(3)?,
        })
    })? {
        cards.push(row?);
    }
    Ok(cards)
}

impl Card {
    fn notice(&self) -> Option<&String> {
        match self {
            Self::Shipped { id, .. }
            | Self::UpdateReady { id, .. }
            | Self::CeoStopped { id, .. } => Some(id),
            _ => None,
        }
    }
}

pub async fn dismiss(store: &StateStore, id: String) -> crate::state::Result<()> {
    if !decisions(store)
        .await?
        .iter()
        .any(|card| card.notice() == Some(&id))
    {
        return Err(StateError::InvalidInput("no such notice".into()));
    }
    store
        .call(move |db, _| {
            db.execute(
                "INSERT OR IGNORE INTO dismissed_notices_v1 VALUES(?1)",
                [id],
            )?;
            Ok(())
        })
        .await
}
