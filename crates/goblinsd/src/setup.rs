//! What the first-run screen asks before anything else: which programs
//! Goblins relies on are on this machine, in which version, and how a missing
//! one is prepared. Looking changes nothing and opens no keyring; an install
//! runs only on the owner's press, through the package manager, never a terminal.

use anyhow::{Result, bail};
use goblins_core::{
    browser::{Chromium, InstallStatus},
    controller::executable_path,
    herdr::{HerdrError, PINNED_VERSION},
    secrets::Host,
    state::StateError,
};
use serde::Serialize;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::process::Command;

const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
const KEYS_IN_THE_ENGINES_FILE: &str = "keys are kept in Goblins's own owner-only encrypted file inside WSL; the Linux keyring is not used, so no keyring program is looked for";
pub const INSTALL: &str = "install";
pub const BY_HAND: &str = "by_hand";
pub use crate::setup_parts::{OPEN_AGAIN, PARTS, Parts, Pinned, UPDATE_HERDR_CORE};
const HOMEBREW: [&str; 2] = ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"];
const NOT_AUTHORIZED: [i32; 2] = [126, 127];

#[derive(Clone, Debug, Serialize)]
pub struct Dependency {
    pub id: &'static str,
    pub name: &'static str,
    pub found: bool,
    pub version: Option<String>,
    /// What was looked for, or why a version could not be read.
    pub detail: Option<String>,
    pub is_current: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed: Option<String>,
}

/// The first run of digits and dots with at least one dot, such as `2.43.0`
/// in `git version 2.43.0`.
fn first_version(text: &str) -> Option<String> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map(|token| token.trim_matches('.'))
        .find(|token| token.contains('.') && token.len() <= 32)
        .map(str::to_owned)
}

pub(crate) fn without_a_terminal(program: &Path) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    command
}

pub(crate) async fn version_of(program: &Path) -> Option<String> {
    let output = without_a_terminal(program)
        .arg("--version")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(VERSION_TIMEOUT, output)
        .await
        .ok()?
        .ok()?;
    first_version(&String::from_utf8_lossy(&output.stdout))
        .or_else(|| first_version(&String::from_utf8_lossy(&output.stderr)))
}

async fn described(
    id: &'static str,
    name: &'static str,
    looked_for: &Path,
    found: Option<PathBuf>,
) -> Dependency {
    match found {
        Some(path) => {
            let version = version_of(&path).await;
            Dependency {
                id,
                name,
                found: true,
                detail: version
                    .is_none()
                    .then(|| format!("{} did not report a version", looked_for.display())),
                version,
                is_current: None,
                installed: None,
            }
        }
        None => Dependency {
            id,
            name,
            found: false,
            version: None,
            detail: Some(format!("{} was not found", looked_for.display())),
            is_current: None,
            installed: None,
        },
    }
}

/// Look for one program on PATH, or at an absolute path, and ask its version.
pub async fn program(id: &'static str, name: &'static str, program: &Path) -> Dependency {
    let cwd = std::env::current_dir().unwrap_or_default();
    described(id, name, program, executable_path(program, &cwd).ok()).await
}

/// A system keyring is looked for by its client program only: the macOS
/// `security` tool, or the Secret Service client `secret-tool` elsewhere.
/// Finding the program does not show that a keyring is unlocked.
pub async fn keyring(host: Host) -> Dependency {
    if host == Host::Wsl {
        return Dependency {
            id: "keyring",
            name: "Key store",
            found: true,
            version: None,
            detail: Some(KEYS_IN_THE_ENGINES_FILE.to_owned()),
            is_current: None,
            installed: None,
        };
    }
    let client = if cfg!(target_os = "macos") {
        "/usr/bin/security"
    } else {
        "secret-tool"
    };
    let mut found = program("keyring", "System keyring", Path::new(client)).await;
    found.detail = Some(if found.found {
        format!("found its client program {client}; the keyring itself was not opened")
    } else {
        format!("its client program {client} was not found")
    });
    found
}

pub fn browser(chromium: &Chromium, status: &InstallStatus) -> Dependency {
    let is_ready = *status == InstallStatus::Ready;
    Dependency {
        id: "browser",
        name: "Browser",
        found: is_ready,
        version: is_ready.then(|| chromium.version().to_owned()),
        detail: Some(status.detail().to_owned()),
        is_current: is_ready.then_some(true),
        installed: is_ready.then(|| chromium.version().to_owned()),
    }
}

pub fn should_offer_browser_install(status: &InstallStatus) -> bool {
    matches!(
        status,
        InstallStatus::Missing | InstallStatus::DigestMismatch | InstallStatus::Failed(_)
    )
}

pub fn herdr_core(answer: std::result::Result<String, HerdrError>) -> Dependency {
    let mut found = true;
    let (version, is_current, detail) = match answer {
        Ok(version) => {
            let is_current = version == PINNED_VERSION;
            (
                Some(version),
                Some(is_current),
                format!("requires {PINNED_VERSION}"),
            )
        }
        Err(HerdrError::Incompatible { reason, version }) if version != PINNED_VERSION => (
            Some(version),
            Some(false),
            format!("requires {PINNED_VERSION}; it answered, but {reason}"),
        ),
        Err(HerdrError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            found = false;
            (None, None, format!("was not found: {error}"))
        }
        Err(error) => (None, None, format!("did not answer: {error}")),
    };
    Dependency {
        id: "herdr_core",
        name: "Herdr Core",
        found,
        version,
        detail: Some(detail),
        is_current,
        installed: None,
    }
}

struct Need {
    id: &'static str,
    name: &'static str,
    command: &'static str,
    apt: Option<&'static str>,
    brew: Option<&'static str>,
    is_linux_only: bool,
}

static NEEDS: [Need; 7] = [
    Need {
        id: "git",
        name: "Git",
        command: "git",
        apt: Some("git"),
        brew: Some("git"),
        is_linux_only: false,
    },
    Need {
        id: "node",
        name: "Node.js",
        command: "node",
        apt: Some("nodejs"),
        brew: Some("node"),
        is_linux_only: false,
    },
    Need {
        id: "npm",
        name: "npm",
        command: "npm",
        apt: Some("npm"),
        brew: Some("node"),
        is_linux_only: false,
    },
    Need {
        id: "uv",
        name: "uv",
        command: "uv",
        apt: None,
        brew: Some("uv"),
        is_linux_only: false,
    },
    Need {
        id: "bubblewrap",
        name: "Bubblewrap",
        command: "bwrap",
        apt: Some("bubblewrap"),
        brew: None,
        is_linux_only: true,
    },
    Need {
        id: "xvfb",
        name: "Xvfb",
        command: "Xvfb",
        apt: Some("xvfb"),
        brew: None,
        is_linux_only: true,
    },
    Need {
        id: "pasta",
        name: "pasta",
        command: "pasta",
        apt: Some("passt"),
        brew: None,
        is_linux_only: true,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Wsl,
    MacOs,
}

#[derive(Clone, Debug)]
pub enum Installer {
    Apt { apt_get: PathBuf, pkexec: PathBuf },
    Homebrew { brew: PathBuf },
}

#[derive(Clone, Debug)]
pub struct Machine {
    pub platform: Platform,
    pub search_path: OsString,
    pub installer: Option<Installer>,
    pub parts: Parts,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    pub id: &'static str,
    pub title: String,
    pub prepares: Vec<&'static str>,
    pub needs_administrator: bool,
    pub by_hand: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Prepared {
    Installed,
    Refused { reason: String },
    Failed { reason: String },
}

fn spoken(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

impl Machine {
    pub fn running() -> std::io::Result<Self> {
        let platform = if cfg!(target_os = "macos") {
            Platform::MacOs
        } else if Host::running()? == Host::Wsl {
            Platform::Wsl
        } else {
            Platform::Linux
        };
        let is_file = |path: &str| Path::new(path).is_file();
        let installer =
            match platform {
                Platform::Linux if is_file("/usr/bin/apt-get") && is_file("/usr/bin/pkexec") => {
                    Some(Installer::Apt {
                        apt_get: PathBuf::from("/usr/bin/apt-get"),
                        pkexec: PathBuf::from("/usr/bin/pkexec"),
                    })
                }
                Platform::MacOs => HOMEBREW.into_iter().find(|brew| is_file(brew)).map(|brew| {
                    Installer::Homebrew {
                        brew: PathBuf::from(brew),
                    }
                }),
                Platform::Linux | Platform::Wsl => None,
            };
        Ok(Self {
            platform,
            search_path: std::env::var_os("PATH").unwrap_or_default(),
            installer,
            parts: Parts::running(),
        })
    }

    fn needs(&self) -> impl Iterator<Item = &'static Need> {
        let is_linux = self.platform != Platform::MacOs;
        NEEDS
            .iter()
            .filter(move |need| is_linux || !need.is_linux_only)
    }

    fn find(&self, command: &str) -> Option<PathBuf> {
        std::env::split_paths(&self.search_path)
            .find_map(|folder| executable_path(&folder.join(command), Path::new("/")).ok())
    }

    /// The programs a setup screen reports, apart from Herdr Core, which the
    /// running controller answers for.
    pub async fn programs(&self) -> Vec<Dependency> {
        let mut found = Vec::new();
        for need in self.needs() {
            let path = self.find(need.command);
            found.push(described(need.id, need.name, Path::new(need.command), path).await);
        }
        found
    }

    fn package(&self, need: &Need) -> Option<&'static str> {
        match &self.installer {
            Some(Installer::Apt { .. }) => need.apt,
            Some(Installer::Homebrew { .. }) => need.brew,
            None => None,
        }
    }

    fn missing(&self, found: &[Dependency]) -> Vec<&'static Need> {
        self.needs()
            .filter(|need| {
                found
                    .iter()
                    .any(|dependency| dependency.id == need.id && !dependency.found)
            })
            .collect()
    }

    pub fn plan(&self, found: &[Dependency]) -> Vec<Step> {
        let (installable, by_hand): (Vec<&Need>, Vec<&Need>) = self
            .missing(found)
            .into_iter()
            .partition(|need| self.package(need).is_some());
        let names =
            |needs: &[&Need]| spoken(&needs.iter().map(|need| need.name).collect::<Vec<_>>());
        let mut steps = Vec::new();
        if !installable.is_empty() {
            steps.push(Step {
                id: INSTALL,
                title: format!("Install {}", names(&installable)),
                prepares: installable.iter().map(|need| need.id).collect(),
                needs_administrator: matches!(self.installer, Some(Installer::Apt { .. })),
                by_hand: None,
            });
        }
        if !by_hand.is_empty() {
            let how = match (self.platform, &self.installer) {
                (Platform::Wsl, _) => "The Windows app prepares these in WSL when it opens: close Code Goblins and open it again".to_owned(),
                (Platform::MacOs, None) => "Install Homebrew from brew.sh, then Goblins installs these with one press".to_owned(),
                (_, Some(_)) => format!("The package manager has no {}; install it from its own site", names(&by_hand)),
                (_, None) => {
                    let packages: Vec<&str> = by_hand.iter().filter_map(|need| need.apt).collect();
                    format!("Install them with this system's package manager: {}", packages.join(" "))
                }
            };
            steps.push(Step {
                id: BY_HAND,
                title: format!("Install {}", names(&by_hand)),
                prepares: by_hand.iter().map(|need| need.id).collect(),
                needs_administrator: false,
                by_hand: Some(how),
            });
        }
        steps
    }

    pub async fn report(
        &self,
        herdr: std::result::Result<String, HerdrError>,
        chromium: &Chromium,
    ) -> (Vec<Dependency>, Vec<Step>) {
        let mut found = self.programs().await;
        let mut plan = self.plan(&found);
        let core = self.parts.inspect(herdr_core(herdr)).await;
        let status = chromium.status().await;
        plan.extend(self.parts.plan(&core, &status));
        found.push(core);
        found.push(browser(chromium, &status));
        (found, plan)
    }

    pub async fn press_parts(
        &self,
        operation_id: &str,
        herdr: std::result::Result<String, HerdrError>,
        chromium: &Chromium,
    ) -> Result<Prepared> {
        self.parts
            .press(operation_id, herdr_core(herdr), chromium)
            .await
    }

    fn command(&self, packages: &[&str]) -> Option<(PathBuf, Vec<String>)> {
        match self.installer.as_ref()? {
            Installer::Apt { apt_get, pkexec } => {
                let apt_get = quoted(apt_get);
                let packages = packages.join(" ");
                Some((
                    pkexec.clone(),
                    vec![
                        "/bin/sh".into(),
                        "-c".into(),
                        format!(
                            "export DEBIAN_FRONTEND=noninteractive && {apt_get} update && {apt_get} install -y --no-install-recommends {packages}"
                        ),
                    ],
                ))
            }
            Installer::Homebrew { brew } => Some((
                brew.clone(),
                std::iter::once("install".to_owned())
                    .chain(packages.iter().map(|package| (*package).to_owned()))
                    .collect(),
            )),
        }
    }

    pub async fn prepare(&self, step: &str) -> Result<Prepared> {
        if step != INSTALL {
            bail!("{step} is not a step Goblins can run; only {INSTALL} is");
        }
        let missing = self.missing(&self.programs().await);
        let installable: Vec<&Need> = missing
            .into_iter()
            .filter(|need| self.package(need).is_some())
            .collect();
        let mut packages: Vec<&str> = Vec::new();
        for package in installable.iter().filter_map(|need| self.package(need)) {
            if !packages.contains(&package) {
                packages.push(package);
            }
        }
        let Some((program, arguments)) = self.command(&packages).filter(|_| !packages.is_empty())
        else {
            return Err(StateError::Conflict(
                "nothing is missing that Goblins can install on this machine".into(),
            )
            .into());
        };
        let ran = without_a_terminal(&program)
            .args(&arguments)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .await;
        let output = match ran {
            Ok(output) => output,
            Err(error) => {
                return Ok(Prepared::Failed {
                    reason: format!("{} could not be started: {error}", program.display()),
                });
            }
        };
        if output.status.success() {
            let found = self.programs().await;
            let still: Vec<&str> = self
                .missing(&found)
                .into_iter()
                .filter(|need| installable.iter().any(|wanted| wanted.id == need.id))
                .map(|need| need.name)
                .collect();
            return Ok(if still.is_empty() {
                Prepared::Installed
            } else {
                Prepared::Failed {
                    reason: format!(
                        "the install finished, but {} still cannot be found",
                        spoken(&still)
                    ),
                }
            });
        }
        let is_apt = matches!(self.installer, Some(Installer::Apt { .. }));
        if is_apt
            && output
                .status
                .code()
                .is_some_and(|code| NOT_AUTHORIZED.contains(&code))
        {
            return Ok(Prepared::Refused {
                reason: "the administrator password was not given, so nothing was installed".into(),
            });
        }
        let said = String::from_utf8_lossy(&output.stderr);
        let last = said.lines().rev().find(|line| !line.trim().is_empty());
        Ok(Prepared::Failed {
            reason: match (last, output.status.code()) {
                (Some(line), _) => line.trim().chars().take(500).collect(),
                (None, Some(code)) => format!("{} ended with code {code}", program.display()),
                (None, None) => format!("{} was stopped", program.display()),
            },
        })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_the_first_dotted_number_a_program_prints() {
        for (printed, expected) in [
            ("git version 2.43.0\n", Some("2.43.0")),
            ("v22.3.0", Some("22.3.0")),
            ("uv 0.5.1 (abc123 2026-11-01)", Some("0.5.1")),
            ("bubblewrap 0.9.0.", Some("0.9.0")),
            ("no numbers here", None),
            ("build 7", None),
        ] {
            assert_eq!(first_version(printed).as_deref(), expected, "{printed}");
        }
    }

    async fn script(path: &Path, body: &str) {
        let written = without_a_terminal(Path::new("/bin/sh"))
            .args([
                "-c",
                "printf '#!/bin/sh\\n%s\\n' \"$1\" > \"$0\" && chmod 700 \"$0\"",
            ])
            .arg(path)
            .arg(body)
            .status()
            .await
            .unwrap();
        assert!(written.success());
    }

    #[tokio::test]
    async fn a_program_is_reported_as_found_with_the_version_it_prints() {
        let directory = tempfile::tempdir().unwrap();
        let tool = directory.path().join("fixture-tool");
        script(&tool, "echo fixture-tool version 4.5.6").await;

        let found = program("tool", "Tool", &tool).await;
        let missing = program("tool", "Tool", &directory.path().join("absent")).await;

        assert!(found.found);
        assert_eq!(found.version.as_deref(), Some("4.5.6"));
        assert_eq!(found.detail, None);
        assert!(!missing.found);
        assert_eq!(missing.version, None);
        assert!(missing.detail.unwrap().contains("was not found"));
    }

    #[tokio::test]
    async fn under_wsl_the_key_store_is_the_engines_own_file_and_no_keyring_is_reported() {
        let store = keyring(Host::Wsl).await;

        assert_eq!(store.id, "keyring");
        assert_eq!(store.name, "Key store");
        assert!(store.found);
        assert_eq!(store.version, None);
        assert_eq!(store.detail.as_deref(), Some(KEYS_IN_THE_ENGINES_FILE));
    }

    #[test]
    fn setup_reports_each_browser_state_and_only_offers_actionable_installs() {
        let directory = tempfile::tempdir().unwrap();
        let chromium = Chromium::new(directory.path());
        for (status, is_ready, may_install) in [
            (InstallStatus::Missing, false, true),
            (InstallStatus::Installing, false, false),
            (InstallStatus::Ready, true, false),
            (InstallStatus::DigestMismatch, false, true),
            (InstallStatus::SandboxUnavailable, false, false),
            (
                InstallStatus::Failed("The browser download failed".into()),
                false,
                true,
            ),
        ] {
            let dependency = browser(&chromium, &status);
            assert_eq!(dependency.id, "browser");
            assert_eq!(dependency.found, is_ready);
            assert_eq!(
                dependency.version.as_deref(),
                is_ready.then(|| chromium.version())
            );
            assert_eq!(dependency.detail.as_deref(), Some(status.detail()));
            let core = herdr_core(Ok(PINNED_VERSION.to_owned()));
            let plan = parts_with(None).plan(&core, &status);
            assert_eq!(!plan.is_empty(), may_install);
            if status == InstallStatus::SandboxUnavailable {
                assert!(status.detail().contains("previews are unavailable"));
            }
        }
    }

    fn refused_at(version: &str, reason: &str) -> HerdrError {
        HerdrError::Incompatible {
            reason: reason.into(),
            version: version.into(),
        }
    }

    #[test]
    fn herdr_core_is_out_of_date_only_when_it_reports_another_version() {
        let pinned = herdr_core(Ok(PINNED_VERSION.to_owned()));
        let older = herdr_core(Err(refused_at(
            "0.1.20",
            "got generation 1, version 0.1.20, framed false",
        )));
        let lacking = herdr_core(Err(refused_at(
            PINNED_VERSION,
            "missing method terminal.kill",
        )));
        let silent = herdr_core(Err(HerdrError::Protocol {
            reason: "closed".into(),
            raw: None,
        }));

        assert_eq!(pinned.is_current, Some(true));
        assert_eq!(pinned.version.as_deref(), Some(PINNED_VERSION));
        assert_eq!(older.is_current, Some(false));
        assert_eq!(older.version.as_deref(), Some("0.1.20"));
        assert!(older.detail.unwrap().contains("version 0.1.20"));
        assert_eq!((lacking.is_current, lacking.version), (None, None));
        assert!(lacking.detail.unwrap().starts_with("did not answer"));
        assert_eq!((silent.is_current, silent.version), (None, None));
        assert!(silent.detail.unwrap().starts_with("did not answer"));
    }

    fn parts_with(herdr: Option<Pinned>) -> Parts {
        Parts::new(
            PathBuf::from("/nonexistent-goblins-parts"),
            herdr,
            std::sync::Arc::new(goblins_core::agents::HttpsFetch),
        )
    }

    #[test]
    fn an_out_of_date_herdr_core_is_one_press_where_a_pinned_download_exists_and_a_step_by_hand_where_none_does()
     {
        let unpinned = parts_with(None);
        let pinned = parts_with(Pinned::herdr_core().or(Some(Pinned {
            version: PINNED_VERSION.into(),
            url: "https://example.invalid/herdr.tar.gz".into(),
            sha256: "0".repeat(64),
            program: PathBuf::from("herdr-core"),
        })));
        let current = herdr_core(Ok(PINNED_VERSION.to_owned()));
        let older = herdr_core(Err(refused_at("0.1.20", "version 0.1.20")));
        let lacking = herdr_core(Err(refused_at(
            PINNED_VERSION,
            "missing method terminal.kill",
        )));
        let mut waiting = older.clone();
        waiting.installed = Some(PINNED_VERSION.to_owned());

        for machine in [&unpinned, &pinned] {
            assert_eq!(machine.plan(&current, &InstallStatus::Ready), []);
            assert_eq!(
                machine.plan(&lacking, &InstallStatus::Ready),
                [],
                "no update fixes a core that answers at the pinned version"
            );
        }
        assert_eq!(
            unpinned.plan(&older, &InstallStatus::Ready),
            [Step {
                id: UPDATE_HERDR_CORE,
                title: "Update Herdr Core".into(),
                prepares: vec!["herdr_core"],
                needs_administrator: false,
                by_hand: Some(crate::setup_parts::NO_PINNED_HERDR_CORE.to_owned()),
            }]
        );
        assert_eq!(
            pinned.plan(&older, &InstallStatus::Ready),
            [Step {
                id: PARTS,
                title: "Update Herdr Core".into(),
                prepares: vec!["herdr_core"],
                needs_administrator: false,
                by_hand: None,
            }]
        );
        let open_again = pinned.plan(&waiting, &InstallStatus::Ready);
        assert_eq!(open_again.len(), 1);
        assert_eq!(open_again[0].id, OPEN_AGAIN);
        assert_eq!(
            open_again[0].by_hand.as_deref(),
            Some(
                "Herdr Core is installed in Goblins's own folder; close Code Goblins and open it again to use it"
            )
        );
    }

    #[test]
    fn a_herdr_core_that_cannot_be_started_is_missing() {
        let missing = herdr_core(Err(HerdrError::Io(std::io::Error::from(
            std::io::ErrorKind::NotFound,
        ))));

        assert!(!missing.found);
        assert_eq!((missing.version, missing.is_current), (None, None));
    }

    #[tokio::test]
    async fn a_program_that_prints_no_version_is_found_without_one() {
        let directory = tempfile::tempdir().unwrap();
        let tool = directory.path().join("quiet-tool");
        script(&tool, "exit 0").await;

        let found = program("tool", "Tool", &tool).await;

        assert!(found.found);
        assert_eq!(found.version, None);
        assert!(found.detail.unwrap().contains("did not report a version"));
    }
}
