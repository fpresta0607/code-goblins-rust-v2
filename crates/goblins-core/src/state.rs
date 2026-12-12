//! One serialized SQLite writer and durable session events.
//!
//! The bounded writer actor is adopted from the Goblins Rust prototype.
//! This separate database deliberately rejects the prototype's schema.

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use thiserror::Error;
use tokio::sync::{mpsc, oneshot, watch};

pub(crate) const APPLICATION_ID: i64 = 0x47424832;
const WAL_LIMIT_BYTES: i64 = 64 * 1024 * 1024;
pub const PAGES_PER_UPKEEP: i64 = 256;

pub(crate) struct Schema {
    pub(crate) module: &'static str,
    pub(crate) migrations: &'static [&'static str],
}

const SESSIONS: Schema = Schema {
    module: "sessions",
    migrations: &[
        "CREATE TABLE sessions (
          id TEXT PRIMARY KEY NOT NULL,
          request_digest TEXT NOT NULL,
          priority INTEGER NOT NULL,
          created_at_ms INTEGER NOT NULL,
          data TEXT NOT NULL CHECK(json_valid(data))
        );
        CREATE INDEX session_queue ON sessions(priority DESC,created_at_ms,id);
        CREATE TABLE session_operations (
          session_id TEXT NOT NULL REFERENCES sessions(id),
          operation_id TEXT NOT NULL,
          kind TEXT NOT NULL,
          digest TEXT NOT NULL,
          state TEXT NOT NULL CHECK(state IN ('pending','complete','uncertain')),
          result TEXT CHECK(result IS NULL OR json_valid(result)),
          PRIMARY KEY(session_id,operation_id)
        );
        CREATE TABLE session_events (
          seq INTEGER PRIMARY KEY AUTOINCREMENT,
          session_id TEXT NOT NULL REFERENCES sessions(id),
          kind TEXT NOT NULL,
          payload TEXT NOT NULL CHECK(json_valid(payload)),
          created_at_ms INTEGER NOT NULL
        );
        CREATE INDEX session_events_session ON session_events(session_id,seq);
        CREATE TRIGGER session_events_no_update BEFORE UPDATE ON session_events BEGIN SELECT RAISE(ABORT,'events are append-only'); END;
        CREATE TRIGGER session_events_no_delete BEFORE DELETE ON session_events BEGIN SELECT RAISE(ABORT,'events are append-only'); END;",
        "CREATE TABLE session_operation_acknowledgements (
          session_id TEXT NOT NULL,
          operation_id TEXT NOT NULL,
          note TEXT NOT NULL CHECK(length(trim(note)) > 0 AND length(CAST(note AS BLOB)) <= 2048),
          acknowledged_at_ms INTEGER NOT NULL,
          PRIMARY KEY(session_id,operation_id),
          FOREIGN KEY(session_id,operation_id) REFERENCES session_operations(session_id,operation_id)
        );
        CREATE TRIGGER session_acknowledgements_no_update BEFORE UPDATE ON session_operation_acknowledgements BEGIN SELECT RAISE(ABORT,'acknowledgements are append-only'); END;
        CREATE TRIGGER session_acknowledgements_no_delete BEFORE DELETE ON session_operation_acknowledgements BEGIN SELECT RAISE(ABORT,'acknowledgements are append-only'); END;
        CREATE INDEX IF NOT EXISTS session_unsettled ON sessions(priority DESC,created_at_ms,id)
          WHERE json_extract(data,'$.record.reservation_held') OR json_extract(data,'$.record.launch_state')='queued';",
    ],
};

const SCHEMAS: [&Schema; 42] = [
    &crate::projects::SCHEMA,
    &crate::repository_index::SCHEMA,
    &crate::semantic_index::SCHEMA,
    &crate::redis_cache::SCHEMA,
    &crate::context::SCHEMA,
    &crate::integrations::SCHEMA,
    &crate::integrations::ssh::SCHEMA,
    &crate::worker_ledger::SCHEMA,
    &crate::harness::SCHEMA,
    &crate::away::SCHEMA,
    &crate::environment::SCHEMA,
    &crate::agents::SCHEMA,
    &crate::gates::SCHEMA,
    &crate::gates::DELIVERY_SCHEMA,
    &crate::mcp::SCHEMA,
    &crate::bridge::SCHEMA,
    &crate::portfolio::SCHEMA,
    &crate::questions::SCHEMA,
    &crate::decided_by::SCHEMA,
    &crate::mobile::SCHEMA,
    &crate::phone::SCHEMA,
    &crate::portfolio_queue::SCHEMA,
    &crate::decision_model::SCHEMA,
    &crate::tasks::SCHEMA,
    &crate::tasks::LANDING_SCHEMA,
    &crate::overlap::SCHEMA,
    &crate::task_checks::SCHEMA,
    &crate::rules::SCHEMA,
    &crate::task_messages::SCHEMA,
    &crate::orchestration::SCHEMA,
    &crate::owner_cards::SCHEMA,
    &crate::ceo_wake::SCHEMA,
    &crate::shows::SCHEMA,
    &crate::pictures::SCHEMA,
    &crate::computer::SCHEMA,
    &crate::speech::SCHEMA,
    &crate::workflow::SCHEMA,
    &crate::attachments::SCHEMA,
    &crate::retention::SCHEMA,
    &crate::storage::SCHEMA,
    &crate::housekeeping::SCHEMA,
    &crate::archive::SCHEMA,
];

pub type Result<T> = std::result::Result<T, StateError>;

#[derive(Debug, Error)]
pub enum StateError {
    #[error("database operation failed: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("state writer failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("stored JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("state writer is closed")]
    Closed,
    #[error("invalid state: {0}")]
    InvalidInput(String),
    #[error("{0}")]
    Conflict(String),
    #[error("worker authentication denied")]
    WorkerAuthentication,
    #[error("refusing an unrelated database")]
    ForeignDatabase,
    #[error(
        "the state's {module} tables are at version {recorded}, and this build knows versions up to {known}; open the state with the build that wrote it or a newer one"
    )]
    NewerSchema {
        module: &'static str,
        recorded: i64,
        known: usize,
    },
}

pub trait Clock: Send + Sync + 'static {
    fn now_ms(&self) -> i64;
}
pub struct SystemClock;
impl Clock for SystemClock {
    fn now_ms(&self) -> i64 {
        now_ms()
    }
}
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}
type Job = Box<dyn FnOnce(&mut Connection, &dyn Clock) + Send>;
#[derive(Clone)]
pub struct StateStore {
    pub tasks: tokio_util::task::TaskTracker,
    pub shutdown: tokio_util::sync::CancellationToken,
    pub drain_expired: tokio_util::sync::CancellationToken,
    sender: mpsc::Sender<Job>,
    clock: Arc<dyn Clock>,
    steps: Arc<AtomicU64>,
    rows_written: Arc<AtomicU64>,
    closed: watch::Receiver<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    pub seq: u64,
    pub session_id: String,
    pub kind: String,
    pub payload: Value,
    pub created_at_ms: i64,
}

impl StateStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_clock(path, Arc::new(SystemClock))
    }

    pub fn open_with_clock(path: impl AsRef<Path>, clock: Arc<dyn Clock>) -> Result<Self> {
        let path = path.as_ref().to_owned();
        let (sender, mut receiver) = mpsc::channel::<Job>(128);
        let (send_ready, receive_ready) = std::sync::mpsc::sync_channel(1);
        let steps = Arc::new(AtomicU64::new(0));
        let counted = steps.clone();
        let rows_written = Arc::new(AtomicU64::new(0));
        let written = rows_written.clone();
        let (close, closed) = watch::channel(false);
        let writer_clock = clock.clone();
        std::thread::Builder::new()
            .name("goblins-state-writer".into())
            .spawn(move || {
                let initialized = initialize(&path).and_then(|connection| {
                    connection.progress_handler(
                        1,
                        Some(move || {
                            counted.fetch_add(1, Ordering::Relaxed);
                            false
                        }),
                    )?;
                    Ok(connection)
                });
                let mut connection = match initialized {
                    Ok(connection) => {
                        if send_ready.send(Ok(())).is_err() {
                            return;
                        }
                        connection
                    }
                    Err(error) => {
                        let _ = send_ready.send(Err(error));
                        return;
                    }
                };
                while let Some(job) = receiver.blocking_recv() {
                    job(&mut connection, writer_clock.as_ref());
                    written.store(connection.total_changes(), Ordering::Relaxed);
                }
                drop(connection);
                let _ = close.send(true);
            })?;
        receive_ready.recv().map_err(|_| StateError::Closed)??;
        Ok(Self {
            tasks: Default::default(),
            shutdown: Default::default(),
            drain_expired: Default::default(),
            sender,
            clock,
            steps,
            rows_written,
            closed,
        })
    }

    pub fn when_closed(&self) -> impl Future<Output = ()> + Send + 'static {
        let mut closed = self.closed.clone();
        async move {
            let _ = closed.wait_for(|closed| *closed).await;
        }
    }

    pub fn now_ms(&self) -> i64 {
        self.clock.now_ms()
    }

    pub fn steps(&self) -> u64 {
        self.steps.load(Ordering::Relaxed)
    }

    pub fn rows_written(&self) -> u64 {
        self.rows_written.load(Ordering::Relaxed)
    }

    pub async fn upkeep(&self, is_idle: bool) -> Result<()> {
        self.call(move |db, _| {
            let mut statement =
                db.prepare(&format!("PRAGMA incremental_vacuum({PAGES_PER_UPKEEP})"))?;
            let mut rows = statement.query([])?;
            while rows.next()?.is_some() {}
            if is_idle {
                db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
            }
            Ok(())
        })
        .await
    }

    pub(crate) async fn call<T, F>(&self, operation: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection, &dyn Clock) -> Result<T> + Send + 'static,
    {
        let (send, receive) = oneshot::channel();
        self.sender
            .send(Box::new(move |connection, clock| {
                let _ = send.send(operation(connection, clock));
            }))
            .await
            .map_err(|_| StateError::Closed)?;
        receive.await.map_err(|_| StateError::Closed)?
    }

    pub async fn events(&self, after: u64, limit: usize) -> Result<Vec<Event>> {
        if limit == 0 || limit > 1000 || after > i64::MAX as u64 {
            return Err(StateError::InvalidInput(
                "event limit must be 1-1000 and cursor must fit SQLite".into(),
            ));
        }
        self.call(move |connection, _| {
            let mut statement = connection.prepare("SELECT seq,session_id,kind,payload,created_at_ms FROM session_events WHERE seq>?1 ORDER BY seq LIMIT ?2")?;
            let rows = statement.query_map(rusqlite::params![after as i64,limit as i64], |row| {
                Ok((row.get::<_,i64>(0)?, row.get::<_,String>(1)?, row.get::<_,String>(2)?, row.get::<_,String>(3)?, row.get::<_,i64>(4)?))
            })?;
            rows.map(|row| {
                let (seq,session_id,kind,payload,created_at_ms) = row?;
                Ok(Event {seq: u64::try_from(seq).map_err(|_| StateError::InvalidInput("negative event sequence".into()))?,session_id,kind,payload:serde_json::from_str(&payload)?,created_at_ms})
            }).collect()
        }).await
    }
}

fn every_schema() -> impl Iterator<Item = &'static Schema> {
    std::iter::once(&SESSIONS).chain(SCHEMAS)
}

pub(crate) fn known_version(module: &str) -> Option<usize> {
    every_schema()
        .find(|schema| schema.module == module)
        .map(|schema| schema.migrations.len())
}

pub(crate) fn recorded_versions(connection: &Connection) -> Result<BTreeMap<String, i64>> {
    every_schema()
        .map(|schema| Ok((schema.module.to_owned(), recorded(connection, schema)?)))
        .collect()
}

fn recorded(connection: &Connection, schema: &Schema) -> Result<i64> {
    if schema.module == SESSIONS.module {
        return Ok(connection.pragma_query_value(None, "user_version", |row| row.get(0))?);
    }
    let table = format!("{}_schema", schema.module);
    let present: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [&table],
        |row| row.get(0),
    )?;
    if !present {
        return Ok(0);
    }
    Ok(connection
        .query_row(
            &format!("SELECT version FROM {table} WHERE singleton=1"),
            [],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(0))
}

pub(crate) fn is_engine_database(connection: &Connection) -> Result<bool> {
    let application_id: i64 =
        connection.pragma_query_value(None, "application_id", |row| row.get(0))?;
    Ok(application_id == APPLICATION_ID)
}

pub(crate) fn migrate_at(path: &Path) -> Result<()> {
    initialize(path).map(drop)
}

fn pending(schema: &Schema, recorded: i64) -> Result<&'static [&'static str]> {
    usize::try_from(recorded)
        .ok()
        .and_then(|applied| schema.migrations.get(applied..))
        .ok_or(StateError::NewerSchema {
            module: schema.module,
            recorded,
            known: schema.migrations.len(),
        })
}

fn migrate(tx: &rusqlite::Transaction<'_>, schema: &Schema) -> Result<()> {
    let table = format!("{}_schema", schema.module);
    tx.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS {table}(singleton INTEGER PRIMARY KEY CHECK(singleton=1),version INTEGER NOT NULL)"
    ))?;
    let recorded: Option<i64> = tx
        .query_row(
            &format!("SELECT version FROM {table} WHERE singleton=1"),
            [],
            |row| row.get(0),
        )
        .optional()?;
    let pending = pending(schema, recorded.unwrap_or(0))?;
    if pending.is_empty() {
        return Ok(());
    }
    for migration in pending {
        tx.execute_batch(migration)?;
    }
    tx.execute(
        &format!("INSERT INTO {table}(singleton,version) VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET version=excluded.version"),
        [schema.migrations.len() as i64],
    )?;
    Ok(())
}

pub(crate) fn check_versions(connection: &Connection) -> Result<()> {
    for schema in every_schema() {
        pending(schema, recorded(connection, schema)?)?;
    }
    let mut schemas = connection
        .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name GLOB '*_schema'")?;
    for name in schemas.query_map([], |row| row.get::<_, String>(0))? {
        let name = name?;
        if name == "harness_schema" {
            let version: i64 =
                connection.query_row("SELECT version FROM harness_schema", [], |row| row.get(0))?;
            if !(1..=3).contains(&version) {
                return Err(StateError::InvalidInput(
                    "unsupported harness schema".into(),
                ));
            }
        } else if known_version(name.trim_end_matches("_schema")).is_none() {
            return Err(StateError::InvalidInput(format!(
                "unknown {name} tables; open the state with the build that wrote it or a newer one"
            )));
        }
    }
    Ok(())
}

pub(crate) fn inspect(path: &Path) -> Result<Connection> {
    use rusqlite::OpenFlags;
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    if std::fs::metadata(wal).is_ok_and(|file| file.len() > 0) {
        return Ok(Connection::open_with_flags(path, flags)?);
    }
    let mut uri = url::Url::from_file_path(path.canonicalize()?)
        .map_err(|_| StateError::InvalidInput("invalid database path".into()))?;
    uri.set_query(Some("immutable=1"));
    Ok(Connection::open_with_flags(
        uri.as_str(),
        flags | OpenFlags::SQLITE_OPEN_URI,
    )?)
}

pub(crate) fn check_database_files(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut file = path.as_os_str().to_owned();
            file.push(suffix);
            match std::fs::symlink_metadata(file) {
                Ok(found) if !found.is_file() || found.nlink() != 1 => {
                    return Err(StateError::InvalidInput(
                        "database and sidecars must be plain files without links".into(),
                    ));
                }
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
    }
    Ok(())
}

pub(crate) fn preflight(path: &Path) -> Result<()> {
    check_database_files(path)?;
    if path.try_exists()? && path.metadata()?.len() > 0 {
        let database = inspect(path)?;
        if is_engine_database(&database)? {
            check_versions(&database)?;
        } else if database.pragma_query_value(None, "application_id", |row| row.get::<_, i64>(0))?
            != 0
        {
            return Err(StateError::ForeignDatabase);
        }
    }
    Ok(())
}

fn initialize(path: &Path) -> Result<Connection> {
    preflight(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(path)?;
    }
    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_secs(5))?;
    let application_id: i64 =
        connection.pragma_query_value(None, "application_id", |row| row.get(0))?;
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if application_id != 0 && application_id != APPLICATION_ID {
        return Err(StateError::ForeignDatabase);
    }
    let pending = pending(&SESSIONS, version)?;
    if application_id == 0 {
        let tables: i64 = connection.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'",
            [],
            |row| row.get(0),
        )?;
        if tables != 0 || version != 0 {
            return Err(StateError::ForeignDatabase);
        }
    }
    if application_id == 0 {
        connection.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    }
    connection.pragma_update(None, "journal_mode", "WAL")?;
    connection.pragma_update(None, "journal_size_limit", WAL_LIMIT_BYTES)?;
    let mode: String = connection.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(StateError::InvalidInput(
            "state requires local SQLite WAL storage".into(),
        ));
    }
    connection.pragma_update(None, "foreign_keys", true)?;
    connection.pragma_update(None, "synchronous", "FULL")?;
    let tx = connection.transaction()?;
    if !pending.is_empty() {
        for migration in pending {
            tx.execute_batch(migration)?;
        }
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        tx.pragma_update(None, "user_version", SESSIONS.migrations.len() as i64)?;
    }
    for schema in SCHEMAS {
        migrate(&tx, schema)?;
    }
    tx.commit()?;
    let auto_vacuum: i64 = connection.pragma_query_value(None, "auto_vacuum", |row| row.get(0))?;
    if auto_vacuum == 0 && has_room_to_vacuum(path) {
        connection.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
        connection.execute_batch("VACUUM")?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for suffix in ["", "-wal", "-shm"] {
            let mut file = path.as_os_str().to_owned();
            file.push(suffix);
            match std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)) {
                Err(error)
                    if error.kind() == std::io::ErrorKind::NotFound && !suffix.is_empty() => {}
                result => result?,
            }
        }
    }
    Ok(connection)
}

fn has_room_to_vacuum(path: &Path) -> bool {
    let Ok(size) = std::fs::metadata(path).map(|found| found.len()) else {
        return false;
    };
    let Some(folder) = path.parent().and_then(|folder| folder.canonicalize().ok()) else {
        return false;
    };
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else {
        return false;
    };
    disks
        .iter()
        .filter(|disk| folder.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().components().count())
        .is_some_and(|disk| disk.available_space() >= size.saturating_mul(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_new_file_vacuums_in_steps_and_an_old_one_is_converted_at_start() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        let mode = |store: StateStore| async move {
            store
                .call(|db, _| {
                    Ok(db.pragma_query_value(None, "auto_vacuum", |row| row.get::<_, i64>(0))?)
                })
                .await
                .unwrap()
        };
        let fresh = mode(StateStore::open(&path).unwrap()).await;
        {
            let raw = Connection::open(&path).unwrap();
            raw.pragma_update(None, "auto_vacuum", "NONE").unwrap();
            raw.execute_batch("VACUUM").unwrap();
            let old: i64 = raw
                .pragma_query_value(None, "auto_vacuum", |row| row.get(0))
                .unwrap();
            assert_eq!(old, 0);
        }

        let converted = mode(StateStore::open(&path).unwrap()).await;

        assert_eq!(fresh, 2);
        assert_eq!(converted, 2);
    }

    const FIXTURE: Schema = Schema {
        module: "fixture",
        migrations: &[
            "CREATE TABLE first_v1(id INTEGER PRIMARY KEY)",
            "CREATE TABLE second_v1(id INTEGER PRIMARY KEY)",
        ],
    };
    const FIXTURE_AT_ITS_FIRST_VERSION: Schema = Schema {
        module: "fixture",
        migrations: &["CREATE TABLE first_v1(id INTEGER PRIMARY KEY)"],
    };
    const VERSIONED_BEFORE_THE_REGISTRY: [&str; 7] = [
        "agent",
        "environment",
        "integration",
        "tasks",
        "workflow",
        "rule_changes",
        "task_checks",
    ];
    const TABLES_MIGRATE_CREATES_FOR_VERSIONS: usize = 1;

    fn recorded_version(connection: &Connection, schema: &Schema) -> i64 {
        if schema.module == SESSIONS.module {
            return connection
                .pragma_query_value(None, "user_version", |row| row.get(0))
                .unwrap();
        }
        connection
            .query_row(
                &format!("SELECT version FROM {}_schema", schema.module),
                [],
                |row| row.get(0),
            )
            .unwrap()
    }

    fn row_counts(connection: &Connection) -> BTreeMap<String, i64> {
        let tables: Vec<String> = connection
            .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '%_schema'")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        tables
            .into_iter()
            .map(|table| {
                let count = connection
                    .query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), [], |row| {
                        row.get(0)
                    })
                    .unwrap();
                (table, count)
            })
            .collect()
    }

    fn tables_created(sql: &str) -> usize {
        sql.matches("CREATE TABLE").count() + sql.matches("CREATE VIRTUAL TABLE").count()
    }

    fn production_part(source: &str) -> &str {
        let test_module = source.match_indices("#[cfg(").find(|(at, _)| {
            let attribute = &source[*at..];
            attribute.find(']').is_some_and(|end| {
                attribute[..end].contains("test")
                    && attribute[end + 1..].trim_start().starts_with("mod ")
            })
        });
        test_module.map_or(source, |(at, _)| &source[..at])
    }

    fn read_engine_source(folder: &Path, text: &mut String) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                read_engine_source(&path, text);
            } else if matches!(
                path.extension().and_then(|extension| extension.to_str()),
                Some("rs" | "sql")
            ) {
                text.push_str(production_part(&std::fs::read_to_string(&path).unwrap()));
            }
        }
    }

    #[test]
    fn migrations_apply_in_order_once_and_a_newer_schema_is_refused() {
        let mut connection = Connection::open_in_memory().unwrap();
        let tx = connection.transaction().unwrap();
        migrate(&tx, &FIXTURE_AT_ITS_FIRST_VERSION).unwrap();
        tx.commit().unwrap();
        assert_eq!(recorded_version(&connection, &FIXTURE), 1);

        for _ in 0..2 {
            let tx = connection.transaction().unwrap();
            migrate(&tx, &FIXTURE).unwrap();
            tx.commit().unwrap();
        }
        assert_eq!(recorded_version(&connection, &FIXTURE), 2);
        connection
            .execute("INSERT INTO second_v1(id) VALUES(1)", [])
            .unwrap();

        let tx = connection.transaction().unwrap();
        let refused = migrate(&tx, &FIXTURE_AT_ITS_FIRST_VERSION).unwrap_err();
        assert!(
            matches!(
                refused,
                StateError::NewerSchema {
                    module: "fixture",
                    recorded: 2,
                    known: 1
                }
            ),
            "{refused}"
        );
    }

    #[test]
    fn a_state_a_newer_build_wrote_is_refused_for_every_module_and_left_as_it_was() {
        for schema in every_schema() {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("state.sqlite3");
            drop(StateStore::open(&path).unwrap());
            let known = schema.migrations.len();
            let newer = known as i64 + 1;
            let state = Connection::open(&path).unwrap();
            if schema.module == SESSIONS.module {
                state.pragma_update(None, "user_version", newer).unwrap();
            } else {
                state
                    .execute(
                        &format!("UPDATE {}_schema SET version=?1", schema.module),
                        [newer],
                    )
                    .unwrap();
            }

            let refused = StateStore::open(&path).err().map(|error| error.to_string());

            assert_eq!(
                refused,
                Some(format!(
                    "the state's {} tables are at version {newer}, and this build knows versions up to {known}; open the state with the build that wrote it or a newer one",
                    schema.module
                ))
            );
            assert_eq!(recorded_version(&state, schema), newer, "{}", schema.module);
        }
    }

    #[test]
    fn a_state_made_before_module_versions_is_adopted_at_version_one_with_every_row() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("state.sqlite3");
        let made_the_old_way = Connection::open(&path).unwrap();
        for migration in SESSIONS.migrations {
            made_the_old_way.execute_batch(migration).unwrap();
        }
        made_the_old_way
            .pragma_update(None, "application_id", APPLICATION_ID)
            .unwrap();
        made_the_old_way
            .pragma_update(None, "user_version", SESSIONS.migrations.len() as i64)
            .unwrap();
        for schema in SCHEMAS {
            made_the_old_way
                .execute_batch(schema.migrations[0])
                .unwrap();
        }
        for module in VERSIONED_BEFORE_THE_REGISTRY {
            made_the_old_way
                .execute_batch(&format!(
                    "CREATE TABLE {module}_schema(singleton INTEGER PRIMARY KEY CHECK(singleton=1),version INTEGER NOT NULL);
                     INSERT INTO {module}_schema VALUES(1,1);"
                ))
                .unwrap();
        }
        made_the_old_way
            .execute_batch(
                r#"CREATE TABLE harness_schema(version INTEGER NOT NULL);
                   INSERT INTO harness_schema VALUES(3);
                   INSERT INTO projects_v1 VALUES('alpha','Alpha','/work/alpha',1);
                   INSERT INTO harness_chats VALUES('chat','{}');
                   INSERT INTO harness_turns VALUES('chat','turn',0,'{"record":{"state":"completed","updated_at_ms":2}}');
                   INSERT INTO autonomous_tasks_v1 VALUES('task','{"record":{"project_id":"alpha","state":"ready","updated_at_ms":3}}');
                   INSERT INTO owner_questions VALUES('alpha','question','{}',4,NULL,NULL);"#,
            )
            .unwrap();
        let made = row_counts(&made_the_old_way);
        let kept = |counts: BTreeMap<String, i64>| -> BTreeMap<String, i64> {
            counts
                .into_iter()
                .filter(|(table, _)| made.contains_key(table))
                .collect()
        };
        drop(StateStore::open(&path).unwrap());
        let adopted = kept(row_counts(&made_the_old_way));
        drop(StateStore::open(&path).unwrap());
        let reopened = kept(row_counts(&made_the_old_way));

        for schema in every_schema() {
            assert_eq!(
                recorded_version(&made_the_old_way, schema),
                schema.migrations.len() as i64,
                "{}",
                schema.module
            );
        }
        assert_eq!(adopted, made);
        assert_eq!(reopened, made);
    }

    #[test]
    fn the_live_and_archive_table_inventories_match_ordered_migrations() {
        let tables = |database: &Connection| {
            database.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT GLOB 'sqlite_*' ORDER BY name")
                .unwrap().query_map([], |row|row.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
        };
        let root = tempfile::tempdir().unwrap();
        let live = initialize(&root.path().join("state.sqlite3")).unwrap();
        let expected = Connection::open_in_memory().unwrap();
        for schema in every_schema() {
            if schema.module != SESSIONS.module {
                expected
                    .execute_batch(&format!(
                        "CREATE TABLE {}_schema(singleton INTEGER PRIMARY KEY,version INTEGER)",
                        schema.module
                    ))
                    .unwrap();
            }
            for migration in schema.migrations {
                expected.execute_batch(migration).unwrap();
            }
            assert_eq!(
                recorded_version(&live, schema),
                schema.migrations.len() as i64
            );
        }
        assert_eq!(tables(&live), tables(&expected));
        let month = Connection::open_in_memory().unwrap();
        for migration in crate::archive::MONTH_SCHEMA.migrations {
            month.execute_batch(migration).unwrap();
        }
        assert_eq!(tables(&month), ["archived_parts_v1"]);
    }

    #[test]
    fn every_table_the_engine_creates_comes_from_a_registered_migration() {
        let in_migrations: usize = every_schema()
            .chain(std::iter::once(&crate::archive::MONTH_SCHEMA))
            .flat_map(|schema| schema.migrations)
            .map(|sql| tables_created(sql))
            .sum();
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut source = String::new();
        for entry in std::fs::read_dir(crates).unwrap() {
            let folder = entry.unwrap().path().join("src");
            if folder.is_dir() {
                read_engine_source(&folder, &mut source);
            }
        }

        assert_eq!(
            tables_created(&source),
            in_migrations + TABLES_MIGRATE_CREATES_FOR_VERSIONS,
            "a table is created outside a migration: give its module a Schema and list it in SCHEMAS in crates/goblins-core/src/state.rs"
        );
    }
}
