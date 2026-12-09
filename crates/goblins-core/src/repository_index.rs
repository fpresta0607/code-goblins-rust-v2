//! Opt-in, bounded retrieval from a registered repository's committed HEAD.
//! Git owns object access; SQLite FTS5 owns indexing. No provider or network
//! service is needed. An old index is never silently treated as current.
use crate::{
    context::{self, CodeChunk, chunk_row, line_chunks},
    projects::{ProjectService, bounded_text, git_read},
    state::Schema,
    workspace::Repo,
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{path::Path, time::Duration};

const MAX_FILE_BYTES: usize = 64 * 1024;
const MAX_INDEX_BYTES: usize = 8 * 1024 * 1024;
const MAX_FILES: usize = 256;
const MAX_TREE_BYTES: usize = 2 * 1024 * 1024;
const HEAD_CHECK_EVERY_MS: i64 = 60_000;
const MAX_UPKEEP_ERROR: usize = 2048;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RepositorySnapshot {
    pub head: String,
    pub indexed_at_ms: i64,
    pub indexed_files: usize,
    pub indexed_bytes: usize,
    pub skipped_files: usize,
}

const EXCERPT_BYTES: usize = 2048;

#[derive(Debug, Serialize)]
pub struct RepositoryHit {
    pub project_id: String,
    pub path: String,
    pub commit: String,
    pub blob: String,
    pub start_line: u32,
    pub end_line: u32,
    pub sha256: String,
    pub chunk_id: String,
    pub excerpt: String,
}
impl RepositoryHit {
    fn of(project_id: &str, commit: &str, chunk: CodeChunk) -> Self {
        let mut end = chunk.body.len().min(EXCERPT_BYTES);
        while !chunk.body.is_char_boundary(end) {
            end -= 1;
        }
        Self {
            project_id: project_id.to_owned(),
            excerpt: chunk.body[..end].to_owned(),
            path: chunk.path,
            commit: commit.to_owned(),
            blob: chunk.blob,
            start_line: chunk.start_line,
            end_line: chunk.end_line,
            sha256: chunk.sha256,
            chunk_id: chunk.chunk_id,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct RepositorySearch {
    pub current_head: String,
    pub snapshot: Option<RepositorySnapshot>,
    pub stale: bool,
    pub hits: Vec<RepositoryHit>,
}

pub(crate) const SCHEMA: Schema = Schema {
    module: "repository_index",
    migrations: &["CREATE TABLE IF NOT EXISTS repository_snapshots_v1 (
                project_id TEXT PRIMARY KEY REFERENCES projects_v1(id),
                snapshot TEXT NOT NULL CHECK(json_valid(snapshot))
            );
            CREATE VIRTUAL TABLE IF NOT EXISTS repository_search_v1
                USING fts5(project_id UNINDEXED, path, body);",
        "CREATE VIRTUAL TABLE IF NOT EXISTS repository_chunks_v1
                USING fts5(project_id UNINDEXED, chunk_id UNINDEXED, path, blob UNINDEXED, start_line UNINDEXED, end_line UNINDEXED, sha256 UNINDEXED, body);
            CREATE TABLE IF NOT EXISTS repository_index_choice_v1(project_id TEXT PRIMARY KEY REFERENCES projects_v1(id), chosen_at_ms INTEGER NOT NULL);
            INSERT OR IGNORE INTO repository_index_choice_v1(project_id,chosen_at_ms) SELECT project_id,0 FROM repository_snapshots_v1;
            DELETE FROM repository_snapshots_v1;
            DELETE FROM repository_search_v1;",
        "CREATE TABLE IF NOT EXISTS repository_index_upkeep_v1(
                project_id TEXT PRIMARY KEY REFERENCES projects_v1(id),
                due_at_ms INTEGER,
                vectors_expired INTEGER NOT NULL DEFAULT 0 CHECK(vectors_expired IN (0,1)),
                checked_at_ms INTEGER NOT NULL DEFAULT 0,
                error TEXT CHECK(error IS NULL OR length(CAST(error AS BLOB)) <= 2048)
            );"],
};

pub(crate) fn queue_upkeep(
    db: &Connection,
    project_id: &str,
    is_vectors_expired: bool,
    now_ms: i64,
) -> rusqlite::Result<bool> {
    Ok(db.execute(
        "INSERT INTO repository_index_upkeep_v1(project_id,due_at_ms,vectors_expired) SELECT project_id,?2,?3 FROM repository_index_choice_v1 WHERE project_id=?1 ON CONFLICT(project_id) DO UPDATE SET due_at_ms=coalesce(due_at_ms,excluded.due_at_ms),vectors_expired=max(vectors_expired,excluded.vectors_expired)",
        params![project_id, now_ms, is_vectors_expired],
    )? > 0)
}

fn clipped(error: &anyhow::Error) -> String {
    let text = format!("{error:#}");
    let mut end = text.len().min(MAX_UPKEEP_ERROR);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

fn valid_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) async fn head(repo: &Repo) -> Result<String> {
    let top = git_read(
        repo,
        &["--no-replace-objects", "rev-parse", "--show-toplevel"],
        8192,
    )
    .await?
    .checked()?;
    let top = std::str::from_utf8(&top)?.trim_end_matches('\n');
    ensure!(
        Path::new(top) == repo.path(),
        "indexing requires the registered Git root"
    );
    let revision = git_read(
        repo,
        &["--no-replace-objects", "rev-parse", "--verify", "HEAD"],
        128,
    )
    .await?
    .checked()?;
    let revision = String::from_utf8(revision)?.trim().to_owned();
    ensure!(valid_oid(&revision), "invalid Git revision");
    Ok(revision)
}

// Deliberately narrow source/text allowlist. No untracked files, symlinks,
// submodules, binary objects, lockfiles, private keys or common secret paths.
fn indexable(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    if lower.split('/').any(|part| {
        part.starts_with('.')
            || matches!(
                part,
                "node_modules" | "vendor" | "dist" | "target" | "secrets" | "credentials"
            )
            || part.contains("secret")
            || part.contains("credential")
            || part.contains("private_key")
    }) {
        return false;
    }
    let file = lower.rsplit('/').next().unwrap_or("");
    if file.ends_with(".lock") || file.starts_with("env.") || file.starts_with("id_rsa") {
        return false;
    }
    matches!(
        file,
        "readme" | "makefile" | "dockerfile" | "license" | "justfile"
    ) || file.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext,
            "rs" | "go"
                | "py"
                | "js"
                | "jsx"
                | "ts"
                | "tsx"
                | "java"
                | "kt"
                | "swift"
                | "c"
                | "cc"
                | "cpp"
                | "h"
                | "hpp"
                | "cs"
                | "rb"
                | "php"
                | "sh"
                | "sql"
                | "md"
                | "rst"
                | "txt"
                | "html"
                | "css"
                | "scss"
                | "vue"
                | "svelte"
        )
    })
}

struct Blob {
    path: String,
    oid: String,
    size: usize,
}

fn tree_blobs(tree: &[u8]) -> Result<(Vec<Blob>, usize)> {
    let mut files = Vec::new();
    let mut skipped = 0;
    let mut bytes = 0;
    for entry in tree.split(|b| *b == 0).filter(|entry| !entry.is_empty()) {
        let Ok(entry) = std::str::from_utf8(entry) else {
            skipped += 1;
            continue;
        };
        let (header, path) = entry.split_once('\t').context("invalid Git tree entry")?;
        let fields: Vec<_> = header.split_whitespace().collect();
        ensure!(fields.len() == 4, "invalid Git tree metadata");
        if !matches!(fields[0], "100644" | "100755") || fields[1] != "blob" || !indexable(path) {
            skipped += 1;
            continue;
        }
        let size: usize = fields[3].parse()?;
        ensure!(valid_oid(fields[2]), "invalid Git blob identity");
        if size > MAX_FILE_BYTES || files.len() >= MAX_FILES || bytes + size > MAX_INDEX_BYTES {
            skipped += 1;
            continue;
        }
        files.push(Blob {
            path: path.into(),
            oid: fields[2].into(),
            size,
        });
        bytes += size;
    }
    Ok((files, skipped))
}

async fn collect(
    repo: &Repo,
    revision: &str,
) -> Result<(Vec<(String, String, String)>, usize, usize)> {
    let tree = git_read(
        repo,
        &[
            "--no-replace-objects",
            "ls-tree",
            "-r",
            "-l",
            "-z",
            "--full-tree",
            revision,
        ],
        MAX_TREE_BYTES,
    )
    .await?
    .checked()?;
    let (blobs, mut skipped) = tree_blobs(&tree)?;
    let mut files = Vec::new();
    let mut bytes = 0;
    for blob in blobs {
        let content = git_read(
            repo,
            &["--no-replace-objects", "cat-file", "blob", &blob.oid],
            MAX_FILE_BYTES,
        )
        .await?
        .checked()?;
        ensure!(content.len() == blob.size, "Git blob length changed");
        if content.contains(&0) {
            skipped += 1;
            continue;
        }
        match String::from_utf8(content) {
            Ok(text) => {
                bytes += text.len();
                files.push((blob.path, blob.oid, text));
            }
            Err(_) => skipped += 1,
        }
    }
    Ok((files, bytes, skipped))
}

impl ProjectService {
    pub async fn queue_index_upkeep(&self, project_id: &str) -> Result<bool> {
        let project_id = project_id.to_owned();
        Ok(self
            .store
            .call(move |db, clock| Ok(queue_upkeep(db, &project_id, false, clock.now_ms())?))
            .await?)
    }

    pub async fn run_index_upkeep(&self) -> Result<Option<String>> {
        let Ok(_build) = self.upkeep.try_lock() else {
            return Ok(None);
        };
        let unchecked: Vec<(String, Option<String>)> = self.store.call(|db, clock| {
            let mut statement = db.prepare("SELECT c.project_id,json_extract(s.snapshot,'$.head') FROM repository_index_choice_v1 c LEFT JOIN repository_snapshots_v1 s ON s.project_id=c.project_id LEFT JOIN repository_index_upkeep_v1 u ON u.project_id=c.project_id WHERE coalesce(u.checked_at_ms,0)<=?1 AND c.project_id NOT IN (SELECT project_id FROM project_archives_v1) ORDER BY c.project_id")?;
            let rows = statement.query_map([clock.now_ms() - HEAD_CHECK_EVERY_MS], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        }).await?;
        for (project_id, indexed) in unchecked {
            let observed = match self.get(&project_id).await {
                Ok(project) => match self.repo(&project.cwd).await {
                    Ok(repo) => head(&repo).await,
                    Err(error) => Err(error),
                },
                Err(error) => Err(error),
            };
            let (has_moved, error) = match observed {
                Ok(current) => (indexed.as_deref() != Some(current.as_str()), None),
                Err(error) => (false, Some(clipped(&error))),
            };
            self.store.call(move |db, clock| {
                let now = clock.now_ms();
                db.execute("INSERT INTO repository_index_upkeep_v1(project_id,checked_at_ms,error) VALUES(?1,?2,?3) ON CONFLICT(project_id) DO UPDATE SET checked_at_ms=excluded.checked_at_ms,error=coalesce(excluded.error,error)", params![project_id, now, error])?;
                if has_moved {
                    queue_upkeep(db, &project_id, false, now)?;
                }
                Ok(())
            }).await?;
        }
        let due: Option<(String, bool)> = self.store.call(|db, _| {
            let tx = db.transaction()?;
            let due: Option<(String, bool)> = tx.query_row("SELECT project_id,vectors_expired FROM repository_index_upkeep_v1 WHERE due_at_ms IS NOT NULL ORDER BY due_at_ms,project_id LIMIT 1", [], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
            if let Some((project_id, _)) = &due {
                tx.execute("UPDATE repository_index_upkeep_v1 SET due_at_ms=NULL,vectors_expired=0 WHERE project_id=?1", [project_id])?;
            }
            tx.commit()?;
            Ok(due)
        }).await?;
        let Some((project_id, is_vectors_expired)) = due else {
            return Ok(None);
        };
        let error = self
            .rebuild_index(&project_id, is_vectors_expired)
            .await
            .err()
            .map(|error| clipped(&error));
        let id = project_id.clone();
        self.store
            .call(move |db, _| {
                db.execute(
                    "UPDATE repository_index_upkeep_v1 SET error=?2 WHERE project_id=?1",
                    params![id, error],
                )?;
                Ok(())
            })
            .await?;
        Ok(Some(project_id))
    }

    async fn rebuild_index(&self, id: &str, is_vectors_expired: bool) -> Result<()> {
        let project = self.get(id).await?;
        let current = head(&self.repo(&project.cwd).await?).await?;
        let project_id = id.to_owned();
        let indexed: Option<String> = self
            .store
            .call(move |db, _| {
                Ok(db
                    .query_row(
                        "SELECT json_extract(snapshot,'$.head') FROM repository_snapshots_v1 WHERE project_id=?1",
                        [project_id],
                        |row| row.get(0),
                    )
                    .optional()?)
            })
            .await?;
        let has_moved = indexed.as_deref() != Some(current.as_str());
        if has_moved {
            self.refresh_repository_index(id).await?;
        }
        self.keep_semantic_index_current(id, &current, has_moved || is_vectors_expired)
            .await
    }

    /// Explicit owner action, and index upkeep for a project the owner opted in.
    pub async fn refresh_repository_index(&self, id: &str) -> Result<RepositorySnapshot> {
        let _guard = self.mutations.lock().await;
        let project = self.get(id).await?;
        let repo = self.repo(&project.cwd).await?;
        let revision = head(&repo).await?;
        let (files, bytes, skipped) =
            tokio::time::timeout(Duration::from_secs(45), collect(&repo, &revision))
                .await
                .context("repository index collection exceeded 45 seconds")??;
        ensure!(
            head(&repo).await? == revision,
            "HEAD changed; refresh the index again"
        );
        let snapshot = self.store.call(move |db, clock| {
            let tx = db.transaction()?;
            let snapshot = RepositorySnapshot {
                head: revision,
                indexed_at_ms: clock.now_ms(),
                indexed_files: files.len(),
                indexed_bytes: bytes,
                skipped_files: skipped,
            };
            tx.execute("DELETE FROM semantic_manifest_v1 WHERE project_id=?1", [&project.id])?;
            tx.execute("DELETE FROM repository_chunks_v1 WHERE project_id=?1", [&project.id])?;
            {
                let mut insert = tx.prepare("INSERT INTO repository_chunks_v1(project_id,chunk_id,path,blob,start_line,end_line,sha256,body) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)")?;
                for (path, blob, text) in files {
                    for chunk in line_chunks(&path, &blob, &text) {
                        insert.execute(params![project.id,chunk.chunk_id,chunk.path,chunk.blob,chunk.start_line,chunk.end_line,chunk.sha256,chunk.body])?;
                    }
                }
            }
            tx.execute("INSERT INTO repository_index_choice_v1(project_id,chosen_at_ms) VALUES(?1,?2) ON CONFLICT(project_id) DO NOTHING", params![project.id, clock.now_ms()])?;
            tx.execute("INSERT INTO repository_snapshots_v1(project_id,snapshot) VALUES(?1,?2) ON CONFLICT(project_id) DO UPDATE SET snapshot=excluded.snapshot", params![project.id,serde_json::to_string(&snapshot)?])?;
            tx.commit()?;
            Ok(snapshot)
        }).await?;
        Ok(snapshot)
    }

    pub async fn search_repository_index(&self, id: &str, query: &str) -> Result<RepositorySearch> {
        bounded_text(query, 512, false)?;
        let expression = query
            .split_whitespace()
            .take(16)
            .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" AND ");
        let project = self.get(id).await?;
        let repo = self.repo(&project.cwd).await?;
        let current_head = head(&repo).await?;
        let expected = current_head.clone();
        let project_id = project.id.clone();
        let (snapshot, mut hits) = self.store.call(move |db, _| {
            let encoded: Option<String> = db.query_row("SELECT snapshot FROM repository_snapshots_v1 WHERE project_id=?1", [&project_id], |row| row.get(0)).optional()?;
            let snapshot: Option<RepositorySnapshot> = encoded.as_deref().map(serde_json::from_str).transpose()?;
            let mut hits = Vec::new();
            if snapshot.as_ref().is_some_and(|s| s.head == expected) {
                let mut statement = db.prepare("SELECT chunk_id,path,blob,start_line,end_line,sha256,body FROM repository_chunks_v1 WHERE repository_chunks_v1 MATCH ?1 AND project_id=?2 ORDER BY rank,path,start_line LIMIT ?3")?;
                hits = statement.query_map(params![expression,project_id,context::SEARCH_PAGE as i64], chunk_row)?.collect::<rusqlite::Result<Vec<_>>>()?.into_iter().map(|chunk| RepositoryHit::of(&project_id, &expected, chunk)).collect();
            }
            Ok((snapshot, hits))
        }).await?;
        let observed = head(&repo).await?;
        let stale =
            observed != current_head || snapshot.as_ref().is_some_and(|s| s.head != observed);
        if stale {
            hits.clear();
        }
        Ok(RepositorySearch {
            current_head: observed,
            snapshot,
            stale,
            hits,
        })
    }

    pub(crate) async fn repository_hits(
        &self,
        id: &str,
        commit: &str,
        chunk_ids: &[String],
    ) -> Result<Vec<RepositoryHit>> {
        let (project_id, commit, chunk_ids) =
            (id.to_owned(), commit.to_owned(), chunk_ids.to_vec());
        Ok(self.store.call(move |db, _| {
            if !context::snapshot_is_at(db, &project_id, &commit)? {
                return Ok(Vec::new());
            }
            let mut statement = db.prepare("SELECT chunk_id,path,blob,start_line,end_line,sha256,body FROM repository_chunks_v1 WHERE project_id=?1 AND chunk_id=?2")?;
            let mut hits = Vec::new();
            for chunk_id in chunk_ids {
                if let Some(chunk) = statement.query_row(params![project_id, chunk_id], chunk_row).optional()? {
                    hits.push(RepositoryHit::of(&project_id, &commit, chunk));
                }
            }
            Ok(hits)
        }).await?)
    }

    pub async fn clear_repository_index(&self, id: &str) -> Result<()> {
        let _guard = self.mutations.lock().await;
        self.get(id).await?;
        let id = id.to_owned();
        self.store
            .call(move |db, _| {
                let tx = db.transaction()?;
                tx.execute(
                    "DELETE FROM semantic_manifest_v1 WHERE project_id=?1",
                    [&id],
                )?;
                tx.execute(
                    "DELETE FROM repository_chunks_v1 WHERE project_id=?1",
                    [&id],
                )?;
                tx.execute(
                    "DELETE FROM repository_index_upkeep_v1 WHERE project_id=?1",
                    [&id],
                )?;
                tx.execute(
                    "DELETE FROM repository_index_choice_v1 WHERE project_id=?1",
                    [&id],
                )?;
                tx.execute(
                    "DELETE FROM repository_snapshots_v1 WHERE project_id=?1",
                    [&id],
                )?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        Ok(())
    }
}
