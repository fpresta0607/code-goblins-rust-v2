use crate::{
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
    migrations: &["CREATE TABLE storage_samples_v1(
            day INTEGER NOT NULL,
            kind TEXT NOT NULL,
            project_id TEXT NOT NULL,
            bytes INTEGER NOT NULL CHECK(bytes>=0),
            files INTEGER NOT NULL CHECK(files>=0),
            PRIMARY KEY(day,kind,project_id));
        CREATE TABLE storage_units_v1(
            unit TEXT PRIMARY KEY,
            kind TEXT NOT NULL CHECK(kind IN ('leftovers','agent_versions','worktrees')),
            project_id TEXT NOT NULL,
            bytes INTEGER NOT NULL CHECK(bytes>=0),
            files INTEGER NOT NULL CHECK(files>=0),
            modified_at_ms INTEGER NOT NULL);
        CREATE TABLE storage_walk_v1(
            singleton INTEGER PRIMARY KEY CHECK(singleton=1),
            next_due_ms INTEGER NOT NULL,
            measured_at_ms INTEGER,
            unreadable INTEGER NOT NULL);
        INSERT INTO storage_walk_v1(singleton,next_due_ms,measured_at_ms,unreadable) VALUES(1,0,NULL,0);"],
};

pub const ENTRIES_PER_TICK: usize = 2_000;
pub const WALK_EVERY_MS: i64 = 6 * 60 * 60 * 1000;
const TREND_DAYS: i64 = 30;
const LISTED_PROJECTS: usize = 64;
const LISTED_REMOVALS: i64 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageKind {
    Worktrees,
    BuildCaches,
    PackageStores,
    Agents,
    Logs,
    History,
    Temporary,
    Other,
}

impl StorageKind {
    const ALL: [StorageKind; 8] = [
        StorageKind::Worktrees,
        StorageKind::BuildCaches,
        StorageKind::PackageStores,
        StorageKind::Agents,
        StorageKind::Logs,
        StorageKind::History,
        StorageKind::Temporary,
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
            StorageKind::Temporary => "temporary",
            StorageKind::Other => "other",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    fn is_regenerable(self) -> bool {
        matches!(
            self,
            StorageKind::BuildCaches | StorageKind::PackageStores | StorageKind::Temporary
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitKind {
    Leftovers,
    AgentVersions,
    Worktrees,
}

impl UnitKind {
    pub fn name(self) -> &'static str {
        match self {
            UnitKind::Leftovers => "leftovers",
            UnitKind::AgentVersions => "agent_versions",
            UnitKind::Worktrees => "worktrees",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        [
            UnitKind::Leftovers,
            UnitKind::AgentVersions,
            UnitKind::Worktrees,
        ]
        .into_iter()
        .find(|kind| kind.name() == name)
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
        ["worktrees" | "secrets" | "worker-client" | ".trash", ..] | ["agents", _, _, _, ..] => None,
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

fn kind_of(relative: &str, unit: Option<UnitKind>) -> (StorageKind, &str) {
    let parts: Vec<&str> = relative.split('/').collect();
    match (unit, parts.as_slice()) {
        (Some(UnitKind::Leftovers), _) => (StorageKind::Temporary, ""),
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
        (_, [".trash", ..]) => (StorageKind::Temporary, ""),
        (_, ["chats", ..] | ["state.sqlite3" | "state.sqlite3-wal" | "state.sqlite3-shm"]) => {
            (StorageKind::History, "")
        }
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
struct Tally {
    bytes: u64,
    files: u64,
}

struct Level {
    relative: String,
    entries: ReadDir,
}

pub(crate) struct Walk {
    started_at_ms: i64,
    installs: BTreeSet<(String, String)>,
    stack: Vec<Level>,
    totals: BTreeMap<(StorageKind, String), Tally>,
    units: BTreeMap<String, Unit>,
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
                let (_, project_id) = kind_of(path, None);
                let tally = self.units.entry(path.clone()).or_insert_with(|| Unit {
                    path: path.clone(),
                    kind: *kind,
                    project_id: project_id.to_owned(),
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
    pub is_kept: bool,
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
        let mut facts = Facts {
            settled_at_ms: unit.modified_at_ms,
            newer_of_its_kind: 0,
            is_unlanded_or_dirty: false,
            is_referenced: false,
            is_uncertain: false,
        };
        let parts: Vec<&str> = unit.path.split('/').collect();
        let (protected_because, is_kept) = match (unit.kind, parts.as_slice()) {
            (UnitKind::Leftovers, ["agents", agent, _]) if self.busy_agents.contains(*agent) => {
                facts.is_uncertain = true;
                (
                    Some("an install or update of this agent has not settled"),
                    false,
                )
            }
            (UnitKind::Leftovers, _) => (None, false),
            (UnitKind::AgentVersions, ["agents", agent, version]) => {
                let key = ((*agent).to_owned(), (*version).to_owned());
                let folder = self.root.join(&unit.path);
                let is_kept = self.kept.contains(&key);
                facts.is_referenced = is_kept
                    || self
                        .programs
                        .iter()
                        .any(|program| program.starts_with(&folder));
                match self.installs.get(&key) {
                    Some(install) => {
                        facts.settled_at_ms = install.settled_at_ms;
                        facts.newer_of_its_kind = install.newer_of_its_kind;
                        facts.is_uncertain =
                            install.is_installing || self.busy_agents.contains(*agent);
                    }
                    None => facts.is_uncertain = true,
                }
                let because = if is_kept {
                    Some("the agent runs it, ran it before the last update or is trying it")
                } else if facts.is_referenced {
                    Some("a turn that has not finished runs it")
                } else if facts.is_uncertain {
                    Some("an install or update of this agent has not settled")
                } else {
                    None
                };
                (because, is_kept)
            }
            _ => return None,
        };
        Some(Judgement {
            facts,
            is_kept,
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
    pub regenerable_bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProjectReport {
    pub project_id: String,
    pub bytes: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct DayReport {
    pub at_ms: i64,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskLevel {
    Ok,
    Hold,
    Unknown,
}

#[derive(Clone, Debug, Serialize)]
pub struct DiskReport {
    pub free_bytes: Option<u64>,
    pub floor_bytes: u64,
    pub level: DiskLevel,
}

impl DiskReport {
    pub fn new(free_bytes: Option<u64>, floor_bytes: u64) -> Self {
        let level = match free_bytes {
            None => DiskLevel::Unknown,
            Some(free) if free < floor_bytes => DiskLevel::Hold,
            Some(_) => DiskLevel::Ok,
        };
        Self {
            free_bytes,
            floor_bytes,
            level,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Held {
    pub what: String,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Removed {
    pub what: String,
    pub why: String,
    pub bytes: Option<u64>,
    pub at_ms: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct StorageReport {
    pub kinds: Vec<KindReport>,
    pub regenerable_limit_bytes: u64,
    pub measured_at_ms: Option<i64>,
    pub reclaimable_bytes: u64,
    pub disk: DiskReport,
    pub projects: Vec<ProjectReport>,
    pub trend: Vec<DayReport>,
    pub held: Vec<Held>,
    pub removed: Vec<Removed>,
}

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error(transparent)]
    Retention(#[from] retention::RetentionError),
    #[error(transparent)]
    State(#[from] StateError),
    #[error("the storage walk stopped: {0}")]
    Stopped(#[from] tokio::task::JoinError),
    #[error("the state directory cannot be resolved: {0}")]
    Root(#[from] std::io::Error),
}

pub struct Storage {
    store: StateStore,
    root: PathBuf,
    next_due_ms: AtomicI64,
    walk: Mutex<Option<Walk>>,
}

impl Storage {
    pub async fn open(store: StateStore, state_dir: &Path) -> Result<Self, StorageError> {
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
            next_due_ms: AtomicI64::new(next_due_ms),
            walk: Mutex::new(None),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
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
        let next_due_ms = self
            .store
            .call(move |db, _| walk.record(db, now_ms))
            .await?;
        self.next_due_ms.store(next_due_ms, Ordering::Release);
        Ok(())
    }

    pub async fn report(&self, disk: DiskReport) -> Result<StorageReport, StorageError> {
        let root = self.root.clone();
        self.store
            .call(move |db, clock| {
                let now_ms = clock.now_ms();
                let policy = match retention::current(db) {
                    Ok(policy) => policy,
                    Err(error) => return Ok(Err(StorageError::from(error))),
                };
                let (measured_at_ms, unreadable): (Option<i64>, i64) = db.query_row(
                    "SELECT measured_at_ms,unreadable FROM storage_walk_v1 WHERE singleton=1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                let known = Known::load(db, &root)?;
                let units = units(db)?;
                let (kinds, projects, trend) = sampled(db)?;
                Ok(Ok(StorageReport {
                    kinds: with_agent_versions(kinds, &units, &known),
                    regenerable_limit_bytes: policy.regenerable_limit_bytes,
                    measured_at_ms,
                    reclaimable_bytes: reclaimable(&units, &known, &policy, now_ms),
                    disk,
                    projects,
                    trend,
                    held: held(db, &units, &known, &policy, now_ms, unreadable)?,
                    removed: removed(db)?,
                }))
            })
            .await?
    }
}

type Sampled = (Vec<KindReport>, Vec<ProjectReport>, Vec<DayReport>);

fn sampled(db: &Connection) -> crate::state::Result<Sampled> {
    let day: Option<i64> = db.query_row("SELECT MAX(day) FROM storage_samples_v1", [], |row| {
        row.get(0)
    })?;
    let Some(day) = day else {
        return Ok((Vec::new(), Vec::new(), Vec::new()));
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
    let mut kinds: Vec<KindReport> = StorageKind::ALL
        .into_iter()
        .map(|kind| KindReport {
            kind,
            bytes: 0,
            regenerable_bytes: 0,
        })
        .collect();
    let mut projects: BTreeMap<String, u64> = BTreeMap::new();
    for (name, project_id, bytes) in samples {
        let kind = StorageKind::from_name(&name)
            .ok_or_else(|| StateError::InvalidInput(format!("unknown storage kind {name}")))?;
        let bytes = bytes as u64;
        let entry = &mut kinds[kind as usize];
        entry.bytes += bytes;
        if kind.is_regenerable() {
            entry.regenerable_bytes += bytes;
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
                at_ms: row.get::<_, i64>(0)? * DAY_MS,
                bytes: row.get::<_, i64>(1)? as u64,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((kinds, projects, trend))
}

fn with_agent_versions(
    mut kinds: Vec<KindReport>,
    units: &[Unit],
    known: &Known,
) -> Vec<KindReport> {
    if let Some(agents) = kinds
        .iter_mut()
        .find(|entry| entry.kind == StorageKind::Agents)
    {
        agents.regenerable_bytes = units
            .iter()
            .filter(|unit| {
                unit.kind == UnitKind::AgentVersions
                    && known
                        .judge(unit)
                        .is_some_and(|judgement| !judgement.is_kept)
            })
            .map(|unit| unit.bytes)
            .sum::<u64>()
            .min(agents.bytes);
    }
    kinds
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
        Some(because)
            if !judgement.is_kept && may_remove(kind.name(), &unprotected, policy, now_ms) =>
        {
            Verdict::Hold(because)
        }
        _ => Verdict::Keep,
    }
}

fn reclaimable(units: &[Unit], known: &Known, policy: &Policy, now_ms: i64) -> u64 {
    units
        .iter()
        .filter(|unit| {
            known.judge(unit).is_some_and(|judgement| {
                verdict(unit.kind, &judgement, policy, now_ms) == Verdict::Remove
            })
        })
        .map(|unit| unit.bytes)
        .sum()
}

fn held(
    db: &Connection,
    units: &[Unit],
    known: &Known,
    policy: &Policy,
    now_ms: i64,
    unreadable: i64,
) -> crate::state::Result<Vec<Held>> {
    let mut held: Vec<Held> = units
        .iter()
        .filter_map(
            |unit| match verdict(unit.kind, &known.judge(unit)?, policy, now_ms) {
                Verdict::Hold(why) => Some(Held {
                    what: unit.path.clone(),
                    why: why.to_owned(),
                }),
                Verdict::Remove | Verdict::Keep => None,
            },
        )
        .collect();
    let mut statement = db.prepare(
        "SELECT unit,why FROM housekeeping_log_v1 WHERE outcome='held' ORDER BY unit,seq DESC",
    )?;
    let recorded = statement
        .query_map([], |row| {
            Ok(Held {
                what: row.get(0)?,
                why: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for entry in recorded {
        if !held.iter().any(|known| known.what == entry.what) {
            held.push(entry);
        }
    }
    if unreadable > 0 {
        held.push(Held {
            what: format!("{unreadable} entries of the state directory"),
            why: "they could not be read, so they are not measured or cleared".into(),
        });
    }
    Ok(held)
}

fn removed(db: &Connection) -> crate::state::Result<Vec<Removed>> {
    let mut statement = db.prepare(
        "SELECT unit,why,bytes,at_ms FROM housekeeping_log_v1 WHERE outcome='removed' ORDER BY seq DESC LIMIT ?1",
    )?;
    let rows = statement
        .query_map([LISTED_REMOVALS], |row| {
            Ok(Removed {
                what: row.get(0)?,
                why: row.get(1)?,
                bytes: row.get::<_, Option<i64>>(2)?.map(|bytes| bytes as u64),
                at_ms: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Clock;
    use std::{
        fs,
        sync::Arc,
        time::{Duration, UNIX_EPOCH},
    };

    const HOUR_MS: i64 = 60 * 60 * 1000;
    const NOW: i64 = 19_700 * DAY_MS + 20 * HOUR_MS;

    struct At(i64);

    impl Clock for At {
        fn now_ms(&self) -> i64 {
            self.0
        }
    }

    fn file(root: &Path, relative: &str, bytes: usize, modified_at_ms: i64) {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![b'x'; bytes]).unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_millis(modified_at_ms as u64))
            .unwrap();
    }

    async fn storage(at: i64) -> (tempfile::TempDir, StateStore, Storage) {
        let directory = tempfile::tempdir().unwrap();
        let state = directory.path().join("state");
        fs::create_dir(&state).unwrap();
        let store =
            StateStore::open_with_clock(directory.path().join("state.sqlite3"), Arc::new(At(at)))
                .unwrap();
        let storage = Storage::open(store.clone(), &state).await.unwrap();
        (directory, store, storage)
    }

    fn bytes_of(report: &StorageReport, kind: StorageKind) -> (u64, u64) {
        let entry = &report.kinds[kind as usize];
        assert_eq!(entry.kind, kind);
        (entry.bytes, entry.regenerable_bytes)
    }

    #[test]
    fn leftover_units_are_crash_leftovers_and_never_what_the_owner_keeps() {
        for (relative, expected) in [
            ("chats/c1/.write-1", Some("chats/c1/.write-1")),
            (".write-2", Some(".write-2")),
            (
                "agents/codex/.staging-3/bin/x",
                Some("agents/codex/.staging-3"),
            ),
            ("agents/.registry-4", Some("agents/.registry-4")),
            ("shipping/5.md", Some("shipping/5.md")),
            ("speech-tmp/.tmp6/audio.wav", Some("speech-tmp/.tmp6")),
            ("worktrees/p/w/.write-7", None),
            ("secrets/.write-8", None),
            ("worker-client/.write-9", None),
            ("agents/codex/1.0/lib/.write-10", None),
            ("agents/codex/logins/.write-11", None),
            ("shipping/sub/12.md", None),
            ("chats/c1/turn.json", None),
            (".trash/0123/.write-13", None),
        ] {
            let unit = leftover_unit(relative);

            assert_eq!(unit.as_deref(), expected, "{relative}");
        }
    }

    #[test]
    fn a_walk_examines_at_most_its_budget_of_entries_each_step() {
        let directory = tempfile::tempdir().unwrap();
        for relative in ["a/b.txt", "a/c/d.txt", "e.txt"] {
            file(directory.path(), relative, 1, NOW);
        }
        let entries = 5;
        let mut walk = Walk::start(directory.path(), BTreeSet::new(), NOW);

        let mut steps = 0;
        while !walk.is_finished() {
            walk.step(1);
            steps += 1;
        }

        assert_eq!(steps, entries + 1);
        assert_eq!(walk.totals[&(StorageKind::Other, String::new())].files, 3);
    }

    #[cfg(unix)]
    #[test]
    fn a_walk_counts_each_kind_and_never_follows_a_link_out_of_the_state_tree() {
        let outside = tempfile::tempdir().unwrap();
        file(outside.path(), "big/file", 4096, NOW);
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        file(root, "worktrees/p1/w1/src/main.rs", 10, NOW);
        file(root, "worktrees/p1/w1/target/debug/app", 100, NOW);
        file(root, "worktrees/p1/w1/node_modules/left/index.js", 50, NOW);
        file(root, "agents/codex/1.0/bin", 30, NOW);
        file(root, "agents/codex/probe/out", 5, NOW);
        file(root, "chats/c1/turn.json", 7, NOW);
        file(root, "chats/c1/.write-1", 2, NOW);
        file(root, "secrets/.write-2", 4, NOW);
        file(root, "controller.log", 1, NOW);
        std::os::unix::fs::symlink(outside.path().join("big"), root.join("chats/linked")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("big/file"), root.join("file-link"))
            .unwrap();
        let installs = BTreeSet::from([("codex".to_owned(), "1.0".to_owned())]);
        let mut walk = Walk::start(root, installs, NOW);

        walk.step(ENTRIES_PER_TICK);

        assert!(walk.is_finished());
        let totals: BTreeMap<(StorageKind, String), u64> = walk
            .totals
            .iter()
            .map(|(key, tally)| (key.clone(), tally.bytes))
            .collect();
        assert_eq!(
            totals,
            BTreeMap::from([
                ((StorageKind::Worktrees, "p1".to_owned()), 10),
                ((StorageKind::BuildCaches, "p1".to_owned()), 100),
                ((StorageKind::PackageStores, "p1".to_owned()), 50),
                ((StorageKind::Agents, String::new()), 35),
                ((StorageKind::History, String::new()), 7),
                ((StorageKind::Temporary, String::new()), 2),
                ((StorageKind::Other, String::new()), 4),
                ((StorageKind::Logs, String::new()), 1),
            ])
        );
        let units: Vec<(&str, UnitKind, u64)> = walk
            .units
            .values()
            .map(|unit| (unit.path.as_str(), unit.kind, unit.bytes))
            .collect();
        assert_eq!(
            units,
            [
                ("agents/codex/1.0", UnitKind::AgentVersions, 30),
                ("chats/c1/.write-1", UnitKind::Leftovers, 2),
                ("worktrees/p1/w1", UnitKind::Worktrees, 160),
            ]
        );
        assert_eq!(walk.unreadable, 0);
    }

    fn install(db: &Connection, agent: &str, version: &str, state: &str, finished: i64) {
        db.execute(
                "INSERT INTO agent_installs(agent_id,version,record) VALUES(?1,?2,?3)",
                params![
                    agent,
                    version,
                    serde_json::json!({"state":state,"started_at_ms":finished-1,"finished_at_ms":finished}).to_string()
                ],
            )
            .unwrap();
    }

    #[tokio::test]
    async fn the_report_offers_settled_leftovers_and_unkept_versions_and_holds_what_runs() {
        let (_directory, store, storage) = storage(NOW).await;
        let root = storage.root().to_path_buf();
        for (version, bytes) in [("0.9", 50), ("1.0", 100), ("2.0", 200), ("3.0", 300)] {
            file(&root, &format!("agents/codex/{version}/bin"), bytes, NOW);
        }
        file(&root, "chats/c1/.write-a", 10, NOW - 2 * DAY_MS);
        file(&root, "shipping/note.md", 20, NOW - HOUR_MS);
        let running = root.join("agents/codex/0.9/bin");
        store
            .call(move |db, _| {
                for (version, age_days) in [("0.9", 20), ("1.0", 10), ("2.0", 5), ("3.0", 1)] {
                    install(db, "codex", version, "installed", NOW - age_days * DAY_MS);
                }
                db.execute(
                    "INSERT INTO agent_status(agent_id,record) VALUES('codex',?1)",
                    [serde_json::json!({"version":"3.0","previous_version":"2.0"}).to_string()],
                )?;
                db.execute(
                    "INSERT INTO harness_chats(id,stored) VALUES('c1',?1)",
                    [serde_json::json!({"spec":{"executable":"/usr/bin/true"}}).to_string()],
                )?;
                db.execute(
                    "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES('c1','t1',1,?1)",
                    [serde_json::json!({"record":{"state":"running","updated_at_ms":NOW},"program":running}).to_string()],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        storage.tick(NOW).await.unwrap();
        let report = storage.report(DiskReport::new(Some(1), 2)).await.unwrap();

        assert_eq!(report.measured_at_ms, Some(NOW));
        assert_eq!(report.reclaimable_bytes, 100 + 10);
        assert_eq!(bytes_of(&report, StorageKind::Agents), (650, 150));
        assert_eq!(bytes_of(&report, StorageKind::Temporary), (30, 30));
        assert_eq!(
            report.held,
            [Held {
                what: "agents/codex/0.9".into(),
                why: "a turn that has not finished runs it".into(),
            }]
        );
        assert_eq!(report.disk.level, DiskLevel::Hold);
    }

    #[tokio::test]
    async fn a_finished_walk_waits_six_hours_and_each_day_keeps_one_sample() {
        let (_directory, _store, storage) = storage(NOW).await;
        let root = storage.root().to_path_buf();
        file(&root, "worktrees/p1/w1/a", 10, NOW);
        storage.tick(NOW).await.unwrap();
        file(&root, "worktrees/p1/w1/b", 5, NOW);

        storage.tick(NOW + HOUR_MS).await.unwrap();
        let early = storage.report(DiskReport::new(None, 0)).await.unwrap();
        storage.tick(NOW + WALK_EVERY_MS).await.unwrap();
        let due = storage.report(DiskReport::new(None, 0)).await.unwrap();

        assert_eq!(early.measured_at_ms, Some(NOW));
        assert_eq!(bytes_of(&early, StorageKind::Worktrees).0, 10);
        assert_eq!(due.measured_at_ms, Some(NOW + WALK_EVERY_MS));
        assert_eq!(bytes_of(&due, StorageKind::Worktrees).0, 15);
        assert_eq!(
            due.trend
                .iter()
                .map(|day| (day.at_ms, day.bytes))
                .collect::<Vec<_>>(),
            [(day_of(NOW) * DAY_MS, 10), ((day_of(NOW) + 1) * DAY_MS, 15)]
        );
        assert_eq!(due.projects.len(), 1);
        assert_eq!(due.disk.level, DiskLevel::Unknown);
    }

    #[tokio::test]
    async fn the_report_before_the_first_walk_measures_nothing() {
        let (_directory, _store, storage) = storage(NOW).await;

        let report = storage.report(DiskReport::new(Some(3), 2)).await.unwrap();

        assert_eq!(report.measured_at_ms, None);
        assert!(report.kinds.is_empty() && report.trend.is_empty() && report.held.is_empty());
        assert_eq!(report.reclaimable_bytes, 0);
        assert_eq!(report.disk.level, DiskLevel::Ok);
    }
}
