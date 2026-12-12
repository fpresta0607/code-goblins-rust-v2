use crate::{
    context::{self, Fallback, SemanticHits, note_vector_id},
    projects::{ContextEntry, ProjectService, bounded_text},
    redis_cache::{Redis, Ttl, VectorIndex},
    repository_index::{RepositoryHit, RepositorySearch, head, queue_upkeep},
    state::{Schema, StateStore},
};
use anyhow::{Context, Result, ensure};
use redis::Value as RedisValue;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
use uuid::Uuid;

const MAX_CHUNKS: usize = 512;
const EMBEDDED_BYTES: usize = 2 * context::CHUNK_BYTES;
const VECTORS_LIVE: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_REPLY: usize = 8 * 1024 * 1024;
const SEARCH_TIME: Duration = Duration::from_secs(5);
const NEAREST: usize = 20;
static REBUILDS: Semaphore = Semaphore::const_new(1);
static SEARCHES: Semaphore = Semaphore::const_new(4);

pub(crate) const SCHEMA: Schema = Schema {
    module: "semantic_index",
    migrations: &[
        "
CREATE TABLE IF NOT EXISTS semantic_namespace_v1(
    singleton INTEGER PRIMARY KEY CHECK(singleton=1), namespace TEXT NOT NULL
);
INSERT OR IGNORE INTO semantic_namespace_v1 VALUES(1,lower(hex(randomblob(32))));
CREATE TABLE IF NOT EXISTS semantic_manifest_v1(
    project_id TEXT PRIMARY KEY REFERENCES projects_v1(id),
    snapshot TEXT NOT NULL, model TEXT NOT NULL, generation TEXT NOT NULL,
    dimension INTEGER NOT NULL, chunks INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS semantic_chunks_v1(
    project_id TEXT NOT NULL REFERENCES semantic_manifest_v1(project_id) ON DELETE CASCADE,
    chunk_id TEXT NOT NULL, path TEXT NOT NULL, excerpt TEXT NOT NULL,
    PRIMARY KEY(project_id,chunk_id)
);
",
        "DELETE FROM semantic_chunks_v1;
DELETE FROM semantic_manifest_v1;",
    ],
};

#[derive(Clone, Debug, Serialize)]
pub struct SemanticIndex {
    pub model: String,
    pub model_digest: String,
    pub dimension: usize,
    pub chunks: usize,
    pub notes: usize,
    pub head: String,
}

#[derive(Clone)]
struct Embedder {
    client: reqwest_mcp::Client,
    model: String,
    digest: String,
    base: String,
}

impl Embedder {
    fn configured() -> Result<Option<Self>> {
        Self::from_settings(
            std::env::var("GOBLINS_EMBED_MODEL").ok(),
            std::env::var("GOBLINS_EMBED_DIGEST").ok(),
            std::env::var("GOBLINS_EMBED_PORT").ok(),
        )
    }

    fn from_settings(
        model: Option<String>,
        digest: Option<String>,
        port: Option<String>,
    ) -> Result<Option<Self>> {
        let Some(model) = model else {
            return Ok(None);
        };
        let digest = digest.context("pin GOBLINS_EMBED_DIGEST to the installed model SHA-256")?;
        ensure!(
            !model.is_empty()
                && model.len() <= 128
                && model
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.:/".contains(&b)),
            "invalid embedding model name"
        );
        ensure!(is_digest(&digest), "invalid embedding model digest");
        let port = port.as_deref().unwrap_or("11434").parse::<u16>()?;
        ensure!(port > 0, "invalid embedding port");
        let client = reqwest_mcp::Client::builder()
            .no_proxy()
            .redirect(reqwest_mcp::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()?;
        Ok(Some(Self {
            client,
            model,
            digest,
            base: format!("http://127.0.0.1:{port}"),
        }))
    }

    fn identity(&self) -> String {
        hash(format!("{}:{}", self.model, self.digest).as_bytes())
    }

    async fn is_installed(&self) -> Result<bool> {
        let value = bounded_json(
            self.client
                .get(format!("{}/api/tags", self.base))
                .send()
                .await?,
        )
        .await?;
        let models = value["models"]
            .as_array()
            .context("invalid local model list")?;
        Ok(models.iter().any(|model| self.matches_pin(model)))
    }

    fn matches_pin(&self, model: &serde_json::Value) -> bool {
        model["name"].as_str() == Some(&self.model)
            && model["digest"].as_str() == Some(&self.digest)
    }

    async fn check_model(&self) -> Result<()> {
        ensure!(
            self.is_installed().await?,
            "local embedding model is missing or changed"
        );
        Ok(())
    }

    async fn embed(&self, input: &[String]) -> Result<Vec<Vec<f32>>> {
        let value = bounded_json(
            self.client
                .post(format!("{}/api/embed", self.base))
                .json(&serde_json::json!({"model":self.model,"input":input,"truncate":false}))
                .send()
                .await?,
        )
        .await?;
        let response: EmbeddingReply = serde_json::from_value(value)?;
        ensure!(
            response.model == self.model && response.embeddings.len() == input.len(),
            "embedding response identity or count mismatch"
        );
        for vector in &response.embeddings {
            vector_bytes(vector)?;
        }
        Ok(response.embeddings)
    }
}

#[derive(Deserialize)]
struct EmbeddingReply {
    model: String,
    embeddings: Vec<Vec<f32>>,
}

async fn bounded_json(mut response: reqwest_mcp::Response) -> Result<serde_json::Value> {
    response = response.error_for_status()?;
    ensure!(
        response
            .content_length()
            .is_none_or(|n| n <= MAX_REPLY as u64),
        "local embedding response too large"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len().saturating_add(chunk.len()) <= MAX_REPLY,
            "local embedding response too large"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn is_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn vector_bytes(vector: &[f32]) -> Result<Vec<u8>> {
    ensure!(
        (8..=4096).contains(&vector.len()),
        "unsupported embedding dimension"
    );
    ensure!(
        vector.iter().all(|v| v.is_finite()) && vector.iter().any(|v| *v != 0.0),
        "invalid embedding vector"
    );
    Ok(vector
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect())
}
fn embedded_text(path_or_title: &str, body: &str) -> String {
    let mut end = body.len().min(EMBEDDED_BYTES);
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    format!("{path_or_title}\n{}", &body[..end])
}
fn notes_scope(generation: &str) -> String {
    hash(format!("{generation}:notes").as_bytes())
}

fn round_robin(chunks: Vec<(String, String, String)>) -> Vec<(String, String)> {
    let mut by_path: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (id, path, body) in chunks {
        by_path
            .entry(path.clone())
            .or_default()
            .push((id, embedded_text(&path, &body)));
    }
    let mut queues: Vec<_> = by_path
        .into_values()
        .map(|chunks| chunks.into_iter())
        .collect();
    let mut chosen = Vec::new();
    while chosen.len() < MAX_CHUNKS {
        let before = chosen.len();
        for queue in &mut queues {
            if chosen.len() == MAX_CHUNKS {
                break;
            }
            if let Some(next) = queue.next() {
                chosen.push(next);
            }
        }
        if chosen.len() == before {
            break;
        }
    }
    chosen
}

struct Index {
    name: String,
    prefix: String,
}
impl Index {
    fn new(namespace: &str, model: &str, dimension: usize) -> Self {
        let prefix = format!("goblins:vec:v1:{namespace}:{model}:{dimension}:doc:");
        Self {
            name: format!("goblins:vec:v1:{namespace}:{model}:{dimension}:idx"),
            prefix,
        }
    }

    async fn ensure(
        &self,
        redis: &Redis,
        store: &StateStore,
        model: &str,
        dimension: usize,
    ) -> Result<()> {
        redis
            .ensure_index(
                store,
                &VectorIndex {
                    name: &self.name,
                    prefix: &self.prefix,
                    model,
                    dimension,
                },
            )
            .await
    }

    async fn put(&self, redis: &Redis, scope: &str, id: &str, vector: &[f32]) -> Result<()> {
        ensure!(is_digest(id) && is_digest(scope), "invalid vector identity");
        let key = format!("{}{scope}:{id}", self.prefix);
        redis
            .put_vectors(&key, scope, &vector_bytes(vector)?, Ttl::new(VECTORS_LIVE)?)
            .await
    }

    async fn nearest(&self, redis: &Redis, scope: &str, vector: &[f32]) -> Result<Vec<String>> {
        ensure!(is_digest(scope), "invalid vector scope");
        let query = format!("(@scope:{{{scope}}})=>[KNN {NEAREST} @embedding $vec AS distance]");
        let reply = redis
            .nearest(&self.name, &query, &vector_bytes(vector)?, NEAREST)
            .await?;
        parse_candidates(&reply, &format!("{}{scope}:", self.prefix))
    }
}
fn parse_candidates(reply: &[RedisValue], prefix: &str) -> Result<Vec<String>> {
    ensure!(
        matches!(reply.first(), Some(RedisValue::Int(count)) if *count >= 0)
            && reply.len() <= NEAREST + 1,
        "invalid vector search count"
    );
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for item in &reply[1..] {
        let RedisValue::BulkString(key) = item else {
            anyhow::bail!("invalid Redis vector key");
        };
        let id = std::str::from_utf8(key)?
            .strip_prefix(prefix)
            .context("Redis returned an out-of-scope key")?;
        ensure!(is_digest(id), "invalid Redis chunk identity");
        if seen.insert(id.to_owned()) {
            result.push(id.to_owned());
        }
    }
    Ok(result)
}

struct Manifest {
    namespace: String,
    model: String,
    generation: String,
    dimension: usize,
    chunks: usize,
}

async fn manifest_at(
    store: &StateStore,
    project_id: &str,
    revision: &str,
) -> Result<Option<Manifest>> {
    let (project_id, revision) = (project_id.to_owned(), revision.to_owned());
    Ok(store
        .call(move |db, _| {
            Ok(db
                .query_row(
                    "SELECT n.namespace,m.model,m.generation,m.dimension,m.chunks FROM semantic_manifest_v1 m JOIN repository_snapshots_v1 s ON s.project_id=m.project_id AND s.snapshot=m.snapshot CROSS JOIN semantic_namespace_v1 n WHERE m.project_id=?1 AND json_extract(s.snapshot,'$.head')=?2",
                    params![project_id, revision],
                    |r| {
                        Ok(Manifest {
                            namespace: r.get(0)?,
                            model: r.get(1)?,
                            generation: r.get(2)?,
                            dimension: r.get::<_, u32>(3)? as usize,
                            chunks: r.get::<_, u32>(4)? as usize,
                        })
                    },
                )
                .optional()?)
        })
        .await?)
}

fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub(crate) async fn hits(
    store: &StateStore,
    redis: &Redis,
    project_id: &str,
    revision: &str,
    query: &str,
) -> Result<std::result::Result<SemanticHits, Fallback>> {
    let embedder = match Embedder::configured() {
        Ok(Some(embedder)) => embedder,
        Ok(None) | Err(_) => return Ok(Err(Fallback::ModelAbsent)),
    };
    let Some(manifest) = manifest_at(store, project_id, revision).await? else {
        return Ok(Err(Fallback::IndexStale));
    };
    if manifest.model != embedder.identity() {
        return Ok(Err(Fallback::ModelChanged));
    }
    if !(8..=4096).contains(&manifest.dimension) {
        return Ok(Err(Fallback::DimensionChanged));
    }
    let Ok(_permit) = SEARCHES.try_acquire() else {
        return Ok(Err(Fallback::Busy));
    };
    let index = Index::new(&manifest.namespace, &manifest.model, manifest.dimension);
    let notes_scope = notes_scope(&manifest.generation);
    let searched = tokio::time::timeout(SEARCH_TIME, async {
        match embedder.is_installed().await {
            Ok(true) => {}
            Ok(false) => return Err(Fallback::ModelChanged),
            Err(_) => return Err(Fallback::ModelAbsent),
        }
        let embedding = Instant::now();
        let vector = embedder
            .embed(&[query.to_owned()])
            .await
            .map_err(|_| Fallback::ModelAbsent)?
            .pop()
            .ok_or(Fallback::ModelAbsent)?;
        let embed_ms = elapsed_ms(embedding);
        if vector.len() != manifest.dimension {
            return Err(Fallback::DimensionChanged);
        }
        let searching = Instant::now();
        let code = index
            .nearest(redis, &manifest.generation, &vector)
            .await
            .map_err(|_| Fallback::RedisError)?;
        let notes = index
            .nearest(redis, &notes_scope, &vector)
            .await
            .map_err(|_| Fallback::RedisError)?;
        let knn_ms = elapsed_ms(searching);
        if code.is_empty() && manifest.chunks > 0 {
            return Err(Fallback::VectorsExpired);
        }
        if !embedder.is_installed().await.unwrap_or(false) {
            return Err(Fallback::ModelChanged);
        }
        Ok(SemanticHits {
            code,
            notes,
            embed_ms,
            knn_ms,
        })
    })
    .await
    .unwrap_or(Err(Fallback::Timeout));
    let searched = match searched {
        Ok(hits) => hits,
        Err(Fallback::VectorsExpired) => {
            let project_id = project_id.to_owned();
            store
                .call(move |db, clock| {
                    queue_upkeep(db, &project_id, true, clock.now_ms())?;
                    Ok(())
                })
                .await?;
            return Ok(Err(Fallback::VectorsExpired));
        }
        Err(reason) => return Ok(Err(reason)),
    };
    let name = index.name.clone();
    store
        .call(move |db, clock| {
            let now = clock.now_ms();
            db.execute(
                "UPDATE redis_indexes_v1 SET last_used_ms=?2 WHERE name=?1 AND last_used_ms<?2-60000",
                params![name, now],
            )?;
            Ok(())
        })
        .await?;
    Ok(Ok(searched))
}

impl ProjectService {
    pub(crate) async fn keep_semantic_index_current(
        &self,
        id: &str,
        revision: &str,
        is_forced: bool,
    ) -> Result<()> {
        if self.redis.is_none() || Embedder::configured()?.is_none() {
            return Ok(());
        }
        if !is_forced && manifest_at(&self.store, id, revision).await?.is_some() {
            return Ok(());
        }
        self.refresh_semantic_index(id).await.map(|_| ())
    }

    pub async fn refresh_semantic_index(&self, id: &str) -> Result<SemanticIndex> {
        let _permit = REBUILDS
            .try_acquire()
            .context("another semantic index is building")?;
        let embedder = Embedder::configured()?.context("local embeddings are not configured")?;
        let redis = self
            .redis
            .as_ref()
            .context("local Redis is not configured")?;
        let project = self.get(id).await?;
        let revision = head(&self.repo(&project.cwd).await?).await?;
        let project_id = id.to_owned();
        let expected = revision.clone();
        let (namespace, snapshot, chunks) = self.store.call(move |db, _| {
            let namespace: String = db.query_row("SELECT namespace FROM semantic_namespace_v1 WHERE singleton=1", [], |r| r.get(0))?;
            let snapshot: String = db.query_row("SELECT snapshot FROM repository_snapshots_v1 WHERE project_id=?1 AND json_extract(snapshot,'$.head')=?2", params![project_id,expected], |r| r.get(0))?;
            let mut stmt = db.prepare("SELECT chunk_id,path,body FROM repository_chunks_v1 WHERE project_id=?1 ORDER BY path,start_line")?;
            let chunks = stmt.query_map([project_id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?.collect::<rusqlite::Result<Vec<(String,String,String)>>>()?;
            Ok((namespace,snapshot,chunks))
        }).await?;
        let chunks = round_robin(chunks);
        ensure!(!chunks.is_empty(), "no indexed text to embed");
        let mut notes: Vec<ContextEntry> = self.context(id).await?;
        notes.extend(self.repository_notes(id, &revision).await?.notes);
        let identity = embedder.identity();
        let generation =
            hash(format!("{namespace}:{id}:{revision}:{identity}:{}", Uuid::new_v4()).as_bytes());
        let notes_scope = notes_scope(&generation);
        let note_inputs: Vec<(String, String)> = notes
            .iter()
            .map(|note| {
                (
                    note_vector_id(id, note),
                    embedded_text(&note.title, &note.body),
                )
            })
            .collect();
        let dimension = tokio::time::timeout(Duration::from_secs(240), async {
            embedder.check_model().await?;
            let mut dimension = None;
            for (scope, inputs) in [(&generation, &chunks), (&notes_scope, &note_inputs)] {
                for batch in inputs.chunks(16) {
                    let texts: Vec<String> = batch.iter().map(|(_, text)| text.clone()).collect();
                    let vectors = embedder.embed(&texts).await?;
                    let size = vectors[0].len();
                    let index = Index::new(&namespace, &identity, size);
                    if let Some(previous) = dimension {
                        ensure!(previous == size, "embedding dimension changed during build");
                    } else {
                        index.ensure(redis, &self.store, &identity, size).await?;
                        dimension = Some(size);
                    }
                    for ((vector_id, _), vector) in batch.iter().zip(vectors) {
                        ensure!(vector.len() == size, "embedding dimension mismatch");
                        index.put(redis, scope, vector_id, &vector).await?;
                    }
                }
            }
            embedder.check_model().await?;
            dimension.context("no embedding vectors")
        })
        .await
        .context("semantic indexing exceeded time budget")??;
        let _guard = self.mutations.lock().await;
        self.get(id).await?;
        ensure!(
            head(&self.repo(&project.cwd).await?).await? == revision,
            "HEAD changed during semantic indexing"
        );
        let count = chunks.len();
        let project_id = id.to_owned();
        self.store.call(move |db, _| {
            let tx = db.transaction()?;
            let current: Option<String> = tx.query_row("SELECT snapshot FROM repository_snapshots_v1 WHERE project_id=?1", [&project_id], |r|r.get(0)).optional()?;
            if current.as_deref() != Some(snapshot.as_str()) {
                return Err(crate::state::StateError::InvalidInput("repository index changed during semantic build".into()));
            }
            tx.execute("INSERT INTO semantic_manifest_v1 VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(project_id) DO UPDATE SET snapshot=excluded.snapshot,model=excluded.model,generation=excluded.generation,dimension=excluded.dimension,chunks=excluded.chunks",params![project_id,snapshot,identity,generation,dimension as i64,count as i64])?;
            tx.commit()?;
            Ok(())
        }).await?;
        Ok(SemanticIndex {
            model: embedder.model,
            model_digest: embedder.digest,
            dimension,
            chunks: count,
            notes: note_inputs.len(),
            head: revision,
        })
    }

    pub async fn hybrid_repository_search(
        &self,
        id: &str,
        query: &str,
    ) -> Result<RepositorySearch> {
        bounded_text(query, 512, false)?;
        let mut result = self.search_repository_index(id, query).await?;
        if result.stale || result.snapshot.is_none() {
            return Ok(result);
        }
        let Some(redis) = self.redis.as_ref() else {
            return Ok(result);
        };
        let Ok(semantic) = hits(&self.store, redis, id, &result.current_head, query).await? else {
            return Ok(result);
        };
        let keyword: Vec<String> = result.hits.iter().map(|hit| hit.chunk_id.clone()).collect();
        let fused = context::fuse(&keyword, &semantic.code, context::SEARCH_PAGE);
        let mut found: BTreeMap<String, RepositoryHit> = result
            .hits
            .drain(..)
            .map(|hit| (hit.chunk_id.clone(), hit))
            .collect();
        let missing: Vec<String> = fused
            .iter()
            .map(|(id, _)| id.clone())
            .filter(|chunk| !found.contains_key(chunk))
            .collect();
        for hit in self
            .repository_hits(id, &result.current_head, &missing)
            .await?
        {
            found.insert(hit.chunk_id.clone(), hit);
        }
        result.hits = fused
            .into_iter()
            .filter_map(|(chunk, _)| found.remove(&chunk))
            .collect();
        let project = self.get(id).await?;
        let observed = head(&self.repo(&project.cwd).await?).await?;
        if observed != result.current_head {
            result.current_head = observed;
            result.stale = true;
            result.hits.clear();
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod provenance;
    mod qualification;

    #[test]
    fn embedding_takes_files_in_turns_and_bounds_each_text() {
        let chunks = (0..3)
            .flat_map(|chunk| {
                ["a.rs", "b.rs"].map(|path| {
                    (
                        format!("{path}-{chunk}"),
                        path.to_owned(),
                        "é".repeat(EMBEDDED_BYTES),
                    )
                })
            })
            .collect();
        let chosen = round_robin(chunks);
        let order: Vec<&str> = chosen.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(
            order,
            ["a.rs-0", "b.rs-0", "a.rs-1", "b.rs-1", "a.rs-2", "b.rs-2"]
        );
        assert!(
            chosen
                .iter()
                .all(|(_, text)| text.len() <= EMBEDDED_BYTES + "a.rs\n".len())
        );
    }

    #[test]
    fn binary_vectors_and_scope_rejection() {
        let vector = vec![1.0; 8];
        assert_eq!(&vector_bytes(&vector).unwrap()[..4], &1.0_f32.to_le_bytes());
        assert!(vector_bytes(&[f32::NAN; 8]).is_err());
        assert!(vector_bytes(&[0.0; 8]).is_err());
        let key = RedisValue::BulkString(format!("scope:{}", "a".repeat(64)).into_bytes());
        assert_eq!(
            parse_candidates(&[RedisValue::Int(2), key.clone(), key], "scope:")
                .unwrap()
                .len(),
            1
        );
        assert!(
            parse_candidates(
                &[
                    RedisValue::Int(1),
                    RedisValue::BulkString(format!("other:{}", "b".repeat(64)).into_bytes())
                ],
                "scope:"
            )
            .is_err()
        );
    }

    #[tokio::test]
    #[ignore = "requires GOBLINS_TEST_REDIS8=1 and Redis 8"]
    async fn live_redis_hnsw_scope_and_binary_search() {
        assert_eq!(std::env::var("GOBLINS_TEST_REDIS8").as_deref(), Ok("1"));
        let redis = Redis::configured().expect("Redis 8 qualification requires a client");
        let root = tempfile::tempdir().unwrap();
        let store = StateStore::open(root.path().join("state.sqlite3")).unwrap();
        let namespace = hash(Uuid::new_v4().as_bytes());
        let model = "a".repeat(64);
        let index = Index::new(&namespace, &model, 8);
        index.ensure(&redis, &store, &model, 8).await.unwrap();
        let scope = "b".repeat(64);
        let other = "c".repeat(64);
        let id = "d".repeat(64);
        let other_id = "e".repeat(64);
        let distant_id = "f".repeat(64);
        let vector = vec![1.0; 8];
        index.put(&redis, &scope, &id, &vector).await.unwrap();
        index
            .put(&redis, &scope, &distant_id, &[-1.0; 8])
            .await
            .unwrap();
        index.put(&redis, &other, &other_id, &vector).await.unwrap();
        let peer = Redis::configured().unwrap();
        let expected = [id, distant_id];
        let expected_other = [other_id];
        let start = std::time::Instant::now();
        let mut latencies = [std::time::Duration::ZERO; 20];
        for latency in &mut latencies {
            let batch_started = std::time::Instant::now();
            let (primary, secondary) = tokio::join!(
                index.nearest(&redis, &scope, &vector),
                index.nearest(&peer, &other, &vector),
            );
            *latency = batch_started.elapsed();
            assert_eq!(primary.unwrap(), expected);
            assert_eq!(secondary.unwrap(), expected_other);
        }
        let elapsed = start.elapsed();
        latencies.sort_unstable();
        println!(
            "Redis HNSW two-client fixture: {} searches, {:.2} searches/s, paired search p95 {:.2} ms",
            latencies.len() * 2,
            (latencies.len() * 2) as f64 / elapsed.as_secs_f64(),
            latencies[18].as_secs_f64() * 1000.0,
        );
        drop_index(&redis, &index).await;
    }

    async fn drop_index(redis: &Redis, index: &Index) {
        redis
            .raw::<()>(redis::cmd("FT.DROPINDEX").arg(&index.name).arg("DD"))
            .await
            .unwrap();
    }

    async fn commit_files(root: &std::path::Path, files: &[(&str, &str)]) {
        let repo = crate::workspace::Repo::checkout(root);
        let identity = [
            "-c",
            "commit.gpgsign=false",
            "-c",
            "user.name=Goblins Fixture",
            "-c",
            "user.email=test@example.invalid",
        ];
        for (path, text) in files {
            std::fs::write(root.join(path), text).unwrap();
        }
        crate::projects::git_read(&repo, &["add", "--", "."], 4096)
            .await
            .unwrap()
            .checked()
            .unwrap();
        let mut commit = identity.to_vec();
        commit.extend(["commit", "-qm", "fixture"]);
        crate::projects::git_read(&repo, &commit, 4096)
            .await
            .unwrap()
            .checked()
            .unwrap();
    }

    async fn indexed_projects(
        root: &std::path::Path,
        projects: &[(&str, &[(&str, &str)])],
    ) -> std::sync::Arc<ProjectService> {
        let store = StateStore::open(root.join("state.sqlite3")).unwrap();
        let service = ProjectService::open(store, root.join("state"))
            .await
            .unwrap();
        for (id, files) in projects {
            let path = root.join(id);
            std::fs::create_dir(&path).unwrap();
            let repo = crate::workspace::Repo::checkout(&path);
            crate::projects::git_read(&repo, &["init", "-q", "-b", "main"], 4096)
                .await
                .unwrap()
                .checked()
                .unwrap();
            commit_files(&path, files).await;
            service
                .register(crate::projects::RegisterProject {
                    id: (*id).into(),
                    name: (*id).into(),
                    cwd: path,
                })
                .await
                .unwrap();
            service.refresh_repository_index(id).await.unwrap();
        }
        service
    }

    async fn live_projects(
        root: &std::path::Path,
        projects: &[(&str, &[(&str, &str)])],
    ) -> std::sync::Arc<ProjectService> {
        assert_eq!(std::env::var("GOBLINS_TEST_EMBEDDING").as_deref(), Ok("1"));
        let service = indexed_projects(root, projects).await;
        for (id, _) in projects {
            service.refresh_semantic_index(id).await.unwrap();
        }
        service
    }

    async fn live_head(projects: &ProjectService, id: &str) -> String {
        let project = projects.get(id).await.unwrap();
        head(&projects.repo(&project.cwd).await.unwrap())
            .await
            .unwrap()
    }

    async fn live_chunk_ids(projects: &ProjectService, id: &str) -> BTreeSet<String> {
        let id = id.to_owned();
        projects
            .store
            .call(move |db, _| {
                let mut statement =
                    db.prepare("SELECT chunk_id FROM repository_chunks_v1 WHERE project_id=?1")?;
                let ids = statement
                    .query_map([id], |row| row.get(0))?
                    .collect::<rusqlite::Result<BTreeSet<String>>>()?;
                Ok(ids)
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    #[ignore = "requires GOBLINS_TEST_EMBEDDING=1 and Ollama and Redis 8"]
    async fn live_a_moved_revision_never_reads_the_old_semantic_index() {
        let root = tempfile::tempdir().unwrap();
        let projects = live_projects(
            root.path(),
            &[("alpha", &[("travel.txt", "The train arrives at noon.\n")])],
        )
        .await;
        let redis = projects.redis.as_ref().unwrap();
        let original = live_head(&projects, "alpha").await;
        let query = "train schedule";
        let before = hits(&projects.store, redis, "alpha", &original, query)
            .await
            .unwrap()
            .unwrap();

        commit_files(
            &root.path().join("alpha"),
            &[("travel.txt", "The train arrives at midnight.\n")],
        )
        .await;
        let moved = live_head(&projects, "alpha").await;
        let stale = hits(&projects.store, redis, "alpha", &moved, query)
            .await
            .unwrap();
        projects.refresh_repository_index("alpha").await.unwrap();
        let refreshed = projects.refresh_semantic_index("alpha").await.unwrap();
        let after = hits(&projects.store, redis, "alpha", &moved, query)
            .await
            .unwrap()
            .unwrap();

        assert_ne!(original, moved);
        assert_eq!(stale.err(), Some(Fallback::IndexStale));
        assert_eq!(refreshed.head, moved);
        assert_eq!(before.code.len(), 1);
        assert_eq!(after.code.len(), 1);
        assert_ne!(before.code, after.code);
        assert!(
            live_chunk_ids(&projects, "alpha")
                .await
                .contains(&after.code[0])
        );
    }

    #[tokio::test]
    #[ignore = "requires GOBLINS_TEST_EMBEDDING=1 and Ollama and Redis 8"]
    async fn live_expired_vectors_fall_back_with_the_reason() {
        let root = tempfile::tempdir().unwrap();
        let projects = live_projects(
            root.path(),
            &[(
                "alpha",
                &[(
                    "vehicles.md",
                    "A battery-powered car runs on rechargeable cells.\n",
                )],
            )],
        )
        .await;
        let redis = projects.redis.as_ref().expect("the live test needs Redis");
        let revision = live_head(&projects, "alpha").await;
        let query = "electric automobile";
        let before = hits(&projects.store, redis, "alpha", &revision, query)
            .await
            .unwrap();
        let namespace: String = projects
            .store
            .call(|db, _| {
                Ok(db.query_row(
                    "SELECT namespace FROM semantic_namespace_v1 WHERE singleton=1",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap();
        let keys: Vec<String> = redis
            .raw(redis::cmd("KEYS").arg(format!("goblins:vec:v1:{namespace}:*:doc:*")))
            .await
            .unwrap();
        for key in &keys {
            let _: () = redis.raw(redis::cmd("DEL").arg(key)).await.unwrap();
        }

        let expired = hits(&projects.store, redis, "alpha", &revision, query)
            .await
            .unwrap();
        let is_queued: bool = projects
            .store
            .call(|db, _| {
                Ok(db.query_row(
                    "SELECT vectors_expired=1 AND due_at_ms IS NOT NULL FROM repository_index_upkeep_v1 WHERE project_id='alpha'",
                    [],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap();
        let rebuilt = projects.run_index_upkeep().await.unwrap();
        let after = hits(&projects.store, redis, "alpha", &revision, query)
            .await
            .unwrap();

        assert!(before.is_ok());
        assert!(!keys.is_empty());
        assert_eq!(expired.err(), Some(Fallback::VectorsExpired));
        assert!(is_queued);
        assert_eq!(rebuilt.as_deref(), Some("alpha"));
        assert!(after.is_ok());
    }

    #[tokio::test]
    #[ignore = "requires GOBLINS_TEST_EMBEDDING=1 and Ollama and Redis 8"]
    async fn live_changed_model_or_dimension_never_reads_the_old_index() {
        let root = tempfile::tempdir().unwrap();
        let projects = live_projects(
            root.path(),
            &[(
                "alpha",
                &[(
                    "vehicles.md",
                    "A battery-powered car runs on rechargeable cells.\n",
                )],
            )],
        )
        .await;
        let redis = projects.redis.as_ref().expect("the live test needs Redis");
        let revision = live_head(&projects, "alpha").await;
        let query = "electric automobile";
        let change = |statement: &'static str| {
            projects.store.call(move |db, _| {
                db.execute(statement, [])?;
                Ok(())
            })
        };

        change("UPDATE semantic_manifest_v1 SET model=lower(hex(randomblob(32))) WHERE project_id='alpha'")
            .await
            .unwrap();
        let other_model = hits(&projects.store, redis, "alpha", &revision, query)
            .await
            .unwrap();
        projects.refresh_semantic_index("alpha").await.unwrap();
        change("UPDATE semantic_manifest_v1 SET dimension=dimension+1 WHERE project_id='alpha'")
            .await
            .unwrap();
        let other_dimension = hits(&projects.store, redis, "alpha", &revision, query)
            .await
            .unwrap();

        assert_eq!(other_model.err(), Some(Fallback::ModelChanged));
        assert_eq!(other_dimension.err(), Some(Fallback::DimensionChanged));
    }

    #[tokio::test]
    #[ignore = "requires GOBLINS_TEST_EMBEDDING=1 and Ollama and Redis 8"]
    async fn live_two_projects_never_share_semantic_hits() {
        let root = tempfile::tempdir().unwrap();
        let projects = live_projects(
            root.path(),
            &[
                (
                    "alpha",
                    &[(
                        "vehicles.md",
                        "A battery-powered car runs on rechargeable cells.\n",
                    )],
                ),
                (
                    "beta",
                    &[(
                        "charging.md",
                        "Electric automobiles charge at public stations.\n",
                    )],
                ),
            ],
        )
        .await;
        let redis = projects.redis.as_ref().expect("the live test needs Redis");
        let query = "electric automobile charging";

        let mut found = BTreeMap::new();
        for id in ["alpha", "beta"] {
            let revision = live_head(&projects, id).await;
            let Ok(semantic) = hits(&projects.store, redis, id, &revision, query)
                .await
                .unwrap()
            else {
                panic!("{id} served no semantic hits");
            };
            found.insert(id, semantic.code);
        }

        let alpha = live_chunk_ids(&projects, "alpha").await;
        let beta = live_chunk_ids(&projects, "beta").await;
        assert!(alpha.is_disjoint(&beta));
        assert!(!found["alpha"].is_empty() && !found["beta"].is_empty());
        assert!(found["alpha"].iter().all(|chunk| alpha.contains(chunk)));
        assert!(found["beta"].iter().all(|chunk| beta.contains(chunk)));
    }
}
