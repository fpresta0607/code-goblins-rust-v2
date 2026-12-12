use std::{
    fs::{self, File, TryLockError},
    io::{ErrorKind, Seek},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError, atomic::AtomicUsize},
    time::{Duration, Instant},
};

use anyhow::Result;

use crate::{
    agents::{Fetch, Packing, sha256, tree_digest, unpack_archive},
    controller::{ensure_private_dir, private_dir},
};

pub const PROGRAM: &str = "chrome-headless-shell-linux64/chrome-headless-shell";
pub const PINNED_CHROMIUM: ChromiumRelease = ChromiumRelease {
    version: "159.0.8154.59",
    url: "https://storage.googleapis.com/chrome-for-testing-public/159.0.8154.59/linux64/chrome-headless-shell-linux64.zip",
    archive_sha256: "175781202ddace36fc99c5f7ea3d610bb43a6e0bebe318ac61fd4480b0d3f693",
    install_sha256: "749d6f312ddf577e3e53dd0b687cbbb04bf6ca4273124af9c254698a700bf8ce",
};
const MAX_ARCHIVE: u64 = 200 * 1024 * 1024;
const INSTALL_LIMIT: Duration = Duration::from_secs(600);
const LOCK_FILE: &str = ".lock";

#[derive(Debug, thiserror::Error)]
pub(super) enum Problem {
    #[error("The browser download failed")]
    Download,
    #[error("The browser archive could not be unpacked")]
    Unpack,
    #[error("The browser archive has no headless shell")]
    NoShell,
    #[error("The browser folder must be private to your account")]
    FolderNotPrivate,
    #[error("The browser files could not be read")]
    Unreadable,
    #[error("The browser could not be installed")]
    Other,
}

#[derive(PartialEq, Eq)]
struct Stamp {
    path: PathBuf,
    kind: u32,
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

fn stamps(folder: &Path) -> std::io::Result<Vec<Stamp>> {
    fn visit(folder: &Path, stamps: &mut Vec<Stamp>) -> std::io::Result<()> {
        let mut entries = fs::read_dir(folder)?.collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path)?;
            stamps.push(Stamp {
                kind: metadata.mode(),
                device: metadata.dev(),
                inode: metadata.ino(),
                size: metadata.size(),
                modified: (metadata.mtime(), metadata.mtime_nsec()),
                changed: (metadata.ctime(), metadata.ctime_nsec()),
                path: path.clone(),
            });
            if metadata.is_dir() {
                visit(&path, stamps)?;
            }
        }
        Ok(())
    }
    let metadata = fs::symlink_metadata(folder)?;
    let mut found = vec![Stamp {
        kind: metadata.mode(),
        device: metadata.dev(),
        inode: metadata.ino(),
        size: metadata.size(),
        modified: (metadata.mtime(), metadata.mtime_nsec()),
        changed: (metadata.ctime(), metadata.ctime_nsec()),
        path: folder.to_owned(),
    }];
    visit(folder, &mut found)?;
    Ok(found)
}

#[derive(Clone, Copy)]
pub struct ChromiumRelease {
    pub version: &'static str,
    pub url: &'static str,
    pub archive_sha256: &'static str,
    pub install_sha256: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallStatus {
    Missing,
    Installing,
    Ready,
    DigestMismatch,
    SandboxUnavailable,
    Failed(String),
}

impl InstallStatus {
    pub fn detail(&self) -> &str {
        match self {
            Self::Missing => "Install the pinned browser in Setup",
            Self::Installing => "Installing the pinned browser",
            Self::Ready => "The pinned browser and its sandbox are ready",
            Self::DigestMismatch => "The browser digest does not match the pinned release",
            Self::SandboxUnavailable if cfg!(all(target_os = "linux", target_arch = "x86_64")) => {
                "Browser previews are unavailable without a working Bubblewrap sandbox"
            }
            Self::SandboxUnavailable => "Browser previews are unavailable on this platform",
            Self::Failed(reason) => reason,
        }
    }
}

fn missing_or_odd(path: &Path) -> Result<Option<InstallStatus>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => Ok(None),
        Ok(_) => Ok(Some(InstallStatus::DigestMismatch)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Some(InstallStatus::Missing)),
        Err(_) => Err(Problem::Unreadable.into()),
    }
}

struct InstallLock(File);

impl InstallLock {
    fn acquire(root: &Path) -> Result<Self, TryLockError> {
        let file = File::create(root.join(LOCK_FILE)).map_err(TryLockError::Error)?;
        file.try_lock()?;
        Ok(Self(file))
    }
}

impl Drop for InstallLock {
    fn drop(&mut self) {
        if let Err(error) = self.0.unlock() {
            eprintln!("release browser install lock: {error}");
        }
    }
}

pub(super) struct Install {
    pub(super) root: PathBuf,
    pub(super) release: ChromiumRelease,
    fetch: Arc<dyn Fetch>,
    verified: Arc<Mutex<Option<Vec<Stamp>>>>,
    pub(super) digest_runs: Arc<AtomicUsize>,
}

impl Install {
    pub(super) fn new(root: &Path, release: ChromiumRelease, fetch: Arc<dyn Fetch>) -> Self {
        Self {
            root: root.join("browser"),
            release,
            fetch,
            verified: Arc::default(),
            digest_runs: Arc::default(),
        }
    }

    pub(super) fn folder(&self) -> PathBuf {
        self.root.join(self.release.version)
    }

    pub(super) async fn verify(&self, lifecycle: &super::Lifecycle) -> Result<InstallStatus> {
        let root = self.root.clone();
        let folder = self.folder();
        let expected = self.release.install_sha256;
        let verified = self.verified.clone();
        let digest_runs = self.digest_runs.clone();
        let shutdown = lifecycle.shutdown.clone();
        lifecycle
            .tasks
            .spawn_blocking(move || {
                if let Some(status) = missing_or_odd(&root)? {
                    return Ok(status);
                }
                if ensure_private_dir(&root).is_err() {
                    return Ok(InstallStatus::Failed(Problem::FolderNotPrivate.to_string()));
                }
                if let Some(status) = missing_or_odd(&folder)? {
                    return Ok(status);
                }
                let current = stamps(&folder).map_err(|_| Problem::Unreadable)?;
                let mut verified = verified.lock().unwrap_or_else(PoisonError::into_inner);
                if verified.as_ref() == Some(&current) {
                    return Ok(InstallStatus::Ready);
                }
                *verified = None;
                digest_runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let digest = tree_digest(&folder, &shutdown).map_err(|_| Problem::Unreadable)?;
                if digest == expected && folder.join(PROGRAM).is_file() {
                    *verified = Some(current);
                    Ok(InstallStatus::Ready)
                } else {
                    Ok(InstallStatus::DigestMismatch)
                }
            })
            .await?
    }

    pub(super) async fn download(&self, lifecycle: &super::Lifecycle) -> Result<InstallStatus> {
        private_dir(&self.root).map_err(|_| Problem::FolderNotPrivate)?;
        let lock = match InstallLock::acquire(&self.root) {
            Ok(lock) => lock,
            Err(TryLockError::WouldBlock) => return Ok(InstallStatus::Installing),
            Err(TryLockError::Error(_)) => return Err(Problem::Other.into()),
        };
        let staging = tempfile::tempdir_in(&self.root).map_err(|_| Problem::Other)?;
        let archive = staging.path().join("download.zip");
        tokio::select! {
            () = lifecycle.shutdown.cancelled() => return Err(Problem::Download.into()),
            result = self.fetch.fetch(self.release.url, &archive, MAX_ARCHIVE) => result.map_err(|_| Problem::Download)?,
        }
        let destination = self.folder();
        let release = self.release;
        let digest_runs = self.digest_runs.clone();
        let shutdown = lifecycle.shutdown.clone();
        lifecycle
            .tasks
            .spawn_blocking(move || {
                let _install_lock = lock;
                let mut archive = File::open(archive).map_err(|_| Problem::Other)?;
                if sha256(&mut archive, &shutdown).map_err(|_| Problem::Other)?
                    != release.archive_sha256
                {
                    return Ok(InstallStatus::DigestMismatch);
                }
                archive.rewind().map_err(|_| Problem::Other)?;
                let unpacked = staging.path().join("unpacked");
                private_dir(&unpacked).map_err(|_| Problem::Other)?;
                unpack_archive(
                    Packing::Zip,
                    archive,
                    &unpacked,
                    Instant::now() + INSTALL_LIMIT,
                    shutdown.clone(),
                )
                .map_err(|_| Problem::Unpack)?;
                digest_runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if tree_digest(&unpacked, &shutdown).map_err(|_| Problem::Unreadable)?
                    != release.install_sha256
                {
                    return Ok(InstallStatus::DigestMismatch);
                }
                if !unpacked.join(PROGRAM).is_file() {
                    return Err(Problem::NoShell.into());
                }
                match fs::rename(&destination, staging.path().join("previous")) {
                    Ok(()) => {}
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Err(_) => return Err(Problem::Other.into()),
                }
                fs::rename(unpacked, destination).map_err(|_| Problem::Other)?;
                Ok::<_, anyhow::Error>(InstallStatus::Ready)
            })
            .await?
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::agents::HttpsFetch;
    use std::sync::atomic::Ordering;

    #[test]
    fn an_inherited_descriptor_cannot_keep_a_finished_install_locked() {
        let root = tempfile::tempdir().unwrap();
        let owner = InstallLock::acquire(root.path()).unwrap();
        let inherited = owner.0.try_clone().unwrap();
        let next = File::open(root.path().join(LOCK_FILE)).unwrap();
        assert!(matches!(next.try_lock(), Err(TryLockError::WouldBlock)));

        drop(owner);
        let acquired = next.try_lock();
        drop(inherited);

        acquired.unwrap();
    }

    fn installed() -> (tempfile::TempDir, Install, PathBuf) {
        let state = tempfile::tempdir().unwrap();
        private_dir(&state.path().join("browser")).unwrap();
        let folder = state.path().join("browser").join("fixture");
        let program = folder.join(PROGRAM);
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::copy("/usr/bin/dash", &program).unwrap();
        let release = ChromiumRelease {
            version: "fixture",
            url: "https://example.invalid/chromium.zip",
            archive_sha256: "",
            install_sha256: tree_digest(&folder, &Default::default()).unwrap().leak(),
        };
        let install = Install::new(state.path(), release, Arc::new(HttpsFetch));
        (state, install, program)
    }

    #[tokio::test]
    async fn a_verified_install_is_hashed_once_and_again_only_after_a_file_changes() {
        let (_state, install, program) = installed();
        let lifecycle = Default::default();
        let original = fs::read(&program).unwrap();
        let mut changed = original.clone();
        let last = changed.len() - 1;
        changed[last] ^= 1;

        let first = install.verify(&lifecycle).await.unwrap();
        let second = install.verify(&lifecycle).await.unwrap();
        let hashed_for_two_readings = install.digest_runs.load(Ordering::Relaxed);
        fs::write(&program, &changed).unwrap();
        let after_change = install.verify(&lifecycle).await.unwrap();
        fs::write(&program, &original).unwrap();
        let after_restore = install.verify(&lifecycle).await.unwrap();

        assert_eq!(
            (first, second),
            (InstallStatus::Ready, InstallStatus::Ready)
        );
        assert_eq!(hashed_for_two_readings, 1);
        assert_eq!(after_change, InstallStatus::DigestMismatch);
        assert_eq!(after_restore, InstallStatus::Ready);
        assert_eq!(install.digest_runs.load(Ordering::Relaxed), 3);
    }
}
