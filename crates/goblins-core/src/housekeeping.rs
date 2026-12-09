use crate::{
    controller::private_dir,
    redis_cache::Redis,
    retention::{self, DAY_MS, Facts, Policy, RetentionError},
    state::{Schema, StateError, StateStore},
    storage::{self, Judgement, Known, Unit, UnitKind, Verdict, leftover_unit, verdict},
    tasks::{CleanupState, TaskService},
};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    io::ErrorKind,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

pub(crate) const SCHEMA: Schema = Schema {
    module: "housekeeping",
    migrations: &["CREATE TABLE housekeeping_v1(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            state TEXT NOT NULL CHECK(state IN ('idle','leftovers','agent_versions','worktrees','redis','prune')),
            unit TEXT,
            cursor TEXT,
            next_due_ms INTEGER NOT NULL);
        INSERT INTO housekeeping_v1(singleton,state,unit,cursor,next_due_ms) VALUES(1,'idle',NULL,NULL,0);
        CREATE TABLE housekeeping_log_v1(
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            pass_ms INTEGER NOT NULL,
            unit TEXT NOT NULL,
            kind TEXT NOT NULL,
            why TEXT NOT NULL,
            bytes INTEGER CHECK(bytes IS NULL OR bytes>=0),
            outcome TEXT NOT NULL CHECK(outcome IN ('removing','removed','held')),
            at_ms INTEGER NOT NULL,
            UNIQUE(pass_ms,unit));
        CREATE TABLE storage_clears_v1(
            operation_id TEXT PRIMARY KEY,
            requested_at_ms INTEGER NOT NULL);"],
};

pub const ENTRIES_PER_ACTION: usize = 2_000;
pub const BYTES_PER_ACTION: u64 = 8 * 1024 * 1024;
pub const ROWS_PER_ACTION: usize = 64;
pub const PASS_EVERY_MS: i64 = storage::WALK_EVERY_MS;
const LOG_DAYS: i64 = 30;
const CLEAR_ACTIONS: usize = 64;
const TRASH: &str = ".trash";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Leftovers,
    AgentVersions,
    Worktrees,
    Redis,
    Prune,
}

impl Phase {
    const ALL: [Phase; 6] = [
        Phase::Idle,
        Phase::Leftovers,
        Phase::AgentVersions,
        Phase::Worktrees,
        Phase::Redis,
        Phase::Prune,
    ];

    fn name(self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Leftovers => "leftovers",
            Phase::AgentVersions => "agent_versions",
            Phase::Worktrees => "worktrees",
            Phase::Redis => "redis",
            Phase::Prune => "prune",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|phase| phase.name() == name)
    }

    fn after(self) -> Self {
        match self {
            Phase::Idle => Phase::Leftovers,
            Phase::Leftovers => Phase::AgentVersions,
            Phase::AgentVersions => Phase::Worktrees,
            Phase::Worktrees => Phase::Redis,
            Phase::Redis => Phase::Prune,
            Phase::Prune => Phase::Idle,
        }
    }

    fn kind(self) -> Option<UnitKind> {
        match self {
            Phase::Leftovers => Some(UnitKind::Leftovers),
            Phase::AgentVersions => Some(UnitKind::AgentVersions),
            Phase::Worktrees => Some(UnitKind::Worktrees),
            Phase::Idle | Phase::Redis | Phase::Prune => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub phase: Phase,
    pub unit: Option<String>,
    pub cursor: Option<String>,
    pub next_due_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub path: String,
    pub kind: UnitKind,
    pub bytes: Option<u64>,
    pub judgement: Judgement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Live,
    Trashed,
    Gone,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Observed {
    pub candidate: Option<Candidate>,
    pub progress: Option<Progress>,
    pub is_redis_configured: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Wait,
    Begin,
    Record {
        path: String,
        kind: UnitKind,
        bytes: Option<u64>,
    },
    Hold {
        path: String,
        kind: UnitKind,
        why: String,
    },
    Skip {
        path: String,
    },
    Trash {
        path: String,
        kind: UnitKind,
    },
    Clean {
        path: String,
    },
    Purge {
        path: String,
    },
    Finish {
        path: String,
    },
    NextPhase,
    Redis,
    Prune,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    More,
    Refused(String),
    Cursor(String),
}

pub fn next(state: &State, observed: &Observed, policy: &Policy, now_ms: i64) -> Action {
    let phase = state.phase;
    match (phase, phase.kind()) {
        (Phase::Idle, _) if now_ms >= state.next_due_ms => Action::Begin,
        (Phase::Redis, _) if observed.is_redis_configured => Action::Redis,
        (Phase::Redis, _) => Action::NextPhase,
        (Phase::Prune, _) => Action::Prune,
        (_, None) => Action::Wait,
        (_, Some(kind)) => match (&state.unit, observed.progress) {
            (Some(path), Some(Progress::Live)) if kind == UnitKind::Worktrees => {
                Action::Clean { path: path.clone() }
            }
            (Some(path), Some(Progress::Live)) => Action::Trash {
                path: path.clone(),
                kind,
            },
            (Some(path), Some(Progress::Trashed)) => Action::Purge { path: path.clone() },
            (Some(path), _) => Action::Finish { path: path.clone() },
            (None, _) => match &observed.candidate {
                None => Action::NextPhase,
                Some(candidate) => {
                    let path = candidate.path.clone();
                    match verdict(candidate.kind, &candidate.judgement, policy, now_ms) {
                        Verdict::Remove => Action::Record {
                            path,
                            kind: candidate.kind,
                            bytes: candidate.bytes,
                        },
                        Verdict::Hold(why) => Action::Hold {
                            path,
                            kind: candidate.kind,
                            why: why.to_owned(),
                        },
                        Verdict::Keep => Action::Skip { path },
                    }
                }
            },
        },
    }
}

pub fn apply(state: &State, action: &Action, outcome: &Outcome, now_ms: i64) -> State {
    let mut after = state.clone();
    match (action, outcome) {
        (Action::Wait, _)
        | (Action::Purge { .. }, Outcome::Done | Outcome::More | Outcome::Cursor(_))
        | (Action::Trash { .. } | Action::Clean { .. }, Outcome::Done | Outcome::More)
        | (Action::Prune, Outcome::More) => {}
        (Action::Record { path, .. }, _) => after.unit = Some(path.clone()),
        (
            Action::Hold { path, .. }
            | Action::Skip { path }
            | Action::Finish { path }
            | Action::Trash { path, .. }
            | Action::Clean { path }
            | Action::Purge { path },
            _,
        ) => {
            after.unit = None;
            after.cursor = Some(path.clone());
        }
        (Action::Begin | Action::NextPhase, _) => {
            after.phase = state.phase.after();
            after.unit = None;
            after.cursor = None;
        }
        (Action::Redis, Outcome::Cursor(cursor)) => after.cursor = Some(cursor.clone()),
        (Action::Redis, _) => {
            after.phase = Phase::Prune;
            after.cursor = None;
        }
        (Action::Prune, _) => {
            after.phase = Phase::Idle;
            after.unit = None;
            after.cursor = None;
            after.next_due_ms = now_ms + PASS_EVERY_MS;
        }
    }
    after
}

fn why_removed(kind: UnitKind) -> &'static str {
    match kind {
        UnitKind::Leftovers => "a stopped write, install or delivery left it behind",
        UnitKind::AgentVersions => "the agent no longer runs, ran or tries this version",
        UnitKind::Worktrees => "its quest's work landed and the worktree was clean",
    }
}

fn relative_inside(root: &Path, relative: &str) -> Option<PathBuf> {
    let path = Path::new(relative);
    (!relative.is_empty()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_))))
    .then(|| root.join(path))
}

#[derive(Debug, PartialEq, Eq)]
enum Placed {
    Inside(PathBuf),
    Gone,
    Refused(&'static str),
}

fn live_path(root: &Path, path: &str, kind: UnitKind) -> std::io::Result<Placed> {
    let shape_matches = match kind {
        UnitKind::Leftovers => leftover_unit(path).as_deref() == Some(path),
        UnitKind::AgentVersions => matches!(
            path.split('/').collect::<Vec<_>>().as_slice(),
            ["agents", agent, version] if !agent.starts_with('.') && !version.starts_with('.')
        ),
        UnitKind::Worktrees => false,
    };
    let Some(live) = relative_inside(root, path).filter(|_| shape_matches) else {
        return Ok(Placed::Refused(
            "its recorded path is not one housekeeping may remove",
        ));
    };
    let metadata = match std::fs::symlink_metadata(&live) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Placed::Gone),
        Err(error) => return Err(error),
    };
    if metadata.file_type().is_symlink() {
        return Ok(Placed::Refused(
            "it is a link, and housekeeping never follows links",
        ));
    }
    let parent = live.parent().map(Path::canonicalize).transpose()?;
    if parent.as_deref() != live.parent() {
        return Ok(Placed::Refused(
            "a folder on its path is a link or lies outside the state directory",
        ));
    }
    Ok(Placed::Inside(live))
}

fn trash_of(root: &Path, unit: &str) -> PathBuf {
    root.join(TRASH)
        .join(&hex::encode(Sha256::digest(unit.as_bytes()))[..32])
}

fn exists(path: &Path) -> std::io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn newest_modified_ms(path: &Path) -> std::io::Result<i64> {
    let metadata = std::fs::symlink_metadata(path)?;
    let modified = metadata
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(std::io::Error::other)?;
    Ok(i64::try_from(modified.as_millis()).unwrap_or(i64::MAX))
}

pub fn purge(target: &Path) -> std::io::Result<Outcome> {
    let (mut entries, mut bytes) = (0usize, 0u64);
    loop {
        if entries >= ENTRIES_PER_ACTION || bytes >= BYTES_PER_ACTION {
            return Ok(Outcome::More);
        }
        let metadata = match std::fs::symlink_metadata(target) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Outcome::Done),
            Err(error) => return Err(error),
        };
        if !metadata.is_dir() {
            std::fs::remove_file(target)?;
            return Ok(Outcome::Done);
        }
        let mut dir = target.to_path_buf();
        'descend: loop {
            for entry in std::fs::read_dir(&dir)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    dir = entry.path();
                    continue 'descend;
                }
                let length = if kind.is_file() {
                    entry.metadata()?.len()
                } else {
                    0
                };
                std::fs::remove_file(entry.path())?;
                entries += 1;
                bytes = bytes.saturating_add(length);
                if entries >= ENTRIES_PER_ACTION || bytes >= BYTES_PER_ACTION {
                    return Ok(Outcome::More);
                }
            }
            std::fs::remove_dir(&dir)?;
            entries += 1;
            break;
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum HousekeepingError {
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Retention(#[from] RetentionError),
    #[error(transparent)]
    State(#[from] StateError),
    #[error("housekeeping could not reach the state directory: {0}")]
    Io(#[from] std::io::Error),
    #[error("housekeeping stopped: {0}")]
    Stopped(#[from] tokio::task::JoinError),
}

struct Worktree {
    task_id: String,
    path: String,
    judgement: Judgement,
    is_removed: bool,
}

fn worktrees(
    db: &Connection,
    root: &Path,
    state_dir: &Path,
) -> crate::state::Result<Vec<Worktree>> {
    let mut statement = db.prepare(
        "SELECT id,json_extract(stored,'$.record.state'),json_extract(stored,'$.record.cleanup'),json_extract(stored,'$.record.worktree.path'),json_extract(stored,'$.record.updated_at_ms'),json_extract(stored,'$.record.worktree_project_id')
         FROM autonomous_tasks_v1 WHERE json_extract(stored,'$.record.worktree') IS NOT NULL",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let ceo_cwd: Option<String> = db
        .query_row(
            "SELECT json_extract(c.stored,'$.spec.cwd') FROM portfolio_ceo_v1 p JOIN harness_chats c ON c.id=p.chat_id WHERE p.singleton=1",
            [],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let mut open_cwds = Vec::new();
    for table in ["harness_turns", "harness_takeovers"] {
        let mut statement = db.prepare(&format!(
            "SELECT json_extract(c.stored,'$.spec.cwd') FROM {table} t JOIN harness_chats c ON c.id=t.chat_id
             WHERE json_extract(t.stored,'$.record.state') NOT IN ('completed','failed','cancelled')"
        ))?;
        open_cwds.extend(
            statement
                .query_map([], |row| row.get::<_, Option<String>>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
                .into_iter()
                .flatten()
                .map(PathBuf::from),
        );
    }
    let mut found = Vec::new();
    for (task_id, state, cleanup, path, updated_at_ms, worktree_project_id) in rows {
        let absolute = PathBuf::from(&path);
        let Some(relative) = absolute
            .strip_prefix(root)
            .or_else(|_| absolute.strip_prefix(state_dir))
            .ok()
            .and_then(|relative| relative.to_str())
            .map(|relative| relative.replace('\\', "/"))
        else {
            continue;
        };
        let is_in_plan: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM portfolio_plans_v1 WHERE json_extract(body,'$.record.finished_at_ms') IS NULL AND instr(body,?1)>0)",
            [serde_json::to_string(&task_id)?],
            |row| row.get(0),
        )?;
        let has_uncertain_operation: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM mcp_operations_v1 WHERE project_id=?1 AND json_extract(data,'$.record.state') IN ('pending','uncertain'))",
            [&worktree_project_id],
            |row| row.get(0),
        )?;
        let is_open_quest = !matches!(state.as_str(), "ready" | "cancelled");
        let is_ceo_cwd = ceo_cwd
            .as_deref()
            .is_some_and(|cwd| Path::new(cwd).starts_with(&absolute));
        let has_open_turn = open_cwds.iter().any(|cwd| cwd.starts_with(&absolute));
        let protected_because = if is_open_quest {
            Some("its quest is still open")
        } else if is_in_plan {
            Some("an open plan names its quest")
        } else if is_ceo_cwd {
            Some("the CEO works in it")
        } else if has_open_turn || has_uncertain_operation {
            Some("work in it has not finished or its outcome is uncertain")
        } else {
            None
        };
        found.push(Worktree {
            task_id,
            path: relative,
            judgement: Judgement {
                facts: Facts {
                    settled_at_ms: updated_at_ms,
                    newer_of_its_kind: 0,
                    is_unlanded_or_dirty: false,
                    is_referenced: is_open_quest || is_in_plan || is_ceo_cwd,
                    is_uncertain: has_open_turn || has_uncertain_operation,
                },
                is_kept: false,
                protected_because,
            },
            is_removed: cleanup == "removed",
        });
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

pub struct Housekeeping {
    store: StateStore,
    root: PathBuf,
    state_dir: PathBuf,
    tasks: Arc<TaskService>,
    redis: Option<Redis>,
    state: tokio::sync::Mutex<State>,
}

impl Housekeeping {
    pub async fn open(
        store: StateStore,
        state_dir: &Path,
        tasks: Arc<TaskService>,
    ) -> Result<Self, HousekeepingError> {
        let state = store
            .call(|db, _| {
                let (phase, unit, cursor, next_due_ms): (String, _, _, _) = db.query_row(
                    "SELECT state,unit,cursor,next_due_ms FROM housekeeping_v1 WHERE singleton=1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )?;
                Ok(State {
                    phase: Phase::from_name(&phase).ok_or_else(|| {
                        StateError::InvalidInput(format!("unknown housekeeping state {phase}"))
                    })?,
                    unit,
                    cursor,
                    next_due_ms,
                })
            })
            .await?;
        Ok(Self {
            store,
            root: state_dir.canonicalize()?,
            state_dir: state_dir.to_path_buf(),
            tasks,
            redis: Redis::configured(),
            state: tokio::sync::Mutex::new(state),
        })
    }

    pub async fn tick(&self, now_ms: i64) -> Result<(), HousekeepingError> {
        let mut state = self.state.lock().await;
        if state.phase == Phase::Idle && now_ms < state.next_due_ms {
            return Ok(());
        }
        self.step(&mut state, now_ms).await
    }

    pub async fn clear(&self, operation_id: &str, now_ms: i64) -> Result<(), HousekeepingError> {
        crate::projects::validate_id(operation_id)
            .map_err(|error| HousekeepingError::Invalid(error.to_string()))?;
        let mut state = self.state.lock().await;
        let operation = operation_id.to_owned();
        let is_new = self
            .store
            .call(move |db, _| {
                Ok(db.execute(
                    "INSERT OR IGNORE INTO storage_clears_v1(operation_id,requested_at_ms) VALUES(?1,?2)",
                    params![operation, now_ms],
                )? == 1)
            })
            .await?;
        if !is_new {
            return Ok(());
        }
        if state.phase == Phase::Idle {
            state.next_due_ms = state.next_due_ms.min(now_ms);
        }
        for _ in 0..CLEAR_ACTIONS {
            self.step(&mut state, now_ms).await?;
            if state.phase == Phase::Idle {
                break;
            }
        }
        Ok(())
    }

    async fn step(&self, state: &mut State, now_ms: i64) -> Result<(), HousekeepingError> {
        let (observed, policy) = self.observe(state, now_ms).await?;
        let action = next(state, &observed, &policy, now_ms);
        if action == Action::Wait {
            return Ok(());
        }
        let outcome = self.perform(state, &action, &policy, now_ms).await?;
        let after = apply(state, &action, &outcome, now_ms);
        self.record(state, &action, &outcome, &after, now_ms)
            .await?;
        *state = after;
        Ok(())
    }

    async fn observe(
        &self,
        state: &State,
        now_ms: i64,
    ) -> Result<(Observed, Policy), HousekeepingError> {
        let (root, state_dir, current) = (self.root.clone(), self.state_dir.clone(), state.clone());
        let (policy, candidate, worktree_removed) = self
            .store
            .call(move |db, _| {
                let policy = match retention::current(db) {
                    Ok(policy) => policy,
                    Err(error) => return Ok(Err(error)),
                };
                let after = current.cursor.clone().unwrap_or_default();
                let (candidate, worktree_removed) = match current.phase {
                    Phase::Leftovers | Phase::AgentVersions => {
                        let known = Known::load(db, &root)?;
                        let kind = current.phase.kind();
                        let candidate = storage::units(db)?
                            .into_iter()
                            .filter(|unit| Some(unit.kind) == kind && unit.path > after)
                            .find_map(|unit| {
                                let judgement = known.judge(&unit)?;
                                (verdict(unit.kind, &judgement, &policy, now_ms) != Verdict::Keep)
                                    .then(|| Candidate {
                                        path: unit.path.clone(),
                                        kind: unit.kind,
                                        bytes: Some(unit.bytes),
                                        judgement,
                                    })
                            });
                        (candidate, None)
                    }
                    Phase::Worktrees => {
                        let found = worktrees(db, &root, &state_dir)?;
                        let removed = current.unit.as_ref().map(|unit| {
                            found
                                .iter()
                                .find(|worktree| &worktree.path == unit)
                                .is_none_or(|worktree| worktree.is_removed)
                        });
                        let bytes: Vec<(String, i64)> = {
                            let mut statement = db.prepare(
                                "SELECT unit,bytes FROM storage_units_v1 WHERE kind='worktrees'",
                            )?;
                            statement
                                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                                .collect::<rusqlite::Result<Vec<_>>>()?
                        };
                        let candidate = found
                            .into_iter()
                            .filter(|worktree| !worktree.is_removed && worktree.path > after)
                            .find(|worktree| {
                                verdict(UnitKind::Worktrees, &worktree.judgement, &policy, now_ms)
                                    != Verdict::Keep
                            })
                            .map(|worktree| Candidate {
                                bytes: bytes
                                    .iter()
                                    .find(|(unit, _)| unit == &worktree.path)
                                    .map(|(_, bytes)| *bytes as u64),
                                path: worktree.path,
                                kind: UnitKind::Worktrees,
                                judgement: worktree.judgement,
                            });
                        (candidate, removed)
                    }
                    Phase::Idle | Phase::Redis | Phase::Prune => (None, None),
                };
                Ok(Ok((policy, candidate, worktree_removed)))
            })
            .await??;
        let progress = match (&state.unit, worktree_removed) {
            (None, _) => None,
            (Some(_), Some(true)) => Some(Progress::Gone),
            (Some(_), Some(false)) => Some(Progress::Live),
            (Some(unit), None) => Some(if exists(&trash_of(&self.root, unit))? {
                Progress::Trashed
            } else if let Some(live) = relative_inside(&self.root, unit)
                && exists(&live)?
            {
                Progress::Live
            } else {
                Progress::Gone
            }),
        };
        Ok((
            Observed {
                candidate: candidate.filter(|_| state.unit.is_none()),
                progress,
                is_redis_configured: self.redis.is_some(),
            },
            policy,
        ))
    }

    async fn perform(
        &self,
        state: &State,
        action: &Action,
        policy: &Policy,
        now_ms: i64,
    ) -> Result<Outcome, HousekeepingError> {
        match action {
            Action::Trash { path, kind } => self.trash(path, *kind, policy, now_ms).await,
            Action::Clean { path } => self.clean(path, policy, now_ms).await,
            Action::Purge { path } => {
                let target = trash_of(&self.root, path);
                Ok(tokio::task::spawn_blocking(move || purge(&target))
                    .await?
                    .unwrap_or_else(|error| {
                        Outcome::Refused(format!("it could not be removed completely: {error}"))
                    }))
            }
            Action::Redis => Ok(match &self.redis {
                Some(redis) => self.redis_step(redis, state.cursor.as_deref()).await,
                None => Outcome::Done,
            }),
            Action::Prune => {
                let pass_ms = state.next_due_ms;
                let removed = self
                    .store
                    .call(move |db, _| {
                        Ok(db.execute(
                            "DELETE FROM housekeeping_log_v1 WHERE seq IN (SELECT seq FROM housekeeping_log_v1
                             WHERE (outcome='held' AND pass_ms<?1) OR at_ms<?2 LIMIT ?3)",
                            params![pass_ms, now_ms - LOG_DAYS * DAY_MS, ROWS_PER_ACTION as i64],
                        )?)
                    })
                    .await?;
                Ok(if removed == ROWS_PER_ACTION {
                    Outcome::More
                } else {
                    Outcome::Done
                })
            }
            Action::Wait
            | Action::Begin
            | Action::Record { .. }
            | Action::Hold { .. }
            | Action::Skip { .. }
            | Action::Finish { .. }
            | Action::NextPhase => Ok(Outcome::Done),
        }
    }

    async fn trash(
        &self,
        path: &str,
        kind: UnitKind,
        policy: &Policy,
        now_ms: i64,
    ) -> Result<Outcome, HousekeepingError> {
        let refuse = |why: &str| Ok(Outcome::Refused(why.to_owned()));
        let live = match live_path(&self.root, path, kind)? {
            Placed::Inside(live) => live,
            Placed::Gone => return Ok(Outcome::Done),
            Placed::Refused(why) => return refuse(why),
        };
        let modified_ms = newest_modified_ms(&live)?;
        let (root, unit) = (self.root.clone(), path.to_owned());
        let judgement = self
            .store
            .call(move |db, _| {
                let known = Known::load(db, &root)?;
                let recorded = storage::units(db)?
                    .into_iter()
                    .find(|row| row.path == unit)
                    .unwrap_or_else(|| Unit {
                        path: unit.clone(),
                        kind,
                        project_id: String::new(),
                        bytes: 0,
                        files: 0,
                        modified_at_ms: i64::MAX,
                    });
                Ok(known.judge(&Unit {
                    modified_at_ms: recorded.modified_at_ms.max(modified_ms),
                    ..recorded
                }))
            })
            .await?;
        let Some(judgement) = judgement else {
            return refuse("housekeeping can no longer judge it");
        };
        if verdict(kind, &judgement, policy, now_ms) != Verdict::Remove {
            return refuse(
                judgement
                    .protected_because
                    .unwrap_or("it changed after it was measured"),
            );
        }
        let trash = trash_of(&self.root, path);
        private_dir(trash.parent().expect("the trash folder has a parent"))
            .map_err(|error| HousekeepingError::Io(std::io::Error::other(error)))?;
        std::fs::rename(&live, &trash)?;
        Ok(Outcome::Done)
    }

    async fn clean(
        &self,
        path: &str,
        policy: &Policy,
        now_ms: i64,
    ) -> Result<Outcome, HousekeepingError> {
        let (root, state_dir) = (self.root.clone(), self.state_dir.clone());
        let found = self
            .store
            .call(move |db, _| worktrees(db, &root, &state_dir))
            .await?
            .into_iter()
            .find(|worktree| worktree.path == path);
        let Some(worktree) = found else {
            return Ok(Outcome::Done);
        };
        if worktree.is_removed {
            return Ok(Outcome::Done);
        }
        let expected = relative_inside(&self.root, path);
        let actual = expected.as_deref().map(Path::canonicalize).transpose();
        if expected.is_none() || actual.ok().flatten() != expected {
            return Ok(Outcome::Refused(
                "its path is a link or lies outside the state directory".into(),
            ));
        }
        if verdict(UnitKind::Worktrees, &worktree.judgement, policy, now_ms) != Verdict::Remove {
            return Ok(Outcome::Refused(
                worktree
                    .judgement
                    .protected_because
                    .unwrap_or("it is no longer old enough")
                    .into(),
            ));
        }
        Ok(match self.tasks.cleanup(&worktree.task_id).await {
            Ok(task) if task.cleanup == CleanupState::Removed => Outcome::Done,
            Ok(task) => Outcome::Refused(
                task.last_error
                    .unwrap_or_else(|| "Git kept this worktree".into()),
            ),
            Err(error) => Outcome::Refused(format!("{error:#}")),
        })
    }

    async fn redis_step(&self, redis: &Redis, cursor: Option<&str>) -> Outcome {
        let namespaces = self
            .store
            .call(|db, _| {
                let orchestration: String = db.query_row(
                    "SELECT namespace FROM orchestration_meta_v1 WHERE singleton=1",
                    [],
                    |row| row.get(0),
                )?;
                let vectors: String = db.query_row(
                    "SELECT namespace FROM semantic_namespace_v1 WHERE singleton=1",
                    [],
                    |row| row.get(0),
                )?;
                Ok([
                    format!("goblins:orch:v1:{orchestration}:"),
                    format!("goblins:vec:v1:{vectors}:"),
                ])
            })
            .await;
        let Ok(prefixes) = namespaces else {
            return Outcome::Done;
        };
        let step =
            match cursor {
                None => crate::semantic_index::tidy(&self.store, redis)
                    .await
                    .map(|()| Outcome::Cursor("0".into())),
                Some(cursor) => redis
                    .give_strays_a_ttl(cursor, &prefixes)
                    .await
                    .map(|next| match next {
                        Some(next) => Outcome::Cursor(next),
                        None => Outcome::Done,
                    }),
            };
        step.unwrap_or(Outcome::Done)
    }

    async fn record(
        &self,
        before: &State,
        action: &Action,
        outcome: &Outcome,
        after: &State,
        now_ms: i64,
    ) -> Result<(), HousekeepingError> {
        let (before, action, outcome, after) = (
            before.clone(),
            action.clone(),
            outcome.clone(),
            after.clone(),
        );
        self.store
            .call(move |db, _| {
                let tx = db.transaction()?;
                let pass_ms = before.next_due_ms;
                let hold = |unit: &str, kind: UnitKind, why: &str| {
                    tx.execute(
                        "INSERT INTO housekeeping_log_v1(pass_ms,unit,kind,why,bytes,outcome,at_ms) VALUES(?1,?2,?3,?4,NULL,'held',?5)
                         ON CONFLICT(pass_ms,unit) DO UPDATE SET outcome='held',why=excluded.why,at_ms=excluded.at_ms",
                        params![pass_ms, unit, kind.name(), why, now_ms],
                    )
                };
                match (&action, &outcome) {
                    (Action::Record { path, kind, bytes }, _) => {
                        tx.execute(
                            "INSERT OR IGNORE INTO housekeeping_log_v1(pass_ms,unit,kind,why,bytes,outcome,at_ms) VALUES(?1,?2,?3,?4,?5,'removing',?6)",
                            params![pass_ms, path, kind.name(), why_removed(*kind), bytes.map(|bytes| bytes as i64), now_ms],
                        )?;
                    }
                    (Action::Hold { path, kind, why }, _) => {
                        hold(path, *kind, why)?;
                    }
                    (
                        Action::Trash { path, .. } | Action::Clean { path } | Action::Purge { path },
                        Outcome::Refused(why),
                    ) => {
                        let kind = before.phase.kind().unwrap_or(UnitKind::Leftovers);
                        hold(path, kind, why)?;
                    }
                    (Action::Finish { path }, _) => {
                        tx.execute(
                            "UPDATE housekeeping_log_v1 SET outcome='removed',at_ms=?3 WHERE pass_ms=?1 AND unit=?2 AND outcome='removing'",
                            params![pass_ms, path, now_ms],
                        )?;
                        tx.execute("DELETE FROM storage_units_v1 WHERE unit=?1", [path])?;
                    }
                    _ => {}
                }
                if after != before {
                    tx.execute(
                        "UPDATE housekeeping_v1 SET state=?1,unit=?2,cursor=?3,next_due_ms=?4 WHERE singleton=1",
                        params![after.phase.name(), after.unit, after.cursor, after.next_due_ms],
                    )?;
                }
                tx.commit()?;
                Ok(())
            })
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    const NOW: i64 = 1_000 * DAY_MS;
    const PURGED_PER_ACTION: u32 = 3;
    const ACTIONS_UNTIL_IDLE: usize = 500;

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Simulated {
        kind: UnitKind,
        live: u32,
        trash: u32,
        judgement: Judgement,
        is_refused_by_git: bool,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    struct World {
        units: BTreeMap<String, Simulated>,
        log: BTreeMap<String, &'static str>,
        state: State,
        scans: Vec<String>,
    }

    fn judgement(
        age_days: i64,
        protected_because: Option<&'static str>,
        is_kept: bool,
    ) -> Judgement {
        Judgement {
            facts: Facts {
                settled_at_ms: NOW - age_days * DAY_MS,
                newer_of_its_kind: 0,
                is_unlanded_or_dirty: false,
                is_referenced: protected_because.is_some() || is_kept,
                is_uncertain: false,
            },
            is_kept,
            protected_because: protected_because.or(is_kept.then_some("kept")),
        }
    }

    fn world() -> World {
        let unit = |kind, live, judgement, is_refused_by_git| Simulated {
            kind,
            live,
            trash: 0,
            judgement,
            is_refused_by_git,
        };
        let units = BTreeMap::from([
            (
                "chats/c1/.write-1".to_owned(),
                unit(UnitKind::Leftovers, 5, judgement(2, None, false), false),
            ),
            (
                "chats/c2/.write-2".to_owned(),
                unit(UnitKind::Leftovers, 1, judgement(9, None, false), false),
            ),
            (
                "shipping/fresh.md".to_owned(),
                unit(UnitKind::Leftovers, 1, judgement(0, None, false), false),
            ),
            (
                "agents/codex/0.9".to_owned(),
                unit(
                    UnitKind::AgentVersions,
                    4,
                    judgement(20, Some("a turn runs it"), false),
                    false,
                ),
            ),
            (
                "agents/codex/1.0".to_owned(),
                unit(
                    UnitKind::AgentVersions,
                    7,
                    judgement(10, None, false),
                    false,
                ),
            ),
            (
                "agents/codex/3.0".to_owned(),
                unit(UnitKind::AgentVersions, 2, judgement(30, None, true), false),
            ),
            (
                "worktrees/p/w1".to_owned(),
                unit(UnitKind::Worktrees, 10, judgement(5, None, false), false),
            ),
            (
                "worktrees/p/w2".to_owned(),
                unit(UnitKind::Worktrees, 6, judgement(5, None, false), true),
            ),
            (
                "worktrees/p/w3".to_owned(),
                unit(
                    UnitKind::Worktrees,
                    3,
                    judgement(5, Some("its quest is still open"), false),
                    false,
                ),
            ),
        ]);
        World {
            units,
            log: BTreeMap::new(),
            state: State {
                phase: Phase::Idle,
                unit: None,
                cursor: None,
                next_due_ms: NOW,
            },
            scans: Vec::new(),
        }
    }

    fn observe(world: &World, policy: &Policy) -> Observed {
        let state = &world.state;
        let candidate = state.phase.kind().and_then(|kind| {
            world
                .units
                .iter()
                .filter(|(path, unit)| {
                    unit.kind == kind
                        && unit.live > 0
                        && state.cursor.as_ref().is_none_or(|cursor| *path > cursor)
                })
                .find(|(_, unit)| verdict(unit.kind, &unit.judgement, policy, NOW) != Verdict::Keep)
                .map(|(path, unit)| Candidate {
                    path: path.clone(),
                    kind: unit.kind,
                    bytes: Some(u64::from(unit.live)),
                    judgement: unit.judgement.clone(),
                })
        });
        let progress = state.unit.as_ref().map(|path| {
            let unit = &world.units[path];
            if unit.trash > 0 {
                Progress::Trashed
            } else if unit.live > 0 {
                Progress::Live
            } else {
                Progress::Gone
            }
        });
        Observed {
            candidate: candidate.filter(|_| state.unit.is_none()),
            progress,
            is_redis_configured: true,
        }
    }

    fn perform(world: &mut World, action: &Action, policy: &Policy) -> Outcome {
        match action {
            Action::Trash { path, .. } => {
                let unit = world.units.get_mut(path).unwrap();
                if verdict(unit.kind, &unit.judgement, policy, NOW) != Verdict::Remove {
                    return Outcome::Refused("protected".into());
                }
                unit.trash += unit.live;
                unit.live = 0;
                Outcome::Done
            }
            Action::Clean { path } => {
                let unit = world.units.get_mut(path).unwrap();
                if unit.is_refused_by_git {
                    return Outcome::Refused("Git kept this worktree".into());
                }
                unit.live = 0;
                Outcome::Done
            }
            Action::Purge { path } => {
                let unit = world.units.get_mut(path).unwrap();
                unit.trash -= unit.trash.min(PURGED_PER_ACTION);
                if unit.trash > 0 {
                    Outcome::More
                } else {
                    Outcome::Done
                }
            }
            Action::Redis => {
                let cursor = world.state.cursor.clone();
                world.scans.push(cursor.clone().unwrap_or_default());
                match cursor.as_deref() {
                    None => Outcome::Cursor("0".into()),
                    Some("0") => Outcome::Cursor("7".into()),
                    Some(_) => Outcome::Done,
                }
            }
            _ => Outcome::Done,
        }
    }

    fn persist(world: &mut World, action: &Action, outcome: &Outcome, after: State) {
        match (action, outcome) {
            (Action::Record { path, .. }, _) => {
                world.log.entry(path.clone()).or_insert("removing");
            }
            (Action::Hold { path, .. }, _)
            | (
                Action::Trash { path, .. } | Action::Clean { path } | Action::Purge { path },
                Outcome::Refused(_),
            ) => {
                world.log.insert(path.clone(), "held");
            }
            (Action::Finish { path }, _) => {
                if let Some(entry) = world
                    .log
                    .get_mut(path)
                    .filter(|entry| **entry == "removing")
                {
                    *entry = "removed";
                }
            }
            _ => {}
        }
        world.state = after;
    }

    fn run(stops: &BTreeSet<usize>) -> (World, usize) {
        let policy = retention::seed().unwrap();
        let mut world = world();
        let protected: Vec<(String, u32)> = world
            .units
            .iter()
            .filter(|(_, unit)| {
                unit.is_refused_by_git
                    || verdict(unit.kind, &unit.judgement, &policy, NOW) != Verdict::Remove
            })
            .map(|(path, unit)| (path.clone(), unit.live))
            .collect();
        for step in 0..ACTIONS_UNTIL_IDLE {
            let action = next(&world.state, &observe(&world, &policy), &policy, NOW);
            if action == Action::Wait {
                return (world, step);
            }
            let outcome = perform(&mut world, &action, &policy);
            let after = apply(&world.state, &action, &outcome, NOW);
            if !stops.contains(&step) {
                persist(&mut world, &action, &outcome, after);
            }
            for (path, live) in &protected {
                assert_eq!(
                    world.units[path].live, *live,
                    "{path} was touched at step {step}"
                );
                assert_eq!(
                    world.units[path].trash, 0,
                    "{path} was touched at step {step}"
                );
            }
        }
        panic!("the pass did not settle within {ACTIONS_UNTIL_IDLE} actions");
    }

    #[test]
    fn a_pass_removes_only_what_may_go_and_records_every_removal_and_hold() {
        let (world, _) = run(&BTreeSet::new());

        let remaining: BTreeMap<&str, u32> = world
            .units
            .iter()
            .map(|(path, unit)| (path.as_str(), unit.live + unit.trash))
            .collect();
        assert_eq!(
            remaining,
            BTreeMap::from([
                ("agents/codex/0.9", 4),
                ("agents/codex/1.0", 0),
                ("agents/codex/3.0", 2),
                ("chats/c1/.write-1", 0),
                ("chats/c2/.write-2", 0),
                ("shipping/fresh.md", 1),
                ("worktrees/p/w1", 0),
                ("worktrees/p/w2", 6),
                ("worktrees/p/w3", 3),
            ])
        );
        assert_eq!(
            world.log,
            BTreeMap::from([
                ("agents/codex/0.9".to_owned(), "held"),
                ("agents/codex/1.0".to_owned(), "removed"),
                ("chats/c1/.write-1".to_owned(), "removed"),
                ("chats/c2/.write-2".to_owned(), "removed"),
                ("worktrees/p/w1".to_owned(), "removed"),
                ("worktrees/p/w2".to_owned(), "held"),
                ("worktrees/p/w3".to_owned(), "held"),
            ])
        );
        assert_eq!(world.state.phase, Phase::Idle);
        assert_eq!(world.state.next_due_ms, NOW + PASS_EVERY_MS);
        assert_eq!(world.scans, ["", "0", "7"]);
    }

    #[test]
    fn every_pass_stopped_once_or_twice_mid_action_ends_where_an_unstopped_one_does() {
        let (expected, actions) = run(&BTreeSet::new());
        let mut runs = 0;

        for first in 0..actions {
            for second in first..actions {
                let (world, _) = run(&BTreeSet::from([first, second]));

                assert_eq!(
                    world.units, expected.units,
                    "stopped at {first} and {second}"
                );
                assert_eq!(world.log, expected.log, "stopped at {first} and {second}");
                assert_eq!(
                    world.state, expected.state,
                    "stopped at {first} and {second}"
                );
                runs += 1;
            }
        }

        assert!(runs > 100, "{runs}");
    }

    #[test]
    fn a_unit_that_became_protected_after_its_record_is_held_and_never_trashed() {
        let policy = retention::seed().unwrap();
        let mut world = world();
        world.state.phase = Phase::Leftovers;
        let action = next(&world.state, &observe(&world, &policy), &policy, NOW);
        let after = apply(&world.state, &action, &Outcome::Done, NOW);
        persist(&mut world, &action, &Outcome::Done, after);
        world.units.get_mut("chats/c1/.write-1").unwrap().judgement =
            judgement(2, Some("an install of this agent has not settled"), false);

        let action = next(&world.state, &observe(&world, &policy), &policy, NOW);
        let outcome = perform(&mut world, &action, &policy);
        let after = apply(&world.state, &action, &outcome, NOW);

        assert_eq!(
            action,
            Action::Trash {
                path: "chats/c1/.write-1".into(),
                kind: UnitKind::Leftovers
            }
        );
        assert_eq!(outcome, Outcome::Refused("protected".into()));
        assert_eq!(after.unit, None);
        assert_eq!(after.cursor.as_deref(), Some("chats/c1/.write-1"));
        assert_eq!(world.units["chats/c1/.write-1"].live, 5);
    }

    fn tree(root: &Path, files: usize, bytes: usize) {
        for index in 0..files {
            let folder = root.join(format!("folder-{}", index % 7));
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(format!("file-{index}")), vec![b'x'; bytes]).unwrap();
        }
    }

    fn count(root: &Path) -> usize {
        std::fs::read_dir(root)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| {
                        let is_dir = entry.file_type().unwrap().is_dir();
                        1 + if is_dir { count(&entry.path()) } else { 0 }
                    })
                    .sum()
            })
            .unwrap_or(0)
    }

    #[test]
    fn purge_removes_at_most_two_thousand_entries_or_eight_mebibytes_an_action() {
        for (files, bytes, actions) in [(2_500, 1, 2), (3, 5 * 1024 * 1024, 2), (10, 1, 1)] {
            let directory = tempfile::tempdir().unwrap();
            let target = directory.path().join("unit");
            tree(&target, files, bytes);

            let mut outcomes = Vec::new();
            loop {
                let left = count(&target) + usize::from(target.exists());
                let outcome = purge(&target).unwrap();
                let removed = left - (count(&target) + usize::from(target.exists()));
                assert!(removed <= ENTRIES_PER_ACTION, "{files} files: {removed}");
                outcomes.push(outcome.clone());
                if outcome == Outcome::Done {
                    break;
                }
            }

            assert_eq!(outcomes.len(), actions, "{files} files of {bytes} bytes");
            assert!(!target.exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn purge_removes_a_link_and_never_what_it_points_to() {
        let outside = tempfile::tempdir().unwrap();
        tree(outside.path(), 3, 1);
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("unit");
        std::fs::create_dir(&target).unwrap();
        std::os::unix::fs::symlink(outside.path(), target.join("linked-folder")).unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("folder-0/file-0"),
            target.join("linked-file"),
        )
        .unwrap();

        let outcome = purge(&target).unwrap();

        assert_eq!(outcome, Outcome::Done);
        assert!(!target.exists());
        assert_eq!(count(outside.path()), 6);
    }

    #[cfg(unix)]
    #[test]
    fn only_a_real_unit_inside_the_state_tree_may_be_trashed() {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join(".write-elsewhere"), b"x").unwrap();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("chats/c1")).unwrap();
        std::fs::write(root.join("chats/c1/.write-1"), b"x").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join(".write-elsewhere"),
            root.join("chats/c1/.write-link"),
        )
        .unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("chats/linked")).unwrap();
        std::os::unix::fs::symlink(root.join("chats/c1"), root.join("chats/inner")).unwrap();
        std::fs::create_dir_all(root.join("agents/codex/1.0")).unwrap();

        for (path, kind, expected) in [
            (
                "chats/c1/.write-1",
                UnitKind::Leftovers,
                Placed::Inside(root.join("chats/c1/.write-1")),
            ),
            (
                "agents/codex/1.0",
                UnitKind::AgentVersions,
                Placed::Inside(root.join("agents/codex/1.0")),
            ),
            ("chats/c1/.write-gone", UnitKind::Leftovers, Placed::Gone),
            (
                "chats/c1/.write-link",
                UnitKind::Leftovers,
                Placed::Refused("it is a link, and housekeeping never follows links"),
            ),
            (
                "chats/linked/.write-elsewhere",
                UnitKind::Leftovers,
                Placed::Refused(
                    "a folder on its path is a link or lies outside the state directory",
                ),
            ),
            (
                "chats/inner/.write-1",
                UnitKind::Leftovers,
                Placed::Refused(
                    "a folder on its path is a link or lies outside the state directory",
                ),
            ),
            (
                "chats/../../.write-1",
                UnitKind::Leftovers,
                Placed::Refused("its recorded path is not one housekeeping may remove"),
            ),
            (
                "/etc/.write-1",
                UnitKind::Leftovers,
                Placed::Refused("its recorded path is not one housekeeping may remove"),
            ),
            (
                "chats/c1/notes.md",
                UnitKind::Leftovers,
                Placed::Refused("its recorded path is not one housekeeping may remove"),
            ),
            (
                "agents/codex/.staging-1/x",
                UnitKind::AgentVersions,
                Placed::Refused("its recorded path is not one housekeeping may remove"),
            ),
            (
                "secrets/.write-1",
                UnitKind::Leftovers,
                Placed::Refused("its recorded path is not one housekeeping may remove"),
            ),
            (
                "worktrees/p/w1",
                UnitKind::Worktrees,
                Placed::Refused("its recorded path is not one housekeeping may remove"),
            ),
        ] {
            let placed = live_path(&root, path, kind).unwrap();

            assert_eq!(placed, expected, "{path}");
        }
        assert!(outside.path().join(".write-elsewhere").exists());
    }
}
