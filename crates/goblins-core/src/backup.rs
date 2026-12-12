mod inventory;
mod restore;

pub use restore::{Restored, clone, finish_interrupted_restore, restore};

use crate::{
    archive::{FOLDER as ARCHIVE, MONTH_SCHEMA, MonthState, is_month, month_state},
    controller::{ensure_private_dir, private_dir, write_private},
    state::{self, APPLICATION_ID},
};
use anyhow::{Context, Result, bail, ensure};
use inventory::{Inventory, durable};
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
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Component, Path, PathBuf},
    time::Duration,
};

pub const FORMAT: &str = "goblins-state-backup";
pub const FORMAT_VERSION: u32 = 2;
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
    pub folders: BTreeSet<String>,
    pub inventory_sha256: String,
    pub tables: BTreeMap<String, Vec<String>>,
    pub excluded: BTreeSet<String>,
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
            left_out: manifest.excluded.iter().cloned().collect(),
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
            durable(&entry.path, false),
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
    ensure!(
        listed.contains(IDENTITY),
        "the backup holds no installation identity"
    );
    for path in &manifest.folders {
        ensure!(
            is_plain_path(path) && durable(path, true),
            "invalid backup folder {path}"
        );
    }
    let mut missing = manifest.folders.clone();
    let mut folders = vec![String::new()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(directory.join(&folder))? {
            let entry = entry?;
            let name = format!(
                "{folder}{}",
                entry
                    .file_name()
                    .into_string()
                    .ok()
                    .context("invalid backup file name")?
            );
            let metadata = std::fs::symlink_metadata(entry.path())?;
            if metadata.is_dir() && missing.remove(&name) {
                folders.push(format!("{name}/"));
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
    ensure!(
        missing.is_empty()
            && inventory_hash(&manifest.files, &manifest.folders)? == manifest.inventory_sha256,
        "the backup inventory is incomplete"
    );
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
    let identity: String = serde_json::from_slice(
        &read_plain(&directory.join(IDENTITY), MAX_SMALL_FILE)?
            .context("missing installation identity")?,
    )?;
    uuid::Uuid::parse_str(&identity).context("invalid backup installation identity")?;
    let recorded = state::recorded_versions(&database)?;
    for (module, version) in &recorded {
        known(module, *version)?;
    }
    ensure!(
        recorded == manifest.schema,
        "the backup's manifest does not describe its database"
    );
    state::check_versions(&database)?;
    validate_references(&database, &manifest.files)?;
    let mut tables = BTreeMap::from([(DATABASE.to_owned(), table_names(&database)?)]);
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
        tables.insert(entry.path.clone(), table_names(&month)?);
    }
    ensure!(
        manifest.tables == tables,
        "the table inventory does not match the backup"
    );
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
    File::open(directory)?.sync_all()?;
    File::open(
        directory
            .parent()
            .context("the backup has no parent folder")?,
    )?
    .sync_all()?;
    Ok(())
}

fn inventory_hash(files: &[Entry], folders: &BTreeSet<String>) -> Result<String> {
    let paths: Vec<_> = files.iter().map(|entry| &entry.path).collect();
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&(
        paths, folders,
    ))?)))
}

fn table_names(database: &Connection) -> Result<Vec<String>> {
    let mut statement = database.prepare(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT GLOB 'sqlite_*' ORDER BY name"
    )?;
    Ok(statement
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

fn validate_references(database: &Connection, files: &[Entry]) -> Result<()> {
    let by_path: BTreeMap<_, _> = files
        .iter()
        .map(|file| (file.path.as_str(), file))
        .collect();
    for (table, query) in [
        (
            "archive_index_v1",
            "SELECT DISTINCT 'archive/' || month || '.sqlite3', NULL FROM archive_index_v1",
        ),
        (
            "chat_attachments_v1",
            "SELECT DISTINCT 'attachments/' || project_id || '/' || id, id FROM chat_attachments_v1",
        ),
        (
            "tool_pictures_v1",
            "SELECT 'computer/' || project_id || '/' || sha256, sha256 FROM tool_pictures_v1",
        ),
    ] {
        if !database.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [table],
            |row| row.get::<_, bool>(0),
        )? {
            continue;
        }
        let mut statement = database.prepare(query)?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(0)?;
            let digest: Option<String> = row.get(1)?;
            let file = by_path
                .get(name.as_str())
                .with_context(|| format!("the backup is missing {name}"))?;
            ensure!(
                digest.is_none_or(|digest| digest == file.sha256),
                "the content of {name} does not match the database"
            );
        }
    }
    Ok(())
}

fn fill(state_dir: &Path, directory: &Path) -> Result<Manifest> {
    state::check_database_files(&state_dir.join(DATABASE))?;
    ensure!(
        !state_dir.join("restore-pending.json").try_exists()?,
        "finish the interrupted restore before making a backup"
    );
    let mut inventory = Inventory::scan(state_dir)?;
    let live = open_live(&state_dir.join(DATABASE))?;
    live.execute_batch("BEGIN")?;
    ensure!(
        state::is_engine_database(&live)?,
        "not a Goblins state database"
    );
    state::check_versions(&live)?;
    let copy = copy_open(&live, &directory.join(DATABASE))?;
    drop(live);
    let schema = state::recorded_versions(&copy)?;
    if schema.get("mobile").is_some_and(|version| *version >= 2) {
        copy.pragma_update(None, "secure_delete", true)?;
        if copy.execute("UPDATE mobile_devices_v1 SET push_subscription=NULL WHERE push_subscription IS NOT NULL", [])? > 0 {
            inventory.excluded.insert("mobile_devices_v1.push_subscription".into());
            copy.execute_batch("VACUUM")?;
        }
    }
    let mut tables = BTreeMap::from([(DATABASE.to_owned(), table_names(&copy)?)]);
    close(copy, &directory.join(DATABASE))?;
    let mut files = vec![entry(directory, DATABASE)?];
    for folder in &inventory.folders {
        private_dir(&directory.join(folder))?;
    }
    let mut omitted = Vec::new();
    for path in inventory.paths() {
        let from = state_dir.join(path);
        let to = directory.join(path);
        if is_archived_month(path) {
            state::check_database_files(&from)?;
            let month = copy_open(&open_live(&from)?, &to)?;
            let names = table_names(&month)?;
            if names.iter().any(|name| name == "archived_parts_v1") {
                month.pragma_update(None, "secure_delete", true)?;
                if month.execute(
                    "UPDATE archived_parts_v1 SET name='excluded',sha256=?1,body=?2
                     WHERE name GLOB 'chats/*/launch.json@*' OR name GLOB 'chats/*/.write-*@*'",
                    rusqlite::params![
                        hex::encode(Sha256::digest([])),
                        crate::archive::compressed(&[])?
                    ],
                )? > 0
                {
                    omitted.push(format!("{path}/launch descriptors and temporary writes"));
                    month.execute_batch("VACUUM")?;
                }
            }
            tables.insert(path.clone(), names);
            close(month, &to)?;
            files.push(entry(directory, path)?);
        } else {
            let (bytes, sha256) = copy_measured(state_dir, path, &to)?
                .context("a durable file disappeared during backup")?;
            files.push(Entry {
                path: path.clone(),
                bytes,
                sha256,
            });
        }
    }
    inventory.unchanged(state_dir)?;
    inventory.excluded.extend(omitted);
    for folder in inventory.folders.iter().rev() {
        File::open(directory.join(folder))?.sync_all()?;
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let manifest = Manifest {
        format: FORMAT.into(),
        format_version: FORMAT_VERSION,
        created_at_ms: state::now_ms(),
        engine_version: env!("CARGO_PKG_VERSION").into(),
        application_id: APPLICATION_ID,
        schema,
        inventory_sha256: inventory_hash(&files, &inventory.folders)?,
        folders: inventory.folders,
        excluded: inventory.excluded,
        tables,
        files,
    };
    let mut bytes = serde_json::to_vec_pretty(&manifest)?;
    bytes.push(b'\n');
    write_private(&directory.join(MANIFEST), &bytes)?;
    verify(directory)
}

pub(crate) fn check_archive_versions(state_dir: &Path) -> Result<()> {
    let folder = state_dir.join(ARCHIVE);
    if !folder.try_exists()? {
        return Ok(());
    }
    ensure!(
        folder.symlink_metadata()?.is_dir(),
        "archive must be a real directory"
    );
    for name in archive_months(&folder)? {
        let path = folder.join(&name);
        state::check_database_files(&path)?;
        let month = state::inspect(&path)?;
        ensure!(
            matches!(month_state(&month)?, MonthState::Readable(_)),
            "the archive month {name} is foreign or was written by a newer build"
        );
    }
    Ok(())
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
    let live = Connection::open_with_flags(
        source,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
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
        file.metadata()?.is_file() && file.metadata()?.nlink() == 1,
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

fn copy_measured(root: &Path, path: &str, to: &Path) -> Result<Option<(u64, String)>> {
    use cap_std::fs::OpenOptionsExt as _;
    let Some((parent, name)) = crate::housekeeping::parent_of(root, path)? else {
        return Ok(None);
    };
    let mut options = cap_std::fs::OpenOptions::new();
    options
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK);
    let mut source = parent.open_with(name, &options)?.into_std();
    let found = source.metadata()?;
    ensure!(
        found.is_file() && found.nlink() == 1,
        "{path} is not a plain file of its own"
    );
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
    if path.starts_with("gates/") {
        let mode = if found.mode() & 0o100 != 0 {
            0o500
        } else {
            0o400
        };
        target.set_permissions(std::fs::Permissions::from_mode(mode))?;
    }
    target.sync_all()?;
    Ok(Some((bytes, hex::encode(hasher.finalize()))))
}
