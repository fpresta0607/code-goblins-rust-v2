use cap_std::{ambient_authority, fs::Dir};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    io::{BufReader, BufWriter, Read, Write},
    path::{Component, Path, PathBuf},
};

const MAGIC: &[u8] = b"goblins-snapshot-v1\n";
const DATABASE: &str = "state.sqlite3";
const LEFT_OUT: [&str; 6] = [
    "state.sqlite3-wal",
    "state.sqlite3-shm",
    "connection.json",
    "caches",
    ".trash",
    "state.sqlite3-journal",
];
const MAX_PATH_BYTES: u32 = 4096;
const FILE: u8 = b'F';
const FOLDER: u8 = b'D';
const END: u8 = b'E';

#[derive(Debug, thiserror::Error)]
pub enum SnapshotError {
    #[error("{0}")]
    Refused(String),
    #[error("the snapshot is damaged: {0}")]
    Damaged(String),
    #[error("the snapshot could not be read or written: {0}")]
    Io(#[from] std::io::Error),
    #[error("the database could not be copied: {0}")]
    Database(#[from] rusqlite::Error),
}

pub type Result<T> = std::result::Result<T, SnapshotError>;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub sha256: String,
}

struct Hashing<W: Write> {
    inner: W,
    hasher: Sha256,
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.inner.write(bytes)?;
        self.hasher.update(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn header(out: &mut impl Write, kind: u8, path: &str, mode: u32, size: u64) -> std::io::Result<()> {
    out.write_all(&[kind])?;
    out.write_all(&(path.len() as u32).to_le_bytes())?;
    out.write_all(path.as_bytes())?;
    out.write_all(&mode.to_le_bytes())?;
    out.write_all(&size.to_le_bytes())
}

fn mode_of(metadata: &cap_std::fs::Metadata) -> u32 {
    use cap_std::fs::PermissionsExt;
    metadata.permissions().mode() & 0o700
}

fn write_file(
    out: &mut impl Write,
    summary: &mut Summary,
    path: &str,
    mode: u32,
    mut file: impl Read,
    size: u64,
) -> std::io::Result<()> {
    header(out, FILE, path, mode, size)?;
    let copied = std::io::copy(&mut (&mut file).take(size), out)?;
    if copied != size {
        return Err(std::io::Error::other(format!(
            "{path} shrank while it was copied"
        )));
    }
    summary.files += 1;
    summary.bytes += size;
    Ok(())
}

fn walk(
    out: &mut impl Write,
    summary: &mut Summary,
    root: &Dir,
    relative: &str,
) -> std::io::Result<()> {
    let mut entries: Vec<(String, cap_std::fs::DirEntry)> = root
        .entries()?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            Some((entry.file_name().into_string().ok()?, entry))
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, entry) in entries {
        let path = if relative.is_empty() {
            name.clone()
        } else {
            format!("{relative}/{name}")
        };
        if relative.is_empty() && (LEFT_OUT.contains(&name.as_str()) || name == DATABASE) {
            continue;
        }
        let kind = entry.file_type()?;
        let metadata = entry.metadata()?;
        if kind.is_dir() {
            header(out, FOLDER, &path, mode_of(&metadata), 0)?;
            summary.folders += 1;
            walk(out, summary, &entry.open_dir()?, &path)?;
        } else if kind.is_file() {
            let file = entry.open()?;
            write_file(
                out,
                summary,
                &path,
                mode_of(&metadata),
                file,
                metadata.len(),
            )?;
        }
    }
    Ok(())
}

pub fn snapshot(state_dir: &Path, output: &Path) -> Result<Summary> {
    let state_dir = state_dir.canonicalize()?;
    let folder = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    if folder.starts_with(&state_dir) {
        return Err(SnapshotError::Refused(
            "a snapshot is written outside the state folder".into(),
        ));
    }
    let database = folder.join(format!(".goblins-snapshot-{}.sqlite3", std::process::id()));
    let _ = std::fs::remove_file(&database);
    let written = write_snapshot(&state_dir, output, &database);
    let _ = std::fs::remove_file(&database);
    if written.is_err() {
        let _ = std::fs::remove_file(output);
    }
    written
}

fn write_snapshot(state_dir: &Path, output: &Path, database: &Path) -> Result<Summary> {
    let live = rusqlite::Connection::open_with_flags(
        state_dir.join(DATABASE),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
    )?;
    live.busy_timeout(std::time::Duration::from_secs(5))?;
    live.execute("VACUUM INTO ?1", [database.to_string_lossy().into_owned()])?;
    let file = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(output)?
    };
    let mut out = Hashing {
        inner: GzEncoder::new(BufWriter::new(file), Compression::fast()),
        hasher: Sha256::new(),
    };
    let mut summary = Summary::default();
    out.write_all(MAGIC)?;
    let copy = std::fs::File::open(database)?;
    let size = copy.metadata()?.len();
    write_file(&mut out, &mut summary, DATABASE, 0o600, copy, size)?;
    walk(
        &mut out,
        &mut summary,
        &Dir::open_ambient_dir(state_dir, ambient_authority())?,
        "",
    )?;
    header(&mut out, END, "", 0, 0)?;
    let digest = out.hasher.finalize_reset();
    out.inner.write_all(&digest)?;
    out.inner.finish()?.flush()?;
    summary.sha256 = hex::encode(digest);
    Ok(summary)
}

struct Reading<R: Read> {
    inner: R,
    hasher: Sha256,
}

impl<R: Read> Reading<R> {
    fn exact(&mut self, bytes: &mut [u8]) -> Result<()> {
        self.inner
            .read_exact(bytes)
            .map_err(|_| SnapshotError::Damaged("it ends early".into()))?;
        self.hasher.update(&*bytes);
        Ok(())
    }

    fn number<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut bytes = [0u8; N];
        self.exact(&mut bytes)?;
        Ok(bytes)
    }
}

fn plain(path: &str) -> Result<PathBuf> {
    let relative = Path::new(path);
    if path.is_empty()
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(SnapshotError::Damaged(format!(
            "{path} is not a plain path"
        )));
    }
    Ok(relative.to_path_buf())
}

fn create(path: &Path, is_folder: bool, mode: u32) -> std::io::Result<Option<std::fs::File>> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if is_folder {
        std::fs::DirBuilder::new().mode(0o700 | mode).create(path)?;
        return Ok(None);
    }
    Ok(Some(
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600 | mode)
            .open(path)?,
    ))
}

fn unpack(input: &Path, staging: &Path) -> Result<Summary> {
    let mut reading = Reading {
        inner: GzDecoder::new(BufReader::new(std::fs::File::open(input)?)),
        hasher: Sha256::new(),
    };
    let mut magic = vec![0u8; MAGIC.len()];
    reading.exact(&mut magic)?;
    if magic != MAGIC {
        return Err(SnapshotError::Damaged(
            "it is not a Goblins snapshot".into(),
        ));
    }
    let mut summary = Summary::default();
    loop {
        let [kind] = reading.number::<1>()?;
        let length = u32::from_le_bytes(reading.number::<4>()?);
        if length > MAX_PATH_BYTES {
            return Err(SnapshotError::Damaged("a path is too long".into()));
        }
        let mut path = vec![0u8; length as usize];
        reading.exact(&mut path)?;
        let mode = u32::from_le_bytes(reading.number::<4>()?) & 0o700;
        let size = u64::from_le_bytes(reading.number::<8>()?);
        match kind {
            END => break,
            FOLDER | FILE => {}
            _ => {
                return Err(SnapshotError::Damaged(
                    "a record has an unknown kind".into(),
                ));
            }
        }
        let path = String::from_utf8(path)
            .map_err(|_| SnapshotError::Damaged("a path is not text".into()))?;
        let target = staging.join(plain(&path)?);
        match create(&target, kind == FOLDER, mode)? {
            None => summary.folders += 1,
            Some(file) => {
                let mut file = BufWriter::new(file);
                let mut left = size;
                let mut buffer = vec![0u8; 64 * 1024];
                while left > 0 {
                    let chunk = left.min(buffer.len() as u64) as usize;
                    reading.exact(&mut buffer[..chunk])?;
                    file.write_all(&buffer[..chunk])?;
                    left -= chunk as u64;
                }
                file.flush()?;
                summary.files += 1;
                summary.bytes += size;
            }
        }
    }
    let digest = reading.hasher.finalize();
    let mut recorded = [0u8; 32];
    reading
        .inner
        .read_exact(&mut recorded)
        .map_err(|_| SnapshotError::Damaged("its digest is missing".into()))?;
    if recorded[..] != digest[..] {
        return Err(SnapshotError::Damaged("its digest does not match".into()));
    }
    summary.sha256 = hex::encode(digest);
    Ok(summary)
}

pub fn restore(input: &Path, state_dir: &Path) -> Result<Summary> {
    let is_empty = match std::fs::symlink_metadata(state_dir) {
        Ok(found) if found.is_dir() && !found.file_type().is_symlink() => {
            std::fs::read_dir(state_dir)?.next().is_none()
        }
        Ok(_) => false,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(error) => return Err(error.into()),
    };
    if !is_empty {
        return Err(SnapshotError::Refused(
            "a snapshot is restored only into an empty or absent state folder".into(),
        ));
    }
    let name = state_dir
        .file_name()
        .ok_or_else(|| SnapshotError::Refused("the state folder needs a name".into()))?;
    let mut staging_name = name.to_os_string();
    staging_name.push(format!(".restoring-{}", std::process::id()));
    let staging = state_dir.with_file_name(staging_name);
    create(&staging, true, 0o700)?;
    match unpack(input, &staging) {
        Ok(summary) => {
            if state_dir.exists() {
                std::fs::remove_dir(state_dir)?;
            }
            std::fs::rename(&staging, state_dir)?;
            Ok(summary)
        }
        Err(error) => {
            let _ = std::fs::remove_dir_all(&staging);
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::StateStore;
    use std::collections::BTreeMap;

    fn tree(root: &Path) -> BTreeMap<String, (bool, u32, Vec<u8>)> {
        use std::os::unix::fs::PermissionsExt;
        let mut found = BTreeMap::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(folder) = stack.pop() {
            for entry in std::fs::read_dir(&folder).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                let relative = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                if relative.starts_with(DATABASE) {
                    continue;
                }
                let metadata = std::fs::symlink_metadata(&path).unwrap();
                let mode = metadata.permissions().mode() & 0o700;
                if metadata.is_dir() {
                    found.insert(relative, (true, mode, Vec::new()));
                    stack.push(path);
                } else if metadata.is_file() {
                    found.insert(relative, (false, mode, std::fs::read(&path).unwrap()));
                }
            }
        }
        found
    }

    async fn settings(store: &StateStore) -> Vec<(String, String)> {
        store
            .call(|db, _| {
                let mut statement =
                    db.prepare("SELECT key,value FROM owner_settings_v1 ORDER BY key")?;
                let rows = statement
                    .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_restore_equals_its_snapshot() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        std::fs::create_dir(&state).unwrap();
        let store = StateStore::open(state.join(DATABASE)).unwrap();
        store
            .call(|db, _| {
                db.execute(
                    "INSERT INTO owner_settings_v1(key,value,updated_at_ms) VALUES('retention','{\"regenerable_limit_bytes\":5000000000}',1)",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        for (path, bytes) in [
            ("agents/fixture/1.0.0/bin/agent", "#!/bin/sh\n"),
            ("worktrees/shop/task-1/src/main.rs", "fn main() {}\n"),
            ("chats/instance/turn/journal.jsonl", "{}\n"),
            ("caches/shop/cargo-target/debug/app", "rebuilt"),
            ("connection.json", "{}"),
        ] {
            let path = state.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        std::fs::set_permissions(
            state.join("agents/fixture/1.0.0/bin/agent"),
            std::fs::Permissions::from_mode(0o700),
        )
        .unwrap();
        std::fs::create_dir_all(state.join("chats/empty")).unwrap();
        std::fs::write(outside.path().join("secret"), "never copied").unwrap();
        std::os::unix::fs::symlink(outside.path(), state.join("worktrees/shop/task-1/out"))
            .unwrap();
        let file = root.path().join("goblins.snapshot");
        let restored = root.path().join("restored");

        let taken = snapshot(&state, &file).unwrap();
        let back = restore(&file, &restored).unwrap();

        assert_eq!(taken, back);
        let mut expected = tree(&state);
        expected.retain(|path, _| {
            !path.starts_with("caches") && path != "connection.json" && !path.ends_with("/out")
        });
        assert_eq!(tree(&restored), expected);
        assert!(!restored.join("worktrees/shop/task-1/out").exists());
        assert_eq!(tree(&restored)["agents/fixture/1.0.0/bin/agent"].1, 0o700);
        let reopened = StateStore::open(restored.join(DATABASE)).unwrap();
        assert_eq!(settings(&reopened).await, settings(&store).await);
    }

    #[tokio::test]
    async fn a_damaged_snapshot_or_a_used_folder_is_refused_and_nothing_is_left() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        std::fs::create_dir(&state).unwrap();
        drop(StateStore::open(state.join(DATABASE)).unwrap());
        std::fs::write(state.join("notes.txt"), "kept").unwrap();
        let file = root.path().join("goblins.snapshot");
        snapshot(&state, &file).unwrap();
        let mut bytes = std::fs::read(&file).unwrap();
        let damaged = root.path().join("damaged.snapshot");
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        std::fs::write(&damaged, bytes).unwrap();

        let into_used = restore(&file, &state);
        let from_damaged = restore(&damaged, &root.path().join("fresh"));
        let inside = snapshot(&state, &state.join("inside.snapshot"));

        assert!(
            matches!(into_used, Err(SnapshotError::Refused(_))),
            "{into_used:?}"
        );
        assert!(from_damaged.is_err(), "{from_damaged:?}");
        assert!(!root.path().join("fresh").exists());
        assert!(std::fs::read_dir(root.path()).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("restoring")
        }));
        assert!(
            matches!(inside, Err(SnapshotError::Refused(_))),
            "{inside:?}"
        );
    }
}
