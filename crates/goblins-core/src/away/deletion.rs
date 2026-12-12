use super::{Away, AwayError, DecisionRequest, Stretch, Subject, existing_record, read_switch};
use crate::{
    backup,
    projects::{ContextEntry, stored_note},
};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

pub(super) struct RestoredNote {
    stretch_id: String,
    manifest: String,
    note: ContextEntry,
}

impl Away {
    pub async fn remember_backup(&self, written: &backup::Written) -> Result<(), AwayError> {
        let directory = written
            .directory
            .to_str()
            .ok_or_else(|| AwayError::Invalid("backup path is not UTF-8".into()))?
            .to_owned();
        let manifest = serde_json::to_string(&written.manifest)?;
        self.run(move |db, _| {
            db.execute(
                "INSERT OR REPLACE INTO away_backup_v1 VALUES(1,?1,?2)",
                params![directory, manifest],
            )?;
            Ok(())
        })
        .await
    }

    pub(super) async fn restore_for_deletion(
        &self,
        request: &DecisionRequest,
    ) -> Result<Option<RestoredNote>, AwayError> {
        let Subject::RemoveNote {
            project_id,
            note_id,
            ..
        } = &request.subject
        else {
            return Ok(None);
        };
        let request_id = request.id.clone();
        let source = self
            .run(move |db, _| {
                let stretch = read_switch(db)?.ceo_may_decide()?.clone();
                if existing_record(db, &stretch, &request_id)?.is_some() {
                    return Ok(None);
                }
                Ok(db
                    .query_row(
                        "SELECT directory,manifest FROM away_backup_v1 WHERE singleton=1",
                        [],
                        |row| {
                            Ok((
                                stretch.id,
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                            ))
                        },
                    )
                    .optional()?)
            })
            .await?;
        let Some((stretch_id, directory, manifest)) = source else {
            return Ok(None);
        };
        let project = project_id.clone();
        let id = note_id.clone();
        tokio::task::spawn_blocking(move || {
            let staging = tempfile::tempdir().map_err(|_| {
                AwayError::Invalid("cannot create a private restore directory".into())
            })?;
            let Ok(restored) =
                backup::restore(Path::new(&directory), &staging.path().join("state"))
            else {
                return Ok(None);
            };
            if serde_json::to_string(&restored.manifest)? != manifest {
                return Ok(None);
            }
            let db = Connection::open_with_flags(
                restored.state_dir.join(backup::DATABASE),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )?;
            Ok(stored_note(&db, &project, &id)?.map(|note| RestoredNote {
                stretch_id,
                manifest,
                note,
            }))
        })
        .await
        .map_err(|_| AwayError::Invalid("backup restore check stopped".into()))?
    }
}

pub(super) fn remove_restored_note(
    db: &Connection,
    stretch: &Stretch,
    request: &DecisionRequest,
    proof: Option<RestoredNote>,
) -> Result<bool, AwayError> {
    let (
        Subject::RemoveNote {
            project_id,
            note_id,
            sha256,
        },
        Some(proof),
    ) = (&request.subject, proof)
    else {
        return Ok(false);
    };
    let current: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM portfolio_ceo_v1 WHERE singleton=1 AND project_id=?1)
         AND EXISTS(SELECT 1 FROM away_backup_v1 WHERE singleton=1 AND manifest=?2)",
        params![project_id, proof.manifest],
        |row| row.get(0),
    )?;
    if !current
        || stretch.id != proof.stretch_id
        || proof.note.sha256 != *sha256
        || !proof.note.ceo_can_remove()
        || stored_note(db, project_id, note_id)?.as_ref() != Some(&proof.note)
    {
        return Ok(false);
    }
    Ok(db.execute(
        "DELETE FROM context_entries_v1 WHERE project_id=?1 AND id=?2",
        params![project_id, note_id],
    )? == 1)
}
