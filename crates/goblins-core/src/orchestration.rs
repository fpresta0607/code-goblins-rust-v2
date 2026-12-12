//! Shared orchestration observations. Redis is an optional, expiring read cache.
//! No cached value is used for execution, ownership, admission or permission.
use crate::{
    projects::{ProjectService, validate_id},
    redis_cache::{Redis, Ttl},
    state::{Schema, StateStore},
};
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};

const LIMIT: usize = 256;
const CACHED_FOR: std::time::Duration = std::time::Duration::from_secs(15);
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
    #[serde(default)]
    pub goblin_name: Option<String>,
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
        goblin_name: r.get(11)?,
    })
}

const FIELDS: &str = "e.seq,e.project_id,e.kind,e.parent_id,e.entity_id,e.state,e.session_id,e.reservation_held,e.source_updated_at_ms,e.observed_at_ms,e.baseline,json_extract(goblin.stored,'$.name')";
const GOBLIN: &str = "LEFT JOIN harness_chats goblin ON e.kind IN ('turn','takeover')
    AND goblin.id=e.parent_id AND e.project_id IS
    (SELECT id FROM projects_v1 WHERE cwd=json_extract(goblin.stored,'$.spec.cwd'))";
const SCOPE: &str = "((?1 IS NULL AND e.project_id IS NULL) OR (e.project_id IS NOT NULL AND (?1 IS NULL OR e.project_id=?1) AND EXISTS(SELECT 1 FROM projects_v1 p WHERE p.id=e.project_id AND NOT EXISTS(SELECT 1 FROM project_archives_v1 a WHERE a.project_id=p.id))))";

pub struct Orchestration {
    store: StateStore,
    redis: Option<Redis>,
    redis_admission: tokio::sync::Semaphore,
    counters: Counters,
}

pub(crate) const SCHEMA: Schema = Schema {
    module: "orchestration",
    migrations: &[
        include_str!("orchestration.sql"),
        "DELETE FROM orchestration_cache_digests_v1;
         CREATE TRIGGER orchestration_revision_chat_insert_v1 AFTER INSERT ON harness_chats
         WHEN json_extract(NEW.stored,'$.name') IS NOT NULL
         BEGIN UPDATE orchestration_meta_v1 SET revision=revision+1 WHERE singleton=1; END;
         CREATE TRIGGER orchestration_revision_chat_delete_v1 AFTER DELETE ON harness_chats
         WHEN json_extract(OLD.stored,'$.name') IS NOT NULL
         BEGIN UPDATE orchestration_meta_v1 SET revision=revision+1 WHERE singleton=1; END;
         CREATE TRIGGER orchestration_revision_name_v1
         AFTER UPDATE OF stored ON harness_chats
         WHEN json_extract(OLD.stored,'$.name') IS NOT json_extract(NEW.stored,'$.name')
           OR json_extract(OLD.stored,'$.spec.cwd') IS NOT json_extract(NEW.stored,'$.spec.cwd')
         BEGIN UPDATE orchestration_meta_v1 SET revision=revision+1 WHERE singleton=1; END;",
    ],
};

impl Orchestration {
    pub async fn open(store: StateStore) -> Result<Self> {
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
            match redis.read_bytes(&key, MAX_BYTES).await {
                Ok(bytes) => {
                    if bytes.len() <= MAX_BYTES
                        && digest(&bytes) == expected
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
            if redis
                .put_value(&key, &bytes, Ttl::new(CACHED_FOR)?)
                .await
                .is_ok()
            {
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
            let sql = format!("SELECT {FIELDS} FROM orchestration_current_v1 c JOIN orchestration_events_v1 e ON e.seq=c.seq {GOBLIN} WHERE {SCOPE} ORDER BY e.seq DESC LIMIT ?2");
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
            let sql = format!("SELECT {FIELDS} FROM orchestration_events_v1 e {GOBLIN} WHERE {SCOPE} AND e.seq>?2 ORDER BY e.seq LIMIT ?3");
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
    use std::fs;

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
        {
            let database = rusqlite::Connection::open(&path).unwrap();
            database
                .pragma_update(None, "application_id", crate::state::APPLICATION_ID)
                .unwrap();
            database
                .execute_batch(crate::tasks::SCHEMA.migrations[0])
                .unwrap();
            let task =
                json!({"record":{"project_id":"alpha","state":"planning","updated_at_ms":1000}});
            database
                .execute(
                    "INSERT INTO autonomous_tasks_v1 VALUES('a',?1)",
                    [task.to_string()],
                )
                .unwrap();
        }
        let store = StateStore::open(&path).unwrap();
        let projects = fixture(root.path(), store.clone()).await;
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
        assert_eq!(history.observations[0].state, "planning");
        assert!(!history.observations[1].baseline);
        assert_eq!(history.observations[1], a.snapshot.observations[0]);
        assert_eq!(history.next, a.snapshot.cursor);
        let all = observations.current(&projects, None).await.unwrap();
        assert_eq!(all.snapshot.observations.len(), 2);
        let beta = observations
            .current(&projects, Some("beta"))
            .await
            .unwrap()
            .snapshot;
        assert_eq!(beta.observations.len(), 1);
        assert_eq!(beta.observations[0].entity_id, "b");
        assert_eq!(
            all.snapshot.observations,
            [
                beta.observations[0].clone(),
                a.snapshot.observations[0].clone()
            ]
        );
        let portfolio = observations.history(&projects, None, 0).await.unwrap();
        assert_eq!(portfolio.observations.len(), 3);
        assert_eq!(portfolio.observations[..2], history.observations);
        assert_eq!(portfolio.observations[2], beta.observations[0]);

        store.call(|db, _| {
            let transaction = db.transaction()?;
            transaction.execute("UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.state','cancelled') WHERE id='a'", [])?;
            let latest: String = transaction.query_row("SELECT state FROM orchestration_events_v1 ORDER BY seq DESC LIMIT 1", [], |row| row.get(0))?;
            assert_eq!(latest, "cancelled");
            transaction.rollback()?;
            Ok(())
        }).await.unwrap();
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
        assert!(!observations.diagnostics().enabled);
        for expected in [all.snapshot, a.snapshot, beta.clone()] {
            let cold = observations
                .current(&projects, expected.project_id.as_deref())
                .await
                .unwrap();
            assert_eq!(cold.source, "sqlite");
            assert_eq!(cold.snapshot, expected);
        }
        let replay = observations.history(&projects, None, 0).await.unwrap();
        assert_eq!(replay.observations, portfolio.observations);
        assert_eq!(replay.next, portfolio.next);
        assert!(!replay.more);
        task(&store, "a", "alpha", "ready").await;
        let resumed = observations
            .history(&projects, Some("alpha"), cursor)
            .await
            .unwrap();
        assert_eq!(resumed.observations.len(), 1);
        assert_eq!(resumed.observations[0].state, "ready");
        assert!(resumed.next > cursor);

        archive_alpha(&store).await;
        assert!(
            observations
                .current(&projects, Some("alpha"))
                .await
                .is_err()
        );
        assert!(
            observations
                .history(&projects, Some("alpha"), 0)
                .await
                .is_err()
        );
        let remaining = observations
            .current(&projects, None)
            .await
            .unwrap()
            .snapshot;
        assert_eq!(remaining.observations, beta.observations);
        let replay = observations.history(&projects, None, 0).await.unwrap();
        assert_eq!(replay.observations, remaining.observations);
    }

    async fn archive_alpha(store: &StateStore) {
        store
            .call(|db, _| {
                db.execute(
                    "INSERT INTO project_archives_v1 VALUES('alpha','archived')",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }

    async fn named_turn(
        root: &std::path::Path,
    ) -> (Orchestration, std::sync::Arc<ProjectService>, Snapshot) {
        let store = StateStore::open(root.join("state.db")).unwrap();
        let projects = fixture(root, store.clone()).await;
        let mut observations = Orchestration::open(store.clone()).await.unwrap();
        observations.redis = None;
        let chat = json!({"name":"Pip","spec":{"cwd":root.join("alpha")}});
        let turn = json!({"record":{"state":"running","updated_at_ms":1000}});
        store
            .call(move |db, _| {
                db.execute(
                    "INSERT INTO harness_chats VALUES('chat',?1)",
                    [chat.to_string()],
                )?;
                db.execute(
                    "INSERT INTO harness_turns VALUES('chat','turn',1,?1)",
                    [turn.to_string()],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let before = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap()
            .snapshot;
        assert_eq!(before.observations[0].goblin_name.as_deref(), Some("Pip"));

        (observations, projects, before)
    }

    #[tokio::test]
    async fn a_changed_goblin_name_invalidates_the_snapshot_without_inventing_a_turn() {
        let root = tempfile::tempdir().unwrap();
        let (observations, projects, before) = named_turn(root.path()).await;
        let store = &observations.store;
        store
            .call(|db, _| {
                db.execute(
                    "UPDATE harness_chats SET stored=json_remove(stored,'$.name') WHERE id='chat'",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        let after = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap()
            .snapshot;
        let replay = observations
            .history(&projects, Some("alpha"), 0)
            .await
            .unwrap();
        assert_eq!(after.observations[0].goblin_name, None);
        assert_eq!(after.observations, replay.observations);
        assert_eq!(after.cursor, before.cursor);
        assert!(
            !observations
                .revision_matches(before.revision)
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn reusing_an_archived_chat_id_cannot_attach_a_name_from_another_project() {
        let root = tempfile::tempdir().unwrap();
        let (observations, projects, before) = named_turn(root.path()).await;
        let store = &observations.store;
        store
            .call(|db, _| {
                db.execute("DELETE FROM harness_turns WHERE chat_id='chat'", [])?;
                db.execute("DELETE FROM harness_chats WHERE id='chat'", [])?;
                Ok(())
            })
            .await
            .unwrap();
        assert!(
            !observations
                .revision_matches(before.revision)
                .await
                .unwrap()
        );
        let chat = json!({"name":"beta","spec":{"cwd":root.path().join("beta")}});
        store
            .call(move |db, _| {
                db.execute(
                    "INSERT INTO harness_chats VALUES('chat',?1)",
                    [chat.to_string()],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        for scope in [Some("alpha"), None] {
            let current = observations
                .current(&projects, scope)
                .await
                .unwrap()
                .snapshot;
            let replay = observations.history(&projects, scope, 0).await.unwrap();
            assert_eq!(current.observations, replay.observations);
            assert_eq!(current.observations.len(), 1);
            assert_eq!(current.observations[0].goblin_name, None);
        }
    }

    /// Optional integration test against the same isolated Redis 8 instance as
    /// vector qualification. Bad cache contents must never become current state.
    #[tokio::test]
    #[ignore = "requires GOBLINS_TEST_REDIS8=1 and Redis 8"]
    async fn live_redis_cache_falls_back_after_expiration_eviction_and_unavailability() {
        assert_eq!(std::env::var("GOBLINS_TEST_REDIS8").as_deref(), Ok("1"));
        let root = tempfile::tempdir().unwrap();
        let store = StateStore::open(root.path().join("state.db")).unwrap();
        let projects = fixture(root.path(), store.clone()).await;
        let observations = Orchestration::open(store.clone()).await.unwrap();
        let redis = observations
            .redis
            .as_ref()
            .expect("Redis 8 must be configured");
        let namespace: String = store
            .call(|db, _| {
                Ok(
                    db.query_row("SELECT namespace FROM orchestration_meta_v1", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .await
            .unwrap();
        let key = format!("goblins:orch:v1:{namespace}:project:{}", digest(b"alpha"));
        task(&store, "a", "alpha", "planning").await;
        task(&store, "b", "beta", "reviewing").await;
        let first = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        let warm = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        assert_eq!(first.source, "sqlite");
        assert_eq!(warm.source, "redis");
        assert_eq!(first.snapshot, warm.snapshot);

        let peer = Orchestration::open(store.clone()).await.unwrap();
        let (primary, secondary) = tokio::join!(
            observations.current(&projects, Some("alpha")),
            peer.current(&projects, Some("alpha")),
        );
        for current in [primary.unwrap(), secondary.unwrap()] {
            assert_eq!(current.source, "redis");
            assert_eq!(current.snapshot, first.snapshot);
        }

        redis
            .raw::<()>(
                redis::cmd("SETEX")
                    .arg(&key)
                    .arg(CACHED_FOR.as_secs())
                    .arg(b"wrong scope".as_slice()),
            )
            .await
            .unwrap();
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

        let mut stale = first.snapshot.clone();
        stale.revision = new.snapshot.revision;
        let mut foreign = observations
            .current(&projects, Some("beta"))
            .await
            .unwrap()
            .snapshot;
        foreign.project_id = new.snapshot.project_id.clone();
        let mut poisoned = new.snapshot.clone();
        poisoned.observations[0].state = "cancelled".into();
        for forged in [stale, foreign, poisoned] {
            assert_eq!(forged.revision, new.snapshot.revision);
            let rejected = observations.diagnostics().rejected_values;
            redis
                .put_value(
                    &key,
                    &serde_json::to_vec(&forged).unwrap(),
                    Ttl::new(CACHED_FOR).unwrap(),
                )
                .await
                .unwrap();
            let safe = observations
                .current(&projects, Some("alpha"))
                .await
                .unwrap();
            assert_eq!(safe.source, "sqlite");
            assert_eq!(safe.snapshot, new.snapshot);
            assert_eq!(observations.diagnostics().rejected_values, rejected + 1);
        }

        redis.raw::<()>(redis::cmd("DEL").arg(&key)).await.unwrap();
        redis
            .raw::<()>(redis::cmd("HSET").arg(&key).arg("wrong").arg("type"))
            .await
            .unwrap();
        let fallback = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        assert_eq!(fallback.source, "sqlite");
        assert_eq!(fallback.snapshot, new.snapshot);
        assert!(observations.diagnostics().redis_errors > 0);
        let _: () = redis.raw(redis::cmd("DEL").arg(&key)).await.unwrap();
        let cached = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        assert_eq!(cached.source, "sqlite");

        let expires: bool = redis
            .raw(redis::cmd("PEXPIRE").arg(&key).arg(1))
            .await
            .unwrap();
        assert!(expires);
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let exists: bool = redis.raw(redis::cmd("EXISTS").arg(&key)).await.unwrap();
                if !exists {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the derived cache entry should expire");
        let expired = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        assert_eq!(expired.source, "sqlite");
        assert_eq!(expired.snapshot, new.snapshot);

        // Release validation gives this test a disposable Redis instance and runs
        // live checks serially because eviction and pause affect the entire server.
        let admin = Redis::configured().unwrap();
        let before: redis::InfoDict = admin.raw(redis::cmd("INFO").arg("stats")).await.unwrap();
        let mut eviction = redis::cmd("CONFIG");
        eviction.arg(("SET", "maxmemory-policy", "volatile-ttl", "maxmemory", "1"));
        admin.raw::<()>(&eviction).await.unwrap();
        let still_cached = admin.raw::<bool>(redis::cmd("EXISTS").arg(&key)).await;
        admin
            .raw::<()>(redis::cmd("CONFIG").arg((
                "SET",
                "maxmemory",
                "0",
                "maxmemory-policy",
                "noeviction",
            )))
            .await
            .unwrap();
        let after: redis::InfoDict = admin.raw(redis::cmd("INFO").arg("stats")).await.unwrap();
        assert!(
            !still_cached.unwrap(),
            "Redis should evict the expiring snapshot"
        );
        assert!(
            after.get::<u64>("evicted_keys").unwrap() > before.get::<u64>("evicted_keys").unwrap()
        );
        let evicted = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        assert_eq!(evicted.source, "sqlite");
        assert_eq!(evicted.snapshot, new.snapshot);

        // The harness operates an isolated instance. Drop only the specific
        // cache socket opened by this test, from a separate admin connection.
        let client_id: i64 = redis.raw(redis::cmd("CLIENT").arg("ID")).await.unwrap();
        let disconnected: i64 = admin
            .raw(redis::cmd("CLIENT").arg("KILL").arg("ID").arg(client_id))
            .await
            .unwrap();
        assert_eq!(disconnected, 1);
        let recovered = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                let snapshot = observations
                    .current(&projects, Some("alpha"))
                    .await
                    .unwrap();
                assert_eq!(snapshot.snapshot, new.snapshot);
                if snapshot.source == "redis" {
                    break snapshot;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("the native cache must reconnect without restarting Goblins");
        assert_eq!(recovered.snapshot, new.snapshot);
        let active_client_id: i64 = redis.raw(redis::cmd("CLIENT").arg("ID")).await.unwrap();
        assert_ne!(client_id, active_client_id);

        let errors_before = observations.diagnostics().redis_errors;
        admin
            .raw::<()>(redis::cmd("CLIENT").arg(("PAUSE", "3000", "ALL")))
            .await
            .unwrap();
        let during_outage = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        assert_eq!(during_outage.source, "sqlite");
        assert_eq!(during_outage.snapshot, new.snapshot);
        assert!(observations.diagnostics().redis_errors > errors_before);

        task(&store, "a", "alpha", "reviewing").await;
        let updated = observations
            .current(&projects, Some("alpha"))
            .await
            .unwrap();
        assert_eq!(updated.source, "sqlite");
        assert!(updated.snapshot.revision > new.snapshot.revision);
        assert_eq!(updated.snapshot.observations[0].state, "reviewing");
        tokio::time::timeout(std::time::Duration::from_secs(6), async {
            loop {
                let current = observations
                    .current(&projects, Some("alpha"))
                    .await
                    .unwrap();
                assert_eq!(current.snapshot, updated.snapshot);
                if current.source == "redis" {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("Redis should serve the updated snapshot after the pause");

        let portfolio = observations
            .current(&projects, None)
            .await
            .unwrap()
            .snapshot;
        assert_eq!(portfolio.observations.len(), 2);
        assert_eq!(
            observations.current(&projects, None).await.unwrap().source,
            "redis"
        );
        archive_alpha(&store).await;
        assert!(
            observations
                .current(&projects, Some("alpha"))
                .await
                .is_err()
        );
        let remaining = observations.current(&projects, None).await.unwrap();
        assert_eq!(remaining.source, "sqlite");
        assert!(remaining.snapshot.revision > portfolio.revision);
        let history = observations.history(&projects, None, 0).await.unwrap();
        assert_eq!(remaining.snapshot.observations, history.observations);
        assert_eq!(history.observations.len(), 1);
        assert_eq!(history.observations[0].project_id.as_deref(), Some("beta"));

        redis.raw::<()>(redis::cmd("DEL").arg(&key)).await.unwrap();
    }
}
