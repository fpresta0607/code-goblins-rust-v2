//! Explicit owner-saved, project-scoped composer snapshots. These are not
//! agent context, chat turns, routing authority, or queued submissions.

use crate::{
    projects::{ProjectService, bounded_text, validate_id},
    state::{StateError, StateStore},
};
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

const MAX_BYTES: usize = 256 * 1024;
const MAX_SLOTS: i64 = 32;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Draft {
    pub id: String,
    pub text: String,
    pub revision: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftSummary {
    pub id: String,
    pub revision: i64,
    pub updated_at_ms: i64,
    pub bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveDraft {
    pub text: String,
    pub expected_revision: Option<i64>,
}

pub(crate) async fn initialize(store: &StateStore) -> Result<()> {
    store
        .call(|db, _| {
            db.execute_batch(
                "CREATE TABLE IF NOT EXISTS owner_drafts_v1(
                    project_id TEXT NOT NULL REFERENCES projects_v1(id),
                    id TEXT NOT NULL,
                    text TEXT NOT NULL CHECK(length(CAST(text AS BLOB)) <= 262144),
                    revision INTEGER NOT NULL CHECK(revision > 0),
                    updated_at_ms INTEGER NOT NULL,
                    PRIMARY KEY(project_id,id)
                );",
            )?;
            Ok(())
        })
        .await?;
    Ok(())
}

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Draft> {
    Ok(Draft {
        id: row.get(0)?,
        text: row.get(1)?,
        revision: row.get(2)?,
        updated_at_ms: row.get(3)?,
    })
}

impl ProjectService {
    pub async fn draft_summaries(&self, project: &str) -> Result<Vec<DraftSummary>> {
        self.get(project).await?;
        let project = project.to_owned();
        Ok(self
            .store
            .call(move |db, _| {
                let mut statement = db.prepare(
                    "SELECT id,revision,updated_at_ms,length(CAST(text AS BLOB))
                 FROM owner_drafts_v1 WHERE project_id=?1 ORDER BY updated_at_ms DESC,id LIMIT 32",
                )?;
                let rows = statement.query_map([project], |row| {
                    Ok(DraftSummary {
                        id: row.get(0)?,
                        revision: row.get(1)?,
                        updated_at_ms: row.get(2)?,
                        bytes: row.get(3)?,
                    })
                })?;
                Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?)
            })
            .await?)
    }

    pub async fn draft(&self, project: &str, id: &str) -> Result<Draft> {
        self.get(project).await?;
        validate_id(id)?;
        let (project, id) = (project.to_owned(), id.to_owned());
        Ok(self.store.call(move |db, _| {
            db.query_row(
                "SELECT id,text,revision,updated_at_ms FROM owner_drafts_v1 WHERE project_id=?1 AND id=?2",
                params![project, id],
                read,
            )
            .optional()?
            .ok_or_else(|| StateError::InvalidInput("saved draft not found".into()))
        }).await?)
    }

    pub async fn save_draft(&self, project: &str, id: &str, request: SaveDraft) -> Result<Draft> {
        self.get(project).await?;
        validate_id(id)?;
        bounded_text(&request.text, MAX_BYTES, true)?;
        ensure!(
            request
                .expected_revision
                .is_none_or(|revision| revision > 0),
            "invalid draft revision"
        );
        let (project, id) = (project.to_owned(), id.to_owned());
        Ok(self.store.call(move |db, clock| {
            let tx = db.transaction()?;
            let previous = tx.query_row(
                "SELECT id,text,revision,updated_at_ms FROM owner_drafts_v1 WHERE project_id=?1 AND id=?2",
                params![project, id],
                read,
            ).optional()?;
            if let Some(old) = &previous {
                // Repeating the same bytes is harmless, including a lost save
                // response. Different bytes require the exact observed revision.
                if old.text == request.text {
                    return Ok(old.clone());
                }
                if request.expected_revision != Some(old.revision) {
                    return Err(StateError::InvalidInput("saved draft changed; reload it before updating".into()));
                }
            } else {
                if request.expected_revision.is_some() {
                    return Err(StateError::InvalidInput("saved draft no longer exists".into()));
                }
                let count: i64 = tx.query_row(
                    "SELECT count(*) FROM owner_drafts_v1 WHERE project_id=?1",
                    [&project],
                    |row| row.get(0),
                )?;
                if count >= MAX_SLOTS {
                    return Err(StateError::InvalidInput("draft slot limit reached; reuse a saved or cleared slot".into()));
                }
                if request.text.is_empty() {
                    return Err(StateError::InvalidInput("cannot create an empty draft".into()));
                }
            }
            let revision = previous.as_ref().map_or(Some(1), |old| old.revision.checked_add(1))
                .ok_or_else(|| StateError::InvalidInput("draft revision exhausted".into()))?;
            let updated_at_ms = clock.now_ms().max(
                previous.as_ref().map_or(0, |old| old.updated_at_ms.saturating_add(1))
            );
            let next = Draft { id, text: request.text, revision, updated_at_ms };
            tx.execute(
                "INSERT INTO owner_drafts_v1(project_id,id,text,revision,updated_at_ms) VALUES(?1,?2,?3,?4,?5)
                 ON CONFLICT(project_id,id) DO UPDATE SET text=excluded.text,revision=excluded.revision,updated_at_ms=excluded.updated_at_ms",
                params![project, next.id, next.text, next.revision, next.updated_at_ms],
            )?;
            tx.commit()?;
            Ok(next)
        }).await?)
    }
}
