use crate::{
    archive::{Archive, Step},
    projects::{ProjectService, validate_id},
    redis_cache::Redis,
    resources::{WARN_FLOOR_MULTIPLE, free_bytes_at},
    retention::{self, DAY_MS, Facts, Policy, RetentionError},
    state::{Schema, StateError, StateStore},
    storage::{self, Judgement, Known, Unit, UnitKind, Verdict, verdict},
    tasks::{CleanupState, TaskService},
};
use cap_std::fs::Dir;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    io::ErrorKind,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

pub(crate) const SCHEMA: Schema = Schema {
    module: "housekeeping",
    migrations: &["CREATE TABLE IF NOT EXISTS housekeeping_v1(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            state TEXT NOT NULL,
            unit TEXT,
            cursor TEXT,
            next_due_ms INTEGER NOT NULL);
        INSERT OR IGNORE INTO housekeeping_v1(singleton,state,unit,cursor,next_due_ms) VALUES(1,'idle',NULL,NULL,0);
        CREATE TABLE IF NOT EXISTS housekeeping_log_v1(
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            unit TEXT NOT NULL,
            kind TEXT NOT NULL,
            outcome TEXT NOT NULL CHECK(outcome IN ('removed','held')),
            why TEXT NOT NULL,
            bytes INTEGER CHECK(bytes IS NULL OR bytes>=0),
            at_ms INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS housekeeping_log_by_unit_v1 ON housekeeping_log_v1(unit,seq);
        CREATE INDEX IF NOT EXISTS housekeeping_log_by_age_v1 ON housekeeping_log_v1(at_ms);
        CREATE TABLE IF NOT EXISTS storage_clears_v1(
            operation_id TEXT PRIMARY KEY,
            requested_at_ms INTEGER NOT NULL);"],
};

pub const ENTRIES_PER_ACTION: u64 = 2_000;
pub const BYTES_PER_ACTION: u64 = 8 * 1024 * 1024;
pub const ROWS_PER_ACTION: i64 = 64;
pub const PASS_EVERY_MS: i64 = storage::WALK_EVERY_MS;
pub const EARLY_PASS_GAP_MS: i64 = 10 * 60 * 1000;
const LOG_DAYS: i64 = 30;
const TRASH: &str = ".trash";
pub const DEPENDENCY_FOLDERS: [&str; 2] = ["node_modules", "target"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Leftovers,
    AgentVersions,
    Worktrees,
    Limit,
    Archive,
    Redis,
}

impl Phase {
    const ALL: [Phase; 7] = [
        Phase::Idle,
        Phase::Leftovers,
        Phase::AgentVersions,
        Phase::Worktrees,
        Phase::Limit,
        Phase::Archive,
        Phase::Redis,
    ];

    fn name(self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Leftovers => "leftovers",
            Phase::AgentVersions => "agent_versions",
            Phase::Worktrees => "worktrees",
            Phase::Limit => "limit",
            Phase::Archive => "archive",
            Phase::Redis => "redis",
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
            Phase::Worktrees => Phase::Limit,
            Phase::Limit => Phase::Archive,
            Phase::Archive => Phase::Redis,
            Phase::Redis => Phase::Idle,
        }
    }

    pub fn kind(self) -> Option<UnitKind> {
        match self {
            Phase::Leftovers => Some(UnitKind::Leftovers),
            Phase::AgentVersions => Some(UnitKind::AgentVersions),
            Phase::Worktrees => Some(UnitKind::Worktrees),
            Phase::Idle | Phase::Limit | Phase::Archive | Phase::Redis => None,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Live,
    Trashed,
    Gone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub unit: String,
    pub kind: UnitKind,
    pub cursor: String,
    pub judgement: Option<Judgement>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Observed {
    pub candidate: Option<Candidate>,
    pub progress: Option<Progress>,
    pub is_redis_configured: bool,
    pub bytes_to_free: u64,
    pub disk_shortfall: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Wait,
    Begin,
    Remove {
        unit: String,
        kind: UnitKind,
        cursor: String,
    },
    Purge {
        unit: String,
    },
    Finish {
        unit: String,
    },
    Hold {
        unit: String,
        why: String,
        cursor: String,
    },
    Skip {
        cursor: String,
    },
    Recheck,
    NextPhase,
    Archive {
        cursor: Option<String>,
    },
    Redis {
        cursor: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    More,
    Refused(String),
    Cursor(String),
    Held {
        unit: String,
        why: String,
        cursor: Option<String>,
    },
}

fn may_begin_early(state: &State, now_ms: i64) -> bool {
    state.phase == Phase::Idle
        && now_ms
            >= state
                .next_due_ms
                .saturating_sub(PASS_EVERY_MS)
                .saturating_add(EARLY_PASS_GAP_MS)
}

pub fn next(state: &State, observed: &Observed, policy: &Policy, now_ms: i64) -> Action {
    match (state.phase, state.phase.kind()) {
        (Phase::Idle, _) if now_ms >= state.next_due_ms => Action::Begin,
        (Phase::Idle, _) if observed.disk_shortfall > 0 && may_begin_early(state, now_ms) => {
            Action::Begin
        }
        (Phase::Idle, _) => Action::Wait,
        (Phase::Archive, _) => Action::Archive {
            cursor: state.cursor.clone(),
        },
        (Phase::Redis, _) if observed.is_redis_configured => Action::Redis {
            cursor: state.cursor.clone(),
        },
        (Phase::Limit, _) if state.unit.is_none() && observed.bytes_to_free == 0 => {
            Action::NextPhase
        }
        (Phase::Limit, _) => removal(state, observed, |kind, judgement| {
            limit_verdict(kind, judgement, policy, now_ms)
        }),
        (_, None) => Action::NextPhase,
        (_, Some(_)) => removal(state, observed, |kind, judgement| {
            verdict(kind, judgement, policy, now_ms)
        }),
    }
}

fn limit_verdict(kind: UnitKind, judgement: &Judgement, policy: &Policy, now_ms: i64) -> Verdict {
    let regardless_of_age = Judgement {
        facts: Facts {
            settled_at_ms: i64::MIN,
            ..judgement.facts
        },
        ..*judgement
    };
    verdict(kind, &regardless_of_age, policy, now_ms)
}

fn removal(
    state: &State,
    observed: &Observed,
    judged: impl Fn(UnitKind, &Judgement) -> Verdict,
) -> Action {
    match (&state.unit, observed.progress) {
        (Some(unit), Some(Progress::Trashed)) => Action::Purge { unit: unit.clone() },
        (Some(unit), Some(Progress::Gone) | None) => Action::Finish { unit: unit.clone() },
        (Some(_), Some(Progress::Live)) => Action::Recheck,
        (None, _) => match &observed.candidate {
            None => Action::NextPhase,
            Some(candidate) => match candidate
                .judgement
                .as_ref()
                .map_or(Verdict::Keep, |judgement| judged(candidate.kind, judgement))
            {
                Verdict::Remove => Action::Remove {
                    unit: candidate.unit.clone(),
                    kind: candidate.kind,
                    cursor: candidate.cursor.clone(),
                },
                Verdict::Hold(why) => Action::Hold {
                    unit: candidate.unit.clone(),
                    why: why.to_owned(),
                    cursor: candidate.cursor.clone(),
                },
                Verdict::Keep => Action::Skip {
                    cursor: candidate.cursor.clone(),
                },
            },
        },
    }
}

pub fn apply(state: &State, action: &Action, outcome: &Outcome, now_ms: i64) -> State {
    let mut after = state.clone();
    let finish_pass = |after: &mut State| {
        after.phase = Phase::Idle;
        after.unit = None;
        after.cursor = None;
        after.next_due_ms = now_ms + PASS_EVERY_MS;
    };
    match action {
        Action::Wait => {}
        Action::Begin | Action::NextPhase => {
            after.phase = state.phase.after();
            after.unit = None;
            after.cursor = None;
            if after.phase == Phase::Idle {
                finish_pass(&mut after);
            }
        }
        Action::Remove { unit, kind, cursor } => match (kind, outcome) {
            (UnitKind::Worktrees, Outcome::More) => after.unit = Some(unit.clone()),
            (UnitKind::Worktrees, _) | (_, Outcome::Refused(_)) => {
                after.unit = None;
                after.cursor = Some(cursor.clone());
            }
            _ => after.unit = Some(unit.clone()),
        },
        Action::Purge { .. } => {
            if let Outcome::Refused(_) = outcome {
                after.unit = None;
            }
        }
        Action::Finish { .. } | Action::Recheck => after.unit = None,
        Action::Hold { cursor, .. } | Action::Skip { cursor } => {
            after.unit = None;
            after.cursor = Some(cursor.clone());
        }
        Action::Archive { .. } => match outcome {
            Outcome::Cursor(cursor)
            | Outcome::Held {
                cursor: Some(cursor),
                ..
            } => after.cursor = Some(cursor.clone()),
            Outcome::More | Outcome::Held { cursor: None, .. } => {}
            Outcome::Done | Outcome::Refused(_) => {
                after.phase = state.phase.after();
                after.cursor = None;
            }
        },
        Action::Redis { .. } => match outcome {
            Outcome::Cursor(cursor) => after.cursor = Some(cursor.clone()),
            _ => finish_pass(&mut after),
        },
    }
    after
}

const OVER_THE_LIMIT: &str =
    "it was the oldest data that can be rebuilt when Goblins reached its limit or the disk ran low";

fn why_removed(kind: UnitKind) -> &'static str {
    match kind {
        UnitKind::Leftovers => "a stopped write, install or delivery left it behind",
        UnitKind::AgentVersions => "the agent no longer runs, ran or tries this version",
        UnitKind::Worktrees => "its quest's work landed and the worktree was clean",
    }
}

fn components(relative: &str) -> Option<Vec<&std::ffi::OsStr>> {
    let path = Path::new(relative);
    let parts: Vec<&std::ffi::OsStr> = path
        .components()
        .map(|part| match part {
            Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect::<Option<_>>()?;
    (!parts.is_empty()).then_some(parts)
}

pub(crate) fn open_root(root: &Path) -> std::io::Result<Dir> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    Ok(Dir::from_std_file(options.open(root)?))
}

pub(crate) fn open_folder(parent: &Dir, name: &Path) -> std::io::Result<Dir> {
    let mut options = cap_std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    Ok(Dir::from_std_file(
        parent.open_with(name, &options)?.into_std(),
    ))
}

pub(crate) fn parent_of<'a>(
    root: &Path,
    relative: &'a str,
) -> std::io::Result<Option<(Dir, &'a std::ffi::OsStr)>> {
    let Some(parts) = components(relative) else {
        return Err(std::io::Error::new(
            ErrorKind::InvalidInput,
            "only a plain path inside the state folder can be removed",
        ));
    };
    let (name, folders) = parts.split_last().expect("components are never empty");
    let mut directory = open_root(root)?;
    for folder in folders {
        directory = match open_folder(&directory, Path::new(folder)) {
            Ok(directory) => directory,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
    }
    Ok(Some((directory, name)))
}

#[derive(Default)]
struct Spent {
    entries: u64,
    bytes: u64,
}

impl Spent {
    fn is_exhausted(&self) -> bool {
        self.entries >= ENTRIES_PER_ACTION || self.bytes >= BYTES_PER_ACTION
    }
}

#[cfg(target_os = "linux")]
fn is_mounted(_parent: &Dir, folder: &Dir) -> std::io::Result<bool> {
    is_mount_root(folder, c"", libc::AT_EMPTY_PATH)
}

#[cfg(target_os = "linux")]
fn is_entry_mounted(parent: &Dir, name: &Path) -> std::io::Result<bool> {
    use std::os::unix::ffi::OsStrExt;
    let name = std::ffi::CString::new(name.as_os_str().as_bytes())?;
    is_mount_root(parent, &name, libc::AT_SYMLINK_NOFOLLOW)
}

#[cfg(target_os = "linux")]
fn is_mount_root(at: &Dir, name: &std::ffi::CStr, flags: i32) -> std::io::Result<bool> {
    use std::os::fd::AsRawFd;
    const MOUNT_ROOT: u64 = 0x2000;
    // SAFETY: the descriptor, the path and the zeroed buffer outlive the call.
    let found = unsafe {
        let mut found: libc::statx = std::mem::zeroed();
        if libc::statx(at.as_raw_fd(), name.as_ptr(), flags, 0, &mut found) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        found
    };
    if found.stx_attributes_mask & MOUNT_ROOT == 0 {
        return Err(std::io::Error::new(
            ErrorKind::Unsupported,
            "this kernel cannot say whether a folder is mounted, so no folder is removed",
        ));
    }
    Ok(found.stx_attributes & MOUNT_ROOT != 0)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn is_mounted(parent: &Dir, folder: &Dir) -> std::io::Result<bool> {
    use cap_std::fs::MetadataExt;
    Ok(parent.dir_metadata()?.dev() != folder.dir_metadata()?.dev())
}

#[cfg(all(unix, not(target_os = "linux")))]
fn is_entry_mounted(parent: &Dir, name: &Path) -> std::io::Result<bool> {
    use cap_std::fs::MetadataExt;
    Ok(parent.dir_metadata()?.dev() != parent.symlink_metadata(name)?.dev())
}

#[cfg(not(unix))]
fn is_mounted(_parent: &Dir, _folder: &Dir) -> std::io::Result<bool> {
    Ok(false)
}

#[cfg(not(unix))]
fn is_entry_mounted(_parent: &Dir, _name: &Path) -> std::io::Result<bool> {
    Ok(false)
}

pub(crate) fn mounted_in(root: &Path) -> std::io::Result<Option<String>> {
    let directory = open_root(root)?;
    for entry in directory.entries()? {
        let name = entry?.file_name();
        if is_entry_mounted(&directory, Path::new(&name))? {
            return Ok(Some(name.to_string_lossy().into_owned()));
        }
    }
    Ok(None)
}

fn purge_entry(
    parent: &Dir,
    name: &Path,
    spent: &mut Spent,
    shutdown: &tokio_util::sync::CancellationToken,
) -> std::io::Result<bool> {
    if shutdown.is_cancelled() {
        return Ok(false);
    }
    let metadata = match parent.symlink_metadata(name) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error),
    };
    if !metadata.is_dir() {
        let length = if metadata.is_file() {
            metadata.len()
        } else {
            0
        };
        parent.remove_file(name)?;
        spent.entries += 1;
        spent.bytes = spent.bytes.saturating_add(length);
        return Ok(true);
    }
    let folder = open_folder(parent, name)?;
    if is_mounted(parent, &folder)? {
        return Err(std::io::Error::other(format!(
            "{} is a mounted folder, so nothing in it is removed",
            name.display()
        )));
    }
    for entry in folder.entries()? {
        if spent.is_exhausted() {
            return Ok(false);
        }
        let entry = entry?;
        if !purge_entry(&folder, Path::new(&entry.file_name()), spent, shutdown)? {
            return Ok(false);
        }
    }
    if spent.is_exhausted() {
        return Ok(false);
    }
    parent.remove_dir(name)?;
    spent.entries += 1;
    Ok(true)
}

pub fn purge(root: &Path, relative: &str) -> std::io::Result<Outcome> {
    purge_until(root, relative, &Default::default())
}

fn purge_until(
    root: &Path,
    relative: &str,
    shutdown: &tokio_util::sync::CancellationToken,
) -> std::io::Result<Outcome> {
    let Some((parent, name)) = parent_of(root, relative)? else {
        return Ok(Outcome::Done);
    };
    let mut spent = Spent::default();
    Ok(
        if purge_entry(&parent, Path::new(name), &mut spent, shutdown)? {
            Outcome::Done
        } else {
            Outcome::More
        },
    )
}

fn trash_name(unit: &str) -> String {
    hex::encode(&Sha256::digest(unit.as_bytes())[..16])
}

fn exists(root: &Path, relative: &str) -> std::io::Result<bool> {
    let Some((parent, name)) = parent_of(root, relative)? else {
        return Ok(false);
    };
    match parent.symlink_metadata(name) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn move_to_trash(root: &Path, unit: &str) -> std::io::Result<Outcome> {
    if matches!(
        unit.split('/').collect::<Vec<_>>().as_slice(),
        ["gates", _, "products" | "product-builds", ..]
    ) {
        return Ok(Outcome::Refused(
            "gate products are protected from cleanup".into(),
        ));
    }
    let Some((parent, name)) = parent_of(root, unit)? else {
        return Ok(Outcome::Done);
    };
    let base = open_root(root)?;
    match base.create_dir(TRASH) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let trash = open_folder(&base, Path::new(TRASH))?;
    match parent.rename(name, &trash, trash_name(unit)) {
        Ok(()) => Ok(Outcome::Done),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Outcome::Done),
        Err(error) => Err(error),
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

#[derive(Clone, Debug)]
pub(crate) struct Worktree {
    task_id: String,
    project_id: String,
    worktree_id: String,
    judgement: Judgement,
    is_removed: bool,
}

fn worktree_of(db: &Connection, path: &Path) -> crate::state::Result<Option<Worktree>> {
    let Some(path) = path.to_str() else {
        return Ok(None);
    };
    type Found = (String, String, String, String, String, i64, bool, bool);
    let found: Option<Found> = db
        .query_row(
            "SELECT t.id,json_extract(t.stored,'$.record.worktree.project_id'),json_extract(t.stored,'$.record.worktree.id'),
                    json_extract(t.stored,'$.record.state'),json_extract(t.stored,'$.record.cleanup'),
                    json_extract(t.stored,'$.record.updated_at_ms'),
                    EXISTS(SELECT 1 FROM merge_train_v1 m WHERE m.task_id=t.id AND m.state='landed'),
                    EXISTS(SELECT 1 FROM autonomous_tasks_v1 f WHERE json_extract(f.stored,'$.record.state') NOT IN ('ready','cancelled')
                        AND EXISTS(SELECT 1 FROM json_each(f.stored,'$.record.follow_ups') WHERE value=t.id))
             FROM autonomous_tasks_v1 t
             WHERE json_extract(t.stored,'$.record.worktree.path')=?1",
            [path],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        )
        .optional()?;
    let Some((
        task_id,
        project_id,
        worktree_id,
        state,
        cleanup,
        updated_at_ms,
        is_landed,
        is_followed,
    )) = found
    else {
        return Ok(None);
    };
    let is_open = !matches!(state.as_str(), "ready" | "cancelled" | "needs_attention");
    let mut facts = Facts::settled(updated_at_ms);
    facts.is_referenced = is_open || is_followed;
    facts.is_uncertain = matches!(state.as_str(), "uncertain" | "cancelling");
    facts.is_unlanded_or_dirty = !is_landed;
    let protected_because = if facts.is_uncertain {
        Some("an operation on its quest has an uncertain outcome")
    } else if is_open {
        Some("its quest is still open")
    } else if is_followed {
        Some("an open quest follows its quest")
    } else if !is_landed {
        Some("its work has not landed")
    } else {
        None
    };
    Ok(Some(Worktree {
        task_id,
        project_id,
        worktree_id,
        judgement: Judgement {
            facts,
            protected_because,
        },
        is_removed: cleanup == "removed",
    }))
}

pub(crate) fn judge(
    db: &Connection,
    root: &Path,
    known: &Known,
    unit: &Unit,
) -> crate::state::Result<Option<Judgement>> {
    Ok(match unit.kind {
        UnitKind::Worktrees => worktree_of(db, &root.join(&unit.path))?
            .filter(|worktree| !worktree.is_removed)
            .map(|worktree| worktree.judgement),
        _ => known.judge(unit),
    })
}

fn cursor_of(unit: &Unit) -> String {
    serde_json::json!([unit.modified_at_ms, unit.path]).to_string()
}

fn next_unit(
    db: &Connection,
    kind: Option<UnitKind>,
    cursor: Option<&str>,
) -> crate::state::Result<Option<Unit>> {
    let (after_ms, after_unit): (i64, String) = match cursor {
        Some(cursor) => serde_json::from_str(cursor)?,
        None => (i64::MIN, String::new()),
    };
    let found: Option<String> = db
        .query_row(
            "SELECT unit FROM storage_units_v1 WHERE (?1 IS NULL OR kind=?1) AND (modified_at_ms>?2 OR (modified_at_ms=?2 AND unit>?3))
             ORDER BY modified_at_ms,unit LIMIT 1",
            params![kind.map(UnitKind::name), after_ms, after_unit],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.and_then(|unit| {
        storage::units(db)
            .ok()?
            .into_iter()
            .find(|candidate| candidate.path == unit)
    }))
}

fn unit_named(db: &Connection, unit: &str) -> crate::state::Result<Option<Unit>> {
    Ok(storage::units(db)?
        .into_iter()
        .find(|candidate| candidate.path == unit))
}

pub(crate) fn regenerable_bytes(
    db: &Connection,
    root: &Path,
    known: &Known,
    policy: &Policy,
    now_ms: i64,
) -> crate::state::Result<u64> {
    let mut bytes = 0u64;
    for unit in storage::units(db)? {
        let is_clearable = judge(db, root, known, &unit)?.is_some_and(|judgement| {
            limit_verdict(unit.kind, &judgement, policy, now_ms) == Verdict::Remove
        });
        if is_clearable {
            bytes = bytes.saturating_add(unit.bytes);
        }
    }
    Ok(bytes)
}

fn bytes_to_get_under_limit(bytes: u64, limit: u64) -> u64 {
    bytes.saturating_sub(limit - 1)
}

pub(crate) fn is_over_limit(
    db: &Connection,
    root: &Path,
    policy: &Policy,
    now_ms: i64,
) -> crate::state::Result<bool> {
    let known = Known::load(db, root)?;
    let bytes = regenerable_bytes(db, root, &known, policy, now_ms)?;
    Ok(bytes_to_get_under_limit(bytes, policy.regenerable_limit_bytes) > 0)
}

pub(crate) fn pass_soon(db: &Connection, now_ms: i64) -> crate::state::Result<()> {
    db.execute(
        "UPDATE housekeeping_v1 SET next_due_ms=?1 WHERE singleton=1 AND state='idle'",
        [now_ms],
    )?;
    Ok(())
}

fn load_state(db: &Connection) -> crate::state::Result<State> {
    let (phase, unit, cursor, next_due_ms): (String, Option<String>, Option<String>, i64) = db
        .query_row(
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
}

fn save_state(db: &Connection, state: &State) -> crate::state::Result<()> {
    db.execute(
        "UPDATE housekeeping_v1 SET state=?1,unit=?2,cursor=?3,next_due_ms=?4 WHERE singleton=1",
        params![
            state.phase.name(),
            state.unit,
            state.cursor,
            state.next_due_ms
        ],
    )?;
    Ok(())
}

fn log(
    db: &Connection,
    unit: &str,
    kind: &str,
    outcome: &str,
    why: &str,
    bytes: Option<u64>,
    now_ms: i64,
) -> crate::state::Result<()> {
    let latest: Option<(String, String)> = db
        .query_row(
            "SELECT outcome,why FROM housekeeping_log_v1 WHERE unit=?1 ORDER BY seq DESC LIMIT 1",
            [unit],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if latest
        .as_ref()
        .is_some_and(|(was, said)| was == outcome && said == why)
    {
        return Ok(());
    }
    db.execute(
        "INSERT INTO housekeeping_log_v1(unit,kind,outcome,why,bytes,at_ms) VALUES(?1,?2,?3,?4,?5,?6)",
        params![unit, kind, outcome, why, bytes.map(|bytes| bytes as i64), now_ms],
    )?;
    Ok(())
}

type FreeSpace = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

pub struct Housekeeping {
    store: StateStore,
    root: PathBuf,
    projects: Arc<ProjectService>,
    tasks: Arc<TaskService>,
    archive: Archive,
    redis: Option<Redis>,
    floor_bytes: u64,
    free_space: FreeSpace,
}

impl Housekeeping {
    pub fn new(
        store: StateStore,
        root: &Path,
        projects: Arc<ProjectService>,
        tasks: Arc<TaskService>,
        floor_bytes: u64,
    ) -> Self {
        Self {
            archive: Archive::new(store.clone(), root),
            store,
            root: root.to_path_buf(),
            projects,
            tasks,
            redis: Redis::configured(),
            floor_bytes,
            free_space: Arc::new(free_bytes_at),
        }
    }

    pub fn reading_free_space_with(
        mut self,
        read: impl Fn(&Path) -> Option<u64> + Send + Sync + 'static,
    ) -> Self {
        self.free_space = Arc::new(read);
        self
    }

    pub async fn apply_limit(&self) -> Result<(), HousekeepingError> {
        self.store
            .call(|db, clock| pass_soon(db, clock.now_ms()))
            .await?;
        Ok(())
    }

    pub fn archive(&self) -> &Archive {
        &self.archive
    }

    pub async fn clear(&self, operation_id: &str) -> Result<(), HousekeepingError> {
        validate_id(operation_id).map_err(|error| HousekeepingError::Invalid(error.to_string()))?;
        let operation_id = operation_id.to_owned();
        self.store
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let inserted = tx.execute(
                    "INSERT OR IGNORE INTO storage_clears_v1(operation_id,requested_at_ms) VALUES(?1,?2)",
                    params![operation_id, clock.now_ms()],
                )?;
                if inserted == 1 {
                    pass_soon(&tx, clock.now_ms())?;
                }
                tx.commit()?;
                Ok(())
            })
            .await?;
        Ok(())
    }

    pub async fn tick(&self, now_ms: i64) -> Result<(), HousekeepingError> {
        let root = self.root.clone();
        let is_redis_configured = self.redis.is_some();
        let loaded = self.store.call(|db, _| load_state(db)).await?;
        let is_disk_wanted = loaded.phase == Phase::Limit
            || (now_ms < loaded.next_due_ms && may_begin_early(&loaded, now_ms));
        let free_bytes = if is_disk_wanted {
            let (root, read) = (root.clone(), self.free_space.clone());
            tokio::task::spawn_blocking(move || read(&root)).await?
        } else {
            None
        };
        let disk = Disk {
            free_bytes,
            floor_bytes: self.floor_bytes,
        };
        let (state, policy, observed) = self
            .store
            .call(move |db, _| {
                let state = load_state(db)?;
                let policy = match retention::current(db) {
                    Ok(policy) => policy,
                    Err(error) => return Ok(Err(error)),
                };
                let observed = observe(
                    db,
                    &root,
                    &state,
                    &policy,
                    disk,
                    is_redis_configured,
                    now_ms,
                )?;
                Ok(Ok((state, policy, observed)))
            })
            .await??;
        let action = next(&state, &observed, &policy, now_ms);
        if action == Action::Wait {
            self.store.upkeep(false).await?;
            return Ok(());
        }
        if let Action::Remove { unit, .. } = &action {
            let mut intention = state.clone();
            intention.unit = Some(unit.clone());
            self.store
                .call(move |db, _| save_state(db, &intention))
                .await?;
        }
        let outcome = self.perform(&action, now_ms).await?;
        let after = apply(&state, &action, &outcome, now_ms);
        let is_pass_over = state.phase != Phase::Idle && after.phase == Phase::Idle;
        self.store
            .call(move |db, _| {
                let tx = db.transaction()?;
                record(&tx, &state, &action, &outcome, now_ms)?;
                save_state(&tx, &after)?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        self.store.upkeep(is_pass_over).await?;
        Ok(())
    }

    async fn perform(&self, action: &Action, now_ms: i64) -> Result<Outcome, HousekeepingError> {
        let root = self.root.clone();
        Ok(match action {
            Action::Remove {
                unit,
                kind: UnitKind::Worktrees,
                ..
            } => self.clean_worktree(unit).await?,
            Action::Remove { unit, .. } => {
                let unit = unit.clone();
                refused_on_error(
                    tokio::task::spawn_blocking(move || move_to_trash(&root, &unit)).await?,
                )
            }
            Action::Purge { unit } => {
                let trashed = format!("{TRASH}/{}", trash_name(unit));
                let shutdown = self.store.shutdown.clone();
                refused_on_error(
                    tokio::task::spawn_blocking(move || purge_until(&root, &trashed, &shutdown))
                        .await?,
                )
            }
            Action::Archive { cursor } => match self.archive.step(cursor.clone(), now_ms).await {
                Ok(Step::Working) => Outcome::More,
                Ok(Step::Examined(cursor)) => Outcome::Cursor(cursor),
                Ok(Step::Held { cursor, unit, why }) => Outcome::Held { unit, why, cursor },
                Ok(Step::Finished) => Outcome::Done,
                Err(error) => Outcome::Refused(error.to_string()),
            },
            Action::Redis { cursor } => match &self.redis {
                Some(redis) => match redis.expire_strays(cursor.as_deref()).await {
                    Ok(Some(next)) => Outcome::Cursor(next),
                    Ok(None) => Outcome::Done,
                    Err(error) => Outcome::Refused(error.to_string()),
                },
                None => Outcome::Done,
            },
            Action::Begin => {
                self.store
                    .call(move |db, _| {
                        db.execute(
                            "DELETE FROM housekeeping_log_v1 WHERE seq IN (SELECT seq FROM housekeeping_log_v1 WHERE at_ms<?1 ORDER BY at_ms LIMIT ?2)",
                            params![now_ms - LOG_DAYS * DAY_MS, ROWS_PER_ACTION],
                        )?;
                        Ok(())
                    })
                    .await?;
                Outcome::Done
            }
            Action::Wait
            | Action::Finish { .. }
            | Action::Hold { .. }
            | Action::Skip { .. }
            | Action::Recheck
            | Action::NextPhase => Outcome::Done,
        })
    }

    async fn clean_worktree(&self, unit: &str) -> Result<Outcome, HousekeepingError> {
        let path = self.root.join(unit);
        let worktree = self.store.call(move |db, _| worktree_of(db, &path)).await?;
        let Some(worktree) = worktree else {
            return Ok(Outcome::Refused("no quest owns this worktree".into()));
        };
        match self
            .tasks
            .cleanup_hold(&worktree.task_id, &DEPENDENCY_FOLDERS)
            .await
        {
            Ok(None) => {}
            Ok(Some(hold)) => return Ok(Outcome::Refused(hold.to_string())),
            Err(error) => return Ok(Outcome::Refused(error.to_string())),
        }
        let ignored = match self
            .projects
            .ignored_folders(
                &worktree.project_id,
                &worktree.worktree_id,
                &DEPENDENCY_FOLDERS,
            )
            .await
        {
            Ok(ignored) => ignored,
            Err(error) => return Ok(Outcome::Refused(error.to_string())),
        };
        for folder in ignored {
            let inside = format!("{unit}/{folder}");
            let root = self.root.clone();
            let shutdown = self.store.shutdown.clone();
            match refused_on_error(
                tokio::task::spawn_blocking(move || purge_until(&root, &inside, &shutdown)).await?,
            ) {
                Outcome::Done => {}
                other => return Ok(other),
            }
        }
        Ok(match self.tasks.cleanup(&worktree.task_id, None).await {
            Ok(record) if record.cleanup == CleanupState::Removed => Outcome::Done,
            Ok(_) => Outcome::Refused(
                "git kept the worktree: it has changes or commits the project does not hold".into(),
            ),
            Err(error) => Outcome::Refused(error.to_string()),
        })
    }
}

fn refused_on_error(result: std::io::Result<Outcome>) -> Outcome {
    result.unwrap_or_else(|error| {
        Outcome::Refused(format!("the folder could not be removed: {error}"))
    })
}

#[derive(Clone, Copy, Debug)]
struct Disk {
    free_bytes: Option<u64>,
    floor_bytes: u64,
}

impl Disk {
    fn shortfall(self) -> u64 {
        self.free_bytes.map_or(0, |free| {
            self.floor_bytes
                .saturating_mul(WARN_FLOOR_MULTIPLE)
                .saturating_sub(free)
        })
    }
}

fn observe(
    db: &Connection,
    root: &Path,
    state: &State,
    policy: &Policy,
    disk: Disk,
    is_redis_configured: bool,
    now_ms: i64,
) -> crate::state::Result<Observed> {
    let mut observed = Observed {
        is_redis_configured,
        disk_shortfall: disk.shortfall(),
        ..Observed::default()
    };
    let kind = match (state.phase, state.phase.kind()) {
        (Phase::Limit, _) => None,
        (_, Some(kind)) => Some(kind),
        (_, None) => return Ok(observed),
    };
    if let Some(unit) = &state.unit {
        let progress = if kind != Some(UnitKind::Worktrees)
            && exists(root, &format!("{TRASH}/{}", trash_name(unit)))?
        {
            Progress::Trashed
        } else if exists(root, unit)? {
            Progress::Live
        } else {
            Progress::Gone
        };
        observed.progress = Some(progress);
        return Ok(observed);
    }
    let known = Known::load(db, root)?;
    if state.phase == Phase::Limit {
        let bytes = regenerable_bytes(db, root, &known, policy, now_ms)?;
        let over = bytes_to_get_under_limit(bytes, policy.regenerable_limit_bytes);
        observed.bytes_to_free = over.max(disk.shortfall());
        if observed.bytes_to_free == 0 {
            return Ok(observed);
        }
    }
    if let Some(unit) = next_unit(db, kind, state.cursor.as_deref())? {
        let judgement = if exists(root, &unit.path)? {
            judge(db, root, &known, &unit)?
        } else {
            None
        };
        observed.candidate = Some(Candidate {
            cursor: cursor_of(&unit),
            kind: unit.kind,
            unit: unit.path,
            judgement,
        });
    }
    Ok(observed)
}

fn record(
    db: &Connection,
    state: &State,
    action: &Action,
    outcome: &Outcome,
    now_ms: i64,
) -> crate::state::Result<()> {
    let kind = match (state.phase.kind(), action) {
        (Some(kind), _) => Some(kind),
        (None, Action::Hold { unit, .. } | Action::Purge { unit } | Action::Finish { unit })
            if state.phase == Phase::Limit =>
        {
            unit_named(db, unit)?.map(|found| found.kind)
        }
        (None, _) => None,
    };
    let why_removed = |kind: UnitKind| {
        if state.phase == Phase::Limit {
            OVER_THE_LIMIT
        } else {
            why_removed(kind)
        }
    };
    match (action, outcome, kind) {
        (Action::Hold { unit, why, .. }, _, Some(kind)) => {
            log(db, unit, kind.name(), "held", why, None, now_ms)
        }
        (Action::Remove { unit, kind, .. }, Outcome::Refused(why), _) => {
            log(db, unit, kind.name(), "held", why, None, now_ms)
        }
        (Action::Purge { unit }, Outcome::Refused(why), Some(kind)) => {
            log(db, unit, kind.name(), "held", why, None, now_ms)
        }
        (Action::Archive { .. }, Outcome::Held { unit, why, .. }, _) => log(
            db,
            unit,
            unit.split('/').next().unwrap_or("tasks"),
            "held",
            why,
            None,
            now_ms,
        ),
        (
            Action::Remove {
                unit,
                kind: UnitKind::Worktrees,
                ..
            },
            Outcome::Done,
            _,
        )
        | (Action::Finish { unit }, _, Some(_)) => {
            let removed = unit_named(db, unit)?;
            let kind = removed
                .as_ref()
                .map_or(kind.map_or("unknown", UnitKind::name), |found| {
                    found.kind.name()
                });
            let why = removed
                .as_ref()
                .map_or("removed", |found| why_removed(found.kind));
            log(
                db,
                unit,
                kind,
                "removed",
                why,
                removed.as_ref().map(|found| found.bytes),
                now_ms,
            )?;
            if let Some(found) = &removed
                && found.kind == UnitKind::AgentVersions
                && let ["agents", agent, version] = found.path.split('/').collect::<Vec<_>>()[..]
            {
                db.execute(
                    "DELETE FROM agent_installs WHERE agent_id=?1 AND version=?2",
                    params![agent, version],
                )?;
            }
            db.execute("DELETE FROM storage_units_v1 WHERE unit=?1", [unit])?;
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    const NOW: i64 = 100 * DAY_MS;
    const ENTRIES: u32 = 5;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Wanted {
        Removed,
        Held,
        Kept,
    }

    #[derive(Clone, Debug)]
    struct Thing {
        kind: UnitKind,
        wanted: Wanted,
        entries: u32,
    }

    #[derive(Clone, Debug)]
    struct World {
        live: BTreeMap<String, Thing>,
        trash: BTreeMap<String, u32>,
        removed: BTreeSet<String>,
        held: BTreeSet<String>,
        saved: State,
    }

    fn judgement(wanted: Wanted) -> Option<Judgement> {
        match wanted {
            Wanted::Removed => Some(Judgement {
                facts: Facts::settled(0),
                protected_because: None,
            }),
            Wanted::Held => Some(Judgement {
                facts: Facts {
                    is_unlanded_or_dirty: true,
                    ..Facts::settled(0)
                },
                protected_because: Some("its work has not landed"),
            }),
            Wanted::Kept => None,
        }
    }

    fn world() -> World {
        let mut live = BTreeMap::new();
        for (path, kind, wanted) in [
            ("agents/a/.staging-1", UnitKind::Leftovers, Wanted::Removed),
            ("speech-tmp/s", UnitKind::Leftovers, Wanted::Removed),
            ("shipping/n.md", UnitKind::Leftovers, Wanted::Kept),
            ("agents/a/1.0", UnitKind::AgentVersions, Wanted::Removed),
            ("agents/a/2.0", UnitKind::AgentVersions, Wanted::Held),
            ("worktrees/p/landed", UnitKind::Worktrees, Wanted::Removed),
            ("worktrees/p/unlanded", UnitKind::Worktrees, Wanted::Held),
            ("worktrees/p/dirty", UnitKind::Worktrees, Wanted::Held),
        ] {
            live.insert(
                path.to_owned(),
                Thing {
                    kind,
                    wanted,
                    entries: ENTRIES,
                },
            );
        }
        World {
            live,
            trash: BTreeMap::new(),
            removed: BTreeSet::new(),
            held: BTreeSet::new(),
            saved: State {
                phase: Phase::Idle,
                unit: None,
                cursor: None,
                next_due_ms: 0,
            },
        }
    }

    fn observe(world: &World, state: &State) -> Observed {
        let mut observed = Observed::default();
        let Some(kind) = state.phase.kind() else {
            return observed;
        };
        if let Some(unit) = &state.unit {
            observed.progress = Some(if world.trash.contains_key(unit) {
                Progress::Trashed
            } else if world.live.contains_key(unit) {
                Progress::Live
            } else {
                Progress::Gone
            });
            return observed;
        }
        observed.candidate = world
            .live
            .iter()
            .filter(|(path, thing)| {
                thing.kind == kind && state.cursor.as_ref().is_none_or(|cursor| *path > cursor)
            })
            .map(|(path, thing)| Candidate {
                unit: path.clone(),
                kind: thing.kind,
                cursor: path.clone(),
                judgement: judgement(thing.wanted),
            })
            .next();
        observed
    }

    fn perform(world: &mut World, action: &Action) -> Outcome {
        match action {
            Action::Remove {
                unit,
                kind: UnitKind::Worktrees,
                ..
            } => {
                let thing = world.live.get_mut(unit).unwrap();
                assert_eq!(thing.wanted, Wanted::Removed, "{unit} is protected");
                if thing.entries > 2 {
                    thing.entries -= 2;
                    Outcome::More
                } else {
                    world.live.remove(unit);
                    Outcome::Done
                }
            }
            Action::Remove { unit, .. } => {
                let thing = world.live.remove(unit).unwrap();
                assert_eq!(thing.wanted, Wanted::Removed, "{unit} is protected");
                world.trash.insert(unit.clone(), thing.entries);
                Outcome::Done
            }
            Action::Purge { unit } => {
                let left = world.trash.get_mut(unit).unwrap();
                if *left > 2 {
                    *left -= 2;
                    Outcome::More
                } else {
                    world.trash.remove(unit);
                    Outcome::Done
                }
            }
            _ => Outcome::Done,
        }
    }

    fn persist(world: &mut World, action: &Action, outcome: &Outcome) {
        match (action, outcome) {
            (Action::Hold { unit, .. }, _) => {
                world.held.insert(unit.clone());
            }
            (
                Action::Remove {
                    unit,
                    kind: UnitKind::Worktrees,
                    ..
                },
                Outcome::Done,
            )
            | (Action::Finish { unit }, _) => {
                world.removed.insert(unit.clone());
            }
            _ => {}
        }
    }

    fn run(stops: &BTreeSet<usize>, is_after_effect: bool) -> (World, usize) {
        let mut world = world();
        let policy = retention::seed().unwrap();
        let mut actions = 0;
        let mut state = world.saved.clone();
        loop {
            let observed = observe(&world, &state);
            let action = next(&state, &observed, &policy, NOW);
            if action == Action::Wait {
                return (world, actions);
            }
            actions += 1;
            assert!(actions < 500, "the pass does not converge");
            if let Action::Remove { unit, .. } = &action {
                let mut intention = state.clone();
                intention.unit = Some(unit.clone());
                world.saved = intention;
            }
            if stops.contains(&actions) && !is_after_effect {
                state = world.saved.clone();
                continue;
            }
            let outcome = perform(&mut world, &action);
            if stops.contains(&actions) {
                state = world.saved.clone();
                continue;
            }
            let after = apply(&state, &action, &outcome, NOW);
            persist(&mut world, &action, &outcome);
            world.saved = after.clone();
            state = after;
        }
    }

    type Settled = (Vec<String>, Vec<String>, BTreeSet<String>, BTreeSet<String>);

    fn settled(world: &World) -> Settled {
        (
            world.live.keys().cloned().collect(),
            world.trash.keys().cloned().collect(),
            world.removed.clone(),
            world.held.clone(),
        )
    }

    #[test]
    fn every_bounded_sequence_with_a_stop_between_actions_converges() {
        let (unstopped, length) = run(&BTreeSet::new(), false);
        let expected = settled(&unstopped);
        let kept: BTreeSet<&str> = [
            "shipping/n.md",
            "agents/a/2.0",
            "worktrees/p/dirty",
            "worktrees/p/unlanded",
        ]
        .into();
        assert_eq!(
            expected
                .0
                .iter()
                .map(String::as_str)
                .collect::<BTreeSet<_>>(),
            kept
        );
        assert!(expected.1.is_empty());
        assert_eq!(expected.2.len(), 4, "{expected:?}");
        assert_eq!(expected.3.len(), 3, "{expected:?}");

        for is_after_effect in [false, true] {
            for first in 1..=length {
                for second in [None, Some(first + 1), Some(first + 3)] {
                    let stops: BTreeSet<usize> = std::iter::once(first).chain(second).collect();

                    let (stopped, _) = run(&stops, is_after_effect);

                    assert_eq!(
                        settled(&stopped),
                        expected,
                        "stops {stops:?} after the effect {is_after_effect}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_unit_that_became_protected_after_its_intention_is_rechecked_and_never_removed() {
        let policy = retention::seed().unwrap();
        let state = State {
            phase: Phase::AgentVersions,
            unit: Some("agents/a/1.0".into()),
            cursor: None,
            next_due_ms: 0,
        };
        let live = Observed {
            progress: Some(Progress::Live),
            ..Observed::default()
        };
        let rechecked = apply(
            &state,
            &next(&state, &live, &policy, NOW),
            &Outcome::Done,
            NOW,
        );
        let protected = Observed {
            candidate: Some(Candidate {
                unit: "agents/a/1.0".into(),
                kind: UnitKind::AgentVersions,
                cursor: "agents/a/1.0".into(),
                judgement: judgement(Wanted::Held),
            }),
            ..Observed::default()
        };

        let action = next(&rechecked, &protected, &policy, NOW);

        assert_eq!(rechecked.unit, None);
        assert!(matches!(action, Action::Hold { .. }), "{action:?}");
    }

    fn limit_pass(
        units: &[(&str, UnitKind, u64, Wanted)],
        limit: u64,
    ) -> (Vec<String>, Vec<String>) {
        let mut policy = retention::seed().unwrap();
        policy.regenerable_limit_bytes = limit;
        let mut live: Vec<(String, UnitKind, u64, Wanted)> = units
            .iter()
            .map(|(path, kind, bytes, wanted)| ((*path).to_owned(), *kind, *bytes, *wanted))
            .collect();
        let (mut trash, mut removed, mut held) = (Vec::new(), Vec::new(), Vec::new());
        let mut state = State {
            phase: Phase::Limit,
            unit: None,
            cursor: None,
            next_due_ms: 0,
        };
        for _ in 0..100 {
            let mut observed = Observed::default();
            match &state.unit {
                Some(unit) => {
                    observed.progress = Some(if trash.contains(unit) {
                        Progress::Trashed
                    } else if live.iter().any(|(path, ..)| path == unit) {
                        Progress::Live
                    } else {
                        Progress::Gone
                    });
                }
                None => {
                    let regenerable: u64 = live
                        .iter()
                        .filter(|(_, kind, _, wanted)| {
                            judgement(*wanted).is_some_and(|judgement| {
                                limit_verdict(*kind, &judgement, &policy, NOW) == Verdict::Remove
                            })
                        })
                        .map(|(_, _, bytes, _)| bytes)
                        .sum();
                    observed.bytes_to_free = bytes_to_get_under_limit(regenerable, limit);
                    observed.candidate = live
                        .iter()
                        .find(|(path, ..)| state.cursor.as_ref().is_none_or(|cursor| path > cursor))
                        .map(|(path, kind, _, wanted)| Candidate {
                            unit: path.clone(),
                            kind: *kind,
                            cursor: path.clone(),
                            judgement: judgement(*wanted).map(|judgement| Judgement {
                                facts: Facts {
                                    settled_at_ms: NOW,
                                    ..judgement.facts
                                },
                                ..judgement
                            }),
                        });
                }
            }
            let action = next(&state, &observed, &policy, NOW);
            let outcome = match &action {
                Action::NextPhase => return (removed, held),
                Action::Remove { unit, .. } => {
                    live.retain(|(path, ..)| path != unit);
                    trash.push(unit.clone());
                    Outcome::Done
                }
                Action::Purge { unit } => {
                    trash.retain(|path| path != unit);
                    Outcome::Done
                }
                Action::Finish { unit } => {
                    removed.push(unit.clone());
                    Outcome::Done
                }
                Action::Hold { unit, .. } => {
                    held.push(unit.clone());
                    Outcome::Done
                }
                _ => Outcome::Done,
            };
            state = apply(&state, &action, &outcome, NOW);
        }
        panic!("the limit phase does not converge");
    }

    #[test]
    fn over_the_limit_the_oldest_rebuildable_units_go_first_until_under_and_protected_ones_never() {
        const GB: u64 = 1_000_000_000;
        let (leftover, version, worktree) = (
            UnitKind::Leftovers,
            UnitKind::AgentVersions,
            UnitKind::Worktrees,
        );
        for (case, units, limit, expected_removed, expected_held) in [
            (
                "under the limit nothing goes, however old",
                vec![("1-old", leftover, 3 * GB, Wanted::Removed)],
                4 * GB,
                vec![],
                vec![],
            ),
            (
                "over the limit the oldest go first until under",
                vec![
                    ("1-oldest", version, 2 * GB, Wanted::Removed),
                    ("2-older", leftover, 2 * GB, Wanted::Removed),
                    ("3-newest", leftover, 2 * GB, Wanted::Removed),
                ],
                3 * GB,
                vec!["1-oldest", "2-older"],
                vec![],
            ),
            (
                "unlanded and protected work never goes, even oldest and over",
                vec![
                    ("1-unlanded", worktree, 4 * GB, Wanted::Held),
                    ("2-protected", version, 2 * GB, Wanted::Held),
                    ("3-kept", leftover, 2 * GB, Wanted::Kept),
                    ("4-young", leftover, GB, Wanted::Removed),
                    ("5-younger", leftover, GB, Wanted::Removed),
                ],
                GB,
                vec!["4-young", "5-younger"],
                vec!["1-unlanded", "2-protected"],
            ),
            (
                "unlanded work far over the limit clears nothing while rebuildable data is under it",
                vec![
                    ("1-unlanded", worktree, 40 * GB, Wanted::Held),
                    ("2-protected", version, 20 * GB, Wanted::Held),
                    ("3-old", leftover, GB, Wanted::Removed),
                    ("4-young", leftover, GB, Wanted::Removed),
                ],
                4 * GB,
                vec![],
                vec![],
            ),
        ] {
            let (removed, held) = limit_pass(&units, limit);

            assert_eq!(removed, expected_removed, "{case}");
            assert_eq!(held, expected_held, "{case}");
        }
    }

    #[test]
    fn an_idle_pass_begins_early_when_the_disk_falls_short_but_not_soon_after_the_last_pass_ended()
    {
        let policy = retention::seed().unwrap();
        let ended = NOW;
        let idle = State {
            phase: Phase::Idle,
            unit: None,
            cursor: None,
            next_due_ms: ended + PASS_EVERY_MS,
        };
        for (case, disk_shortfall, now_ms, expected) in [
            (
                "short on disk past the gap begins",
                1,
                ended + EARLY_PASS_GAP_MS,
                Action::Begin,
            ),
            (
                "short on disk an hour later begins",
                400,
                ended + 60 * 60 * 1000,
                Action::Begin,
            ),
            (
                "short on disk within the gap waits",
                400,
                ended + EARLY_PASS_GAP_MS - 1,
                Action::Wait,
            ),
            (
                "short on disk right after the pass waits",
                400,
                ended,
                Action::Wait,
            ),
            (
                "a comfortable disk waits until due",
                0,
                ended + PASS_EVERY_MS - 1,
                Action::Wait,
            ),
            (
                "a comfortable disk begins when due",
                0,
                ended + PASS_EVERY_MS,
                Action::Begin,
            ),
        ] {
            let observed = Observed {
                disk_shortfall,
                ..Observed::default()
            };

            assert_eq!(next(&idle, &observed, &policy, now_ms), expected, "{case}");
        }
    }

    #[test]
    fn the_disk_falls_short_only_below_the_level_at_which_goblins_warns() {
        for (free_bytes, expected) in [
            (None, 0),
            (Some(0), 400),
            (Some(150), 250),
            (Some(400), 0),
            (Some(10_000), 0),
        ] {
            let disk = Disk {
                free_bytes,
                floor_bytes: 100,
            };

            assert_eq!(disk.shortfall(), expected, "{free_bytes:?}");
        }
    }

    fn verdict_of(db: &Connection, root: &Path, unit: &Unit) -> Verdict {
        let known = Known::load(db, root).unwrap();
        let policy = retention::seed().unwrap();
        judge(db, root, &known, unit)
            .unwrap()
            .map_or(Verdict::Keep, |judgement| {
                verdict(unit.kind, &judgement, &policy, NOW)
            })
    }

    fn task(db: &Connection, root: &Path, id: &str, state: &str, follow_ups: &[&str]) {
        let stored = serde_json::json!({"record": {
            "state": state,
            "cleanup": "retained",
            "updated_at_ms": 0,
            "follow_ups": follow_ups,
            "worktree": {"id": id, "project_id": "shop", "path": root.join("worktrees/shop").join(id)},
        }});
        db.execute(
            "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2)",
            params![id, stored.to_string()],
        )
        .unwrap();
    }

    fn landed(db: &Connection, id: &str, position: i64) {
        db.execute(
            "INSERT INTO merge_train_v1(id,project_id,position,task_id,state,data) VALUES(?1,'shop',?2,?1,'landed','{}')",
            params![id, position],
        )
        .unwrap();
    }

    fn worktree(id: &str) -> Unit {
        Unit {
            path: format!("worktrees/shop/{id}"),
            kind: UnitKind::Worktrees,
            project_id: "shop".into(),
            bytes: 1,
            files: 1,
            modified_at_ms: 0,
        }
    }

    #[tokio::test]
    async fn only_a_landed_settled_worktree_no_open_quest_needs_is_judged_removable() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_path_buf();
        let store = StateStore::open(root.join("state.sqlite3")).unwrap();

        let verdicts = store
            .call(move |db, _| {
                task(db, &root, "landed", "ready", &[]);
                landed(db, "landed", 1);
                task(db, &root, "unlanded", "ready", &[]);
                task(db, &root, "open", "implementing", &[]);
                landed(db, "open", 2);
                task(db, &root, "uncertain", "uncertain", &[]);
                landed(db, "uncertain", 3);
                task(db, &root, "followed", "ready", &[]);
                landed(db, "followed", 4);
                task(db, &root, "follower", "planning", &["followed"]);
                Ok([
                    "landed",
                    "unlanded",
                    "open",
                    "uncertain",
                    "followed",
                    "owned-by-no-quest",
                ]
                .map(|id| (id, verdict_of(db, &root, &worktree(id)))))
            })
            .await
            .unwrap();

        assert_eq!(
            verdicts,
            [
                ("landed", Verdict::Remove),
                ("unlanded", Verdict::Hold("its work has not landed")),
                ("open", Verdict::Hold("its quest is still open")),
                (
                    "uncertain",
                    Verdict::Hold("an operation on its quest has an uncertain outcome")
                ),
                ("followed", Verdict::Hold("an open quest follows its quest")),
                ("owned-by-no-quest", Verdict::Keep),
            ]
        );
    }

    #[tokio::test]
    async fn an_agent_version_that_runs_ran_or_is_tried_is_never_judged_removable() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_path_buf();
        let store = StateStore::open(root.join("state.sqlite3")).unwrap();

        let verdicts = store
            .call(move |db, _| {
                db.execute(
                    "INSERT INTO agent_status(agent_id,record) VALUES('a',?1)",
                    [serde_json::json!({"version": "4", "previous_version": "3", "candidate": {"version": "5"}}).to_string()],
                )?;
                for version in ["1", "2", "3", "4", "5"] {
                    db.execute(
                        "INSERT INTO agent_installs(agent_id,version,record) VALUES('a',?1,?2)",
                        params![version, serde_json::json!({"state": "installed", "started_at_ms": 0, "finished_at_ms": 0}).to_string()],
                    )?;
                }
                Ok(["1", "2", "3", "4", "5"].map(|version| {
                    let unit = Unit {
                        path: format!("agents/a/{version}"),
                        kind: UnitKind::AgentVersions,
                        project_id: String::new(),
                        bytes: 1,
                        files: 1,
                        modified_at_ms: 0,
                    };
                    (version, verdict_of(db, &root, &unit))
                }))
            })
            .await
            .unwrap();

        let kept = Verdict::Keep;
        assert_eq!(
            verdicts,
            [
                ("1", Verdict::Remove),
                ("2", Verdict::Remove),
                ("3", kept),
                ("4", kept),
                ("5", kept),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_purge_follows_no_link_in_its_path_and_none_below_it() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let state = root.path();
        std::fs::create_dir_all(state.join("kept/unit")).unwrap();
        std::fs::write(state.join("kept/unit/only-copy"), "kept").unwrap();
        std::fs::write(outside.path().join("only-copy"), "kept").unwrap();
        std::fs::create_dir_all(state.join("trash/unit")).unwrap();
        std::os::unix::fs::symlink("kept", state.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.path(), state.join("trash/unit/out")).unwrap();

        let through = purge(state, "link/unit");
        let up = purge(state, "trash/../kept");
        let below = purge(state, "trash/unit").unwrap();

        assert!(through.is_err(), "{through:?}");
        assert!(up.is_err(), "{up:?}");
        assert_eq!(below, Outcome::Done);
        assert!(state.join("kept/unit/only-copy").exists());
        assert!(outside.path().join("only-copy").exists());
    }

    fn tree(root: &Path, files: usize, bytes: usize) {
        let mut folder = root.to_path_buf();
        for index in 0..files {
            if index % 50 == 0 {
                folder = folder.join(format!("level-{index}"));
                std::fs::create_dir_all(&folder).unwrap();
            }
            std::fs::write(folder.join(format!("{index}")), vec![1u8; bytes]).unwrap();
        }
    }

    fn count(root: &Path) -> usize {
        match std::fs::symlink_metadata(root) {
            Err(_) => 0,
            Ok(metadata) if metadata.is_dir() => {
                1 + std::fs::read_dir(root)
                    .unwrap()
                    .map(|entry| count(&entry.unwrap().path()))
                    .sum::<usize>()
            }
            Ok(_) => 1,
        }
    }

    #[test]
    fn cancelled_purge_leaves_the_next_unit_for_restart() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("kept");
        std::fs::write(&file, "kept").unwrap();
        let shutdown = tokio_util::sync::CancellationToken::new();
        shutdown.cancel();

        let outcome = purge_until(root.path(), "kept", &shutdown).unwrap();

        assert_eq!(outcome, Outcome::More);
        assert!(file.exists());
    }

    #[test]
    fn purge_removes_at_most_two_thousand_entries_or_eight_mebibytes_an_action() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().canonicalize().unwrap();
        tree(&state.join("many"), 4_500, 1);
        tree(&state.join("large"), 6, 3 * 1024 * 1024);

        let mut actions = 0;
        while purge(&state, "many").unwrap() == Outcome::More {
            actions += 1;
            assert!(count(&state.join("many")) > 0);
        }
        let before_large = count(&state.join("large"));
        let first = purge(&state, "large").unwrap();
        let after_first = count(&state.join("large"));

        assert_eq!(actions, 2);
        assert!(!state.join("many").exists());
        assert_eq!(first, Outcome::More);
        assert_eq!(before_large - after_first, 3);
    }

    #[test]
    fn purge_removes_a_link_and_never_what_it_points_to() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let state = root.path().canonicalize().unwrap();
        std::fs::write(outside.path().join("kept"), "owner's file").unwrap();
        std::fs::create_dir_all(state.join("worktrees/p/w/node_modules/pkg")).unwrap();
        std::os::unix::fs::symlink(
            outside.path(),
            state.join("worktrees/p/w/node_modules/pkg/escape"),
        )
        .unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("kept"),
            state.join("worktrees/p/w/node_modules/file-link"),
        )
        .unwrap();
        std::os::unix::fs::symlink(outside.path(), state.join("worktrees/p/linked")).unwrap();

        let inside = purge(&state, "worktrees/p/w/node_modules").unwrap();
        let through_a_link = purge(&state, "worktrees/p/linked/kept");
        let the_link_itself = purge(&state, "worktrees/p/linked").unwrap();

        assert_eq!(inside, Outcome::Done);
        assert!(!state.join("worktrees/p/w/node_modules").exists());
        assert!(through_a_link.is_err(), "{through_a_link:?}");
        assert_eq!(the_link_itself, Outcome::Done);
        assert!(std::fs::symlink_metadata(state.join("worktrees/p/linked")).is_err());
        assert_eq!(
            std::fs::read_to_string(outside.path().join("kept")).unwrap(),
            "owner's file"
        );
    }

    #[test]
    fn a_previously_queued_cleanup_cannot_move_a_sealed_product() {
        let state = tempfile::tempdir().unwrap();
        let file = "gates/project/products/session/dist/.write-data";
        let path = state.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "built").unwrap();

        let outcome = move_to_trash(state.path(), file).unwrap();

        assert!(matches!(outcome, Outcome::Refused(_)));
        assert!(path.exists());
    }

    #[test]
    fn only_a_plain_path_inside_the_state_folder_can_be_moved_or_purged() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let state = root.path().canonicalize().unwrap();
        std::fs::write(outside.path().join("kept"), "owner's file").unwrap();
        let name = outside.path().file_name().unwrap().to_str().unwrap();

        for relative in [
            "",
            "/etc",
            "../outside",
            &format!("../{name}/kept"),
            "agents/../../x",
        ] {
            let moved = move_to_trash(&state, relative);
            let purged = purge(&state, relative);

            assert!(moved.is_err(), "{relative}: {moved:?}");
            assert!(purged.is_err(), "{relative}: {purged:?}");
        }
        assert!(outside.path().join("kept").exists());
    }
}
