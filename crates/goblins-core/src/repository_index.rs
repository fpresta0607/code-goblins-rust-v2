//! Opt-in, bounded retrieval from a registered repository's committed HEAD.
//! Git owns object access; SQLite FTS5 owns indexing. No provider or network
//! service is needed. An old index is never silently treated as current.
use crate::{
    projects::{ProjectService, bounded_text, git_read},
    state::StateStore,
    workspace::Repo,
};
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{path::Path, time::Duration};

const MAX_FILE_BYTES: usize = 64 * 1024;
const MAX_INDEX_BYTES: usize = 8 * 1024 * 1024;
const MAX_FILES: usize = 256;
const MAX_TREE_BYTES: usize = 2 * 1024 * 1024;
pub(crate) const MAX_HITS: usize = 20;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RepositorySnapshot {
    pub head: String,
    pub indexed_at_ms: i64,
    pub indexed_files: usize,
    pub indexed_bytes: usize,
    pub skipped_files: usize,
}

#[derive(Debug, Serialize)]
pub struct RepositoryHit {
    pub path: String,
    pub excerpt: String,
}

#[derive(Debug, Serialize)]
pub struct RepositorySearch {
    pub current_head: String,
    pub snapshot: Option<RepositorySnapshot>,
    pub stale: bool,
    pub hits: Vec<RepositoryHit>,
}

pub(crate) async fn initialize(store: &StateStore) -> Result<()> {
    store
        .call(|db, _| {
            db.execute_batch(
                "CREATE TABLE IF NOT EXISTS repository_snapshots_v1 (
                project_id TEXT PRIMARY KEY REFERENCES projects_v1(id),
                snapshot TEXT NOT NULL CHECK(json_valid(snapshot))
            );
            CREATE VIRTUAL TABLE IF NOT EXISTS repository_search_v1
                USING fts5(project_id UNINDEXED, path, body);",
            )?;
            db.execute_batch(crate::semantic_index::SCHEMA)?;
            Ok(())
        })
        .await?;
    Ok(())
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

async fn collect(repo: &Repo, revision: &str) -> Result<(Vec<(String, String)>, usize, usize)> {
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
                files.push((blob.path, text));
            }
            Err(_) => skipped += 1,
        }
    }
    Ok((files, bytes, skipped))
}

impl ProjectService {
    /// Explicit owner action; no automatically indexed repositories.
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
            tx.execute("DELETE FROM semantic_chunks_v1 WHERE project_id=?1", [&project.id])?;
            tx.execute("DELETE FROM semantic_manifest_v1 WHERE project_id=?1", [&project.id])?;
            tx.execute("DELETE FROM repository_search_v1 WHERE project_id=?1", [&project.id])?;
            {
                let mut insert = tx.prepare("INSERT INTO repository_search_v1(project_id,path,body) VALUES(?1,?2,?3)")?;
                for (path, text) in files {
                    insert.execute(params![project.id,path,text])?;
                }
            }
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
                let mut statement = db.prepare("SELECT path,substr(snippet(repository_search_v1,2,'','',' ... ',32),1,2048) FROM repository_search_v1 WHERE repository_search_v1 MATCH ?1 AND project_id=?2 ORDER BY rank,path LIMIT ?3")?;
                hits = statement.query_map(params![expression,project_id,MAX_HITS as i64], |row| Ok(RepositoryHit { path: row.get(0)?, excerpt: row.get(1)? }))?.collect::<rusqlite::Result<Vec<_>>>()?;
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

    /// Remove an owner-enabled index from active storage.
    pub async fn clear_repository_index(&self, id: &str) -> Result<()> {
        let _guard = self.mutations.lock().await;
        self.get(id).await?;
        let id = id.to_owned();
        self.store
            .call(move |db, _| {
                let tx = db.transaction()?;
                tx.execute("DELETE FROM semantic_chunks_v1 WHERE project_id=?1", [&id])?;
                tx.execute(
                    "DELETE FROM semantic_manifest_v1 WHERE project_id=?1",
                    [&id],
                )?;
                tx.execute(
                    "DELETE FROM repository_search_v1 WHERE project_id=?1",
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
