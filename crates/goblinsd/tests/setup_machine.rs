#![cfg(unix)]

use goblins_core::state::StateError;
use goblinsd::setup::{BY_HAND, INSTALL, Installer, Machine, Platform, Prepared, Step};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

fn script(path: &Path, body: &str) {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", "cat > \"$0\" && chmod 700 \"$0\""])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writer
        .stdin
        .take()
        .unwrap()
        .write_all(format!("#!/bin/sh\n{body}\n").as_bytes())
        .unwrap();
    assert!(writer.wait().unwrap().success());
}

struct Fixture {
    directory: tempfile::TempDir,
    machine: Machine,
}

impl Fixture {
    fn new(platform: Platform, present: &[&str], pkexec: &str, apt_get: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        for command in present {
            script(&bin.join(command), "echo 1.2.3");
        }
        let tools = directory.path().join("tools");
        std::fs::create_dir(&tools).unwrap();
        script(&tools.join("pkexec"), pkexec);
        script(
            &tools.join("apt-get"),
            &apt_get.replace("BIN", &bin.display().to_string()),
        );
        script(
            &tools.join("brew"),
            &format!(
                "shift\nfor package in \"$@\"; do echo \"$package\" >> {log}; done\nfor command in git node npm uv; do printf '#!/bin/sh\\necho 9.9.9\\n' > {bin}/$command; chmod 700 {bin}/$command; done",
                log = directory.path().join("brew.log").display(),
                bin = bin.display()
            ),
        );
        let installer = match platform {
            Platform::MacOs => Some(Installer::Homebrew {
                brew: tools.join("brew"),
            }),
            Platform::Linux => Some(Installer::Apt {
                apt_get: tools.join("apt-get"),
                pkexec: tools.join("pkexec"),
            }),
            Platform::Wsl => None,
        };
        Self {
            machine: Machine {
                platform,
                search_path: bin.into_os_string(),
                installer,
            },
            directory,
        }
    }

    fn ran(&self, name: &str) -> String {
        std::fs::read_to_string(self.directory.path().join(name)).unwrap_or_default()
    }
}

const ALL_LINUX: [&str; 7] = ["git", "node", "npm", "uv", "bwrap", "Xvfb", "pasta"];
const RUNS_WHAT_IT_IS_GIVEN: &str = "exec \"$@\"";
const PLACES_PACKAGES: &str = r#"[ "$1" = update ] && exit 0
shift 3
for package in "$@"; do
  case "$package" in
    nodejs) command=node ;; bubblewrap) command=bwrap ;; xvfb) command=Xvfb ;; passt) command=pasta ;; *) command=$package ;;
  esac
  printf '#!/bin/sh\necho 9.9.9\n' > BIN/$command
  chmod 700 BIN/$command
done"#;

#[tokio::test]
async fn with_everything_present_nothing_is_planned_or_installed() {
    let fixture = Fixture::new(Platform::Linux, &ALL_LINUX, "exit 99", "exit 99");

    let found = fixture.machine.programs().await;
    let refused = fixture.machine.prepare(INSTALL).await.unwrap_err();

    assert!(found.iter().all(|dependency| dependency.found));
    assert_eq!(fixture.machine.plan(&found), []);
    assert!(refused.is::<StateError>(), "{refused:#}");
}

#[tokio::test]
async fn on_linux_what_is_missing_is_one_administrator_step_and_uv_is_named_by_hand() {
    let fixture = Fixture::new(Platform::Linux, &["git", "npm"], "exit 99", "exit 99");

    let plan = fixture.machine.plan(&fixture.machine.programs().await);

    assert_eq!(
        plan,
        [
            Step {
                id: INSTALL,
                title: "Install Node.js, Bubblewrap, Xvfb and pasta".into(),
                prepares: vec!["node", "bubblewrap", "xvfb", "pasta"],
                needs_administrator: true,
                by_hand: None,
            },
            Step {
                id: BY_HAND,
                title: "Install uv".into(),
                prepares: vec!["uv"],
                needs_administrator: false,
                by_hand: Some("The package manager has no uv; install it from its own site".into()),
            },
        ]
    );
}

#[tokio::test]
async fn the_owners_press_installs_the_missing_packages_through_pkexec_and_looks_again() {
    let fixture = Fixture::new(
        Platform::Linux,
        &["git", "node", "npm", "uv"],
        &format!(
            "echo \"$@\" > {}\n{RUNS_WHAT_IT_IS_GIVEN}",
            "\"$(dirname \"$0\")/../pkexec.log\""
        ),
        PLACES_PACKAGES,
    );

    let prepared = fixture.machine.prepare(INSTALL).await.unwrap();

    assert_eq!(prepared, Prepared::Installed);
    let asked = fixture.ran("pkexec.log");
    assert!(asked.starts_with("/bin/sh -c "), "{asked}");
    assert!(
        asked.contains("install -y --no-install-recommends bubblewrap xvfb passt"),
        "{asked}"
    );
    assert!(
        fixture
            .machine
            .programs()
            .await
            .iter()
            .all(|dependency| dependency.found)
    );
}

#[tokio::test]
async fn a_dismissed_password_prompt_is_a_refusal_and_a_failed_install_says_why() {
    for (pkexec, apt_get, expected) in [
        (
            "exit 126",
            PLACES_PACKAGES,
            Prepared::Refused {
                reason: "the administrator password was not given, so nothing was installed".into(),
            },
        ),
        (
            RUNS_WHAT_IT_IS_GIVEN,
            "[ \"$1\" = update ] && exit 0\necho 'E: Unable to locate package passt' >&2\nexit 100",
            Prepared::Failed {
                reason: "E: Unable to locate package passt".into(),
            },
        ),
        (
            RUNS_WHAT_IT_IS_GIVEN,
            "exit 0",
            Prepared::Failed {
                reason: "the install finished, but pasta still cannot be found".into(),
            },
        ),
    ] {
        let fixture = Fixture::new(
            Platform::Linux,
            &["git", "node", "npm", "uv", "bwrap", "Xvfb"],
            pkexec,
            apt_get,
        );

        let prepared = fixture.machine.prepare(INSTALL).await.unwrap();

        assert_eq!(prepared, expected, "{pkexec} {apt_get}");
        assert!(
            !fixture
                .machine
                .programs()
                .await
                .iter()
                .find(|dependency| dependency.id == "pasta")
                .unwrap()
                .found
        );
    }
}

#[tokio::test]
async fn on_macos_homebrew_installs_without_a_password_and_linux_only_programs_are_not_asked_for() {
    let fixture = Fixture::new(Platform::MacOs, &["git"], "exit 99", "exit 99");

    let found = fixture.machine.programs().await;
    let plan = fixture.machine.plan(&found);
    let prepared = fixture.machine.prepare(INSTALL).await.unwrap();

    let ids: Vec<&str> = found.iter().map(|dependency| dependency.id).collect();
    assert_eq!(ids, ["git", "node", "npm", "uv"]);
    assert_eq!(plan.len(), 1);
    assert_eq!(plan[0].prepares, ["node", "npm", "uv"]);
    assert!(!plan[0].needs_administrator);
    assert_eq!(prepared, Prepared::Installed);
    assert_eq!(fixture.ran("brew.log"), "node\nuv\n");
}

#[tokio::test]
async fn without_a_package_manager_or_under_wsl_every_missing_program_is_a_step_by_hand() {
    for (platform, installer_gone, expected) in [
        (
            Platform::Linux,
            true,
            "Install them with this system's package manager: nodejs npm",
        ),
        (
            Platform::Wsl,
            false,
            "The Windows app prepares these in WSL when it opens: close Code Goblins and open it again",
        ),
        (
            Platform::MacOs,
            true,
            "Install Homebrew from brew.sh, then Goblins installs these with one press",
        ),
    ] {
        let mut fixture = Fixture::new(
            platform,
            &["git", "uv", "bwrap", "Xvfb", "pasta"],
            "exit 99",
            "exit 99",
        );
        if installer_gone {
            fixture.machine.installer = None;
        }

        let plan = fixture.machine.plan(&fixture.machine.programs().await);
        let refused = fixture.machine.prepare(INSTALL).await.unwrap_err();

        assert_eq!(plan.len(), 1, "{platform:?}");
        assert_eq!(plan[0].id, BY_HAND);
        assert_eq!(plan[0].prepares, ["node", "npm"]);
        assert_eq!(plan[0].by_hand.as_deref(), Some(expected));
        assert!(refused.is::<StateError>(), "{refused:#}");
    }
}

#[tokio::test]
async fn only_the_install_step_can_be_pressed() {
    let fixture = Fixture::new(Platform::Linux, &[], RUNS_WHAT_IT_IS_GIVEN, PLACES_PACKAGES);

    let refused = fixture.machine.prepare(BY_HAND).await.unwrap_err();

    assert!(!refused.is::<StateError>(), "{refused:#}");
    assert!(refused.to_string().contains("only install"), "{refused:#}");
    assert_eq!(fixture.ran("pkexec.log"), "");
}
