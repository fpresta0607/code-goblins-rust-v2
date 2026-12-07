//! Shared orchestration observations. Redis is an optional, expiring read cache.
//! No cached value is used for execution, ownership, admission or permission.
use crate::{
    projects::{ProjectService, validate_id},
    state::StateStore,
};
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    process::Stdio,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

const LIMIT: usize = 256;
const TTL_SECONDS: &str = "15";
const MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Observation {
    pub seq: i64,
    pub project_id: Option<String>,
    pub kind: String,
    pub parent_id: String,
    pub entity_id: String,
    pub state: String,
    pub session_id: Option<String>,
    pub reservation_held: Option<bool>,
    pub source_updated_at_ms: i64,
    pub observed_at_ms: i64,
    pub baseline: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Snapshot {
    pub revision: i64,
    pub cursor: i64,
    pub project_id: Option<String>,
    pub observations: Vec<Observation>,
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct Current {
    pub source: &'static str,
    #[serde(flatten)]
    pub snapshot: Snapshot,
}

#[derive(Debug, Serialize)]
pub struct History {
    pub next: i64,
    pub more: bool,
    pub observations: Vec<Observation>,
}

#[derive(Debug, Serialize)]
pub struct CacheDiagnostics {
    pub enabled: bool,
    pub hits: u64,
    pub sqlite_reads: u64,
    pub redis_errors: u64,
    pub rejected_values: u64,
    pub busy_fallbacks: u64,
}

#[derive(Default)]
struct Counters {
    hits: AtomicU64,
    sqlite_reads: AtomicU64,
    redis_errors: AtomicU64,
    rejected_values: AtomicU64,
    busy_fallbacks: AtomicU64,
}

fn digest(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Observation> {
    Ok(Observation {
        seq: r.get(0)?,
        project_id: r.get(1)?,
        kind: r.get(2)?,
        parent_id: r.get(3)?,
        entity_id: r.get(4)?,
        state: r.get(5)?,
        session_id: r.get(6)?,
        reservation_held: r.get(7)?,
        source_updated_at_ms: r.get(8)?,
        observed_at_ms: r.get(9)?,
        baseline: r.get(10)?,
    })
}

const FIELDS: &str = "e.seq,e.project_id,e.kind,e.parent_id,e.entity_id,e.state,e.session_id,e.reservation_held,e.source_updated_at_ms,e.observed_at_ms,e.baseline";
const SCOPE: &str = "((?1 IS NULL AND e.project_id IS NULL) OR (e.project_id IS NOT NULL AND (?1 IS NULL OR e.project_id=?1) AND EXISTS(SELECT 1 FROM projects_v1 p WHERE p.id=e.project_id AND NOT EXISTS(SELECT 1 FROM project_archives_v1 a WHERE a.project_id=p.id))))";

/// Optional adapter using the installed Redis CLI, not a homemade wire protocol.
/// The owner must opt in via daemon environment. Only loopback TCP is supported
/// in this initial adapter; remote deployment requires a separately qualified TLS client.
pub(crate) struct Redis {
    executable: PathBuf,
    port: u16,
}

impl Redis {
    pub(crate) fn configured() -> Option<Self> {
        let port = std::env::var("GOBLINS_REDIS_PORT")
            .ok()?
            .parse::<u16>()
            .ok()?;
        if port == 0 {
            return None;
        }
        let executable = std::env::var_os("GOBLINS_REDIS_CLI")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("redis-cli"));
        let executable =
            crate::controller::executable_path(&executable, &std::env::current_dir().ok()?).ok()?;
        Some(Self { executable, port })
    }

    pub(crate) async fn request(&self, args: &[&str], data: Option<&[u8]>) -> Result<Vec<u8>> {
        self.request_mode(args, data, false).await
    }

    pub(crate) async fn json_request(
        &self,
        args: &[&str],
        data: Option<&[u8]>,
    ) -> Result<serde_json::Value> {
        let bytes = self.request_mode(args, data, true).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    async fn request_mode(
        &self,
        args: &[&str],
        data: Option<&[u8]>,
        json: bool,
    ) -> Result<Vec<u8>> {
        let mut command = Command::new(&self.executable);
        command
            .arg("-h")
            .arg("127.0.0.1")
            .arg("-p")
            .arg(self.port.to_string())
            .arg(if json { "--json" } else { "--raw" })
            .arg("-2")
            .arg("-e")
            .env_clear()
            .stdin(if data.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        // Keep the password out of the daemon environment and process argv.
        // The file is owner-controlled, outside project checkouts.
        if let Some(path) = std::env::var_os("GOBLINS_REDIS_PASSWORD_FILE") {
            let mut options = tokio::fs::OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            let file = options.open(path).await?;
            let metadata = file.metadata().await?;
            ensure!(
                metadata.is_file() && metadata.len() <= 4096,
                "invalid Redis password file"
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                ensure!(
                    metadata.uid() == unsafe { libc::geteuid() } && metadata.mode() & 0o077 == 0,
                    "Redis password file must be owner-only"
                );
            }
            let mut bytes = Vec::new();
            file.take(4097).read_to_end(&mut bytes).await?;
            ensure!(bytes.len() <= 4096, "Redis password exceeds limit");
            let password = String::from_utf8(bytes)?;
            let password = password.trim_end_matches(['\r', '\n']);
            ensure!(
                !password.is_empty() && !password.contains('\0'),
                "invalid Redis password"
            );
            command.env("REDISCLI_AUTH", password);
        }
        if let Ok(user) = std::env::var("GOBLINS_REDIS_USER") {
            command.arg("--user").arg(user);
        }
        if data.is_some() {
            command.arg("-x");
        }
        command.args(args);
        let result = async {
            let mut child = command.spawn().context("start Redis client")?;
            let mut stdout = child.stdout.take().context("Redis output")?;
            let input = child.stdin.take();
            let send = async {
                if let (Some(mut input), Some(data)) = (input, data) {
                    input.write_all(data).await?;
                }
                Ok::<_, anyhow::Error>(())
            };
            let read = async {
                let mut bytes = Vec::new();
                (&mut stdout)
                    .take((MAX_BYTES + 2) as u64)
                    .read_to_end(&mut bytes)
                    .await?;
                ensure!(bytes.len() <= MAX_BYTES + 1, "Redis reply exceeds limit");
                Ok::<_, anyhow::Error>(bytes)
            };
            let wait = async { Ok::<_, anyhow::Error>(child.wait().await?) };
            let (_, mut bytes, status) = tokio::try_join!(send, read, wait)?;
            ensure!(status.success(), "Redis operation unsuccessful");
            if bytes.last() == Some(&b'\n') {
                bytes.pop();
            }
            Ok::<_, anyhow::Error>(bytes)
        };
        tokio::time::timeout(Duration::from_millis(350), result)
            .await
            .context("Redis operation timed out")?
    }

    async fn get(&self, key: &str) -> Result<Vec<u8>> {
        self.request(&["GET", key], None).await
    }

    async fn put(&self, key: &str, data: &[u8]) -> Result<()> {
        // SET requires value before EX; SETEX accepts the value last for -x.
        let reply = self
            .request(&["SETEX", key, TTL_SECONDS], Some(data))
            .await?;
        ensure!(reply == b"OK", "Redis did not confirm write");
        Ok(())
    }
}

pub struct Orchestration {
    store: StateStore,
    redis: Option<Redis>,
    redis_admission: tokio::sync::Semaphore,
    counters: Counters,
}

impl Orchestration {
    /// Call after all existing domain tables have been opened.
    pub async fn open(store: StateStore) -> Result<Self> {
        store
            .call(|db, _| {
                let tx = db.transaction()?;
                tx.execute_batch(include_str!("orchestration.sql"))?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        Ok(Self {
            store,
            redis: Redis::configured(),
            redis_admission: tokio::sync::Semaphore::new(4),
            counters: Counters::default(),
        })
    }

    pub fn diagnostics(&self) -> CacheDiagnostics {
        let read = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        CacheDiagnostics {
            enabled: self.redis.is_some(),
            hits: read(&self.counters.hits),
            sqlite_reads: read(&self.counters.sqlite_reads),
            redis_errors: read(&self.counters.redis_errors),
            rejected_values: read(&self.counters.rejected_values),
            busy_fallbacks: read(&self.counters.busy_fallbacks),
        }
    }

    async fn authorize(projects: &ProjectService, project: Option<&str>) -> Result<()> {
        if let Some(id) = project {
            validate_id(id)?;
            projects.get(id).await?;
        }
        Ok(())
    }

    async fn revision_matches(&self, revision: i64) -> Result<bool> {
        Ok(self
            .store
            .call(move |db, _| {
                let current: i64 = db.query_row(
                    "SELECT revision FROM orchestration_meta_v1 WHERE singleton=1",
                    [],
                    |r| r.get(0),
                )?;
                Ok(current == revision)
            })
            .await?)
    }

    /// None is reserved for the local authenticated owner and the bound CEO.
    /// Scoped callers must supply the project from their authenticated bridge.
    pub async fn current(
        &self,
        projects: &ProjectService,
        project: Option<&str>,
    ) -> Result<Current> {
        Self::authorize(projects, project).await?;
        let scope = project.map(str::to_owned);
        if let Some(redis) = &self.redis {
            if let Ok(_permit) = self.redis_admission.try_acquire() {
                return self.cached_current(projects, scope, redis).await;
            }
            self.counters.busy_fallbacks.fetch_add(1, Ordering::Relaxed);
        }
        self.sqlite_current(scope).await
    }

    async fn cached_current(
        &self,
        projects: &ProjectService,
        scope: Option<String>,
        redis: &Redis,
    ) -> Result<Current> {
        let scope_key = scope.as_ref().map_or_else(
            || "owner".to_owned(),
            |p| format!("project:{}", digest(p.as_bytes())),
        );
        let lookup = scope_key.clone();
        let (namespace, revision, expected) = self
            .store
            .call(move |db, _| {
                let (namespace, revision): (String, i64) = db.query_row(
                    "SELECT namespace,revision FROM orchestration_meta_v1 WHERE singleton=1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                let expected = db.query_row(
                "SELECT digest FROM orchestration_cache_digests_v1 WHERE scope=?1 AND revision=?2",
                params![lookup, revision], |r| r.get::<_, String>(0)).optional()?;
                Ok((namespace, revision, expected))
            })
            .await?;
        let key = format!("goblins:orch:v1:{namespace}:{scope_key}");
        if let Some(expected) = expected {
            match redis.get(&key).await {
                Ok(bytes) => {
                    if digest(&bytes) == expected
                        && let Ok(snapshot) = serde_json::from_slice::<Snapshot>(&bytes)
                        && snapshot.revision == revision
                        && snapshot.project_id == scope
                    {
                        Self::authorize(projects, scope.as_deref()).await?;
                        if self.revision_matches(revision).await? {
                            self.counters.hits.fetch_add(1, Ordering::Relaxed);
                            return Ok(Current {
                                source: "redis",
                                snapshot,
                            });
                        }
                    } else if !bytes.is_empty() {
                        self.counters
                            .rejected_values
                            .fetch_add(1, Ordering::Relaxed);
                    }
                }
                Err(_) => {
                    self.counters.redis_errors.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        let result = self.sqlite_current(scope.clone()).await?;
        let snapshot = &result.snapshot;
        let bytes = serde_json::to_vec(snapshot)?;
        if bytes.len() <= MAX_BYTES {
            if redis.put(&key, &bytes).await.is_ok() {
                let rev = snapshot.revision;
                let hash = digest(&bytes);
                self.store.call(move |db, _| {
                    db.execute("INSERT INTO orchestration_cache_digests_v1(scope,revision,digest) SELECT ?1,?2,?3 WHERE EXISTS(SELECT 1 FROM orchestration_meta_v1 WHERE singleton=1 AND revision=?2) ON CONFLICT(scope) DO UPDATE SET revision=excluded.revision,digest=excluded.digest WHERE excluded.revision>=orchestration_cache_digests_v1.revision", params![scope_key,rev,hash])?;
                    Ok(())
                }).await?;
            } else {
                self.counters.redis_errors.fetch_add(1, Ordering::Relaxed);
            }
        }
        Self::authorize(projects, scope.as_deref()).await?;
        if !self.revision_matches(snapshot.revision).await? {
            // Never return a snapshot known to have been superseded during I/O.
            return self.sqlite_current(scope).await;
        }
        Ok(result)
    }

    async fn sqlite_current(&self, scope: Option<String>) -> Result<Current> {
        self.counters.sqlite_reads.fetch_add(1, Ordering::Relaxed);
        let snapshot = self.store.call(move |db, _| {
            let revision = db.query_row("SELECT revision FROM orchestration_meta_v1 WHERE singleton=1", [], |r| r.get(0))?;
            let sql = format!("SELECT {FIELDS} FROM orchestration_current_v1 c JOIN orchestration_events_v1 e ON e.seq=c.seq WHERE {SCOPE} ORDER BY e.seq DESC LIMIT ?2");
            let mut stmt = db.prepare(&sql)?;
            let mut observations = stmt.query_map(params![scope, (LIMIT+1) as i64], row)?.collect::<rusqlite::Result<Vec<_>>>()?;
            let truncated = observations.len() > LIMIT;
            observations.truncate(LIMIT);
            let cursor = observations.first().map_or(0, |e| e.seq);
            Ok(Snapshot { revision, cursor, project_id: scope, observations, truncated })
        }).await?;
        Ok(Current {
            source: "sqlite",
            snapshot,
        })
    }

    /// Replay observations in committed order; no cache or wall clock is authoritative.
    pub async fn history(
        &self,
        projects: &ProjectService,
        project: Option<&str>,
        after: i64,
    ) -> Result<History> {
        Self::authorize(projects, project).await?;
        ensure!(after >= 0, "negative observation cursor");
        let scope = project.map(str::to_owned);
        Ok(self.store.call(move |db, _| {
            let sql = format!("SELECT {FIELDS} FROM orchestration_events_v1 e WHERE {SCOPE} AND e.seq>?2 ORDER BY e.seq LIMIT ?3");
            let mut stmt = db.prepare(&sql)?;
            let mut observations = stmt.query_map(params![scope,after,(LIMIT+1) as i64], row)?.collect::<rusqlite::Result<Vec<_>>>()?;
            let more = observations.len() > LIMIT;
            observations.truncate(LIMIT);
            let next = observations.last().map_or(after, |e| e.seq);
            Ok(History { next, more, observations })
        }).await?)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::projects::RegisterProject;
    use serde_json::json;
    use std::{fs, os::unix::fs::PermissionsExt};

    async fn fixture(root: &std::path::Path, store: StateStore) -> std::sync::Arc<ProjectService> {
        let projects = ProjectService::open(store.clone(), root.join("home"))
            .await
            .unwrap();
        for id in ["alpha", "beta"] {
            let cwd = root.join(id);
            fs::create_dir_all(&cwd).unwrap();
            projects
                .register(RegisterProject {
                    id: id.into(),
                    name: id.into(),
                    cwd,
                })
                .await
                .unwrap();
        }
        // The actual production migration runs after these domain services open.
        store
            .call(|db, _| {
                db.execute_batch(
                    "CREATE TABLE IF NOT EXISTS autonomous_tasks_v1(id TEXT PRIMARY KEY,stored TEXT NOT NULL);
                    CREATE TABLE IF NOT EXISTS harness_chats(id TEXT PRIMARY KEY,stored TEXT NOT NULL);
                    CREATE TABLE IF NOT EXISTS harness_turns(chat_id TEXT,id TEXT,stored TEXT,PRIMARY KEY(chat_id,id));
                    CREATE TABLE IF NOT EXISTS harness_takeovers(chat_id TEXT,id TEXT,stored TEXT,PRIMARY KEY(chat_id,id));",
                )?;
                Ok(())
            })
            .await
            .unwrap();
        projects
    }

    async fn task(store: &StateStore, id: &str, project: &str, state: &str) {
        let id = id.to_owned();
        let value = json!({"record":{"project_id":project,"state":state,"updated_at_ms":1000}});
        store
            .call(move |db, _| {
                db.execute(
                    "INSERT INTO autonomous_tasks_v1 VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET stored=excluded.stored",
                    params![id, value.to_string()],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn current_history_and_scope_survive_restart() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("state.db");
        let store = StateStore::open(&path).unwrap();
        let projects = fixture(root.path(), store.clone()).await;
        task(&store, "a", "alpha", "planning").await;
        let mut observations = Orchestration::open(store.clone()).await.unwrap();
        observations.redis = None;
        task(&store, "a", "alpha", "reviewing").await;
        task(&store, "b", "beta", "implementing").await;
        let a = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        assert_eq!(a.source, "sqlite");
        assert_eq!(a.snapshot.observations.len(), 1);
        assert_eq!(a.snapshot.observations[0].state, "reviewing");
        let history = observations
            .history(&projects, Some("alpha"), 0)
            .await
            .unwrap();
        assert_eq!(history.observations.len(), 2);
        assert!(history.observations[0].baseline);
        assert!(!history.observations[1].baseline);
        assert_eq!(history.next, a.snapshot.cursor);
        let all = observations.current(&projects, None).await.unwrap();
        assert_eq!(all.snapshot.observations.len(), 2);
        assert!(
            observations
                .current(&projects, Some("missing"))
                .await
                .is_err()
        );
        let cursor = history.next;
        drop(observations);
        drop(projects);
        drop(store);
        let store = StateStore::open(&path).unwrap();
        let projects = ProjectService::open(store.clone(), root.path().join("home"))
            .await
            .unwrap();
        let mut observations = Orchestration::open(store.clone()).await.unwrap();
        observations.redis = None;
        task(&store, "a", "alpha", "ready").await;
        let resumed = observations
            .history(&projects, Some("alpha"), cursor)
            .await
            .unwrap();
        assert_eq!(resumed.observations.len(), 1);
        assert_eq!(resumed.observations[0].state, "ready");
        assert!(resumed.next > cursor);
    }

    /// A deliberately inert CLI fixture exercises process IO, validation and
    /// fallback, not a live Redis server or its performance.
    #[tokio::test]
    async fn cache_rejects_poison_and_stale_values_and_recovers_from_failure() {
        let root = tempfile::tempdir().unwrap();
        let store = StateStore::open(root.path().join("state.db")).unwrap();
        let projects = fixture(root.path(), store.clone()).await;
        let mut observations = Orchestration::open(store.clone()).await.unwrap();
        let cli = root.path().join("redis-fixture");
        let cache_dir = root.path().join("cache");
        fs::create_dir(&cache_dir).unwrap();
        fs::write(
            &cli,
            format!(
                "#!/bin/sh\nwhile [ \"$1\" != GET ] && [ \"$1\" != SETEX ]; do [ \"$#\" -gt 0 ] || exit 1; shift; done\ncase \"$1\" in\nGET) /bin/cat '{}/'\"$2\"; printf '\\n';;\nSETEX) /bin/cat > '{}/'\"$2\"; printf 'OK\\n';;\nesac\n",
                cache_dir.display(),
                cache_dir.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        observations.redis = Some(Redis {
            executable: cli.clone(),
            port: 6379,
        });
        task(&store, "a", "alpha", "planning").await;
        let first = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        assert_eq!(first.source, "sqlite");
        let warm = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        assert_eq!(warm.source, "redis");
        assert_eq!(first.snapshot, warm.snapshot);
        let key = fs::read_dir(&cache_dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        fs::write(&key, b"{\"project_id\":\"beta\"}").unwrap();
        let safe = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        assert_eq!(safe.source, "sqlite");
        assert_eq!(safe.snapshot, first.snapshot);
        assert_eq!(observations.diagnostics().rejected_values, 1);
        task(&store, "a", "alpha", "ready").await;
        let new = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        assert_eq!(new.source, "sqlite");
        assert_eq!(new.snapshot.observations[0].state, "ready");
        assert!(new.snapshot.revision > first.snapshot.revision);
        fs::remove_file(&cli).unwrap();
        let fallback = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        assert_eq!(fallback.source, "sqlite");
        assert_eq!(fallback.snapshot, new.snapshot);
        assert!(observations.diagnostics().redis_errors > 0);
    }
}
