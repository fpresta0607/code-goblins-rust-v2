use crate::{
    away::{self, Act},
    projects::validate_id,
    state::{Result as StateResult, Schema, StateError, StateStore},
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub(crate) const SCHEMA: Schema = Schema {
    module: "scheduled_asks",
    migrations: &["CREATE TABLE IF NOT EXISTS scheduled_asks_v1(
            id TEXT PRIMARY KEY, project_id TEXT NOT NULL,
            spec TEXT NOT NULL CHECK(json_valid(spec)), revision INTEGER NOT NULL,
            is_paused INTEGER NOT NULL DEFAULT 0 CHECK(is_paused IN (0,1)),
            next_due_at_ms INTEGER, created_at_ms INTEGER NOT NULL,
            updated_at_ms INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS scheduled_asks_due_v1 ON scheduled_asks_v1(next_due_at_ms)
            WHERE is_paused=0 AND next_due_at_ms IS NOT NULL;
        CREATE TABLE IF NOT EXISTS scheduled_ask_runs_v1(
            seq INTEGER PRIMARY KEY AUTOINCREMENT, schedule_id TEXT NOT NULL,
            due_at_ms INTEGER NOT NULL,
            state TEXT NOT NULL CHECK(state IN
                ('waiting','in_progress','handed','failed','cancelled','uncertain','withdrawn')),
            missed TEXT NOT NULL CHECK(json_valid(missed)), missed_count INTEGER NOT NULL,
            wake_id TEXT, started_at_ms INTEGER NOT NULL, settled_at_ms INTEGER,
            UNIQUE(schedule_id,due_at_ms));
        CREATE INDEX IF NOT EXISTS scheduled_ask_runs_open_v1 ON scheduled_ask_runs_v1(schedule_id)
            WHERE state IN ('waiting','in_progress');
        CREATE INDEX IF NOT EXISTS scheduled_ask_runs_waiting_v1 ON scheduled_ask_runs_v1(seq)
            WHERE state='waiting';
        CREATE INDEX IF NOT EXISTS scheduled_ask_runs_carried_v1 ON scheduled_ask_runs_v1(wake_id)
            WHERE state='in_progress';"],
};

const MAX_TITLE_BYTES: usize = 120;
const MAX_ASK_BYTES: usize = 8 * 1024;
const MIN_INTERVAL_SECONDS: i64 = 60;
const MAX_INTERVAL_SECONDS: i64 = 31_536_000;
const LAST_DUE_AT_MS: i64 = 253_402_300_799_000;
const MAX_SCHEDULES: i64 = 1024;
const MAX_MISSED_LISTED: i64 = 32;
const MAX_STARTED_PER_PASS: i64 = 64;
const KEPT_RUNS: i64 = 16;
pub(crate) const MAX_ASKS_PER_WAKE: i64 = 8;

const OPEN_RUN: &str =
    "EXISTS(SELECT 1 FROM scheduled_ask_runs_v1 r INDEXED BY scheduled_ask_runs_open_v1
    WHERE r.schedule_id=s.id AND r.state IN ('waiting','in_progress'))";
const ARCHIVED: &str =
    "EXISTS(SELECT 1 FROM project_archives_v1 a WHERE a.project_id=s.project_id)";

#[derive(Debug, Error)]
pub enum ScheduleError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error(transparent)]
    State(#[from] StateError),
}

impl From<rusqlite::Error> for ScheduleError {
    fn from(error: rusqlite::Error) -> Self {
        Self::State(StateError::Database(error))
    }
}

impl From<serde_json::Error> for ScheduleError {
    fn from(error: serde_json::Error) -> Self {
        Self::State(StateError::Json(error))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Timing {
    Once {
        at_ms: i64,
    },
    Every {
        first_at_ms: i64,
        interval_seconds: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleSpec {
    pub project_id: String,
    pub title: String,
    pub ask: String,
    pub timing: Timing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Waiting,
    InProgress,
    Handed,
    Failed,
    Cancelled,
    Uncertain,
    Withdrawn,
}

impl RunState {
    fn stored(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::InProgress => "in_progress",
            Self::Handed => "handed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Uncertain => "uncertain",
            Self::Withdrawn => "withdrawn",
        }
    }

    fn read(stored: &str) -> StateResult<Self> {
        [
            Self::Waiting,
            Self::InProgress,
            Self::Handed,
            Self::Failed,
            Self::Cancelled,
            Self::Uncertain,
            Self::Withdrawn,
        ]
        .into_iter()
        .find(|state| state.stored() == stored)
        .ok_or_else(|| StateError::InvalidInput("unknown scheduled ask run state".into()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Run {
    pub due_at_ms: i64,
    pub state: RunState,
    pub missed_due_at_ms: Vec<i64>,
    pub missed_count: i64,
    pub started_at_ms: i64,
    pub settled_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Schedule {
    pub id: String,
    #[serde(flatten)]
    pub spec: ScheduleSpec,
    pub revision: i64,
    pub is_paused: bool,
    pub next_due_at_ms: Option<i64>,
    pub last_run: Option<Run>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Deleted {
    pub id: String,
    pub is_run_in_progress: bool,
}

pub(crate) struct DueAsk {
    seq: i64,
    pub(crate) schedule_id: String,
    pub(crate) project_id: String,
    pub(crate) title: String,
    pub(crate) ask: String,
    pub(crate) due_at_ms: i64,
    pub(crate) missed_due_at_ms: Vec<i64>,
    pub(crate) missed_count: i64,
}

pub struct ScheduledAsks {
    store: StateStore,
    controller_started_at_ms: i64,
}

impl ScheduledAsks {
    pub async fn open(store: StateStore) -> StateResult<Self> {
        let controller_started_at_ms = store.call(|_, clock| Ok(clock.now_ms())).await?;
        Ok(Self {
            store,
            controller_started_at_ms,
        })
    }

    async fn run<T, F>(&self, operation: F) -> Result<T, ScheduleError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection, i64) -> Result<T, ScheduleError> + Send + 'static,
    {
        self.store
            .call(move |db, clock| Ok(operation(db, clock.now_ms())))
            .await?
    }

    pub async fn list(&self) -> Result<Vec<Schedule>, ScheduleError> {
        self.run(|db, _| {
            let carried = crate::ceo_wake::carried_uncertain(db)?;
            let listed = db
                .prepare(&format!("{SELECT_SCHEDULE} ORDER BY s.created_at_ms,s.id"))?
                .query_map([], stored_schedule)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            listed
                .into_iter()
                .map(|stored| stored.shown(carried.as_deref()))
                .collect()
        })
        .await
    }

    pub async fn create(&self, id: String, spec: ScheduleSpec) -> Result<Schedule, ScheduleError> {
        self.run(move |db, now| {
            validate_id(&id).map_err(|_| {
                ScheduleError::Invalid(
                    "a schedule id is 1 to 128 letters, digits, dots, dashes or underscores".into(),
                )
            })?;
            let tx = db.transaction()?;
            if let Some(saved) = read(&tx, &id)? {
                if saved.spec != spec {
                    return Err(ScheduleError::Conflict(format!(
                        "schedule {id} already exists with a different ask"
                    )));
                }
                return saved.shown(crate::ceo_wake::carried_uncertain(&tx)?.as_deref());
            }
            let next_due_at_ms = validate(&tx, &spec, now)?;
            let saved: i64 =
                tx.query_row("SELECT COUNT(*) FROM scheduled_asks_v1", [], |row| {
                    row.get(0)
                })?;
            if saved >= MAX_SCHEDULES {
                return Err(ScheduleError::Conflict(format!(
                    "{MAX_SCHEDULES} schedules are saved, which is the most Goblins keeps; delete one first"
                )));
            }
            tx.execute(
                "INSERT INTO scheduled_asks_v1(id,project_id,spec,revision,next_due_at_ms,created_at_ms,updated_at_ms)
                 VALUES(?1,?2,?3,1,?4,?5,?5)",
                params![
                    id,
                    spec.project_id,
                    serde_json::to_string(&spec)?,
                    next_due_at_ms,
                    now
                ],
            )?;
            record(&tx, &id, &spec.title, "created", now)?;
            let created = shown(&tx, &id)?;
            tx.commit()?;
            Ok(created)
        })
        .await
    }

    pub async fn edit(
        &self,
        id: &str,
        expected_revision: i64,
        spec: ScheduleSpec,
    ) -> Result<Schedule, ScheduleError> {
        let id = id.to_owned();
        self.run(move |db, now| {
            let tx = db.transaction()?;
            let saved = existing(&tx, &id)?;
            if saved.revision != expected_revision {
                return Err(ScheduleError::Conflict(format!(
                    "schedule {id} changed since it was read; read it again before editing"
                )));
            }
            let next_due_at_ms = if spec.timing == saved.spec.timing {
                validate_words(&tx, &spec)?;
                saved.next_due_at_ms
            } else {
                Some(validate(&tx, &spec, now)?)
            };
            tx.execute(
                "UPDATE scheduled_asks_v1 SET project_id=?2,spec=?3,revision=revision+1,next_due_at_ms=?4,updated_at_ms=?5
                 WHERE id=?1",
                params![
                    id,
                    spec.project_id,
                    serde_json::to_string(&spec)?,
                    next_due_at_ms,
                    now
                ],
            )?;
            record(&tx, &id, &spec.title, "edited", now)?;
            let edited = shown(&tx, &id)?;
            tx.commit()?;
            Ok(edited)
        })
        .await
    }

    pub async fn pause(&self, id: &str) -> Result<Schedule, ScheduleError> {
        let id = id.to_owned();
        self.run(move |db, now| {
            let tx = db.transaction()?;
            let saved = existing(&tx, &id)?;
            if !saved.is_paused {
                tx.execute(
                    "UPDATE scheduled_asks_v1 SET is_paused=1,revision=revision+1,updated_at_ms=?2 WHERE id=?1",
                    params![id, now],
                )?;
                tx.execute(
                    "UPDATE scheduled_ask_runs_v1 SET state='withdrawn',settled_at_ms=?2
                     WHERE schedule_id=?1 AND state='waiting'",
                    params![id, now],
                )?;
                record(&tx, &id, &saved.spec.title, "paused", now)?;
            }
            let paused = shown(&tx, &id)?;
            tx.commit()?;
            Ok(paused)
        })
        .await
    }

    pub async fn resume(&self, id: &str) -> Result<Schedule, ScheduleError> {
        let id = id.to_owned();
        self.run(move |db, now| {
            let tx = db.transaction()?;
            let saved = existing(&tx, &id)?;
            if saved.is_paused {
                let next_due_at_ms = match (&saved.spec.timing, saved.next_due_at_ms) {
                    (Timing::Once { .. }, Some(at_ms)) if at_ms <= now => {
                        return Err(ScheduleError::Conflict(format!(
                            "schedule {id} was set for a time that has passed; give it a new time before resuming"
                        )));
                    }
                    (Timing::Once { .. }, next) => next,
                    (Timing::Every { .. }, Some(due)) if due > now => Some(due),
                    (Timing::Every { .. }, _) => next_after(&saved.spec.timing, now),
                };
                tx.execute(
                    "UPDATE scheduled_asks_v1 SET is_paused=0,revision=revision+1,next_due_at_ms=?2,updated_at_ms=?3
                     WHERE id=?1",
                    params![id, next_due_at_ms, now],
                )?;
                record(&tx, &id, &saved.spec.title, "resumed", now)?;
            }
            let resumed = shown(&tx, &id)?;
            tx.commit()?;
            Ok(resumed)
        })
        .await
    }

    pub async fn delete(&self, id: &str) -> Result<Deleted, ScheduleError> {
        let id = id.to_owned();
        self.run(move |db, now| {
            let tx = db.transaction()?;
            let saved = existing(&tx, &id)?;
            let is_run_in_progress = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM scheduled_ask_runs_v1 WHERE schedule_id=?1 AND state='in_progress')",
                [&id],
                |row| row.get(0),
            )?;
            tx.execute(
                "DELETE FROM scheduled_ask_runs_v1 WHERE schedule_id=?1",
                [&id],
            )?;
            tx.execute("DELETE FROM scheduled_asks_v1 WHERE id=?1", [&id])?;
            record(&tx, &id, &saved.spec.title, "deleted", now)?;
            tx.commit()?;
            Ok(Deleted {
                id,
                is_run_in_progress,
            })
        })
        .await
    }

    pub async fn tick(&self) -> StateResult<()> {
        let controller_started_at_ms = self.controller_started_at_ms;
        self.store
            .call(move |db, clock| start_due(db, clock.now_ms(), controller_started_at_ms))
            .await
    }
}

const SELECT_SCHEDULE: &str =
    "SELECT s.id,s.spec,s.revision,s.is_paused,s.next_due_at_ms,s.created_at_ms,s.updated_at_ms,
        r.due_at_ms,r.state,r.missed,r.missed_count,r.wake_id,r.started_at_ms,r.settled_at_ms
    FROM scheduled_asks_v1 s
    LEFT JOIN scheduled_ask_runs_v1 r
      ON r.seq=(SELECT MAX(seq) FROM scheduled_ask_runs_v1 WHERE schedule_id=s.id)";

struct StoredRun {
    due_at_ms: i64,
    state: String,
    missed: String,
    missed_count: i64,
    wake_id: Option<String>,
    started_at_ms: i64,
    settled_at_ms: Option<i64>,
}

struct StoredSchedule {
    id: String,
    spec: String,
    revision: i64,
    is_paused: bool,
    next_due_at_ms: Option<i64>,
    created_at_ms: i64,
    updated_at_ms: i64,
    last_run: Option<StoredRun>,
}

struct Saved {
    spec: ScheduleSpec,
    revision: i64,
    is_paused: bool,
    next_due_at_ms: Option<i64>,
    stored: StoredSchedule,
}

impl Saved {
    fn shown(self, carried_uncertain: Option<&str>) -> Result<Schedule, ScheduleError> {
        self.stored.shown(carried_uncertain)
    }
}

fn stored_schedule(row: &Row<'_>) -> rusqlite::Result<StoredSchedule> {
    let last_run = match row.get::<_, Option<i64>>(7)? {
        Some(due_at_ms) => Some(StoredRun {
            due_at_ms,
            state: row.get(8)?,
            missed: row.get(9)?,
            missed_count: row.get(10)?,
            wake_id: row.get(11)?,
            started_at_ms: row.get(12)?,
            settled_at_ms: row.get(13)?,
        }),
        None => None,
    };
    Ok(StoredSchedule {
        id: row.get(0)?,
        spec: row.get(1)?,
        revision: row.get(2)?,
        is_paused: row.get(3)?,
        next_due_at_ms: row.get(4)?,
        created_at_ms: row.get(5)?,
        updated_at_ms: row.get(6)?,
        last_run,
    })
}

impl StoredSchedule {
    fn shown(self, carried_uncertain: Option<&str>) -> Result<Schedule, ScheduleError> {
        let last_run = self
            .last_run
            .map(|run| -> Result<Run, ScheduleError> {
                let stored = RunState::read(&run.state)?;
                let is_carried_uncertain = stored == RunState::InProgress
                    && run.wake_id.is_some()
                    && run.wake_id.as_deref() == carried_uncertain;
                Ok(Run {
                    due_at_ms: run.due_at_ms,
                    state: if is_carried_uncertain {
                        RunState::Uncertain
                    } else {
                        stored
                    },
                    missed_due_at_ms: serde_json::from_str(&run.missed)?,
                    missed_count: run.missed_count,
                    started_at_ms: run.started_at_ms,
                    settled_at_ms: run.settled_at_ms,
                })
            })
            .transpose()?;
        Ok(Schedule {
            id: self.id,
            spec: serde_json::from_str(&self.spec)?,
            revision: self.revision,
            is_paused: self.is_paused,
            next_due_at_ms: self.next_due_at_ms,
            last_run,
            created_at_ms: self.created_at_ms,
            updated_at_ms: self.updated_at_ms,
        })
    }
}

fn read(db: &Connection, id: &str) -> Result<Option<Saved>, ScheduleError> {
    let Some(stored) = db
        .query_row(
            &format!("{SELECT_SCHEDULE} WHERE s.id=?1"),
            [id],
            stored_schedule,
        )
        .optional()?
    else {
        return Ok(None);
    };
    Ok(Some(Saved {
        spec: serde_json::from_str(&stored.spec)?,
        revision: stored.revision,
        is_paused: stored.is_paused,
        next_due_at_ms: stored.next_due_at_ms,
        stored,
    }))
}

fn existing(db: &Connection, id: &str) -> Result<Saved, ScheduleError> {
    read(db, id)?.ok_or_else(|| ScheduleError::NotFound(format!("no schedule {id} is saved")))
}

fn shown(db: &Connection, id: &str) -> Result<Schedule, ScheduleError> {
    existing(db, id)?.shown(crate::ceo_wake::carried_uncertain(db)?.as_deref())
}

fn record(db: &Connection, id: &str, title: &str, change: &str, now: i64) -> StateResult<()> {
    away::record_act(
        db,
        &Act::ChangedSchedule {
            schedule_id: id.to_owned(),
            title: title.to_owned(),
            change: change.to_owned(),
        },
        now,
    )
}

fn validate_words(db: &Connection, spec: &ScheduleSpec) -> Result<(), ScheduleError> {
    let title = spec.title.trim();
    if title.is_empty()
        || spec.title.len() > MAX_TITLE_BYTES
        || spec.title.chars().any(char::is_control)
    {
        return Err(ScheduleError::Invalid(format!(
            "a schedule title is one line of 1 to {MAX_TITLE_BYTES} bytes"
        )));
    }
    if spec.ask.trim().is_empty() || spec.ask.len() > MAX_ASK_BYTES || spec.ask.contains('\0') {
        return Err(ScheduleError::Invalid(format!(
            "a scheduled ask is 1 to {MAX_ASK_BYTES} bytes of text without NUL"
        )));
    }
    let is_registered: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM projects_v1 WHERE id=?1
            AND id NOT IN (SELECT project_id FROM project_archives_v1))",
        [&spec.project_id],
        |row| row.get(0),
    )?;
    if !is_registered {
        return Err(ScheduleError::Invalid(format!(
            "project {:?} is not a registered project",
            spec.project_id
        )));
    }
    Ok(())
}

fn validate(db: &Connection, spec: &ScheduleSpec, now: i64) -> Result<i64, ScheduleError> {
    validate_words(db, spec)?;
    let first = match spec.timing {
        Timing::Once { at_ms } => at_ms,
        Timing::Every {
            first_at_ms,
            interval_seconds,
        } => {
            if !(MIN_INTERVAL_SECONDS..=MAX_INTERVAL_SECONDS).contains(&interval_seconds) {
                return Err(ScheduleError::Invalid(format!(
                    "a recurrence repeats every {MIN_INTERVAL_SECONDS} to {MAX_INTERVAL_SECONDS} seconds"
                )));
            }
            first_at_ms
        }
    };
    if first <= now || first > LAST_DUE_AT_MS {
        return Err(ScheduleError::Invalid(
            "a schedule's first time is in the future and no later than the year 9999".into(),
        ));
    }
    Ok(first)
}

fn next_after(timing: &Timing, now: i64) -> Option<i64> {
    match *timing {
        Timing::Once { .. } => None,
        Timing::Every {
            first_at_ms,
            interval_seconds,
        } => {
            let interval_ms = interval_seconds * 1000;
            let next = if now < first_at_ms {
                first_at_ms
            } else {
                first_at_ms + ((now - first_at_ms) / interval_ms + 1) * interval_ms
            };
            (next <= LAST_DUE_AT_MS).then_some(next)
        }
    }
}

struct Span {
    due_at_ms: i64,
    missed: Vec<i64>,
    missed_count: i64,
}

fn span(timing: &Timing, from_due_at_ms: i64, now: i64, controller_started_at_ms: i64) -> Span {
    let interval_ms = match *timing {
        Timing::Once { .. } => None,
        Timing::Every {
            interval_seconds, ..
        } => Some(interval_seconds * 1000),
    };
    let passed = interval_ms.map_or(0, |interval_ms| (now - from_due_at_ms) / interval_ms);
    let due_at_ms = from_due_at_ms + passed * interval_ms.unwrap_or(0);
    let is_latest_missed = due_at_ms < controller_started_at_ms;
    let missed_count = passed + i64::from(is_latest_missed);
    let listed = missed_count.min(MAX_MISSED_LISTED);
    let newest_missed = if is_latest_missed { passed } else { passed - 1 };
    let missed = (0..listed)
        .rev()
        .map(|back| from_due_at_ms + (newest_missed - back) * interval_ms.unwrap_or(0))
        .collect();
    Span {
        due_at_ms,
        missed,
        missed_count,
    }
}

fn start_due(db: &mut Connection, now: i64, controller_started_at_ms: i64) -> StateResult<()> {
    let due = db
        .prepare(&format!(
            "SELECT s.id,s.spec,s.next_due_at_ms FROM scheduled_asks_v1 s INDEXED BY scheduled_asks_due_v1
             WHERE s.is_paused=0 AND s.next_due_at_ms IS NOT NULL AND s.next_due_at_ms<=?1
               AND NOT {OPEN_RUN} AND NOT {ARCHIVED}
             ORDER BY s.next_due_at_ms LIMIT ?2"
        ))?
        .query_map(params![now, MAX_STARTED_PER_PASS], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if due.is_empty() {
        return Ok(());
    }
    let tx = db.transaction()?;
    for (id, spec, from_due_at_ms) in due {
        let spec: ScheduleSpec = serde_json::from_str(&spec)?;
        let span = span(&spec.timing, from_due_at_ms, now, controller_started_at_ms);
        tx.execute(
            "INSERT INTO scheduled_ask_runs_v1(schedule_id,due_at_ms,state,missed,missed_count,started_at_ms)
             VALUES(?1,?2,'waiting',?3,?4,?5) ON CONFLICT(schedule_id,due_at_ms) DO NOTHING",
            params![
                id,
                span.due_at_ms,
                serde_json::to_string(&span.missed)?,
                span.missed_count,
                now
            ],
        )?;
        tx.execute(
            "UPDATE scheduled_asks_v1 SET next_due_at_ms=?2 WHERE id=?1",
            params![id, next_after(&spec.timing, now)],
        )?;
        tx.execute(
            "DELETE FROM scheduled_ask_runs_v1 WHERE schedule_id=?1 AND seq<=
                (SELECT seq FROM scheduled_ask_runs_v1 WHERE schedule_id=?1
                 ORDER BY seq DESC LIMIT 1 OFFSET ?2)",
            params![id, KEPT_RUNS],
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn waiting(db: &Connection) -> StateResult<Vec<DueAsk>> {
    db.prepare(&format!(
        "SELECT r.seq,s.id,s.project_id,s.spec,r.due_at_ms,r.missed,r.missed_count
         FROM scheduled_ask_runs_v1 r INDEXED BY scheduled_ask_runs_waiting_v1
         JOIN scheduled_asks_v1 s ON s.id=r.schedule_id
         WHERE r.state='waiting' AND NOT {ARCHIVED}
         ORDER BY r.seq LIMIT ?1"
    ))?
    .query_map([MAX_ASKS_PER_WAKE], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, i64>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, i64>(6)?,
        ))
    })?
    .map(|row| {
        let (seq, schedule_id, project_id, spec, due_at_ms, missed, missed_count) = row?;
        let spec: ScheduleSpec = serde_json::from_str(&spec)?;
        Ok(DueAsk {
            seq,
            schedule_id,
            project_id,
            title: spec.title,
            ask: spec.ask,
            due_at_ms,
            missed_due_at_ms: serde_json::from_str(&missed)?,
            missed_count,
        })
    })
    .collect()
}

pub(crate) fn carry(tx: &Transaction<'_>, asks: &[DueAsk], wake_id: &str) -> StateResult<()> {
    for ask in asks {
        tx.execute(
            "UPDATE scheduled_ask_runs_v1 SET state='in_progress',wake_id=?2 WHERE seq=?1 AND state='waiting'",
            params![ask.seq, wake_id],
        )?;
    }
    Ok(())
}

pub(crate) fn settle(
    tx: &Transaction<'_>,
    wake_id: &str,
    outcome: RunState,
    now: i64,
) -> StateResult<()> {
    tx.execute(
        "UPDATE scheduled_ask_runs_v1 INDEXED BY scheduled_ask_runs_carried_v1
         SET state=?2,settled_at_ms=?3 WHERE wake_id=?1 AND state='in_progress'",
        params![wake_id, outcome.stored(), now],
    )?;
    Ok(())
}

pub(crate) fn utc(at_ms: i64) -> String {
    let seconds = at_ms.div_euclid(1000);
    let (days, second_of_day) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        second_of_day / 3600,
        second_of_day % 3600 / 60,
        second_of_day % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_written_as_a_utc_calendar_date_and_clock() {
        for (at_ms, written) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_400_000, "2000-02-29T00:00:00Z"),
            (1_800_000_000_000, "2027-01-15T08:00:00Z"),
            (1_803_859_199_999, "2027-02-28T23:59:59Z"),
            (4_102_444_800_000, "2100-01-01T00:00:00Z"),
            (LAST_DUE_AT_MS, "9999-12-31T23:59:59Z"),
        ] {
            assert_eq!(utc(at_ms), written);
        }
    }

    #[test]
    fn a_span_runs_for_its_newest_due_time_and_lists_the_ones_before_it_as_missed() {
        let hourly = Timing::Every {
            first_at_ms: 0,
            interval_seconds: 3600,
        };
        let hour_ms = 3_600_000;

        let on_time = span(&hourly, hour_ms, hour_ms + 5, 0);
        let behind = span(&hourly, hour_ms, 3 * hour_ms + 5, 0);
        let after_restart = span(&hourly, hour_ms, 3 * hour_ms + 5, 3 * hour_ms + 1);

        assert_eq!(
            (on_time.due_at_ms, on_time.missed, on_time.missed_count),
            (hour_ms, vec![], 0)
        );
        assert_eq!(
            (behind.due_at_ms, behind.missed, behind.missed_count),
            (3 * hour_ms, vec![hour_ms, 2 * hour_ms], 2)
        );
        assert_eq!(
            (
                after_restart.due_at_ms,
                after_restart.missed,
                after_restart.missed_count
            ),
            (3 * hour_ms, vec![hour_ms, 2 * hour_ms, 3 * hour_ms], 3)
        );
    }

    #[test]
    fn the_next_due_time_is_the_first_one_after_now_on_the_schedule_s_own_grid() {
        let hourly = Timing::Every {
            first_at_ms: 1000,
            interval_seconds: 3600,
        };

        assert_eq!(next_after(&hourly, 0), Some(1000));
        assert_eq!(next_after(&hourly, 1000), Some(3_601_000));
        assert_eq!(next_after(&hourly, 3_600_999), Some(3_601_000));
        assert_eq!(next_after(&Timing::Once { at_ms: 1000 }, 0), None);
    }
}
