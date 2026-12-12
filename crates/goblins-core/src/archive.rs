use crate::{
    housekeeping::{ENTRIES_PER_ACTION, Outcome, open_folder, open_root, purge},
    projects::validate_id,
    retention::{self, DAY_MS, Policy},
    state::{Schema, StateError, StateStore},
};
use base64::Engine;
use cap_std::fs::Dir;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use rusqlite::{Connection, OptionalExtension, params, types::ValueRef};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub(crate) const SCHEMA: Schema = Schema {
    module: "archive",
    migrations: &["CREATE TABLE IF NOT EXISTS archive_index_v1(
            kind TEXT NOT NULL CHECK(kind IN ('task')),
            id TEXT NOT NULL,
            project_id TEXT NOT NULL,
            settled_at_ms INTEGER NOT NULL,
            month TEXT NOT NULL,
            bytes INTEGER NOT NULL CHECK(bytes>=0),
            sha256 TEXT NOT NULL,
            state TEXT NOT NULL CHECK(state IN ('copying','verifying','removing','purging','archived')),
            next_part INTEGER NOT NULL,
            parts INTEGER NOT NULL,
            PRIMARY KEY(kind,id));
        CREATE INDEX IF NOT EXISTS archive_index_in_progress_v1 ON archive_index_v1(kind,id) WHERE state<>'archived';
        CREATE INDEX IF NOT EXISTS archive_index_by_month_v1 ON archive_index_v1(month);
        CREATE TABLE IF NOT EXISTS archive_moved_v1(id TEXT PRIMARY KEY) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS archive_deletions_v1(
            operation_id TEXT PRIMARY KEY,
            through_month TEXT NOT NULL,
            deleted_at_ms INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS archive_candidates_v1 ON autonomous_tasks_v1(json_extract(stored,'$.record.updated_at_ms'),id)
            WHERE json_extract(stored,'$.record.cleanup')='removed';
        CREATE INDEX IF NOT EXISTS archive_picture_uses_by_show_v1 ON show_picture_uses_v1(show_seq);
        CREATE INDEX IF NOT EXISTS archive_merge_train_by_task_v1 ON merge_train_v1(task_id);
        CREATE INDEX IF NOT EXISTS archive_merge_train_ends_by_task_v1 ON merge_train_ends_v1(task_id);
        CREATE INDEX IF NOT EXISTS archive_task_events_by_task_v1 ON autonomous_task_events_v1(task_id);
        DROP TRIGGER IF EXISTS session_events_no_delete;
        CREATE TRIGGER IF NOT EXISTS session_events_no_delete BEFORE DELETE ON session_events
            WHEN OLD.session_id NOT IN (SELECT id FROM archive_moved_v1)
            BEGIN SELECT RAISE(ABORT,'events are append-only'); END;
        DROP TRIGGER IF EXISTS session_acknowledgements_no_delete;
        CREATE TRIGGER IF NOT EXISTS session_acknowledgements_no_delete BEFORE DELETE ON session_operation_acknowledgements
            WHEN OLD.session_id NOT IN (SELECT id FROM archive_moved_v1)
            BEGIN SELECT RAISE(ABORT,'acknowledgements are append-only'); END;
        DROP TRIGGER IF EXISTS merge_train_ends_no_delete;
        CREATE TRIGGER IF NOT EXISTS merge_train_ends_no_delete BEFORE DELETE ON merge_train_ends_v1
            WHEN OLD.task_id NOT IN (SELECT id FROM archive_moved_v1)
            BEGIN SELECT RAISE(ABORT,'landing ends are append-only'); END;
        DROP TRIGGER IF EXISTS task_events_no_delete;
        CREATE TRIGGER IF NOT EXISTS task_events_no_delete BEFORE DELETE ON autonomous_task_events_v1
            WHEN OLD.task_id NOT IN (SELECT id FROM archive_moved_v1)
            BEGIN SELECT RAISE(ABORT,'task events are append-only'); END;",
        "CREATE INDEX IF NOT EXISTS archive_followers_v1 ON autonomous_tasks_v1(id)
            WHERE json_extract(stored,'$.record.state')<>'cancelled' AND json_extract(stored,'$.record.cleanup')<>'removed'
              AND json_array_length(stored,'$.record.follow_ups')>0;",
        "DROP TRIGGER IF EXISTS merge_train_ends_no_delete;",
        "DROP TRIGGER IF EXISTS archive_keeps_turns_in_order;
        CREATE TABLE archive_index_rebuilt_v1(
            kind TEXT NOT NULL CHECK(kind IN ('task','chat','turns')),
            id TEXT NOT NULL,
            project_id TEXT NOT NULL,
            settled_at_ms INTEGER NOT NULL,
            month TEXT NOT NULL,
            bytes INTEGER NOT NULL CHECK(bytes>=0),
            sha256 TEXT NOT NULL,
            state TEXT NOT NULL CHECK(state IN ('copying','verifying','removing','purging','archived')),
            next_part INTEGER NOT NULL,
            parts INTEGER NOT NULL,
            chat_id TEXT,
            turn_ids TEXT CHECK(turn_ids IS NULL OR json_valid(turn_ids)),
            PRIMARY KEY(kind,id));
        INSERT INTO archive_index_rebuilt_v1(kind,id,project_id,settled_at_ms,month,bytes,sha256,state,next_part,parts)
            SELECT kind,id,project_id,settled_at_ms,month,bytes,sha256,state,next_part,parts FROM archive_index_v1;
        DROP TABLE archive_index_v1;
        ALTER TABLE archive_index_rebuilt_v1 RENAME TO archive_index_v1;
        CREATE INDEX archive_index_in_progress_v1 ON archive_index_v1(kind,id) WHERE state<>'archived';
        CREATE INDEX archive_index_by_month_v1 ON archive_index_v1(month);
        CREATE INDEX archive_index_by_kind_v1 ON archive_index_v1(kind,settled_at_ms,id);
        CREATE INDEX archive_index_turns_by_chat_v1 ON archive_index_v1(chat_id) WHERE kind='turns';
        CREATE INDEX IF NOT EXISTS archive_unsettled_tasks_v1 ON autonomous_tasks_v1(id) WHERE json_extract(stored,'$.record.cleanup')<>'removed';
        CREATE TABLE IF NOT EXISTS archive_kept_turns_v1(
            chat_id TEXT NOT NULL,
            turn_id TEXT NOT NULL,
            why TEXT NOT NULL,
            kept_at_ms INTEGER NOT NULL,
            PRIMARY KEY(chat_id,turn_id)) WITHOUT ROWID;
        CREATE TRIGGER archive_keeps_turns_in_order AFTER INSERT ON harness_turns
            WHEN EXISTS(SELECT 1 FROM archive_index_v1 WHERE kind='turns' AND chat_id=NEW.chat_id)
             AND NEW.ordinal>(SELECT count(*) FROM harness_turns WHERE chat_id=NEW.chat_id)-1
            BEGIN UPDATE harness_turns SET ordinal=(SELECT count(*) FROM harness_turns WHERE chat_id=NEW.chat_id)-1
                WHERE chat_id=NEW.chat_id AND id=NEW.id; END;"],
};

const ARCHIVE_APPLICATION_ID: i64 = 0x4742_4841;

pub(crate) const MONTH_SCHEMA: Schema = Schema {
    module: "archive_month",
    migrations: &["CREATE TABLE archived_parts_v1(
            kind TEXT NOT NULL,
            id TEXT NOT NULL,
            part INTEGER NOT NULL,
            name TEXT NOT NULL,
            sha256 TEXT NOT NULL,
            body BLOB NOT NULL,
            PRIMARY KEY(kind,id,part));"],
};
pub(crate) const FOLDER: &str = "archive";
const CHUNK_BYTES: u64 = 8 * 1024 * 1024;
pub const REPLY_BYTES: usize = 64 * 1024;
pub const REPLIES_BYTES: usize = 1024 * 1024;
pub const JOURNAL_BYTES_PER_READ: u64 = 64 * 1024 * 1024;
const JOURNAL_FILE: &str = "events.jsonl";
const QUIET_KINDS: [&str; 15] = [
    "session",
    "session_info",
    "usage",
    "context_usage",
    "acp_capabilities",
    "configuration",
    "acp_config_options",
    "available_commands",
    "user_delta",
    "user_content",
    "user",
    "started",
    "completed",
    "permission_response",
    "agent_plan_removed",
];
const MONTH_BYTES: usize = 7;
const TURNS_PER_UNIT: i64 = 16;
const ENDED_TURN_STATES: [&str; 3] = ["completed", "failed", "cancelled"];
const TURNS_CURSOR: &str = "{\"ceo_turns\":true}";
const DONE_CURSOR: &str = "{\"done\":true}";
const STATE_FILE_FOLDER: &str = "pi-state";
pub const KEPT_TURN_RETRY_MS: i64 = 7 * DAY_MS;

pub const MOVED_WITH_A_TASK: [&str; 26] = [
    "task_message_receipts_v1",
    "task_messages_v1",
    "chat_edits_v1",
    "task_sessions_v1",
    "task_observations_v1",
    "task_edits_v1",
    "edit_overlap_running_v1",
    "edit_overlap_decisions_v2",
    "edit_overlaps_v1",
    "show_picture_uses_v1",
    "show_pictures_v1",
    "shows_v1",
    "session_operation_acknowledgements",
    "session_events",
    "session_operations",
    "sessions",
    "chat_attachment_uses_v1",
    "harness_turns",
    "harness_takeovers",
    "harness_message_queue_v1",
    "full_access_grants_v2",
    "chat_bridges_v1",
    "harness_chats",
    "merge_train_v1",
    "autonomous_task_events_v1",
    "autonomous_tasks_v1",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Task,
    Chat,
    Turns,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Task, Kind::Chat, Kind::Turns];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Task => "task",
            Kind::Chat => "chat",
            Kind::Turns => "turns",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    fn policy(self) -> &'static str {
        match self {
            Kind::Task => "tasks",
            Kind::Chat => "chats",
            Kind::Turns => "ceo_turns",
        }
    }

    fn unit(self, id: &str) -> String {
        format!("{}/{id}", self.policy())
    }

    fn held_cursor(self) -> Option<String> {
        (self == Kind::Turns).then(|| DONE_CURSOR.to_owned())
    }

    fn folder_depth(self) -> usize {
        match self {
            Kind::Task | Kind::Chat => 2,
            Kind::Turns => 3,
        }
    }

    fn not_archived(self, id: &str) -> String {
        match self {
            Kind::Task => format!("quest {id} is not archived"),
            Kind::Chat => format!("chat {id} is not archived"),
            Kind::Turns => format!("the CEO turns starting at {id} are not archived"),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error(transparent)]
    State(#[from] StateError),
    #[error("the archive could not be read or written: {0}")]
    Io(#[from] std::io::Error),
}

impl From<rusqlite::Error> for ArchiveError {
    fn from(error: rusqlite::Error) -> Self {
        Self::State(error.into())
    }
}

impl From<serde_json::Error> for ArchiveError {
    fn from(error: serde_json::Error) -> Self {
        Self::State(error.into())
    }
}

pub type Result<T> = std::result::Result<T, ArchiveError>;

pub fn month_of(at_ms: i64) -> String {
    let days = at_ms.div_euclid(DAY_MS) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}")
}

pub(crate) fn is_month(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == MONTH_BYTES
        && bytes[4] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || byte.is_ascii_digit())
        && matches!(
            &text[5..],
            "01" | "02" | "03" | "04" | "05" | "06" | "07" | "08" | "09" | "10" | "11" | "12"
        )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Members {
    pub(crate) kind: Kind,
    pub(crate) id: String,
    pub(crate) chats: Vec<String>,
    pub(crate) turns: Option<(String, Vec<String>)>,
    pub(crate) sessions: Vec<String>,
    pub(crate) instances: Vec<String>,
    pub(crate) folders: Vec<String>,
    pub(crate) shows: Vec<i64>,
    pub(crate) messages: Vec<i64>,
    pub(crate) overlaps: Vec<i64>,
    pub(crate) pictures: Vec<(String, String)>,
}

impl Members {
    fn task_id(&self) -> Option<&String> {
        (self.kind == Kind::Task).then_some(&self.id)
    }

    fn empty(kind: Kind, id: &str) -> Self {
        Self {
            kind,
            id: id.to_owned(),
            chats: Vec::new(),
            turns: None,
            sessions: Vec::new(),
            instances: Vec::new(),
            folders: Vec::new(),
            shows: Vec::new(),
            messages: Vec::new(),
            overlaps: Vec::new(),
            pictures: Vec::new(),
        }
    }
}

fn strings(db: &Connection, sql: &str, values: &[&str]) -> rusqlite::Result<Vec<String>> {
    let mut found = BTreeSet::new();
    let mut statement = db.prepare_cached(sql)?;
    for value in values {
        for row in statement.query_map([value], |row| row.get::<_, Option<String>>(0))? {
            if let Some(text) = row? {
                found.insert(text);
            }
        }
    }
    Ok(found.into_iter().collect())
}

fn numbers(db: &Connection, sql: &str, values: &[&str]) -> rusqlite::Result<Vec<i64>> {
    let mut found = BTreeSet::new();
    let mut statement = db.prepare_cached(sql)?;
    for value in values {
        for row in statement.query_map([value], |row| row.get::<_, i64>(0))? {
            found.insert(row?);
        }
    }
    Ok(found.into_iter().collect())
}

fn is_live_chat(db: &Connection, chat: &str) -> bool {
    db.query_row(
        "SELECT 1 FROM harness_chats WHERE id=?1",
        [chat],
        |_| Ok(()),
    )
    .optional()
    .ok()
    .flatten()
    .is_some()
}

fn instance_folders(instances: &[String]) -> Vec<String> {
    instances
        .iter()
        .filter(|instance| validate_id(instance).is_ok())
        .map(|instance| format!("chats/{instance}"))
        .collect()
}

fn with_chats(
    db: &Connection,
    mut members: Members,
    chats: Vec<String>,
) -> rusqlite::Result<Members> {
    let chat_ids: Vec<&str> = chats.iter().map(String::as_str).collect();
    let mut sessions = strings(
        db,
        "SELECT json_extract(stored,'$.record.session_id') FROM harness_turns WHERE chat_id=?1",
        &chat_ids,
    )?;
    sessions.extend(strings(
        db,
        "SELECT json_extract(stored,'$.record.session_id') FROM harness_takeovers WHERE chat_id=?1",
        &chat_ids,
    )?);
    sessions.sort();
    sessions.dedup();
    let instances = strings(
        db,
        "SELECT json_extract(stored,'$.instance_id') FROM harness_chats WHERE id=?1",
        &chat_ids,
    )?;
    let shows = numbers(db, "SELECT seq FROM shows_v1 WHERE chat_id=?1", &chat_ids)?;
    let mut pictures = BTreeSet::new();
    {
        let mut statement = db.prepare_cached(
            "SELECT u.sha256,u.project_id FROM show_picture_uses_v1 u WHERE u.show_seq=?1",
        )?;
        for show in &shows {
            for row in statement.query_map([show], |row| Ok((row.get(0)?, row.get(1)?)))? {
                pictures.insert(row?);
            }
        }
    }
    let mut unused = Vec::new();
    for (sha256, project_id) in pictures {
        let uses: Vec<i64> = {
            let mut statement = db.prepare_cached(
                "SELECT show_seq FROM show_picture_uses_v1 WHERE sha256=?1 AND project_id=?2",
            )?;
            statement
                .query_map(params![sha256, project_id], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        if uses.iter().all(|show| shows.contains(show)) {
            unused.push((sha256, project_id));
        }
    }
    members.folders = instance_folders(&instances);
    members.chats = chats;
    members.sessions = sessions;
    members.instances = instances;
    members.shows = shows;
    members.pictures = unused;
    Ok(members)
}

pub(crate) fn members(db: &Connection, task_id: &str) -> rusqlite::Result<Members> {
    let task = [task_id];
    let mut chats: BTreeSet<String> = strings(
        db,
        "SELECT json_extract(j.value,'$.chat_id') FROM autonomous_tasks_v1 t,json_each(t.stored,'$.record.steps') j WHERE t.id=?1",
        &task,
    )?
    .into_iter()
    .collect();
    chats.extend(strings(
        db,
        "SELECT chat_id FROM task_sessions_v1 WHERE task_id=?1",
        &task,
    )?);
    chats.retain(|chat| is_live_chat(db, chat));
    let mut members = Members::empty(Kind::Task, task_id);
    members.messages = numbers(
        db,
        "SELECT seq FROM task_messages_v1 WHERE task_id=?1",
        &task,
    )?;
    members.overlaps = numbers(
        db,
        "SELECT seq FROM edit_overlaps_v1 WHERE first_task_id=?1
           AND NOT EXISTS(SELECT 1 FROM autonomous_tasks_v1 WHERE id=second_task_id)
         UNION SELECT seq FROM edit_overlaps_v1 WHERE second_task_id=?1
           AND NOT EXISTS(SELECT 1 FROM autonomous_tasks_v1 WHERE id=first_task_id)",
        &task,
    )?;
    with_chats(db, members, chats.into_iter().collect())
}

pub(crate) fn chat_members(db: &Connection, chat_id: &str) -> rusqlite::Result<Members> {
    let chats = if is_live_chat(db, chat_id) {
        vec![chat_id.to_owned()]
    } else {
        Vec::new()
    };
    with_chats(db, Members::empty(Kind::Chat, chat_id), chats)
}

pub(crate) fn turn_members(
    db: &Connection,
    unit_id: &str,
    chat_id: &str,
    turn_ids: &[String],
) -> rusqlite::Result<Members> {
    let mut members = Members::empty(Kind::Turns, unit_id);
    members.instances = strings(
        db,
        "SELECT json_extract(stored,'$.instance_id') FROM harness_chats WHERE id=?1",
        &[chat_id],
    )?;
    let mut sessions = BTreeSet::new();
    let mut folders = BTreeSet::new();
    {
        let mut statement = db.prepare_cached(
            "SELECT json_extract(stored,'$.record.session_id'),json_extract(stored,'$.directory') FROM harness_turns WHERE chat_id=?1 AND id=?2",
        )?;
        for turn in turn_ids {
            let found: Option<(Option<String>, Option<String>)> = statement
                .query_row(params![chat_id, turn], |row| Ok((row.get(0)?, row.get(1)?)))
                .optional()?;
            let Some((session, directory)) = found else {
                continue;
            };
            sessions.extend(session);
            folders.extend(turn_folders(&members.instances, directory.as_deref()));
        }
    }
    let mut only_here = Vec::new();
    for session in sessions {
        let users: Vec<String> = db
            .prepare_cached(
                "SELECT id FROM harness_turns WHERE chat_id=?1 AND json_extract(stored,'$.record.session_id')=?2",
            )?
            .query_map(params![chat_id, session], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let is_shared_with_a_takeover: bool = db
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM harness_takeovers WHERE chat_id=?1 AND json_extract(stored,'$.record.session_id')=?2)",
            )?
            .query_row(params![chat_id, session], |row| row.get(0))?;
        if !is_shared_with_a_takeover && users.iter().all(|turn| turn_ids.contains(turn)) {
            only_here.push(session);
        }
    }
    members.sessions = only_here;
    members.folders = folders.into_iter().collect();
    members.turns = Some((chat_id.to_owned(), turn_ids.to_vec()));
    Ok(members)
}

fn turn_folders(instances: &[String], directory: Option<&str>) -> Vec<String> {
    let Some(name) = directory
        .map(Path::new)
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
    else {
        return Vec::new();
    };
    instances
        .iter()
        .map(|instance| format!("chats/{instance}/{name}"))
        .filter(|folder| folder_parts(folder, Kind::Turns).is_some())
        .collect()
}

fn folder_parts(folder: &str, kind: Kind) -> Option<Vec<&str>> {
    let parts: Vec<&str> = folder.split('/').collect();
    (parts.len() == kind.folder_depth()
        && parts[0] == "chats"
        && parts[1..].iter().all(|part| validate_id(part).is_ok())
        && parts[1..].iter().all(|part| *part != STATE_FILE_FOLDER))
    .then_some(parts)
}

fn placeholders(count: usize, from: usize) -> String {
    (0..count)
        .map(|index| format!("?{}", from + index))
        .collect::<Vec<_>>()
        .join(",")
}

fn selection(table: &str, members: &Members) -> (String, Vec<rusqlite::types::Value>) {
    use rusqlite::types::Value as Sql;
    let text = |values: &[String]| values.iter().cloned().map(Sql::Text).collect::<Vec<_>>();
    let number = |values: &[i64]| values.iter().copied().map(Sql::Integer).collect::<Vec<_>>();
    if table == "harness_turns"
        && let Some((chat, turns)) = &members.turns
    {
        if turns.is_empty() {
            return ("0".to_owned(), Vec::new());
        }
        let mut values = vec![Sql::Text(chat.clone())];
        values.extend(text(turns));
        return (
            format!("chat_id=?1 AND id IN ({})", placeholders(turns.len(), 2)),
            values,
        );
    }
    let task = members
        .task_id()
        .map(|id| vec![Sql::Text(id.clone())])
        .unwrap_or_default();
    let (column, values) = match table {
        "autonomous_tasks_v1" => ("id", task),
        "autonomous_task_events_v1"
        | "task_messages_v1"
        | "task_sessions_v1"
        | "task_observations_v1"
        | "task_edits_v1"
        | "edit_overlap_running_v1"
        | "merge_train_v1" => ("task_id", task),
        "task_message_receipts_v1" => ("seq", number(&members.messages)),
        "chat_edits_v1"
        | "harness_turns"
        | "harness_takeovers"
        | "harness_message_queue_v1"
        | "full_access_grants_v2"
        | "chat_bridges_v1" => ("chat_id", text(&members.chats)),
        "harness_chats" => ("id", text(&members.chats)),
        "chat_attachment_uses_v1" => (
            "chat_id",
            if members.kind != Kind::Turns {
                text(&members.chats)
            } else {
                Vec::new()
            },
        ),
        "edit_overlaps_v1" => ("seq", number(&members.overlaps)),
        "edit_overlap_decisions_v2" => ("overlap_seq", number(&members.overlaps)),
        "shows_v1" => ("seq", number(&members.shows)),
        "show_picture_uses_v1" => ("show_seq", number(&members.shows)),
        "sessions" => ("id", text(&members.sessions)),
        "session_operations" | "session_events" | "session_operation_acknowledgements" => {
            ("session_id", text(&members.sessions))
        }
        _ => {
            let mut values = Vec::new();
            let mut pairs = Vec::new();
            for (index, (sha256, project_id)) in members.pictures.iter().enumerate() {
                pairs.push(format!(
                    "(sha256=?{} AND project_id=?{})",
                    2 * index + 1,
                    2 * index + 2
                ));
                values.push(Sql::Text(sha256.clone()));
                values.push(Sql::Text(project_id.clone()));
            }
            let filter = if pairs.is_empty() {
                "0".to_owned()
            } else {
                pairs.join(" OR ")
            };
            return (filter, values);
        }
    };
    let filter = if values.is_empty() {
        "0".to_owned()
    } else {
        format!("{column} IN ({})", placeholders(values.len(), 1))
    };
    (filter, values)
}

fn cell(value: ValueRef) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => json!(number),
        ValueRef::Real(number) => json!(number),
        ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
        ValueRef::Blob(bytes) => {
            json!({ "blob": base64::engine::general_purpose::STANDARD.encode(bytes) })
        }
    }
}

pub(crate) fn rows(db: &Connection, members: &Members) -> rusqlite::Result<Value> {
    let mut tables = Vec::new();
    for table in MOVED_WITH_A_TASK {
        if table == "chat_attachment_uses_v1" && members.kind == Kind::Turns {
            continue;
        }
        let (filter, values) = selection(table, members);
        let order = match table {
            "chat_edits_v1" => "chat_id,path",
            "edit_overlap_running_v1" => "task_id",
            _ => "rowid",
        };
        let mut statement = db.prepare(&format!(
            "SELECT * FROM {table} WHERE {filter} ORDER BY {order}"
        ))?;
        let columns: Vec<String> = statement
            .column_names()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let mut found = Vec::new();
        let mut query = statement.query(rusqlite::params_from_iter(values))?;
        while let Some(row) = query.next()? {
            found.push(Value::Array(
                (0..columns.len())
                    .map(|index| row.get_ref(index).map(cell))
                    .collect::<rusqlite::Result<_>>()?,
            ));
        }
        tables.push(json!({"table": table, "columns": columns, "rows": found}));
    }
    Ok(match (&members.kind, &members.turns) {
        (Kind::Turns, Some((chat, turns))) => {
            json!({"chat_id": chat, "turns": turns, "tables": tables})
        }
        (Kind::Chat, _) => json!({"chat_id": members.id, "tables": tables}),
        _ => json!({"task_id": members.id, "tables": tables}),
    })
}

fn renumber_turns(db: &Connection, chat: &str) -> rusqlite::Result<()> {
    let kept: Vec<String> = db
        .prepare("SELECT id FROM harness_turns WHERE chat_id=?1 ORDER BY ordinal")?
        .query_map([chat], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    db.execute(
        "UPDATE harness_turns SET ordinal=-1-ordinal WHERE chat_id=?1",
        [chat],
    )?;
    let mut statement =
        db.prepare("UPDATE harness_turns SET ordinal=?3 WHERE chat_id=?1 AND id=?2")?;
    for (ordinal, turn) in kept.iter().enumerate() {
        statement.execute(params![chat, turn, ordinal as i64])?;
    }
    Ok(())
}

fn remove_rows(db: &Connection, members: &Members) -> rusqlite::Result<()> {
    if let Some(task) = members.task_id() {
        db.execute(
            "INSERT OR IGNORE INTO archive_moved_v1(id) VALUES(?1)",
            [task],
        )?;
    }
    for session in &members.sessions {
        db.execute(
            "INSERT OR IGNORE INTO archive_moved_v1(id) VALUES(?1)",
            [session],
        )?;
    }
    for table in MOVED_WITH_A_TASK {
        let (filter, values) = selection(table, members);
        db.execute(
            &format!("DELETE FROM {table} WHERE {filter}"),
            rusqlite::params_from_iter(values),
        )?;
    }
    for chat in &members.chats {
        db.execute("DELETE FROM archive_kept_turns_v1 WHERE chat_id=?1", [chat])?;
    }
    if let Some((chat, turns)) = &members.turns {
        let mut forget =
            db.prepare("DELETE FROM archive_kept_turns_v1 WHERE chat_id=?1 AND turn_id=?2")?;
        for turn in turns {
            forget.execute(params![chat, turn])?;
        }
        renumber_turns(db, chat)?;
    }
    db.execute("DELETE FROM archive_moved_v1", [])?;
    Ok(())
}

pub(crate) fn compressed(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes)?;
    encoder.finish()
}

fn decompressed(bytes: &[u8], limit: u64) -> std::io::Result<Vec<u8>> {
    let mut content = Vec::new();
    GzDecoder::new(bytes)
        .take(limit + 1)
        .read_to_end(&mut content)?;
    if content.len() as u64 > limit {
        return Err(std::io::Error::other(
            "an archived part is larger than it may be",
        ));
    }
    Ok(content)
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn month_file(root: &Path, month: &str) -> Result<PathBuf> {
    if !is_month(month) {
        return Err(ArchiveError::Invalid(format!("{month} is not a month")));
    }
    let folder = root.join(FOLDER);
    crate::controller::private_dir(&folder)
        .map_err(|error| ArchiveError::Io(std::io::Error::other(error.to_string())))?;
    Ok(folder.join(format!("{month}.sqlite3")))
}

pub(crate) enum MonthState {
    Foreign,
    Newer(i64),
    Readable(&'static [&'static str]),
}

pub(crate) fn month_state(connection: &Connection) -> rusqlite::Result<MonthState> {
    let application_id: i64 =
        connection.pragma_query_value(None, "application_id", |row| row.get(0))?;
    if application_id != 0 && application_id != ARCHIVE_APPLICATION_ID {
        return Ok(MonthState::Foreign);
    }
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    Ok(usize::try_from(version)
        .ok()
        .and_then(|applied| MONTH_SCHEMA.migrations.get(applied..))
        .map_or(MonthState::Newer(version), MonthState::Readable))
}

fn open_month(root: &Path, month: &str) -> Result<Connection> {
    let path = month_file(root, month)?;
    if std::fs::symlink_metadata(&path).is_ok_and(|found| found.file_type().is_symlink()) {
        return Err(ArchiveError::Invalid(
            "an archive month must not be a link".into(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)?;
        let found = file.metadata()?;
        if !found.file_type().is_file()
            || found.nlink() != 1
            || found.uid() != unsafe { libc::geteuid() }
        {
            return Err(ArchiveError::Invalid(format!(
                "the archive month {month} must be a plain file of the engine's own with one link"
            )));
        }
        if found.mode() & 0o077 != 0 {
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
    }
    let connection = Connection::open(&path)?;
    let pending = match month_state(&connection)? {
        MonthState::Foreign => {
            return Err(ArchiveError::Invalid(
                "the archive month is not a Goblins archive".into(),
            ));
        }
        MonthState::Newer(_) => {
            return Err(ArchiveError::Invalid(format!(
                "the archive month {month} was written by a newer build"
            )));
        }
        MonthState::Readable(pending) => pending,
    };
    if !pending.is_empty() {
        let tx = connection.unchecked_transaction()?;
        for migration in pending {
            tx.execute_batch(migration)?;
        }
        tx.pragma_update(None, "application_id", ARCHIVE_APPLICATION_ID)?;
        tx.pragma_update(None, "user_version", MONTH_SCHEMA.migrations.len() as i64)?;
        tx.commit()?;
    }
    Ok(connection)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Chunk {
    path: String,
    offset: u64,
    length: u64,
}

type Files = std::result::Result<Vec<(String, u64)>, &'static str>;

fn files_of(root: &Path, folders: &[String], kind: Kind) -> std::io::Result<Files> {
    let mut files = Vec::new();
    let mut listed = 0;
    let base = open_root(root)?;
    'folders: for folder in folders {
        let Some(parts) = folder_parts(folder, kind) else {
            continue;
        };
        let mut opened: Option<Dir> = None;
        for part in parts {
            let next = match open_folder(opened.as_ref().unwrap_or(&base), Path::new(part)) {
                Ok(next) => next,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue 'folders,
                Err(error) => return Err(error),
            };
            opened = Some(next);
        }
        let Some(opened) = opened else {
            continue;
        };
        let mut stack = vec![(folder.clone(), opened)];
        while let Some((relative, folder)) = stack.pop() {
            for entry in folder.entries()? {
                let entry = entry?;
                listed += 1;
                if listed > ENTRIES_PER_ACTION {
                    return Ok(Err("it has too many files to archive"));
                }
                let Ok(name) = entry.file_name().into_string() else {
                    return Ok(Err("one of its files has a name that cannot be archived"));
                };
                let kind = entry.file_type()?;
                let path = format!("{relative}/{name}");
                if kind.is_dir() {
                    stack.push((path, open_folder(&folder, Path::new(&name))?));
                } else if kind.is_file() {
                    files.push((path, entry.metadata()?.len()));
                }
            }
        }
    }
    files.sort();
    Ok(Ok(files))
}

fn chunks(files: &[(String, u64)]) -> Vec<Chunk> {
    let mut found = Vec::new();
    for (path, size) in files {
        let mut offset = 0;
        loop {
            let length = (size - offset).min(CHUNK_BYTES);
            found.push(Chunk {
                path: path.clone(),
                offset,
                length,
            });
            offset += length;
            if offset >= *size {
                break;
            }
        }
    }
    found
}

fn read_chunk(root: &Path, chunk: &Chunk) -> std::io::Result<Vec<u8>> {
    use std::io::{Seek, SeekFrom};
    let (parent, name) = crate::housekeeping::parent_of(root, &chunk.path)?
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "the file is gone"))?;
    let mut options = cap_std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    let mut file = parent.open_with(name, &options)?.into_std();
    file.seek(SeekFrom::Start(chunk.offset))?;
    let mut bytes = Vec::new();
    file.take(chunk.length).read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Progress {
    kind: Kind,
    id: String,
    month: String,
    state: String,
    next_part: i64,
    parts: i64,
    chat_id: Option<String>,
    turn_ids: Vec<String>,
}

fn in_progress(db: &Connection) -> Result<Option<Progress>> {
    let found: Option<(String, Progress, Option<String>)> = db
        .query_row(
            "SELECT kind,id,month,state,next_part,parts,chat_id,turn_ids FROM archive_index_v1 INDEXED BY archive_index_in_progress_v1
             WHERE state<>'archived' LIMIT 1",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    Progress {
                        kind: Kind::Task,
                        id: row.get(1)?,
                        month: row.get(2)?,
                        state: row.get(3)?,
                        next_part: row.get(4)?,
                        parts: row.get(5)?,
                        chat_id: row.get(6)?,
                        turn_ids: Vec::new(),
                    },
                    row.get(7)?,
                ))
            },
        )
        .optional()?;
    let Some((kind, mut progress, turn_ids)) = found else {
        return Ok(None);
    };
    progress.kind = Kind::from_name(&kind)
        .ok_or_else(|| ArchiveError::Invalid(format!("{kind} is not an archived kind")))?;
    if let Some(turn_ids) = turn_ids {
        progress.turn_ids = serde_json::from_str(&turn_ids)?;
    }
    Ok(Some(progress))
}

fn members_of(db: &Connection, progress: &Progress) -> rusqlite::Result<Members> {
    match (progress.kind, &progress.chat_id) {
        (Kind::Task, _) => members(db, &progress.id),
        (Kind::Chat, _) => chat_members(db, &progress.id),
        (Kind::Turns, Some(chat)) => turn_members(db, &progress.id, chat, &progress.turn_ids),
        (Kind::Turns, None) => Ok(Members::empty(Kind::Turns, &progress.id)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) id: String,
    pub(crate) project_id: String,
    pub(crate) settled_at_ms: i64,
    pub(crate) cursor: String,
}

fn next_candidate(
    db: &Connection,
    cursor: Option<&str>,
    settled_before_ms: i64,
) -> Result<Option<Candidate>> {
    let (after_ms, after_id): (i64, String) = match cursor {
        Some(cursor) => serde_json::from_str(cursor)?,
        None => (i64::MIN, String::new()),
    };
    Ok(db
        .query_row(
            "SELECT id,json_extract(stored,'$.record.project_id'),json_extract(stored,'$.record.updated_at_ms')
             FROM autonomous_tasks_v1 INDEXED BY archive_candidates_v1
             WHERE json_extract(stored,'$.record.cleanup')='removed'
               AND json_extract(stored,'$.record.updated_at_ms')<=?1
               AND (json_extract(stored,'$.record.updated_at_ms')>?2
                 OR (json_extract(stored,'$.record.updated_at_ms')=?2 AND id>?3))
             ORDER BY json_extract(stored,'$.record.updated_at_ms'),id LIMIT 1",
            params![settled_before_ms, after_ms, after_id],
            |row| {
                let id: String = row.get(0)?;
                let settled_at_ms: i64 = row.get(2)?;
                Ok(Candidate {
                    cursor: json!([settled_at_ms, id]).to_string(),
                    id,
                    project_id: row.get(1)?,
                    settled_at_ms,
                })
            },
        )
        .optional()?)
}

const NEXT_CHAT: &str = "SELECT c.id,json_extract(c.stored,'$.updated_at_ms'),c.rowid FROM harness_chats c INDEXED BY harness_chats_by_update_v1
     WHERE json_extract(c.stored,'$.updated_at_ms')<=?1
       AND (json_extract(c.stored,'$.updated_at_ms')>?2
         OR (json_extract(c.stored,'$.updated_at_ms')=?2 AND c.rowid>?3))
       AND NOT EXISTS(SELECT 1 FROM portfolio_ceo_v1 WHERE chat_id=c.id)
       AND NOT EXISTS(SELECT 1 FROM task_sessions_v1 WHERE chat_id=c.id)
       AND NOT EXISTS(SELECT 1 FROM quest_chats_in_play_v1 WHERE chat_id=c.id)
     ORDER BY json_extract(c.stored,'$.updated_at_ms'),c.rowid LIMIT 1";

fn next_chat(
    db: &Connection,
    cursor: Option<&str>,
    settled_before_ms: i64,
) -> Result<Option<(String, i64, i64)>> {
    let (after_ms, after_rowid): (i64, i64) = match cursor {
        Some(cursor) => serde_json::from_str(cursor)?,
        None => (i64::MIN, i64::MIN),
    };
    Ok(db
        .query_row(
            NEXT_CHAT,
            params![settled_before_ms, after_ms, after_rowid],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?)
}

fn last_activity(db: &Connection, chat: &str) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT max(COALESCE(json_extract(c.stored,'$.updated_at_ms'),0),
             COALESCE((SELECT max(json_extract(stored,'$.record.updated_at_ms')) FROM harness_turns WHERE chat_id=c.id),0),
             COALESCE((SELECT max(json_extract(stored,'$.record.updated_at_ms')) FROM harness_takeovers WHERE chat_id=c.id),0),
             COALESCE((SELECT max(json_extract(stored,'$.record.updated_at_ms')) FROM harness_message_queue_v1 WHERE chat_id=c.id),0))
         FROM harness_chats c WHERE c.id=?1",
        [chat],
        |row| row.get(0),
    )
}

fn belongs_to_a_quest(db: &Connection, chat: &str) -> rusqlite::Result<bool> {
    db.prepare_cached(
        "SELECT EXISTS(SELECT 1 FROM task_sessions_v1 WHERE chat_id=?1)
             OR EXISTS(SELECT 1 FROM quest_chats_in_play_v1 WHERE chat_id=?1)
             OR EXISTS(SELECT 1 FROM context_packs_v1 WHERE chat_id=?1)
             OR EXISTS(SELECT 1 FROM task_messages_v1 WHERE chat_id=?1)
             OR EXISTS(SELECT 1 FROM autonomous_tasks_v1 INDEXED BY archive_unsettled_tasks_v1
                 WHERE json_extract(stored,'$.record.cleanup')<>'removed' AND instr(stored,?2)>0)",
    )?
    .query_row(params![chat, format!("\"{chat}\"")], |row| row.get(0))
}

fn project_of_chat(db: &Connection, chat: &str) -> rusqlite::Result<String> {
    Ok(db
        .query_row(
            "SELECT p.id FROM projects_v1 p,harness_chats c
             WHERE c.id=?1 AND (json_extract(c.stored,'$.spec.cwd')=p.cwd
               OR substr(json_extract(c.stored,'$.spec.cwd'),1,length(p.cwd)+1)=p.cwd||'/')
             ORDER BY length(p.cwd) DESC LIMIT 1",
            [chat],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or_default())
}

pub(crate) fn protected_because(
    db: &Connection,
    members: &Members,
) -> rusqlite::Result<Option<&'static str>> {
    let is = |sql: &str, value: &str| -> rusqlite::Result<bool> {
        db.prepare_cached(sql)?
            .query_row([value], |row| row.get::<_, bool>(0))
    };
    if let Some(task) = members.task_id() {
        let quoted = format!("\"{task}\"");
        if is(
            "SELECT EXISTS(SELECT 1 FROM portfolio_plans_v1 INDEXED BY portfolio_open_plans_v1
               WHERE json_extract(body,'$.record.finished_at_ms') IS NULL AND instr(body,?1)>0)",
            &quoted,
        )? {
            return Ok(Some("an open plan names its quest"));
        }
        if is(
            "SELECT EXISTS(SELECT 1 FROM autonomous_tasks_v1 f INDEXED BY archive_followers_v1
               WHERE json_extract(f.stored,'$.record.state')<>'cancelled' AND json_extract(f.stored,'$.record.cleanup')<>'removed'
                 AND json_array_length(f.stored,'$.record.follow_ups')>0
                 AND EXISTS(SELECT 1 FROM json_each(f.stored,'$.record.follow_ups') WHERE value=?1))",
            task,
        )? {
            return Ok(Some("an open quest follows its quest"));
        }
        if is(
            "WITH RECURSIVE lineage(id) AS (
                SELECT id FROM autonomous_tasks_v1 INDEXED BY archive_unsettled_tasks_v1
                WHERE json_extract(stored,'$.record.cleanup')<>'removed'
                UNION
                SELECT json_extract(t.stored,'$.spec.tiering.parent')
                FROM lineage JOIN autonomous_tasks_v1 t ON t.id=lineage.id
                WHERE json_extract(t.stored,'$.spec.tiering.parent') IS NOT NULL
                UNION
                SELECT predecessor.value
                FROM lineage JOIN autonomous_tasks_v1 t ON t.id=lineage.id,
                     json_each(t.stored,'$.predecessors') predecessor
             ) SELECT EXISTS(SELECT 1 FROM lineage WHERE id=?1)",
            task,
        )? {
            return Ok(Some("a live quest depends on its checking tier"));
        }
        if is(
            "SELECT EXISTS(SELECT 1 FROM merge_train_v1 WHERE task_id=?1
               AND state NOT IN ('failed','removed') AND state NOT IN ('landed','cleaned_up'))",
            task,
        )? {
            return Ok(Some("its landing has not ended"));
        }
        if is(
            "SELECT EXISTS(SELECT 1 FROM merge_train_ends_v1 WHERE task_id=?1
               AND seq>(SELECT seq FROM ceo_wake_landing_v1 WHERE singleton=1))",
            task,
        )? {
            return Ok(Some("the CEO has not been told how its landing ended"));
        }
    }
    for chat in &members.chats {
        if is(
            "SELECT EXISTS(SELECT 1 FROM portfolio_ceo_v1 WHERE chat_id=?1)",
            chat,
        )? {
            return Ok(Some("the CEO is bound to one of its chats"));
        }
        if members.kind == Kind::Chat && belongs_to_a_quest(db, chat)? {
            return Ok(Some("a quest names it"));
        }
        if is(
            "SELECT EXISTS(SELECT 1 FROM harness_turns WHERE chat_id=?1 AND json_extract(stored,'$.record.state') NOT IN ('completed','failed','cancelled'))
                 OR EXISTS(SELECT 1 FROM harness_takeovers WHERE chat_id=?1 AND json_extract(stored,'$.record.state') NOT IN ('completed','failed','cancelled'))",
            chat,
        )? {
            return Ok(Some("one of its turns has not finished"));
        }
        if is(
            "SELECT EXISTS(SELECT 1 FROM harness_turns WHERE chat_id=?1 AND rowid=(SELECT MAX(rowid) FROM harness_turns))",
            chat,
        )? {
            return Ok(Some(
                "it holds the newest turn, which the away record points at",
            ));
        }
        if is(
            "SELECT EXISTS(SELECT 1 FROM harness_message_queue_v1 WHERE chat_id=?1 AND json_extract(stored,'$.record.state')='pending')",
            chat,
        )? {
            return Ok(Some("a message waits in its queue"));
        }
        if is(
            "SELECT EXISTS(SELECT 1 FROM owner_key_requests_v1 WHERE chat_id=?1 AND saved_at_ms IS NULL AND declined_at_ms IS NULL)
                 OR EXISTS(SELECT 1 FROM away_held_permissions_v1 WHERE chat_id=?1)",
            chat,
        )? {
            return Ok(Some("a request it made still waits for the owner"));
        }
        if is(
            "SELECT EXISTS(SELECT 1 FROM computer_actions_v1 WHERE chat_id=?1 AND state IN ('pending','uncertain'))",
            chat,
        )? {
            return Ok(Some("a computer action it started has not settled"));
        }
    }
    if let Some((chat, turns)) = &members.turns {
        let mut statement = db.prepare_cached(
            "SELECT json_extract(stored,'$.record.state') NOT IN ('completed','failed','cancelled'),
                    rowid=(SELECT MAX(rowid) FROM harness_turns)
             FROM harness_turns WHERE chat_id=?1 AND id=?2",
        )?;
        for turn in turns {
            let found: Option<(bool, bool)> = statement
                .query_row(params![chat, turn], |row| Ok((row.get(0)?, row.get(1)?)))
                .optional()?;
            match found {
                Some((true, _)) => return Ok(Some("one of its turns has not finished")),
                Some((_, true)) => {
                    return Ok(Some(
                        "it holds the newest turn, which the away record points at",
                    ));
                }
                _ => {}
            }
        }
    }
    for session in &members.sessions {
        if is(
            "SELECT EXISTS(SELECT 1 FROM session_operations WHERE session_id=?1 AND state IN ('pending','uncertain'))",
            session,
        )? {
            return Ok(Some(
                "an operation in one of its sessions has an uncertain outcome",
            ));
        }
    }
    Ok(None)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Working,
    Examined(String),
    Held {
        cursor: Option<String>,
        unit: String,
        why: String,
    },
    Finished,
}

pub struct Archive {
    store: StateStore,
    root: PathBuf,
}

#[derive(Clone, Debug, Serialize)]
pub struct ArchivedUnit {
    pub kind: String,
    pub id: String,
    pub project_id: String,
    pub settled_at_ms: i64,
    pub month: String,
    pub bytes: u64,
    pub sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct ArchivedReply {
    pub turn_id: String,
    pub messages: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cut: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Archived {
    pub archived: ArchivedUnit,
    pub record: Value,
    pub chats: Vec<String>,
    pub turns: Vec<Value>,
    pub replies: Vec<ArchivedReply>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ArchivedPage {
    pub units: Vec<ArchivedUnit>,
    pub next: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Deleted {
    pub through_month: String,
    pub months: Vec<String>,
    pub units: u64,
}

pub const UNITS_PER_PAGE: usize = 100;

impl Archive {
    pub fn new(store: StateStore, root: &Path) -> Self {
        Self {
            store,
            root: root.to_path_buf(),
        }
    }

    pub async fn step(&self, cursor: Option<String>, now_ms: i64) -> Result<Step> {
        let root = self.root.clone();
        self.store
            .call(move |db, _| Ok(step(db, &root, cursor.as_deref(), now_ms)))
            .await?
    }

    pub async fn read(&self, kind: &str, id: &str) -> Result<Archived> {
        let Some(kind) = Kind::from_name(kind) else {
            return Err(ArchiveError::NotFound(format!(
                "{kind} is not an archived kind"
            )));
        };
        validate_id(id).map_err(|error| ArchiveError::Invalid(error.to_string()))?;
        let id = id.to_owned();
        let root = self.root.clone();
        self.store
            .call(move |db, _| Ok(read(db, &root, kind, &id)))
            .await?
    }

    pub async fn list(&self, kind: &str, before: Option<&str>) -> Result<ArchivedPage> {
        let Some(kind) = Kind::from_name(kind) else {
            return Err(ArchiveError::NotFound(format!(
                "{kind} is not an archived kind"
            )));
        };
        let before: Option<(i64, String)> =
            before.map(serde_json::from_str).transpose().map_err(|_| {
                ArchiveError::Invalid(
                    "before is the next value of an earlier page, written as [settled_at_ms,id]"
                        .into(),
                )
            })?;
        self.store
            .call(move |db, _| Ok(list(db, kind, before)))
            .await?
    }

    pub async fn delete(
        &self,
        operation_id: &str,
        through_month: &str,
        now_ms: i64,
    ) -> Result<Deleted> {
        validate_id(operation_id).map_err(|error| ArchiveError::Invalid(error.to_string()))?;
        if !is_month(through_month) {
            return Err(ArchiveError::Invalid(format!(
                "{through_month} is not a month written as YYYY-MM"
            )));
        }
        if through_month >= month_of(now_ms).as_str() {
            return Err(ArchiveError::Invalid(
                "only months before the current one can be deleted".into(),
            ));
        }
        let (operation_id, through_month) = (operation_id.to_owned(), through_month.to_owned());
        let root = self.root.clone();
        self.store
            .call(move |db, _| Ok(delete(db, &root, &operation_id, &through_month, now_ms)))
            .await?
    }
}

fn unit_row(kind: Kind, row: &rusqlite::Row) -> rusqlite::Result<ArchivedUnit> {
    Ok(ArchivedUnit {
        kind: kind.name().into(),
        id: row.get(0)?,
        project_id: row.get(1)?,
        settled_at_ms: row.get(2)?,
        month: row.get(3)?,
        bytes: row.get::<_, i64>(4)? as u64,
        sha256: row.get(5)?,
        chat_id: row.get(6)?,
    })
}

fn list(db: &Connection, kind: Kind, before: Option<(i64, String)>) -> Result<ArchivedPage> {
    let (before_ms, before_id) = before.unwrap_or((i64::MAX, String::new()));
    let mut units: Vec<ArchivedUnit> = db
        .prepare(
            "SELECT id,project_id,settled_at_ms,month,bytes,sha256,chat_id FROM archive_index_v1 INDEXED BY archive_index_by_kind_v1
             WHERE kind=?1 AND state IN ('purging','archived')
               AND (settled_at_ms<?2 OR (settled_at_ms=?2 AND (?3='' OR id<?3)))
             ORDER BY settled_at_ms DESC,id DESC LIMIT ?4",
        )?
        .query_map(
            params![kind.name(), before_ms, before_id, UNITS_PER_PAGE as i64 + 1],
            |row| unit_row(kind, row),
        )?
        .collect::<rusqlite::Result<_>>()?;
    let next = (units.len() > UNITS_PER_PAGE).then(|| {
        units.truncate(UNITS_PER_PAGE);
        units
            .last()
            .map(|unit| json!([unit.settled_at_ms, unit.id]).to_string())
            .unwrap_or_default()
    });
    Ok(ArchivedPage { units, next })
}

fn archived_table(rows: &Value, name: &str) -> Value {
    rows["tables"]
        .as_array()
        .and_then(|tables| tables.iter().find(|table| table["table"] == name))
        .cloned()
        .unwrap_or(Value::Null)
}

fn column_values<'a>(table: &'a Value, column: &str) -> Vec<&'a Value> {
    let Some(at) = table["columns"]
        .as_array()
        .and_then(|columns| columns.iter().position(|found| found == column))
    else {
        return Vec::new();
    };
    table["rows"]
        .as_array()
        .map(|rows| rows.iter().map(|row| &row[at]).collect())
        .unwrap_or_default()
}

fn stored(value: &Value) -> Result<Value> {
    Ok(value
        .as_str()
        .map(serde_json::from_str::<Value>)
        .transpose()?
        .unwrap_or(Value::Null))
}

fn read(db: &Connection, root: &Path, kind: Kind, id: &str) -> Result<Archived> {
    let found: Option<ArchivedUnit> = db
        .query_row(
            "SELECT id,project_id,settled_at_ms,month,bytes,sha256,chat_id FROM archive_index_v1 WHERE kind=?1 AND id=?2 AND state IN ('purging','archived')",
            params![kind.name(), id],
            |row| unit_row(kind, row),
        )
        .optional()?;
    let Some(archived) = found else {
        return Err(ArchiveError::NotFound(kind.not_archived(id)));
    };
    let archive = open_month(root, &archived.month)?;
    let (stored_digest, body): (String, Vec<u8>) = archive.query_row(
        "SELECT sha256,body FROM archived_parts_v1 WHERE kind=?1 AND id=?2 AND part=0",
        params![kind.name(), id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let content = decompressed(&body, u64::MAX >> 1)?;
    if digest(&content) != stored_digest {
        return Err(ArchiveError::Conflict(format!(
            "the archived rows of {} do not match their digest",
            kind.unit(id)
        )));
    }
    let rows: Value = serde_json::from_slice(&content)?;
    let chats_table = archived_table(&rows, "harness_chats");
    let mut chats: Vec<String> = column_values(&chats_table, "id")
        .into_iter()
        .filter_map(|id| id.as_str().map(str::to_owned))
        .collect();
    let record = match kind {
        Kind::Task => {
            let task = archived_table(&rows, "autonomous_tasks_v1");
            column_values(&task, "stored")
                .first()
                .map(|value| stored(value))
                .transpose()?
                .unwrap_or(Value::Null)["record"]
                .clone()
        }
        Kind::Chat => {
            let mut chat = column_values(&chats_table, "stored")
                .first()
                .map(|value| stored(value))
                .transpose()?
                .unwrap_or(Value::Null);
            if let Some(spec) = chat.get_mut("spec").and_then(Value::as_object_mut) {
                spec.remove("environment");
            }
            chat
        }
        Kind::Turns => {
            chats.extend(archived.chat_id.clone());
            json!({"chat_id": archived.chat_id, "turn_ids": rows["turns"]})
        }
    };
    let turns_table = archived_table(&rows, "harness_turns");
    let stored_turns = column_values(&turns_table, "stored")
        .into_iter()
        .map(stored)
        .collect::<Result<Vec<_>>>()?;
    let replies = replies(&archive, kind, id, &stored_turns)?;
    let turns = stored_turns
        .into_iter()
        .map(|turn| turn["record"].clone())
        .collect();
    Ok(Archived {
        archived,
        record,
        chats,
        turns,
        replies,
    })
}

fn journal_of(stored: &Value) -> Option<String> {
    let directory = Path::new(stored["directory"].as_str()?);
    let name = directory.file_name()?.to_str()?;
    let instance = directory.parent()?.file_name()?.to_str()?;
    let folder = format!("chats/{instance}/{name}");
    folder_parts(&folder, Kind::Turns)?;
    Some(format!("{folder}/{JOURNAL_FILE}"))
}

#[derive(Default)]
struct ReplyText {
    messages: Vec<String>,
    is_open: bool,
}

impl ReplyText {
    fn take(&mut self, kind: &str, text: Option<String>) {
        let text = text.unwrap_or_default();
        match kind {
            "text_delta" => match self.messages.last_mut() {
                Some(last) if self.is_open => last.push_str(&text),
                _ => {
                    self.messages.push(text);
                    self.is_open = true;
                }
            },
            "message" => {
                if self.is_open {
                    if let Some(last) = self.messages.last_mut() {
                        *last = text;
                    }
                } else if self
                    .messages
                    .last()
                    .is_none_or(|last| last.trim() != text.trim())
                {
                    self.messages.push(text);
                }
                self.is_open = false;
            }
            quiet if QUIET_KINDS.contains(&quiet) => {}
            _ => self.is_open = false,
        }
    }

    fn bounded(self, room: usize) -> (Vec<String>, usize, Option<String>) {
        let mut kept = Vec::new();
        let mut used = 0;
        let mut left_out = 0;
        for message in self.messages.into_iter().filter(|text| !text.is_empty()) {
            if used + message.len() <= room {
                used += message.len();
                kept.push(message);
                continue;
            }
            let mut end = room - used;
            while !message.is_char_boundary(end) {
                end -= 1;
            }
            if end > 0 {
                kept.push(message[..end].to_owned());
            }
            left_out += message.len() - end;
            used += end;
        }
        let cut = (left_out > 0).then(|| {
            format!("the reply was cut after {used} bytes; {left_out} more bytes of it stay in the archive")
        });
        (kept, used, cut)
    }
}

struct JournalBudget {
    journal_bytes: u64,
    reply_bytes: usize,
}

fn reply_of(
    archive: &Connection,
    kind: Kind,
    id: &str,
    turn_id: &str,
    journal: &str,
    budget: &mut JournalBudget,
) -> Result<std::result::Result<ReplyText, String>> {
    let prefix = format!("{journal}@");
    let mut statement = archive.prepare(
        "SELECT name,sha256,body FROM archived_parts_v1
         WHERE kind=?1 AND id=?2 AND part>0 AND substr(name,1,?4)=?3 ORDER BY part",
    )?;
    let mut parts = statement.query(params![kind.name(), id, prefix, prefix.len() as i64])?;
    let mut text = ReplyText::default();
    let mut carry: Vec<u8> = Vec::new();
    let mut offset = 0_u64;
    while let Some(part) = parts.next()? {
        let (name, sha256, body): (String, String, Vec<u8>) =
            (part.get(0)?, part.get(1)?, part.get(2)?);
        if name[prefix.len()..].parse::<u64>().ok() != Some(offset) {
            return Ok(Err(
                "the reply could not be read: a part of its journal is missing from the archive"
                    .into(),
            ));
        }
        if budget.journal_bytes == 0 {
            return Ok(Err(format!(
                "the reply was not read: this read already went through {JOURNAL_BYTES_PER_READ} bytes of journals"
            )));
        }
        let content = decompressed(&body, CHUNK_BYTES)?;
        if digest(&content) != sha256 {
            return Err(ArchiveError::Conflict(format!(
                "the archived journal of turn {turn_id} in {} does not match its digest",
                kind.unit(id)
            )));
        }
        offset += content.len() as u64;
        budget.journal_bytes = budget.journal_bytes.saturating_sub(content.len() as u64);
        carry.extend_from_slice(&content);
        let mut start = 0;
        while let Some(end) = carry[start..].iter().position(|byte| *byte == b'\n') {
            let line = &carry[start..start + end];
            start += end + 1;
            let Ok(event) = serde_json::from_slice::<crate::harness::ChatEvent>(line) else {
                return Ok(Err(
                    "the reply could not be read: its journal holds a line that is not an event"
                        .into(),
                ));
            };
            if event.turn_id != turn_id {
                return Ok(Err(
                    "the reply could not be read: its journal belongs to another turn".into(),
                ));
            }
            text.take(&event.kind, event.text);
        }
        carry.drain(..start);
        if carry.len() > crate::harness::MAX_EVENT_LINE {
            return Ok(Err(
                "the reply could not be read: its journal holds a line longer than an event may be"
                    .into(),
            ));
        }
    }
    Ok(Ok(text))
}

fn replies(
    archive: &Connection,
    kind: Kind,
    id: &str,
    stored_turns: &[Value],
) -> Result<Vec<ArchivedReply>> {
    let mut budget = JournalBudget {
        journal_bytes: JOURNAL_BYTES_PER_READ,
        reply_bytes: REPLIES_BYTES,
    };
    let mut found = Vec::new();
    for turn in stored_turns {
        let Some(turn_id) = turn["record"]["id"].as_str() else {
            continue;
        };
        let mut reply = ArchivedReply {
            turn_id: turn_id.to_owned(),
            messages: Vec::new(),
            cut: None,
        };
        if let Some(journal) = journal_of(turn) {
            if budget.reply_bytes == 0 {
                reply.cut = Some(format!(
                    "the reply was not shown: this read already holds {REPLIES_BYTES} bytes of replies"
                ));
            } else {
                match reply_of(archive, kind, id, turn_id, &journal, &mut budget)? {
                    Ok(text) => {
                        let (messages, used, cut) =
                            text.bounded(REPLY_BYTES.min(budget.reply_bytes));
                        budget.reply_bytes -= used;
                        reply.messages = messages;
                        reply.cut = cut;
                    }
                    Err(why) => reply.cut = Some(why),
                }
            }
        }
        found.push(reply);
    }
    Ok(found)
}

fn delete(
    db: &mut Connection,
    root: &Path,
    operation_id: &str,
    through_month: &str,
    now_ms: i64,
) -> Result<Deleted> {
    let recorded: Option<String> = db
        .query_row(
            "SELECT through_month FROM archive_deletions_v1 WHERE operation_id=?1",
            [operation_id],
            |row| row.get(0),
        )
        .optional()?;
    let (months, units) = match recorded {
        Some(month) if month != through_month => {
            return Err(ArchiveError::Conflict(format!(
                "the operation {operation_id} already deleted through another month"
            )));
        }
        Some(_) => (month_files(root, through_month)?, 0),
        None => {
            let months: Vec<String> = {
                let mut statement = db.prepare(
                    "SELECT DISTINCT month FROM archive_index_v1 WHERE month<=?1 AND state='archived' ORDER BY month",
                )?;
                statement
                    .query_map([through_month], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()?
            };
            let mut units = 0u64;
            let tx = db.transaction()?;
            for month in &months {
                units += tx.execute(
                    "DELETE FROM archive_index_v1 WHERE month=?1 AND state='archived'",
                    [month],
                )? as u64;
            }
            tx.execute(
                "INSERT INTO archive_deletions_v1(operation_id,through_month,deleted_at_ms) VALUES(?1,?2,?3)",
                params![operation_id, through_month, now_ms],
            )?;
            tx.commit()?;
            (months, units)
        }
    };
    for month in &months {
        let remaining: i64 = db.query_row(
            "SELECT count(*) FROM archive_index_v1 WHERE month=?1",
            [month],
            |row| row.get(0),
        )?;
        if remaining == 0 {
            purge(root, &format!("{FOLDER}/{month}.sqlite3"))?;
        }
    }
    Ok(Deleted {
        through_month: through_month.to_owned(),
        months,
        units,
    })
}

fn month_files(root: &Path, through_month: &str) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(root.join(FOLDER)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut months = Vec::new();
    for entry in entries {
        let name = entry?.file_name();
        if let Some(month) = name.to_str().and_then(|name| name.strip_suffix(".sqlite3"))
            && is_month(month)
            && month <= through_month
        {
            months.push(month.to_owned());
        }
    }
    months.sort();
    Ok(months)
}

fn abandon(db: &Connection, root: &Path, progress: &Progress, has_only_copy: bool) -> Result<()> {
    db.execute(
        "DELETE FROM archive_index_v1 WHERE kind=?1 AND id=?2",
        params![progress.kind.name(), progress.id],
    )?;
    let archive = open_month(root, &progress.month)?;
    archive.execute(
        "DELETE FROM archived_parts_v1 WHERE kind=?1 AND id=?2 AND (part=0 OR NOT ?3)",
        params![progress.kind.name(), progress.id, has_only_copy],
    )?;
    Ok(())
}

fn held_before_removal(
    db: &Connection,
    root: &Path,
    progress: &Progress,
    members: &Members,
    chunks: usize,
) -> Result<Option<&'static str>> {
    if let Some(why) = protected_because(db, members)? {
        return Ok(Some(why));
    }
    let archive = open_month(root, &progress.month)?;
    let parts: i64 = archive.query_row(
        "SELECT count(*) FROM archived_parts_v1 WHERE kind=?1 AND id=?2 AND part<?3",
        params![progress.kind.name(), progress.id, progress.parts],
        |row| row.get(0),
    )?;
    let stored: Option<String> = archive
        .query_row(
            "SELECT sha256 FROM archived_parts_v1 WHERE kind=?1 AND id=?2 AND part=0",
            params![progress.kind.name(), progress.id],
            |row| row.get(0),
        )
        .optional()?;
    let live = digest(&serde_json::to_vec(&rows(db, members)?)?);
    let is_copied =
        parts == progress.parts && progress.parts == chunks as i64 + 1 && stored == Some(live);
    Ok((!is_copied)
        .then_some("it changed after it was verified; it is copied again on a later pass"))
}

pub(crate) fn is_archived(db: &Connection, task_id: &str) -> rusqlite::Result<bool> {
    is_archived_as(db, Kind::Task, task_id)
}

fn is_archived_as(db: &Connection, kind: Kind, id: &str) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM archive_index_v1 WHERE kind=?1 AND id=?2)",
        params![kind.name(), id],
        |row| row.get(0),
    )
}

enum Stage {
    Tasks(Option<String>),
    Chats(Option<String>),
    Turns,
    Done,
}

impl Stage {
    fn parse(cursor: Option<&str>) -> Result<Self> {
        let Some(cursor) = cursor else {
            return Ok(Stage::Tasks(None));
        };
        let value: Value = serde_json::from_str(cursor)?;
        if value.is_array() {
            return Ok(Stage::Tasks(Some(cursor.to_owned())));
        }
        if let Some(after) = value.get("chats") {
            return Ok(Stage::Chats(Some(after.to_string())));
        }
        if value.get("ceo_turns").is_some() {
            return Ok(Stage::Turns);
        }
        if value.get("done").is_some() {
            return Ok(Stage::Done);
        }
        Err(ArchiveError::Invalid(format!(
            "{cursor} is not a place in the archive pass"
        )))
    }
}

fn window(policy: &Policy, kind: Kind, now_ms: i64) -> Option<(i64, u32)> {
    let entry = policy
        .kinds
        .iter()
        .find(|entry| entry.kind == kind.policy() && entry.action == retention::Action::Archive)?;
    Some((
        now_ms - i64::from(entry.keep_days?) * DAY_MS,
        entry.keep_count.unwrap_or(0),
    ))
}

fn start_unit(
    db: &Connection,
    root: &Path,
    members: &Members,
    project_id: &str,
    settled_at_ms: i64,
) -> Result<()> {
    let content = serde_json::to_vec(&rows(db, members)?)?;
    let sha256 = digest(&content);
    let body = compressed(&content)?;
    let month = month_of(settled_at_ms);
    let archive = open_month(root, &month)?;
    let kind = members.kind.name();
    archive.execute(
        "INSERT OR REPLACE INTO archived_parts_v1(kind,id,part,name,sha256,body) VALUES(?1,?2,0,'rows',?3,?4)",
        params![kind, members.id, sha256, body],
    )?;
    let (chat_id, turn_ids) = match (&members.kind, &members.turns) {
        (_, Some((chat, turns))) => (Some(chat.clone()), Some(serde_json::to_string(turns)?)),
        (Kind::Chat, None) => (Some(members.id.clone()), None),
        _ => (None, None),
    };
    db.execute(
        "INSERT INTO archive_index_v1(kind,id,project_id,settled_at_ms,month,bytes,sha256,state,next_part,parts,chat_id,turn_ids)
         VALUES(?1,?2,?3,?4,?5,?6,?7,'copying',1,0,?8,?9)",
        params![
            kind,
            members.id,
            project_id,
            settled_at_ms,
            month,
            body.len() as i64,
            sha256,
            chat_id,
            turn_ids
        ],
    )?;
    Ok(())
}

fn step(db: &mut Connection, root: &Path, cursor: Option<&str>, now_ms: i64) -> Result<Step> {
    if let Some(progress) = in_progress(db)? {
        return continue_unit(db, root, progress);
    }
    let policy =
        retention::current(db).map_err(|error| ArchiveError::Invalid(error.to_string()))?;
    let mut stage = Stage::parse(cursor)?;
    loop {
        stage = match stage {
            Stage::Tasks(after) => {
                if let Some((settled_before_ms, _)) = window(&policy, Kind::Task, now_ms)
                    && let Some(step) = task_step(db, root, after.as_deref(), settled_before_ms)?
                {
                    return Ok(step);
                }
                Stage::Chats(None)
            }
            Stage::Chats(after) => {
                if let Some((settled_before_ms, _)) = window(&policy, Kind::Chat, now_ms)
                    && let Some(step) = chat_step(db, root, after.as_deref(), settled_before_ms)?
                {
                    return Ok(step);
                }
                Stage::Turns
            }
            Stage::Turns => {
                if let Some((settled_before_ms, keep_count)) = window(&policy, Kind::Turns, now_ms)
                    && let Some(step) = turns_step(db, root, settled_before_ms, keep_count, now_ms)?
                {
                    return Ok(step);
                }
                Stage::Done
            }
            Stage::Done => return Ok(Step::Finished),
        };
    }
}

fn task_step(
    db: &Connection,
    root: &Path,
    cursor: Option<&str>,
    settled_before_ms: i64,
) -> Result<Option<Step>> {
    let Some(candidate) = next_candidate(db, cursor, settled_before_ms)? else {
        return Ok(None);
    };
    let members = members(db, &candidate.id)?;
    let why = if is_archived(db, &candidate.id)? {
        Some("an earlier quest with this ID is already archived")
    } else {
        match protected_because(db, &members)? {
            Some(why) => Some(why),
            None => files_of(root, &members.folders, Kind::Task)?.err(),
        }
    };
    if let Some(why) = why {
        return Ok(Some(Step::Held {
            unit: Kind::Task.unit(&candidate.id),
            cursor: Some(candidate.cursor),
            why: why.to_owned(),
        }));
    }
    start_unit(
        db,
        root,
        &members,
        &candidate.project_id,
        candidate.settled_at_ms,
    )?;
    Ok(Some(Step::Examined(candidate.cursor)))
}

fn chat_step(
    db: &Connection,
    root: &Path,
    cursor: Option<&str>,
    settled_before_ms: i64,
) -> Result<Option<Step>> {
    let Some((id, updated_at_ms, rowid)) = next_chat(db, cursor, settled_before_ms)? else {
        return Ok(None);
    };
    let next = json!({"chats": [updated_at_ms, rowid]}).to_string();
    let settled_at_ms = last_activity(db, &id)?;
    if settled_at_ms > settled_before_ms || belongs_to_a_quest(db, &id)? {
        return Ok(Some(Step::Examined(next)));
    }
    let members = chat_members(db, &id)?;
    let why = if is_archived_as(db, Kind::Chat, &id)? {
        Some("an earlier chat with this ID is already archived")
    } else {
        match protected_because(db, &members)? {
            Some(why) => Some(why),
            None => files_of(root, &members.folders, Kind::Chat)?.err(),
        }
    };
    if let Some(why) = why {
        return Ok(Some(Step::Held {
            unit: Kind::Chat.unit(&id),
            cursor: Some(next),
            why: why.to_owned(),
        }));
    }
    start_unit(
        db,
        root,
        &members,
        &project_of_chat(db, &id)?,
        settled_at_ms,
    )?;
    Ok(Some(Step::Examined(next)))
}

fn oldest_ceo_turns(
    db: &Connection,
    chat: &str,
    settled_before_ms: i64,
    keep_count: u32,
    now_ms: i64,
) -> rusqlite::Result<Vec<(String, i64)>> {
    let retry_before_ms = now_ms.saturating_sub(KEPT_TURN_RETRY_MS);
    let total: i64 = db.query_row(
        "SELECT count(*) FROM harness_turns WHERE chat_id=?1",
        [chat],
        |row| row.get(0),
    )?;
    let newest: Option<i64> =
        db.query_row("SELECT MAX(rowid) FROM harness_turns", [], |row| row.get(0))?;
    let kept: i64 = db.query_row(
        "SELECT count(*) FROM archive_kept_turns_v1 k WHERE k.chat_id=?1 AND k.kept_at_ms>?2
           AND EXISTS(SELECT 1 FROM harness_turns t WHERE t.chat_id=k.chat_id AND t.id=k.turn_id)",
        params![chat, retry_before_ms],
        |row| row.get(0),
    )?;
    let removable = total - kept - i64::from(keep_count.max(1));
    let oldest: Vec<(String, i64, Option<String>, Option<i64>)> = db
        .prepare(
            "SELECT id,rowid,json_extract(stored,'$.record.state'),json_extract(stored,'$.record.updated_at_ms')
             FROM harness_turns t WHERE chat_id=?1
               AND NOT EXISTS(SELECT 1 FROM archive_kept_turns_v1 k WHERE k.chat_id=t.chat_id AND k.turn_id=t.id AND k.kept_at_ms>?3)
             ORDER BY ordinal LIMIT ?2",
        )?
        .query_map(params![chat, TURNS_PER_UNIT, retry_before_ms], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut batch = Vec::new();
    for (index, (id, rowid, state, updated_at_ms)) in oldest.into_iter().enumerate() {
        let has_ended = state
            .as_deref()
            .is_some_and(|state| ENDED_TURN_STATES.contains(&state));
        match updated_at_ms {
            Some(at)
                if at <= settled_before_ms
                    && has_ended
                    && (index as i64) < removable
                    && Some(rowid) != newest =>
            {
                batch.push((id, at));
            }
            _ => break,
        }
    }
    Ok(batch)
}

fn turns_unit_id(db: &Connection, chat: &str, first_turn: &str) -> rusqlite::Result<String> {
    let named = format!("{chat}--{first_turn}");
    let base = if named.len() <= 112 && validate_id(&named).is_ok() {
        named
    } else {
        format!(
            "turns-{}",
            &digest(format!("{chat}\0{first_turn}").as_bytes())[..32]
        )
    };
    let mut id = base.clone();
    let mut repeat = 1;
    while is_archived_as(db, Kind::Turns, &id)? {
        repeat += 1;
        id = format!("{base}--{repeat}");
    }
    Ok(id)
}

fn copiable(root: &Path, folders: &[String]) -> std::result::Result<Vec<(String, u64)>, String> {
    match files_of(root, folders, Kind::Turns) {
        Ok(Ok(files)) => Ok(files),
        Ok(Err(why)) => Err(why.to_owned()),
        Err(error) => Err(format!("its files could not be read: {error}")),
    }
}

fn keep_turn_live(db: &Connection, chat: &str, turn: &str, why: &str, now_ms: i64) -> Result<Step> {
    db.execute(
        "INSERT INTO archive_kept_turns_v1(chat_id,turn_id,why,kept_at_ms) VALUES(?1,?2,?3,?4)
         ON CONFLICT(chat_id,turn_id) DO UPDATE SET why=excluded.why,kept_at_ms=excluded.kept_at_ms",
        params![chat, turn, why, now_ms],
    )?;
    Ok(Step::Held {
        unit: Kind::Turns.unit(&format!("{chat}/{turn}")),
        cursor: Some(TURNS_CURSOR.to_owned()),
        why: format!(
            "{why}; the turn stays in the CEO chat, later turns move without it and it is tried again in {} days",
            KEPT_TURN_RETRY_MS / DAY_MS
        ),
    })
}

pub(crate) fn kept_ceo_turns(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT count(*) FROM archive_kept_turns_v1 k
           WHERE EXISTS(SELECT 1 FROM harness_turns t WHERE t.chat_id=k.chat_id AND t.id=k.turn_id)",
        [],
        |row| row.get(0),
    )
}

fn turns_step(
    db: &Connection,
    root: &Path,
    settled_before_ms: i64,
    keep_count: u32,
    now_ms: i64,
) -> Result<Option<Step>> {
    let Some((project_id, chat)): Option<(String, String)> = db
        .query_row(
            "SELECT project_id,chat_id FROM portfolio_ceo_v1 WHERE singleton=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let mut batch = oldest_ceo_turns(db, &chat, settled_before_ms, keep_count, now_ms)?;
    let Some((first_turn, _)) = batch.first().cloned() else {
        return Ok(None);
    };
    let unit_id = turns_unit_id(db, &chat, &first_turn)?;
    let ids = |batch: &[(String, i64)]| batch.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
    let mut members = turn_members(db, &unit_id, &chat, &ids(&batch))?;
    let mut files = copiable(root, &members.folders);
    if files.is_err() && batch.len() > 1 {
        batch.truncate(1);
        members = turn_members(db, &unit_id, &chat, &ids(&batch))?;
        files = copiable(root, &members.folders);
    }
    if let Err(why) = files {
        return keep_turn_live(db, &chat, &first_turn, &why, now_ms).map(Some);
    }
    if let Some(why) = protected_because(db, &members)? {
        return Ok(Some(Step::Held {
            unit: Kind::Turns.unit(&unit_id),
            cursor: Kind::Turns.held_cursor(),
            why: why.to_owned(),
        }));
    }
    let settled_at_ms = batch.iter().map(|(_, at)| *at).max().unwrap_or(i64::MIN);
    start_unit(db, root, &members, &project_id, settled_at_ms)?;
    Ok(Some(Step::Examined(TURNS_CURSOR.to_owned())))
}

fn continue_unit(db: &mut Connection, root: &Path, progress: Progress) -> Result<Step> {
    let members = members_of(db, &progress)?;
    let kind = progress.kind;
    let held = |why: String| Step::Held {
        unit: kind.unit(&progress.id),
        cursor: kind.held_cursor(),
        why,
    };
    let chunks = if progress.state == "purging" {
        Vec::new()
    } else {
        let listed = match files_of(root, &members.folders, kind) {
            Ok(listed) => listed.map_err(str::to_owned),
            Err(error) if kind == Kind::Turns => {
                Err(format!("its files could not be read: {error}"))
            }
            Err(error) => return Err(error.into()),
        };
        match listed {
            Ok(files) => chunks(&files),
            Err(why) => {
                abandon(db, root, &progress, false)?;
                return Ok(held(why));
            }
        }
    };
    let has_only_copy = chunks.is_empty() && progress.parts > 1;
    let copied = if has_only_copy {
        usize::try_from(progress.parts - 1).unwrap_or(usize::MAX)
    } else {
        chunks.len()
    };
    match progress.state.as_str() {
        "copying" => {
            let index = usize::try_from(progress.next_part - 1).unwrap_or(usize::MAX);
            let Some(chunk) = chunks.get(index) else {
                db.execute(
                    "UPDATE archive_index_v1 SET state='verifying',next_part=0,parts=?3 WHERE kind=?1 AND id=?2",
                    params![kind.name(), progress.id, chunks.len() as i64 + 1],
                )?;
                return Ok(Step::Working);
            };
            let bytes = read_chunk(root, chunk)?;
            let body = compressed(&bytes)?;
            let archive = open_month(root, &progress.month)?;
            archive.execute(
                "INSERT OR REPLACE INTO archived_parts_v1(kind,id,part,name,sha256,body) VALUES(?1,?2,?3,?4,?5,?6)",
                params![
                    kind.name(),
                    progress.id,
                    progress.next_part,
                    format!("{}@{}", chunk.path, chunk.offset),
                    digest(&bytes),
                    body
                ],
            )?;
            db.execute(
                "UPDATE archive_index_v1 SET next_part=next_part+1,bytes=bytes+?3 WHERE kind=?1 AND id=?2",
                params![kind.name(), progress.id, body.len() as i64],
            )?;
            Ok(Step::Working)
        }
        "verifying" => {
            if progress.next_part >= progress.parts {
                db.execute(
                    "UPDATE archive_index_v1 SET state='removing' WHERE kind=?1 AND id=?2",
                    params![kind.name(), progress.id],
                )?;
                return Ok(Step::Working);
            }
            let archive = open_month(root, &progress.month)?;
            let stored: Option<(String, String, Vec<u8>)> = archive
                .query_row(
                    "SELECT name,sha256,body FROM archived_parts_v1 WHERE kind=?1 AND id=?2 AND part=?3",
                    params![kind.name(), progress.id, progress.next_part],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;
            let live = if progress.next_part == 0 {
                Some(serde_json::to_vec(&rows(db, &members)?)?)
            } else {
                usize::try_from(progress.next_part - 1)
                    .ok()
                    .and_then(|index| chunks.get(index))
                    .map(|chunk| read_chunk(root, chunk))
                    .transpose()?
            };
            let is_equal = match (&stored, &live) {
                (Some((_, sha256, body)), Some(live)) => {
                    decompressed(body, CHUNK_BYTES.max(live.len() as u64))
                        .is_ok_and(|content| &content == live && &digest(&content) == sha256)
                }
                (Some((_, sha256, body)), None) if has_only_copy => {
                    decompressed(body, CHUNK_BYTES).is_ok_and(|content| &digest(&content) == sha256)
                }
                _ => false,
            };
            if !is_equal || progress.parts != copied as i64 + 1 {
                abandon(db, root, &progress, has_only_copy)?;
                return Ok(held("its rows or files changed while they were copied; it is copied again on a later pass".into()));
            }
            db.execute(
                "UPDATE archive_index_v1 SET next_part=next_part+1 WHERE kind=?1 AND id=?2",
                params![kind.name(), progress.id],
            )?;
            Ok(Step::Working)
        }
        "removing" => {
            let tx = db.transaction()?;
            if let Some(why) = held_before_removal(&tx, root, &progress, &members, copied)? {
                drop(tx);
                abandon(db, root, &progress, has_only_copy)?;
                return Ok(held(why.to_owned()));
            }
            let removed = remove_rows(&tx, &members).and_then(|()| {
                tx.execute(
                    "UPDATE archive_index_v1 SET state='purging',next_part=0 WHERE kind=?1 AND id=?2",
                    params![kind.name(), progress.id],
                )
            });
            match removed {
                Ok(_) => {
                    tx.commit()?;
                    Ok(Step::Working)
                }
                Err(error) => {
                    drop(tx);
                    abandon(db, root, &progress, has_only_copy)?;
                    Ok(held(format!("its rows could not be moved: {error}")))
                }
            }
        }
        _ => {
            for folder in archived_folders(root, &progress, &members)? {
                if folder_parts(&folder, kind).is_none() {
                    continue;
                }
                if purge(root, &folder)? == Outcome::More {
                    return Ok(Step::Working);
                }
            }
            db.execute(
                "UPDATE archive_index_v1 SET state='archived' WHERE kind=?1 AND id=?2",
                params![kind.name(), progress.id],
            )?;
            Ok(Step::Working)
        }
    }
}

fn archived_folders(root: &Path, progress: &Progress, members: &Members) -> Result<Vec<String>> {
    let depth = progress.kind.folder_depth();
    let archive = open_month(root, &progress.month)?;
    let mut statement =
        archive.prepare("SELECT name FROM archived_parts_v1 WHERE kind=?1 AND id=?2 AND part>0")?;
    let mut folders: BTreeSet<String> = statement
        .query_map(params![progress.kind.name(), progress.id], |row| {
            row.get::<_, String>(0)
        })?
        .filter_map(|name| {
            let name = name.ok()?;
            let parts: Vec<&str> = name.split('/').collect();
            (parts.len() > depth && parts[0] == "chats").then(|| parts[..depth].join("/"))
        })
        .collect();
    let body: Option<Vec<u8>> = archive
        .query_row(
            "SELECT body FROM archived_parts_v1 WHERE kind=?1 AND id=?2 AND part=0",
            params![progress.kind.name(), progress.id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(body) = body {
        let rows: Value = serde_json::from_slice(&decompressed(&body, u64::MAX >> 1)?)?;
        let (table, field) = match progress.kind {
            Kind::Turns => ("harness_turns", "directory"),
            Kind::Task | Kind::Chat => ("harness_chats", "instance_id"),
        };
        let table = archived_table(&rows, table);
        for value in column_values(&table, "stored") {
            let Some(found) = stored(value)
                .ok()
                .and_then(|stored| stored[field].as_str().map(str::to_owned))
            else {
                continue;
            };
            folders.extend(match progress.kind {
                Kind::Turns => turn_folders(&members.instances, Some(&found)),
                Kind::Task | Kind::Chat => instance_folders(&[found]),
            });
        }
    }
    folders.extend(members.folders.iter().cloned());
    Ok(folders.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTLED: i64 = 1_735_689_600_000;
    const NOW: i64 = SETTLED + 400 * DAY_MS;

    fn insert_task(db: &Connection, root: &Path, id: &str, settled_at_ms: i64, is_full: bool) {
        let chat = format!("chat-{id}");
        let stored = json!({"record": {
            "project_id": "shop",
            "state": "ready",
            "cleanup": "removed",
            "updated_at_ms": settled_at_ms,
            "steps": if is_full { json!([{"chat_id": chat}]) } else { json!([]) },
        }});
        db.execute(
            "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2)",
            params![id, stored.to_string()],
        )
        .unwrap();
        if !is_full {
            return;
        }
        let session = format!("session-{id}");
        let instance = format!("instance-{id}");
        db.execute(
            "INSERT INTO autonomous_task_events_v1(task_id,kind,state,created_at_ms) VALUES(?1,'task.created','ready',0)",
            [id],
        )
        .unwrap();
        db.execute(
            "INSERT INTO harness_chats(id,stored) VALUES(?1,?2)",
            params![chat, json!({"instance_id": instance}).to_string()],
        )
        .unwrap();
        db.execute(
            "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES(?1,'turn-1',1,?2)",
            params![
                chat,
                json!({"record": {"state": "completed", "session_id": session, "updated_at_ms": 0}})
                    .to_string()
            ],
        )
        .unwrap();
        db.execute(
            "INSERT INTO sessions(id,request_digest,priority,created_at_ms,data) VALUES(?1,'digest',0,0,'{\"record\":{\"updated_at_ms\":0,\"launch_state\":\"exited\"}}')",
            [&session],
        )
        .unwrap();
        db.execute(
            "INSERT INTO session_events(session_id,kind,payload,created_at_ms) VALUES(?1,'started','{}',0)",
            [&session],
        )
        .unwrap();
        db.execute(
            "INSERT INTO task_sessions_v1(chat_id,task_id,project_id,started_at_ms) VALUES(?1,?2,'shop',0)",
            params![chat, id],
        )
        .unwrap();
        db.execute(
            "INSERT INTO merge_train_v1(id,project_id,position,task_id,state,data)
             VALUES(?1,'shop',(SELECT COALESCE(MAX(position),0)+1 FROM merge_train_v1),?2,'landed','{}')",
            params![format!("entry-{id}"), id],
        )
        .unwrap();
        db.execute(
            "INSERT INTO merge_train_ends_v1(entry_id,task_id,project_id,state) VALUES(?1,?2,'shop','landed')",
            params![format!("entry-{id}"), id],
        )
        .unwrap();
        let folder = root.join("chats").join(&instance).join("turn-1");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("journal.jsonl"),
            format!("{{\"task\":\"{id}\"}}\n").repeat(200),
        )
        .unwrap();
    }

    fn anchor(db: &Connection) {
        db.execute(
            "INSERT INTO harness_chats(id,stored) VALUES('anchor','{\"instance_id\":\"anchor\"}')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES('anchor','turn-1',1,'{\"record\":{\"state\":\"completed\",\"updated_at_ms\":0}}')",
            [],
        )
        .unwrap();
    }

    fn anchor_again(db: &Connection) {
        db.execute(
            "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES('anchor','turn-2',2,'{\"record\":{\"state\":\"completed\",\"updated_at_ms\":0}}')",
            [],
        )
        .unwrap();
    }

    fn opened(root: &Path) -> (StateStore, Archive) {
        let store = StateStore::open(root.join("state.sqlite3")).unwrap();
        let archive = Archive::new(store.clone(), root);
        (store, archive)
    }

    async fn live_rows(store: &StateStore, id: &str) -> Value {
        let id = id.to_owned();
        store
            .call(move |db, _| Ok(rows(db, &members(db, &id)?)?))
            .await
            .unwrap()
    }

    async fn index_state(store: &StateStore, id: &str) -> Option<String> {
        let id = id.to_owned();
        store
            .call(move |db, _| {
                Ok(db
                    .query_row(
                        "SELECT state FROM archive_index_v1 WHERE kind='task' AND id=?1",
                        [id],
                        |row| row.get(0),
                    )
                    .optional()?)
            })
            .await
            .unwrap()
    }

    fn archived_file(root: &Path, id: &str, path: &str) -> Option<Vec<u8>> {
        let archive = open_month(root, &month_of(SETTLED)).ok()?;
        let body: Vec<u8> = archive
            .query_row(
                "SELECT body FROM archived_parts_v1 WHERE id=?1 AND name=?2",
                params![id, format!("{path}@0")],
                |row| row.get(0),
            )
            .ok()?;
        decompressed(&body, CHUNK_BYTES).ok()
    }

    #[test]
    fn an_archive_month_is_owner_only_whenever_it_is_opened_even_when_it_was_left_loose() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        drop(open_month(&root, "2025-01").unwrap());
        let month = root.join(FOLDER).join("2025-01.sqlite3");
        assert_eq!(mode(&month), 0o600);
        std::fs::set_permissions(&month, std::fs::Permissions::from_mode(0o644)).unwrap();

        drop(open_month(&root, "2025-01").unwrap());

        assert_eq!(mode(&month), 0o600);
        assert_eq!(mode(&root.join(FOLDER)), 0o700);
    }

    #[test]
    fn an_archive_month_with_a_second_link_is_refused_and_left_as_it_was() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        drop(open_month(&root, "2025-01").unwrap());
        let month = root.join(FOLDER).join("2025-01.sqlite3");
        std::fs::set_permissions(&month, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::hard_link(&month, root.join("elsewhere")).unwrap();

        let refused = open_month(&root, "2025-01").err().unwrap().to_string();

        assert!(refused.contains("one link"), "{refused}");
        assert_eq!(
            std::fs::metadata(&month).unwrap().permissions().mode() & 0o777,
            0o644
        );
    }

    #[test]
    fn a_month_is_named_by_the_calendar() {
        for (at_ms, month) in [
            (0, "1970-01"),
            (SETTLED, "2025-01"),
            (SETTLED - 1, "2024-12"),
            (1_709_164_800_000, "2024-02"),
            (1_709_251_200_000, "2024-03"),
        ] {
            assert_eq!(month_of(at_ms), month, "{at_ms}");
        }
    }

    #[tokio::test]
    async fn a_unit_is_always_live_or_archived_across_restarts_between_steps() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let tasks = ["quest-a", "quest-b"];
        let (mut store, mut archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                for (index, id) in tasks.iter().enumerate() {
                    insert_task(db, &at, id, SETTLED + index as i64, true);
                }
                anchor(db);
                Ok(())
            })
            .await
            .unwrap();
        let mut original = Vec::new();
        for id in tasks {
            let file = format!("chats/instance-{id}/turn-1/journal.jsonl");
            let bytes = std::fs::read(root.join(&file)).unwrap();
            original.push((id, live_rows(&store, id).await, file, bytes));
        }
        let mut cursor = None;
        let mut actions = 0;

        loop {
            let step = archive.step(cursor.clone(), NOW).await.unwrap();
            actions += 1;
            assert!(actions < 200, "the archive does not finish");
            for (id, rows_before, file, bytes) in &original {
                let state = index_state(&store, id).await;
                let is_moved = matches!(state.as_deref(), Some("purging" | "archived"));
                if is_moved {
                    let read = archive.read("task", id).await.unwrap();
                    assert_eq!(read.record["state"], "ready");
                    assert_eq!(live_rows(&store, id).await["tables"][24]["rows"], json!([]));
                } else {
                    assert_eq!(
                        &live_rows(&store, id).await,
                        rows_before,
                        "{id} at {state:?}"
                    );
                }
                let live = std::fs::read(root.join(file)).ok();
                let kept = archived_file(&root, id, file);
                assert!(
                    live.as_ref() == Some(bytes) || (is_moved && kept.as_ref() == Some(bytes)),
                    "{id} lost {file} at {state:?}"
                );
            }
            match step {
                Step::Examined(next) => cursor = Some(next),
                Step::Finished => break,
                Step::Working => {}
                Step::Held { why, .. } => panic!("held: {why}"),
            }
            if actions % 3 == 0 {
                drop(archive);
                drop(store);
                (store, archive) = opened(&root);
            }
        }

        for (id, _, file, _) in &original {
            assert_eq!(index_state(&store, id).await.as_deref(), Some("archived"));
            assert!(!root.join(file).exists());
        }
        let turns: i64 = store
            .call(|db, _| {
                Ok(db.query_row("SELECT count(*) FROM harness_turns", [], |row| row.get(0))?)
            })
            .await
            .unwrap();
        assert_eq!(turns, 1);
    }

    async fn steps_to_archive_the_oldest_behind(settled_tasks: usize) -> (u64, usize) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                let tx = db.transaction()?;
                insert_task(&tx, &at, "oldest", SETTLED, true);
                for index in 0..settled_tasks {
                    for kind in Kind::ALL {
                        tx.execute(
                            "INSERT INTO archive_index_v1(kind,id,project_id,settled_at_ms,month,bytes,sha256,state,next_part,parts)
                             VALUES(?1,?2,'shop',?3,'2024-12',1,'digest','archived',0,1)",
                            params![kind.name(), format!("archived-{index:05}"), SETTLED - 1],
                        )?;
                    }
                    insert_task(
                        &tx,
                        &at,
                        &format!("later-{index:05}"),
                        SETTLED + 1 + index as i64,
                        false,
                    );
                }
                anchor(&tx);
                tx.commit()?;
                Ok(())
            })
            .await
            .unwrap();
        let before = store.steps();
        let mut actions = 0;
        let mut cursor = None;
        while index_state(&store, "oldest").await.as_deref() != Some("archived") {
            if let Step::Examined(next) = archive.step(cursor.clone(), NOW).await.unwrap() {
                cursor = Some(next);
            }
            actions += 1;
            assert!(actions < 100);
        }
        (store.steps() - before, actions)
    }

    #[tokio::test]
    async fn archive_steps_are_equal_behind_100_and_5000_tasks() {
        let few = steps_to_archive_the_oldest_behind(100).await;
        let many = steps_to_archive_the_oldest_behind(5_000).await;

        assert_eq!(few, many);
    }

    #[tokio::test]
    async fn a_record_an_open_quest_still_needs_is_never_archived() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                for id in [
                    "followed", "landing", "planned", "uncertain", "unfinished", "unheard",
                ] {
                    insert_task(db, &at, id, SETTLED, true);
                }
                let follower = json!({"record": {
                    "state": "implementing",
                    "cleanup": "retained",
                    "updated_at_ms": NOW,
                    "follow_ups": ["followed"],
                }});
                db.execute(
                    "INSERT INTO autonomous_tasks_v1(id,stored) VALUES('follower',?1)",
                    [follower.to_string()],
                )?;
                db.execute(
                    "INSERT INTO portfolio_plans_v1(id,body) VALUES('plan',?1)",
                    [json!({"record": {"finished_at_ms": null}, "nodes": [{"task_id": "planned"}]})
                        .to_string()],
                )?;
                db.execute(
                    "UPDATE merge_train_v1 SET state='merging' WHERE task_id='landing'",
                    [],
                )?;
                db.execute(
                    "INSERT INTO ceo_wake_landing_v1(singleton,seq)
                     SELECT 1,MAX(seq) FROM merge_train_ends_v1 WHERE task_id<>'unheard'",
                    [],
                )?;
                db.execute(
                    "UPDATE harness_turns SET stored=json_set(stored,'$.record.state','running') WHERE chat_id='chat-unfinished'",
                    [],
                )?;
                db.execute(
                    "INSERT INTO session_operations(session_id,operation_id,kind,digest,state) VALUES('session-uncertain','op','send','d','uncertain')",
                    [],
                )?;
                anchor(db);
                Ok(())
            })
            .await
            .unwrap();
        let mut cursor = None;
        let mut held = Vec::new();

        loop {
            match archive.step(cursor.clone(), NOW).await.unwrap() {
                Step::Held {
                    cursor: next,
                    unit,
                    why,
                } => {
                    held.push((unit, why));
                    cursor = next;
                }
                Step::Finished => break,
                other => panic!("{other:?}"),
            }
        }

        let units: Vec<&str> = held.iter().map(|(unit, _)| unit.as_str()).collect();
        assert_eq!(
            units,
            [
                "tasks/followed",
                "tasks/landing",
                "tasks/planned",
                "tasks/uncertain",
                "tasks/unfinished",
                "tasks/unheard"
            ],
            "{held:?}"
        );
        for id in [
            "followed",
            "landing",
            "planned",
            "uncertain",
            "unfinished",
            "unheard",
        ] {
            assert_eq!(index_state(&store, id).await, None, "{id}");
            assert_eq!(
                live_rows(&store, id).await["tables"][24]["rows"]
                    .as_array()
                    .map(Vec::len),
                Some(1)
            );
        }
    }

    #[tokio::test]
    async fn rows_leave_only_while_they_still_equal_a_copy_that_is_still_there() {
        for what_changed in [
            "a turn was added",
            "the month lost its copy",
            "an operation became uncertain",
        ] {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path().canonicalize().unwrap();
            let (store, archive) = opened(&root);
            let at = root.clone();
            store
                .call(move |db, _| {
                    insert_task(db, &at, "quest", SETTLED, true);
                    anchor(db);
                    Ok(())
                })
                .await
                .unwrap();
            let mut cursor = None;
            while index_state(&store, "quest").await.as_deref() != Some("removing") {
                if let Step::Examined(next) = archive.step(cursor.clone(), NOW).await.unwrap() {
                    cursor = Some(next);
                }
            }
            match what_changed {
                "a turn was added" => {
                    store
                        .call(|db, _| {
                            db.execute(
                                "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES('chat-quest','turn-2',2,'{\"record\":{\"state\":\"completed\",\"updated_at_ms\":0}}')",
                                [],
                            )?;
                            anchor_again(db);
                            Ok(())
                        })
                        .await
                        .unwrap();
                }
                "the month lost its copy" => {
                    open_month(&root, &month_of(SETTLED))
                        .unwrap()
                        .execute("DELETE FROM archived_parts_v1", [])
                        .unwrap();
                }
                _ => {
                    store
                        .call(|db, _| {
                            db.execute(
                                "INSERT INTO session_operations(session_id,operation_id,kind,digest,state) VALUES('session-quest','op','send','d','uncertain')",
                                [],
                            )?;
                            Ok(())
                        })
                        .await
                        .unwrap();
                }
            }
            let before = live_rows(&store, "quest").await;

            let step = archive.step(cursor, NOW).await.unwrap();

            assert!(
                matches!(step, Step::Held { .. }),
                "{what_changed}: {step:?}"
            );
            assert_eq!(live_rows(&store, "quest").await, before, "{what_changed}");
            assert_eq!(index_state(&store, "quest").await, None, "{what_changed}");
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_quest_whose_files_cannot_all_be_copied_keeps_them_and_stays_live() {
        use std::os::unix::ffi::OsStrExt;
        for unlike in [
            "a name that is not UTF-8",
            "more files than one quest may move",
        ] {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path().canonicalize().unwrap();
            let (store, archive) = opened(&root);
            let at = root.clone();
            store
                .call(move |db, _| {
                    insert_task(db, &at, "quest", SETTLED, true);
                    anchor(db);
                    Ok(())
                })
                .await
                .unwrap();
            let turn = root.join("chats/instance-quest/turn-1");
            let odd = turn.join(std::ffi::OsStr::from_bytes(b"notes-\xff"));
            if unlike == "a name that is not UTF-8" {
                std::fs::write(&odd, "only copy").unwrap();
            } else {
                for index in 0..=crate::housekeeping::ENTRIES_PER_ACTION {
                    std::fs::write(turn.join(format!("part-{index}")), "x").unwrap();
                }
            }
            let kept = std::fs::read_dir(&turn).unwrap().count();
            let before = live_rows(&store, "quest").await;
            let mut cursor = None;
            let mut held = 0;

            for _ in 0..8 {
                match archive.step(cursor.clone(), NOW).await.unwrap() {
                    Step::Examined(next) => cursor = Some(next),
                    Step::Held { cursor: next, .. } => {
                        held += 1;
                        cursor = next;
                    }
                    Step::Working => {}
                    Step::Finished => break,
                }
            }

            assert_eq!(held, 1, "{unlike}");
            assert_eq!(index_state(&store, "quest").await, None, "{unlike}");
            assert_eq!(live_rows(&store, "quest").await, before, "{unlike}");
            assert_eq!(std::fs::read_dir(&turn).unwrap().count(), kept, "{unlike}");
        }
    }

    async fn archive_all(archive: &Archive) {
        let mut cursor = None;
        loop {
            match archive.step(cursor.clone(), NOW).await.unwrap() {
                Step::Examined(next) => cursor = Some(next),
                Step::Working => {}
                Step::Finished => break,
                Step::Held { why, .. } => panic!("{why}"),
            }
        }
    }

    #[tokio::test]
    async fn a_copy_whose_turn_folders_a_restore_left_out_is_finished_and_kept() {
        for state in ["verifying", "removing"] {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path().canonicalize().unwrap();
            let (store, archive) = opened(&root);
            let at = root.clone();
            store
                .call(move |db, _| {
                    insert_task(db, &at, "quest", SETTLED, true);
                    anchor(db);
                    Ok(())
                })
                .await
                .unwrap();
            while index_state(&store, "quest").await.as_deref() != Some(state) {
                archive.step(None, NOW).await.unwrap();
            }
            std::fs::remove_dir_all(root.join("chats")).unwrap();

            archive_all(&archive).await;

            assert_eq!(
                index_state(&store, "quest").await.as_deref(),
                Some("archived"),
                "{state}"
            );
            let kept = archived_file(&root, "quest", "chats/instance-quest/turn-1/journal.jsonl");
            assert!(kept.is_some(), "{state}");
        }
    }

    #[tokio::test]
    async fn a_reused_quest_id_replaces_nothing_archived_and_holds_up_no_other_quest() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                insert_task(db, &at, "reused", SETTLED, true);
                anchor(db);
                Ok(())
            })
            .await
            .unwrap();
        archive_all(&archive).await;
        let archived_rows = || -> Vec<u8> {
            open_month(&root, &month_of(SETTLED))
                .unwrap()
                .query_row(
                    "SELECT body FROM archived_parts_v1 WHERE id='reused' AND part=0",
                    [],
                    |row| row.get(0),
                )
                .unwrap()
        };
        let before = archived_rows();
        store
            .call(move |db, _| {
                for (id, settled_at_ms) in [("reused", SETTLED + 1), ("other", SETTLED + 2)] {
                    db.execute(
                        "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2)",
                        params![
                            id,
                            json!({"record": {
                                "project_id": "shop",
                                "state": "ready",
                                "cleanup": "removed",
                                "updated_at_ms": settled_at_ms,
                                "steps": [],
                            }})
                            .to_string()
                        ],
                    )?;
                }
                Ok(())
            })
            .await
            .unwrap();

        let (mut cursor, mut held) = (None, Vec::new());
        loop {
            match archive.step(cursor.clone(), NOW).await.unwrap() {
                Step::Examined(next) => cursor = Some(next),
                Step::Working => {}
                Step::Finished => break,
                Step::Held {
                    unit, cursor: next, ..
                } => {
                    held.push(unit);
                    cursor = next.or(cursor);
                }
            }
        }

        assert_eq!(held, ["tasks/reused"]);
        assert_eq!(archived_rows(), before);
        assert_eq!(
            index_state(&store, "other").await.as_deref(),
            Some("archived")
        );
    }

    #[tokio::test]
    async fn a_repeated_deletion_removes_nothing_archived_since_and_finishes_a_cut_off_one() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                insert_task(db, &at, "first", SETTLED, true);
                anchor(db);
                Ok(())
            })
            .await
            .unwrap();
        archive_all(&archive).await;
        archive.delete("forget", "2025-01", NOW).await.unwrap();
        let at = root.clone();
        store
            .call(move |db, _| {
                insert_task(db, &at, "later", SETTLED + 1, true);
                anchor_again(db);
                Ok(())
            })
            .await
            .unwrap();
        archive_all(&archive).await;
        let old_month = root.join("archive/2024-12.sqlite3");
        std::fs::write(&old_month, "left by a deletion that stopped").unwrap();

        archive.delete("forget", "2025-01", NOW).await.unwrap();

        assert!(archive.read("task", "later").await.is_ok());
        assert!(!old_month.exists());
    }

    #[tokio::test]
    async fn landing_still_prunes_its_own_old_ends() {
        let directory = tempfile::tempdir().unwrap();
        let (store, _) = opened(&directory.path().canonicalize().unwrap());

        let pruned = store
            .call(|db, _| {
                db.execute_batch(
                    "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<1002)
                     INSERT INTO merge_train_ends_v1(entry_id,task_id,project_id,state)
                     SELECT 'entry-'||i,'quest-'||i,'shop','failed' FROM n;
                     INSERT INTO ceo_wake_landing_v1(singleton,seq) VALUES(1,1002);",
                )?;
                Ok(db.execute("DELETE FROM merge_train_ends_v1 WHERE seq=1", [])?)
            })
            .await;

        assert_eq!(pruned.unwrap(), 1);
    }

    #[tokio::test]
    async fn the_state_file_shrinks_after_an_archive() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                let tx = db.transaction()?;
                for index in 0..40 {
                    let id = format!("bulky-{index:02}");
                    insert_task(&tx, &at, &id, SETTLED + index, true);
                    tx.execute(
                        "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.plan',?2) WHERE id=?1",
                        params![id, "p".repeat(100 * 1024)],
                    )?;
                }
                anchor(&tx);
                tx.commit()?;
                Ok(())
            })
            .await
            .unwrap();
        store.upkeep(true).await.unwrap();
        let size = || std::fs::metadata(root.join("state.sqlite3")).unwrap().len();
        let before = size();
        let mut cursor = None;
        loop {
            match archive.step(cursor.clone(), NOW).await.unwrap() {
                Step::Examined(next) => cursor = Some(next),
                Step::Finished => break,
                Step::Working => {}
                Step::Held { why, .. } => panic!("{why}"),
            }
        }

        for _ in 0..64 {
            store.upkeep(true).await.unwrap();
        }
        let after = size();

        assert!(before > 4_000_000, "{before}");
        assert!(after < before / 2, "{before} then {after}");
    }

    fn insert_project(db: &Connection) {
        db.execute(
            "INSERT INTO projects_v1(id,name,cwd,created_at_ms) VALUES('shop','Shop','/work/shop',0)",
            [],
        )
        .unwrap();
    }

    fn insert_chat(db: &Connection, root: &Path, chat: &str, turns: &[(&str, &str, i64)]) {
        let instance = format!("instance-{chat}");
        let chat_updated_at_ms = turns.iter().map(|(_, _, at)| *at).max().unwrap_or(SETTLED);
        db.execute(
            "INSERT INTO harness_chats(id,stored) VALUES(?1,?2)",
            params![
                chat,
                json!({"instance_id": instance, "updated_at_ms": chat_updated_at_ms, "spec": {"cwd": "/work/shop/app"}})
                    .to_string()
            ],
        )
        .unwrap();
        add_turns(db, root, chat, turns);
    }

    fn add_turns(db: &Connection, root: &Path, chat: &str, turns: &[(&str, &str, i64)]) {
        let instance = format!("instance-{chat}");
        for (turn, state, at) in turns {
            let session = format!("session-{chat}-{turn}");
            let folder = root.join("chats").join(&instance).join(turn);
            db.execute(
                "INSERT INTO harness_turns(chat_id,id,ordinal,stored)
                 VALUES(?1,?2,(SELECT count(*) FROM harness_turns WHERE chat_id=?1),?3)",
                params![
                    chat,
                    turn,
                    json!({"directory": folder, "record": {"id": turn, "state": state, "session_id": session, "updated_at_ms": at}})
                        .to_string()
                ],
            )
            .unwrap();
            db.execute(
                "INSERT INTO sessions(id,request_digest,priority,created_at_ms,data) VALUES(?1,'digest',0,0,'{\"record\":{\"updated_at_ms\":0,\"launch_state\":\"exited\"}}')",
                [&session],
            )
            .unwrap();
            db.execute(
                "INSERT INTO session_events(session_id,kind,payload,created_at_ms) VALUES(?1,'started','{}',0)",
                [&session],
            )
            .unwrap();
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(
                folder.join("journal.jsonl"),
                format!("{{\"turn\":\"{turn}\"}}\n").repeat(50),
            )
            .unwrap();
        }
    }

    fn bind_ceo(db: &Connection) {
        db.execute(
            "INSERT INTO portfolio_ceo_v1(singleton,project_id,chat_id) VALUES(1,'shop','ceo')",
            [],
        )
        .unwrap();
    }

    fn ceo_turn_names(old: usize, recent: usize) -> Vec<(String, &'static str, i64)> {
        (0..old)
            .map(|index| {
                (
                    format!("turn-{index:03}"),
                    "completed",
                    SETTLED + index as i64,
                )
            })
            .chain((0..recent).map(|index| {
                (
                    format!("recent-{index}"),
                    "completed",
                    NOW - DAY_MS + index as i64,
                )
            }))
            .collect()
    }

    fn with_ceo(db: &Connection, root: &Path, old: usize, recent: usize) {
        let turns = ceo_turn_names(old, recent);
        let borrowed: Vec<(&str, &str, i64)> = turns
            .iter()
            .map(|(id, state, at)| (id.as_str(), *state, *at))
            .collect();
        insert_chat(db, root, "ceo", &borrowed);
        bind_ceo(db);
        let state_file = root.join("chats/instance-ceo").join(STATE_FILE_FOLDER);
        std::fs::create_dir_all(&state_file).unwrap();
        std::fs::write(state_file.join("session.jsonl"), "{}\n").unwrap();
    }

    async fn ceo_ordinals(store: &StateStore) -> Vec<(i64, String)> {
        store
            .call(|db, _| {
                Ok(db
                    .prepare(
                        "SELECT ordinal,id FROM harness_turns WHERE chat_id='ceo' ORDER BY ordinal",
                    )?
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?)
            })
            .await
            .unwrap()
    }

    async fn archive_collecting_held(archive: &Archive) -> Vec<String> {
        archive_collecting_held_at(archive, NOW).await
    }

    async fn archive_collecting_held_at(archive: &Archive, now_ms: i64) -> Vec<String> {
        let mut cursor = None;
        let mut held = Vec::new();
        loop {
            match archive.step(cursor.clone(), now_ms).await.unwrap() {
                Step::Examined(next) => cursor = Some(next),
                Step::Working => {}
                Step::Finished => return held,
                Step::Held {
                    cursor: next, unit, ..
                } => {
                    held.push(unit);
                    if let Some(next) = next {
                        cursor = Some(next);
                    }
                }
            }
        }
    }

    async fn count(store: &StateStore, sql: &'static str) -> i64 {
        store
            .call(move |db, _| Ok(db.query_row(sql, [], |row| row.get(0))?))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_finished_chat_of_no_quest_is_archived_after_the_window_and_read_back() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                insert_project(db);
                insert_chat(
                    db,
                    &at,
                    "loose",
                    &[
                        ("first", "completed", SETTLED),
                        ("second", "failed", SETTLED + 5),
                    ],
                );
                anchor(db);
                Ok(())
            })
            .await
            .unwrap();

        archive_all(&archive).await;

        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM harness_chats WHERE id='loose'"
            )
            .await,
            0
        );
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM harness_turns WHERE chat_id='loose'"
            )
            .await,
            0
        );
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM sessions WHERE id LIKE 'session-loose-%'"
            )
            .await,
            0
        );
        assert!(!root.join("chats/instance-loose").exists());
        let read = archive.read("chat", "loose").await.unwrap();
        assert_eq!(read.archived.kind, "chat");
        assert_eq!(read.archived.project_id, "shop");
        assert_eq!(read.archived.month, month_of(SETTLED));
        assert_eq!(read.archived.settled_at_ms, SETTLED + 5);
        assert_eq!(read.record["instance_id"], "instance-loose");
        assert_eq!(read.chats, ["loose"]);
        assert_eq!(
            read.turns
                .iter()
                .map(|turn| turn["id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert_eq!(
            archived_file(&root, "loose", "chats/instance-loose/second/journal.jsonl").unwrap(),
            "{\"turn\":\"second\"}\n".repeat(50).into_bytes()
        );
        let page = archive.list("chat", None).await.unwrap();
        assert_eq!(page.units.len(), 1);
        assert_eq!(page.units[0].id, "loose");
        assert_eq!(page.units[0].month, month_of(SETTLED));
        assert!(page.next.is_none());
        assert!(archive.read("task", "loose").await.is_err());
        assert!(archive.read("chats", "loose").await.is_err());
    }

    type Written<'a> = (&'a str, &'a str, &'a [(&'a str, Option<&'a str>)]);

    fn journal(root: &Path, chat: &str, turn: &str, owner: &str, events: &[(&str, Option<&str>)]) {
        let lines: String = events
            .iter()
            .enumerate()
            .map(|(at, (kind, text))| {
                let event = json!({"seq": at + 1, "turn_id": owner, "kind": kind, "text": text, "data": {}, "created_at_ms": 0});
                format!("{event}\n")
            })
            .collect();
        std::fs::write(
            root.join(format!("chats/instance-{chat}/{turn}/events.jsonl")),
            lines,
        )
        .unwrap();
    }

    async fn archived_chat(events: &[Written<'_>]) -> Archived {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        let turns: Vec<(String, &'static str, i64)> = events
            .iter()
            .map(|(turn, _, _)| ((*turn).to_owned(), "completed", SETTLED))
            .collect();
        store
            .call(move |db, _| {
                insert_project(db);
                let turns: Vec<(&str, &str, i64)> = turns
                    .iter()
                    .map(|(turn, state, at)| (turn.as_str(), *state, *at))
                    .collect();
                insert_chat(db, &at, "talk", &turns);
                anchor(db);
                Ok(())
            })
            .await
            .unwrap();
        for (turn, owner, written) in events {
            journal(&root, "talk", turn, owner, written);
        }
        archive_all(&archive).await;
        assert!(!root.join("chats/instance-talk").exists());
        archive.read("chat", "talk").await.unwrap()
    }

    #[tokio::test]
    async fn an_archived_chat_reads_back_each_turns_reply_as_the_live_view_shows_it() {
        let read = archived_chat(&[
            (
                "first",
                "first",
                &[
                    ("user", Some("Fix the build")),
                    ("started", None),
                    ("text_delta", Some("Look")),
                    ("text_delta", Some("ing now")),
                    ("message", Some("Looking now.")),
                    ("tool_start", None),
                    ("thought_delta", Some("hidden reasoning")),
                    ("text_delta", Some("Fixed ")),
                    ("usage", None),
                    ("text_delta", Some("it.")),
                    ("tool_end", None),
                    ("message", Some("Fixed it.")),
                    ("completed", None),
                ],
            ),
            (
                "second",
                "second",
                &[("user", Some("Thanks")), ("message", Some("Any time."))],
            ),
        ])
        .await;

        assert_eq!(
            read.replies,
            [
                ArchivedReply {
                    turn_id: "first".into(),
                    messages: vec!["Looking now.".into(), "Fixed it.".into()],
                    cut: None,
                },
                ArchivedReply {
                    turn_id: "second".into(),
                    messages: vec!["Any time.".into()],
                    cut: None,
                },
            ]
        );
        let shown = serde_json::to_string(&read).unwrap();
        assert!(!shown.contains("hidden reasoning"));
    }

    #[tokio::test]
    async fn an_archived_reply_is_cut_to_its_bound_and_says_so_and_a_foreign_journal_is_not_read() {
        let long = "word ".repeat(REPLY_BYTES / 5 + 100);
        let read = archived_chat(&[
            ("long", "long", &[("message", Some(long.as_str()))]),
            (
                "other",
                "someone-else",
                &[("message", Some("belongs elsewhere"))],
            ),
        ])
        .await;

        let long_reply = &read.replies[0];
        assert_eq!(long_reply.messages.concat().len(), REPLY_BYTES);
        let cut = long_reply.cut.as_deref().unwrap();
        assert!(
            cut.contains(&format!("{} more bytes", long.len() - REPLY_BYTES)),
            "{cut}"
        );
        assert_eq!(read.replies[1].turn_id, "other");
        assert!(read.replies[1].messages.is_empty());
        assert_eq!(
            read.replies[1].cut.as_deref(),
            Some("the reply could not be read: its journal belongs to another turn")
        );
    }

    #[tokio::test]
    async fn the_replies_of_one_read_stop_at_their_bound_and_later_turns_say_why() {
        let full = "x".repeat(REPLY_BYTES);
        let names: Vec<String> = (0..=REPLIES_BYTES / REPLY_BYTES)
            .map(|at| format!("turn-{at:03}"))
            .collect();
        let events = [("message", Some(full.as_str()))];
        let written: Vec<Written<'_>> = names
            .iter()
            .map(|name| (name.as_str(), name.as_str(), &events[..]))
            .collect();

        let read = archived_chat(&written).await;

        let (last, shown) = read.replies.split_last().unwrap();
        assert_eq!(shown.len(), REPLIES_BYTES / REPLY_BYTES);
        assert!(
            shown
                .iter()
                .all(|reply| reply.messages == [full.clone()] && reply.cut.is_none())
        );
        assert!(last.messages.is_empty());
        assert_eq!(
            last.cut.as_deref(),
            Some(format!("the reply was not shown: this read already holds {REPLIES_BYTES} bytes of replies").as_str())
        );
    }

    #[tokio::test]
    async fn a_live_recent_or_quest_chat_is_left_alone() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                insert_project(db);
                insert_chat(db, &at, "recent", &[("turn", "completed", NOW - DAY_MS)]);
                insert_chat(db, &at, "busy", &[("turn", "running", SETTLED)]);
                insert_chat(db, &at, "queued", &[("turn", "completed", SETTLED)]);
                db.execute(
                    "INSERT INTO harness_message_queue_v1(chat_id,id,ordinal,stored) VALUES('queued','message',0,?1)",
                    [json!({"record": {"state": "pending", "updated_at_ms": SETTLED}}).to_string()],
                )?;
                insert_chat(db, &at, "asking", &[("turn", "completed", SETTLED)]);
                db.execute(
                    "INSERT INTO owner_key_requests_v1(id,chat_id,request_id,asker,need,why,project_id,created_at_ms)
                     VALUES('key','asking','request','{}','{}','a key','shop',0)",
                    [],
                )?;
                insert_chat(db, &at, "holding", &[("turn", "completed", SETTLED)]);
                db.execute(
                    "INSERT INTO away_held_permissions_v1(chat_id,request_id,silence_id,held) VALUES('holding','request','silence','{}')",
                    [],
                )?;
                insert_chat(db, &at, "in-play", &[("turn", "completed", SETTLED)]);
                db.execute(
                    "INSERT INTO quest_chats_in_play_v1(chat_id,naming_steps) VALUES('in-play',1)",
                    [],
                )?;
                insert_chat(db, &at, "named", &[("turn", "completed", SETTLED)]);
                db.execute(
                    "INSERT INTO autonomous_tasks_v1(id,stored) VALUES('quest',?1)",
                    [json!({"record": {"project_id": "shop", "state": "running", "cleanup": "none",
                        "updated_at_ms": NOW, "steps": [{"chat_id": "named"}]}})
                    .to_string()],
                )?;
                anchor(db);
                Ok(())
            })
            .await
            .unwrap();

        let mut held = archive_collecting_held(&archive).await;
        held.sort();

        assert_eq!(
            held,
            [
                "chats/asking",
                "chats/busy",
                "chats/holding",
                "chats/queued"
            ]
        );
        assert_eq!(count(&store, "SELECT count(*) FROM harness_chats").await, 8);
        assert_eq!(
            count(&store, "SELECT count(*) FROM archive_index_v1").await,
            0
        );
        for chat in [
            "recent", "busy", "queued", "asking", "holding", "in-play", "named",
        ] {
            assert!(
                root.join(format!("chats/instance-{chat}/turn/journal.jsonl"))
                    .exists()
            );
        }
    }

    #[tokio::test]
    async fn the_ceo_chat_keeps_working_and_keeps_its_recent_turns_while_old_turns_move() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                insert_project(db);
                with_ceo(db, &at, 120, 3);
                Ok(())
            })
            .await
            .unwrap();

        archive_all(&archive).await;

        let kept = ceo_ordinals(&store).await;
        assert_eq!(kept.len(), 100);
        assert!(
            kept.iter()
                .enumerate()
                .all(|(index, (ordinal, _))| *ordinal == index as i64)
        );
        assert_eq!(kept[0].1, "turn-023");
        assert_eq!(kept[99].1, "recent-2");
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM portfolio_ceo_v1 WHERE chat_id='ceo'"
            )
            .await,
            1
        );
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM sessions WHERE id LIKE 'session-ceo-%'"
            )
            .await,
            100
        );
        assert!(!root.join("chats/instance-ceo/turn-000").exists());
        assert!(!root.join("chats/instance-ceo/turn-022").exists());
        assert!(
            root.join("chats/instance-ceo/turn-023/journal.jsonl")
                .exists()
        );
        assert!(
            root.join("chats/instance-ceo/recent-2/journal.jsonl")
                .exists()
        );
        assert!(
            root.join("chats/instance-ceo/pi-state/session.jsonl")
                .exists()
        );
        let page = archive.list("turns", None).await.unwrap();
        assert_eq!(
            page.units
                .iter()
                .map(|unit| unit.id.as_str())
                .collect::<Vec<_>>(),
            ["ceo--turn-016", "ceo--turn-000"]
        );
        assert!(
            page.units
                .iter()
                .all(|unit| unit.chat_id.as_deref() == Some("ceo"))
        );
        let first = archive.read("turns", "ceo--turn-000").await.unwrap();
        assert_eq!(first.turns.len(), 16);
        assert_eq!(first.turns[15]["id"], "turn-015");
        assert_eq!(first.chats, ["ceo"]);
        assert_eq!(first.record["chat_id"], "ceo");
        let second = archive.read("turns", "ceo--turn-016").await.unwrap();
        assert_eq!(second.turns.len(), 7);
        assert_eq!(
            archived_file(
                &root,
                "ceo--turn-016",
                "chats/instance-ceo/turn-022/journal.jsonl"
            )
            .unwrap(),
            "{\"turn\":\"turn-022\"}\n".repeat(50).into_bytes()
        );

        let at = root.clone();
        store
            .call(move |db, _| {
                add_turns(db, &at, "ceo", &[("next", "completed", NOW)]);
                db.execute(
                    "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES('ceo','raced',123,?1)",
                    [json!({"record": {"id": "raced", "state": "running", "updated_at_ms": NOW}}).to_string()],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let after = ceo_ordinals(&store).await;
        assert_eq!(after.len(), 102);
        assert_eq!(after[100], (100, "next".to_owned()));
        assert_eq!(after[101], (101, "raced".to_owned()));
    }

    #[tokio::test]
    async fn half_done_chat_and_ceo_turn_steps_resume_after_a_restart() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (mut store, mut archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                insert_project(db);
                insert_chat(
                    db,
                    &at,
                    "loose",
                    &[
                        ("first", "completed", SETTLED),
                        ("second", "completed", SETTLED),
                    ],
                );
                with_ceo(db, &at, 110, 1);
                Ok(())
            })
            .await
            .unwrap();
        let mut cursor = None;
        let mut steps = 0;
        loop {
            let step = archive.step(cursor.clone(), NOW).await.unwrap();
            steps += 1;
            let live = count(
                &store,
                "SELECT count(*) FROM harness_turns WHERE chat_id='ceo'",
            )
            .await;
            let moved = count(
                &store,
                "SELECT COALESCE(sum(json_array_length(turn_ids)),0) FROM archive_index_v1 WHERE kind='turns' AND state IN ('purging','archived')",
            )
            .await;
            assert_eq!(live + moved, 111, "after step {steps}");
            let ordinals = ceo_ordinals(&store).await;
            assert!(
                ordinals
                    .iter()
                    .enumerate()
                    .all(|(index, (ordinal, _))| *ordinal == index as i64)
            );
            let chat_live = count(
                &store,
                "SELECT count(*) FROM harness_chats WHERE id='loose'",
            )
            .await;
            let chat_moved = count(
                &store,
                "SELECT count(*) FROM archive_index_v1 WHERE kind='chat' AND state IN ('purging','archived')",
            )
            .await;
            assert_eq!(chat_live + chat_moved, 1, "after step {steps}");
            match step {
                Step::Examined(next) => cursor = Some(next),
                Step::Working => {}
                Step::Finished => break,
                Step::Held { why, .. } => panic!("{why}"),
            }
            drop(archive);
            drop(store);
            (store, archive) = opened(&root);
        }

        assert!(steps > 10, "{steps}");
        assert_eq!(ceo_ordinals(&store).await.len(), 100);
        assert_eq!(archive.read("chat", "loose").await.unwrap().turns.len(), 2);
        assert_eq!(
            archive
                .read("turns", "ceo--turn-000")
                .await
                .unwrap()
                .turns
                .len(),
            11
        );
        assert!(!root.join("chats/instance-loose").exists());
        assert!(!root.join("chats/instance-ceo/turn-010").exists());
        assert!(
            root.join("chats/instance-ceo/turn-011/journal.jsonl")
                .exists()
        );
    }

    fn ceo_chat(db: &Connection, root: &Path, chat: &str, old: usize, recent: usize) {
        let mut turns = vec![("ceo-startup-v1".to_owned(), "completed", SETTLED)];
        turns.extend(ceo_turn_names(old, recent));
        let borrowed: Vec<(&str, &str, i64)> = turns
            .iter()
            .map(|(id, state, at)| (id.as_str(), *state, *at))
            .collect();
        insert_chat(db, root, chat, &borrowed);
        db.execute(
            "INSERT INTO portfolio_ceo_v1(singleton,project_id,chat_id) VALUES(1,'shop',?1)
             ON CONFLICT(singleton) DO UPDATE SET chat_id=excluded.chat_id",
            [chat],
        )
        .unwrap();
    }

    async fn turn_units(archive: &Archive) -> Vec<String> {
        let mut units: Vec<String> = archive
            .list("turns", None)
            .await
            .unwrap()
            .units
            .into_iter()
            .map(|unit| unit.id)
            .collect();
        units.sort();
        units
    }

    #[tokio::test]
    async fn a_successor_ceo_chat_that_starts_with_the_same_turn_id_also_has_its_old_turns_archived()
     {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                insert_project(db);
                ceo_chat(db, &at, "ceo", 30, 90);
                Ok(())
            })
            .await
            .unwrap();
        archive_all(&archive).await;
        assert_eq!(
            turn_units(&archive).await,
            ["ceo--ceo-startup-v1", "ceo--turn-015"]
        );

        let at = root.clone();
        store
            .call(move |db, _| {
                ceo_chat(db, &at, "ceo-2", 30, 90);
                Ok(())
            })
            .await
            .unwrap();
        assert!(archive_collecting_held(&archive).await.is_empty());

        assert_eq!(
            turn_units(&archive).await,
            [
                "ceo--ceo-startup-v1",
                "ceo--turn-015",
                "ceo-2--ceo-startup-v1",
                "ceo-2--turn-015"
            ]
        );
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM harness_turns WHERE chat_id='ceo-2'"
            )
            .await,
            100
        );
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM harness_turns WHERE chat_id='ceo-2' AND id='ceo-startup-v1'"
            )
            .await,
            0
        );
        let successor = archive
            .read("turns", "ceo-2--ceo-startup-v1")
            .await
            .unwrap();
        assert_eq!(successor.chats, ["ceo-2"]);
        assert_eq!(successor.turns[0]["id"], "ceo-startup-v1");
        assert_eq!(successor.turns.len(), 16);
        assert!(!root.join("chats/instance-ceo-2/ceo-startup-v1").exists());

        let reused = store
            .call(|db, _| Ok(turns_unit_id(db, "ceo", "ceo-startup-v1")?))
            .await
            .unwrap();
        assert_eq!(reused, "ceo--ceo-startup-v1--2");
        let long = "x".repeat(100);
        let named = store
            .call(move |db, _| Ok(turns_unit_id(db, &long, "ceo-startup-v1")?))
            .await
            .unwrap();
        assert!(named.starts_with("turns-") && validate_id(&named).is_ok());
    }

    fn upload(db: &Connection, root: &Path, chat: &str, id: &str) {
        db.execute(
            "INSERT INTO chat_attachments_v1(chat_id,operation_id,project_id,id,name,kind,bytes,created_at_ms)
             VALUES(?1,?2,'shop',?3,?4,'text',5,?5)",
            params![chat, format!("upload-{id}"), id, format!("{id}.txt"), SETTLED],
        )
        .unwrap();
        let folder = root.join("attachments/shop");
        std::fs::create_dir_all(&folder).unwrap();
        for private in [root.join("attachments"), folder.clone()] {
            std::fs::set_permissions(
                &private,
                std::os::unix::fs::PermissionsExt::from_mode(0o700),
            )
            .unwrap();
        }
        std::fs::write(folder.join(id), "notes").unwrap();
    }

    fn attach(db: &Connection, chat: &str, message: &str, id: &str) {
        db.execute(
            "INSERT INTO chat_attachment_uses_v1(project_id,id,chat_id,message_id) VALUES('shop',?1,?2,?3)",
            params![id, chat, message],
        )
        .unwrap();
    }

    #[tokio::test]
    async fn attachments_of_archived_ceo_turns_still_reach_the_ceo_and_are_never_reclaimed() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let (early, waiting) = ("a".repeat(64), "b".repeat(64));
        let (at, early_id, waiting_id) = (root.clone(), early.clone(), waiting.clone());
        store
            .call(move |db, _| {
                insert_project(db);
                with_ceo(db, &at, 120, 3);
                upload(db, &at, "ceo", &early_id);
                attach(db, "ceo", "turn-000", &early_id);
                upload(db, &at, "ceo", &waiting_id);
                attach(db, "ceo", "waiting", &waiting_id);
                db.execute(
                    "INSERT INTO harness_message_queue_v1(chat_id,id,ordinal,stored) VALUES('ceo','waiting',0,?1)",
                    [json!({"record": {"state": "pending", "updated_at_ms": NOW}}).to_string()],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        archive_all(&archive).await;
        let attachments = crate::attachments::AttachmentService::open(store.clone(), &root)
            .await
            .unwrap();
        attachments.sweep(NOW).await.unwrap();

        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM harness_turns WHERE chat_id='ceo' AND id='turn-000'"
            )
            .await,
            0
        );
        let sent =
            crate::attachments::sent_files(&store, &root, "ceo", Some("shop".into()), Vec::new())
                .await
                .unwrap();
        assert_eq!(
            sent.iter().map(|file| file.id.as_str()).collect::<Vec<_>>(),
            [early.as_str()]
        );
        assert!(!sent[0].is_current);
        assert!(root.join("attachments/shop").join(&early).is_file());
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM chat_attachment_uses_v1 WHERE chat_id='ceo'"
            )
            .await,
            2
        );
        assert_eq!(
            count(&store, "SELECT count(*) FROM chat_attachments_v1").await,
            2
        );
    }

    #[tokio::test]
    async fn attachments_of_an_archived_chat_move_with_it_and_their_files_are_reclaimed() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let file = "c".repeat(64);
        let (at, file_id) = (root.clone(), file.clone());
        store
            .call(move |db, _| {
                insert_project(db);
                insert_chat(db, &at, "loose", &[("first", "completed", SETTLED)]);
                upload(db, &at, "loose", &file_id);
                attach(db, "loose", "first", &file_id);
                anchor(db);
                Ok(())
            })
            .await
            .unwrap();

        archive_all(&archive).await;

        assert_eq!(
            count(&store, "SELECT count(*) FROM chat_attachment_uses_v1").await,
            0
        );
        let archived = open_month(&root, &month_of(SETTLED)).unwrap();
        let body: Vec<u8> = archived
            .query_row(
                "SELECT body FROM archived_parts_v1 WHERE kind='chat' AND id='loose' AND part=0",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let rows: Value =
            serde_json::from_slice(&decompressed(&body, u64::MAX >> 1).unwrap()).unwrap();
        let uses = archived_table(&rows, "chat_attachment_uses_v1");
        assert_eq!(column_values(&uses, "message_id"), [&json!("first")]);
        assert_eq!(column_values(&uses, "id"), [&json!(file)]);

        let attachments = crate::attachments::AttachmentService::open(store.clone(), &root)
            .await
            .unwrap();
        attachments.sweep(NOW).await.unwrap();
        assert_eq!(
            count(&store, "SELECT count(*) FROM chat_attachments_v1").await,
            0
        );
        assert!(!root.join("attachments/shop").join(&file).exists());
    }

    #[tokio::test]
    async fn a_ceo_turn_whose_files_cannot_be_copied_stays_live_and_newer_turns_still_move() {
        use std::os::unix::ffi::OsStrExt;
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                insert_project(db);
                with_ceo(db, &at, 120, 3);
                Ok(())
            })
            .await
            .unwrap();
        let linked = root.join("chats/instance-ceo/turn-005");
        std::fs::remove_dir_all(&linked).unwrap();
        std::fs::create_dir_all(root.join("elsewhere")).unwrap();
        std::fs::write(root.join("elsewhere/journal.jsonl"), "{}\n").unwrap();
        std::os::unix::fs::symlink(root.join("elsewhere"), &linked).unwrap();
        let unnamed = root
            .join("chats/instance-ceo/turn-007")
            .join(std::ffi::OsStr::from_bytes(b"bad\xff"));
        std::fs::write(&unnamed, "x").unwrap();

        let held = archive_collecting_held(&archive).await;

        assert_eq!(held, ["ceo_turns/ceo/turn-005", "ceo_turns/ceo/turn-007"]);
        let live = ceo_ordinals(&store).await;
        assert_eq!(live.len(), 102);
        assert_eq!(live[0], (0, "turn-005".to_owned()));
        assert_eq!(live[1], (1, "turn-007".to_owned()));
        assert_eq!(live[2], (2, "turn-023".to_owned()));
        assert!(
            live.iter()
                .enumerate()
                .all(|(index, (ordinal, _))| *ordinal == index as i64)
        );
        assert!(!root.join("chats/instance-ceo/turn-022").exists());
        assert!(linked.symlink_metadata().unwrap().file_type().is_symlink());
        assert!(root.join("elsewhere/journal.jsonl").exists());
        assert!(unnamed.exists());
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM archive_kept_turns_v1 WHERE chat_id='ceo'"
            )
            .await,
            2
        );

        assert!(archive_collecting_held(&archive).await.is_empty());
        assert_eq!(ceo_ordinals(&store).await.len(), 102);
    }

    #[tokio::test]
    async fn a_kept_ceo_turn_is_tried_again_after_a_week_and_moves_once_it_can_be_copied() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                insert_project(db);
                with_ceo(db, &at, 120, 3);
                Ok(())
            })
            .await
            .unwrap();
        let linked = root.join("chats/instance-ceo/turn-005");
        std::fs::remove_dir_all(&linked).unwrap();
        std::fs::create_dir_all(root.join("elsewhere")).unwrap();
        std::fs::write(root.join("elsewhere/journal.jsonl"), "{}\n").unwrap();
        std::os::unix::fs::symlink(root.join("elsewhere"), &linked).unwrap();
        let kept_at = || {
            count(
                &store,
                "SELECT kept_at_ms FROM archive_kept_turns_v1 WHERE turn_id='turn-005'",
            )
        };

        assert_eq!(
            archive_collecting_held(&archive).await,
            ["ceo_turns/ceo/turn-005"]
        );
        assert_eq!(kept_at().await, NOW);
        assert_eq!(ceo_ordinals(&store).await.len(), 101);
        assert!(
            archive_collecting_held_at(&archive, NOW + 6 * DAY_MS)
                .await
                .is_empty()
        );
        assert_eq!(kept_at().await, NOW);

        let retried = NOW + KEPT_TURN_RETRY_MS;
        assert_eq!(
            archive_collecting_held_at(&archive, retried).await,
            ["ceo_turns/ceo/turn-005"]
        );
        assert_eq!(kept_at().await, retried);
        assert!(
            archive_collecting_held_at(&archive, retried + DAY_MS)
                .await
                .is_empty()
        );
        assert_eq!(ceo_ordinals(&store).await[0], (0, "turn-005".to_owned()));
        assert_eq!(
            store.call(|db, _| Ok(kept_ceo_turns(db)?)).await.unwrap(),
            1
        );

        std::fs::remove_file(&linked).unwrap();
        std::fs::create_dir_all(&linked).unwrap();
        std::fs::write(linked.join("journal.jsonl"), "{\"turn\":\"turn-005\"}\n").unwrap();
        assert!(
            archive_collecting_held_at(&archive, retried + KEPT_TURN_RETRY_MS)
                .await
                .is_empty()
        );

        let live = ceo_ordinals(&store).await;
        assert_eq!(live.len(), 100);
        assert!(!live.iter().any(|(_, turn)| turn == "turn-005"));
        assert!(
            live.iter()
                .enumerate()
                .all(|(index, (ordinal, _))| *ordinal == index as i64)
        );
        assert!(!linked.exists());
        assert_eq!(
            count(&store, "SELECT count(*) FROM archive_kept_turns_v1").await,
            0
        );
        let moved = archive.read("turns", "ceo--turn-005").await.unwrap();
        assert_eq!(moved.turns.len(), 1);
        assert_eq!(moved.turns[0]["id"], "turn-005");
        assert_eq!(
            store.call(|db, _| Ok(kept_ceo_turns(db)?)).await.unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn attachments_of_an_archived_quest_move_with_it_and_only_its_own_files_are_reclaimed() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let (own, shared) = ("d".repeat(64), "e".repeat(64));
        let (at, own_id, shared_id) = (root.clone(), own.clone(), shared.clone());
        store
            .call(move |db, _| {
                insert_project(db);
                insert_task(db, &at, "quest", SETTLED, true);
                upload(db, &at, "chat-quest", &own_id);
                attach(db, "chat-quest", "turn-1", &own_id);
                upload(db, &at, "chat-quest", &shared_id);
                attach(db, "chat-quest", "turn-1", &shared_id);
                anchor(db);
                attach(db, "anchor", "turn-1", &shared_id);
                Ok(())
            })
            .await
            .unwrap();

        archive_all(&archive).await;

        assert_eq!(
            index_state(&store, "quest").await.as_deref(),
            Some("archived")
        );
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM chat_attachment_uses_v1 WHERE chat_id='chat-quest'"
            )
            .await,
            0
        );
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM chat_attachment_uses_v1 WHERE chat_id='anchor'"
            )
            .await,
            1
        );
        let archived = open_month(&root, &month_of(SETTLED)).unwrap();
        let body: Vec<u8> = archived
            .query_row(
                "SELECT body FROM archived_parts_v1 WHERE kind='task' AND id='quest' AND part=0",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let rows: Value =
            serde_json::from_slice(&decompressed(&body, u64::MAX >> 1).unwrap()).unwrap();
        let uses = archived_table(&rows, "chat_attachment_uses_v1");
        assert_eq!(
            column_values(&uses, "chat_id"),
            [&json!("chat-quest"), &json!("chat-quest")]
        );
        let mut ids: Vec<&Value> = column_values(&uses, "id");
        ids.sort_by_key(|id| id.as_str().map(str::to_owned));
        assert_eq!(ids, [&json!(own), &json!(shared)]);
        let read = archive.read("task", "quest").await.unwrap();
        assert_eq!(read.chats, ["chat-quest"]);
        assert_eq!(read.record["cleanup"], "removed");

        let attachments = crate::attachments::AttachmentService::open(store.clone(), &root)
            .await
            .unwrap();
        attachments.sweep(NOW).await.unwrap();
        assert!(!root.join("attachments/shop").join(&own).exists());
        assert!(root.join("attachments/shop").join(&shared).is_file());
        let sent = crate::attachments::sent_files(&store, &root, "anchor", None, Vec::new())
            .await
            .unwrap();
        assert!(sent.is_empty());

        store
            .call(|db, _| crate::attachments::release_in(db, "anchor", "turn-1"))
            .await
            .unwrap();
        attachments.sweep(NOW).await.unwrap();
        assert!(!root.join("attachments/shop").join(&shared).exists());
    }

    #[tokio::test]
    async fn a_chat_a_quest_still_names_is_found_without_reading_every_settled_quest() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, _archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                insert_project(db);
                insert_chat(db, &at, "loose", &[("first", "completed", SETTLED)]);
                insert_chat(db, &at, "named", &[("first", "completed", SETTLED)]);
                db.execute(
                    "INSERT INTO autonomous_tasks_v1(id,stored) VALUES('stopped',?1)",
                    [json!({"record": {"project_id": "shop", "state": "cancelled", "cleanup": "retained",
                        "updated_at_ms": SETTLED, "follow_up_of": "named"}, "held": ["named"]})
                    .to_string()],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let steps_with_settled = |settled: usize| {
            let store = store.clone();
            async move {
                store
                    .call(move |db, _| {
                        db.execute(
                            "DELETE FROM autonomous_tasks_v1 WHERE id LIKE 'settled-%'",
                            [],
                        )?;
                        for number in 0..settled {
                            db.execute(
                                "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2)",
                                params![
                                    format!("settled-{number}"),
                                    json!({"record": {"project_id": "shop", "state": "ready", "cleanup": "removed",
                                        "updated_at_ms": SETTLED, "notes": "x".repeat(200)}})
                                    .to_string()
                                ],
                            )?;
                        }
                        Ok(())
                    })
                    .await
                    .unwrap();
                let before = store.steps();
                let found = store
                    .call(|db, _| {
                        Ok((
                            belongs_to_a_quest(db, "named")?,
                            belongs_to_a_quest(db, "loose")?,
                        ))
                    })
                    .await
                    .unwrap();
                (found, store.steps() - before)
            }
        };

        let (few_found, few) = steps_with_settled(20).await;
        let (many_found, many) = steps_with_settled(3_000).await;

        assert_eq!(few_found, (true, false));
        assert_eq!(many_found, (true, false));
        assert!(
            many <= few + 64,
            "steps with 20 and 3000 settled quests: {few}, {many}"
        );
    }

    #[tokio::test]
    async fn the_next_chat_is_found_by_the_chat_update_index_alone() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        let plan: Vec<String> = store
            .call(move |db, _| {
                insert_project(db);
                for chat in ["tied-b", "tied-a", "tied-c"] {
                    insert_chat(db, &at, chat, &[("first", "completed", SETTLED)]);
                }
                anchor(db);
                Ok(db
                    .prepare(&format!("EXPLAIN QUERY PLAN {NEXT_CHAT}"))?
                    .query_map(params![0, 0, 0], |row| row.get::<_, String>(3))?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await
            .unwrap();

        assert!(plan[0].contains("harness_chats_by_update_v1"), "{plan:?}");
        assert!(
            !plan.iter().any(|step| step.contains("TEMP B-TREE")),
            "{plan:?}"
        );
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM sqlite_master WHERE name='archive_chat_candidates_v1'"
            )
            .await,
            0
        );
        archive_all(&archive).await;
        let mut units: Vec<String> = archive
            .list("chat", None)
            .await
            .unwrap()
            .units
            .into_iter()
            .map(|unit| unit.id)
            .collect();
        units.sort();
        assert_eq!(units, ["tied-a", "tied-b", "tied-c"]);
    }

    #[tokio::test]
    async fn the_migration_to_new_kinds_keeps_every_archived_task() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let (store, archive) = opened(&root);
        let at = root.clone();
        store
            .call(move |db, _| {
                insert_task(db, &at, "quest", SETTLED, true);
                anchor(db);
                Ok(())
            })
            .await
            .unwrap();
        archive_all(&archive).await;
        let before = archive.read("task", "quest").await.unwrap();
        store
            .call(|db, _| {
                db.execute_batch(
                    "DROP TRIGGER archive_keeps_turns_in_order;
                     DROP INDEX archive_unsettled_tasks_v1;
                     DROP TABLE archive_kept_turns_v1;
                     CREATE TABLE archive_index_older(
                        kind TEXT NOT NULL CHECK(kind IN ('task')),
                        id TEXT NOT NULL,
                        project_id TEXT NOT NULL,
                        settled_at_ms INTEGER NOT NULL,
                        month TEXT NOT NULL,
                        bytes INTEGER NOT NULL CHECK(bytes>=0),
                        sha256 TEXT NOT NULL,
                        state TEXT NOT NULL CHECK(state IN ('copying','verifying','removing','purging','archived')),
                        next_part INTEGER NOT NULL,
                        parts INTEGER NOT NULL,
                        PRIMARY KEY(kind,id));
                     INSERT INTO archive_index_older SELECT kind,id,project_id,settled_at_ms,month,bytes,sha256,state,next_part,parts FROM archive_index_v1;
                     DROP TABLE archive_index_v1;
                     ALTER TABLE archive_index_older RENAME TO archive_index_v1;
                     CREATE INDEX archive_index_in_progress_v1 ON archive_index_v1(kind,id) WHERE state<>'archived';
                     CREATE INDEX archive_index_by_month_v1 ON archive_index_v1(month);
                     UPDATE archive_schema SET version=3;",
                )?;
                Ok(())
            })
            .await
            .unwrap();
        drop(archive);
        drop(store);

        let (store, archive) = opened(&root);

        assert_eq!(
            count(&store, "SELECT version FROM archive_schema").await,
            SCHEMA.migrations.len() as i64
        );
        let after = archive.read("task", "quest").await.unwrap();
        assert_eq!(after.archived.sha256, before.archived.sha256);
        assert_eq!(after.archived.bytes, before.archived.bytes);
        assert_eq!(after.record, before.record);
        assert_eq!(
            count(
                &store,
                "SELECT count(*) FROM archive_index_v1 WHERE kind='task' AND state='archived'"
            )
            .await,
            1
        );
        assert!(
            store
                .call(|db, _| Ok(db.execute(
                    "INSERT INTO archive_index_v1(kind,id,project_id,settled_at_ms,month,bytes,sha256,state,next_part,parts)
                     VALUES('chat','probe','',0,'2025-01',0,'','archived',0,0)",
                    [],
                )?))
                .await
                .is_ok()
        );
    }
}
