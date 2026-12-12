use crate::setup::{
    Dependency, Prepared, Step, should_offer_browser_install, version_of, without_a_terminal,
};
use anyhow::Result;
use goblins_core::{
    agents::{Fetch, HttpsFetch, unpack_tar_gz},
    browser::{Chromium, InstallStatus},
    herdr::PINNED_VERSION,
    state::StateError,
    updates::Kind,
};
use std::{
    collections::HashMap,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

pub const PARTS: &str = "parts";
pub const OPEN_AGAIN: &str = "open_again";
pub const UPDATE_HERDR_CORE: &str = "herdr_core";
pub const HERDR_CORE_URL: &str =
    "https://releases.herdr.dev/core/0.1.23/herdr-core-linux-x86_64.tar.gz";
pub const HERDR_CORE_SHA256: &str =
    "c2779a183d8dae5183e08a3492b7fcb24e95d5da26386428365a884a9c02066d";
pub const NO_PINNED_HERDR_CORE: &str = "Goblins has no pinned Herdr Core with a published checksum for this system: update Code Goblins, then open it again";
const DOWNLOAD_LIMIT: u64 = 1024 * 1024 * 1024;
const DOWNLOAD_TIME: Duration = Duration::from_secs(900);
const UNPACK_TIME: Duration = Duration::from_secs(300);
const APP_FOLDER: &str = "code-goblins-v2";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pinned {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub program: PathBuf,
}

impl Pinned {
    pub fn herdr_core() -> Option<Self> {
        cfg!(all(target_os = "linux", target_arch = "x86_64")).then(|| Self {
            version: PINNED_VERSION.to_owned(),
            url: HERDR_CORE_URL.to_owned(),
            sha256: HERDR_CORE_SHA256.to_owned(),
            program: PathBuf::from("herdr-core"),
        })
    }
}

type PressResults = HashMap<(String, Option<Kind>), Prepared>;

#[derive(Clone)]
pub struct Parts {
    pub folder: PathBuf,
    pub herdr_core: Option<Pinned>,
    pub fetch: Arc<dyn Fetch>,
    pressed: Arc<tokio::sync::Mutex<PressResults>>,
}

impl std::fmt::Debug for Parts {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Parts")
            .field("folder", &self.folder)
            .field("herdr_core", &self.herdr_core)
            .finish_non_exhaustive()
    }
}

fn private_folder(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn executable(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn removed(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn sha256(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut context = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(hex::encode(context.finish()));
        }
        context.update(&buffer[..read]);
    }
}

fn operation(operation_id: &str) -> Result<()> {
    let is_valid = !operation_id.is_empty()
        && operation_id.len() <= 96
        && operation_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte));
    if is_valid {
        Ok(())
    } else {
        Err(StateError::InvalidInput(
            "operation IDs are 1-96 letters, digits, hyphens, underscores or dots".into(),
        )
        .into())
    }
}

impl Parts {
    pub fn new(folder: PathBuf, herdr_core: Option<Pinned>, fetch: Arc<dyn Fetch>) -> Self {
        Self {
            folder,
            herdr_core,
            fetch,
            pressed: Arc::default(),
        }
    }

    pub fn running() -> Self {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let data = if cfg!(target_os = "macos") {
            home.join("Library/Application Support")
        } else {
            home.join(".local/share")
        };
        Self::new(
            data.join(APP_FOLDER),
            Pinned::herdr_core(),
            Arc::new(HttpsFetch),
        )
    }

    pub(super) async fn inspect(&self, mut core: Dependency) -> Dependency {
        if let Some(pinned) = &self.herdr_core {
            let program = self
                .folder
                .join("herdr-core")
                .join(&pinned.version)
                .join(&pinned.program);
            if program.is_file() {
                core.installed = version_of(&program).await;
            }
        }
        core
    }

    fn core_download(&self, core: &Dependency) -> Option<&Pinned> {
        self.herdr_core.as_ref().filter(|pinned| {
            (!core.found || core.is_current == Some(false))
                && core.installed.as_deref() != Some(pinned.version.as_str())
        })
    }

    pub(super) fn plan(&self, core: &Dependency, browser: &InstallStatus) -> Vec<Step> {
        let mut steps = Vec::new();
        let needs_core = self.core_download(core).is_some();
        let download = match (needs_core, should_offer_browser_install(browser)) {
            (true, true) => Some((
                "Install Herdr Core and the browser",
                vec![core.id, "browser"],
            )),
            (true, false) if core.found => Some(("Update Herdr Core", vec![core.id])),
            (true, false) => Some(("Install Herdr Core", vec![core.id])),
            (false, true) => Some(("Install the browser", vec!["browser"])),
            (false, false) => None,
        };
        if let Some((title, prepares)) = download {
            steps.push(Step {
                id: PARTS,
                title: title.into(),
                prepares,
                needs_administrator: false,
                by_hand: None,
            });
        }
        if !needs_core && (!core.found || core.is_current == Some(false)) {
            let (id, title, detail) = if self.herdr_core.is_some() {
                (
                    OPEN_AGAIN,
                    "Open Code Goblins again",
                    "Herdr Core is installed in Goblins's own folder; close Code Goblins and open it again to use it",
                )
            } else {
                (UPDATE_HERDR_CORE, "Update Herdr Core", NO_PINNED_HERDR_CORE)
            };
            steps.push(Step {
                id,
                title: title.into(),
                prepares: vec![core.id],
                needs_administrator: false,
                by_hand: Some(detail.into()),
            });
        }
        steps
    }

    pub async fn press(
        &self,
        operation_id: &str,
        herdr: Dependency,
        chromium: &Chromium,
    ) -> Result<Prepared> {
        self.press_selected(operation_id, herdr, chromium, None)
            .await
    }

    pub async fn press_selected(
        &self,
        operation_id: &str,
        herdr: Dependency,
        chromium: &Chromium,
        selected: Option<Kind>,
    ) -> Result<Prepared> {
        operation(operation_id)?;
        let key = (operation_id.to_owned(), selected);
        let mut pressed = self.pressed.lock().await;
        if let Some(recorded) = pressed.get(&key) {
            return Ok(recorded.clone());
        }
        let core = self.inspect(herdr).await;
        let download = self
            .core_download(&core)
            .filter(|_| selected.is_none_or(|kind| kind == Kind::TerminalService));
        let needs_browser = selected.is_none_or(|kind| kind == Kind::Browser)
            && should_offer_browser_install(&chromium.status().await);
        if download.is_none() && !needs_browser {
            return Err(StateError::Conflict(
                "neither Herdr Core nor the browser is missing or out of date with a pinned download on this machine".into(),
            )
            .into());
        }
        let mut prepared = Prepared::Installed;
        if let Some(pinned) = download
            && let Err(reason) = self.install(operation_id, pinned).await
        {
            prepared = Prepared::Failed {
                reason: format!("Herdr Core was not installed: {reason}"),
            };
        }
        if prepared == Prepared::Installed && needs_browser {
            let status = chromium.install().await;
            if status != InstallStatus::Ready {
                prepared = Prepared::Failed {
                    reason: status.detail().to_owned(),
                };
            }
        }
        pressed.insert(key, prepared.clone());
        Ok(prepared)
    }

    async fn install(
        &self,
        operation_id: &str,
        pinned: &Pinned,
    ) -> std::result::Result<(), String> {
        let root = self.folder.join("herdr-core");
        let stage = root.join(format!(".stage-{operation_id}"));
        let prepared = removed(&stage)
            .and_then(|()| private_folder(&root))
            .and_then(|()| private_folder(&stage));
        if let Err(error) = prepared {
            let _ = removed(&stage);
            return Err(format!("its folder could not be prepared: {error}"));
        }
        let outcome = self.staged(&root, &stage, pinned).await;
        let _ = removed(&stage);
        outcome
    }

    async fn staged(
        &self,
        root: &Path,
        stage: &Path,
        pinned: &Pinned,
    ) -> std::result::Result<(), String> {
        let download = stage.join("download.tar.gz");
        let fetched = tokio::time::timeout(
            DOWNLOAD_TIME,
            self.fetch.fetch(&pinned.url, &download, DOWNLOAD_LIMIT),
        )
        .await;
        match fetched {
            Ok(Ok(())) => {}
            Ok(Err(error)) => return Err(format!("the download failed: {error:#}")),
            Err(_) => return Err("the download ran out of time".into()),
        }
        let unpacked = stage.join("unpacked");
        let checked = {
            let (download, unpacked, expected) =
                (download.clone(), unpacked.clone(), pinned.sha256.clone());
            tokio::task::spawn_blocking(move || -> std::result::Result<(), String> {
                let digest = sha256(&download)
                    .map_err(|error| format!("the download could not be read: {error}"))?;
                if !digest.eq_ignore_ascii_case(&expected) {
                    return Err(format!(
                        "the download does not match its pinned SHA-256: expected {expected}, downloaded {digest}"
                    ));
                }
                unpack_tar_gz(&download, &unpacked, Instant::now() + UNPACK_TIME)
                    .map_err(|error| format!("the archive could not be unpacked: {error}"))
            })
            .await
            .map_err(|error| format!("the check stopped: {error}"))?
        };
        checked?;
        let _ = removed(&download);
        let program = unpacked.join(&pinned.program);
        if !std::fs::symlink_metadata(&program).is_ok_and(|metadata| metadata.is_file()) {
            return Err(format!("the archive holds no {}", pinned.program.display()));
        }
        runnable_copy_no_engine_thread_wrote(stage, &program)
            .await
            .map_err(|error| format!("it could not be made runnable: {error}"))?;
        checked_version(&program, pinned).await?;
        swap(root, &unpacked, pinned).await
    }
}

async fn runnable_copy_no_engine_thread_wrote(stage: &Path, program: &Path) -> std::io::Result<()> {
    let copy = stage.join("runnable");
    let copied = without_a_terminal(Path::new("/bin/cp"))
        .arg("--")
        .arg(program)
        .arg(&copy)
        .status()
        .await?;
    if !copied.success() {
        return Err(std::io::Error::other(format!(
            "the copy ended with {copied}"
        )));
    }
    executable(&copy)?;
    std::fs::rename(&copy, program)
}

async fn checked_version(program: &Path, pinned: &Pinned) -> std::result::Result<(), String> {
    match version_of(program).await {
        Some(version) if version == pinned.version => Ok(()),
        Some(version) => Err(format!(
            "the new Herdr Core reports version {version}, not the pinned {}",
            pinned.version
        )),
        None => Err("the new Herdr Core did not report a version".into()),
    }
}

async fn swap(root: &Path, unpacked: &Path, pinned: &Pinned) -> std::result::Result<(), String> {
    let target = root.join(&pinned.version);
    let previous = root.join(format!(".previous-{}", pinned.version));
    removed(&previous).map_err(|error| format!("an old copy could not be cleared: {error}"))?;
    let had = std::fs::symlink_metadata(&target).is_ok();
    if had {
        std::fs::rename(&target, &previous)
            .map_err(|error| format!("the previous one could not be set aside: {error}"))?;
    }
    let put_back = || {
        let _ = removed(&target);
        if had {
            let _ = std::fs::rename(&previous, &target);
        }
    };
    if let Err(error) = std::fs::rename(unpacked, &target) {
        put_back();
        return Err(format!("it could not be put in place: {error}"));
    }
    if let Err(reason) = checked_version(&target.join(&pinned.program), pinned).await {
        put_back();
        return Err(if had {
            format!("{reason}; the previous one was put back")
        } else {
            reason
        });
    }
    if had {
        let _ = removed(&previous);
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::Write;

    #[tokio::test]
    async fn a_program_still_open_for_writing_elsewhere_runs_once_made_runnable() {
        let stage = tempfile::tempdir().unwrap();
        let program = stage.path().join("herdr-core");
        let mut still_open = std::fs::File::create(&program).unwrap();
        still_open
            .write_all(b"#!/bin/sh\necho herdr-core 0.1.23\n")
            .unwrap();
        executable(&program).unwrap();
        let unprepared = version_of(&program).await;

        runnable_copy_no_engine_thread_wrote(stage.path(), &program)
            .await
            .unwrap();

        assert_eq!(unprepared, None);
        assert_eq!(version_of(&program).await.as_deref(), Some("0.1.23"));
        assert!(!stage.path().join("runnable").exists());
        drop(still_open);
    }
}
