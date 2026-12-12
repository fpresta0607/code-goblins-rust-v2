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
    agents::AgentConfig, resources::ResourcePolicy, secrets::StoreChoice, session::SessionService,
    workflow::WorkflowService,
};
use goblinsd::{
    control::{ConnectionInfo, Control, router},
    setup::{Installer, Machine, Platform},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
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

struct Fixture {
    root: TempDir,
    app: Router,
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
        let browser = {
            let archive = chromium::FixtureArchive::stand_in();
            chromium::chromium(&service.state_dir, archive.release, archive)
        };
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
            },
            browser,
        )
        .await
        .unwrap();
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
        Self { root, app }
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
        before["preparation"],
        json!([{
            "id": "install",
            "title": "Install Bubblewrap, Xvfb and pasta",
            "prepares": ["bubblewrap", "xvfb", "pasta"],
            "needs_administrator": true,
            "by_hand": null
        }])
    );
    assert!(!found(&before, "pasta"));
    assert_eq!(dependency(&before, "herdr_core")["version"], "0.1.23");
    assert_eq!(dependency(&before, "herdr_core")["is_current"], true);
    assert_eq!(dependency(&before, "browser")["name"], "Browser");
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

    let (_, setup) = fixture.call("GET", "/v2/setup", None).await;
    if setup["preparation"]
        .as_array()
        .unwrap()
        .iter()
        .any(|step| step["prepares"] == json!(["browser"]))
    {
        let (installed, reply) = fixture.press("install").await;
        assert_eq!(installed, StatusCode::OK, "{reply}");
        assert_eq!(reply["prepared"]["outcome"], "installed");
    }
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
async fn an_out_of_date_herdr_core_is_named_with_its_one_step_and_no_press_installs_it() {
    let present = ["git", "node", "npm", "uv", "bwrap", "Xvfb", "pasta"];
    let older = PEER.replace("'version': '0.1.23'", "'version': '0.1.20'");
    assert_ne!(older, PEER, "the fixture peer names its version");
    let fixture = Fixture::with_herdr(&present, RUNS_WHAT_IT_IS_GIVEN, &older).await;

    let (listed_status, setup) = fixture.call("GET", "/v2/setup", None).await;
    let (pressed, refused) = fixture.press("herdr_core").await;

    assert_eq!(listed_status, StatusCode::OK, "{setup}");
    let herdr = dependency(&setup, "herdr_core");
    assert_eq!(herdr["is_current"], false, "{setup}");
    assert_eq!(herdr["version"], "0.1.20");
    assert!(
        herdr["detail"].as_str().unwrap().contains("0.1.20"),
        "{herdr}"
    );
    assert_eq!(setup["preparation"][0]["id"], "herdr_core");
    assert_eq!(setup["preparation"][0]["title"], "Update Herdr Core");
    assert_eq!(setup["preparation"][0]["needs_administrator"], false);
    assert!(
        setup["preparation"][0]["by_hand"]
            .as_str()
            .unwrap()
            .contains("update Code Goblins")
    );
    assert_eq!(pressed, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(fixture.asked_for_the_password(), "");
}

#[cfg(target_os = "linux")]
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

    let (status, installed) = fixture.press("install").await;
    let (_, after) = fixture.call("GET", "/v2/setup", None).await;

    assert_eq!(status, StatusCode::OK, "{installed}");
    assert_eq!(installed["prepared"]["outcome"], "installed");
    assert!(found(&after, "browser"));
    assert_eq!(dependency(&after, "browser")["version"], "fixture");
    assert_eq!(after["preparation"], json!([]));
    assert_eq!(fixture.asked_for_the_password(), "");
}
