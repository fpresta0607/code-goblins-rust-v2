//! One serialized SQLite writer and durable session events.
//!
//! The bounded writer actor is adopted from the Goblins Rust prototype.
//! This separate database deliberately rejects the prototype's schema.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use thiserror::Error;
use tokio::sync::{mpsc, oneshot};

const APPLICATION_ID: i64 = 0x47424832;
const SCHEMA_VERSION: i64 = 2;
const ACKNOWLEDGEMENT_SCHEMA: &str = "
    CREATE TABLE session_operation_acknowledgements (
      session_id TEXT NOT NULL,
      operation_id TEXT NOT NULL,
      note TEXT NOT NULL CHECK(length(trim(note)) > 0 AND length(CAST(note AS BLOB)) <= 2048),
      acknowledged_at_ms INTEGER NOT NULL,
      PRIMARY KEY(session_id,operation_id),
      FOREIGN KEY(session_id,operation_id) REFERENCES session_operations(session_id,operation_id)
    );
    CREATE TRIGGER session_acknowledgements_no_update BEFORE UPDATE ON session_operation_acknowledgements BEGIN SELECT RAISE(ABORT,'acknowledgements are append-only'); END;
    CREATE TRIGGER session_acknowledgements_no_delete BEFORE DELETE ON session_operation_acknowledgements BEGIN SELECT RAISE(ABORT,'acknowledgements are append-only'); END;
";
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
    #[error("worker authentication denied")]
    WorkerAuthentication,
    #[error("refusing an unrelated database")]
    ForeignDatabase,
    #[error("unsupported database schema {0}")]
    UnsupportedSchema(i64),
}

pub trait Clock: Send + Sync + 'static {
    fn now_ms(&self) -> i64;
}
struct SystemClock;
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
    sender: mpsc::Sender<Job>,
    steps: Arc<AtomicU64>,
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
                    job(&mut connection, clock.as_ref());
                }
            })?;
        receive_ready.recv().map_err(|_| StateError::Closed)??;
        Ok(Self { sender, steps })
    }

    pub fn steps(&self) -> u64 {
        self.steps.load(Ordering::Relaxed)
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

fn initialize(path: &Path) -> Result<Connection> {
    if path.exists() && std::fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err(StateError::InvalidInput(
            "database must not be a symlink".into(),
        ));
    }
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
    if !matches!(version, 0 | 1 | SCHEMA_VERSION) {
        return Err(StateError::UnsupportedSchema(version));
    }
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
    connection.pragma_update(None, "journal_mode", "WAL")?;
    let mode: String = connection.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(StateError::InvalidInput(
            "state requires local SQLite WAL storage".into(),
        ));
    }
    connection.pragma_update(None, "foreign_keys", true)?;
    connection.pragma_update(None, "synchronous", "FULL")?;
    if version == 0 {
        let tx = connection.transaction()?;
        tx.execute_batch("CREATE TABLE sessions (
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
        CREATE TRIGGER session_events_no_delete BEFORE DELETE ON session_events BEGIN SELECT RAISE(ABORT,'events are append-only'); END;")?;
        tx.execute_batch(ACKNOWLEDGEMENT_SCHEMA)?;
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
    } else if version == 1 {
        let tx = connection.transaction()?;
        tx.execute_batch(ACKNOWLEDGEMENT_SCHEMA)?;
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
    }
    // The scheduler reads only sessions that hold a reservation or wait to be
    // admitted, so its pass does not grow with finished sessions.
    connection.execute_batch(
        "CREATE INDEX IF NOT EXISTS session_unsettled ON sessions(priority DESC,created_at_ms,id)
         WHERE json_extract(data,'$.record.reservation_held') OR json_extract(data,'$.record.launch_state')='queued';",
    )?;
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
