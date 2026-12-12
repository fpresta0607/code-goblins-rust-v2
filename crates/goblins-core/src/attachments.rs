use crate::{
    controller::{private_dir, write_private},
    projects::{raster, validate_id},
    state::{Schema, StateError, StateStore},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use tokio::sync::Mutex;

pub(crate) const SCHEMA: Schema = Schema {
    module: "attachments",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS chat_attachments_v1(chat_id TEXT NOT NULL,operation_id TEXT NOT NULL,project_id TEXT NOT NULL,id TEXT NOT NULL,name TEXT NOT NULL,kind TEXT NOT NULL CHECK(kind IN ('image','text','file')),bytes INTEGER NOT NULL CHECK(bytes>0),width INTEGER,height INTEGER,created_at_ms INTEGER NOT NULL,PRIMARY KEY(chat_id,operation_id));
         CREATE INDEX IF NOT EXISTS chat_attachments_by_digest_v1 ON chat_attachments_v1(project_id,id);
         CREATE INDEX IF NOT EXISTS chat_attachments_by_age_v1 ON chat_attachments_v1(created_at_ms);",
        "CREATE TABLE IF NOT EXISTS chat_attachment_uses_v1(project_id TEXT NOT NULL,id TEXT NOT NULL,chat_id TEXT NOT NULL,message_id TEXT NOT NULL,PRIMARY KEY(project_id,id,chat_id,message_id));
         CREATE INDEX IF NOT EXISTS chat_attachment_uses_by_message_v1 ON chat_attachment_uses_v1(chat_id,message_id);",
    ],
};

pub const MAX_FILE_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_PICTURE_BYTES: usize = 8 * 1024 * 1024;
const MAX_PROJECT_BYTES: i64 = 256 * 1024 * 1024;
const MAX_PROJECT_FILES: i64 = 500;
const MAX_NAME_BYTES: usize = 255;
const UNUSED_LIFETIME_MS: i64 = 24 * 60 * 60 * 1000;
const MAX_MESSAGE_FILES: usize = 8;
const PNG_START: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const SANDBOX_FOLDER: &str = "/tmp/goblins-attachments";

#[derive(Debug, thiserror::Error)]
#[error("an attachment holds at most 20 MiB, and a picture at most 8 MiB")]
pub struct AttachmentTooLarge;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind {
    Image,
    Text,
    File,
}

impl AttachmentKind {
    fn name(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Text => "text",
            Self::File => "file",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub kind: AttachmentKind,
    pub bytes: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    pub created_at_ms: i64,
}

pub struct AttachmentPicture {
    pub bytes: Vec<u8>,
    pub media_type: &'static str,
    pub width: u32,
    pub height: u32,
}

pub struct AttachmentService {
    store: StateStore,
    root: PathBuf,
    uploads: Mutex<()>,
}

fn attachment_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Attachment> {
    let kind = match row.get::<_, String>(2)?.as_str() {
        "image" => AttachmentKind::Image,
        "text" => AttachmentKind::Text,
        _ => AttachmentKind::File,
    };
    Ok(Attachment {
        id: row.get(0)?,
        name: row.get(1)?,
        kind,
        bytes: row.get(3)?,
        width: row.get(4)?,
        height: row.get(5)?,
        created_at_ms: row.get(6)?,
    })
}

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub fn is_picture(bytes: &[u8]) -> bool {
    raster(bytes).is_ok()
}

fn kind_of(bytes: &[u8]) -> Result<(AttachmentKind, Option<(u32, u32)>)> {
    if let Ok((_, width, height)) = raster(bytes) {
        if bytes.len() > MAX_PICTURE_BYTES {
            return Err(AttachmentTooLarge.into());
        }
        return Ok((AttachmentKind::Image, Some((width, height))));
    }
    if !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok() {
        return Ok((AttachmentKind::Text, None));
    }
    Ok((AttachmentKind::File, None))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SentFile {
    pub source: PathBuf,
    pub id: String,
    pub name: String,
    pub media_type: Option<String>,
    pub is_current: bool,
}

impl SentFile {
    pub fn path_for_agent(&self, is_contained: bool) -> PathBuf {
        if !is_contained {
            return self.source.clone();
        }
        let extension = match self.media_type.as_deref() {
            Some("image/png") => ".png",
            Some("image/jpeg") => ".jpg",
            Some("text/plain") => ".txt",
            _ => "",
        };
        Path::new(SANDBOX_FOLDER).join(format!("{}{extension}", self.id))
    }

    pub fn picture_bytes(&self) -> Result<Vec<u8>> {
        let bytes = crate::harness::read_private_bytes(&self.source, MAX_PICTURE_BYTES)?;
        ensure!(
            hex::encode(Sha256::digest(&bytes)) == self.id,
            "the stored attachment no longer matches its digest"
        );
        Ok(bytes)
    }
}

pub(crate) fn check_message_files(ids: &[String]) -> Result<()> {
    let distinct: BTreeSet<&String> = ids.iter().collect();
    ensure!(
        ids.len() <= MAX_MESSAGE_FILES
            && distinct.len() == ids.len()
            && ids.iter().all(|id| is_digest(id)),
        "a message names at most 8 different attachments, each by its SHA-256 digest"
    );
    Ok(())
}

fn find_in(
    db: &Connection,
    project_id: &str,
    chat_id: &str,
    id: &str,
) -> crate::state::Result<(String, String)> {
    db.query_row(
        "SELECT name,kind FROM chat_attachments_v1 WHERE project_id=?1 AND id=?2 AND chat_id=?3 ORDER BY created_at_ms LIMIT 1",
        params![project_id, id, chat_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| {
        StateError::InvalidInput(
            "the file was not uploaded to this conversation; attach it again"
                .into(),
        )
    })
}

pub(crate) fn use_in(
    db: &Connection,
    project_id: &str,
    chat_id: &str,
    message_id: &str,
    ids: &[String],
) -> crate::state::Result<()> {
    for id in ids {
        find_in(db, project_id, chat_id, id)?;
        db.execute(
            "INSERT OR IGNORE INTO chat_attachment_uses_v1(project_id,id,chat_id,message_id) VALUES(?1,?2,?3,?4)",
            params![project_id, id, chat_id, message_id],
        )?;
    }
    Ok(())
}

pub(crate) fn release_in(
    db: &Connection,
    chat_id: &str,
    message_id: &str,
) -> crate::state::Result<()> {
    db.execute(
        "DELETE FROM chat_attachment_uses_v1 WHERE chat_id=?1 AND message_id=?2",
        params![chat_id, message_id],
    )?;
    Ok(())
}

pub(crate) async fn sent_files(
    store: &StateStore,
    state_dir: &Path,
    chat_id: &str,
    project_id: Option<String>,
    current: Vec<String>,
) -> crate::harness::Result<Vec<SentFile>> {
    let chat_id = chat_id.to_owned();
    let rows = store
        .call(move |db, _| {
            let mut rows: Vec<(String, String, String, String, bool)> = db
                .prepare(
                    "SELECT u.project_id,u.id,a.name,a.kind FROM chat_attachment_uses_v1 u
                     JOIN chat_attachments_v1 a ON a.project_id=u.project_id AND a.id=u.id AND a.chat_id=u.chat_id
                     WHERE u.chat_id=?1 AND NOT EXISTS(SELECT 1 FROM harness_message_queue_v1 q
                       WHERE q.chat_id=u.chat_id AND q.id=u.message_id AND json_extract(q.stored,'$.record.state')='pending')
                     GROUP BY u.project_id,u.id ORDER BY u.id",
                )?
                .query_map([&chat_id], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, false))
                })?
                .collect::<rusqlite::Result<_>>()?;
            rows.retain(|row| !current.contains(&row.1));
            for id in current {
                let project_id = project_id.as_deref().ok_or_else(|| {
                    StateError::InvalidInput(
                        "this conversation's folder belongs to no registered project, so it takes no files"
                            .into(),
                    )
                })?;
                let (name, kind) = find_in(db, project_id, &chat_id, &id)?;
                rows.push((project_id.to_owned(), id, name, kind, true));
            }
            Ok(rows)
        })
        .await?;
    let root = state_dir.join("attachments");
    let files = tokio::task::spawn_blocking(move || {
        rows.into_iter()
            .filter(|(project_id, id, .., is_current)| {
                *is_current || root.join(project_id).join(id).is_file()
            })
            .map(|(project_id, id, name, kind, is_current)| {
                let mut file = SentFile {
                    source: root.join(project_id).join(&id),
                    id,
                    name,
                    media_type: (kind == AttachmentKind::Text.name())
                        .then(|| "text/plain".to_owned()),
                    is_current,
                };
                if kind == AttachmentKind::Image.name() {
                    let media_type = if is_current {
                        raster(&file.picture_bytes()?)?.0
                    } else {
                        earlier_picture_type(&file.source)?
                    };
                    file.media_type = Some(media_type.to_owned());
                }
                Ok(file)
            })
            .collect::<Result<Vec<_>>>()
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(files)
}

fn earlier_picture_type(source: &Path) -> Result<&'static str> {
    use std::io::Read;
    let mut start = [0; PNG_START.len()];
    std::fs::File::open(source)?.read_exact(&mut start)?;
    Ok(if start == *PNG_START {
        "image/png"
    } else {
        "image/jpeg"
    })
}

fn remove_unheld(root: &Path, held: &BTreeSet<(String, String)>) -> Result<()> {
    for folder in std::fs::read_dir(root)? {
        let folder = folder?;
        if !folder.file_type()?.is_dir() {
            continue;
        }
        let project_id = folder.file_name().to_string_lossy().into_owned();
        for file in std::fs::read_dir(folder.path())? {
            let file = file?;
            let id = file.file_name().to_string_lossy().into_owned();
            if !file.file_type()?.is_dir() && !held.contains(&(project_id.clone(), id)) {
                std::fs::remove_file(file.path())?;
            }
        }
    }
    Ok(())
}

impl AttachmentService {
    pub async fn open(store: StateStore, state_dir: &Path) -> Result<Self> {
        let root = state_dir.join("attachments");
        private_dir(&root)?;
        let held: BTreeSet<(String, String)> = store
            .call(|db, _| {
                let mut statement =
                    db.prepare("SELECT DISTINCT project_id,id FROM chat_attachments_v1")?;
                Ok(statement
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await?;
        let swept = root.clone();
        tokio::task::spawn_blocking(move || remove_unheld(&swept, &held)).await??;
        Ok(Self {
            store,
            root,
            uploads: Mutex::new(()),
        })
    }

    fn stored_path(&self, project_id: &str, id: &str) -> PathBuf {
        self.root.join(project_id).join(id)
    }

    pub async fn upload(
        &self,
        chat_id: &str,
        project_id: &str,
        operation_id: &str,
        name: &str,
        bytes: &[u8],
    ) -> Result<Attachment> {
        validate_id(chat_id)?;
        validate_id(project_id)?;
        validate_id(operation_id)?;
        ensure!(
            !name.trim().is_empty()
                && name.len() <= MAX_NAME_BYTES
                && !name.chars().any(crate::shows::is_hidden),
            "an attachment's name is 1 to 255 bytes of text without control, bidirectional or zero-width characters"
        );
        ensure!(
            !name.contains(['\\', ':'])
                && name.split('/').all(|part| !matches!(part, "" | "." | "..")),
            "an attachment needs a relative name within its folder"
        );
        ensure!(!bytes.is_empty(), "an attachment holds at least one byte");
        if bytes.len() > MAX_FILE_BYTES {
            return Err(AttachmentTooLarge.into());
        }
        let (kind, size) = kind_of(bytes)?;
        let id = hex::encode(Sha256::digest(bytes));
        let _guard = self.uploads.lock().await;
        let key = (
            chat_id.to_owned(),
            operation_id.to_owned(),
            project_id.to_owned(),
            id.clone(),
        );
        let length = bytes.len() as i64;
        let (recorded, is_stored, held_files, held_bytes) = self
            .store
            .call(move |db, _| {
                let recorded = db
                    .query_row(
                        "SELECT id,name,kind,bytes,width,height,created_at_ms FROM chat_attachments_v1 WHERE chat_id=?1 AND operation_id=?2",
                        params![key.0, key.1],
                        attachment_row,
                    )
                    .optional()?;
                let is_stored: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM chat_attachments_v1 WHERE project_id=?1 AND id=?2)",
                    params![key.2, key.3],
                    |row| row.get(0),
                )?;
                let (files, total): (i64, i64) = db.query_row(
                    "SELECT count(*),COALESCE(sum(bytes),0) FROM (SELECT DISTINCT id,bytes FROM chat_attachments_v1 WHERE project_id=?1)",
                    [key.2],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                Ok((recorded, is_stored, files, total))
            })
            .await?;
        if let Some(recorded) = recorded {
            if recorded.id != id || recorded.name != name {
                return Err(StateError::Conflict(
                    "this upload operation already stored other bytes".into(),
                )
                .into());
            }
            return Ok(recorded);
        }
        if !is_stored
            && (held_files >= MAX_PROJECT_FILES || held_bytes + length > MAX_PROJECT_BYTES)
        {
            return Err(StateError::Conflict(
                "this project already holds 500 attachments or 256 MiB of them".into(),
            )
            .into());
        }
        let path = self.stored_path(project_id, &id);
        if !is_stored {
            let (folder, written, content) =
                (self.root.join(project_id), path.clone(), bytes.to_vec());
            tokio::task::spawn_blocking(move || {
                private_dir(&folder)?;
                write_private(&written, &content)
            })
            .await??;
        }
        let attachment = Attachment {
            id,
            name: name.to_owned(),
            kind,
            bytes: length,
            width: size.map(|(width, _)| width),
            height: size.map(|(_, height)| height),
            created_at_ms: crate::state::now_ms(),
        };
        let (saved, chat, operation, project) = (
            attachment.clone(),
            chat_id.to_owned(),
            operation_id.to_owned(),
            project_id.to_owned(),
        );
        let inserted = self
            .store
            .call(move |db, _| {
                db.execute(
                    "INSERT INTO chat_attachments_v1(chat_id,operation_id,project_id,id,name,kind,bytes,width,height,created_at_ms) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                    params![
                        chat,
                        operation,
                        project,
                        saved.id,
                        saved.name,
                        saved.kind.name(),
                        saved.bytes,
                        saved.width,
                        saved.height,
                        saved.created_at_ms
                    ],
                )?;
                Ok(())
            })
            .await;
        if inserted.is_err() && !is_stored {
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(path)).await;
        }
        inserted?;
        Ok(attachment)
    }

    pub async fn picture(
        &self,
        chat_id: &str,
        project_id: &str,
        id: &str,
    ) -> Result<Option<AttachmentPicture>> {
        ensure!(
            is_digest(id),
            "an attachment is named by its SHA-256 digest in lowercase hex"
        );
        let key = (chat_id.to_owned(), id.to_owned(), project_id.to_owned());
        let kind: Option<String> = self
            .store
            .call(move |db, _| {
                Ok(db
                    .query_row(
                        "SELECT kind FROM chat_attachments_v1 WHERE chat_id=?1 AND id=?2 AND project_id=?3 LIMIT 1",
                        params![key.0, key.1, key.2],
                        |row| row.get(0),
                    )
                    .optional()?)
            })
            .await?;
        let Some(kind) = kind else {
            return Ok(None);
        };
        ensure!(
            kind == AttachmentKind::Image.name(),
            "only PNG and JPEG pictures are served; this attachment is {kind}"
        );
        let path = self.stored_path(project_id, id);
        let bytes = tokio::task::spawn_blocking(move || {
            use std::io::Read;
            let mut options = std::fs::OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
            }
            let file = options.open(&path).context("open the stored attachment")?;
            let mut bytes = Vec::new();
            file.take(MAX_PICTURE_BYTES as u64 + 1)
                .read_to_end(&mut bytes)?;
            Ok::<_, anyhow::Error>(bytes)
        })
        .await??;
        ensure!(
            bytes.len() <= MAX_PICTURE_BYTES && hex::encode(Sha256::digest(&bytes)) == id,
            "the stored attachment no longer matches its digest"
        );
        let (media_type, width, height) = raster(&bytes)?;
        Ok(Some(AttachmentPicture {
            bytes,
            media_type,
            width,
            height,
        }))
    }

    pub async fn sweep(&self, now_ms: i64) -> Result<()> {
        let _guard = self.uploads.lock().await;
        let cutoff = now_ms - UNUSED_LIFETIME_MS;
        let released: Vec<(String, String)> = self
            .store
            .call(move |db, _| {
                let tx = db.transaction()?;
                let swept = tx
                    .prepare(
                        "DELETE FROM chat_attachments_v1 WHERE created_at_ms<?1 AND NOT EXISTS(
                             SELECT 1 FROM chat_attachment_uses_v1 u
                             WHERE u.project_id=chat_attachments_v1.project_id AND u.id=chat_attachments_v1.id)
                         RETURNING project_id,id",
                    )?
                    .query_map([cutoff], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
                let mut released = Vec::new();
                for (project_id, id) in swept {
                    let is_held: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM chat_attachments_v1 WHERE project_id=?1 AND id=?2)",
                        params![project_id, id],
                        |row| row.get(0),
                    )?;
                    if !is_held && !released.contains(&(project_id.clone(), id.clone())) {
                        released.push((project_id, id));
                    }
                }
                tx.commit()?;
                Ok(released)
            })
            .await?;
        let paths: Vec<PathBuf> = released
            .iter()
            .map(|(project_id, id)| self.stored_path(project_id, id))
            .collect();
        tokio::task::spawn_blocking(move || {
            for path in paths {
                match std::fs::remove_file(path) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(error);
                    }
                    _ => {}
                }
            }
            Ok(())
        })
        .await??;
        Ok(())
    }
}
