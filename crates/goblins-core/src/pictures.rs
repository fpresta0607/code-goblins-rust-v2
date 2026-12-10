use crate::{
    controller::{private_dir, write_private},
    projects::{raster, validate_id},
    shows::MADE_ROOM,
    state::{Schema, StateStore},
};
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use rmcp::model::{CallToolResult, ContentBlock};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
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
pub const MAX_TOOL_PICTURE_SIDE: u32 = 4096;
pub const MAX_TOOL_PICTURE_PIXELS: u64 = 3840 * 2160;
pub const MAX_ANCILLARY_INFLATED: u64 = 1024 * 1024;
const ADAM7: [(u64, u64, u64, u64); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];
pub const MAX_RETURNED_PICTURE_TEXT: usize = 3 * 1024 * 1024;
pub const SWEPT_PER_PASS: usize = 64;
pub const REPLY_PICTURES: &str = "goblins_pictures";
pub const PICTURE_LIMITS: PictureLimits = PictureLimits {
    files: 1_000,
    bytes: 256 * 1024 * 1024,
};
const PICTURE_FOLDER: &str = "computer";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureLimits {
    pub files: i64,
    pub bytes: i64,
}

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
    limits: PictureLimits,
}

impl PictureStore {
    pub fn new(store: StateStore, state_dir: &Path) -> Self {
        Self::with_limits(store, state_dir, PICTURE_LIMITS)
    }

    pub fn with_limits(store: StateStore, state_dir: &Path, limits: PictureLimits) -> Self {
        Self {
            store,
            root: state_dir.join(PICTURE_FOLDER),
            limits,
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
        let (media_type, width, height) = check_picture(bytes)?;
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
        let (project, kept, size, limits) = (
            project_id.to_owned(),
            picture.clone(),
            i64::try_from(bytes.len())?,
            self.limits,
        );
        let making_room = self
            .store
            .call(move |db, _| {
                let is_kept: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM tool_pictures_v1 WHERE project_id=?1 AND sha256=?2)",
                    params![project, kept.sha256],
                    |row| row.get(0),
                )?;
                if is_kept {
                    return Ok(Vec::new());
                }
                let (files, used): (i64, i64) = db.query_row(
                    "SELECT COUNT(*),COALESCE(SUM(bytes),0) FROM tool_pictures_v1 WHERE project_id=?1",
                    [&project],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                let mut statement = db.prepare(
                    "SELECT sha256,bytes FROM tool_pictures_v1 WHERE project_id=?1 ORDER BY kept_at_ms,rowid",
                )?;
                let mut oldest = statement.query_map([&project], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
                })?;
                let (mut files, mut used, mut leaving) = (files, used, Vec::new());
                while files + 1 > limits.files || used + size > limits.bytes {
                    let Some(next) = oldest.next() else { break };
                    let (sha256, bytes) = next?;
                    files -= 1;
                    used -= bytes;
                    leaving.push(sha256);
                }
                Ok(leaving)
            })
            .await?;
        for sha256 in &making_room {
            match std::fs::remove_file(folder.join(sha256)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        if !path.is_file() {
            write_private(&path, bytes)?;
        }
        let (project, kept) = (project_id.to_owned(), picture.clone());
        self.store
            .call(move |db, clock| {
                for sha256 in making_room {
                    db.execute(
                        "DELETE FROM tool_pictures_v1 WHERE project_id=?1 AND sha256=?2",
                        params![project, sha256],
                    )?;
                }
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
        let mut not_kept = Vec::new();
        let mut used = 0;
        for picture in named {
            let Some((picture, bytes)) = self.read(project_id, &picture.sha256).await? else {
                not_kept.push(json!({"sha256": picture.sha256, "note": MADE_ROOM}));
                continue;
            };
            let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
            if used + data.len() > MAX_RETURNED_PICTURE_TEXT {
                break;
            }
            used += data.len();
            returned.push(json!({"media_type":picture.media_type,"data":data}));
        }
        let object = value
            .as_object_mut()
            .context("a tool reply with pictures must be an object")?;
        if !returned.is_empty() {
            object.insert(REPLY_PICTURES.into(), Value::Array(returned));
        }
        if !not_kept.is_empty() {
            object.insert("pictures_not_kept".into(), Value::Array(not_kept));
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

pub fn check_picture(bytes: &[u8]) -> Result<(&'static str, u32, u32)> {
    let (media_type, width, height) = raster(bytes)?;
    ensure!(
        width <= MAX_TOOL_PICTURE_SIDE
            && height <= MAX_TOOL_PICTURE_SIDE
            && u64::from(width) * u64::from(height) <= MAX_TOOL_PICTURE_PIXELS,
        "a tool picture is at most {MAX_TOOL_PICTURE_SIDE} pixels on a side and {MAX_TOOL_PICTURE_PIXELS} pixels in all, a 4K screen"
    );
    if media_type == "image/png" {
        png_holds_its_pixels(bytes, width, height)?;
    }
    Ok((media_type, width, height))
}

fn png_holds_its_pixels(bytes: &[u8], width: u32, height: u32) -> Result<()> {
    let mut at = 8;
    let mut header = None;
    let mut packed = Vec::new();
    let mut has_end = false;
    while at < bytes.len() {
        ensure!(!has_end, "a PNG has data after its end");
        let length = bytes.get(at..at + 4).context("a PNG chunk is cut short")?;
        let length = usize::try_from(u32::from_be_bytes(length.try_into()?))?;
        let kind = bytes
            .get(at + 4..at + 8)
            .context("a PNG chunk is cut short")?;
        let data = bytes
            .get(at + 8..at + 8 + length)
            .context("a PNG chunk is cut short")?;
        match kind {
            b"IHDR" => {
                ensure!(header.is_none(), "a PNG has a second header");
                header = Some(data);
            }
            b"IDAT" => packed.extend_from_slice(data),
            b"IEND" => has_end = true,
            b"acTL" | b"fcTL" | b"fdAT" => bail!("an animated PNG is not a tool picture"),
            b"zTXt" | b"iCCP" => {
                let named = data
                    .iter()
                    .position(|byte| *byte == 0)
                    .context("a compressed PNG chunk has no name")?;
                inflates_within(data.get(named + 2..).unwrap_or_default())?;
            }
            b"iTXt" => {
                let named = data
                    .iter()
                    .position(|byte| *byte == 0)
                    .context("a PNG text chunk has no name")?;
                if data.get(named + 1) == Some(&1) {
                    let rest = data.get(named + 3..).unwrap_or_default();
                    let language = rest
                        .iter()
                        .position(|byte| *byte == 0)
                        .context("a PNG text chunk has no language")?;
                    let rest = &rest[language + 1..];
                    let translated = rest
                        .iter()
                        .position(|byte| *byte == 0)
                        .context("a PNG text chunk has no translated name")?;
                    inflates_within(&rest[translated + 1..])?;
                }
            }
            _ => {}
        }
        at += length + 12;
    }
    ensure!(has_end, "a PNG has no end");
    let header = header.context("a PNG has no header")?;
    ensure!(header.len() == 13, "a PNG header has the wrong length");
    let channels = match (header[9], header[8]) {
        (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) => 1,
        (4, 8 | 16) => 2,
        (2, 8 | 16) => 3,
        (6, 8 | 16) => 4,
        _ => bail!("a PNG's colour type and bit depth do not fit together"),
    };
    let bits = u64::from(header[8]) * channels;
    let rows = |width: u64, height: u64| {
        if width == 0 {
            0
        } else {
            height * (1 + (width * bits).div_ceil(8))
        }
    };
    let (width, height) = (u64::from(width), u64::from(height));
    let expected = match header[12] {
        0 => rows(width, height),
        1 => ADAM7
            .iter()
            .map(|&(x, y, step_x, step_y)| {
                rows(
                    width.saturating_sub(x).div_ceil(step_x),
                    height.saturating_sub(y).div_ceil(step_y),
                )
            })
            .sum(),
        _ => bail!("a PNG's interlace method is unknown"),
    };
    let unpacked = std::io::copy(
        &mut flate2::read::ZlibDecoder::new(packed.as_slice()).take(expected + 1),
        &mut std::io::sink(),
    )?;
    ensure!(
        unpacked == expected,
        "a PNG's pixel data does not match the size its header gives"
    );
    Ok(())
}

fn inflates_within(packed: &[u8]) -> Result<()> {
    let unpacked = std::io::copy(
        &mut flate2::read::ZlibDecoder::new(packed).take(MAX_ANCILLARY_INFLATED + 1),
        &mut std::io::sink(),
    )?;
    ensure!(
        unpacked <= MAX_ANCILLARY_INFLATED,
        "a compressed PNG text or colour profile unpacks to more than {} KiB",
        MAX_ANCILLARY_INFLATED / 1024
    );
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(seed: u8) -> Vec<u8> {
        png(4, 4, &[seed; 48]).unwrap()
    }

    fn pictures(limits: PictureLimits) -> (tempfile::TempDir, PictureStore) {
        let root = tempfile::tempdir().unwrap();
        let store = StateStore::open(root.path().join("state.sqlite3")).unwrap();
        let pictures = PictureStore::with_limits(store, &root.path().join("state"), limits);
        (root, pictures)
    }

    async fn is_kept(pictures: &PictureStore, project_id: &str, picture: &PictureRef) -> bool {
        pictures
            .read(project_id, &picture.sha256)
            .await
            .unwrap()
            .is_some()
    }

    #[tokio::test]
    async fn a_project_keeps_its_number_of_pictures_and_makes_room_oldest_first() {
        let (_root, pictures) = pictures(PictureLimits {
            files: 3,
            bytes: i64::MAX,
        });
        let mut kept = Vec::new();
        for seed in 1..=3 {
            kept.push(pictures.keep("quest-1", &picture(seed)).await.unwrap());
        }
        for each in &kept {
            assert!(is_kept(&pictures, "quest-1", each).await, "{each:?}");
        }

        let fourth = pictures.keep("quest-1", &picture(4)).await.unwrap();

        assert!(!is_kept(&pictures, "quest-1", &kept[0]).await);
        for each in [&kept[1], &kept[2], &fourth] {
            assert!(is_kept(&pictures, "quest-1", each).await, "{each:?}");
        }
        let answered = pictures
            .attach("quest-1", json!({}), std::slice::from_ref(&kept[0]))
            .await
            .unwrap();
        assert_eq!(answered["pictures_not_kept"][0]["note"], MADE_ROOM);
        assert!(answered.get(REPLY_PICTURES).is_none());
    }

    #[tokio::test]
    async fn a_project_keeps_its_number_of_bytes_and_makes_room_oldest_first() {
        let all_three =
            i64::try_from((1..=3).map(|seed| picture(seed).len()).sum::<usize>()).unwrap();
        for (bytes, is_first_kept) in [(all_three, true), (all_three - 1, false)] {
            let (_root, pictures) = pictures(PictureLimits { files: 100, bytes });
            let first = pictures.keep("quest-1", &picture(1)).await.unwrap();
            let second = pictures.keep("quest-1", &picture(2)).await.unwrap();

            let third = pictures.keep("quest-1", &picture(3)).await.unwrap();

            assert_eq!(
                is_kept(&pictures, "quest-1", &first).await,
                is_first_kept,
                "{bytes}"
            );
            assert!(is_kept(&pictures, "quest-1", &second).await, "{bytes}");
            assert!(is_kept(&pictures, "quest-1", &third).await, "{bytes}");
        }
    }

    #[tokio::test]
    async fn one_projects_flood_never_drops_another_projects_pictures() {
        let (_root, pictures) = pictures(PictureLimits {
            files: 2,
            bytes: i64::MAX,
        });
        let other = pictures.keep("quest-2", &picture(200)).await.unwrap();

        for seed in 1..=10 {
            pictures.keep("quest-1", &picture(seed)).await.unwrap();
        }

        assert!(is_kept(&pictures, "quest-2", &other).await);
        let flooded = std::fs::read_dir(pictures.folder("quest-1"))
            .unwrap()
            .count();
        assert_eq!(flooded, 2);
    }

    fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
        let mut chunk = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
        chunk.extend_from_slice(kind);
        chunk.extend_from_slice(data);
        chunk.extend_from_slice(&[0; 4]);
        chunk
    }

    fn handmade_png(width: u32, height: u32, interlace: u8, pixel_data: &[u8]) -> Vec<u8> {
        let mut header = width.to_be_bytes().to_vec();
        header.extend_from_slice(&height.to_be_bytes());
        header.extend_from_slice(&[8, 2, 0, 0, interlace]);
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        packed.write_all(pixel_data).unwrap();
        let mut picture = b"\x89PNG\r\n\x1a\n".to_vec();
        picture.extend(chunk(b"IHDR", &header));
        picture.extend(chunk(b"IDAT", &packed.finish().unwrap()));
        picture.extend(chunk(b"IEND", &[]));
        picture
    }

    #[test]
    fn a_tool_picture_is_at_most_a_4k_screen() {
        for (width, height, is_kept) in [
            (4096, 2025, true),
            (4097, 1, false),
            (1, 4097, false),
            (4096, 2026, false),
            (3840, 2161, false),
        ] {
            let pixel_data = if is_kept {
                vec![0; usize::try_from(height * (1 + width * 3)).unwrap()]
            } else {
                Vec::new()
            };

            let found = check_picture(&handmade_png(width, height, 0, &pixel_data));

            assert_eq!(found.is_ok(), is_kept, "{width}x{height}: {found:?}");
        }
    }

    #[test]
    fn a_png_holds_exactly_the_pixels_its_header_gives() {
        let exact = handmade_png(4, 4, 0, &[0; 4 * 13]);
        let flood = handmade_png(4, 4, 0, &vec![0; 16 * 1024 * 1024]);
        let short = handmade_png(4, 4, 0, &[0; 4 * 13 - 1]);
        let interlaced = handmade_png(1, 1, 1, &[0, 10, 20, 30]);
        let interlaced_flood = handmade_png(1, 1, 1, &[0; 5]);

        assert!(check_picture(&exact).is_ok());
        assert!(check_picture(&png(4, 4, &[7; 48]).unwrap()).is_ok());
        assert!(check_picture(&interlaced).is_ok());
        for refused in [flood, short, interlaced_flood] {
            let said = check_picture(&refused).unwrap_err().to_string();
            assert!(said.contains("does not match"), "{said}");
        }
    }

    fn with_chunk_before_end(picture: &[u8], kind: &[u8], data: &[u8]) -> Vec<u8> {
        let end = picture.len() - 12;
        let mut changed = picture[..end].to_vec();
        changed.extend(chunk(kind, data));
        changed.extend_from_slice(&picture[end..]);
        changed
    }

    fn compressed(bytes: &[u8]) -> Vec<u8> {
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        packed.write_all(bytes).unwrap();
        packed.finish().unwrap()
    }

    #[test]
    fn a_png_with_a_second_header_animation_or_trailing_data_is_refused() {
        let plain = handmade_png(4, 4, 0, &[0; 4 * 13]);
        let header = plain[16..29].to_vec();
        let mut trailing = plain.clone();
        trailing.extend(chunk(b"tEXt", b"after\0the end"));
        let mut trailing_bytes = plain.clone();
        trailing_bytes.extend_from_slice(b"junk");
        let mut text_bomb = b"Comment\0\0".to_vec();
        text_bomb.extend(compressed(&vec![b'a'; 8 * 1024 * 1024]));
        let mut profile_bomb = b"icc\0\0".to_vec();
        profile_bomb.extend(compressed(&vec![0; 8 * 1024 * 1024]));
        let mut small_profile = b"icc\0\0".to_vec();
        small_profile.extend(compressed(&[0; 512]));

        let refused = [
            with_chunk_before_end(&plain, b"IHDR", &header),
            with_chunk_before_end(&plain, b"acTL", &[0, 0, 0, 1, 0, 0, 0, 0]),
            with_chunk_before_end(&plain, b"fcTL", &[0; 26]),
            with_chunk_before_end(&plain, b"fdAT", &[0; 8]),
            trailing,
            trailing_bytes,
            with_chunk_before_end(&plain, b"zTXt", &text_bomb),
            with_chunk_before_end(&plain, b"iCCP", &profile_bomb),
        ];

        assert!(check_picture(&plain).is_ok());
        assert!(check_picture(&with_chunk_before_end(&plain, b"iCCP", &small_profile)).is_ok());
        for (index, picture) in refused.iter().enumerate() {
            assert!(check_picture(picture).is_err(), "case {index} was kept");
        }
    }

    #[tokio::test]
    async fn keeping_a_kept_picture_again_makes_no_room() {
        let (_root, pictures) = pictures(PictureLimits {
            files: 2,
            bytes: i64::MAX,
        });
        let first = pictures.keep("quest-1", &picture(1)).await.unwrap();
        let second = pictures.keep("quest-1", &picture(2)).await.unwrap();

        pictures.keep("quest-1", &picture(1)).await.unwrap();

        assert!(is_kept(&pictures, "quest-1", &first).await);
        assert!(is_kept(&pictures, "quest-1", &second).await);
    }
}
