mod restore;

pub use restore::{Restored, clone, finish_interrupted_restore, restore};

use crate::{
    archive::{FOLDER as ARCHIVE, MONTH_SCHEMA, MonthState, is_month, month_state},
    controller::{LOCK_FILE, ensure_private_dir, write_private},
    state::{self, APPLICATION_ID},
};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{File, OpenOptions},
    io::{ErrorKind, Read},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Component, Path, PathBuf},
    time::Duration,
};

pub const FORMAT: &str = "goblins-state-backup";
pub const FORMAT_VERSION: u32 = 1;
pub const MANIFEST: &str = "manifest.json";
pub const DATABASE: &str = "state.sqlite3";
pub const IDENTITY: &str = "installation.json";
pub const POLICY: &str = "dispatch-policy.json";
pub const KEYS: &str = "Saved keys are not in a backup. Restoring over the state directory they were saved in keeps them; restoring anywhere else needs each key saved again.";

const HELD: [&str; 3] = [DATABASE, IDENTITY, POLICY];
const SIDECARS: [&str; 2] = ["state.sqlite3-wal", "state.sqlite3-shm"];
const MAX_SMALL_FILE: u64 = 16 * 1024 * 1024;
const NEWER_STEP: &str = "restore it with the build that wrote it or a newer one";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: String,
    pub format_version: u32,
    pub created_at_ms: i64,
    pub engine_version: String,
    pub application_id: i64,
    pub schema: BTreeMap<String, i64>,
    pub files: Vec<Entry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Written {
    pub directory: PathBuf,
    pub manifest: Manifest,
    pub left_out: Vec<String>,
}

pub fn write(state_dir: &Path, destination: &Path) -> Result<Written> {
    let state_dir = state_directory(state_dir)?;
    let directory = new_directory(destination)?;
    ensure!(
        !directory.starts_with(&state_dir),
        "a backup cannot be written inside the state directory it copies; name a path outside {}",
        state_dir.display()
    );
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&directory)
        .with_context(|| format!("create the backup directory {}", directory.display()))?;
    match fill(&state_dir, &directory).and_then(|manifest| {
        sync_folders(&directory)?;
        Ok(manifest)
    }) {
        Ok(manifest) => Ok(Written {
            left_out: left_out(&state_dir)?,
            directory,
            manifest,
        }),
        Err(error) => {
            let _ = std::fs::remove_dir_all(&directory);
            Err(error)
        }
    }
}

pub fn verify(directory: &Path) -> Result<Manifest> {
    let directory = directory
        .canonicalize()
        .with_context(|| format!("there is no backup at {}", directory.display()))?;
    ensure!(
        directory.is_dir(),
        "a backup is a directory, and {} is not one",
        directory.display()
    );
    let Some(bytes) = read_plain(&directory.join(MANIFEST), MAX_SMALL_FILE)? else {
        bail!(
            "{} is not a complete backup: it has no manifest",
            directory.display()
        );
    };
    let manifest = parse(&bytes)?;
    let mut listed = BTreeSet::new();
    for entry in &manifest.files {
        ensure!(
            is_plain_path(&entry.path),
            "the backup's manifest names a path outside the backup: {:?}",
            entry.path
        );
        ensure!(
            HELD.contains(&entry.path.as_str()) || is_archived_month(&entry.path),
            "the backup's manifest names {}, which this build does not restore",
            entry.path
        );
        ensure!(
            listed.insert(entry.path.as_str()),
            "the backup's manifest lists {} twice",
            entry.path
        );
    }
    ensure!(listed.contains(DATABASE), "the backup holds no database");
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(directory.join(&folder))? {
            let entry = entry?;
            let name = format!("{folder}{}", entry.file_name().to_string_lossy());
            let metadata = std::fs::symlink_metadata(entry.path())?;
            if name == ARCHIVE && metadata.is_dir() {
                folders.push(format!("{ARCHIVE}/"));
                continue;
            }
            ensure!(
                metadata.is_file() && metadata.nlink() == 1,
                "the backup holds {name}, which is not a plain file of its own; links and folders inside a backup are refused"
            );
            ensure!(
                name == MANIFEST || listed.contains(name.as_str()),
                "the backup holds {name}, which its manifest does not list"
            );
        }
    }
    for entry in &manifest.files {
        let Some((bytes, sha256)) = measure(&directory.join(&entry.path))? else {
            bail!("the backup is missing {}", entry.path);
        };
        ensure!(
            bytes == entry.bytes && sha256 == entry.sha256,
            "the backup's {} does not match its manifest; the backup is damaged or cut short",
            entry.path
        );
    }
    for (module, recorded) in &manifest.schema {
        known(module, *recorded)?;
    }
    let database =
        Connection::open_with_flags(directory.join(DATABASE), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    ensure!(
        state::is_engine_database(&database)?,
        "the backup's database is not a Goblins state database"
    );
    let recorded = state::recorded_versions(&database)?;
    for (module, version) in &recorded {
        known(module, *version)?;
    }
    ensure!(
        recorded == manifest.schema,
        "the backup's manifest does not describe its database"
    );
    for entry in manifest
        .files
        .iter()
        .filter(|entry| is_archived_month(&entry.path))
    {
        let unreadable = || {
            format!(
                "the backup's {} could not be read as an archive month",
                entry.path
            )
        };
        let month = Connection::open_with_flags(
            directory.join(&entry.path),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .with_context(unreadable)?;
        match month_state(&month).with_context(unreadable)? {
            MonthState::Foreign => bail!("the backup's {} is not a Goblins archive", entry.path),
            MonthState::Newer(version) => bail!(
                "this backup was written by a newer Goblins: its {} is at version {version}, and this build knows versions up to {}; {NEWER_STEP}",
                entry.path,
                MONTH_SCHEMA.migrations.len()
            ),
            MonthState::Readable(_) => {}
        }
    }
    Ok(manifest)
}

fn parse(bytes: &[u8]) -> Result<Manifest> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .ok()
        .context("the backup's manifest is damaged or cut short")?;
    ensure!(
        value["format"] == FORMAT,
        "this is not a Goblins state backup"
    );
    let version = value["format_version"]
        .as_u64()
        .context("the backup's manifest is damaged or cut short")?;
    ensure!(
        version <= u64::from(FORMAT_VERSION),
        "this backup is in format {version}, and this build reads formats up to {FORMAT_VERSION}; {NEWER_STEP}"
    );
    let manifest: Manifest = serde_json::from_value(value)
        .ok()
        .context("the backup's manifest is damaged or cut short")?;
    ensure!(
        manifest.format_version == FORMAT_VERSION && manifest.application_id == APPLICATION_ID,
        "this is not a Goblins state backup"
    );
    Ok(manifest)
}

fn known(module: &str, recorded: i64) -> Result<()> {
    let Some(known) = state::known_version(module) else {
        bail!(
            "this backup was written by a newer Goblins: it holds {module} tables this build does not know; {NEWER_STEP}"
        );
    };
    ensure!(
        usize::try_from(recorded).is_ok_and(|recorded| recorded <= known),
        "this backup was written by a newer Goblins: its {module} tables are at version {recorded}, and this build knows versions up to {known}; {NEWER_STEP}"
    );
    Ok(())
}

fn state_directory(state_dir: &Path) -> Result<PathBuf> {
    let missing = || format!("there is no Goblins state at {}", state_dir.display());
    let state_dir = state_dir.canonicalize().with_context(missing)?;
    ensure_private_dir(&state_dir)?;
    let database = std::fs::symlink_metadata(state_dir.join(DATABASE)).with_context(missing)?;
    ensure!(
        database.is_file(),
        "the state database must be a plain file"
    );
    Ok(state_dir)
}

fn new_directory(destination: &Path) -> Result<PathBuf> {
    ensure!(
        std::fs::symlink_metadata(destination).is_err(),
        "{} already exists; a backup is written to a new path and never over anything",
        destination.display()
    );
    let name = destination
        .file_name()
        .context("name the directory the backup is written to")?;
    let parent = match destination.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let parent = parent.canonicalize().with_context(|| {
        format!(
            "the folder the backup goes in does not exist: {}",
            parent.display()
        )
    })?;
    Ok(parent.join(name))
}

fn sync_folders(directory: &Path) -> Result<()> {
    let archive = directory.join(ARCHIVE);
    let parent = directory
        .parent()
        .context("the backup has no parent folder")?;
    for folder in [archive.as_path(), directory, parent] {
        if folder.is_dir() {
            File::open(folder)?.sync_all()?;
        }
    }
    Ok(())
}

fn fill(state_dir: &Path, directory: &Path) -> Result<Manifest> {
    let schema = copy_database(&state_dir.join(DATABASE), &directory.join(DATABASE))?;
    let mut files = vec![entry(directory, DATABASE)?];
    for path in copy_archive(state_dir, directory)? {
        files.push(entry(directory, &path)?);
    }
    for name in [IDENTITY, POLICY] {
        if let Some(bytes) = read_plain(&state_dir.join(name), MAX_SMALL_FILE)? {
            write_private(&directory.join(name), &bytes)?;
            files.push(entry(directory, name)?);
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let manifest = Manifest {
        format: FORMAT.into(),
        format_version: FORMAT_VERSION,
        created_at_ms: state::now_ms(),
        engine_version: env!("CARGO_PKG_VERSION").into(),
        application_id: APPLICATION_ID,
        schema,
        files,
    };
    let mut bytes = serde_json::to_vec_pretty(&manifest)?;
    bytes.push(b'\n');
    write_private(&directory.join(MANIFEST), &bytes)?;
    Ok(manifest)
}

fn copy_database(source: &Path, destination: &Path) -> Result<BTreeMap<String, i64>> {
    let live = open_live(source)?;
    ensure!(
        state::is_engine_database(&live)?,
        "{} is not a Goblins state database",
        source.display()
    );
    let copy = copy_open(&live, destination)?;
    let schema = state::recorded_versions(&copy)?;
    close(copy, destination)?;
    Ok(schema)
}

fn copy_archive(state_dir: &Path, directory: &Path) -> Result<Vec<String>> {
    let source = state_dir.join(ARCHIVE);
    let mut copied = Vec::new();
    match std::fs::symlink_metadata(&source) {
        Ok(found) => ensure!(found.is_dir(), "{} is not a folder", source.display()),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    for name in archive_months(&source)? {
        let path = format!("{ARCHIVE}/{name}");
        if copied.is_empty() {
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(directory.join(ARCHIVE))?;
        }
        let month = source.join(&name);
        ensure!(
            std::fs::symlink_metadata(&month)?.is_file(),
            "{} is not a plain file",
            month.display()
        );
        let destination = directory.join(&path);
        close(copy_open(&open_live(&month)?, &destination)?, &destination)?;
        copied.push(path);
    }
    let database =
        Connection::open_with_flags(directory.join(DATABASE), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let is_indexed: bool = database.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='archive_index_v1')",
        [],
        |row| row.get(0),
    )?;
    if is_indexed {
        let mut statement = database.prepare("SELECT DISTINCT month FROM archive_index_v1")?;
        for month in statement.query_map([], |row| row.get::<_, String>(0))? {
            let month = month?;
            ensure!(
                copied.contains(&format!("{ARCHIVE}/{month}.sqlite3")),
                "the archive of {month} is missing, so the backup would not hold the quests archived in it"
            );
        }
    }
    Ok(copied)
}

fn archive_months(folder: &Path) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut names = Vec::new();
    for entry in entries {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.strip_suffix(".sqlite3").is_some_and(is_month) {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

fn is_archived_month(path: &str) -> bool {
    path.split_once('/').is_some_and(|(folder, name)| {
        folder == ARCHIVE && name.strip_suffix(".sqlite3").is_some_and(is_month)
    })
}

fn open_live(source: &Path) -> Result<Connection> {
    let live = Connection::open_with_flags(source, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    live.busy_timeout(Duration::from_secs(5))?;
    Ok(live)
}

fn copy_open(live: &Connection, destination: &Path) -> Result<Connection> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(destination)?;
    let mut copy = Connection::open(destination)?;
    let copied = Backup::new(live, &mut copy)?.step(-1)?;
    ensure!(
        copied == StepResult::Done,
        "the state database was busy and could not be copied in one pass; run the backup again"
    );
    copy.pragma_update(None, "journal_mode", "DELETE")?;
    let mode: String = copy.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
    let check: String = copy.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    ensure!(
        mode.eq_ignore_ascii_case("delete") && check == "ok",
        "the copy of {} failed its integrity check",
        destination.display()
    );
    Ok(copy)
}

fn close(copy: Connection, destination: &Path) -> Result<()> {
    copy.close().map_err(|(_, error)| error)?;
    File::open(destination)?.sync_all()?;
    Ok(())
}

fn entry(directory: &Path, name: &str) -> Result<Entry> {
    let (bytes, sha256) =
        measure(&directory.join(name))?.with_context(|| format!("the backup is missing {name}"))?;
    Ok(Entry {
        path: name.into(),
        bytes,
        sha256,
    })
}

fn left_out(state_dir: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(state_dir)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let part_of_the_copy = HELD.contains(&name.as_str())
            || name == ARCHIVE
            || SIDECARS.contains(&name.as_str())
            || name == LOCK_FILE
            || name.starts_with(".write-");
        if !part_of_the_copy {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

fn is_plain_path(path: &str) -> bool {
    path.split('/').all(is_plain_name)
}

fn is_plain_name(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(only)) if only == name)
        && components.next().is_none()
}

fn open_plain(path: &Path) -> Result<Option<File>> {
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path);
    let file = match opened {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("open {} without following links", path.display()));
        }
    };
    ensure!(
        file.metadata()?.is_file(),
        "{} is not a plain file",
        path.display()
    );
    Ok(Some(file))
}

fn read_plain(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    let Some(file) = open_plain(path)? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "{} is larger than a backup carries",
        path.display()
    );
    Ok(Some(bytes))
}

fn measure(path: &Path) -> Result<Option<(u64, String)>> {
    let Some(mut file) = open_plain(path)? else {
        return Ok(None);
    };
    let mut hasher = Sha256::new();
    let bytes = std::io::copy(&mut file, &mut hasher)?;
    Ok(Some((bytes, hex::encode(hasher.finalize()))))
}

fn copy_measured(from: &Path, to: &Path) -> Result<Option<(u64, String)>> {
    let Some(mut source) = open_plain(from)? else {
        return Ok(None);
    };
    let mut target = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(to)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut bytes = 0;
    loop {
        let read = source.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        std::io::Write::write_all(&mut target, &buffer[..read])?;
        bytes += read as u64;
    }
    target.sync_all()?;
    Ok(Some((bytes, hex::encode(hasher.finalize()))))
}
