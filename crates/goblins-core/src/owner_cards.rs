mod key;
mod reach;
mod results;
mod rule;
mod run;
mod runner;
mod text;

pub use key::{KeyAsk, KeyCard, KeyNeedView, KeyReply, KeyRequests, KeyState};
pub(crate) use results::{Awaited, awaited, mark_delivered, result_turns};
pub(crate) use run::{close_for_task, wake_lines};
pub use run::{
    Asker, LimitsView, MAX_ARGUMENT_BYTES, MAX_ARGUMENTS, MAX_FOLDER_BYTES, MAX_NOTE_BYTES,
    MAX_TEXT_BYTES, Press, RunAsk, RunCard, RunEnd, RunLimits, RunReply, RunRequests, RunState,
};
pub use runner::OwnerCards;

use crate::{
    session::SessionError,
    state::{Schema, StateError},
};
use serde::Serialize;
use thiserror::Error;

pub const MAX_CARDS: usize = 64;

pub(crate) const SCHEMA: Schema = Schema {
    module: "owner_cards",
    migrations: &["CREATE TABLE IF NOT EXISTS owner_run_requests_v1(
            id TEXT PRIMARY KEY NOT NULL,
            chat_id TEXT NOT NULL,
            request_id TEXT NOT NULL,
            asker TEXT NOT NULL CHECK(json_valid(asker)),
            request TEXT NOT NULL CHECK(json_valid(request)),
            digest TEXT NOT NULL,
            state TEXT NOT NULL CHECK(state IN ('waiting','starting','running','ended','uncertain','declined','closed')),
            press TEXT CHECK(press IS NULL OR json_valid(press)),
            session_id TEXT,
            run_end TEXT CHECK(run_end IS NULL OR json_valid(run_end)),
            lines TEXT NOT NULL DEFAULT '[]' CHECK(json_valid(lines)),
            note TEXT,
            created_at_ms INTEGER NOT NULL,
            updated_at_ms INTEGER NOT NULL,
            UNIQUE(chat_id,request_id));
        CREATE INDEX IF NOT EXISTS owner_run_requests_by_state_v1 ON owner_run_requests_v1(state,updated_at_ms);
        CREATE TABLE IF NOT EXISTS owner_run_ends_v1(
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            card_id TEXT NOT NULL UNIQUE REFERENCES owner_run_requests_v1(id),
            at_ms INTEGER NOT NULL);",
        "CREATE TABLE IF NOT EXISTS owner_key_requests_v1(
            id TEXT PRIMARY KEY NOT NULL,
            chat_id TEXT NOT NULL,
            request_id TEXT NOT NULL,
            asker TEXT NOT NULL CHECK(json_valid(asker)),
            need TEXT NOT NULL CHECK(json_valid(need)),
            why TEXT NOT NULL,
            project_id TEXT NOT NULL,
            saved_at_ms INTEGER,
            created_at_ms INTEGER NOT NULL,
            UNIQUE(chat_id,request_id));",
        "ALTER TABLE owner_run_requests_v1 ADD COLUMN delivered_at_ms INTEGER;",
        "ALTER TABLE owner_key_requests_v1 ADD COLUMN declined_at_ms INTEGER;",
    ],
};

#[derive(Debug, Error)]
pub enum CardError {
    #[error("invalid card request: {0}")]
    Invalid(String),
    #[error("card does not exist: {0}")]
    NotFound(String),
    #[error("card request conflicts with its current state: {0}")]
    Conflict(String),
    #[error(transparent)]
    State(#[from] StateError),
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Card {
    Run(Box<RunCard>),
    SignIn(crate::agents::SignInCard),
    Elicitation(crate::agents::ElicitationCard),
    Key(KeyCard),
}
