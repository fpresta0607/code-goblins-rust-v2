use std::{
    fs::{self, File},
    io::{ErrorKind, Seek},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};

use crate::{
    agents::{AgentError, Fetch, Packing, sha256, tree_digest, unpack_archive},
    controller::private_dir,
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
            Self::SandboxUnavailable => {
                "The browser sandbox is unavailable. It needs working Bubblewrap and pasta"
            }
            Self::Failed(reason) => reason,
        }
    }
}

pub(super) struct Install {
    pub(super) root: PathBuf,
    pub(super) release: ChromiumRelease,
    fetch: Arc<dyn Fetch>,
}

impl Install {
    pub(super) fn new(root: &Path, release: ChromiumRelease, fetch: Arc<dyn Fetch>) -> Self {
        Self {
            root: root.join("browser"),
            release,
            fetch,
        }
    }

    pub(super) fn folder(&self) -> PathBuf {
        self.root.join(self.release.version)
    }

    pub(super) async fn verify(&self) -> Result<InstallStatus> {
        let root = self.root.clone();
        let folder = self.folder();
        let expected = self.release.install_sha256;
        tokio::task::spawn_blocking(move || {
            for path in [&root, &folder] {
                match fs::symlink_metadata(path) {
                    Ok(metadata) if metadata.is_dir() => {}
                    Ok(_) => return Ok(InstallStatus::DigestMismatch),
                    Err(error) if error.kind() == ErrorKind::NotFound => {
                        return Ok(InstallStatus::Missing);
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            if tree_digest(&folder)? == expected && folder.join(PROGRAM).is_file() {
                Ok(InstallStatus::Ready)
            } else {
                Ok(InstallStatus::DigestMismatch)
            }
        })
        .await?
    }

    pub(super) async fn download(&self) -> Result<InstallStatus> {
        private_dir(&self.root)?;
        let staging = tempfile::tempdir_in(&self.root)?;
        let archive = staging.path().join("download.zip");
        self.fetch
            .fetch(self.release.url, &archive, MAX_ARCHIVE)
            .await
            .context("The browser download failed")?;
        let destination = self.folder();
        let release = self.release;
        tokio::task::spawn_blocking(move || {
            let mut archive = File::open(archive)?;
            if sha256(&mut archive)? != release.archive_sha256 {
                return Ok(InstallStatus::DigestMismatch);
            }
            archive.rewind()?;
            let unpacked = staging.path().join("unpacked");
            private_dir(&unpacked)?;
            unpack_archive(
                Packing::Zip,
                archive,
                &unpacked,
                Instant::now() + INSTALL_LIMIT,
            )
            .map_err(|error| match error {
                AgentError::Install(reason) => anyhow::Error::msg(reason),
                error => error.into(),
            })?;
            if tree_digest(&unpacked)? != release.install_sha256 {
                return Ok(InstallStatus::DigestMismatch);
            }
            ensure!(
                unpacked.join(PROGRAM).is_file(),
                "The browser archive has no headless shell"
            );
            match fs::rename(&destination, staging.path().join("previous")) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
            fs::rename(unpacked, destination)?;
            Ok(InstallStatus::Ready)
        })
        .await?
    }
}
