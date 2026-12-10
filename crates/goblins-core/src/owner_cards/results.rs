//! A command's end, told to the goblin that asked, in a turn of its own
//! conversation. A task's stage is resumed by its task, which owns every turn
//! of it; any other goblin by its conversation's message queue.

use super::run::{COLUMNS, Row, read_row, told};
use crate::{harness::TurnRequest, state::Result as StateResult};
use rusqlite::{Connection, params};

/// What a conversation still has to hear about the commands it asked for.
pub(crate) enum Awaited {
    Nothing,
    OwnersRun,
    Result { card_id: String, turn: TurnRequest },
}

fn turn_id(card_id: &str) -> String {
    format!("result-{card_id}")
}

fn asked_in(db: &Connection, chat_id: &str) -> StateResult<Vec<(Row, bool)>> {
    let mut statement = db.prepare(&format!(
        "SELECT {COLUMNS},delivered_at_ms IS NOT NULL FROM owner_run_requests_v1
         WHERE chat_id=?1 ORDER BY updated_at_ms,id"
    ))?;
    let mut rows = statement.query([chat_id])?;
    let mut asked = Vec::new();
    while let Some(row) = rows.next()? {
        let is_delivered = row.get("delivered_at_ms IS NOT NULL")?;
        asked.push((read_row(row)?, is_delivered));
    }
    Ok(asked)
}

pub(super) fn message(row: &Row) -> TurnRequest {
    TurnRequest {
        id: turn_id(&row.id),
        text: told(row),
    }
}

pub(crate) fn awaited(db: &Connection, chat_id: &str) -> StateResult<Awaited> {
    let asked = asked_in(db, chat_id)?;
    if let Some((row, _)) = asked
        .iter()
        .find(|(row, is_delivered)| !is_delivered && row.state.is_over())
    {
        return Ok(Awaited::Result {
            card_id: row.id.clone(),
            turn: message(row),
        });
    }
    Ok(if asked.iter().any(|(row, _)| !row.state.is_over()) {
        Awaited::OwnersRun
    } else {
        Awaited::Nothing
    })
}

/// The ends no goblin outside a task has been told yet, with the conversation
/// each belongs to.
pub(super) fn due(db: &Connection) -> StateResult<Vec<(String, String, TurnRequest)>> {
    let chats: Vec<String> = db
        .prepare(
            "SELECT DISTINCT chat_id FROM owner_run_requests_v1
             WHERE delivered_at_ms IS NULL AND state IN ('ended','uncertain','declined','closed')
               AND json_extract(asker,'$.role')='goblin'
               AND json_extract(asker,'$.task_id') IS NULL",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut due = Vec::new();
    for chat_id in chats {
        for (row, is_delivered) in asked_in(db, &chat_id)? {
            if !is_delivered && row.state.is_over() {
                due.push((row.id.clone(), chat_id.clone(), message(&row)));
            }
        }
    }
    Ok(due)
}

/// The turns of a conversation that may be a run's result.
pub(crate) fn result_turns(db: &Connection, chat_id: &str) -> StateResult<Vec<String>> {
    Ok(asked_in(db, chat_id)?
        .iter()
        .map(|(row, _)| turn_id(&row.id))
        .collect())
}

pub(crate) fn mark_delivered(db: &Connection, card_id: &str, now: i64) -> StateResult<()> {
    db.execute(
        "UPDATE owner_run_requests_v1 SET delivered_at_ms=?2 WHERE id=?1",
        params![card_id, now],
    )?;
    Ok(())
}
