//! Registered project roots and shared context. All persisted writes use the
//! controller's SQLite actor; filesystem tools remain Git and ripgrep.

use crate::{
    controller::private_dir,
    project_folders::Machine,
    state::{Schema, StateError, StateStore, now_ms},
    workspace::{self, Repo},
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::Mutex,
};

pub const CEO_HOME_ID: &str = "goblins-ceo-home";
pub(crate) const CEO_HOME_FOLDER: &str = "ceo-home";

pub(crate) const SCHEMA: Schema = Schema {
    module: "projects",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS projects_v1(id TEXT PRIMARY KEY, name TEXT NOT NULL, cwd TEXT NOT NULL UNIQUE, created_at_ms INTEGER NOT NULL);
              CREATE TABLE IF NOT EXISTS project_archives_v1(project_id TEXT PRIMARY KEY REFERENCES projects_v1(id),reason TEXT NOT NULL);
              CREATE TABLE IF NOT EXISTS context_entries_v1(project_id TEXT NOT NULL REFERENCES projects_v1(id),id TEXT NOT NULL,title TEXT NOT NULL,body TEXT NOT NULL,updated_at_ms INTEGER NOT NULL,PRIMARY KEY(project_id,id));
              CREATE VIRTUAL TABLE IF NOT EXISTS context_search_v1 USING fts5(title,body,content='context_entries_v1',content_rowid='rowid');
              CREATE TRIGGER IF NOT EXISTS context_ai_v1 AFTER INSERT ON context_entries_v1 BEGIN INSERT INTO context_search_v1(rowid,title,body) VALUES(new.rowid,new.title,new.body); END;
              CREATE TRIGGER IF NOT EXISTS context_ad_v1 AFTER DELETE ON context_entries_v1 BEGIN INSERT INTO context_search_v1(context_search_v1,rowid,title,body) VALUES('delete',old.rowid,old.title,old.body); END;
              CREATE TRIGGER IF NOT EXISTS context_au_v1 AFTER UPDATE ON context_entries_v1 BEGIN INSERT INTO context_search_v1(context_search_v1,rowid,title,body) VALUES('delete',old.rowid,old.title,old.body); INSERT INTO context_search_v1(rowid,title,body) VALUES(new.rowid,new.title,new.body); END;
              CREATE TABLE IF NOT EXISTS managed_worktrees_v1(project_id TEXT NOT NULL REFERENCES projects_v1(id),id TEXT NOT NULL,data TEXT NOT NULL CHECK(json_valid(data)),PRIMARY KEY(project_id,id));",
        "CREATE TABLE IF NOT EXISTS project_notes_v1(seq INTEGER PRIMARY KEY AUTOINCREMENT,project_id TEXT NOT NULL REFERENCES projects_v1(id),id TEXT NOT NULL,digest TEXT NOT NULL,path TEXT NOT NULL,line INTEGER NOT NULL CHECK(line>=1),head TEXT,text TEXT NOT NULL,created_at_ms INTEGER NOT NULL,UNIQUE(project_id,id));
              CREATE INDEX IF NOT EXISTS project_notes_at_head_v1 ON project_notes_v1(project_id,head,seq);",
        "ALTER TABLE context_entries_v1 ADD COLUMN author TEXT NOT NULL DEFAULT 'unrecorded' CHECK(author IN ('owner','ceo','agent','unrecorded'));
              ALTER TABLE context_entries_v1 ADD COLUMN task_id TEXT;
              ALTER TABLE context_entries_v1 ADD COLUMN chat_id TEXT;
              ALTER TABLE context_entries_v1 ADD COLUMN goblin TEXT;
              ALTER TABLE context_entries_v1 ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0 CHECK(pinned IN (0,1));
              UPDATE context_entries_v1 SET author='agent' WHERE id GLOB 'agent-*';
              CREATE UNIQUE INDEX IF NOT EXISTS context_one_agent_note_per_task_v1 ON context_entries_v1(project_id,task_id) WHERE author='agent' AND task_id IS NOT NULL;
              CREATE UNIQUE INDEX IF NOT EXISTS context_one_agent_note_per_chat_v1 ON context_entries_v1(project_id,chat_id) WHERE author='agent' AND task_id IS NULL AND chat_id IS NOT NULL;",
        "ALTER TABLE project_notes_v1 ADD COLUMN end_line INTEGER CHECK(end_line BETWEEN line AND line+199);",
    ],
};

const MAX_NOTE_LINES: u32 = 200;
const MAX_NOTE_SCAN_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_NOTES: usize = 64;
pub const MAX_CEO_NOTES: usize = 16;
const NAMED_FOR_MERGING: usize = 5;
const REPOSITORY_NOTES: &str = ".goblins/notes/";
const REPOSITORY_NOTES_TREE: &str = ".goblins/notes";
const MAX_REPOSITORY_NOTE_BYTES: usize = 64 * 1024;
const MAX_REPOSITORY_NOTES_TREE_BYTES: usize = 64 * 1024;
const MAX_REPOSITORY_NOTES_LISTING: usize = 1024 * 1024;
const NOTE_FIELDS: &str =
    "project_id,id,title,body,updated_at_ms,author,task_id,goblin,pinned,chat_id";

pub(crate) const MAX_TEXT: usize = 512 * 1024;
const MAX_OUTPUT: usize = 2 * 1024 * 1024;
const MAX_TRACKED_LIST: usize = 64 * 1024 * 1024;
const MAX_IGNORED_SHOWN: usize = 8;
const MAX_HISTORY: usize = 200;
const MAX_NOTES_AT_HEAD: usize = 500;
const MAX_NOTE_BYTES: usize = 2048;
const COMMIT_FORMAT: &str = "--format=%H%x00%an%x00%ct%x00%s";
const COMMIT_FIELDS: usize = 4;
const MAX_COMMIT_FIELD_BYTES: usize = 1024;
const MAX_HISTORY_READ: usize = 16 * 1024 * 1024;
const FILE_CHANGED: &str = "the file changed since it was read; read it again";
pub(crate) const STAGED_PREFIX: &str = ".goblins-save-";
const REPOSITORY_FILES: &str =
    "the path reaches the repository's .git entry or Git folder, which a save never edits";

#[derive(Clone, Copy, PartialEq, Eq)]
struct Identity {
    device: u64,
    inode: u64,
}

fn identity(metadata: &std::fs::Metadata) -> Identity {
    use std::os::unix::fs::MetadataExt;
    Identity {
        device: metadata.dev(),
        inode: metadata.ino(),
    }
}

fn repository_identities(root: &Path, git_folders: Option<&[PathBuf]>) -> Result<Vec<Identity>> {
    let entry = root.join(".git");
    let mut identities = Vec::new();
    for seen in [std::fs::symlink_metadata(&entry), std::fs::metadata(&entry)] {
        match seen {
            Ok(metadata) => identities.push(identity(&metadata)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("inspect the project's .git entry"),
        }
    }
    let Some(git_folders) = git_folders else {
        ensure!(
            identities.is_empty(),
            "Git cannot read this project's repository, so a save cannot tell its Git files apart"
        );
        return Ok(identities);
    };
    for folder in git_folders {
        identities.push(identity(
            &std::fs::metadata(folder).with_context(|| format!("inspect {}", folder.display()))?,
        ));
    }
    Ok(identities)
}

fn refuse_repository(entry: &std::fs::File, protected: &[Identity]) -> Result<()> {
    ensure!(
        !protected.contains(&identity(&entry.metadata()?)),
        REPOSITORY_FILES
    );
    Ok(())
}

fn is_plain_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let is_short_git = lower.strip_prefix("git~").is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    });
    lower != ".git" && !is_short_git && !name.contains(':') && !name.ends_with(['.', ' '])
}

#[derive(Debug, thiserror::Error)]
#[error(
    "worktree {worktree_id} holds {count} paths Git ignores ({shown}), and removing it deletes them with no backup; remove it only if they may go, by confirming discard_ignored={worktree_id}"
)]
pub struct IgnoredFilesKept {
    pub worktree_id: String,
    pub shown: String,
    pub count: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum WorktreeHold {
    #[error("it holds commits that have not landed in its project")]
    Unlanded,
    #[error("it holds {} paths Git ignores ({}), which removing it would delete", .0.count, .0.shown)]
    IgnoredFiles(IgnoredFilesKept),
    #[error("it holds changes that are not committed")]
    Uncommitted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub cwd: PathBuf,
    pub created_at_ms: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegisterProject {
    pub id: String,
    pub name: String,
    pub cwd: PathBuf,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteAuthor {
    Owner,
    Ceo,
    Agent,
    Repository,
    Unrecorded,
}
impl NoteAuthor {
    pub fn word(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Ceo => "ceo",
            Self::Agent => "agent",
            Self::Repository => "repository",
            Self::Unrecorded => "unrecorded",
        }
    }
    fn from_column(value: &str) -> rusqlite::Result<Self> {
        match value {
            "owner" => Ok(Self::Owner),
            "ceo" => Ok(Self::Ceo),
            "agent" => Ok(Self::Agent),
            "unrecorded" => Ok(Self::Unrecorded),
            other => Err(rusqlite::Error::InvalidColumnType(
                5,
                format!("note author {other}"),
                rusqlite::types::Type::Text,
            )),
        }
    }
    fn holder(self) -> &'static str {
        match self {
            Self::Owner => "the owner",
            Self::Ceo => "the CEO",
            Self::Agent => "another goblin's task or session",
            Self::Repository => "the repository",
            Self::Unrecorded => {
                "the owner to change, since it was written before authors were recorded"
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteWriter {
    Owner,
    Ceo {
        goblin: Option<String>,
    },
    Agent {
        task_id: Option<String>,
        chat_id: String,
        goblin: Option<String>,
    },
}
impl NoteWriter {
    fn author(&self) -> NoteAuthor {
        match self {
            Self::Owner => NoteAuthor::Owner,
            Self::Ceo { .. } => NoteAuthor::Ceo,
            Self::Agent { .. } => NoteAuthor::Agent,
        }
    }
    fn refusal(&self, old: &ContextEntry) -> Option<String> {
        if old.pinned && *self != Self::Owner {
            return Some(format!(
                "note {} is pinned by the owner, so only the owner changes it; the owner must unpin it first",
                old.id
            ));
        }
        let is_allowed = match self {
            Self::Owner => old.author != NoteAuthor::Repository,
            Self::Ceo { .. } => matches!(old.author, NoteAuthor::Ceo | NoteAuthor::Agent),
            Self::Agent {
                task_id: Some(task),
                ..
            } => old.author == NoteAuthor::Agent && old.task_id.as_deref() == Some(task),
            Self::Agent {
                task_id: None,
                chat_id,
                ..
            } => {
                old.author == NoteAuthor::Agent
                    && old.task_id.is_none()
                    && old.chat_id.as_deref() == Some(chat_id)
            }
        };
        (!is_allowed).then(|| {
            format!(
                "note {} belongs to {}; write in your own note",
                old.id,
                old.author.holder()
            )
        })
    }
    fn task_id(&self) -> Option<&str> {
        match self {
            Self::Agent { task_id, .. } => task_id.as_deref(),
            Self::Owner | Self::Ceo { .. } => None,
        }
    }
    fn chat_id(&self) -> Option<&str> {
        match self {
            Self::Agent { chat_id, .. } => Some(chat_id),
            Self::Owner | Self::Ceo { .. } => None,
        }
    }
    fn goblin(&self) -> Option<&str> {
        match self {
            Self::Agent { goblin, .. } | Self::Ceo { goblin } => goblin.as_deref(),
            Self::Owner => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotesSkipped {
    TooMany,
    Unreadable,
}

#[derive(Debug, Clone, Default)]
pub struct RepositoryNotes {
    pub notes: Vec<ContextEntry>,
    pub skipped: Option<NotesSkipped>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextEntry {
    pub project_id: String,
    pub id: String,
    pub title: String,
    pub body: String,
    pub updated_at_ms: i64,
    pub author: NoteAuthor,
    pub task_id: Option<String>,
    pub goblin: Option<String>,
    pub pinned: bool,
    pub origin: String,
    pub sha256: String,
    #[serde(skip)]
    pub chat_id: Option<String>,
    #[serde(skip)]
    pub body_bytes: usize,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteContext {
    pub id: String,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub expected_updated_at_ms: Option<i64>,
    #[serde(default)]
    pub pinned: Option<bool>,
}

pub fn note_digest(title: &str, body: &str) -> String {
    hex::encode(Sha256::digest(format!("{title}\n{body}").as_bytes()))
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFile {
    pub path: String,
    pub kind: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileList {
    pub files: Vec<ProjectFile>,
    pub truncated: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileContent {
    pub path: String,
    pub content: String,
    pub sha256: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Changes {
    pub head: Option<String>,
    pub branch: Option<String>,
    pub summary: String,
    pub diff: String,
    pub truncated: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryCommit {
    pub id: String,
    pub subject: String,
    pub author: String,
    pub committed_at_ms: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct History {
    pub commits: Vec<HistoryCommit>,
    pub truncated: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommitDiff {
    pub commit: HistoryCommit,
    pub diff: String,
    pub truncated: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddNote {
    pub operation_id: String,
    pub path: String,
    pub line: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    pub head: Option<String>,
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectNote {
    pub id: String,
    pub path: String,
    pub line: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    pub text: String,
    pub head: Option<String>,
    pub created_at_ms: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedWorktree {
    pub id: String,
    pub project_id: String,
    pub path: PathBuf,
    pub base_head: String,
    pub state: String,
    pub created_at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_dir: Option<PathBuf>,
}

/// A bounded raster image for authenticated owner preview; not a chat upload.
pub struct ProjectImage {
    pub content: Vec<u8>,
    pub media_type: &'static str,
    pub width: u32,
    pub height: u32,
    pub sha256: String,
}

// Parse only enough of the bounded raster container to enforce dimensions.
// This is not a full image decoder; the browser still validates image bytes.
fn image_dimensions(bytes: &[u8], is_project_preview: bool) -> Result<(&'static str, u32, u32)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ensure!(
            bytes.len() >= 33 && bytes[8..12] == [0, 0, 0, 13] && &bytes[12..16] == b"IHDR",
            "invalid PNG header"
        );
        let w = u32::from_be_bytes(bytes[16..20].try_into()?);
        let h = u32::from_be_bytes(bytes[20..24].try_into()?);
        return Ok(("image/png", w, h));
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        let mut offset = 2;
        while offset < bytes.len() {
            ensure!(bytes[offset] == 0xff, "invalid JPEG marker");
            while bytes.get(offset) == Some(&0xff) {
                offset += 1;
            }
            let marker = *bytes.get(offset).context("truncated JPEG marker")?;
            offset += 1;
            if matches!(marker, 0xd9 | 0xda) {
                break;
            }
            ensure!(
                !matches!(marker, 0x00 | 0x01 | 0xd0..=0xd8),
                "invalid JPEG segment"
            );
            let length = bytes
                .get(offset..offset + 2)
                .context("truncated JPEG segment")?;
            let length = usize::from(u16::from_be_bytes(length.try_into()?));
            ensure!(
                length >= 2 && offset + length <= bytes.len(),
                "invalid JPEG segment length"
            );
            if matches!(marker, 0xc0..=0xc2) {
                ensure!(length >= 8, "truncated JPEG frame");
                let h = u16::from_be_bytes(bytes[offset + 3..offset + 5].try_into()?);
                let w = u16::from_be_bytes(bytes[offset + 5..offset + 7].try_into()?);
                return Ok(("image/jpeg", u32::from(w), u32::from(h)));
            }
            offset += length;
        }
    }
    if !is_project_preview {
        bail!("only bounded PNG and JPEG raster previews are supported")
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        ensure!(bytes.len() >= 13, "truncated GIF header");
        let width = u16::from_le_bytes(bytes[6..8].try_into()?);
        let height = u16::from_le_bytes(bytes[8..10].try_into()?);
        return Ok(("image/gif", width.into(), height.into()));
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        ensure!(bytes.len() >= 20, "truncated WebP header");
        let size = u32::from_le_bytes(bytes[4..8].try_into()?);
        let chunk_size = u32::from_le_bytes(bytes[16..20].try_into()?);
        ensure!(size as usize == bytes.len() - 8, "invalid WebP size");
        let data = bytes[20..]
            .get(..chunk_size as usize)
            .context("truncated WebP chunk")?;
        let (width, height) = match &bytes[12..16] {
            b"VP8 " => {
                ensure!(
                    data.len() >= 10 && data[0] & 1 == 0 && data[3..6] == [0x9d, 1, 0x2a],
                    "invalid WebP key frame"
                );
                let width = u16::from_le_bytes(data[6..8].try_into()?) & 0x3fff;
                let height = u16::from_le_bytes(data[8..10].try_into()?) & 0x3fff;
                (u32::from(width), u32::from(height))
            }
            b"VP8L" => {
                ensure!(data.len() >= 5 && data[0] == 0x2f, "invalid lossless WebP");
                let bits = u32::from_le_bytes(data[1..5].try_into()?);
                ensure!(bits >> 29 == 0, "invalid WebP version");
                ((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)
            }
            b"VP8X" => {
                ensure!(data.len() == 10, "invalid extended WebP header");
                let width = u32::from_le_bytes([data[4], data[5], data[6], 0]);
                let height = u32::from_le_bytes([data[7], data[8], data[9], 0]);
                (width + 1, height + 1)
            }
            _ => bail!("unsupported WebP header"),
        };
        return Ok(("image/webp", width, height));
    }
    bail!("only bounded GIF, WebP, PNG and JPEG raster previews are supported")
}

pub(crate) fn raster(bytes: &[u8]) -> Result<(&'static str, u32, u32)> {
    bounded_raster(bytes, false)
}

fn validate_gif_frames(bytes: &[u8], width: u32, height: u32) -> Result<()> {
    let palette_size = |flags: u8| {
        if flags & 0x80 == 0 {
            0
        } else {
            6usize << (flags & 7)
        }
    };
    let mut blocks = bytes
        .get(13 + palette_size(bytes[10])..)
        .context("truncated GIF palette")?;
    let mut has_frame = false;
    while let Some(&marker) = blocks.split_off_first() {
        match marker {
            0x3b if has_frame => return Ok(()),
            0x21 => {
                let label = blocks
                    .split_off_first()
                    .context("missing GIF extension label")?;
                if *label == 0xf9 {
                    let control = blocks
                        .split_off(..6)
                        .context("truncated GIF graphic control extension")?;
                    ensure!(
                        control[0] == 4 && control[5] == 0,
                        "invalid GIF graphic control extension"
                    );
                    continue;
                }
            }
            0x2c => {
                let frame = blocks.split_off(..9).context("truncated GIF descriptor")?;
                let word = |i: usize| u32::from(u16::from_le_bytes([frame[i], frame[i + 1]]));
                let (left, top, w, h) = (word(0), word(2), word(4), word(6));
                ensure!(
                    w > 0 && h > 0 && left + w <= width && top + h <= height,
                    "GIF frame exceeds image dimensions"
                );
                blocks
                    .split_off(..palette_size(frame[8]) + 1)
                    .context("truncated GIF image data")?;
                has_frame = true;
            }
            _ => bail!("invalid GIF block"),
        }
        loop {
            let size = *blocks.split_off_first().context("truncated GIF block")?;
            if size == 0 {
                break;
            }
            blocks
                .split_off(..usize::from(size))
                .context("truncated GIF data")?;
        }
    }
    bail!("missing GIF trailer")
}

fn bounded_raster(bytes: &[u8], is_project_preview: bool) -> Result<(&'static str, u32, u32)> {
    let (media_type, width, height) = image_dimensions(bytes, is_project_preview)?;
    ensure!(
        width > 0
            && height > 0
            && width <= 8192
            && height <= 8192
            && u64::from(width) * u64::from(height) <= 32_000_000,
        "image dimensions exceed the preview limit"
    );
    if media_type == "image/gif" {
        validate_gif_frames(bytes, width, height)?;
    }
    Ok((media_type, width, height))
}

pub(crate) enum FileChange {
    Diff(String),
    Added(String),
}

pub(crate) fn open_entry(
    directory: &cap_std::fs::Dir,
    name: &Path,
    is_folder: bool,
) -> Result<std::fs::File> {
    let seen = directory
        .symlink_metadata(name)
        .with_context(|| format!("{} does not exist", name.display()))?;
    ensure!(
        !seen.file_type().is_symlink(),
        "{} is a symbolic link, and a link is never followed",
        name.display()
    );
    let mut options = cap_std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(
            libc::O_NOFOLLOW
                | libc::O_CLOEXEC
                | if is_folder {
                    libc::O_DIRECTORY
                } else {
                    libc::O_NONBLOCK
                },
        );
    }
    let file = directory.open_with(name, &options)?.into_std();
    let opened = file.metadata()?;
    ensure!(
        opened.is_dir() == is_folder,
        "{} is not the kind of entry the path names",
        name.display()
    );
    #[cfg(unix)]
    {
        use cap_std::fs::MetadataExt;
        use std::os::unix::fs::MetadataExt as _;
        ensure!(
            opened.dev() == seen.dev() && opened.ino() == seen.ino(),
            "{} changed while it was opened",
            name.display()
        );
    }
    Ok(file)
}

fn parent_without_links<'a>(
    root: &Path,
    relative: &'a str,
    protected: &[Identity],
) -> Result<(cap_std::fs::Dir, &'a Path)> {
    let mut root_options = std::fs::OpenOptions::new();
    root_options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        root_options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    let root = root_options.open(root).context("open the worktree")?;
    refuse_repository(&root, protected)?;
    let mut directory = cap_std::fs::Dir::from_std_file(root);
    let parts: Vec<&Path> = Path::new(relative)
        .components()
        .map(|part| Path::new(part.as_os_str()))
        .collect();
    let (name, folders) = parts.split_last().context("the path names no file")?;
    for folder in folders {
        let opened = open_entry(&directory, folder, true)?;
        refuse_repository(&opened, protected)?;
        directory = cap_std::fs::Dir::from_std_file(opened);
    }
    Ok((directory, name))
}

fn read_inside_without_links(root: &Path, relative: &str, limit: usize) -> Result<Vec<u8>> {
    let (directory, name) = parent_without_links(root, relative, &[])?;
    read_entry(&directory, name, relative, limit)
}

fn editable_digest(directory: &cap_std::fs::Dir, name: &Path, relative: &str) -> Result<String> {
    let content = read_entry(directory, name, relative, MAX_TEXT)?;
    ensure!(!content.contains(&0), "file is binary");
    Ok(hex::encode(Sha256::digest(&content)))
}

fn replace_inside_without_links(
    root: &Path,
    relative: &str,
    protected: &[Identity],
    staged: &str,
    expected_sha256: &str,
    content: &[u8],
) -> Result<()> {
    use std::io::Write;
    let (directory, name) = parent_without_links(root, relative, protected)?;
    let target = open_entry(&directory, name, false)?;
    refuse_repository(&target, protected)?;
    if editable_digest(&directory, name, relative)? != expected_sha256 {
        return Err(StateError::Conflict(FILE_CHANGED.into()).into());
    }
    let permissions = target.metadata()?.permissions();
    let mut options = cap_std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    let mut file = directory.open_with(staged, &options)?.into_std();
    let replaced = (|| -> Result<()> {
        file.write_all(content)?;
        file.set_permissions(permissions)?;
        file.sync_all()?;
        if editable_digest(&directory, name, relative)? != expected_sha256 {
            return Err(StateError::Conflict(FILE_CHANGED.into()).into());
        }
        directory.rename(staged, &directory, name)?;
        Ok(())
    })();
    if replaced.is_err() {
        let _ = directory.remove_file(staged);
    }
    replaced?;
    directory.try_clone()?.into_std_file().sync_all()?;
    Ok(())
}

fn validate_editable(relative: &str) -> Result<()> {
    validate_relative(relative, false)?;
    ensure!(
        Path::new(relative)
            .components()
            .all(|part| is_plain_name(&part.as_os_str().to_string_lossy())),
        "files inside .git are never edited, and no part of an edited path holds a colon, ends in a dot or a space, or reads git~ and digits"
    );
    Ok(())
}

fn history_commit(fields: &[Vec<u8>]) -> Option<HistoryCommit> {
    let [id, author, seconds, subject] = fields else {
        return None;
    };
    let id = std::str::from_utf8(id)
        .ok()
        .filter(|id| matches!(id.len(), 40 | 64) && is_commit_id(id))?;
    let seconds = std::str::from_utf8(seconds).ok()?.parse::<i64>().ok()?;
    Some(HistoryCommit {
        id: id.to_owned(),
        author: String::from_utf8_lossy(author).into_owned(),
        committed_at_ms: seconds.saturating_mul(1000),
        subject: String::from_utf8_lossy(subject).into_owned(),
    })
}

async fn history_commits(
    output: impl tokio::io::AsyncRead + Unpin,
) -> Result<(Vec<HistoryCommit>, bool)> {
    use tokio::io::AsyncBufReadExt;
    let mut reader = tokio::io::BufReader::new(output);
    let (mut commits, mut fields, mut field, mut read) = (Vec::new(), Vec::new(), Vec::new(), 0);
    let is_cut = loop {
        let chunk = reader.fill_buf().await?;
        if chunk.is_empty() {
            break false;
        }
        let length = chunk.len();
        for byte in chunk {
            if *byte != 0 {
                if field.len() < MAX_COMMIT_FIELD_BYTES {
                    field.push(*byte);
                }
                continue;
            }
            fields.push(std::mem::take(&mut field));
            if fields.len() == COMMIT_FIELDS {
                commits.extend(history_commit(&fields));
                fields.clear();
            }
        }
        reader.consume(length);
        read += length;
        if read > MAX_HISTORY_READ {
            break true;
        }
    };
    if fields.len() == COMMIT_FIELDS - 1 {
        fields.push(field);
        commits.extend(history_commit(&fields));
    }
    Ok((commits, is_cut))
}

async fn read_commits(repo: &Repo, revisions: &[&str]) -> Result<(Vec<HistoryCommit>, bool)> {
    let mut command = Command::from(repo.git_command());
    command
        .args(["log", "--no-show-signature", "-z", COMMIT_FORMAT])
        .args(revisions)
        .arg("--")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn().context("start git")?;
    let stdout = child.stdout.take().context("git stdout")?;
    let (commits, is_cut) = tokio::time::timeout(Duration::from_secs(30), history_commits(stdout))
        .await
        .context("git timed out")??;
    if is_cut {
        child.start_kill()?;
    }
    let status = child.wait().await?;
    ensure!(is_cut || status.success(), "git could not read the history");
    Ok((commits, is_cut))
}

fn note_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProjectNote> {
    Ok(ProjectNote {
        id: row.get(0)?,
        path: row.get(1)?,
        line: row.get(2)?,
        end_line: row.get(6)?,
        text: row.get(3)?,
        head: row.get(4)?,
        created_at_ms: row.get(5)?,
    })
}

fn is_commit_id(value: &str) -> bool {
    (7..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn read_entry(
    directory: &cap_std::fs::Dir,
    name: &Path,
    relative: &str,
    limit: usize,
) -> Result<Vec<u8>> {
    use std::io::Read;
    let file = open_entry(directory, name, false)?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "{relative} is not a regular file");
    ensure!(
        metadata.len() <= limit as u64,
        "{relative} is larger than {limit} bytes"
    );
    let mut content = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut content)?;
    ensure!(
        content.len() <= limit,
        "{relative} is larger than {limit} bytes"
    );
    Ok(content)
}

pub struct ProjectService {
    pub store: StateStore,
    state_dir: PathBuf,
    pub(crate) mutations: Mutex<()>,
    pub(crate) redis: Option<crate::redis_cache::Redis>,
    git_reads: std::sync::atomic::AtomicU64,
    pub(crate) upkeep: Mutex<()>,
    machine: OnceLock<Machine>,
}

impl ProjectService {
    pub async fn open(store: StateStore, state_dir: PathBuf) -> Result<Arc<Self>> {
        private_dir(&state_dir.join("worktrees"))?;
        Ok(Arc::new(Self {
            store,
            state_dir,
            mutations: Mutex::new(()),
            redis: crate::redis_cache::Redis::configured(),
            git_reads: std::sync::atomic::AtomicU64::new(0),
            upkeep: Mutex::new(()),
            machine: OnceLock::new(),
        }))
    }

    pub(crate) fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    pub fn machine(&self) -> &Machine {
        self.machine.get_or_init(Machine::running)
    }

    pub fn set_machine(&self, machine: Machine) {
        assert!(
            self.machine.set(machine).is_ok(),
            "the machine was already read"
        );
    }

    pub async fn ceo_directory(&self, id: &str) -> Result<PathBuf> {
        if id != CEO_HOME_ID {
            return Ok(self.get(id).await?.cwd);
        }
        let home = self.state_dir.join(CEO_HOME_FOLDER);
        private_dir(&home)?;
        Ok(home)
    }

    pub async fn attachment_scope(&self, directory: &Path) -> Result<Option<String>> {
        if directory == self.state_dir.join(CEO_HOME_FOLDER) {
            return Ok(Some(CEO_HOME_ID.into()));
        }
        self.owner_of(directory).await
    }

    pub async fn register(&self, request: RegisterProject) -> Result<Project> {
        validate_id(&request.id)?;
        bounded_text(&request.name, 128, false)?;
        let cwd = self
            .machine()
            .local_if_windows(&request.cwd)?
            .canonicalize()
            .context("project directory does not exist")?;
        ensure!(
            cwd.is_dir() && cwd.to_str().is_some(),
            "project must be a UTF-8 directory"
        );
        ensure!(
            request.id != CEO_HOME_ID && !cwd.starts_with(self.state_dir.join(CEO_HOME_FOLDER)),
            "the CEO home is reserved for its conversation"
        );
        let _guard = self.mutations.lock().await;
        if let Some(previous) = self
            .list()
            .await?
            .into_iter()
            .find(|p| p.id == request.id || p.cwd == cwd)
        {
            ensure!(
                previous.id == request.id && previous.cwd == cwd && previous.name == request.name,
                "project identity already refers to another registration"
            );
            return Ok(previous);
        }
        let project = Project {
            id: request.id,
            name: request.name,
            cwd,
            created_at_ms: now_ms(),
        };
        let saved = project.clone();
        self.store
            .call(move |db, _| {
                db.execute(
                    "INSERT INTO projects_v1 VALUES(?1,?2,?3,?4)",
                    params![
                        saved.id,
                        saved.name,
                        saved.cwd.to_str(),
                        saved.created_at_ms
                    ],
                )?;
                Ok(())
            })
            .await?;
        Ok(project)
    }
    pub async fn list(&self) -> Result<Vec<Project>> {
        Ok(self.store.call(|db,_| {
            let mut statement=db.prepare("SELECT id,name,cwd,created_at_ms FROM projects_v1 WHERE id NOT IN (SELECT project_id FROM project_archives_v1) ORDER BY name,id")?;
            Ok(statement.query_map([],|r| Ok(Project { id:r.get(0)?, name:r.get(1)?, cwd:PathBuf::from(r.get::<_,String>(2)?), created_at_ms:r.get(3)? }))?.collect::<std::result::Result<Vec<_>,_>>()?)
        }).await?)
    }
    pub async fn get(&self, id: &str) -> Result<Project> {
        validate_id(id)?;
        let key = id.to_owned();
        let project = self
            .store
            .call(move |db, _| {
                Ok(db
                    .query_row(
                        "SELECT id,name,cwd,created_at_ms FROM projects_v1 WHERE id=?1 AND id NOT IN (SELECT project_id FROM project_archives_v1)",
                        [key],
                        |r| {
                            Ok(Project {
                                id: r.get(0)?,
                                name: r.get(1)?,
                                cwd: PathBuf::from(r.get::<_, String>(2)?),
                                created_at_ms: r.get(3)?,
                            })
                        },
                    )
                    .optional()?)
            })
            .await?
            .context("project is not registered")?;
        ensure!(
            project
                .cwd
                .canonicalize()
                .context("project directory is unavailable")?
                == project.cwd
                && project.cwd.is_dir(),
            "project root changed; register the intended directory explicitly"
        );
        Ok(project)
    }

    pub async fn owner_of(&self, directory: &Path) -> Result<Option<String>> {
        let directory = directory.to_owned();
        Ok(self
            .store
            .call(move |db, _| {
                let mut worktrees = db.prepare("SELECT data FROM managed_worktrees_v1")?;
                for data in worktrees.query_map([], |r| r.get::<_, String>(0))? {
                    let worktree: ManagedWorktree = serde_json::from_str(&data?)?;
                    if worktree.path == directory {
                        return Ok(Some(worktree.project_id));
                    }
                }
                Ok(db
                    .query_row(
                        "SELECT id FROM projects_v1 WHERE cwd=?1 AND id NOT IN (SELECT project_id FROM project_archives_v1)",
                        [directory.to_string_lossy()],
                        |r| r.get(0),
                    )
                    .optional()?)
            })
            .await?)
    }

    /// A managed task worktree may use integrations authorized for its source
    /// project. Only a durable worktree record and matching Git common-dir can
    /// establish that lineage; a caller cannot supply an arbitrary parent.
    pub async fn authorization_roots(&self, id: &str) -> Result<Vec<PathBuf>> {
        let project = self.get(id).await?;
        let records = self
            .store
            .call(|db, _| {
                let mut statement = db.prepare("SELECT data FROM managed_worktrees_v1")?;
                statement
                    .query_map([], |r| r.get::<_, String>(0))?
                    .map(|r| Ok(serde_json::from_str::<ManagedWorktree>(&r?)?))
                    .collect::<std::result::Result<Vec<_>, StateError>>()
            })
            .await?;
        let mut roots = vec![project.cwd.clone()];
        if let Some(record) = records
            .into_iter()
            .find(|r| r.state == "ready" && r.path == project.cwd)
        {
            let source = self.get(&record.project_id).await?;
            let child = self.worktree_repo(&record).await?;
            let parent = Repo::checkout(&source.cwd);
            let same = tokio::task::spawn_blocking(move || {
                Ok::<_, anyhow::Error>(
                    workspace::inspect(&child)?.common_dir.canonicalize()?
                        == workspace::inspect(&parent)?.common_dir.canonicalize()?,
                )
            })
            .await??;
            ensure!(
                same,
                "managed worktree no longer belongs to its source repository"
            );
            roots.push(source.cwd);
        }
        Ok(roots)
    }
    pub async fn context(&self, project_id: &str) -> Result<Vec<ContextEntry>> {
        self.get(project_id).await?;
        let project_id = project_id.to_owned();
        Ok(self.store.call(move |db,_| {
            let mut s=db.prepare(&format!("SELECT {NOTE_FIELDS} FROM context_entries_v1 WHERE project_id=?1 ORDER BY title,id"))?;
            Ok(s.query_map([project_id],context_row)?.collect::<std::result::Result<Vec<_>,_>>()?)
        }).await?)
    }
    pub(crate) async fn note_heads(
        &self,
        project_id: &str,
        body_bytes: usize,
    ) -> Result<Vec<ContextEntry>> {
        self.get(project_id).await?;
        let project_id = project_id.to_owned();
        let limit = i64::try_from(body_bytes)?;
        Ok(self.store.call(move |db,_| {
            let mut s=db.prepare("SELECT project_id,id,title,substr(CAST(body AS BLOB),1,?2),updated_at_ms,author,task_id,goblin,pinned,chat_id,length(CAST(body AS BLOB)) FROM context_entries_v1 WHERE project_id=?1 ORDER BY title,id")?;
            let rows = s.query_map(params![project_id, limit],|row| {
                let head: Vec<u8> = row.get(3)?;
                let whole = match std::str::from_utf8(&head) {
                    Ok(_) => head.len(),
                    Err(error) => error.valid_up_to(),
                };
                let body = String::from_utf8(head[..whole].to_vec()).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Blob, Box::new(error))
                })?;
                let mut entry = context_entry(row, body)?;
                entry.body_bytes = usize::try_from(row.get::<_, i64>(10)?).unwrap_or(usize::MAX);
                Ok(entry)
            })?.collect::<std::result::Result<Vec<_>,_>>()?;
            Ok(rows)
        }).await?)
    }
    pub fn git_reads(&self) -> u64 {
        self.git_reads.load(std::sync::atomic::Ordering::Relaxed)
    }
    async fn counted_git(&self, repo: &Repo, args: &[&str], limit: usize) -> Result<CommandOutput> {
        self.git_reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        git_read(repo, args, limit).await
    }
    pub async fn put_context(
        &self,
        project_id: &str,
        request: WriteContext,
        writer: NoteWriter,
    ) -> Result<ContextEntry> {
        self.get(project_id).await?;
        validate_id(&request.id)?;
        bounded_text(&request.title, 256, false)?;
        ensure!(
            !request.title.chars().any(crate::shows::is_hidden),
            "a note's title is one line with no control, format or separator characters"
        );
        bounded_text(&request.body, MAX_TEXT, true)?;
        ensure!(
            !request
                .body
                .chars()
                .any(|c| !matches!(c, '\t' | '\n' | '\r') && crate::shows::is_hidden(c)),
            "a note's body holds no control, format or separator characters other than tabs and line breaks"
        );
        ensure!(
            request.pinned.is_none() || writer == NoteWriter::Owner,
            "only the owner pins a note"
        );
        if let Some(goblin) = writer.goblin() {
            bounded_text(goblin, 128, false)?;
        }
        let project_id = project_id.to_owned();
        Ok(self.store.call(move |db,clock| {
            let tx=db.transaction()?;
            let old=tx.query_row(&format!("SELECT {NOTE_FIELDS} FROM context_entries_v1 WHERE project_id=?1 AND id=?2"),params![project_id,request.id],context_row).optional()?;
            let pinned = request.pinned.unwrap_or(old.as_ref().is_some_and(|old| old.pinned));
            if let Some(old)=&old {
                if let Some(refusal) = writer.refusal(old) { return Err(StateError::InvalidInput(refusal)); }
                if old.title==request.title && old.body==request.body && old.pinned==pinned { return Ok(old.clone()); }
                if request.expected_updated_at_ms!=Some(old.updated_at_ms) { return Err(StateError::InvalidInput("context changed; reload before saving".into())); }
            } else if request.expected_updated_at_ms.is_some() {
                return Err(StateError::InvalidInput("context entry no longer exists".into()));
            }
            if let Some(task_id) = writer.task_id() {
                let kept: Option<String> = tx.query_row("SELECT id FROM context_entries_v1 WHERE project_id=?1 AND author='agent' AND task_id=?2 AND id<>?3",params![project_id,task_id,request.id],|r|r.get(0)).optional()?;
                if let Some(kept) = kept { return Err(StateError::InvalidInput(format!("task {task_id} already keeps its note as {kept}; one note per task, so update that note"))); }
            } else if let Some(chat_id) = writer.chat_id() {
                let kept: Option<String> = tx.query_row("SELECT id FROM context_entries_v1 WHERE project_id=?1 AND author='agent' AND task_id IS NULL AND chat_id=?2 AND id<>?3",params![project_id,chat_id,request.id],|r|r.get(0)).optional()?;
                if let Some(kept) = kept { return Err(StateError::InvalidInput(format!("this session already keeps its note as {kept}; one note per session, so update that note"))); }
            }
            if old.is_none() && let Some(refusal) = over_cap(&tx, &project_id, writer.author())? {
                return Err(StateError::InvalidInput(refusal));
            }
            let is_only_pinning = old.as_ref().is_some_and(|old| old.title==request.title && old.body==request.body);
            let (author, task_id, chat_id, goblin) = match &old {
                Some(old) if is_only_pinning => (old.author, old.task_id.clone(), old.chat_id.clone(), old.goblin.clone()),
                _ => (writer.author(), writer.task_id().map(str::to_owned), writer.chat_id().map(str::to_owned), writer.goblin().map(str::to_owned)),
            };
            let updated_at_ms = clock.now_ms().max(old.map_or(0,|e|e.updated_at_ms.saturating_add(1)));
            tx.execute("INSERT INTO context_entries_v1(project_id,id,title,body,updated_at_ms,author,task_id,goblin,pinned,chat_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10) ON CONFLICT(project_id,id) DO UPDATE SET title=excluded.title,body=excluded.body,updated_at_ms=excluded.updated_at_ms,author=excluded.author,task_id=excluded.task_id,goblin=excluded.goblin,pinned=excluded.pinned,chat_id=excluded.chat_id",params![project_id,request.id,request.title,request.body,updated_at_ms,author.word(),task_id,goblin,pinned,chat_id])?;
            let saved = tx.query_row(&format!("SELECT {NOTE_FIELDS} FROM context_entries_v1 WHERE project_id=?1 AND id=?2"),params![project_id,request.id],context_row)?;
            tx.commit()?; Ok(saved)
        }).await?)
    }
    pub async fn delete_context(
        &self,
        project_id: &str,
        note_id: &str,
        writer: NoteWriter,
    ) -> Result<ContextEntry> {
        self.get(project_id).await?;
        validate_id(note_id)?;
        let (project_id, note_id) = (project_id.to_owned(), note_id.to_owned());
        Ok(self.store.call(move |db,_| {
            let tx=db.transaction()?;
            let Some(old)=tx.query_row(&format!("SELECT {NOTE_FIELDS} FROM context_entries_v1 WHERE project_id=?1 AND id=?2"),params![project_id,note_id],context_row).optional()? else {
                return Err(StateError::InvalidInput(format!("there is no note {note_id} in this project")));
            };
            let is_allowed = match &writer {
                NoteWriter::Owner => true,
                NoteWriter::Ceo { .. } => {
                    matches!(old.author, NoteAuthor::Agent | NoteAuthor::Ceo) && !old.pinned
                }
                NoteWriter::Agent { .. } => false,
            };
            if !is_allowed {
                return Err(StateError::InvalidInput(format!("only the owner removes note {note_id}; the CEO removes only unpinned notes that goblins wrote")));
            }
            tx.execute("DELETE FROM context_entries_v1 WHERE project_id=?1 AND id=?2",params![project_id,note_id])?;
            tx.commit()?;
            Ok(old)
        }).await?)
    }
    pub async fn committed_head(&self, id: &str) -> Result<Option<String>> {
        let project = self.get(id).await?;
        let repo = self.repo(&project.cwd).await?;
        let output = git_read(
            &repo,
            &[
                "--no-replace-objects",
                "rev-parse",
                "--verify",
                "--quiet",
                "HEAD^{commit}",
            ],
            128,
        )
        .await?;
        if output.status != 0 {
            return Ok(None);
        }
        Ok(Some(String::from_utf8(output.stdout)?.trim().to_owned()))
    }
    pub async fn repository_notes(
        &self,
        project_id: &str,
        revision: &str,
    ) -> Result<RepositoryNotes> {
        let project = self.get(project_id).await?;
        ensure!(
            matches!(revision.len(), 40 | 64) && revision.bytes().all(|b| b.is_ascii_hexdigit()),
            "repository notes are read at a full commit"
        );
        let repo = self.repo(&project.cwd).await?;
        let tree = format!("{revision}:{REPOSITORY_NOTES_TREE}");
        let size = self
            .counted_git(
                &repo,
                &["--no-replace-objects", "cat-file", "-s", &tree],
                64,
            )
            .await?;
        if size.status != 0 {
            return Ok(RepositoryNotes::default());
        }
        let size: usize = String::from_utf8(size.stdout)?.trim().parse()?;
        if size > MAX_REPOSITORY_NOTES_TREE_BYTES {
            return Ok(RepositoryNotes {
                notes: Vec::new(),
                skipped: Some(NotesSkipped::TooMany),
            });
        }
        let listing = self
            .counted_git(
                &repo,
                &[
                    "--no-replace-objects",
                    "ls-tree",
                    "-z",
                    "-l",
                    revision,
                    "--",
                    REPOSITORY_NOTES,
                ],
                MAX_REPOSITORY_NOTES_LISTING,
            )
            .await?
            .checked()?;
        let mut chosen = Vec::new();
        let mut is_cut = false;
        for entry in listing.split(|b| *b == 0).filter(|entry| !entry.is_empty()) {
            let Ok(entry) = std::str::from_utf8(entry) else {
                continue;
            };
            let Some((header, path)) = entry.split_once('\t') else {
                continue;
            };
            let fields: Vec<_> = header.split_whitespace().collect();
            let [mode, kind, oid, size] = fields.as_slice() else {
                continue;
            };
            let Some(name) = path
                .strip_prefix(REPOSITORY_NOTES)
                .and_then(|name| name.strip_suffix(".md"))
            else {
                continue;
            };
            let Ok(size) = size.parse::<usize>() else {
                continue;
            };
            if !matches!(*mode, "100644" | "100755")
                || *kind != "blob"
                || size > MAX_REPOSITORY_NOTE_BYTES
                || name.is_empty()
                || name.chars().any(crate::shows::is_hidden)
                || !oid.bytes().all(|b| b.is_ascii_hexdigit())
            {
                continue;
            }
            if chosen.len() == MAX_NOTES {
                is_cut = true;
                break;
            }
            chosen.push((path.to_owned(), name.to_owned(), size));
        }
        if chosen.is_empty() {
            return Ok(RepositoryNotes::default());
        }
        let committed = self
            .counted_git(
                &repo,
                &[
                    "--no-replace-objects",
                    "show",
                    "-s",
                    "--format=%ct",
                    revision,
                ],
                64,
            )
            .await?
            .checked()?;
        let committed_at_ms = String::from_utf8(committed)?
            .trim()
            .parse::<i64>()?
            .saturating_mul(1000);
        let specs: Vec<String> = chosen
            .iter()
            .map(|(path, _, _)| format!("{revision}:{path}"))
            .collect();
        let mut arguments = vec!["--no-replace-objects", "show", "--no-textconv"];
        arguments.extend(specs.iter().map(String::as_str));
        let total: usize = chosen.iter().map(|(_, _, size)| size).sum();
        let bodies = self
            .counted_git(&repo, &arguments, total)
            .await?
            .checked()?;
        ensure!(
            bodies.len() == total,
            "the repository notes did not read back at the sizes Git listed"
        );
        let mut notes = Vec::new();
        let mut offset = 0;
        for (path, name, size) in chosen {
            let bytes = &bodies[offset..offset + size];
            offset += size;
            let Ok(body) = std::str::from_utf8(bytes) else {
                continue;
            };
            if body.contains('\0') {
                continue;
            }
            notes.push(ContextEntry {
                project_id: project.id.clone(),
                id: path.clone(),
                sha256: note_digest(&name, body),
                title: name,
                body: body.to_owned(),
                updated_at_ms: committed_at_ms,
                author: NoteAuthor::Repository,
                task_id: None,
                goblin: None,
                pinned: false,
                origin: format!("{path} at {revision}"),
                chat_id: None,
                body_bytes: size,
            });
        }
        Ok(RepositoryNotes {
            notes,
            skipped: is_cut.then_some(NotesSkipped::TooMany),
        })
    }
    pub async fn search_context(
        &self,
        project_id: Option<&str>,
        query: &str,
    ) -> Result<Vec<ContextEntry>> {
        bounded_text(query, 512, false)?;
        if let Some(id) = project_id {
            self.get(id).await?;
        }
        let expression = query
            .split_whitespace()
            .take(16)
            .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
            .collect::<Vec<_>>()
            .join(" AND ");
        ensure!(!expression.is_empty(), "search needs a word");
        let project_id = project_id.map(str::to_owned);
        Ok(self.store.call(move |db,_| {
            let mut s=db.prepare("SELECT c.project_id,c.id,c.title,c.body,c.updated_at_ms,c.author,c.task_id,c.goblin,c.pinned,c.chat_id FROM context_search_v1 f JOIN context_entries_v1 c ON c.rowid=f.rowid WHERE context_search_v1 MATCH ?1 AND (?2 IS NULL OR c.project_id=?2) ORDER BY bm25(context_search_v1) LIMIT 40")?;
            Ok(s.query_map(params![expression,project_id],context_row)?.collect::<std::result::Result<Vec<_>,_>>()?)
        }).await?)
    }
    pub async fn files(&self, id: &str, prefix: &str) -> Result<FileList> {
        let project = self.get(id).await?;
        validate_relative(prefix, true)?;
        let output = git_read(
            &self.repo(&project.cwd).await?,
            &[
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ],
            MAX_OUTPUT,
        )
        .await?;
        let output = if output.status == 0 {
            output
        } else {
            run_read(
                Command::new("rg")
                    .args([
                        "--files",
                        "--hidden",
                        "-0",
                        "-g",
                        "!.git",
                        "-g",
                        "!node_modules",
                        "-g",
                        "!target",
                    ])
                    .current_dir(&project.cwd),
                MAX_OUTPUT,
                Duration::from_secs(15),
            )
            .await?
        };
        ensure!(
            output.status == 0,
            "file listing requires a Git repository or ripgrep"
        );
        let mut paths = output
            .stdout
            .split(|b| *b == 0)
            .filter(|b| !b.is_empty())
            .map(|b| std::str::from_utf8(b).context("project contains a non-UTF-8 path"))
            .collect::<Result<Vec<_>>>()?;
        paths.sort_unstable();
        paths.dedup();
        let matched = paths
            .into_iter()
            .filter(|p| p.starts_with(prefix))
            .collect::<Vec<_>>();
        Ok(FileList {
            truncated: matched.len() > 10_000,
            files: matched
                .into_iter()
                .take(10_000)
                .map(|path| ProjectFile {
                    path: path.to_owned(),
                    kind: "file".into(),
                })
                .collect(),
        })
    }
    async fn read_project_bytes(&self, id: &str, relative: &str, limit: usize) -> Result<Vec<u8>> {
        let project = self.get(id).await?;
        validate_relative(relative, false)?;
        let relative = relative.to_owned();
        tokio::task::spawn_blocking(move || {
            use std::io::Read;
            let mut file = open_project_file(&project.cwd, &relative)?;
            let metadata = file.metadata()?;
            ensure!(
                metadata.len() <= limit as u64,
                "file exceeds the preview size limit"
            );
            let mut content = Vec::new();
            (&mut file)
                .take(limit as u64 + 1)
                .read_to_end(&mut content)?;
            ensure!(
                content.len() <= limit,
                "file exceeds the preview size limit"
            );
            Ok(content)
        })
        .await?
    }
    pub async fn read_file(&self, id: &str, relative: &str) -> Result<FileContent> {
        let content = self.read_project_bytes(id, relative, MAX_TEXT).await?;
        ensure!(!content.contains(&0), "file is binary");
        let sha256 = hex::encode(Sha256::digest(&content));
        Ok(FileContent {
            path: relative.into(),
            content: String::from_utf8(content).context("file is not UTF-8 text")?,
            sha256,
        })
    }

    /// Owner-only raster preview. Never serve SVG, HTML or arbitrary media.
    /// The digest identifies the exact bytes, not merely the path.
    pub async fn read_image(&self, id: &str, relative: &str) -> Result<ProjectImage> {
        let content = self
            .read_project_bytes(id, relative, 8 * 1024 * 1024)
            .await?;
        let (media_type, width, height) = bounded_raster(&content, true)?;
        let sha256 = hex::encode(Sha256::digest(&content));
        Ok(ProjectImage {
            content,
            media_type,
            width,
            height,
            sha256,
        })
    }

    pub(crate) async fn read_picture(
        &self,
        id: &str,
        relative: &str,
        limit: usize,
    ) -> Result<ProjectImage> {
        let project = self.get(id).await?;
        validate_relative(relative, false)?;
        let relative = relative.to_owned();
        let content = tokio::task::spawn_blocking(move || {
            read_inside_without_links(&project.cwd, &relative, limit)
        })
        .await??;
        let (media_type, width, height) = raster(&content)?;
        Ok(ProjectImage {
            sha256: hex::encode(Sha256::digest(&content)),
            content,
            media_type,
            width,
            height,
        })
    }

    async fn git_folders(&self, cwd: &Path) -> Result<Option<Vec<PathBuf>>> {
        use std::os::unix::ffi::OsStrExt;
        let output = git_read(
            &self.repo(cwd).await?,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-dir",
                "--git-common-dir",
            ],
            64 * 1024,
        )
        .await?;
        if output.status != 0 {
            return Ok(None);
        }
        Ok(Some(
            output
                .stdout
                .split(|byte| *byte == b'\n')
                .filter(|line| !line.is_empty())
                .map(|line| PathBuf::from(std::ffi::OsStr::from_bytes(line)))
                .collect(),
        ))
    }

    pub(crate) async fn editable_file_digest(&self, id: &str, relative: &str) -> Result<String> {
        let project = self.get(id).await?;
        validate_editable(relative)?;
        let git_folders = self.git_folders(&project.cwd).await?;
        let relative = relative.to_owned();
        tokio::task::spawn_blocking(move || {
            let protected = repository_identities(&project.cwd, git_folders.as_deref())?;
            let (directory, name) = parent_without_links(&project.cwd, &relative, &protected)?;
            refuse_repository(&open_entry(&directory, name, false)?, &protected)?;
            editable_digest(&directory, name, &relative)
        })
        .await?
    }

    pub(crate) async fn replace_file(
        &self,
        id: &str,
        relative: &str,
        staged: &str,
        expected_sha256: &str,
        content: &str,
    ) -> Result<()> {
        let project = self.get(id).await?;
        validate_editable(relative)?;
        let git_folders = self.git_folders(&project.cwd).await?;
        let (relative, staged, expected_sha256, content) = (
            relative.to_owned(),
            staged.to_owned(),
            expected_sha256.to_owned(),
            content.to_owned(),
        );
        tokio::task::spawn_blocking(move || {
            let protected = repository_identities(&project.cwd, git_folders.as_deref())?;
            replace_inside_without_links(
                &project.cwd,
                &relative,
                &protected,
                &staged,
                &expected_sha256,
                content.as_bytes(),
            )
        })
        .await?
    }

    pub(crate) async fn remove_staged(&self, id: &str, relative: &str, staged: &str) -> Result<()> {
        ensure!(
            staged.strip_prefix(STAGED_PREFIX).is_some_and(|name| {
                name.len() == 32 && name.bytes().all(|byte| byte.is_ascii_hexdigit())
            }),
            "{staged} is not the name of a staged save"
        );
        let project = self.get(id).await?;
        validate_editable(relative)?;
        let (relative, staged) = (relative.to_owned(), staged.to_owned());
        tokio::task::spawn_blocking(move || {
            let (directory, _) = parent_without_links(&project.cwd, &relative, &[])?;
            match directory.symlink_metadata(&staged) {
                Ok(seen) if seen.is_file() => Ok(directory.remove_file(&staged)?),
                Ok(_) => bail!("{staged} is not a file a save left"),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.into()),
            }
        })
        .await?
    }

    async fn head(&self, cwd: &Path) -> Result<Option<String>> {
        let repo = self.repo(cwd).await?;
        Ok(
            tokio::task::spawn_blocking(move || workspace::inspect(&repo))
                .await??
                .head,
        )
    }

    pub async fn history(&self, id: &str) -> Result<History> {
        let project = self.get(id).await?;
        if self.head(&project.cwd).await?.is_none() {
            return Ok(History {
                commits: Vec::new(),
                truncated: false,
            });
        }
        let (mut commits, is_cut) = read_commits(
            &self.repo(&project.cwd).await?,
            &[&format!("--max-count={}", MAX_HISTORY + 1), "HEAD"],
        )
        .await?;
        let truncated = is_cut || commits.len() > MAX_HISTORY;
        commits.truncate(MAX_HISTORY);
        Ok(History { commits, truncated })
    }

    async fn history_commit(&self, id: &str, commit: &str) -> Result<(Repo, String)> {
        ensure!(
            is_commit_id(commit),
            "a commit is named by 7 to 64 lowercase hexadecimal digits"
        );
        let project = self.get(id).await?;
        let repo = self.repo(&project.cwd).await?;
        let resolved = git_read(
            &repo,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &format!("{commit}^{{commit}}"),
            ],
            4096,
        )
        .await?;
        ensure!(
            resolved.status == 0,
            "this project has no commit with that id"
        );
        let full = String::from_utf8(resolved.stdout)?.trim().to_owned();
        let is_ancestor = git_read(&repo, &["merge-base", "--is-ancestor", &full, "HEAD"], 4096)
            .await?
            .status
            == 0;
        ensure!(is_ancestor, "that commit is not in the project's history");
        Ok((repo, full))
    }

    pub async fn commit_file(&self, id: &str, commit: &str, path: &str) -> Result<String> {
        validate_relative(path, false)?;
        let (repo, full) = self.history_commit(id, commit).await?;
        let content = git_read(
            &repo,
            &["cat-file", "blob", &format!("{full}:{path}")],
            MAX_TEXT,
        )
        .await?
        .checked()?;
        ensure!(!content.contains(&0), "file is binary");
        String::from_utf8(content).context("file is not UTF-8 text")
    }

    pub async fn commit_diff(&self, id: &str, commit: &str) -> Result<CommitDiff> {
        let (repo, full) = self.history_commit(id, commit).await?;
        let commit = read_commits(&repo, &["-1", &full])
            .await?
            .0
            .into_iter()
            .find(|described| described.id == full)
            .context("git did not describe that commit")?;
        let mut command = Command::from(repo.git_command());
        command
            .args([
                "show",
                "--no-show-signature",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--format=",
                "--patch",
                "--end-of-options",
                full.as_str(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = command.spawn().context("start git")?;
        let mut stdout = child.stdout.take().context("git stdout")?;
        let mut diff = Vec::new();
        tokio::time::timeout(
            Duration::from_secs(30),
            (&mut stdout)
                .take(MAX_OUTPUT as u64 + 1)
                .read_to_end(&mut diff),
        )
        .await
        .context("git timed out")??;
        let truncated = diff.len() > MAX_OUTPUT;
        if truncated {
            let kept = diff[..MAX_OUTPUT]
                .iter()
                .rposition(|byte| *byte == b'\n')
                .map_or(0, |end| end + 1);
            diff.truncate(kept);
            child.start_kill()?;
        }
        drop(stdout);
        let status = child.wait().await?;
        ensure!(
            truncated || status.success(),
            "git could not show that commit"
        );
        Ok(CommitDiff {
            commit,
            diff: String::from_utf8_lossy(&diff).into_owned(),
            truncated,
        })
    }

    pub async fn notes(&self, id: &str) -> Result<Vec<ProjectNote>> {
        let project = self.get(id).await?;
        let head = self.head(&project.cwd).await?;
        let project_id = id.to_owned();
        Ok(self
            .store
            .call(move |db, _| {
                let mut statement = db.prepare(
                    "SELECT id,path,line,text,head,created_at_ms,end_line FROM project_notes_v1 WHERE project_id=?1 AND head IS ?2 ORDER BY seq LIMIT ?3",
                )?;
                Ok(statement
                    .query_map(
                        params![project_id, head, MAX_NOTES_AT_HEAD as i64],
                        note_row,
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()?)
            })
            .await?)
    }

    pub async fn add_note(&self, id: &str, request: AddNote) -> Result<ProjectNote> {
        validate_id(&request.operation_id)?;
        validate_relative(&request.path, false)?;
        ensure!(
            !request.path.chars().any(char::is_control),
            "a note's path is a relative path inside the project without control characters"
        );
        bounded_text(&request.text, MAX_NOTE_BYTES, false)?;
        ensure!(request.line >= 1, "a note's line counts from 1");
        let end = request.end_line.unwrap_or(request.line);
        ensure!(end >= request.line, "a note must end at or after its start");
        ensure!(
            end - request.line < MAX_NOTE_LINES,
            "a note can cover at most {MAX_NOTE_LINES} lines"
        );
        ensure!(
            request.head.as_deref().is_none_or(is_commit_id),
            "a note's head is a commit id"
        );
        let project = self.get(id).await?;
        let cwd = project.cwd.clone();
        let path = request.path.clone();
        let is_in_file = tokio::task::spawn_blocking(move || -> Result<bool> {
            use std::io::{BufRead, BufReader, Read};
            let file = open_project_file(&cwd, &path)?;
            let mut reader = BufReader::new(file.take(MAX_NOTE_SCAN_BYTES));
            for _ in 1..end {
                if reader.skip_until(b'\n')? == 0 {
                    break;
                }
            }
            if !reader.fill_buf()?.is_empty() {
                return Ok(true);
            }
            let limited = reader.into_inner();
            ensure!(
                limited.limit() > 0 || limited.get_ref().metadata()?.len() <= MAX_NOTE_SCAN_BYTES,
                "a note must stay within the first 64 MiB of the file"
            );
            Ok(false)
        })
        .await?;
        let head = self.head(&project.cwd).await?;
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(&request)?));
        let project_id = id.to_owned();
        Ok(self
            .store
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let recorded = tx
                    .query_row(
                        "SELECT id,path,line,text,head,created_at_ms,end_line,digest FROM project_notes_v1 WHERE project_id=?1 AND id=?2",
                        params![project_id, request.operation_id],
                        |row| Ok((row.get::<_, String>(7)?, note_row(row)?)),
                    )
                    .optional()?;
                if let Some((recorded_digest, note)) = recorded {
                    if recorded_digest != digest {
                        return Err(StateError::InvalidInput(
                            "note id already describes another note".into(),
                        ));
                    }
                    return Ok(note);
                }
                if request.head != head {
                    return Err(StateError::Conflict(
                        "the project moved to another commit since the change was shown; read it again"
                            .into(),
                    ));
                }
                if !is_in_file.map_err(|error| StateError::InvalidInput(error.to_string()))? {
                    return Err(StateError::InvalidInput(
                        "a note must stay inside the file".into(),
                    ));
                }
                let held: i64 = tx.query_row(
                    "SELECT count(*) FROM project_notes_v1 WHERE project_id=?1 AND head IS ?2",
                    params![project_id, head],
                    |row| row.get(0),
                )?;
                if held >= MAX_NOTES_AT_HEAD as i64 {
                    return Err(StateError::InvalidInput(
                        "this commit already holds 500 notes".into(),
                    ));
                }
                let note = ProjectNote {
                    id: request.operation_id,
                    path: request.path,
                    line: request.line,
                    end_line: request.end_line,
                    text: request.text,
                    head,
                    created_at_ms: clock.now_ms(),
                };
                tx.execute(
                    "INSERT INTO project_notes_v1(project_id,id,digest,path,line,head,text,created_at_ms,end_line) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                    params![
                        project_id,
                        note.id,
                        digest,
                        note.path,
                        note.line,
                        note.head,
                        note.text,
                        note.created_at_ms,
                        note.end_line
                    ],
                )?;
                tx.commit()?;
                Ok(note)
            })
            .await?)
    }

    pub(crate) async fn file_change(&self, id: &str, relative: &str) -> Result<FileChange> {
        let project = self.get(id).await?;
        validate_relative(relative, false)?;
        let repo = self.repo(&project.cwd).await?;
        let diff = git_read(
            &repo,
            &[
                "--literal-pathspecs",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "HEAD",
                "--",
                relative,
            ],
            MAX_OUTPUT,
        )
        .await?
        .checked()?;
        if !diff.is_empty() {
            return Ok(FileChange::Diff(
                String::from_utf8(diff).context("the change is not UTF-8 text")?,
            ));
        }
        let untracked = git_read(
            &repo,
            &[
                "--literal-pathspecs",
                "ls-files",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
                relative,
            ],
            8192,
        )
        .await?
        .checked()?;
        if untracked.is_empty() {
            return Ok(FileChange::Diff(String::new()));
        }
        let relative = relative.to_owned();
        let content = tokio::task::spawn_blocking(move || {
            read_inside_without_links(&project.cwd, &relative, MAX_TEXT)
        })
        .await??;
        Ok(FileChange::Added(
            String::from_utf8(content).context("the new file is not UTF-8 text")?,
        ))
    }
    pub async fn changes(&self, id: &str) -> Result<Changes> {
        let project = self.get(id).await?;
        let repo = self.repo(&project.cwd).await?;
        let inspected = repo.clone();
        let info = tokio::task::spawn_blocking(move || workspace::inspect(&inspected)).await??;
        let summary = git_read(
            &repo,
            &[
                "status",
                "--short",
                "--untracked-files=normal",
                "--ignore-submodules=all",
            ],
            MAX_OUTPUT,
        )
        .await?
        .checked()?;
        let diff = git_read(
            &repo,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--ignore-submodules=all",
                "HEAD",
                "--",
            ],
            MAX_OUTPUT,
        )
        .await?;
        let diff = if diff.status != 0 && info.head.is_none() {
            git_read(
                &repo,
                &[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--ignore-submodules=all",
                    "--",
                ],
                MAX_OUTPUT,
            )
            .await?
            .checked()?
        } else {
            diff.checked()?
        };
        Ok(Changes {
            head: info.head,
            branch: info.branch,
            summary: String::from_utf8_lossy(&summary).into_owned(),
            diff: String::from_utf8_lossy(&diff).into_owned(),
            truncated: false,
        })
    }
    pub async fn worktrees(&self, id: &str) -> Result<Vec<ManagedWorktree>> {
        self.get(id).await?;
        let id = id.to_owned();
        Ok(self
            .store
            .call(move |db, _| {
                let mut s = db.prepare(
                    "SELECT data FROM managed_worktrees_v1 WHERE project_id=?1 ORDER BY id",
                )?;
                s.query_map([id], |r| r.get::<_, String>(0))?
                    .map(|r| Ok(serde_json::from_str(&r?)?))
                    .collect()
            })
            .await?)
    }
    pub async fn create_worktree(
        &self,
        project_id: &str,
        id: &str,
        base: &str,
    ) -> Result<ManagedWorktree> {
        validate_id(id)?;
        bounded_text(base, 256, false)?;
        ensure!(!base.starts_with('-'), "invalid base revision");
        let project = self.get(project_id).await?;
        let source = Repo::checkout(&project.cwd);
        let _guard = self.mutations.lock().await;
        let resolved = git_read(
            &source,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{base}^{{commit}}"),
            ],
            4096,
        )
        .await?
        .checked()?;
        let base_head = String::from_utf8(resolved)?.trim().to_owned();
        if let Some(previous) = self
            .worktrees(project_id)
            .await?
            .into_iter()
            .find(|w| w.id == id)
        {
            ensure!(
                previous.base_head == base_head,
                "worktree id belongs to a different base"
            );
            if previous.state == "ready" {
                return Ok(previous);
            }
            bail!("worktree creation needs inspection before it can be retried");
        }
        let parent = self.state_dir.join("worktrees").join(project_id);
        private_dir(&parent)?;
        let mut record = ManagedWorktree {
            id: id.into(),
            project_id: project_id.into(),
            path: parent.join(id),
            base_head,
            state: "creating".into(),
            created_at_ms: now_ms(),
            git_dir: None,
        };
        ensure!(!record.path.exists(), "worktree path already exists");
        self.save_worktree(&record).await?;
        let output = git_read(
            &source,
            &[
                "worktree",
                "add",
                "--detach",
                record.path.to_str().context("non-UTF-8 worktree path")?,
                &record.base_head,
            ],
            64 * 1024,
        )
        .await?;
        if output.status != 0 {
            record.state = "needs_inspection".into();
            self.save_worktree(&record).await?;
            bail!("git worktree creation failed; inspect the retained worktree record");
        }
        record.git_dir = Some(administrative_directory(&project.cwd, &record.path).await?);
        record.state = "ready".into();
        self.save_worktree(&record).await?;
        Ok(record)
    }

    pub(crate) async fn ignored_folders(
        &self,
        project_id: &str,
        id: &str,
        names: &[&str],
    ) -> Result<Vec<String>> {
        let record = self
            .worktrees(project_id)
            .await?
            .into_iter()
            .find(|w| w.id == id)
            .context("managed worktree not found")?;
        let repo = self.worktree_repo(&record).await?;
        let output = git_read(
            &repo,
            &[
                "ls-files",
                "--others",
                "--ignored",
                "--exclude-standard",
                "--directory",
                "-z",
            ],
            MAX_OUTPUT,
        )
        .await?
        .checked()?;
        Ok(output
            .split(|byte| *byte == 0)
            .filter_map(|name| std::str::from_utf8(name).ok()?.strip_suffix('/'))
            .filter(|name| names.contains(name))
            .map(str::to_owned)
            .collect())
    }

    pub(crate) async fn worktree_repo(&self, record: &ManagedWorktree) -> Result<Repo> {
        let source = self.get(&record.project_id).await?;
        let git_dir = match &record.git_dir {
            Some(git_dir) => git_dir.clone(),
            None => administrative_directory(&source.cwd, &record.path).await?,
        };
        Ok(Repo::managed_worktree(&record.path, &git_dir, &source.cwd))
    }

    pub async fn managed_worktrees(&self) -> Result<Vec<ManagedWorktree>> {
        Ok(self
            .store
            .call(|db, _| {
                let mut statement =
                    db.prepare("SELECT data FROM managed_worktrees_v1 ORDER BY project_id,id")?;
                statement
                    .query_map([], |r| r.get::<_, String>(0))?
                    .map(|r| Ok(serde_json::from_str(&r?)?))
                    .collect::<std::result::Result<Vec<_>, StateError>>()
            })
            .await?)
    }

    pub async fn repo(&self, cwd: &Path) -> Result<Repo> {
        let records = self.managed_worktrees().await?;
        let canonical = cwd.canonicalize().ok();
        match records.into_iter().find(|record| {
            record.state != "removed"
                && (record.path == cwd
                    || canonical.is_some() && record.path.canonicalize().ok() == canonical)
        }) {
            Some(record) => self.worktree_repo(&record).await,
            None => Ok(Repo::checkout(cwd)),
        }
    }
    pub async fn remove_worktree(
        &self,
        project_id: &str,
        id: &str,
        discard_ignored_files_of: Option<&str>,
    ) -> Result<ManagedWorktree> {
        let project = self.get(project_id).await?;
        let _guard = self.mutations.lock().await;
        let mut record = self
            .worktrees(project_id)
            .await?
            .into_iter()
            .find(|w| w.id == id)
            .context("managed worktree not found")?;
        ensure!(
            record
                .path
                .starts_with(self.state_dir.join("worktrees").join(project_id)),
            "worktree path is outside managed storage"
        );
        if record.state == "removed" {
            return Ok(record);
        }
        let repo = self.worktree_repo(&record).await?;
        let source = Repo::checkout(&project.cwd);
        match self
            .unlanded_or_ignored(&repo, &source, &record, discard_ignored_files_of, &[])
            .await?
        {
            Some(WorktreeHold::IgnoredFiles(kept)) => return Err(kept.into()),
            Some(_) => {
                record.state = "cleanup_pending".into();
                self.save_worktree(&record).await?;
                return Ok(record);
            }
            None => {}
        }
        record.state = "cleanup_pending".into();
        let intent = record.clone();
        let data = serde_json::to_string(&intent)?;
        let decided = self
            .store
            .call(move |db, _| {
                let tx = db.transaction()?;
                let decided = crate::away::read_switch(&tx)?.owners_step("Removing a worktree");
                if decided.is_ok() {
                    tx.execute(
                        "UPDATE managed_worktrees_v1 SET data=?3 WHERE project_id=?1 AND id=?2",
                        params![intent.project_id, intent.id, data],
                    )?;
                    tx.commit()?;
                }
                Ok(decided)
            })
            .await?;
        decided.map_err(crate::away::AwayError::from)?;
        let output = git_read(
            &source,
            &[
                "worktree",
                "remove",
                record.path.to_str().context("non-UTF-8 worktree path")?,
            ],
            64 * 1024,
        )
        .await?;
        record.state = if output.status == 0 {
            "removed"
        } else {
            "cleanup_pending"
        }
        .into();
        self.save_worktree(&record).await?;
        if record.state == "removed" {
            let path = record.path.to_string_lossy().into_owned();
            self.store.call(move |db, _| {
                let tx = db.transaction()?;
                tx.execute("DELETE FROM repository_chunks_v1 WHERE project_id IN (SELECT id FROM projects_v1 WHERE cwd=?1)", [&path])?;
                tx.execute("DELETE FROM repository_snapshots_v1 WHERE project_id IN (SELECT id FROM projects_v1 WHERE cwd=?1)", [&path])?;
                tx.execute("DELETE FROM repository_index_choice_v1 WHERE project_id IN (SELECT id FROM projects_v1 WHERE cwd=?1)", [&path])?;
                tx.execute("INSERT OR IGNORE INTO project_archives_v1 SELECT id,'managed worktree removed' FROM projects_v1 WHERE cwd=?1", [&path])?;
                tx.commit()?;
                Ok(())
            }).await?;
        }
        Ok(record)
    }
    pub async fn worktree_hold(
        &self,
        project_id: &str,
        id: &str,
        build_folders: &[&str],
    ) -> Result<Option<WorktreeHold>> {
        let project = self.get(project_id).await?;
        let record = self
            .worktrees(project_id)
            .await?
            .into_iter()
            .find(|w| w.id == id)
            .context("managed worktree not found")?;
        let repo = self.worktree_repo(&record).await?;
        let source = Repo::checkout(&project.cwd);
        if let Some(hold) = self
            .unlanded_or_ignored(&repo, &source, &record, None, build_folders)
            .await?
        {
            return Ok(Some(hold));
        }
        let changes = git_read(
            &repo,
            &["status", "--porcelain", "--ignore-submodules=none"],
            MAX_OUTPUT,
        )
        .await?
        .checked()?;
        Ok((!changes.is_empty()).then_some(WorktreeHold::Uncommitted))
    }

    async fn unlanded_or_ignored(
        &self,
        repo: &Repo,
        source: &Repo,
        record: &ManagedWorktree,
        discard_ignored_files_of: Option<&str>,
        build_folders: &[&str],
    ) -> Result<Option<WorktreeHold>> {
        use std::os::unix::ffi::OsStrExt;
        let tip = git_read(repo, &["rev-parse", "--verify", "HEAD^{commit}"], 4096)
            .await?
            .checked()?;
        let tip = std::str::from_utf8(&tip)?.trim();
        let ancestry =
            git_read(source, &["merge-base", "--is-ancestor", tip, "HEAD"], 4096).await?;
        if ancestry.status == 1 {
            if !self.has_completed_merge(&record.path, tip).await?
                && !squash_landed(source, tip, "HEAD").await.unwrap_or(false)
            {
                return Ok(Some(WorktreeHold::Unlanded));
            }
        } else {
            ancestry.checked()?;
        }
        let tracked = git_read(repo, &["ls-files", "-v", "-z"], MAX_TRACKED_LIST)
            .await?
            .checked()?;
        let has_an_overlooked_file = tracked.split(|byte| *byte == 0).any(|entry| {
            matches!(entry, [tag, b' ', path @ ..]
                if (tag.is_ascii_lowercase() || *tag == b'S')
                    && std::fs::symlink_metadata(record.path.join(std::ffi::OsStr::from_bytes(path))).is_ok())
        });
        if has_an_overlooked_file {
            return Ok(Some(WorktreeHold::Uncommitted));
        }
        if discard_ignored_files_of == Some(record.id.as_str()) {
            return Ok(None);
        }
        let ignored = git_read(
            repo,
            &[
                "ls-files",
                "--others",
                "--ignored",
                "--exclude-standard",
                "--directory",
                "-z",
            ],
            MAX_OUTPUT,
        )
        .await?
        .checked()?;
        let files: Vec<String> = ignored
            .split(|byte| *byte == 0)
            .filter(|name| !name.is_empty())
            .filter(|name| {
                !build_folders
                    .iter()
                    .any(|folder| name.strip_suffix(b"/") == Some(folder.as_bytes()))
            })
            .map(|name| crate::shows::visible(&String::from_utf8_lossy(name)))
            .collect();
        if files.is_empty() {
            return Ok(None);
        }
        Ok(Some(WorktreeHold::IgnoredFiles(IgnoredFilesKept {
            worktree_id: record.id.clone(),
            shown: files
                .iter()
                .take(MAX_IGNORED_SHOWN)
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
            count: files.len(),
        })))
    }

    async fn has_completed_merge(&self, worktree: &Path, head: &str) -> Result<bool> {
        let (path, head) = (worktree.to_string_lossy().into_owned(), head.to_owned());
        Ok(self
            .store
            .call(move |db, _| {
                let has_receipts: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='delivery_operations_v1')",
                    [],
                    |r| r.get(0),
                )?;
                if !has_receipts {
                    return Ok(false);
                }
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM delivery_operations_v1 d JOIN projects_v1 p ON p.id=d.project_id WHERE d.kind='merge' AND p.cwd=?1 AND json_extract(d.data,'$.state')='merged' AND json_extract(d.data,'$.head')=?2)",
                    params![path, head],
                    |r| r.get(0),
                )?)
            })
            .await?)
    }
    async fn save_worktree(&self, record: &ManagedWorktree) -> Result<()> {
        let record = record.clone();
        let data = serde_json::to_string(&record)?;
        self.store.call(move|db,_|{db.execute("INSERT INTO managed_worktrees_v1 VALUES(?1,?2,?3) ON CONFLICT(project_id,id) DO UPDATE SET data=excluded.data",params![record.project_id,record.id,data])?;Ok(())}).await?;
        Ok(())
    }
}

async fn squash_landed(source: &Repo, tip: &str, target: &str) -> Result<bool> {
    let commit = |name: &str| format!("{name}^{{commit}}");
    let target = git_read(source, &["rev-parse", "--verify", &commit(target)], 4096)
        .await?
        .checked()?;
    let target = String::from_utf8(target)?.trim().to_owned();
    let bases = git_read(source, &["merge-base", "--all", tip, &target], 4096).await?;
    let bases = String::from_utf8(bases.checked()?)?;
    let [base] = bases.split_whitespace().collect::<Vec<_>>()[..] else {
        return Ok(false);
    };
    let tree = |name: &str| format!("{name}^{{tree}}");
    let trees = git_read(
        source,
        &["rev-parse", &tree(base), &tree(tip), &tree(&target)],
        4096,
    )
    .await?
    .checked()?;
    let trees = String::from_utf8(trees)?;
    let [base_tree, tip_tree, target_tree] = trees.split_whitespace().collect::<Vec<_>>()[..]
    else {
        return Ok(false);
    };
    if base_tree == tip_tree {
        return Ok(false);
    }
    let format = git_read(source, &["rev-parse", "--show-object-format"], 4096)
        .await?
        .checked()?;
    let no_attributes = match String::from_utf8(format)?.trim() {
        "sha1" => "4b825dc642cb6eb9a060e54bf8d69288fbee4904",
        "sha256" => "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321",
        _ => return Ok(false),
    };
    let mut merge = Command::from(source.git_command());
    merge
        .env("GIT_ATTR_NOSYSTEM", "1")
        .args([
            "-c",
            "core.attributesFile=/dev/null",
            "-c",
            "merge.renormalize=false",
            "-c",
            "rerere.enabled=false",
            "-c",
            "submodule.recurse=false",
        ])
        .arg(format!("--attr-source={no_attributes}"))
        .args(["merge-tree", "--write-tree", "--no-messages", &target, tip]);
    let merged = run_read(&mut merge, 64 * 1024, Duration::from_secs(30)).await?;
    Ok(merged.status == 0
        && String::from_utf8_lossy(&merged.stdout).lines().next() == Some(target_tree))
}

fn over_cap(
    tx: &rusqlite::Transaction<'_>,
    project_id: &str,
    author: NoteAuthor,
) -> crate::state::Result<Option<String>> {
    let (class, limit) = match author {
        NoteAuthor::Agent => ("agent", MAX_NOTES),
        NoteAuthor::Ceo => ("ceo", MAX_CEO_NOTES),
        _ => ("owner", MAX_NOTES),
    };
    let held: i64 = tx.query_row(
        "SELECT count(*) FROM context_entries_v1 WHERE project_id=?1 AND author=?2",
        params![project_id, class],
        |r| r.get(0),
    )?;
    if usize::try_from(held).unwrap_or(usize::MAX) < limit {
        return Ok(None);
    }
    match author {
        NoteAuthor::Agent => {}
        NoteAuthor::Ceo => {
            return Ok(Some(format!(
                "the CEO already keeps {MAX_CEO_NOTES} notes in this project, the most it holds for the CEO; update one of them or remove one with goblins_context_remove"
            )));
        }
        _ => {
            return Ok(Some(format!(
                "you already keep {MAX_NOTES} notes in this project, the most it holds for you; remove one before writing another"
            )));
        }
    }
    let ended: Option<String> = tx
        .query_row(
            "SELECT c.id FROM context_entries_v1 c LEFT JOIN autonomous_tasks_v1 t ON t.id=c.task_id WHERE c.project_id=?1 AND c.author='agent' AND c.pinned=0 AND c.task_id IS NOT NULL AND (t.id IS NULL OR json_extract(t.stored,'$.record.state') IN ('ready','cancelled')) ORDER BY c.updated_at_ms,c.id LIMIT 1",
            [project_id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(ended) = ended {
        tx.execute(
            "DELETE FROM context_entries_v1 WHERE project_id=?1 AND id=?2",
            params![project_id, ended],
        )?;
        return Ok(None);
    }
    let mut oldest = tx.prepare("SELECT id FROM context_entries_v1 WHERE project_id=?1 AND author='agent' AND pinned=0 ORDER BY updated_at_ms,id LIMIT ?2")?;
    let named = oldest
        .query_map(params![project_id, NAMED_FOR_MERGING as i64], |r| {
            Ok(crate::context::label(&r.get::<_, String>(0)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(if named.is_empty() {
        format!(
            "this project already keeps {MAX_NOTES} notes that goblins wrote, the most it holds for them, and the owner pinned every one; the owner can unpin or remove one"
        )
    } else {
        format!(
            "this project already keeps {MAX_NOTES} notes that goblins wrote, the most it holds for them, and each belongs to a task still open or to a session; the CEO or the owner can remove one of the oldest unpinned ones, {}, before a new note fits",
            named.join(", ")
        )
    }))
}

fn context_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ContextEntry> {
    context_entry(row, row.get(3)?)
}

fn context_entry(row: &rusqlite::Row<'_>, body: String) -> rusqlite::Result<ContextEntry> {
    let title: String = row.get(2)?;
    Ok(ContextEntry {
        project_id: row.get(0)?,
        id: row.get(1)?,
        sha256: note_digest(&title, &body),
        body_bytes: body.len(),
        title,
        body,
        updated_at_ms: row.get(4)?,
        author: NoteAuthor::from_column(&row.get::<_, String>(5)?)?,
        task_id: row.get(6)?,
        goblin: row.get(7)?,
        pinned: row.get(8)?,
        chat_id: row.get(9)?,
        origin: "local".into(),
    })
}
pub(crate) fn validate_id(value: &str) -> Result<()> {
    ensure!(
        !value.is_empty()
            && value.len() <= 128
            && value != "."
            && value != ".."
            && value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c)),
        "invalid identifier"
    );
    Ok(())
}
pub(crate) fn bounded_text(value: &str, max: usize, allow_empty: bool) -> Result<()> {
    ensure!(
        value.len() <= max && !value.contains('\0') && (allow_empty || !value.trim().is_empty()),
        "text is empty, contains NUL, or exceeds its limit"
    );
    Ok(())
}

fn open_project_file(cwd: &Path, relative: &str) -> Result<cap_std::fs::File> {
    let mut root_options = std::fs::OpenOptions::new();
    root_options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        root_options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    let root = root_options
        .open(cwd)
        .context("open registered project root")?;
    ensure!(
        root.metadata()?.is_dir(),
        "project root must be a directory"
    );
    let directory = cap_std::fs::Dir::from_std_file(root);
    let mut options = cap_std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        // Opening a FIFO must not block before we can reject its type.
        options.custom_flags(libc::O_NONBLOCK);
    }
    // Directory capabilities keep symlink resolution beneath this root,
    // including when another process changes a path during the open.
    let file = directory
        .open_with(relative, &options)
        .context("file must stay inside the selected project")?;
    ensure!(
        file.metadata()?.is_file(),
        "only regular project files can be read"
    );
    Ok(file)
}

pub(crate) fn validate_relative(value: &str, allow_empty: bool) -> Result<()> {
    bounded_text(value, 4096, allow_empty)?;
    ensure!(
        !Path::new(value).is_absolute()
            && Path::new(value)
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "path must be relative and cannot traverse parents"
    );
    Ok(())
}

async fn administrative_directory(source: &Path, worktree: &Path) -> Result<PathBuf> {
    let common = git_read(
        &Repo::checkout(source),
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        4096,
    )
    .await?
    .checked()?;
    let common = PathBuf::from(String::from_utf8(common)?.trim());
    let expected = worktree.canonicalize()?;
    for entry in std::fs::read_dir(common.join("worktrees"))? {
        let directory = entry?.path();
        let Ok(pointer) = std::fs::read_to_string(directory.join("gitdir")) else {
            continue;
        };
        if Path::new(pointer.trim())
            .parent()
            .and_then(|folder| folder.canonicalize().ok())
            .as_ref()
            == Some(&expected)
        {
            return Ok(directory);
        }
    }
    bail!(
        "the managed worktree {} has no Git metadata in its source repository",
        worktree.display()
    )
}

pub(crate) async fn is_default_branch(repo: &Repo, branch: &str) -> Result<bool> {
    Ok(default_branches(repo)
        .await?
        .iter()
        .any(|name| name == branch))
}

async fn default_branches(repo: &Repo) -> Result<Vec<String>> {
    let conventional = || vec!["main".to_owned(), "master".to_owned()];
    let remotes = git_read(repo, &["remote"], 64 * 1024).await?.checked()?;
    if !String::from_utf8_lossy(&remotes)
        .lines()
        .any(|name| name == "origin")
    {
        return Ok(conventional());
    }
    let mut listing = Command::from(repo.git_command());
    listing.args(["ls-remote", "--symref", "origin", "HEAD"]);
    let answered = run_read(&mut listing, 64 * 1024, REMOTE_TIMEOUT)
        .await
        .ok()
        .filter(|listed| listed.status == 0);
    if let Some(branch) = answered.as_ref().and_then(|listed| {
        String::from_utf8_lossy(&listed.stdout)
            .lines()
            .find_map(|line| {
                line.strip_prefix("ref: refs/heads/")?
                    .strip_suffix("\tHEAD")
                    .map(str::to_owned)
            })
    }) {
        return Ok(vec![branch]);
    }
    let cached = git_read(
        repo,
        &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"],
        4096,
    )
    .await?;
    let cached = (cached.status == 0)
        .then(|| {
            String::from_utf8_lossy(&cached.stdout)
                .trim()
                .strip_prefix("refs/remotes/origin/")
                .map(str::to_owned)
        })
        .flatten();
    if answered.is_none() {
        let mut guarded = conventional();
        guarded.extend(cached.filter(|branch| !guarded.contains(branch)));
        return Ok(guarded);
    }
    if let Some(branch) = cached {
        return Ok(vec![branch]);
    }
    Ok(conventional())
}

const REMOTE_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) struct CommandOutput {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}
impl CommandOutput {
    pub fn checked(self) -> Result<Vec<u8>> {
        ensure!(
            self.status == 0,
            "command failed: {}",
            String::from_utf8_lossy(&self.stderr)
        );
        Ok(self.stdout)
    }
}
pub(crate) async fn git_read(repo: &Repo, args: &[&str], limit: usize) -> Result<CommandOutput> {
    let mut command = Command::from(repo.git_command());
    command.args(args);
    run_read(&mut command, limit, Duration::from_secs(30)).await
}
pub(crate) async fn run_read(
    command: &mut Command,
    limit: usize,
    timeout: Duration,
) -> Result<CommandOutput> {
    run_with_input(command, None, limit, timeout).await
}
pub(crate) async fn run_with_input(
    command: &mut Command,
    input: Option<Vec<u8>>,
    limit: usize,
    timeout: Duration,
) -> Result<CommandOutput> {
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().context("start local tool")?;
    let stdout = child.stdout.take().context("tool stdout")?;
    let stderr = child.stderr.take().context("tool stderr")?;
    let stdin = child.stdin.take();
    let collect = async move {
        let feed = async move {
            if let (Some(mut stdin), Some(input)) = (stdin, input) {
                stdin.write_all(&input).await.context("tool stdin")?;
                stdin.shutdown().await.context("tool stdin")?;
            }
            Ok::<_, anyhow::Error>(())
        };
        async fn read(reader: impl tokio::io::AsyncRead + Unpin, limit: usize) -> Result<Vec<u8>> {
            let mut output = Vec::new();
            reader
                .take(limit as u64 + 1)
                .read_to_end(&mut output)
                .await?;
            ensure!(
                output.len() <= limit,
                "tool output exceeded its bounded limit"
            );
            Ok(output)
        }
        let ((), stdout, stderr, status) =
            tokio::try_join!(feed, read(stdout, limit), read(stderr, 64 * 1024), async {
                Ok::<_, anyhow::Error>(child.wait().await?)
            })?;
        Ok::<_, anyhow::Error>(CommandOutput {
            stdout,
            stderr,
            status: status.code().unwrap_or(-1),
        })
    };
    tokio::time::timeout(timeout, collect)
        .await
        .context("local tool timed out")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_project_previews_accept_gif_and_webp_dimensions() {
        for (bytes, expected) in [
            (
                b"GIF87a\x20\x01\x80\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;".as_slice(),
                ("image/gif", 288, 128),
            ),
            (
                b"GIF89a\x01\0\x02\0\0\0\0!\xfe\x02,;\x01!\0,\0\0\0\0\x01\0\x01\0\x80\
                  \0\0\0\xff\xff\xff\x02\x02D\x01\0,\0\0\x01\0\x01\0\x01\0\0\x02\x02D\x01\0;",
                ("image/gif", 1, 2),
            ),
            (
                b"RIFF\x16\0\0\0WEBPVP8 \x0a\0\0\0\0\0\0\x9d\x01\x2a\x20\x41\x80\x80",
                ("image/webp", 288, 128),
            ),
            (
                b"RIFF\x12\0\0\0WEBPVP8L\x05\0\0\0/\x1f\xc1\x1f\x10\0",
                ("image/webp", 288, 128),
            ),
            (
                b"RIFF\x16\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0\x1f\x01\0\x7f\0\0",
                ("image/webp", 288, 128),
            ),
        ] {
            assert_eq!(bounded_raster(bytes, true).unwrap(), expected);
            assert!(raster(bytes).is_err());
            for end in 0..bytes.len() {
                assert!(bounded_raster(&bytes[..end], true).is_err());
            }
        }
    }

    #[test]
    fn gif_graphic_control_requires_four_bytes_and_a_zero_terminator() {
        let header = b"GIF89a\x01\0\x01\0\0\0\0!\xf9";
        let image = b",\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
        let accepted = [
            b"\x03\0\0\0\0".as_slice(),
            b"\x04\0\0\0\0\0",
            b"\x05\0\0\0\0\0\0",
            b"\x04\0\0\0\0\x01\0\0",
        ]
        .map(|control| {
            let bytes = [header.as_slice(), control, image.as_slice()].concat();
            bounded_raster(&bytes, true).is_ok()
        });
        assert_eq!(accepted, [false, true, false, false]);
    }

    #[test]
    fn project_previews_reject_invalid_headers_and_oversized_canvases() {
        for bytes in [
            b"GIF90a\x01\0\x02\0\0\0\0".as_slice(),
            b"GIF89a\0\0\x01\0\0\0\0",
            b"GIF87a\x40\x1f\x40\x1f\0\0\0",
            b"GIF89a\x02\0\x02\0\0\0\0,\0\0\0\0\x01\0\x01\0",
            b"GIF89a\x02\0\x02\0\0\0\0,\x01\0\0\0\x02\0\x01\0\0\x02\x02D\x01\0;",
            b"GIF89a\x02\0\x02\0\0\0\0,\0\0\x01\0\x01\0\x02\0\0\x02\x02D\x01\0;",
            b"GIF89a\x01\0\x01\0\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0\
              !\xfe\x01;\0,\0\0\0\0\x02\0\x02\0\0\x02\x02D\x01\0;",
            b"RIFF\x0c\0\0\0WAVEVP8X\0\0\0\0",
            b"RIFF\x0c\0\0\0WEBPVP8X\xff\xff\xff\xff",
            b"RIFF\x0c\0\0\0WEBPVP8 \0\0\0\0",
            b"RIFF\x12\0\0\0WEBPVP8L\x05\0\0\0/\0\0\0\x20\0",
            b"RIFF\x16\0\0\0WEBPVP8X\x0a\0\0\0\0\0\0\0\0\0\x01\0\0\0",
        ] {
            assert!(bounded_raster(bytes, true).is_err(), "{bytes:?}");
        }
    }

    async fn git_in(directory: &Path, args: &[&str]) -> String {
        let identity = [
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ];
        let all: Vec<&str> = identity.iter().chain(args).copied().collect();
        let output = git_read(&Repo::checkout(directory), &all, 1024 * 1024)
            .await
            .unwrap();
        assert_eq!(
            output.status,
            0,
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn folder(root: &Path, name: &str) -> PathBuf {
        let path = root.join(name);
        std::fs::create_dir(&path).unwrap();
        path
    }

    async fn clone_of_a_trunk_remote(root: &Path) -> PathBuf {
        let remote = folder(root, "remote.git");
        git_in(&remote, &["init", "-q", "--bare", "--initial-branch=trunk"]).await;
        let seed = folder(root, "seed");
        git_in(&seed, &["init", "-q", "--initial-branch=trunk"]).await;
        git_in(&seed, &["commit", "-q", "--allow-empty", "-m", "base"]).await;
        let url = remote.to_str().unwrap();
        for target in ["trunk", "main", "master"] {
            git_in(
                &seed,
                &["push", "-q", url, &format!("HEAD:refs/heads/{target}")],
            )
            .await;
        }
        git_in(root, &["clone", "-q", url, "work"]).await;
        root.join("work")
    }

    async fn defaults(repository: &Path, names: &[&str]) -> Vec<bool> {
        let repo = Repo::checkout(repository);
        let mut found = Vec::new();
        for name in names {
            found.push(is_default_branch(&repo, name).await.unwrap());
        }
        found
    }

    #[tokio::test]
    async fn the_remote_names_its_default_branch_over_main_master_and_a_stale_cache() {
        let root = tempfile::tempdir().unwrap();
        let work = clone_of_a_trunk_remote(root.path()).await;
        let names = ["trunk", "main", "master", "goblins/task"];
        assert_eq!(defaults(&work, &names).await, [true, false, false, false]);

        git_in(
            &work,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        )
        .await;
        assert_eq!(defaults(&work, &names).await, [true, false, false, false]);
    }

    #[tokio::test]
    async fn a_repository_without_a_remote_protects_main_and_master() {
        let root = tempfile::tempdir().unwrap();
        let local = folder(root.path(), "local");
        git_in(&local, &["init", "-q", "--initial-branch=trunk"]).await;
        assert_eq!(
            defaults(&local, &["main", "master", "trunk"]).await,
            [true, true, false]
        );
    }

    #[tokio::test]
    async fn an_origin_that_names_no_default_falls_back_to_its_cached_head() {
        let root = tempfile::tempdir().unwrap();
        let remote = folder(root.path(), "empty.git");
        git_in(&remote, &["init", "-q", "--bare"]).await;
        let local = folder(root.path(), "local");
        git_in(&local, &["init", "-q", "--initial-branch=trunk"]).await;
        git_in(
            &local,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        )
        .await;
        let names = ["main", "master", "trunk"];
        assert_eq!(defaults(&local, &names).await, [true, true, false]);

        git_in(
            &local,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/trunk",
            ],
        )
        .await;
        assert_eq!(defaults(&local, &names).await, [false, false, true]);
    }

    #[tokio::test]
    async fn an_unreachable_origin_guards_the_cached_default_and_main_and_master() {
        let root = tempfile::tempdir().unwrap();
        let work = clone_of_a_trunk_remote(root.path()).await;
        let missing = root.path().join("missing.git");
        git_in(
            &work,
            &["remote", "set-url", "origin", missing.to_str().unwrap()],
        )
        .await;
        assert_eq!(
            defaults(&work, &["goblins/task", "trunk", "main", "master"]).await,
            [false, true, true, true]
        );
    }

    #[tokio::test]
    async fn note_heads_are_cut_in_bytes_at_a_character_boundary() {
        let root = tempfile::tempdir().unwrap();
        let repository = root.path().join("repository");
        std::fs::create_dir(&repository).unwrap();
        let store = StateStore::open(root.path().join("state.sqlite3")).unwrap();
        let projects = ProjectService::open(store, root.path().join("state"))
            .await
            .unwrap();
        projects
            .register(RegisterProject {
                id: "wide".into(),
                name: "wide".into(),
                cwd: repository,
            })
            .await
            .unwrap();
        let body = "\u{e9}".repeat(40_001);
        projects
            .put_context(
                "wide",
                WriteContext {
                    id: "wide-note".into(),
                    title: "Wide".into(),
                    body: body.clone(),
                    expected_updated_at_ms: None,
                    pinned: None,
                },
                NoteWriter::Owner,
            )
            .await
            .unwrap();

        let heads = projects.note_heads("wide", 64 * 1024).await.unwrap();

        assert_eq!(heads[0].body.len(), 64 * 1024);
        assert!(body.starts_with(&heads[0].body));
        assert_eq!(heads[0].body_bytes, body.len());
    }

    #[test]
    fn notes_from_before_authors_are_unrecorded_and_only_agent_ids_are_agents() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA.migrations[0]).unwrap();
        db.execute_batch(
            "INSERT INTO projects_v1 VALUES('p','P','/p',1);
             INSERT INTO context_entries_v1(project_id,id,title,body,updated_at_ms) VALUES('p','agent-a','t','b',1),('p','Agent-b','t','b',1),('p','rules','t','b',1);",
        )
        .unwrap();

        for migration in &SCHEMA.migrations[1..] {
            db.execute_batch(migration).unwrap();
        }

        let authors: Vec<(String, String, bool)> = db
            .prepare("SELECT id,author,pinned FROM context_entries_v1 ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            authors,
            [
                ("Agent-b".to_owned(), "unrecorded".to_owned(), false),
                ("agent-a".to_owned(), "agent".to_owned(), false),
                ("rules".to_owned(), "unrecorded".to_owned(), false),
            ]
        );
    }
}
