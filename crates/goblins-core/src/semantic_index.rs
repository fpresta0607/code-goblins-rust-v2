//! Opt-in local semantic repository search. Redis contains expiring vectors and
//! opaque chunk identities; SQLite owns the exact authorized source excerpts.
use crate::{
    projects::{ProjectService, bounded_text},
    redis_cache::Redis,
    repository_index::{MAX_HITS, RepositoryHit, RepositorySearch, head},
    state::{Schema, StateStore},
};
use anyhow::{Context, Result, ensure};
use redis::Value as RedisValue;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, time::Duration};
use tokio::sync::Semaphore;
use uuid::Uuid;

const MAX_CHUNKS: usize = 512;
const CHUNK_BYTES: usize = 1600;
const TTL: std::num::NonZeroU32 = std::num::NonZeroU32::new(3600).unwrap();
const TIDIED_MANIFESTS: i64 = 64;
const MAX_REPLY: usize = 8 * 1024 * 1024;
const SEMANTIC_RESERVE: usize = 5;
static REBUILDS: Semaphore = Semaphore::const_new(1);
static SEARCHES: Semaphore = Semaphore::const_new(4);

pub(crate) const SCHEMA: Schema = Schema {
    module: "semantic_index",
    migrations: &["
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
"],
};

#[derive(Clone, Debug, Serialize)]
pub struct SemanticIndex {
    pub model: String,
    pub model_digest: String,
    pub dimension: usize,
    pub chunks: usize,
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
        let Ok(model) = std::env::var("GOBLINS_EMBED_MODEL") else {
            return Ok(None);
        };
        let digest = std::env::var("GOBLINS_EMBED_DIGEST")
            .context("pin GOBLINS_EMBED_DIGEST to the installed model SHA-256")?;
        ensure!(
            !model.is_empty()
                && model.len() <= 128
                && model
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.:/".contains(&b)),
            "invalid embedding model name"
        );
        ensure!(is_digest(&digest), "invalid embedding model digest");
        let port = std::env::var("GOBLINS_EMBED_PORT")
            .unwrap_or_else(|_| "11434".into())
            .parse::<u16>()?;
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

    async fn check_model(&self) -> Result<()> {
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
        ensure!(
            models
                .iter()
                .any(|m| m["name"].as_str() == Some(&self.model)
                    && m["digest"].as_str() == Some(&self.digest)),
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

#[derive(Debug)]
struct Chunk {
    id: String,
    path: String,
    excerpt: String,
}
fn chunks(files: Vec<(String, String)>) -> Vec<Chunk> {
    let mut result = Vec::new();
    // Round robin by chunk position prevents a single large file consuming
    // the complete repository budget. Files are ordered by path by SQLite.
    let mut remaining: Vec<_> = files.iter().map(|(p, s)| (p, s.as_str(), 0usize)).collect();
    while result.len() < MAX_CHUNKS && remaining.iter().any(|(_, s, _)| !s.is_empty()) {
        for (path, rest, offset) in &mut remaining {
            if rest.is_empty() || result.len() == MAX_CHUNKS {
                continue;
            }
            let mut end = rest.len().min(CHUNK_BYTES);
            while !rest.is_char_boundary(end) {
                end -= 1;
            }
            let (text, tail) = rest.split_at(end);
            let id = hash(format!("{path}\0{offset}\0{text}").as_bytes());
            if !text.trim().is_empty() {
                result.push(Chunk {
                    id,
                    path: (*path).clone(),
                    excerpt: text.into(),
                });
            }
            *offset += end;
            *rest = tail;
        }
    }
    result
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

    async fn ensure(&self, redis: &Redis, dimension: usize) -> Result<()> {
        let mut info = redis::cmd("FT.INFO");
        info.arg(&self.name);
        if redis.request::<()>(&info).await.is_ok() {
            return Ok(());
        }
        let create = redis
            .request::<()>(
                redis::cmd("FT.CREATE")
                    .arg(&self.name)
                    .arg(&["ON", "HASH", "PREFIX", "1"])
                    .arg(&self.prefix)
                    .arg(&[
                        "SCHEMA",
                        "scope",
                        "TAG",
                        "embedding",
                        "VECTOR",
                        "HNSW",
                        "6",
                        "TYPE",
                        "FLOAT32",
                        "DIM",
                    ])
                    .arg(dimension)
                    .arg(&["DISTANCE_METRIC", "COSINE"]),
            )
            .await;
        if create.is_err() && redis.request::<()>(&info).await.is_ok() {
            // Another client can create the same deterministic index first.
            return Ok(());
        }
        create
    }

    async fn put(&self, redis: &Redis, scope: &str, id: &str, vector: &[f32]) -> Result<()> {
        ensure!(is_digest(id) && is_digest(scope), "invalid vector identity");
        let key = format!("{}{scope}:{id}", self.prefix);
        let bytes = vector_bytes(vector)?;
        redis
            .hash_expiring(
                &key,
                &[("scope", scope.as_bytes()), ("embedding", &bytes)],
                TTL,
            )
            .await
    }

    async fn holds(&self, redis: &Redis, scope: &str) -> Result<bool> {
        ensure!(is_digest(scope), "invalid vector scope");
        let reply: Vec<RedisValue> = redis
            .request(
                redis::cmd("FT.SEARCH")
                    .arg(&self.name)
                    .arg(format!("@scope:{{{scope}}}"))
                    .arg(&["LIMIT", "0", "0"]),
            )
            .await?;
        match reply.first() {
            Some(RedisValue::Int(count)) => Ok(*count > 0),
            _ => anyhow::bail!("invalid Redis count reply"),
        }
    }

    async fn nearest(&self, redis: &Redis, scope: &str, vector: &[f32]) -> Result<Vec<String>> {
        ensure!(is_digest(scope), "invalid vector scope");
        let query = format!("(@scope:{{{scope}}})=>[KNN 20 @embedding $vec AS distance]");
        let reply: Vec<RedisValue> = redis
            .request(
                redis::cmd("FT.SEARCH")
                    .arg(&self.name)
                    .arg(query)
                    .arg(&[
                        "SORTBY",
                        "distance",
                        "ASC",
                        "NOCONTENT",
                        "LIMIT",
                        "0",
                        "20",
                        "DIALECT",
                        "2",
                        "PARAMS",
                        "2",
                        "vec",
                    ])
                    .arg(vector_bytes(vector)?),
            )
            .await?;
        parse_candidates(&reply, &format!("{}{scope}:", self.prefix))
    }
}
fn parse_candidates(reply: &[RedisValue], prefix: &str) -> Result<Vec<String>> {
    ensure!(
        matches!(reply.first(), Some(RedisValue::Int(count)) if *count >= 0) && reply.len() <= 21,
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

pub(crate) async fn tidy(store: &StateStore, redis: &Redis) -> Result<()> {
    let Ok(_permit) = REBUILDS.try_acquire() else {
        return Ok(());
    };
    let (namespace, manifests) = store
        .call(|db, _| {
            let namespace: String = db.query_row(
                "SELECT namespace FROM semantic_namespace_v1 WHERE singleton=1",
                [],
                |row| row.get(0),
            )?;
            let mut statement = db.prepare(
                "SELECT project_id,model,dimension,generation FROM semantic_manifest_v1 ORDER BY project_id LIMIT ?1",
            )?;
            let manifests = statement
                .query_map([TIDIED_MANIFESTS], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, u32>(2)? as usize,
                        row.get::<_, String>(3)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((namespace, manifests))
        })
        .await?;
    let own = format!("goblins:vec:v1:{namespace}:");
    let used: BTreeSet<String> = manifests
        .iter()
        .map(|(_, model, dimension, _)| Index::new(&namespace, model, *dimension).name)
        .collect();
    let names: Vec<String> = redis.request(&redis::cmd("FT._LIST")).await?;
    for name in names
        .iter()
        .filter(|name| name.starts_with(&own) && name.ends_with(":idx") && !used.contains(*name))
    {
        redis
            .request::<()>(redis::cmd("FT.DROPINDEX").arg(name))
            .await?;
    }
    for (project_id, model, dimension, generation) in manifests {
        let index = Index::new(&namespace, &model, dimension);
        if !names.contains(&index.name) || index.holds(redis, &generation).await? {
            continue;
        }
        store
            .call(move |db, _| {
                db.execute(
                    "DELETE FROM semantic_manifest_v1 WHERE project_id=?1 AND generation=?2",
                    params![project_id, generation],
                )?;
                Ok(())
            })
            .await?;
    }
    Ok(())
}

#[derive(Clone)]
struct Manifest {
    namespace: String,
    snapshot: String,
    generation: String,
    dimension: usize,
}

fn add_semantic_hits(lexical: &mut Vec<RepositoryHit>, semantic: Vec<RepositoryHit>) {
    // Reserve room for semantic matches even when FTS fills the page.
    let mut seen: BTreeSet<_> = lexical
        .iter()
        .map(|hit| (hit.path.clone(), hit.excerpt.clone()))
        .collect();
    let semantic_slots = (MAX_HITS - lexical.len()).max(SEMANTIC_RESERVE);
    let supplement: Vec<_> = semantic
        .into_iter()
        .filter(|hit| seen.insert((hit.path.clone(), hit.excerpt.clone())))
        .take(semantic_slots)
        .collect();
    lexical.truncate(MAX_HITS - supplement.len());
    lexical.extend(supplement);
}

impl ProjectService {
    /// Owner-only explicit build. No remote embeddings, automatic downloads,
    /// or agent-initiated indexing. Existing FTS remains usable on failure.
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
        let (namespace, snapshot, files) = self.store.call(move |db, _| {
            let namespace: String = db.query_row("SELECT namespace FROM semantic_namespace_v1 WHERE singleton=1", [], |r| r.get(0))?;
            let snapshot: String = db.query_row("SELECT snapshot FROM repository_snapshots_v1 WHERE project_id=?1 AND json_extract(snapshot,'$.head')=?2", params![project_id,expected], |r| r.get(0))?;
            let mut stmt = db.prepare("SELECT path,body FROM repository_search_v1 WHERE project_id=?1 ORDER BY path LIMIT 256")?;
            let files = stmt.query_map([project_id], |r| Ok((r.get(0)?,r.get(1)?)))?.collect::<rusqlite::Result<Vec<(String,String)>>>()?;
            Ok((namespace,snapshot,files))
        }).await?;
        let chunks = chunks(files);
        ensure!(!chunks.is_empty(), "no indexed text to embed");
        let identity = embedder.identity();
        let generation =
            hash(format!("{namespace}:{id}:{revision}:{identity}:{}", Uuid::new_v4()).as_bytes());
        let dimension = tokio::time::timeout(Duration::from_secs(240), async {
            embedder.check_model().await?;
            let mut dimension = None;
            for batch in chunks.chunks(16) {
                let inputs: Vec<_> = batch
                    .iter()
                    .map(|chunk| format!("{}\n{}", chunk.path, chunk.excerpt))
                    .collect();
                let vectors = embedder.embed(&inputs).await?;
                let size = vectors[0].len();
                let index = Index::new(&namespace, &identity, size);
                if let Some(previous) = dimension {
                    ensure!(previous == size, "embedding dimension changed during build");
                } else {
                    index.ensure(redis, size).await?;
                    dimension = Some(size);
                }
                for (chunk, vector) in batch.iter().zip(vectors) {
                    ensure!(vector.len() == size, "embedding dimension mismatch");
                    index.put(redis, &generation, &chunk.id, &vector).await?;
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
            tx.execute("DELETE FROM semantic_chunks_v1 WHERE project_id=?1",[&project_id])?;
            tx.execute("INSERT INTO semantic_manifest_v1 VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(project_id) DO UPDATE SET snapshot=excluded.snapshot,model=excluded.model,generation=excluded.generation,dimension=excluded.dimension,chunks=excluded.chunks",params![project_id,snapshot,identity,generation,dimension as i64,count as i64])?;
            for chunk in chunks {
                tx.execute("INSERT INTO semantic_chunks_v1 VALUES(?1,?2,?3,?4)",params![project_id,chunk.id,chunk.path,chunk.excerpt])?;
            }
            tx.commit()?;
            Ok(())
        }).await?;
        Ok(SemanticIndex {
            model: embedder.model,
            model_digest: embedder.digest,
            dimension,
            chunks: count,
            head: revision,
        })
    }

    async fn semantic_candidates(
        &self,
        id: &str,
        query: &str,
        revision: &str,
    ) -> Result<Vec<RepositoryHit>> {
        let _permit = SEARCHES
            .try_acquire()
            .context("semantic search capacity exhausted")?;
        let embedder = Embedder::configured()?.context("local embeddings are not configured")?;
        let redis = self.redis.as_ref().context("Redis unavailable")?;
        let identity = embedder.identity();
        let project_id = id.to_owned();
        let expected = revision.to_owned();
        let manifest = self.store.call(move |db,_| {
            Ok(db.query_row("SELECT n.namespace,m.snapshot,m.generation,m.dimension FROM semantic_manifest_v1 m JOIN repository_snapshots_v1 s ON s.project_id=m.project_id AND s.snapshot=m.snapshot CROSS JOIN semantic_namespace_v1 n WHERE m.project_id=?1 AND m.model=?2 AND json_extract(s.snapshot,'$.head')=?3",params![project_id,identity,expected],|r|Ok(Manifest{namespace:r.get(0)?,snapshot:r.get(1)?,generation:r.get(2)?,dimension:r.get::<_,u32>(3)? as usize})).optional()?)
        }).await?.context("no current semantic index")?;
        ensure!(
            (8..=4096).contains(&manifest.dimension),
            "invalid stored embedding dimension"
        );
        let candidates = tokio::time::timeout(Duration::from_secs(5), async {
            embedder.check_model().await?;
            let mut vectors = embedder.embed(&[query.to_owned()]).await?;
            let vector = vectors.pop().context("empty embedding response")?;
            ensure!(
                vector.len() == manifest.dimension,
                "embedding dimension changed"
            );
            let index = Index::new(
                &manifest.namespace,
                &embedder.identity(),
                manifest.dimension,
            );
            let candidates = index.nearest(redis, &manifest.generation, &vector).await?;
            embedder.check_model().await?;
            Ok::<_, anyhow::Error>(candidates)
        })
        .await
        .context("semantic retrieval timed out")??;
        let project = self.get(id).await?;
        ensure!(
            head(&self.repo(&project.cwd).await?).await? == revision,
            "HEAD changed during retrieval"
        );
        let project_id = id.to_owned();
        Ok(self.store.call(move |db,_| {
            let mut stmt = db.prepare("SELECT c.path,c.excerpt FROM semantic_chunks_v1 c JOIN semantic_manifest_v1 m ON m.project_id=c.project_id JOIN repository_snapshots_v1 s ON s.project_id=m.project_id AND s.snapshot=m.snapshot WHERE c.project_id=?1 AND c.chunk_id=?2 AND m.generation=?3 AND m.snapshot=?4")?;
            let mut result = Vec::new();
            for candidate in candidates {
                if let Some(hit) = stmt.query_row(params![project_id,candidate,manifest.generation,manifest.snapshot],|r|Ok(RepositoryHit{path:r.get(0)?,excerpt:r.get(1)?})).optional()? {
                    result.push(hit);
                }
            }
            Ok(result)
        }).await?)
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
        if let Ok(semantic) = self
            .semantic_candidates(id, query, &result.current_head)
            .await
        {
            add_semantic_hits(&mut result.hits, semantic);
        }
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

    #[test]
    fn chunks_are_bounded_utf8_and_deterministic() {
        let files = vec![
            ("a.rs".into(), "é".repeat(4000)),
            ("b.rs".into(), "short".into()),
        ];
        let first = chunks(files.clone());
        let second = chunks(files);
        assert_eq!(first[1].path, "b.rs");
        assert_eq!(
            first.iter().map(|c| &c.id).collect::<Vec<_>>(),
            second.iter().map(|c| &c.id).collect::<Vec<_>>()
        );
        assert!(
            first
                .iter()
                .all(|c| c.excerpt.len() <= CHUNK_BYTES && is_digest(&c.id))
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

    #[test]
    fn hybrid_hits_reserve_space_for_unique_semantic_results() {
        let hit = |path: String| RepositoryHit {
            path,
            excerpt: "example".into(),
        };
        let mut lexical = (0..MAX_HITS)
            .map(|index| hit(format!("lexical-{index}")))
            .collect();
        let semantic = std::iter::once(hit("lexical-0".into()))
            .chain((0..MAX_HITS).map(|index| hit(format!("semantic-{index}"))))
            .collect();

        add_semantic_hits(&mut lexical, semantic);

        let paths: Vec<_> = lexical.iter().map(|hit| hit.path.as_str()).collect();
        assert_eq!(paths.len(), MAX_HITS);
        assert_eq!(paths[0], "lexical-0");
        assert_eq!(paths[MAX_HITS - SEMANTIC_RESERVE], "semantic-0");
        assert_eq!(paths.last(), Some(&"semantic-4"));
    }

    /// Optional integration test against an explicitly provisioned Redis 8.
    /// Uses deterministic vectors, not a claimed semantic-recall benchmark.
    #[tokio::test]
    async fn live_hnsw_scope_and_binary_search() {
        if std::env::var("GOBLINS_TEST_REDIS8").as_deref() != Ok("1") {
            return;
        }
        let redis = Redis::configured().expect("Redis 8 qualification requires a client");
        let namespace = hash(Uuid::new_v4().as_bytes());
        let index = Index::new(&namespace, &"a".repeat(64), 8);
        index.ensure(&redis, 8).await.unwrap();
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
        redis
            .request::<()>(redis::cmd("FT.DROPINDEX").arg(&index.name).arg("DD"))
            .await
            .unwrap();
    }
}
