#![cfg(unix)]

#[cfg(target_os = "linux")]
#[allow(dead_code)]
#[path = "../../goblins-core/tests/fixtures/chromium.rs"]
mod chromium;

use goblins_core::{
    agents::{Fetch, FetchFuture},
    browser::{Chromium, InstallStatus},
    herdr::{HerdrError, PINNED_VERSION},
    state::StateError,
};
use goblinsd::setup::{
    BY_HAND, INSTALL, Installer, Machine, OPEN_AGAIN, PARTS, Parts, Pinned, Platform, Prepared,
    Step,
};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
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
                parts: Parts::new(
                    directory.path().join("parts"),
                    None,
                    Arc::new(FileFetch::default()),
                ),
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

#[derive(Default)]
struct FileFetch {
    fetched: AtomicUsize,
}

impl Fetch for FileFetch {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, limit: u64) -> FetchFuture<'a> {
        Box::pin(async move {
            self.fetched.fetch_add(1, Ordering::SeqCst);
            let source = url
                .strip_prefix("file://")
                .ok_or_else(|| anyhow::anyhow!("the fixture serves only file addresses"))?;
            let bytes = std::fs::read(source)?;
            anyhow::ensure!(bytes.len() as u64 <= limit, "too large");
            std::fs::write(destination, bytes)?;
            Ok(())
        })
    }
}

fn sha256(path: &Path) -> String {
    hex::encode(aws_lc_rs::digest::digest(
        &aws_lc_rs::digest::SHA256,
        &std::fs::read(path).unwrap(),
    ))
}

fn archive(directory: &Path, name: &str, program: &str, body: &str) -> PathBuf {
    let packed = directory.join(format!("{name}-content"));
    std::fs::create_dir_all(&packed).unwrap();
    script(&packed.join(program), body);
    let archive = directory.join(format!("{name}.tar.gz"));
    let made = Command::new("tar")
        .args(["--format=ustar", "-czf"])
        .arg(&archive)
        .arg("-C")
        .arg(&packed)
        .arg(program)
        .status()
        .unwrap();
    assert!(made.success());
    archive
}

fn pinned(archive: &Path, version: &str, program: &str) -> Pinned {
    Pinned {
        version: version.into(),
        url: format!("file://{}", archive.display()),
        sha256: sha256(archive),
        program: PathBuf::from(program),
    }
}

struct Pressing {
    directory: tempfile::TempDir,
    fetch: Arc<FileFetch>,
    machine: Machine,
    browser: Chromium,
}

impl Pressing {
    fn new(herdr_body: &str) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        for command in ALL_LINUX {
            script(&bin.join(command), "echo 1.2.3");
        }
        let herdr = archive(directory.path(), "herdr", "herdr-core", herdr_body);
        let fetch = Arc::new(FileFetch::default());
        #[cfg(target_os = "linux")]
        let browser = chromium::file_browser(directory.path(), fetch.clone());
        #[cfg(not(target_os = "linux"))]
        let browser = Chromium::new(directory.path());
        let machine = Machine {
            platform: Platform::Linux,
            search_path: bin.into_os_string(),
            installer: None,
            parts: Parts::new(
                directory.path().join("parts"),
                Some(pinned(&herdr, PINNED_VERSION, "herdr-core")),
                fetch.clone(),
            ),
        };
        Self {
            directory,
            fetch,
            machine,
            browser,
        }
    }

    fn folder(&self, part: &str) -> PathBuf {
        self.directory.path().join("parts").join(part)
    }

    fn entries(&self, part: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.folder(part))
            .map(|entries| {
                entries
                    .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    async fn press(&self, operation_id: &str, herdr: HerdrError) -> anyhow::Result<Prepared> {
        self.machine
            .press_parts(operation_id, Err(herdr), &self.browser)
            .await
    }

    async fn report(&self, herdr: HerdrError) -> (Vec<goblinsd::setup::Dependency>, Vec<Step>) {
        self.machine.report(Err(herdr), &self.browser).await
    }
}

fn not_found() -> HerdrError {
    HerdrError::Io(std::io::Error::from(std::io::ErrorKind::NotFound))
}

fn older() -> HerdrError {
    HerdrError::Incompatible {
        reason: "got generation 1, version 0.1.20, framed false".into(),
        version: "0.1.20".into(),
    }
}

const PINNED_HERDR: &str = "echo herdr-core 0.1.23";

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
async fn an_update_press_installs_only_the_chosen_part_once() {
    use goblins_core::updates::Kind;

    let fixture = Pressing::new(PINNED_HERDR);
    for kind in [Kind::TerminalService, Kind::TerminalService, Kind::Browser] {
        let result = fixture
            .machine
            .parts
            .press_selected(
                "one",
                goblinsd::setup::herdr_core(Err(older())),
                &fixture.browser,
                Some(kind),
            )
            .await
            .unwrap();

        assert_eq!(result, Prepared::Installed);
        assert!(fixture.folder("herdr-core").join(PINNED_VERSION).is_dir());
        assert_eq!(fixture.browser.is_installed(), kind == Kind::Browser);
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
async fn one_press_installs_a_missing_herdr_core_and_browser_into_the_apps_own_folder_and_the_check_passes()
 {
    let fixture = Pressing::new(PINNED_HERDR);

    let (before, plan) = fixture.report(not_found()).await;
    let prepared = fixture.press("first-press", not_found()).await.unwrap();
    let (after, again) = fixture.report(not_found()).await;

    let herdr = before.iter().find(|d| d.id == "herdr_core").unwrap();
    assert!(!herdr.found);
    assert_eq!(
        plan,
        [Step {
            id: PARTS,
            title: "Install Herdr Core and the browser".into(),
            prepares: vec!["herdr_core", "browser"],
            needs_administrator: false,
            by_hand: None,
        }]
    );
    assert_eq!(prepared, Prepared::Installed);
    let installed = fixture
        .folder("herdr-core")
        .join(PINNED_VERSION)
        .join("herdr-core");
    assert_eq!(
        goblinsd::setup::program("t", "T", &installed)
            .await
            .version
            .as_deref(),
        Some(PINNED_VERSION)
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&installed), 0o700);
        assert_eq!(mode(&fixture.folder("herdr-core")), 0o700);
    }
    assert_eq!(fixture.entries("herdr-core"), [PINNED_VERSION]);
    assert!(!fixture.folder("browser").exists());
    assert_eq!(fixture.browser.status().await, InstallStatus::Ready);
    assert_eq!(fixture.fetch.fetched.load(Ordering::SeqCst), 2);
    for id in ["herdr_core", "browser"] {
        let part = after.iter().find(|d| d.id == id).unwrap();
        assert!(part.installed.is_some(), "{id} {part:?}");
    }
    assert_eq!(again.len(), 1, "{again:?}");
    assert_eq!(again[0].id, OPEN_AGAIN);
    assert_eq!(again[0].prepares, ["herdr_core"]);
    assert_eq!(
        again[0].by_hand.as_deref(),
        Some(
            "Herdr Core is installed in Goblins's own folder; close Code Goblins and open it again to use it"
        )
    );
}

#[tokio::test]
async fn an_out_of_date_herdr_core_is_updated_and_a_broken_copy_in_the_folder_is_replaced() {
    let fixture = Pressing::new(PINNED_HERDR);
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        assert_eq!(fixture.browser.install().await, InstallStatus::Ready);
    }
    let target = fixture.folder("herdr-core").join(PINNED_VERSION);
    std::fs::create_dir_all(&target).unwrap();
    script(&target.join("herdr-core"), "echo herdr-core 0.1.20");

    let (_, plan) = fixture.report(older()).await;
    let prepared = fixture.press("update", older()).await.unwrap();

    assert_eq!(plan[0].title, "Update Herdr Core");
    assert_eq!(plan[0].id, PARTS);
    assert_eq!(prepared, Prepared::Installed);
    assert_eq!(fixture.entries("herdr-core"), [PINNED_VERSION]);
    let version = goblinsd::setup::program("t", "T", &target.join("herdr-core")).await;
    assert_eq!(version.version.as_deref(), Some(PINNED_VERSION));
}

#[tokio::test]
async fn a_new_herdr_core_that_fails_its_check_leaves_the_previous_one_in_place() {
    for (body, reason) in [
        (
            "echo herdr-core 0.1.21",
            "Herdr Core was not installed: the new Herdr Core reports version 0.1.21, not the pinned 0.1.23",
        ),
        (
            "case \"$0\" in *.stage-*) echo herdr-core 0.1.23 ;; *) echo broken ;; esac",
            "Herdr Core was not installed: the new Herdr Core did not report a version; the previous one was put back",
        ),
    ] {
        let fixture = Pressing::new(body);
        let target = fixture.folder("herdr-core").join(PINNED_VERSION);
        let kept = fixture.folder("herdr-core").join("0.1.20");
        for folder in [&target, &kept] {
            std::fs::create_dir_all(folder).unwrap();
            script(&folder.join("herdr-core"), "echo herdr-core 0.1.20");
        }

        let prepared = fixture.press("update", older()).await.unwrap();

        assert_eq!(
            prepared,
            Prepared::Failed {
                reason: reason.into()
            },
            "{body}"
        );
        assert_eq!(
            fixture.entries("herdr-core"),
            ["0.1.20", PINNED_VERSION],
            "{body}"
        );
        for folder in [&target, &kept] {
            assert_eq!(
                std::fs::read_to_string(folder.join("herdr-core")).unwrap(),
                "#!/bin/sh\necho herdr-core 0.1.20\n",
                "{body}"
            );
        }
    }
}

#[tokio::test]
async fn a_download_that_does_not_match_its_pinned_checksum_is_refused_and_leaves_nothing_behind() {
    let mut fixture = Pressing::new(PINNED_HERDR);
    let mut wrong = fixture.machine.parts.herdr_core.clone().unwrap();
    wrong.sha256 = "0".repeat(64);
    fixture.machine.parts.herdr_core = Some(wrong);

    let prepared = fixture.press("mismatch", not_found()).await.unwrap();
    let (after, plan) = fixture.report(not_found()).await;

    let Prepared::Failed { reason } = prepared else {
        panic!("{prepared:?}");
    };
    assert!(
        reason.starts_with(
            "Herdr Core was not installed: the download does not match its pinned SHA-256"
        ),
        "{reason}"
    );
    assert_eq!(fixture.entries("herdr-core"), Vec::<String>::new());
    assert_eq!(
        after
            .iter()
            .find(|d| d.id == "herdr_core")
            .unwrap()
            .installed,
        None
    );
    assert_eq!(plan[0].id, PARTS, "the press is still offered");
}

#[tokio::test]
async fn a_repeated_press_answers_once_and_a_new_one_finds_nothing_to_download() {
    let fixture = Pressing::new(PINNED_HERDR);

    let (first, second) = tokio::join!(
        fixture.press("same-press", not_found()),
        fixture.press("same-press", not_found())
    );
    let third = fixture.press("same-press", not_found()).await.unwrap();
    let fresh = fixture
        .press("another-press", not_found())
        .await
        .unwrap_err();
    let malformed = fixture.press("no spaces", not_found()).await.unwrap_err();

    assert_eq!(first.unwrap(), Prepared::Installed);
    assert_eq!(second.unwrap(), Prepared::Installed);
    assert_eq!(third, Prepared::Installed);
    assert_eq!(
        fixture.fetch.fetched.load(Ordering::SeqCst),
        1 + usize::from(cfg!(all(target_os = "linux", target_arch = "x86_64")))
    );
    assert!(
        matches!(
            fresh.downcast_ref::<StateError>(),
            Some(StateError::Conflict(_))
        ),
        "{fresh:#}"
    );
    assert!(
        matches!(
            malformed.downcast_ref::<StateError>(),
            Some(StateError::InvalidInput(_))
        ),
        "{malformed:#}"
    );
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
async fn a_browser_press_waits_for_a_reader_and_records_one_successful_download() {
    use std::{future::poll_fn, task::Poll, time::Duration};

    let fixture = Pressing::new(PINNED_HERDR);
    let press = || {
        fixture.machine.press_parts(
            "install-browser",
            Ok(PINNED_VERSION.to_owned()),
            &fixture.browser,
        )
    };
    let gate = fixture.browser.install_gate();
    let reader = gate.read().await;
    let mut installation = std::pin::pin!(press());
    let deadline = Duration::from_secs(15);

    tokio::time::timeout(
        deadline,
        poll_fn(|cx| {
            if let Poll::Ready(answer) = installation.as_mut().poll(cx) {
                panic!("the press finished while a reader held the gate: {answer:?}");
            }
            if gate.try_read().is_err() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        }),
    )
    .await
    .unwrap();
    assert_eq!(fixture.fetch.fetched.load(Ordering::SeqCst), 0);
    drop(reader);
    let prepared = tokio::time::timeout(deadline, installation)
        .await
        .unwrap()
        .unwrap();
    let replay = press().await.unwrap();

    assert_eq!(prepared, Prepared::Installed);
    assert_eq!(replay, prepared);
    assert_eq!(fixture.browser.status().await, InstallStatus::Ready);
    assert_eq!(fixture.fetch.fetched.load(Ordering::SeqCst), 1);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
async fn a_bad_browser_digest_is_reported_and_only_a_new_press_can_repair_it() {
    let fixture = Pressing::new(PINNED_HERDR);
    let path = fixture.directory.path().join("fixture.zip");
    let archive = std::fs::read(&path).unwrap();
    std::fs::write(&path, b"wrong archive").unwrap();
    let current = || Ok(PINNED_VERSION.to_owned());
    let press = |id| fixture.machine.press_parts(id, current(), &fixture.browser);

    let first = press("first").await.unwrap();
    let (found, plan) = fixture.machine.report(current(), &fixture.browser).await;
    std::fs::write(&path, archive).unwrap();
    let replay = press("first").await.unwrap();

    let reason = InstallStatus::DigestMismatch.detail();
    assert_eq!(
        first,
        Prepared::Failed {
            reason: reason.into()
        }
    );
    assert_eq!(replay, first);
    assert_eq!(fixture.fetch.fetched.load(Ordering::SeqCst), 1);
    assert!(!fixture.browser.is_installed());
    let browser = found.iter().find(|d| d.id == "browser").unwrap();
    assert!(!browser.found);
    assert_eq!(browser.detail.as_deref(), Some(reason));
    assert_eq!(plan[0].prepares, ["browser"]);
    assert_eq!(press("repair").await.unwrap(), Prepared::Installed);
    assert_eq!(fixture.browser.status().await, InstallStatus::Ready);
    assert_eq!(fixture.fetch.fetched.load(Ordering::SeqCst), 2);
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
#[tokio::test]
async fn previews_without_a_sandbox_offer_no_download() {
    let fixture = Pressing::new(PINNED_HERDR);

    let (found, plan) = fixture
        .machine
        .report(Ok(PINNED_VERSION.to_owned()), &fixture.browser)
        .await;

    let browser = found.iter().find(|d| d.id == "browser").unwrap();
    assert!(!browser.found);
    assert!(
        browser
            .detail
            .as_deref()
            .unwrap()
            .contains("previews are unavailable")
    );
    assert!(plan.is_empty());
    assert_eq!(fixture.fetch.fetched.load(Ordering::SeqCst), 0);
}
