use super::{
    ARCHIVE, DATABASE, HELD, IDENTITY, Inventory, Manifest, SIDECARS, copy_measured,
    inventory::TREES, is_plain_name, verify,
};
use crate::{
    controller::{Held, LOCK_FILE, StateLock, ensure_private_dir, private_dir, write_json},
    state,
};
use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::{
    ffi::CString,
    fs::File,
    io::ErrorKind,
    os::unix::{ffi::OsStrExt, fs::DirBuilderExt},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const PENDING: &str = "restore-pending.json";
const CONNECTION: &str = "connection.json";

#[derive(Debug, Clone, Serialize)]
pub struct Restored {
    pub state_dir: PathBuf,
    pub previous: Option<PathBuf>,
    pub manifest: Manifest,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pending {
    staging: String,
    kept: String,
    staged_sha256: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Installation {
    Same,
    Clone,
}

pub fn restore(backup: &Path, state_dir: &Path) -> Result<Restored> {
    restore_as(backup, state_dir, Installation::Same)
}

pub fn clone(backup: &Path, state_dir: &Path) -> Result<Restored> {
    restore_as(backup, state_dir, Installation::Clone)
}

fn restore_as(backup: &Path, state_dir: &Path, installation: Installation) -> Result<Restored> {
    let manifest = verify(backup)?;
    let backup = backup.canonicalize()?;
    let (parent, name) = target(state_dir)?;
    let state_dir = parent.join(&name);
    ensure!(
        !backup.starts_with(&state_dir),
        "the backup is inside the state directory it would replace; move it out, then run the restore again"
    );
    let replaces = match std::fs::symlink_metadata(&state_dir) {
        Ok(_) => true,
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(error) => return Err(error.into()),
    };
    let _engine_is_stopped = if replaces {
        ensure_private_dir(&state_dir)?;
        state::preflight(&state_dir.join(DATABASE))?;
        super::check_archive_versions(&state_dir)?;
        let held = lock(&state_dir)?;
        if let Some(entry) = crate::housekeeping::mounted_in(&state_dir)? {
            anyhow::bail!(
                "{entry} in the state directory is mounted from elsewhere, so it could not move with the rest; unmount it, then run the restore again"
            );
        }
        finish_interrupted_restore(&state_dir)?;
        Some(held)
    } else {
        std::fs::create_dir_all(&parent)?;
        None
    };
    let staging = parent.join(format!("{name}.restoring-{}", Uuid::new_v4().simple()));
    let kept = parent.join(format!("{name}.before-restore-{}", state::now_ms()));
    ensure!(
        std::fs::symlink_metadata(&kept).is_err(),
        "{} already exists; run the restore again",
        kept.display()
    );
    std::fs::DirBuilder::new().mode(0o700).create(&staging)?;
    let swapped = stage(&backup, &manifest, &staging, &state_dir, installation).and_then(
        |restored_state_lock| {
            if replaces {
                write_json(
                    &staging.join(PENDING),
                    &Pending {
                        staging: file_name(&staging)?,
                        kept: file_name(&kept)?,
                        staged_sha256: staged_hash(&staging)?,
                    },
                )?;
            }
            swap(&staging, &state_dir, replaces)?;
            Ok(restored_state_lock)
        },
    );
    let _restored_state_lock = match swapped {
        Ok(lock) => lock,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(error);
        }
    };
    File::open(&parent)?.sync_all()?;
    finish_interrupted_restore(&state_dir)?;
    Ok(Restored {
        state_dir,
        previous: replaces.then_some(kept),
        manifest,
    })
}

pub fn finish_interrupted_restore(state_dir: &Path) -> Result<()> {
    let marker = state_dir.join(PENDING);
    let Some(bytes) = super::read_plain(&marker, super::MAX_SMALL_FILE)? else {
        return Ok(());
    };
    let pending: Pending =
        serde_json::from_slice(&bytes).context("the record of an unfinished restore is damaged")?;
    let parent = state_dir
        .parent()
        .context("the state directory has no parent")?;
    let name = file_name(state_dir)?;
    ensure!(
        is_plain_name(&pending.staging)
            && is_plain_name(&pending.kept)
            && pending.staging.starts_with(&format!("{name}.restoring-"))
            && pending.kept.starts_with(&format!("{name}.before-restore-")),
        "the record of an unfinished restore names a path outside the state directory's folder"
    );
    let (staging, kept) = (parent.join(&pending.staging), parent.join(&pending.kept));
    let is_replaced_state = |path: &Path| {
        path != state_dir && std::fs::symlink_metadata(path).is_ok_and(|found| found.is_dir())
    };
    ensure!(
        is_replaced_state(&staging) != is_replaced_state(&kept),
        "the previous state of the interrupted restore is missing or ambiguous"
    );
    ensure!(
        staged_hash(state_dir)? == pending.staged_sha256,
        "the interrupted restore no longer matches its staged inventory"
    );
    if is_replaced_state(&staging) {
        carry_over(&staging, state_dir)?;
        rename_with(&staging, &kept, false)?;
    } else if is_replaced_state(&kept) {
        carry_over(&kept, state_dir)?;
    }
    std::fs::remove_file(&marker)?;
    File::open(state_dir)?.sync_all()?;
    File::open(parent)?.sync_all()?;
    Ok(())
}

fn staged_hash(state_dir: &Path) -> Result<String> {
    let inventory = Inventory::scan(state_dir)?;
    let mut files = vec![super::entry(state_dir, DATABASE)?];
    for path in inventory.paths() {
        files.push(super::entry(state_dir, path)?);
    }
    use sha2::{Digest, Sha256};
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&(
        files,
        inventory.folders,
    ))?)))
}

fn target(state_dir: &Path) -> Result<(PathBuf, String)> {
    let name = state_dir
        .file_name()
        .and_then(|name| name.to_str())
        .context("name the state directory to restore")?
        .to_owned();
    let parent = match state_dir.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_owned(),
        _ => PathBuf::from("."),
    };
    let parent = match parent.canonicalize() {
        Ok(parent) => parent,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            ensure!(
                parent.is_absolute(),
                "name the state directory to restore by its full path"
            );
            parent
        }
        Err(error) => return Err(error.into()),
    };
    Ok((parent, name))
}

fn lock(state_dir: &Path) -> Result<StateLock> {
    StateLock::take(state_dir).map_err(|error| {
        if error.is::<Held>() {
            anyhow::anyhow!(
                "an engine is running on this state directory; stop it, then run the restore again"
            )
        } else {
            error
        }
    })
}

fn stage(
    backup: &Path,
    manifest: &Manifest,
    staging: &Path,
    state_dir: &Path,
    installation: Installation,
) -> Result<StateLock> {
    for folder in &manifest.folders {
        private_dir(&staging.join(folder))?;
    }
    for entry in &manifest.files {
        let copied = copy_measured(backup, &entry.path, &staging.join(&entry.path))?;
        ensure!(
            copied == Some((entry.bytes, entry.sha256.clone())),
            "the backup's {} changed while it was being restored; the state directory was left as it was",
            entry.path
        );
    }
    state::migrate_at(&staging.join(DATABASE)).context(
        "the restored database could not be opened; the state directory was left as it was",
    )?;
    withdraw_access(&staging.join(DATABASE), state_dir)?;
    if installation == Installation::Clone {
        become_a_clone(staging)?;
    }
    let lock = StateLock::take(staging)?;
    File::open(staging.join(DATABASE))?.sync_all()?;
    for folder in manifest.folders.iter().rev() {
        File::open(staging.join(folder))?.sync_all()?;
    }
    File::open(staging)?.sync_all()?;
    Ok(lock)
}

fn withdraw_access(database: &Path, state_dir: &Path) -> Result<()> {
    let database = Connection::open(database)?;
    database.execute_batch("BEGIN")?;
    for table in ["harness_turns", "harness_takeovers"] {
        let mut statement = database.prepare(&format!(
            "SELECT rowid,json_extract(stored,'$.directory') FROM {table} WHERE json_type(stored,'$.directory')='text'"
        ))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let original = PathBuf::from(row.get::<_, String>(1)?);
            let mut parts = original.iter().rev();
            let turn = parts.next().context("missing turn directory")?;
            let instance = parts.next().context("missing chat directory")?;
            ensure!(
                parts.next().is_some_and(|root| root == "chats")
                    && instance != ".."
                    && turn != "..",
                "invalid chat directory in the backup"
            );
            let target = state_dir.join("chats").join(instance).join(turn);
            if original != target {
                database.execute(&format!("UPDATE {table} SET stored=json_set(stored,'$.directory',?1,'$.session_request.argv[2]',?2) WHERE rowid=?3"),
                    rusqlite::params![target.to_str().context("invalid chat path")?, target.join("launch.json").to_str(), row.get::<_,i64>(0)?])?;
            }
        }
    }
    database.execute_batch(
        "UPDATE mobile_devices_v1
            SET status='revoked',pair_hash=NULL,pair_selector=NULL,token_hash=NULL,key_hash=NULL,
                push_subscription=NULL;
         DELETE FROM full_access_grants_v2;
         UPDATE trusted_workers_v1 SET enabled=0;
         UPDATE worker_enrollments_v1 SET code_hash=NULL;
         UPDATE worker_leases_v1 SET state='uncertain' WHERE state IN ('reserved','dispatched');
         COMMIT;",
    )?;
    database.close().map_err(|(_, error)| error)?;
    Ok(())
}

fn become_a_clone(staging: &Path) -> Result<()> {
    write_json(&staging.join(IDENTITY), &Uuid::new_v4().to_string())?;
    let database = Connection::open(staging.join(DATABASE))?;
    database.execute_batch(
        "BEGIN;
         UPDATE orchestration_meta_v1 SET namespace=lower(hex(randomblob(32)));
         DELETE FROM orchestration_cache_digests_v1;
         UPDATE semantic_namespace_v1 SET namespace=lower(hex(randomblob(32)));
         DELETE FROM semantic_chunks_v1;
         DELETE FROM semantic_manifest_v1;
         DELETE FROM redis_indexes_v1;
         DELETE FROM chat_bridges_v1;
         DELETE FROM phone_listener_v1;
         COMMIT;",
    )?;
    database.close().map_err(|(_, error)| error)?;
    Ok(())
}

fn swap(staging: &Path, state_dir: &Path, replaces: bool) -> Result<()> {
    rename_with(staging, state_dir, replaces).with_context(|| {
        format!(
            "could not swap the restored state into place at {}; the state directory was left as it was",
            state_dir.display()
        )
    })
}

fn carry_over(replaced: &Path, state_dir: &Path) -> Result<()> {
    for entry in std::fs::read_dir(replaced)? {
        let name = entry?.file_name();
        let text = name.to_string_lossy();
        let stays = HELD.contains(&text.as_ref())
            || TREES.contains(&text.as_ref())
            || SIDECARS.contains(&text.as_ref())
            || [LOCK_FILE, CONNECTION, PENDING, ARCHIVE].contains(&text.as_ref())
            || text.starts_with(".write-");
        let destination = state_dir.join(&name);
        if !stays && std::fs::symlink_metadata(&destination).is_err() {
            std::fs::rename(replaced.join(&name), destination)?;
        }
    }
    File::open(replaced)?.sync_all()?;
    Ok(())
}

fn file_name(path: &Path) -> Result<String> {
    Ok(path
        .file_name()
        .and_then(|name| name.to_str())
        .context("a restore needs a UTF-8 state directory name")?
        .to_owned())
}

fn rename_with(from: &Path, to: &Path, exchange: bool) -> std::io::Result<()> {
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    rename_once(&from, &to, exchange)
}

#[cfg(target_os = "linux")]
fn rename_once(from: &CString, to: &CString, exchange: bool) -> std::io::Result<()> {
    let flags = if exchange {
        libc::RENAME_EXCHANGE
    } else {
        libc::RENAME_NOREPLACE
    };
    // SAFETY: both paths are NUL-terminated strings that outlive the call.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            flags,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(target_os = "macos")]
fn rename_once(from: &CString, to: &CString, exchange: bool) -> std::io::Result<()> {
    let flags = if exchange {
        libc::RENAME_SWAP
    } else {
        libc::RENAME_EXCL
    };
    // SAFETY: both paths are NUL-terminated strings that outlive the call.
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), flags) };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn rename_once(_: &CString, _: &CString, _: bool) -> std::io::Result<()> {
    Err(std::io::Error::new(
        ErrorKind::Unsupported,
        "this system cannot swap two directories in one step",
    ))
}
