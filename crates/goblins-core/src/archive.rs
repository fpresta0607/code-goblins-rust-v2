use crate::{
    housekeeping::{ENTRIES_PER_ACTION, Outcome, open_folder, open_root, purge},
    projects::validate_id,
    retention::{self, DAY_MS},
    state::{Schema, StateError, StateStore},
};
use base64::Engine;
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
        "DROP TRIGGER IF EXISTS merge_train_ends_no_delete;"],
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
const MONTH_BYTES: usize = 7;

pub const MOVED_WITH_A_TASK: [&str; 28] = [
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
    "harness_turns",
    "harness_takeovers",
    "harness_message_queue_v1",
    "full_access_grants_v2",
    "chat_permission_modes_v1",
    "chat_allowed_operations_v1",
    "chat_commands_v1",
    "chat_bridges_v1",
    "harness_chats",
    "merge_train_v1",
    "autonomous_task_events_v1",
    "autonomous_tasks_v1",
];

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Members {
    pub(crate) task_id: String,
    pub(crate) chats: Vec<String>,
    pub(crate) sessions: Vec<String>,
    pub(crate) instances: Vec<String>,
    pub(crate) shows: Vec<i64>,
    pub(crate) messages: Vec<i64>,
    pub(crate) overlaps: Vec<i64>,
    pub(crate) pictures: Vec<(String, String)>,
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
    chats.retain(|chat| {
        db.query_row(
            "SELECT 1 FROM harness_chats WHERE id=?1",
            [chat],
            |_| Ok(()),
        )
        .optional()
        .ok()
        .flatten()
        .is_some()
    });
    let chats: Vec<String> = chats.into_iter().collect();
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
    let messages = numbers(
        db,
        "SELECT seq FROM task_messages_v1 WHERE task_id=?1",
        &task,
    )?;
    let overlaps = numbers(
        db,
        "SELECT seq FROM edit_overlaps_v1 WHERE first_task_id=?1
           AND NOT EXISTS(SELECT 1 FROM autonomous_tasks_v1 WHERE id=second_task_id)
         UNION SELECT seq FROM edit_overlaps_v1 WHERE second_task_id=?1
           AND NOT EXISTS(SELECT 1 FROM autonomous_tasks_v1 WHERE id=first_task_id)",
        &task,
    )?;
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
    Ok(Members {
        task_id: task_id.to_owned(),
        chats,
        sessions,
        instances,
        shows,
        messages,
        overlaps,
        pictures: unused,
    })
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
    let task = vec![Sql::Text(members.task_id.clone())];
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
        | "chat_permission_modes_v1"
        | "chat_allowed_operations_v1"
        | "chat_commands_v1"
        | "chat_bridges_v1" => ("chat_id", text(&members.chats)),
        "harness_chats" => ("id", text(&members.chats)),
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
    Ok(json!({"task_id": members.task_id, "tables": tables}))
}

fn remove_rows(db: &Connection, members: &Members) -> rusqlite::Result<()> {
    db.execute(
        "INSERT OR IGNORE INTO archive_moved_v1(id) VALUES(?1)",
        [&members.task_id],
    )?;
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
    db.execute("DELETE FROM archive_moved_v1", [])?;
    Ok(())
}

fn compressed(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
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

fn files_of(root: &Path, instances: &[String]) -> std::io::Result<Files> {
    let mut files = Vec::new();
    let mut listed = 0;
    let base = open_root(root)?;
    let chats = match open_folder(&base, Path::new("chats")) {
        Ok(chats) => chats,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Ok(files)),
        Err(error) => return Err(error),
    };
    for instance in instances {
        if validate_id(instance).is_err() {
            continue;
        }
        let mut stack = vec![(
            format!("chats/{instance}"),
            match open_folder(&chats, Path::new(instance)) {
                Ok(folder) => folder,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            },
        )];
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
    id: String,
    month: String,
    state: String,
    next_part: i64,
    parts: i64,
}

fn in_progress(db: &Connection) -> rusqlite::Result<Option<Progress>> {
    db.query_row(
        "SELECT id,month,state,next_part,parts FROM archive_index_v1 INDEXED BY archive_index_in_progress_v1
         WHERE kind='task' AND state<>'archived' LIMIT 1",
        [],
        |row| {
            Ok(Progress {
                id: row.get(0)?,
                month: row.get(1)?,
                state: row.get(2)?,
                next_part: row.get(3)?,
                parts: row.get(4)?,
            })
        },
    )
    .optional()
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

pub(crate) fn protected_because(
    db: &Connection,
    members: &Members,
) -> rusqlite::Result<Option<&'static str>> {
    let task = &members.task_id;
    let quoted = format!("\"{task}\"");
    let is = |sql: &str, value: &str| -> rusqlite::Result<bool> {
        db.prepare_cached(sql)?
            .query_row([value], |row| row.get::<_, bool>(0))
    };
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
    for chat in &members.chats {
        if is(
            "SELECT EXISTS(SELECT 1 FROM portfolio_ceo_v1 WHERE chat_id=?1)",
            chat,
        )? {
            return Ok(Some("the CEO is bound to one of its chats"));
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
}

#[derive(Clone, Debug, Serialize)]
pub struct ArchivedTask {
    pub archived: ArchivedUnit,
    pub record: Value,
    pub chats: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Deleted {
    pub through_month: String,
    pub months: Vec<String>,
    pub units: u64,
}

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

    pub async fn read(&self, kind: &str, id: &str) -> Result<ArchivedTask> {
        if kind != "task" {
            return Err(ArchiveError::NotFound(format!(
                "{kind} is not an archived kind"
            )));
        }
        validate_id(id).map_err(|error| ArchiveError::Invalid(error.to_string()))?;
        let id = id.to_owned();
        let root = self.root.clone();
        self.store
            .call(move |db, _| Ok(read(db, &root, &id)))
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

fn read(db: &Connection, root: &Path, id: &str) -> Result<ArchivedTask> {
    let found: Option<(String, i64, String, i64, String)> = db
        .query_row(
            "SELECT project_id,settled_at_ms,month,bytes,sha256 FROM archive_index_v1 WHERE kind='task' AND id=?1 AND state IN ('purging','archived')",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .optional()?;
    let Some((project_id, settled_at_ms, month, bytes, sha256)) = found else {
        return Err(ArchiveError::NotFound(format!(
            "quest {id} is not archived"
        )));
    };
    let archive = open_month(root, &month)?;
    let (stored_digest, body): (String, Vec<u8>) = archive.query_row(
        "SELECT sha256,body FROM archived_parts_v1 WHERE kind='task' AND id=?1 AND part=0",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let content = decompressed(&body, u64::MAX >> 1)?;
    if digest(&content) != stored_digest {
        return Err(ArchiveError::Conflict(format!(
            "the archived rows of quest {id} do not match their digest"
        )));
    }
    let rows: Value = serde_json::from_slice(&content)?;
    let table = |name: &str| {
        rows["tables"]
            .as_array()
            .and_then(|tables| tables.iter().find(|table| table["table"] == name))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let task = table("autonomous_tasks_v1");
    let stored = task["rows"][0][1]
        .as_str()
        .map(serde_json::from_str::<Value>)
        .transpose()?
        .unwrap_or(Value::Null);
    let chats = table("harness_chats")["rows"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row[0].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    Ok(ArchivedTask {
        archived: ArchivedUnit {
            kind: "task".into(),
            id: id.to_owned(),
            project_id,
            settled_at_ms,
            month,
            bytes: bytes as u64,
            sha256,
        },
        record: stored["record"].clone(),
        chats,
    })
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
        "DELETE FROM archive_index_v1 WHERE kind='task' AND id=?1",
        [&progress.id],
    )?;
    let archive = open_month(root, &progress.month)?;
    archive.execute(
        "DELETE FROM archived_parts_v1 WHERE kind='task' AND id=?1 AND (part=0 OR NOT ?2)",
        params![progress.id, has_only_copy],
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
        "SELECT count(*) FROM archived_parts_v1 WHERE kind='task' AND id=?1 AND part<?2",
        params![progress.id, progress.parts],
        |row| row.get(0),
    )?;
    let stored: Option<String> = archive
        .query_row(
            "SELECT sha256 FROM archived_parts_v1 WHERE kind='task' AND id=?1 AND part=0",
            [&progress.id],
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
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM archive_index_v1 WHERE kind='task' AND id=?1)",
        [task_id],
        |row| row.get(0),
    )
}

fn step(db: &mut Connection, root: &Path, cursor: Option<&str>, now_ms: i64) -> Result<Step> {
    if let Some(progress) = in_progress(db)? {
        return continue_unit(db, root, progress);
    }
    let policy =
        retention::current(db).map_err(|error| ArchiveError::Invalid(error.to_string()))?;
    let Some(keep_days) = policy
        .kinds
        .iter()
        .find(|entry| entry.kind == "tasks" && entry.action == retention::Action::Archive)
        .and_then(|entry| entry.keep_days)
    else {
        return Ok(Step::Finished);
    };
    let Some(candidate) = next_candidate(db, cursor, now_ms - i64::from(keep_days) * DAY_MS)?
    else {
        return Ok(Step::Finished);
    };
    let members = members(db, &candidate.id)?;
    let why = if is_archived(db, &candidate.id)? {
        Some("an earlier quest with this ID is already archived")
    } else {
        match protected_because(db, &members)? {
            Some(why) => Some(why),
            None => files_of(root, &members.instances)?.err(),
        }
    };
    if let Some(why) = why {
        return Ok(Step::Held {
            unit: format!("tasks/{}", candidate.id),
            cursor: Some(candidate.cursor),
            why: why.to_owned(),
        });
    }
    let content = serde_json::to_vec(&rows(db, &members)?)?;
    let sha256 = digest(&content);
    let body = compressed(&content)?;
    let month = month_of(candidate.settled_at_ms);
    let archive = open_month(root, &month)?;
    archive.execute(
        "INSERT OR REPLACE INTO archived_parts_v1(kind,id,part,name,sha256,body) VALUES('task',?1,0,'rows',?2,?3)",
        params![candidate.id, sha256, body],
    )?;
    db.execute(
        "INSERT INTO archive_index_v1(kind,id,project_id,settled_at_ms,month,bytes,sha256,state,next_part,parts)
         VALUES('task',?1,?2,?3,?4,?5,?6,'copying',1,0)",
        params![
            candidate.id,
            candidate.project_id,
            candidate.settled_at_ms,
            month,
            body.len() as i64,
            sha256
        ],
    )?;
    Ok(Step::Examined(candidate.cursor))
}

fn continue_unit(db: &mut Connection, root: &Path, progress: Progress) -> Result<Step> {
    let members = members(db, &progress.id)?;
    let chunks = if progress.state == "purging" {
        Vec::new()
    } else {
        match files_of(root, &members.instances)? {
            Ok(files) => chunks(&files),
            Err(why) => {
                abandon(db, root, &progress, false)?;
                return Ok(Step::Held {
                    unit: format!("tasks/{}", progress.id),
                    cursor: None,
                    why: why.to_owned(),
                });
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
                    "UPDATE archive_index_v1 SET state='verifying',next_part=0,parts=?2 WHERE kind='task' AND id=?1",
                    params![progress.id, chunks.len() as i64 + 1],
                )?;
                return Ok(Step::Working);
            };
            let bytes = read_chunk(root, chunk)?;
            let body = compressed(&bytes)?;
            let archive = open_month(root, &progress.month)?;
            archive.execute(
                "INSERT OR REPLACE INTO archived_parts_v1(kind,id,part,name,sha256,body) VALUES('task',?1,?2,?3,?4,?5)",
                params![
                    progress.id,
                    progress.next_part,
                    format!("{}@{}", chunk.path, chunk.offset),
                    digest(&bytes),
                    body
                ],
            )?;
            db.execute(
                "UPDATE archive_index_v1 SET next_part=next_part+1,bytes=bytes+?2 WHERE kind='task' AND id=?1",
                params![progress.id, body.len() as i64],
            )?;
            Ok(Step::Working)
        }
        "verifying" => {
            if progress.next_part >= progress.parts {
                db.execute(
                    "UPDATE archive_index_v1 SET state='removing' WHERE kind='task' AND id=?1",
                    [&progress.id],
                )?;
                return Ok(Step::Working);
            }
            let archive = open_month(root, &progress.month)?;
            let stored: Option<(String, String, Vec<u8>)> = archive
                .query_row(
                    "SELECT name,sha256,body FROM archived_parts_v1 WHERE kind='task' AND id=?1 AND part=?2",
                    params![progress.id, progress.next_part],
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
                return Ok(Step::Held {
                    unit: format!("tasks/{}", progress.id),
                    cursor: None,
                    why: "its rows or files changed while they were copied; it is copied again on a later pass".into(),
                });
            }
            db.execute(
                "UPDATE archive_index_v1 SET next_part=next_part+1 WHERE kind='task' AND id=?1",
                [&progress.id],
            )?;
            Ok(Step::Working)
        }
        "removing" => {
            let tx = db.transaction()?;
            if let Some(why) = held_before_removal(&tx, root, &progress, &members, copied)? {
                drop(tx);
                abandon(db, root, &progress, has_only_copy)?;
                return Ok(Step::Held {
                    unit: format!("tasks/{}", progress.id),
                    cursor: None,
                    why: why.to_owned(),
                });
            }
            let removed = remove_rows(&tx, &members).and_then(|()| {
                tx.execute(
                    "UPDATE archive_index_v1 SET state='purging',next_part=0 WHERE kind='task' AND id=?1",
                    [&progress.id],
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
                    Ok(Step::Held {
                        unit: format!("tasks/{}", progress.id),
                        cursor: None,
                        why: format!("its rows could not be moved: {error}"),
                    })
                }
            }
        }
        _ => {
            let instances: Vec<String> = members.instances.clone();
            let purged = archived_instances(root, &progress, &instances)?;
            for instance in purged {
                if validate_id(&instance).is_err() {
                    continue;
                }
                if purge(root, &format!("chats/{instance}"))? == Outcome::More {
                    return Ok(Step::Working);
                }
            }
            db.execute(
                "UPDATE archive_index_v1 SET state='archived' WHERE kind='task' AND id=?1",
                [&progress.id],
            )?;
            Ok(Step::Working)
        }
    }
}

fn archived_instances(root: &Path, progress: &Progress, live: &[String]) -> Result<Vec<String>> {
    let archive = open_month(root, &progress.month)?;
    let mut statement = archive
        .prepare("SELECT name FROM archived_parts_v1 WHERE kind='task' AND id=?1 AND part>0")?;
    let mut instances: BTreeSet<String> = statement
        .query_map([&progress.id], |row| row.get::<_, String>(0))?
        .filter_map(|name| {
            name.ok()?
                .strip_prefix("chats/")?
                .split('/')
                .next()
                .map(str::to_owned)
        })
        .collect();
    let body: Option<Vec<u8>> = archive
        .query_row(
            "SELECT body FROM archived_parts_v1 WHERE kind='task' AND id=?1 AND part=0",
            [&progress.id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(body) = body {
        let rows: Value = serde_json::from_slice(&decompressed(&body, u64::MAX >> 1)?)?;
        if let Some(tables) = rows["tables"].as_array() {
            for table in tables
                .iter()
                .filter(|table| table["table"] == "harness_chats")
            {
                let stored_at = table["columns"]
                    .as_array()
                    .and_then(|columns| columns.iter().position(|column| column == "stored"));
                for row in table["rows"].as_array().into_iter().flatten() {
                    if let Some(instance) = stored_at
                        .and_then(|index| row[index].as_str())
                        .and_then(|stored| serde_json::from_str::<Value>(stored).ok())
                        .and_then(|stored| stored["instance_id"].as_str().map(str::to_owned))
                    {
                        instances.insert(instance);
                    }
                }
            }
        }
    }
    instances.extend(live.iter().cloned());
    Ok(instances.into_iter().collect())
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
                        "SELECT state FROM archive_index_v1 WHERE id=?1",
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
}
