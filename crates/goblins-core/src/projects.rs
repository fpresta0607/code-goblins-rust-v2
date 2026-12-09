//! Registered project roots and shared context. All persisted writes use the
//! controller's SQLite actor; filesystem tools remain Git and ripgrep.

use crate::{
    controller::private_dir,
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
    sync::Arc,
    time::Duration,
};
use tokio::{io::AsyncReadExt, process::Command, sync::Mutex};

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
    ],
};

pub(crate) const MAX_TEXT: usize = 512 * 1024;
const MAX_OUTPUT: usize = 2 * 1024 * 1024;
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
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextEntry {
    pub project_id: String,
    pub id: String,
    pub title: String,
    pub body: String,
    pub updated_at_ms: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteContext {
    pub id: String,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub expected_updated_at_ms: Option<i64>,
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
    pub head: Option<String>,
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProjectNote {
    pub id: String,
    pub path: String,
    pub line: u32,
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
fn image_dimensions(bytes: &[u8]) -> Result<(&'static str, u32, u32)> {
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
    bail!("only bounded PNG and JPEG raster previews are supported")
}

pub(crate) fn raster(bytes: &[u8]) -> Result<(&'static str, u32, u32)> {
    let (media_type, width, height) = image_dimensions(bytes)?;
    ensure!(
        width > 0
            && height > 0
            && width <= 8192
            && height <= 8192
            && u64::from(width) * u64::from(height) <= 32_000_000,
        "image dimensions exceed the preview limit"
    );
    Ok((media_type, width, height))
}

pub(crate) enum FileChange {
    Diff(String),
    Added(String),
}

fn open_entry(directory: &cap_std::fs::Dir, name: &Path, is_folder: bool) -> Result<std::fs::File> {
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
}

impl ProjectService {
    pub async fn open(store: StateStore, state_dir: PathBuf) -> Result<Arc<Self>> {
        private_dir(&state_dir.join("worktrees"))?;
        Ok(Arc::new(Self {
            store,
            state_dir,
            mutations: Mutex::new(()),
            redis: crate::redis_cache::Redis::configured(),
        }))
    }

    pub async fn register(&self, request: RegisterProject) -> Result<Project> {
        validate_id(&request.id)?;
        bounded_text(&request.name, 128, false)?;
        let cwd = request
            .cwd
            .canonicalize()
            .context("project directory does not exist")?;
        ensure!(
            cwd.is_dir() && cwd.to_str().is_some(),
            "project must be a UTF-8 directory"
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
            let mut s=db.prepare("SELECT project_id,id,title,body,updated_at_ms FROM context_entries_v1 WHERE project_id=?1 ORDER BY title,id")?;
            Ok(s.query_map([project_id],context_row)?.collect::<std::result::Result<Vec<_>,_>>()?)
        }).await?)
    }
    pub async fn put_context(
        &self,
        project_id: &str,
        request: WriteContext,
    ) -> Result<ContextEntry> {
        self.get(project_id).await?;
        validate_id(&request.id)?;
        bounded_text(&request.title, 256, false)?;
        bounded_text(&request.body, MAX_TEXT, true)?;
        let project_id = project_id.to_owned();
        Ok(self.store.call(move |db,clock| {
            let tx=db.transaction()?;
            let old=tx.query_row("SELECT project_id,id,title,body,updated_at_ms FROM context_entries_v1 WHERE project_id=?1 AND id=?2",params![project_id,request.id],context_row).optional()?;
            if let Some(old)=&old {
                if old.title==request.title && old.body==request.body { return Ok(old.clone()); }
                if request.expected_updated_at_ms!=Some(old.updated_at_ms) { return Err(StateError::InvalidInput("context changed; reload before saving".into())); }
            } else if request.expected_updated_at_ms.is_some() { return Err(StateError::InvalidInput("context entry no longer exists".into())); }
            let next=ContextEntry { project_id, id:request.id, title:request.title, body:request.body, updated_at_ms:clock.now_ms().max(old.map_or(0,|e|e.updated_at_ms.saturating_add(1))) };
            tx.execute("INSERT INTO context_entries_v1(project_id,id,title,body,updated_at_ms) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(project_id,id) DO UPDATE SET title=excluded.title,body=excluded.body,updated_at_ms=excluded.updated_at_ms",params![next.project_id,next.id,next.title,next.body,next.updated_at_ms])?;
            tx.commit()?; Ok(next)
        }).await?)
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
            let mut s=db.prepare("SELECT c.project_id,c.id,c.title,c.body,c.updated_at_ms FROM context_search_v1 f JOIN context_entries_v1 c ON c.rowid=f.rowid WHERE context_search_v1 MATCH ?1 AND (?2 IS NULL OR c.project_id=?2) ORDER BY bm25(context_search_v1) LIMIT 40")?;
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
            let mut root_options = std::fs::OpenOptions::new();
            root_options.read(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                root_options.custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC);
            }
            let root = root_options
                .open(&project.cwd)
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
            let mut file = directory
                .open_with(&relative, &options)
                .context("file must stay inside the selected project")?;
            let metadata = file.metadata()?;
            ensure!(metadata.is_file(), "only regular project files can be read");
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
        let (media_type, width, height) = raster(&content)?;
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

    pub async fn commit_diff(&self, id: &str, commit: &str) -> Result<CommitDiff> {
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
                    "SELECT id,path,line,text,head,created_at_ms FROM project_notes_v1 WHERE project_id=?1 AND head IS ?2 ORDER BY seq LIMIT ?3",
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
        ensure!(
            request.head.as_deref().is_none_or(is_commit_id),
            "a note's head is a commit id"
        );
        let project = self.get(id).await?;
        let head = self.head(&project.cwd).await?;
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(&request)?));
        let project_id = id.to_owned();
        Ok(self
            .store
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let recorded = tx
                    .query_row(
                        "SELECT digest,id,path,line,text,head,created_at_ms FROM project_notes_v1 WHERE project_id=?1 AND id=?2",
                        params![project_id, request.operation_id],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                ProjectNote {
                                    id: row.get(1)?,
                                    path: row.get(2)?,
                                    line: row.get(3)?,
                                    text: row.get(4)?,
                                    head: row.get(5)?,
                                    created_at_ms: row.get(6)?,
                                },
                            ))
                        },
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
                    text: request.text,
                    head,
                    created_at_ms: clock.now_ms(),
                };
                tx.execute(
                    "INSERT INTO project_notes_v1(project_id,id,digest,path,line,head,text,created_at_ms) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![
                        project_id,
                        note.id,
                        digest,
                        note.path,
                        note.line,
                        note.head,
                        note.text,
                        note.created_at_ms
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

    pub(crate) async fn worktree_repo(&self, record: &ManagedWorktree) -> Result<Repo> {
        let source = self.get(&record.project_id).await?;
        let git_dir = match &record.git_dir {
            Some(git_dir) => git_dir.clone(),
            None => administrative_directory(&source.cwd, &record.path).await?,
        };
        Ok(Repo::managed_worktree(&record.path, &git_dir, &source.cwd))
    }

    pub async fn repo(&self, cwd: &Path) -> Result<Repo> {
        let records: Vec<ManagedWorktree> = self
            .store
            .call(|db, _| {
                let mut statement = db.prepare("SELECT data FROM managed_worktrees_v1")?;
                statement
                    .query_map([], |r| r.get::<_, String>(0))?
                    .map(|r| Ok(serde_json::from_str(&r?)?))
                    .collect::<std::result::Result<Vec<_>, StateError>>()
            })
            .await?;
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
        let tip = git_read(&repo, &["rev-parse", "--verify", "HEAD^{commit}"], 4096)
            .await?
            .checked()?;
        let tip = std::str::from_utf8(&tip)?.trim();
        let source = Repo::checkout(&project.cwd);
        let ancestry =
            git_read(&source, &["merge-base", "--is-ancestor", tip, "HEAD"], 4096).await?;
        if ancestry.status == 1 {
            if !self.has_completed_merge(&record.path, tip).await? {
                record.state = "cleanup_pending".into();
                self.save_worktree(&record).await?;
                return Ok(record);
            }
        } else {
            ancestry.checked()?;
        }
        if discard_ignored_files_of != Some(record.id.as_str()) {
            let ignored = git_read(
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
            let files: Vec<String> = ignored
                .split(|byte| *byte == 0)
                .filter(|name| !name.is_empty())
                .map(|name| crate::shows::visible(&String::from_utf8_lossy(name)))
                .collect();
            if !files.is_empty() {
                return Err(IgnoredFilesKept {
                    worktree_id: record.id,
                    shown: files
                        .iter()
                        .take(MAX_IGNORED_SHOWN)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", "),
                    count: files.len(),
                }
                .into());
            }
        }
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
                tx.execute("DELETE FROM repository_search_v1 WHERE project_id IN (SELECT id FROM projects_v1 WHERE cwd=?1)", [&path])?;
                tx.execute("DELETE FROM repository_snapshots_v1 WHERE project_id IN (SELECT id FROM projects_v1 WHERE cwd=?1)", [&path])?;
                tx.execute("INSERT OR IGNORE INTO project_archives_v1 SELECT id,'managed worktree removed' FROM projects_v1 WHERE cwd=?1", [&path])?;
                tx.commit()?;
                Ok(())
            }).await?;
        }
        Ok(record)
    }
    /// A squash merge leaves the task tip outside the source history, so the
    /// engine's own completed merge receipt for exactly that head proves it landed.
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

fn context_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ContextEntry> {
    Ok(ContextEntry {
        project_id: row.get(0)?,
        id: row.get(1)?,
        title: row.get(2)?,
        body: row.get(3)?,
        updated_at_ms: row.get(4)?,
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
fn validate_relative(value: &str, allow_empty: bool) -> Result<()> {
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

/// `main` and `master` are always protected; the remote's own default branch
/// is protected too when `origin/HEAD` is known.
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
    if ["main", "master"].contains(&branch) {
        return Ok(true);
    }
    let remote_head = git_read(
        repo,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        4096,
    )
    .await?;
    Ok(remote_head.status == 0
        && String::from_utf8_lossy(&remote_head.stdout)
            .trim()
            .strip_prefix("origin/")
            == Some(branch))
}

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
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().context("start local tool")?;
    let stdout = child.stdout.take().context("tool stdout")?;
    let stderr = child.stderr.take().context("tool stderr")?;
    let collect = async move {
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
        let (stdout, stderr, status) =
            tokio::try_join!(read(stdout, limit), read(stderr, 64 * 1024), async {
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
