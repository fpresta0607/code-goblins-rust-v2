//! What the first-run screen asks before anything else: which of the
//! programs Goblins relies on are on this machine, and in which version.
//! Each is looked for on PATH and asked for its version; nothing is installed
//! or changed, and no keyring or credential is opened.

use goblins_core::{controller::executable_path, secrets::Host};
use serde::Serialize;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::process::Command;

const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
const KEYS_IN_THE_ENGINES_FILE: &str = "keys are kept in Goblins's own owner-only encrypted file inside WSL; the Linux keyring is not used, so no keyring program is looked for";

#[derive(Debug, Serialize)]
pub struct Dependency {
    pub id: &'static str,
    pub name: &'static str,
    pub found: bool,
    pub version: Option<String>,
    /// What was looked for, or why a version could not be read.
    pub detail: Option<String>,
}

/// The first run of digits and dots with at least one dot, such as `2.43.0`
/// in `git version 2.43.0`.
fn first_version(text: &str) -> Option<String> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map(|token| token.trim_matches('.'))
        .find(|token| token.contains('.') && token.len() <= 32)
        .map(str::to_owned)
}

pub(crate) async fn version_of(program: &Path) -> Option<String> {
    let output = Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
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

/// Look for one program on PATH, or at an absolute path, and ask its version.
pub async fn program(id: &'static str, name: &'static str, program: &Path) -> Dependency {
    let cwd = std::env::current_dir().unwrap_or_default();
    match executable_path(program, &cwd) {
        Ok(path) => {
            let version = version_of(&path).await;
            Dependency {
                id,
                name,
                found: true,
                detail: version
                    .is_none()
                    .then(|| format!("{} did not report a version", program.display())),
                version,
            }
        }
        Err(_) => Dependency {
            id,
            name,
            found: false,
            version: None,
            detail: Some(format!("{} was not found", program.display())),
        },
    }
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

/// The programs a setup screen reports, apart from Herdr Core, which the
/// running controller answers for.
pub async fn programs() -> Vec<Dependency> {
    let mut found = Vec::new();
    for (id, name, command) in [
        ("git", "Git", "git"),
        ("node", "Node.js", "node"),
        ("npm", "npm", "npm"),
        ("uv", "uv", "uv"),
        ("bubblewrap", "Bubblewrap", "bwrap"),
    ] {
        found.push(program(id, name, Path::new(command)).await);
    }
    found
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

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

    #[tokio::test]
    async fn a_program_is_reported_as_found_with_the_version_it_prints() {
        let directory = tempfile::tempdir().unwrap();
        let tool = directory.path().join("fixture-tool");
        std::fs::write(&tool, "#!/bin/sh\necho fixture-tool version 4.5.6\n").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();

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

    #[tokio::test]
    async fn a_program_that_prints_no_version_is_found_without_one() {
        let directory = tempfile::tempdir().unwrap();
        let tool = directory.path().join("quiet-tool");
        std::fs::write(&tool, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();

        let found = program("tool", "Tool", &tool).await;

        assert!(found.found);
        assert_eq!(found.version, None);
        assert!(found.detail.unwrap().contains("did not report a version"));
    }
}
