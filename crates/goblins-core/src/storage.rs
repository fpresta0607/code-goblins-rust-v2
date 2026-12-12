use crate::{
    resources::{DiskLevel, disk_level, free_bytes_at},
    retention::{self, DAY_MS, Facts, Policy, may_remove},
    state::{Schema, StateError, StateStore},
};
use cap_std::{
    ambient_authority,
    fs::{Dir, Metadata, ReadDir},
};
use rusqlite::{Connection, params};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicI64, Ordering},
    },
};

pub(crate) const SCHEMA: Schema = Schema {
    module: "storage",
    migrations: &["CREATE TABLE IF NOT EXISTS storage_samples_v1(
            day INTEGER NOT NULL,
            kind TEXT NOT NULL,
            project_id TEXT NOT NULL,
            bytes INTEGER NOT NULL CHECK(bytes>=0),
            files INTEGER NOT NULL CHECK(files>=0),
            PRIMARY KEY(day,kind,project_id));
        CREATE TABLE IF NOT EXISTS storage_units_v1(
            unit TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            project_id TEXT NOT NULL,
            bytes INTEGER NOT NULL CHECK(bytes>=0),
            files INTEGER NOT NULL CHECK(files>=0),
            modified_at_ms INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS storage_units_by_kind_v1 ON storage_units_v1(kind,modified_at_ms,unit);
        CREATE TABLE IF NOT EXISTS storage_walk_v1(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            next_due_ms INTEGER NOT NULL,
            measured_at_ms INTEGER,
            unreadable INTEGER NOT NULL);
        INSERT OR IGNORE INTO storage_walk_v1(singleton,next_due_ms,measured_at_ms,unreadable) VALUES(1,0,NULL,0);"],
};

pub const ENTRIES_PER_TICK: usize = 2_000;
pub const WALK_EVERY_MS: i64 = 6 * 60 * 60 * 1000;
const TREND_DAYS: i64 = 30;
const LISTED_PROJECTS: usize = 64;
const LISTED_HELD: usize = 64;
const DATABASE: [&str; 3] = ["state.sqlite3", "state.sqlite3-wal", "state.sqlite3-shm"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageKind {
    Worktrees,
    BuildCaches,
    PackageStores,
    Agents,
    Logs,
    History,
    Other,
}

impl StorageKind {
    const ALL: [StorageKind; 7] = [
        StorageKind::Worktrees,
        StorageKind::BuildCaches,
        StorageKind::PackageStores,
        StorageKind::Agents,
        StorageKind::Logs,
        StorageKind::History,
        StorageKind::Other,
    ];

    fn name(self) -> &'static str {
        match self {
            StorageKind::Worktrees => "worktrees",
            StorageKind::BuildCaches => "build_caches",
            StorageKind::PackageStores => "package_stores",
            StorageKind::Agents => "agents",
            StorageKind::Logs => "logs",
            StorageKind::History => "history",
            StorageKind::Other => "other",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    fn is_regenerable(self) -> bool {
        matches!(
            self,
            StorageKind::BuildCaches | StorageKind::PackageStores | StorageKind::Logs
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum UnitKind {
    Leftovers,
    AgentVersions,
    Worktrees,
}

impl UnitKind {
    const ALL: [UnitKind; 3] = [
        UnitKind::Leftovers,
        UnitKind::AgentVersions,
        UnitKind::Worktrees,
    ];

    pub fn name(self) -> &'static str {
        match self {
            UnitKind::Leftovers => "leftovers",
            UnitKind::AgentVersions => "agent_versions",
            UnitKind::Worktrees => "worktrees",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    pub path: String,
    pub kind: UnitKind,
    pub project_id: String,
    pub bytes: u64,
    pub files: u64,
    pub modified_at_ms: i64,
}

pub fn leftover_unit(relative: &str) -> Option<String> {
    let parts: Vec<&str> = relative.split('/').collect();
    match parts.as_slice() {
        ["agents", agent, staging, ..] if staging.starts_with(".staging-") => {
            Some(format!("agents/{agent}/{staging}"))
        }
        ["agents", registry] if registry.starts_with(".registry-") => Some(relative.to_owned()),
        ["shipping", note] if note.ends_with(".md") => Some(relative.to_owned()),
        ["speech-tmp", scratch, ..] => Some(format!("speech-tmp/{scratch}")),
        ["gates", _, "products" | "product-builds", ..] => None,
        ["worktrees" | "secrets" | "worker-client" | ".trash", ..] | ["agents", _, _, _, ..] => {
            None
        }
        [.., name] if name.starts_with(".write-") => Some(relative.to_owned()),
        _ => None,
    }
}

fn unit_of(relative: &str, installs: &BTreeSet<(String, String)>) -> Option<(UnitKind, String)> {
    if let Some(unit) = leftover_unit(relative) {
        return Some((UnitKind::Leftovers, unit));
    }
    let parts: Vec<&str> = relative.split('/').collect();
    match parts.as_slice() {
        ["worktrees", project, worktree, ..] => Some((
            UnitKind::Worktrees,
            format!("worktrees/{project}/{worktree}"),
        )),
        ["agents", agent, version, ..]
            if installs.contains(&((*agent).to_owned(), (*version).to_owned())) =>
        {
            Some((UnitKind::AgentVersions, format!("agents/{agent}/{version}")))
        }
        _ => None,
    }
}

fn project_of(unit: &str) -> &str {
    match unit.split('/').collect::<Vec<_>>().as_slice() {
        ["worktrees", project, ..] => project,
        _ => "",
    }
}

fn kind_of(relative: &str, unit: Option<UnitKind>) -> (StorageKind, &str) {
    let parts: Vec<&str> = relative.split('/').collect();
    match (unit, parts.as_slice()) {
        (Some(UnitKind::Leftovers), _) => (StorageKind::Other, ""),
        (_, ["worktrees", project, _, folders @ .., _]) => {
            let kind = if folders.contains(&"target") {
                StorageKind::BuildCaches
            } else if folders.contains(&"node_modules") {
                StorageKind::PackageStores
            } else {
                StorageKind::Worktrees
            };
            (kind, project)
        }
        (_, ["worktrees", project, _]) => (StorageKind::Worktrees, project),
        (_, ["worktrees", ..]) => (StorageKind::Worktrees, ""),
        (_, ["agents", ..]) => (StorageKind::Agents, ""),
        (_, ["chats" | "archive", ..]) => (StorageKind::History, ""),
        (_, [name]) if DATABASE.contains(name) => (StorageKind::History, ""),
        (_, [.., name]) if name.ends_with(".log") => (StorageKind::Logs, ""),
        _ => (StorageKind::Other, ""),
    }
}

fn modified_ms(metadata: &Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|modified| {
            modified
                .into_std()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
        })
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or(i64::MAX)
}

fn joined(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tally {
    pub(crate) bytes: u64,
    pub(crate) files: u64,
}

struct Level {
    relative: String,
    entries: ReadDir,
}

pub(crate) struct Walk {
    started_at_ms: i64,
    installs: BTreeSet<(String, String)>,
    stack: Vec<Level>,
    pub(crate) totals: BTreeMap<(StorageKind, String), Tally>,
    pub(crate) units: BTreeMap<String, Unit>,
    unreadable: u64,
}

impl Walk {
    pub(crate) fn start(
        state_dir: &Path,
        installs: BTreeSet<(String, String)>,
        started_at_ms: i64,
    ) -> Self {
        let mut walk = Self {
            started_at_ms,
            installs,
            stack: Vec::new(),
            totals: BTreeMap::new(),
            units: BTreeMap::new(),
            unreadable: 0,
        };
        match Dir::open_ambient_dir(state_dir, ambient_authority()).and_then(|root| root.entries())
        {
            Ok(entries) => walk.stack.push(Level {
                relative: String::new(),
                entries,
            }),
            Err(_) => walk.unreadable += 1,
        }
        walk
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.stack.is_empty()
    }

    pub(crate) fn step(&mut self, mut budget: usize) {
        while budget > 0 {
            let Some(level) = self.stack.last_mut() else {
                return;
            };
            let Some(entry) = level.entries.next() else {
                self.stack.pop();
                continue;
            };
            budget -= 1;
            let Some((relative, entry)) = entry
                .ok()
                .and_then(|entry| Some((entry.file_name().into_string().ok()?, entry)))
                .map(|(name, entry)| (joined(&level.relative, &name), entry))
            else {
                self.unreadable += 1;
                continue;
            };
            let Ok(file_type) = entry.file_type() else {
                self.unreadable += 1;
                continue;
            };
            if !file_type.is_dir() && !file_type.is_file() {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                self.unreadable += 1;
                continue;
            };
            let unit = unit_of(&relative, &self.installs);
            if let Some((kind, path)) = &unit {
                let tally = self.units.entry(path.clone()).or_insert_with(|| Unit {
                    path: path.clone(),
                    kind: *kind,
                    project_id: project_of(path).to_owned(),
                    bytes: 0,
                    files: 0,
                    modified_at_ms: i64::MIN,
                });
                tally.modified_at_ms = tally.modified_at_ms.max(modified_ms(&metadata));
                if file_type.is_file() {
                    tally.bytes = tally.bytes.saturating_add(metadata.len());
                    tally.files += 1;
                }
            }
            if file_type.is_dir() {
                match entry.open_dir().and_then(|dir| dir.entries()) {
                    Ok(entries) => self.stack.push(Level { relative, entries }),
                    Err(_) => self.unreadable += 1,
                }
                continue;
            }
            let (kind, project_id) = kind_of(&relative, unit.map(|(kind, _)| kind));
            let tally = self
                .totals
                .entry((kind, project_id.to_owned()))
                .or_default();
            tally.bytes = tally.bytes.saturating_add(metadata.len());
            tally.files += 1;
        }
    }

    fn record(self, db: &mut Connection, finished_at_ms: i64) -> crate::state::Result<i64> {
        let next_due_ms = self.started_at_ms + WALK_EVERY_MS;
        let day = day_of(self.started_at_ms);
        let tx = db.transaction()?;
        tx.execute(
            "DELETE FROM storage_samples_v1 WHERE day=?1 OR day<=?2",
            params![day, day - TREND_DAYS],
        )?;
        for ((kind, project_id), tally) in &self.totals {
            tx.execute(
                "INSERT INTO storage_samples_v1(day,kind,project_id,bytes,files) VALUES(?1,?2,?3,?4,?5)",
                params![day, kind.name(), project_id, tally.bytes as i64, tally.files as i64],
            )?;
        }
        tx.execute("DELETE FROM storage_units_v1", [])?;
        for unit in self.units.values() {
            tx.execute(
                "INSERT INTO storage_units_v1(unit,kind,project_id,bytes,files,modified_at_ms) VALUES(?1,?2,?3,?4,?5,?6)",
                params![
                    unit.path,
                    unit.kind.name(),
                    unit.project_id,
                    unit.bytes as i64,
                    unit.files as i64,
                    unit.modified_at_ms
                ],
            )?;
        }
        tx.execute(
            "UPDATE storage_walk_v1 SET next_due_ms=?1,measured_at_ms=?2,unreadable=?3 WHERE singleton=1",
            params![next_due_ms, finished_at_ms, self.unreadable as i64],
        )?;
        tx.commit()?;
        Ok(next_due_ms)
    }
}

fn installed(db: &Connection) -> crate::state::Result<BTreeSet<(String, String)>> {
    let mut statement = db.prepare("SELECT agent_id,version FROM agent_installs")?;
    let rows = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<BTreeSet<_>>>()?;
    Ok(rows)
}

pub(crate) fn units(db: &Connection) -> crate::state::Result<Vec<Unit>> {
    let mut statement = db.prepare(
        "SELECT unit,kind,project_id,bytes,files,modified_at_ms FROM storage_units_v1 ORDER BY unit",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(path, kind, project_id, bytes, files, modified_at_ms)| {
            Ok(Unit {
                kind: UnitKind::from_name(&kind).ok_or_else(|| {
                    StateError::InvalidInput(format!("unknown storage unit kind {kind}"))
                })?,
                path,
                project_id,
                bytes: bytes as u64,
                files: files as u64,
                modified_at_ms,
            })
        })
        .collect()
}

struct Install {
    is_installing: bool,
    settled_at_ms: i64,
    newer_of_its_kind: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Judgement {
    pub facts: Facts,
    pub protected_because: Option<&'static str>,
}

pub(crate) struct Known {
    root: PathBuf,
    kept: BTreeSet<(String, String)>,
    installs: BTreeMap<(String, String), Install>,
    busy_agents: BTreeSet<String>,
    programs: Vec<PathBuf>,
}

impl Known {
    pub(crate) fn load(db: &Connection, root: &Path) -> crate::state::Result<Self> {
        let mut statement = db.prepare(
            "SELECT agent_id,json_extract(record,'$.version'),json_extract(record,'$.previous_version'),json_extract(record,'$.candidate.version') FROM agent_status",
        )?;
        let kept = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    [
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ],
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .flat_map(|(agent, versions)| {
                versions
                    .into_iter()
                    .flatten()
                    .map(move |version| (agent.clone(), version))
            })
            .collect();
        let mut statement = db.prepare(
            "SELECT agent_id,version,json_extract(record,'$.state')='installing',COALESCE(json_extract(record,'$.finished_at_ms'),json_extract(record,'$.started_at_ms')) AS settled
             FROM agent_installs ORDER BY agent_id,settled DESC,version",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut installs = BTreeMap::new();
        let mut newer: BTreeMap<String, u32> = BTreeMap::new();
        for (agent, version, is_installing, settled_at_ms) in rows {
            let count = newer.entry(agent.clone()).or_default();
            installs.insert(
                (agent, version),
                Install {
                    is_installing,
                    settled_at_ms,
                    newer_of_its_kind: *count,
                },
            );
            *count += 1;
        }
        let mut statement = db.prepare(
            "SELECT agent_id FROM agent_operations WHERE state IN ('running','uncertain')
             UNION SELECT agent_id FROM agent_installs WHERE json_extract(record,'$.state')='installing'",
        )?;
        let busy_agents = statement
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<BTreeSet<String>>>()?;
        let mut programs = Vec::new();
        for table in ["harness_turns", "harness_takeovers"] {
            let mut statement = db.prepare(&format!(
                "SELECT COALESCE(json_extract(t.stored,'$.program'),json_extract(c.stored,'$.spec.executable'))
                 FROM {table} t JOIN harness_chats c ON c.id=t.chat_id
                 WHERE json_extract(t.stored,'$.record.state') NOT IN ('completed','failed','cancelled')"
            ))?;
            programs.extend(
                statement
                    .query_map([], |row| row.get::<_, Option<String>>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
                    .into_iter()
                    .flatten()
                    .map(PathBuf::from),
            );
        }
        Ok(Self {
            root: root.to_path_buf(),
            kept,
            installs,
            busy_agents,
            programs,
        })
    }

    pub(crate) fn judge(&self, unit: &Unit) -> Option<Judgement> {
        let mut facts = Facts::settled(unit.modified_at_ms);
        let parts: Vec<&str> = unit.path.split('/').collect();
        let protected_because = match (unit.kind, parts.as_slice()) {
            (UnitKind::Leftovers, ["agents", agent, _]) if self.busy_agents.contains(*agent) => {
                facts.is_uncertain = true;
                Some("an install or update of this agent has not settled")
            }
            (UnitKind::Leftovers, _) => None,
            (UnitKind::AgentVersions, ["agents", agent, version]) => {
                let key = ((*agent).to_owned(), (*version).to_owned());
                let folder = self.root.join(&unit.path);
                let is_kept = self.kept.contains(&key);
                let is_running = self
                    .programs
                    .iter()
                    .any(|program| program.starts_with(&folder));
                facts.is_referenced = is_kept || is_running;
                match self.installs.get(&key) {
                    Some(install) => {
                        facts.settled_at_ms = install.settled_at_ms;
                        facts.newer_of_its_kind = install.newer_of_its_kind;
                        facts.is_uncertain =
                            install.is_installing || self.busy_agents.contains(*agent);
                    }
                    None => facts.is_uncertain = true,
                }
                if is_kept {
                    None
                } else if is_running {
                    Some("a turn that has not finished runs it")
                } else if facts.is_uncertain {
                    Some("an install or update of this agent has not settled")
                } else {
                    None
                }
            }
            _ => return None,
        };
        Some(Judgement {
            facts,
            protected_because,
        })
    }
}

pub fn day_of(at_ms: i64) -> i64 {
    at_ms.div_euclid(DAY_MS)
}

#[derive(Clone, Debug, Serialize)]
pub struct KindReport {
    pub kind: StorageKind,
    pub bytes: u64,
    pub is_regenerable: bool,
    pub regenerable_bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProjectReport {
    pub project_id: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct DayReport {
    pub day_ms: i64,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Held {
    pub what: String,
    pub why: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct DiskReport {
    pub free_bytes: Option<u64>,
    pub floor_bytes: u64,
    pub level: DiskLevel,
}

impl DiskReport {
    pub fn at(path: &Path, floor_bytes: u64) -> Self {
        let free_bytes = free_bytes_at(path);
        Self {
            free_bytes,
            floor_bytes,
            level: disk_level(free_bytes, floor_bytes),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct StorageReport {
    pub kinds: Vec<KindReport>,
    pub disk: DiskReport,
    pub other_bytes: u64,
    pub regenerable_limit_bytes: u64,
    pub regenerable_bytes: u64,
    pub held_bytes: u64,
    pub measured_at_ms: i64,
    pub reclaimable_bytes: u64,
    pub projects: Vec<ProjectReport>,
    pub trend: Vec<DayReport>,
    pub held: Vec<Held>,
}

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error(
        "storage has not been measured yet; the first walk of the state folder is still running"
    )]
    NotMeasured,
    #[error(transparent)]
    Retention(#[from] retention::RetentionError),
    #[error(transparent)]
    State(#[from] StateError),
    #[error("the storage walk stopped: {0}")]
    Stopped(#[from] tokio::task::JoinError),
    #[error("the state directory cannot be resolved: {0}")]
    Root(#[from] std::io::Error),
}

impl From<rusqlite::Error> for StorageError {
    fn from(error: rusqlite::Error) -> Self {
        Self::State(error.into())
    }
}

pub struct Storage {
    store: StateStore,
    root: PathBuf,
    floor_bytes: u64,
    next_due_ms: AtomicI64,
    walk: Mutex<Option<Walk>>,
}

impl Storage {
    pub async fn open(
        store: StateStore,
        state_dir: &Path,
        floor_bytes: u64,
    ) -> Result<Self, StorageError> {
        let next_due_ms = store
            .call(|db, _| {
                Ok(db.query_row(
                    "SELECT next_due_ms FROM storage_walk_v1 WHERE singleton=1",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await?;
        Ok(Self {
            store,
            root: state_dir.canonicalize()?,
            floor_bytes,
            next_due_ms: AtomicI64::new(next_due_ms),
            walk: Mutex::new(None),
        })
    }

    pub fn measure_soon(&self) {
        self.next_due_ms.store(i64::MIN, Ordering::Release);
    }

    pub async fn tick(&self, now_ms: i64) -> Result<(), StorageError> {
        if now_ms < self.next_due_ms.load(Ordering::Acquire) {
            return Ok(());
        }
        let walk = self
            .walk
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let walk = match walk {
            Some(walk) => walk,
            None => {
                let installs = self.store.call(|db, _| installed(db)).await?;
                let root = self.root.clone();
                tokio::task::spawn_blocking(move || Walk::start(&root, installs, now_ms)).await?
            }
        };
        let walk = tokio::task::spawn_blocking(move || {
            let mut walk = walk;
            walk.step(ENTRIES_PER_TICK);
            walk
        })
        .await?;
        if !walk.is_finished() {
            *self.walk.lock().unwrap_or_else(PoisonError::into_inner) = Some(walk);
            return Ok(());
        }
        let root = self.root.clone();
        let floor_bytes = self.floor_bytes;
        let disk = tokio::task::spawn_blocking(move || DiskReport::at(&root, floor_bytes)).await?;
        let root = self.root.clone();
        let next_due_ms = self
            .store
            .call(move |db, _| {
                let next_due_ms = walk.record(db, now_ms)?;
                let policy = match retention::current(db) {
                    Ok(policy) => policy,
                    Err(error) => return Ok(Err(error)),
                };
                let is_disk_low = matches!(disk.level, DiskLevel::Warn | DiskLevel::Hold);
                if is_disk_low || crate::housekeeping::is_over_limit(db, &root, &policy, now_ms)? {
                    crate::housekeeping::pass_soon(db, now_ms)?;
                }
                Ok(Ok(next_due_ms))
            })
            .await??;
        self.next_due_ms.store(next_due_ms, Ordering::Release);
        Ok(())
    }

    pub async fn report(&self) -> Result<StorageReport, StorageError> {
        let root = self.root.clone();
        let floor_bytes = self.floor_bytes;
        let disk = tokio::task::spawn_blocking(move || DiskReport::at(&root, floor_bytes)).await?;
        let root = self.root.clone();
        self.store
            .call(move |db, clock| Ok(report(db, &root, disk, clock.now_ms())))
            .await?
    }
}

pub(crate) fn largest_build_bytes(db: &Connection, project_id: &str) -> crate::state::Result<u64> {
    let bytes: Option<i64> = db.query_row(
        "SELECT MAX(bytes) FROM storage_samples_v1 WHERE kind='build_caches' AND project_id=?1
           AND day=(SELECT MAX(day) FROM storage_samples_v1)",
        [project_id],
        |row| row.get(0),
    )?;
    Ok(bytes.map_or(0, |bytes| bytes.max(0) as u64))
}

fn report(
    db: &Connection,
    root: &Path,
    disk: DiskReport,
    now_ms: i64,
) -> Result<StorageReport, StorageError> {
    let policy = retention::current(db)?;
    let measured_at_ms: Option<i64> = db.query_row(
        "SELECT measured_at_ms FROM storage_walk_v1 WHERE singleton=1",
        [],
        |row| row.get(0),
    )?;
    let measured_at_ms = measured_at_ms.ok_or(StorageError::NotMeasured)?;
    let known = Known::load(db, root)?;
    let units = units(db)?;
    let (mut kinds, other_bytes, projects, trend) = sampled(db)?;
    let judged: Vec<(&Unit, Verdict)> = units
        .iter()
        .filter_map(|unit| {
            Some((
                unit,
                verdict(unit.kind, &known.judge(unit)?, &policy, now_ms),
            ))
        })
        .collect();
    let removable = |kind: UnitKind| -> u64 {
        judged
            .iter()
            .filter(|(unit, verdict)| unit.kind == kind && *verdict == Verdict::Remove)
            .map(|(unit, _)| unit.bytes)
            .sum()
    };
    if let Some(agents) = kinds
        .iter_mut()
        .find(|entry| entry.kind == StorageKind::Agents)
    {
        agents.regenerable_bytes = removable(UnitKind::AgentVersions).min(agents.bytes);
    }
    let mut held: Vec<Held> = judged
        .iter()
        .filter_map(|(unit, verdict)| match verdict {
            Verdict::Hold(why) => Some(Held {
                what: unit.path.clone(),
                why: (*why).to_owned(),
            }),
            Verdict::Remove | Verdict::Keep => None,
        })
        .collect();
    let mut statement = db.prepare(
        "SELECT h.unit,h.why FROM housekeeping_log_v1 h WHERE h.outcome='held'
           AND h.seq=(SELECT MAX(seq) FROM housekeeping_log_v1 WHERE unit=h.unit)
         ORDER BY h.seq DESC LIMIT ?1",
    )?;
    let logged = statement
        .query_map([LISTED_HELD as i64], |row| {
            Ok(Held {
                what: row.get(0)?,
                why: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for entry in logged {
        if !held.iter().any(|known| known.what == entry.what) {
            held.push(entry);
        }
    }
    if let Some(kept) = kept_turns(db)? {
        held.insert(0, kept);
    }
    held.truncate(LISTED_HELD);
    let regenerable_bytes =
        crate::housekeeping::regenerable_bytes(db, root, &known, &policy, now_ms)?;
    let unit_bytes: u64 = units.iter().map(|unit| unit.bytes).sum();
    Ok(StorageReport {
        disk,
        reclaimable_bytes: judged
            .iter()
            .filter(|(_, verdict)| *verdict == Verdict::Remove)
            .map(|(unit, _)| unit.bytes)
            .sum(),
        kinds,
        other_bytes,
        regenerable_limit_bytes: policy.regenerable_limit_bytes,
        regenerable_bytes,
        held_bytes: unit_bytes.saturating_sub(regenerable_bytes),
        measured_at_ms,
        projects,
        trend,
        held,
    })
}

fn kept_turns(db: &Connection) -> rusqlite::Result<Option<Held>> {
    let count = crate::archive::kept_ceo_turns(db)?;
    let days = crate::archive::KEPT_TURN_RETRY_MS / DAY_MS;
    Ok((count > 0).then(|| Held {
        what: "ceo_turns".to_owned(),
        why: if count == 1 {
            format!("1 CEO turn stays in the CEO chat because its files could not be copied; it is tried again {days} days after it was kept")
        } else {
            format!("{count} CEO turns stay in the CEO chat because their files could not be copied; each is tried again {days} days after it was kept")
        },
    }))
}

type Sampled = (Vec<KindReport>, u64, Vec<ProjectReport>, Vec<DayReport>);

fn sampled(db: &Connection) -> crate::state::Result<Sampled> {
    let day: Option<i64> = db.query_row("SELECT MAX(day) FROM storage_samples_v1", [], |row| {
        row.get(0)
    })?;
    let mut kinds: Vec<KindReport> = StorageKind::ALL
        .into_iter()
        .filter(|kind| *kind != StorageKind::Other)
        .map(|kind| KindReport {
            kind,
            bytes: 0,
            is_regenerable: kind.is_regenerable(),
            regenerable_bytes: 0,
        })
        .collect();
    let Some(day) = day else {
        return Ok((kinds, 0, Vec::new(), Vec::new()));
    };
    let mut statement =
        db.prepare("SELECT kind,project_id,bytes FROM storage_samples_v1 WHERE day=?1")?;
    let samples = statement
        .query_map([day], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut other_bytes = 0u64;
    let mut projects: BTreeMap<String, u64> = BTreeMap::new();
    for (name, project_id, bytes) in samples {
        let kind = StorageKind::from_name(&name)
            .ok_or_else(|| StateError::InvalidInput(format!("unknown storage kind {name}")))?;
        let bytes = bytes as u64;
        match kinds.iter_mut().find(|entry| entry.kind == kind) {
            Some(entry) => entry.bytes += bytes,
            None => other_bytes += bytes,
        }
        if !project_id.is_empty() {
            *projects.entry(project_id).or_default() += bytes;
        }
    }
    let mut projects: Vec<ProjectReport> = projects
        .into_iter()
        .map(|(project_id, bytes)| ProjectReport { project_id, bytes })
        .collect();
    projects.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.project_id.cmp(&b.project_id)));
    projects.truncate(LISTED_PROJECTS);
    let mut statement = db.prepare(
        "SELECT day,SUM(bytes) FROM storage_samples_v1 WHERE day>?1 GROUP BY day ORDER BY day",
    )?;
    let trend = statement
        .query_map([day - TREND_DAYS], |row| {
            Ok(DayReport {
                day_ms: row.get::<_, i64>(0)? * DAY_MS,
                bytes: row.get::<_, i64>(1)? as u64,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((kinds, other_bytes, projects, trend))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Remove,
    Hold(&'static str),
    Keep,
}

pub(crate) fn verdict(
    kind: UnitKind,
    judgement: &Judgement,
    policy: &Policy,
    now_ms: i64,
) -> Verdict {
    if may_remove(kind.name(), &judgement.facts, policy, now_ms) {
        return Verdict::Remove;
    }
    let unprotected = Facts {
        is_unlanded_or_dirty: false,
        is_referenced: false,
        is_uncertain: false,
        ..judgement.facts
    };
    match judgement.protected_because {
        Some(because) if may_remove(kind.name(), &unprotected, policy, now_ms) => {
            Verdict::Hold(because)
        }
        _ => Verdict::Keep,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, relative: &str, bytes: usize) {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![7u8; bytes]).unwrap();
    }

    fn walked(root: &Path, installs: BTreeSet<(String, String)>, budget: usize) -> (Walk, usize) {
        let mut walk = Walk::start(root, installs, 0);
        let mut steps = 0;
        while !walk.is_finished() {
            walk.step(budget);
            steps += 1;
        }
        (walk, steps)
    }

    fn bytes(walk: &Walk, kind: StorageKind, project: &str) -> u64 {
        walk.totals
            .get(&(kind, project.to_owned()))
            .map_or(0, |tally| tally.bytes)
    }

    #[tokio::test]
    async fn the_program_a_running_turn_started_with_is_in_use_beside_its_chats_newer_one() {
        let root = tempfile::tempdir().unwrap();
        let store = StateStore::open(root.path().join("state.sqlite3")).unwrap();
        let state = root.path().to_path_buf();

        let programs = store
            .call(move |db, _| {
                db.execute(
                    "INSERT INTO harness_chats(id,stored) VALUES('chat','{\"spec\":{\"executable\":\"/agents/a/2/agent\"}}')",
                    [],
                )?;
                db.execute(
                    "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES('chat','turn',1,'{\"program\":\"/agents/a/1/agent\",\"record\":{\"state\":\"running\",\"updated_at_ms\":0}}')",
                    [],
                )?;
                Ok(Known::load(db, &state)?.programs)
            })
            .await
            .unwrap();

        assert!(
            programs.contains(&PathBuf::from("/agents/a/1/agent")),
            "{programs:?}"
        );
    }

    #[test]
    fn a_product_file_is_never_a_leftover_under_disk_pressure() {
        for tree in ["products", "product-builds"] {
            let path = format!("gates/project/{tree}/session/dist/.write-data");

            let unit = unit_of(&path, &BTreeSet::new());

            assert!(unit.is_none(), "{path}");
        }
    }

    #[test]
    fn the_walk_counts_each_kind_by_project_and_never_follows_a_link_out() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let state = root.path();
        write(outside.path(), "secret-size", 5_000);
        write(state, "worktrees/shop/task-1/src/main.rs", 10);
        write(state, "worktrees/shop/task-1/target/debug/app", 20);
        write(
            state,
            "worktrees/shop/task-1/web/node_modules/pkg/index.js",
            30,
        );
        write(state, "agents/fixture/1.0.0/bin/agent", 40);
        write(state, "agents/fixture/.staging-9/partial", 45);
        write(state, "chats/instance/turn/journal.jsonl", 50);
        write(state, "state.sqlite3", 60);
        write(state, "desktop-engine.log", 70);
        write(state, "speech-tmp/scratch/clip.wav", 80);
        write(state, "connection.json", 90);
        std::os::unix::fs::symlink(outside.path(), state.join("worktrees/shop/task-1/out"))
            .unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret-size"),
            state.join("chats/instance/linked"),
        )
        .unwrap();
        let installs = BTreeSet::from([("fixture".to_owned(), "1.0.0".to_owned())]);

        let (walk, steps) = walked(state, installs, 3);

        assert!(steps > 5, "{steps}");
        assert_eq!(bytes(&walk, StorageKind::Worktrees, "shop"), 10);
        assert_eq!(bytes(&walk, StorageKind::BuildCaches, "shop"), 20);
        assert_eq!(bytes(&walk, StorageKind::PackageStores, "shop"), 30);
        assert_eq!(bytes(&walk, StorageKind::Agents, ""), 40);
        assert_eq!(bytes(&walk, StorageKind::History, ""), 110);
        assert_eq!(bytes(&walk, StorageKind::Logs, ""), 70);
        assert_eq!(bytes(&walk, StorageKind::Other, ""), 45 + 80 + 90);
        let total: u64 = walk.totals.values().map(|tally| tally.bytes).sum();
        assert_eq!(total, 10 + 20 + 30 + 40 + 45 + 50 + 60 + 70 + 80 + 90);
        let unit = |path: &str| walk.units.get(path).map(|unit| (unit.kind, unit.bytes));
        assert_eq!(
            unit("worktrees/shop/task-1"),
            Some((UnitKind::Worktrees, 60))
        );
        assert_eq!(
            unit("agents/fixture/1.0.0"),
            Some((UnitKind::AgentVersions, 40))
        );
        assert_eq!(
            unit("agents/fixture/.staging-9"),
            Some((UnitKind::Leftovers, 45))
        );
        assert_eq!(unit("speech-tmp/scratch"), Some((UnitKind::Leftovers, 80)));
    }

    #[test]
    fn a_walk_reads_at_most_its_budget_of_entries_a_tick() {
        let root = tempfile::tempdir().unwrap();
        for index in 0..50 {
            write(root.path(), &format!("chats/c/{index}"), 1);
        }

        let (_, steps_of_ten) = walked(root.path(), BTreeSet::new(), 10);
        let (_, steps_of_all) = walked(root.path(), BTreeSet::new(), ENTRIES_PER_TICK);

        assert!(steps_of_ten >= 6, "{steps_of_ten}");
        assert_eq!(steps_of_all, 1);
    }
}
