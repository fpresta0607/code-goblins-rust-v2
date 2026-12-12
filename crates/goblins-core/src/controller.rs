//! Private local state and the exclusive owner of an execution environment.

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub struct Controller {
    pub state_dir: PathBuf,
    pub installation_id: String,
    _lock: StateLock,
}

pub struct StateLock(File);

#[derive(Debug, thiserror::Error)]
#[error("another Goblins controller owns this state directory: {0}")]
pub struct Held(#[source] std::io::Error);

impl Drop for StateLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            // A concurrent subprocess fork can temporarily inherit the open
            // file description before CLOEXEC closes it. Explicitly release
            // this controller's ownership instead of waiting for that child.
            // SAFETY: the descriptor is valid until its File field is dropped.
            unsafe {
                libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
            }
        }
    }
}

impl StateLock {
    pub fn take(state_dir: &Path) -> Result<Self> {
        let lock = private_file(&state_dir.join(LOCK_FILE), false)?;
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            // SAFETY: the descriptor remains open for the lifetime of Controller.
            let rc = unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                return Err(Held(std::io::Error::last_os_error()).into());
            }
        }
        Ok(Self(lock))
    }

    pub fn is_free(state_dir: &Path) -> Result<bool> {
        match Self::take(state_dir) {
            Ok(_lock) => Ok(true),
            Err(error) if error.downcast_ref::<Held>().is_some() => Ok(false),
            Err(error) => Err(error),
        }
    }
}

pub const LOCK_FILE: &str = "controller.lock";

impl Controller {
    pub fn open(path: &Path) -> Result<Self> {
        ensure!(cfg!(unix), "run Goblins in Linux, macOS, or Windows WSL2");
        private_dir(path)?;
        let state_dir = path.canonicalize()?;
        crate::state::preflight(&state_dir.join(crate::backup::DATABASE))?;
        crate::backup::check_archive_versions(&state_dir)?;
        let lock = StateLock::take(&state_dir)?;
        crate::backup::finish_interrupted_restore(&state_dir)?;
        let identity_path = state_dir.join("installation.json");
        let installation_id = if identity_path.exists() {
            let value: String = serde_json::from_slice(&std::fs::read(&identity_path)?)?;
            Uuid::parse_str(&value).context("invalid installation identity")?;
            value
        } else {
            let value = Uuid::new_v4().to_string();
            write_json(&identity_path, &value)?;
            value
        };
        Ok(Self {
            state_dir,
            installation_id,
            _lock: lock,
        })
    }
}

pub fn private_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        if !path.exists() {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(path)?;
        }
    }
    ensure_private_dir(path)
}

pub fn ensure_private_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let metadata = std::fs::symlink_metadata(path)?;
        ensure!(
            metadata.is_dir() && !metadata.file_type().is_symlink(),
            "state path must be a real directory"
        );
        // SAFETY: geteuid has no parameters and returns the effective user ID.
        ensure!(
            metadata.uid() == unsafe { libc::geteuid() },
            "state directory belongs to another user"
        );
        ensure!(
            metadata.permissions().mode() & 0o077 == 0,
            "state directory must be private (0700): {}",
            path.display()
        );
    }
    #[cfg(not(unix))]
    anyhow::bail!(
        "private state requires Linux, macOS, or WSL2: {}",
        path.display()
    );
    Ok(())
}

fn private_file(path: &Path, create_new: bool) -> Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).create_new(create_new);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    options
        .open(path)
        .with_context(|| format!("open private file {}", path.display()))
}

pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    write_private(path, &bytes)
}

pub fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().context("private file needs a parent")?;
    let temporary = parent.join(format!(".write-{}", Uuid::new_v4()));
    let result = (|| {
        let mut file = private_file(&temporary, true)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)?;
        File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

/// Resolve argv[0] locally so Herdr cannot interpret it as a template name.
pub fn executable_path(program: &Path, cwd: &Path) -> Result<PathBuf> {
    let candidate = if program.is_absolute() {
        program.to_path_buf()
    } else if program.components().count() > 1 {
        cwd.join(program)
    } else {
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|directory| directory.join(program))
            .find(|path| is_executable(path))
            .with_context(|| format!("executable {} is not on PATH", program.display()))?
    };
    let path = candidate
        .canonicalize()
        .with_context(|| format!("resolve executable {}", candidate.display()))?;
    ensure!(
        is_executable(&path),
        "program is not an executable file: {}",
        path.display()
    );
    Ok(path)
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_state_lock_reports_whether_an_engine_still_holds_it() {
        let directory = tempfile::tempdir().unwrap();

        let before = StateLock::is_free(directory.path()).unwrap();
        let held = StateLock::take(directory.path()).unwrap();
        let during = StateLock::is_free(directory.path()).unwrap();
        drop(held);
        let after = StateLock::is_free(directory.path()).unwrap();

        assert_eq!((before, during, after), (true, false, true));
    }
}
