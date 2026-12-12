#![cfg(unix)]

#[cfg(target_os = "linux")]
#[allow(dead_code)]
#[path = "../../goblins-core/tests/fixtures/chromium.rs"]
mod chromium;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    agents::{AgentConfig, Fetch, FetchFuture},
    herdr::PINNED_VERSION,
    resources::ResourcePolicy,
    secrets::StoreChoice,
    session::SessionService,
    workflow::WorkflowService,
};
use goblinsd::{
    control::{ConnectionInfo, Control, router},
    setup::{Installer, Machine, Parts, Pinned, Platform},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use tempfile::TempDir;
use tower::ServiceExt;

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const OWNER_TOKEN: &str = "setup-owner-token";
const RUNS_WHAT_IT_IS_GIVEN: &str =
    "echo \"$@\" > \"$(dirname \"$0\")/../pkexec.log\"\nexec \"$@\"";
const DISMISSED: &str = "exit 126";
const PLACES_PACKAGES: &str = r#"[ "$1" = update ] && exit 0
shift 3
for package in "$@"; do
  case "$package" in
    nodejs) command=node ;; bubblewrap) command=bwrap ;; xvfb) command=Xvfb ;; passt) command=pasta ;; *) command=$package ;;
  esac
  printf '#!/bin/sh\necho 9.9.9\n' > BIN/$command
  chmod 700 BIN/$command
done"#;

fn written(path: &Path, content: &str) {
    let mut writer = std::process::Command::new("/bin/sh")
        .args(["-c", "cat > \"$0\" && chmod 700 \"$0\""])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut writer.stdin.take().unwrap(), content.as_bytes()).unwrap();
    assert!(writer.wait().unwrap().success());
}

fn executable(path: &Path, body: &str) {
    written(path, &format!("#!/bin/sh\n{body}\n"));
}

#[derive(Default)]
struct FileFetch {
    fetched: AtomicUsize,
    is_blocked: AtomicBool,
    requested: tokio::sync::Notify,
}

impl Fetch for FileFetch {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, _limit: u64) -> FetchFuture<'a> {
        Box::pin(async move {
            self.fetched.fetch_add(1, Ordering::SeqCst);
            if self.is_blocked.load(Ordering::SeqCst) {
                self.requested.notify_one();
                std::future::pending::<()>().await;
            }
            let source = url
                .strip_prefix("file://")
                .ok_or_else(|| anyhow::anyhow!("the fixture serves only file addresses"))?;
            fs::copy(source, destination)?;
            Ok(())
        })
    }
}

fn pinned_herdr(root: &Path) -> Pinned {
    let packed = root.join("herdr-content");
    fs::create_dir(&packed).unwrap();
    executable(
        &packed.join("herdr-core"),
        &format!("echo herdr-core {PINNED_VERSION}"),
    );
    let archive = root.join("herdr.tar.gz");
    let made = std::process::Command::new("tar")
        .args(["--format=ustar", "-czf"])
        .arg(&archive)
        .arg("-C")
        .arg(&packed)
        .arg("herdr-core")
        .status()
        .unwrap();
    assert!(made.success());
    Pinned {
        version: PINNED_VERSION.into(),
        url: format!("file://{}", archive.display()),
        sha256: hex::encode(aws_lc_rs::digest::digest(
            &aws_lc_rs::digest::SHA256,
            &fs::read(&archive).unwrap(),
        )),
        program: PathBuf::from("herdr-core"),
    }
}

struct Fixture {
    root: TempDir,
    app: Router,
    fetch: Arc<FileFetch>,
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    store: goblins_core::state::StateStore,
}

impl Fixture {
    async fn new(present: &[&str], pkexec: &str) -> Self {
        Self::with_herdr(present, pkexec, PEER).await
    }

    async fn with_herdr(present: &[&str], pkexec: &str, peer: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        for folder in ["tools", "bin"] {
            fs::create_dir(path(folder)).unwrap();
        }
        written(&path("tools/hc"), &peer.replace("\r\n", "\n"));
        for command in present {
            executable(&path("bin").join(command), "echo 1.2.3");
        }
        executable(&path("tools/pkexec"), pkexec);
        executable(
            &path("tools/apt-get"),
            &PLACES_PACKAGES.replace("BIN", &path("bin").display().to_string()),
        );
        let fetch = Arc::new(FileFetch::default());
        let herdr = pinned_herdr(root.path());
        let service = SessionService::open(
            &path("state"),
            &path("tools/hc"),
            "goblins-setup-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(64 * 1024 * 1024),
                cpu_slot_budget: Some(1),
                max_concurrent_jobs: 1,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
        )
        .await
        .unwrap();
        #[cfg(target_os = "linux")]
        let browser = chromium::file_browser(&service.state_dir, fetch.clone());
        #[cfg(not(target_os = "linux"))]
        let browser = goblins_core::browser::Chromium::new(&service.state_dir);
        let application = goblinsd::application::Application::open_with_browser(
            service.clone(),
            PathBuf::from(env!("CARGO_BIN_EXE_goblinsd")),
            "http://127.0.0.1:32123".into(),
            AgentConfig::default(),
            StoreChoice::File {
                directory: path("secrets"),
            },
            Machine {
                platform: Platform::Linux,
                search_path: path("bin").into_os_string(),
                installer: Some(Installer::Apt {
                    apt_get: path("tools/apt-get"),
                    pkexec: path("tools/pkexec"),
                }),
                parts: Parts::new(path("parts"), Some(herdr), fetch.clone()),
            },
            browser,
        )
        .await
        .unwrap();
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        let store = service.store.clone();
        let app = router(Control {
            app: application,
            sessions: service.clone(),
            workflows: WorkflowService::open(service).await.unwrap(),
            connection: ConnectionInfo {
                protocol_version: 1,
                address: "127.0.0.1:32123".parse().unwrap(),
                instance: OWNER_TOKEN.into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        Self {
            root,
            app,
            fetch,
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            store,
        }
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        token: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", "127.0.0.1:32123")
            .header("Origin", "http://127.0.0.1:32123")
            .header("Content-Type", "application/json");
        if let Some(token) = token {
            request = request.header("X-Goblins-Token", token);
        }
        let request = request
            .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({})),
        )
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send(method, path, body, Some(OWNER_TOKEN)).await
    }

    async fn press(&self, step: &str) -> (StatusCode, Value) {
        self.call("POST", "/v2/setup/prepare", Some(json!({"step": step})))
            .await
    }

    fn asked_for_the_password(&self) -> String {
        fs::read_to_string(self.root.path().join("pkexec.log")).unwrap_or_default()
    }
}

fn dependency<'a>(setup: &'a Value, id: &str) -> &'a Value {
    setup["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|dependency| dependency["id"] == id)
        .unwrap_or_else(|| panic!("{id} is not listed: {setup}"))
}

fn found(setup: &Value, id: &str) -> bool {
    dependency(setup, id)["found"] == true
}

#[tokio::test]
async fn the_setup_names_what_is_missing_and_one_press_installs_it_as_administrator() {
    let fixture = Fixture::new(&["git", "node", "npm", "uv"], RUNS_WHAT_IT_IS_GIVEN).await;

    let (listed, before) = fixture.call("GET", "/v2/setup", None).await;
    let untouched = fixture.asked_for_the_password();
    let (pressed, prepared) = fixture.press("install").await;
    let (_, after) = fixture.call("GET", "/v2/setup", None).await;

    assert_eq!(listed, StatusCode::OK, "{before}");
    assert_eq!(untouched, "", "looking installed nothing");
    assert_eq!(
        before["preparation"][0],
        json!({
            "id": "install",
            "title": "Install Bubblewrap, Xvfb and pasta",
            "prepares": ["bubblewrap", "xvfb", "pasta"],
            "needs_administrator": true,
            "by_hand": null
        })
    );
    assert!(!found(&before, "pasta"));
    assert_eq!(dependency(&before, "herdr_core")["version"], "0.1.23");
    assert_eq!(dependency(&before, "herdr_core")["is_current"], true);
    assert_eq!(dependency(&before, "browser")["name"], "Browser");
    assert_eq!(fixture.fetch.fetched.load(Ordering::SeqCst), 0);
    assert_eq!(pressed, StatusCode::OK, "{prepared}");
    assert_eq!(prepared["prepared"], json!({"outcome": "installed"}));
    assert!(
        fixture
            .asked_for_the_password()
            .contains("install -y --no-install-recommends bubblewrap xvfb passt")
    );
    for id in ["bubblewrap", "xvfb", "pasta"] {
        assert!(found(&after, id), "{after}");
    }
    let next = after["preparation"].as_array().unwrap();
    if dependency(&after, "browser")["detail"] == "Install the pinned browser in Setup" {
        assert_eq!(next.len(), 1);
        assert_eq!(next[0]["prepares"], json!(["browser"]));
        assert_eq!(next[0]["needs_administrator"], false);
    } else {
        assert!(next.is_empty());
    }
}

#[tokio::test]
async fn a_dismissed_password_prompt_installs_nothing_and_says_so() {
    let fixture = Fixture::new(&["git", "npm", "uv", "bwrap", "Xvfb", "pasta"], DISMISSED).await;

    let (pressed, prepared) = fixture.press("install").await;
    let (_, after) = fixture.call("GET", "/v2/setup", None).await;

    assert_eq!(pressed, StatusCode::OK, "{prepared}");
    assert_eq!(prepared["prepared"]["outcome"], "refused");
    assert!(!found(&after, "node"));
    assert_eq!(after["preparation"][0]["prepares"], json!(["node"]));
}

#[tokio::test]
async fn a_step_that_is_not_offered_or_a_caller_without_the_owner_token_is_refused() {
    let present = ["git", "node", "npm", "uv", "bwrap", "Xvfb", "pasta"];
    let fixture = Fixture::new(&present, RUNS_WHAT_IT_IS_GIVEN).await;

    let (nothing_missing, conflict) = fixture.press("install").await;
    let (by_hand, refused) = fixture.press("by_hand").await;
    let (unknown_field, _) = fixture
        .call(
            "POST",
            "/v2/setup/prepare",
            Some(json!({"step": "install", "packages": ["curl"]})),
        )
        .await;
    let (without_token, _) = fixture
        .send(
            "POST",
            "/v2/setup/prepare",
            Some(json!({"step": "install"})),
            None,
        )
        .await;

    assert_eq!(nothing_missing, StatusCode::CONFLICT, "{conflict}");
    assert_eq!(by_hand, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(unknown_field, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(without_token, StatusCode::FORBIDDEN);
    assert_eq!(fixture.asked_for_the_password(), "");
}

#[tokio::test]
async fn an_out_of_date_herdr_core_is_one_press_that_installs_the_pinned_one_and_then_asks_to_open_again()
 {
    let present = ["git", "node", "npm", "uv", "bwrap", "Xvfb", "pasta"];
    let older = PEER.replace("'version': '0.1.23'", "'version': '0.1.20'");
    assert_ne!(older, PEER, "the fixture peer names its version");
    let fixture = Fixture::with_herdr(&present, RUNS_WHAT_IT_IS_GIVEN, &older).await;

    let (listed_status, setup) = fixture.call("GET", "/v2/setup", None).await;
    let (old_step, refused) = fixture.press("herdr_core").await;
    let (without_token, _) = fixture
        .send(
            "POST",
            "/v2/setup/parts",
            Some(json!({"operation_id": "press-1"})),
            None,
        )
        .await;
    let (unknown_field, _) = fixture
        .call(
            "POST",
            "/v2/setup/parts",
            Some(json!({"operation_id": "press-1", "url": "https://example.invalid/x.tar.gz"})),
        )
        .await;
    let body = json!({"operation_id": "press-1"});
    let (pressed, answer) = fixture
        .call("POST", "/v2/setup/parts", Some(body.clone()))
        .await;
    let (repeated, again) = fixture.call("POST", "/v2/setup/parts", Some(body)).await;
    let (fresh, nothing) = fixture
        .call(
            "POST",
            "/v2/setup/parts",
            Some(json!({"operation_id": "press-2"})),
        )
        .await;
    let (_, after) = fixture.call("GET", "/v2/setup", None).await;

    assert_eq!(listed_status, StatusCode::OK, "{setup}");
    let herdr = dependency(&setup, "herdr_core");
    assert_eq!(herdr["is_current"], false, "{setup}");
    assert_eq!(herdr["version"], "0.1.20");
    assert!(
        herdr["detail"].as_str().unwrap().contains("0.1.20"),
        "{herdr}"
    );
    let has_browser = cfg!(all(target_os = "linux", target_arch = "x86_64"));
    let (title, prepares) = if has_browser {
        (
            "Install Herdr Core and the browser",
            json!(["herdr_core", "browser"]),
        )
    } else {
        ("Update Herdr Core", json!(["herdr_core"]))
    };
    assert_eq!(
        setup["preparation"],
        json!([{
            "id": "parts", "title": title, "prepares": prepares,
            "needs_administrator": false, "by_hand": null
        }])
    );
    assert_eq!(found(&answer, "browser"), has_browser);
    assert_eq!(answer["preparation"][0]["prepares"], json!(["herdr_core"]));
    assert_eq!(old_step, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(without_token, StatusCode::FORBIDDEN);
    assert_eq!(unknown_field, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(pressed, StatusCode::OK, "{answer}");
    assert_eq!(answer["prepared"], json!({"outcome": "installed"}));
    assert_eq!(answer["preparation"][0]["id"], "open_again", "{answer}");
    assert_eq!(
        dependency(&answer, "herdr_core")["installed"],
        PINNED_VERSION,
        "the machine check runs again after the press"
    );
    assert_eq!(
        (repeated, &again["prepared"]),
        (StatusCode::OK, &answer["prepared"])
    );
    assert_eq!(fresh, StatusCode::CONFLICT, "{nothing}");
    assert_eq!(
        fixture.fetch.fetched.load(Ordering::SeqCst),
        1 + usize::from(has_browser)
    );
    assert_eq!(after["preparation"], answer["preparation"]);
    assert!(
        fixture
            .root
            .path()
            .join("parts/herdr-core")
            .join(PINNED_VERSION)
            .join("herdr-core")
            .is_file()
    );
    assert_eq!(fixture.asked_for_the_password(), "");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
async fn shutdown_tracks_a_browser_install_after_the_owner_disconnects() {
    let fixture = Fixture::new(&[], RUNS_WHAT_IT_IS_GIVEN).await;
    fixture.fetch.is_blocked.store(true, Ordering::SeqCst);
    let store = &fixture.store;
    let deadline = std::time::Duration::from_secs(5);
    let before = store.tasks.len();

    tokio::select! {
        _ = fixture.call("POST", "/v2/setup/parts", Some(json!({"operation_id": "blocked"}))) => panic!("the download did not block"),
        requested = tokio::time::timeout(deadline, fixture.fetch.requested.notified()) => requested.unwrap(),
    }
    let during = store.tasks.len();
    let (_, plan) = fixture
        .call("GET", "/v2/storage/uninstall-plan", None)
        .await;
    let (status, refusal) = fixture.call("POST", "/v2/storage/uninstall", Some(json!({
        "path":fixture.root.path().join("backup"), "remove_data":false, "confirmation":plan["confirmation"]
    }))).await;
    assert_eq!(status, StatusCode::CONFLICT, "{refusal}");
    assert!(
        refusal["waiting_for"]
            .to_string()
            .contains("machine preparation")
    );
    assert!(!store.shutdown.is_cancelled());
    store.shutdown.cancel();
    store.tasks.close();
    tokio::time::timeout(deadline, store.tasks.wait())
        .await
        .unwrap();

    assert!(during > before);
    assert!(store.tasks.is_empty());
    fs::File::open(fixture.root.path().join("state/browser/.lock"))
        .unwrap()
        .try_lock()
        .unwrap();
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
async fn one_setup_action_installs_the_browser_without_an_administrator() {
    let present = ["git", "node", "npm", "uv", "bwrap", "Xvfb", "pasta"];
    let fixture = Fixture::new(&present, RUNS_WHAT_IT_IS_GIVEN).await;

    let (_, before) = fixture.call("GET", "/v2/setup", None).await;
    assert_eq!(
        dependency(&before, "browser")["detail"],
        "Install the pinned browser in Setup"
    );
    assert_eq!(before["preparation"][0]["prepares"], json!(["browser"]));
    assert_eq!(before["preparation"][0]["needs_administrator"], false);
    assert_eq!(before["preparation"][0]["id"], "parts");
    let body = json!({"operation_id": "browser-only"});
    let (legacy, _) = fixture.press("install").await;
    let (unauthorized, _) = fixture
        .send("POST", "/v2/setup/parts", Some(body.clone()), None)
        .await;
    assert_eq!(fixture.fetch.fetched.load(Ordering::SeqCst), 0);

    let (status, installed) = fixture
        .call("POST", "/v2/setup/parts", Some(body.clone()))
        .await;
    let (repeated, replay) = fixture.call("POST", "/v2/setup/parts", Some(body)).await;
    let (_, after) = fixture.call("GET", "/v2/setup", None).await;

    assert_eq!(legacy, StatusCode::CONFLICT);
    assert_eq!(unauthorized, StatusCode::FORBIDDEN);
    assert_eq!(status, StatusCode::OK, "{installed}");
    assert_eq!(repeated, StatusCode::OK);
    assert_eq!(replay["prepared"], installed["prepared"]);
    assert_eq!(fixture.fetch.fetched.load(Ordering::SeqCst), 1);
    assert_eq!(dependency(&installed, "browser")["installed"], "fixture");
    assert_eq!(dependency(&after, "browser")["is_current"], true);
    assert!(fixture.root.path().join("state/browser/fixture").is_dir());
    assert!(!fixture.root.path().join("parts/browser").exists());
    assert_eq!(installed["prepared"]["outcome"], "installed");
    assert!(found(&after, "browser"));
    assert_eq!(dependency(&after, "browser")["version"], "fixture");
    assert_eq!(after["preparation"], json!([]));
    assert_eq!(fixture.asked_for_the_password(), "");
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[tokio::test]
async fn setup_checks_the_installed_browser_tree_and_repairs_only_on_a_new_press() {
    let present = ["git", "node", "npm", "uv", "bwrap", "Xvfb", "pasta"];
    let fixture = Fixture::new(&present, RUNS_WHAT_IT_IS_GIVEN).await;
    let first = json!({"operation_id": "original"});
    let (_, answer) = fixture
        .call("POST", "/v2/setup/parts", Some(first.clone()))
        .await;
    assert!(found(&answer, "browser"));
    let file = fixture.root.path().join("state/browser/fixture/dash");
    fs::write(&file, b"changed").unwrap();

    let (_, report) = fixture.call("GET", "/v2/setup", None).await;
    let (_, replay) = fixture.call("POST", "/v2/setup/parts", Some(first)).await;

    assert!(!found(&report, "browser"));
    assert_eq!(
        dependency(&report, "browser")["detail"],
        "The browser digest does not match the pinned release"
    );
    assert_eq!(report["preparation"][0]["prepares"], json!(["browser"]));
    assert_eq!(replay["prepared"], answer["prepared"]);
    assert!(!found(&replay, "browser"));
    assert_eq!(fixture.fetch.fetched.load(Ordering::SeqCst), 1);

    let (_, repaired) = fixture
        .call(
            "POST",
            "/v2/setup/parts",
            Some(json!({"operation_id": "repair"})),
        )
        .await;

    assert!(found(&repaired, "browser"));
    assert_eq!(repaired["preparation"], json!([]));
    assert_eq!(fixture.fetch.fetched.load(Ordering::SeqCst), 2);
}
