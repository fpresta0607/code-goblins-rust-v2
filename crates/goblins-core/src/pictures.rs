use crate::{
    controller::{private_dir, write_private},
    projects::{raster, validate_id},
    state::{Schema, StateStore},
};
use anyhow::{Context, Result, ensure};
use base64::Engine;
use rmcp::model::{CallToolResult, ContentBlock};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

pub(crate) const SCHEMA: Schema = Schema {
    module: "pictures",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS tool_pictures_v1(project_id TEXT NOT NULL,sha256 TEXT NOT NULL,media_type TEXT NOT NULL CHECK(media_type IN ('image/png','image/jpeg')),width INTEGER NOT NULL,height INTEGER NOT NULL,bytes INTEGER NOT NULL,kept_at_ms INTEGER NOT NULL,PRIMARY KEY(project_id,sha256));
        CREATE INDEX IF NOT EXISTS tool_pictures_by_age_v1 ON tool_pictures_v1(kept_at_ms);",
    ],
};

pub const PICTURE_RETENTION_DAYS: i64 = 14;
pub const PICTURE_RETENTION_MS: i64 = PICTURE_RETENTION_DAYS * 24 * 60 * 60 * 1000;
pub const MAX_PICTURE_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_RETURNED_PICTURE_TEXT: usize = 3 * 1024 * 1024;
pub const SWEPT_PER_PASS: usize = 64;
pub const REPLY_PICTURES: &str = "goblins_pictures";
const PICTURE_FOLDER: &str = "computer";

static KEEPING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PictureRef {
    pub sha256: String,
    pub media_type: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone)]
pub struct PictureStore {
    store: StateStore,
    root: PathBuf,
}

impl PictureStore {
    pub fn new(store: StateStore, state_dir: &Path) -> Self {
        Self {
            store,
            root: state_dir.join(PICTURE_FOLDER),
        }
    }

    pub fn folder(&self, project_id: &str) -> PathBuf {
        self.root.join(project_id)
    }

    pub async fn keep(&self, project_id: &str, bytes: &[u8]) -> Result<PictureRef> {
        validate_id(project_id)?;
        ensure!(
            bytes.len() <= MAX_PICTURE_BYTES,
            "a tool picture is larger than {} MiB",
            MAX_PICTURE_BYTES / (1024 * 1024)
        );
        let (media_type, width, height) = raster(bytes)?;
        let picture = PictureRef {
            sha256: hex::encode(Sha256::digest(bytes)),
            media_type: media_type.into(),
            width,
            height,
        };
        let _keeping = KEEPING.lock().await;
        let folder = self.folder(project_id);
        private_dir(&self.root)?;
        private_dir(&folder)?;
        let path = folder.join(&picture.sha256);
        if !path.is_file() {
            write_private(&path, bytes)?;
        }
        let (project, kept, size) = (project_id.to_owned(), picture.clone(), bytes.len() as i64);
        self.store
            .call(move |db, clock| {
                db.execute(
                    "INSERT INTO tool_pictures_v1 VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(project_id,sha256) DO UPDATE SET kept_at_ms=excluded.kept_at_ms",
                    params![project, kept.sha256, kept.media_type, kept.width, kept.height, size, clock.now_ms()],
                )?;
                Ok(())
            })
            .await?;
        Ok(picture)
    }

    pub async fn read(
        &self,
        project_id: &str,
        sha256: &str,
    ) -> Result<Option<(PictureRef, Vec<u8>)>> {
        validate_id(project_id)?;
        ensure!(
            sha256.len() == 64
                && sha256
                    .bytes()
                    .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')),
            "a picture is named by its SHA-256"
        );
        let path = self.folder(project_id).join(sha256);
        let Some(bytes) = tokio::task::spawn_blocking(move || read_kept(&path)).await?? else {
            return Ok(None);
        };
        let (media_type, width, height) = raster(&bytes)?;
        ensure!(
            hex::encode(Sha256::digest(&bytes)) == sha256,
            "a kept picture no longer matches its digest"
        );
        Ok(Some((
            PictureRef {
                sha256: sha256.into(),
                media_type: media_type.into(),
                width,
                height,
            },
            bytes,
        )))
    }

    pub async fn lift(&self, project_id: &str, result: &mut Value) {
        let Some(content) = result.get_mut("content").and_then(Value::as_array_mut) else {
            return;
        };
        for block in content {
            if block["type"] != "image" {
                continue;
            }
            let kept = match decoded(block) {
                Ok(bytes) => self.keep(project_id, &bytes).await,
                Err(error) => Err(error),
            };
            *block = match kept {
                Ok(picture) => picture_block(&picture),
                Err(error) => {
                    json!({"type":"text","text":format!("Goblins kept no picture from this tool: {error}")})
                }
            };
        }
    }

    pub async fn reply(&self, project_id: &str, value: Value) -> Result<Value> {
        let named = kept_pictures(&value["result"]);
        self.attach(project_id, value, &named).await
    }

    pub async fn attach(
        &self,
        project_id: &str,
        mut value: Value,
        named: &[PictureRef],
    ) -> Result<Value> {
        let mut returned = Vec::new();
        let mut used = 0;
        for picture in named {
            let Some((picture, bytes)) = self.read(project_id, &picture.sha256).await? else {
                continue;
            };
            let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
            if used + data.len() > MAX_RETURNED_PICTURE_TEXT {
                break;
            }
            used += data.len();
            returned.push(json!({"media_type":picture.media_type,"data":data}));
        }
        if !returned.is_empty() {
            value
                .as_object_mut()
                .context("a tool reply with pictures must be an object")?
                .insert(REPLY_PICTURES.into(), Value::Array(returned));
        }
        Ok(value)
    }

    pub async fn sweep(&self) -> Result<usize> {
        let _keeping = KEEPING.lock().await;
        let expired = self
            .store
            .call(|db, clock| {
                let cutoff = clock.now_ms().saturating_sub(PICTURE_RETENTION_MS);
                let mut statement = db.prepare(
                    "SELECT project_id,sha256 FROM tool_pictures_v1 WHERE kept_at_ms<?1 ORDER BY kept_at_ms LIMIT ?2",
                )?;
                let rows = statement
                    .query_map(params![cutoff, SWEPT_PER_PASS as i64], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                Ok(rows)
            })
            .await?;
        for (project_id, sha256) in &expired {
            match std::fs::remove_file(self.folder(project_id).join(sha256)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        let removed = expired.len();
        self.store
            .call(move |db, _| {
                for (project_id, sha256) in expired {
                    db.execute(
                        "DELETE FROM tool_pictures_v1 WHERE project_id=?1 AND sha256=?2",
                        params![project_id, sha256],
                    )?;
                }
                Ok(())
            })
            .await?;
        Ok(removed)
    }
}

pub fn picture_block(picture: &PictureRef) -> Value {
    json!({"type":"image","mimeType":picture.media_type,"sha256":picture.sha256,"width":picture.width,"height":picture.height})
}

pub fn kept_pictures(result: &Value) -> Vec<PictureRef> {
    result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "image")
        .filter_map(|block| {
            Some(PictureRef {
                sha256: block["sha256"].as_str()?.into(),
                media_type: block["mimeType"].as_str()?.into(),
                width: u32::try_from(block["width"].as_u64()?).ok()?,
                height: u32::try_from(block["height"].as_u64()?).ok()?,
            })
        })
        .collect()
}

pub fn png(width: u32, height: u32, colors: &[u8]) -> Result<Vec<u8>> {
    let row = usize::try_from(width)? * 3;
    ensure!(
        width > 0 && height > 0 && colors.len() == row * usize::try_from(height)?,
        "a picture needs three colour bytes for each of its pixels"
    );
    let mut rows = Vec::with_capacity(colors.len() + usize::try_from(height)?);
    for line in colors.chunks_exact(row) {
        rows.push(0);
        rows.extend_from_slice(line);
    }
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    packed.write_all(&rows)?;
    let packed = packed.finish()?;
    let mut picture = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    for (kind, data) in [
        (b"IHDR", header.as_slice()),
        (b"IDAT", &packed),
        (b"IEND", &[]),
    ] {
        picture.extend_from_slice(&u32::try_from(data.len())?.to_be_bytes());
        picture.extend_from_slice(kind);
        picture.extend_from_slice(data);
        let mut check = flate2::Crc::new();
        check.update(kind);
        check.update(data);
        picture.extend_from_slice(&check.sum().to_be_bytes());
    }
    Ok(picture)
}

fn read_kept(path: &Path) -> Result<Option<Vec<u8>>> {
    use std::{io::Read, os::unix::fs::OpenOptionsExt};
    let file = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    ensure!(file.metadata()?.is_file(), "a kept picture is not a file");
    let mut bytes = Vec::new();
    file.take(MAX_PICTURE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_PICTURE_BYTES,
        "a kept picture is larger than its limit"
    );
    Ok(Some(bytes))
}

fn decoded(block: &Value) -> Result<Vec<u8>> {
    let data = block["data"]
        .as_str()
        .context("the picture carries no data")?;
    ensure!(
        data.len() <= MAX_PICTURE_BYTES.div_ceil(3) * 4,
        "a tool picture is larger than {} MiB",
        MAX_PICTURE_BYTES / (1024 * 1024)
    );
    Ok(base64::engine::general_purpose::STANDARD.decode(data)?)
}

pub fn tool_result(mut value: Value) -> CallToolResult {
    let pictures = value
        .as_object_mut()
        .and_then(|object| object.remove(REPLY_PICTURES));
    let mut content = vec![ContentBlock::text(value.to_string())];
    for picture in pictures
        .as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let (Some(media_type @ ("image/png" | "image/jpeg")), Some(data)) =
            (picture["media_type"].as_str(), picture["data"].as_str())
        {
            content.push(ContentBlock::image(data, media_type));
        }
    }
    CallToolResult::success(content)
}
