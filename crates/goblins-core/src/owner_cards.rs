mod budget;
mod key;
mod text;

pub use budget::{QuestCard, quest_cards};
pub(crate) use key::close_for_task;
pub use key::{Asker, KeyAsk, KeyCard, KeyNeedView, KeyReply, KeyRequests, KeyState};
pub(crate) use text::card_words;

use crate::state::{Schema, StateError};
use serde::Serialize;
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
            UNIQUE(chat_id,request_id));"],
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
    #[serde(untagged)]
    Quest(QuestCard),
}
