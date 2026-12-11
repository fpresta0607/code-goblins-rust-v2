#![cfg(target_os = "linux")]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    agents::{AgentConfig, Fetch, FetchFuture},
    resources::ResourcePolicy,
    session::SessionService,
    workflow::WorkflowService,
};
use goblinsd::control::{ConnectionInfo, Control, router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const FAKE_NPM: &str = include_str!("../../goblins-core/tests/fixtures/fake_npm.py");
const FAKE_AGENT: &str = include_str!("../../goblins-core/tests/fixtures/acp_agent.py");
const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const REGISTRY_URL: &str = "https://registry.fixture.invalid/registry.json";
const OWNER_TOKEN: &str = "updates-test-instance";

fn script(source: &str) -> String {
    source.replace("\r\n", "\n")
}

#[derive(Default)]
struct LocalFetch {
    documents: Mutex<BTreeMap<String, PathBuf>>,
}

impl Fetch for LocalFetch {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, _limit: u64) -> FetchFuture<'a> {
        Box::pin(async move {
            let source = self.documents.lock().unwrap().get(url).cloned();
            let source = source.ok_or_else(|| anyhow::anyhow!("fixture network is offline"))?;
            fs::copy(source, destination)?;
            Ok(())
        })
    }
}

struct Fixture {
    root: TempDir,
    app: Router,
}

fn writable(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            fs::set_permissions(entry.path(), fs::Permissions::from_mode(0o700)).unwrap();
            writable(&entry.path());
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        writable(self.root.path());
    }
}

fn fixture_agent(mode: &str, version: &str) -> Value {
    json!({
        "id": "fixture-agent", "name": "Fixture Agent", "version": version,
        "description": "A fixture agent",
        "distribution": {"npx": {"package": format!("@fixture/fixture-agent@{version}"), "args": [mode]}}
    })
}

impl Fixture {
    async fn new(agents: Value) -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        fs::create_dir(path("tools")).unwrap();
        let npm = script(FAKE_NPM).replacen(
            "#!/usr/bin/python3\n",
            &format!(
                "#!/usr/bin/python3\nCHANNEL = None\nAGENT = {}\n",
                json!(script(FAKE_AGENT))
            ),
            1,
        );
        for (name, source) in [("hc", script(PEER)), ("npm", npm)] {
            fs::write(path("tools").join(name), source).unwrap();
            fs::set_permissions(path("tools").join(name), fs::Permissions::from_mode(0o700))
                .unwrap();
        }
        let fetch = Arc::new(LocalFetch::default());
        fetch
            .documents
            .lock()
            .unwrap()
            .insert(REGISTRY_URL.into(), path("registry.json"));
        let service = SessionService::open(
            &path("state"),
            &path("tools/hc"),
            "goblins-updates-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(1024 * 1024 * 1024),
                cpu_slot_budget: Some(1),
                max_concurrent_jobs: 1,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 5_000,
            },
        )
        .await
        .unwrap();
        let workflows = WorkflowService::open(service.clone()).await.unwrap();
        let application = goblinsd::application::Application::open_with_agents(
            service.clone(),
            PathBuf::from(env!("CARGO_BIN_EXE_goblinsd")),
            "http://127.0.0.1:32125".into(),
            AgentConfig {
                npm: path("tools/npm"),
                registry_url: REGISTRY_URL.into(),
                fetch,
                registry_max_age: std::time::Duration::ZERO,
                probe_timeout: std::time::Duration::from_secs(60),
                ..AgentConfig::default()
            },
            goblins_core::secrets::StoreChoice::File {
                directory: path("secrets"),
            },
        )
        .await
        .unwrap();
        let app = router(Control {
            app: application,
            sessions: service,
            workflows,
            connection: ConnectionInfo {
                protocol_version: 1,
                address: "127.0.0.1:32125".parse().unwrap(),
                instance: OWNER_TOKEN.into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        let fixture = Self { root, app };
        fixture.publish(agents);
        fixture
    }

    fn publish(&self, agents: Value) {
        fs::write(
            self.root.path().join("registry.json"),
            json!({"version": "1.0.0", "agents": agents}).to_string(),
        )
        .unwrap();
    }

    async fn installed(mode: &str) -> Self {
        let fixture = Self::new(json!([fixture_agent(mode, "1.0.0")])).await;
        let (status, installed) = fixture
            .post(
                "/v2/agents/fixture-agent/install",
                json!({"operation_id": "press-1"}),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{installed}");
        fixture
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call("POST", path, Some(OWNER_TOKEN), Some(body)).await
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call("GET", path, Some(OWNER_TOKEN), None).await
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", "127.0.0.1:32125")
            .header("Origin", "http://127.0.0.1:32125")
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
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!({"text": String::from_utf8_lossy(&bytes)})),
        )
    }
}

fn parts<'a>(report: &'a Value, kind: &str, id: &str) -> Vec<&'a str> {
    report["unchecked"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|part| part["kind"] == kind && part["id"] == id)
        .map(|part| part["part"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn the_report_has_the_web_shape_and_names_each_part_it_could_not_check() {
    let fixture = Fixture::new(json!([])).await;

    let (status, report) = fixture.get("/v2/updates").await;

    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["app_version"], env!("CARGO_PKG_VERSION"));
    assert!(
        report["checked_at_ms"].as_i64().is_some_and(|at| at > 0),
        "{report}"
    );
    assert_eq!(report["updates"], json!([]));
    assert_eq!(parts(&report, "app", "goblins"), ["release"]);
    assert_eq!(parts(&report, "connector", "connectors"), ["program"]);
    assert_eq!(parts(&report, "browser", "browser"), ["program"]);
    assert!(
        parts(&report, "terminal_service", "herdr_core").is_empty(),
        "{report}"
    );
}

#[tokio::test]
async fn update_reads_and_presses_need_the_owner_token() {
    let fixture = Fixture::new(json!([])).await;

    for (method, path) in [
        ("GET", "/v2/updates"),
        ("POST", "/v2/updates/apply"),
        ("POST", "/v2/updates/agent/fixture-agent/apply"),
    ] {
        let body = (method == "POST").then(|| json!({"operation_id": "press-1"}));

        let (status, _) = fixture.call(method, path, None, body).await;

        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
}

#[tokio::test]
async fn parts_this_engine_does_not_update_are_refused_with_the_reason() {
    let fixture = Fixture::new(json!([fixture_agent("agent-ready", "1.0.0")])).await;
    let press = json!({"operation_id": "press-1"});

    let mut answers = Vec::new();
    for path in [
        "/v2/updates/app/goblins/apply",
        "/v2/updates/terminal_service/herdr_core/apply",
        "/v2/updates/connector/github/apply",
        "/v2/updates/browser/browser/apply",
        "/v2/updates/printer/office/apply",
        "/v2/updates/agent/fixture-agent/apply",
    ] {
        answers.push(fixture.post(path, press.clone()).await);
    }
    let (unkeyed, _) = fixture
        .post("/v2/updates/agent/fixture-agent/apply", json!({}))
        .await;

    let statuses: Vec<StatusCode> = answers.iter().map(|(status, _)| *status).collect();
    assert_eq!(
        statuses,
        [
            StatusCode::CONFLICT,
            StatusCode::CONFLICT,
            StatusCode::NOT_FOUND,
            StatusCode::NOT_FOUND,
            StatusCode::BAD_REQUEST,
            StatusCode::NOT_FOUND,
        ],
        "{answers:?}"
    );
    let herdr = answers[1].1["error"].as_str().unwrap();
    assert!(
        herdr.contains(goblins_core::herdr::PINNED_VERSION),
        "{herdr}"
    );
    assert!(unkeyed.is_client_error());
}

#[tokio::test]
async fn applying_everything_with_nothing_pending_returns_the_report_and_checks_the_press() {
    let fixture = Fixture::new(json!([])).await;

    let (status, report) = fixture
        .post("/v2/updates/apply", json!({"operation_id": "press-1"}))
        .await;
    let (refused, _) = fixture
        .post("/v2/updates/apply", json!({"operation_id": "not/an/id"}))
        .await;

    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["updates"], json!([]));
    assert_eq!(refused, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_installed_agent_lists_its_adapter_update_and_never_reads_as_current_by_its_adapter() {
    let fixture = Fixture::installed("agent-ready").await;

    let (_, current) = fixture.get("/v2/updates").await;
    fixture.publish(json!([fixture_agent("agent-ready", "1.1.0")]));
    let (status, offered) = fixture.get("/v2/updates").await;

    assert_eq!(current["updates"], json!([]), "{current}");
    assert_eq!(
        parts(&current, "agent", "fixture-agent"),
        ["program", "packages"]
    );
    assert_eq!(status, StatusCode::OK, "{offered}");
    assert_eq!(
        offered["updates"],
        json!([{
            "kind": "agent", "id": "fixture-agent", "name": "Fixture Agent",
            "installed_version": "1.0.0", "available_version": "1.1.0",
            "summary": "", "state": "ready", "is_restart_required": false
        }])
    );
    assert_eq!(
        parts(&offered, "agent", "fixture-agent"),
        ["program", "packages"]
    );
}

#[tokio::test]
async fn one_press_switches_an_agent_or_reports_its_rollback_with_the_reason() {
    let fixture = Fixture::installed("agent-ready").await;
    let apply = |operation: &'static str| {
        fixture.post(
            "/v2/updates/agent/fixture-agent/apply",
            json!({"operation_id": operation}),
        )
    };

    fixture.publish(json!([fixture_agent("agent-crash", "1.1.0")]));
    let (refused_status, refused) = apply("press-2").await;
    let (_, listed) = fixture.get("/v2/updates").await;
    fixture.publish(json!([fixture_agent("agent-ready", "1.2.0")]));
    let (status, switched) = apply("press-3").await;
    let (_, after) = fixture.get("/v2/updates").await;

    assert_eq!(refused_status, StatusCode::OK, "{refused}");
    assert_eq!(refused["is_adapter_current"], false);
    assert_eq!(refused["update"]["state"], "failed");
    assert_eq!(refused["update"]["installed_version"], "1.0.0");
    assert!(
        refused["update"]["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty())
    );
    assert_eq!(listed["updates"][0]["state"], "failed");
    assert_eq!(status, StatusCode::OK, "{switched}");
    assert_eq!(switched["is_adapter_current"], true);
    assert_eq!(switched["update"]["installed_version"], "1.2.0");
    assert_eq!(after["updates"], json!([]));
}

#[tokio::test]
async fn applying_everything_updates_each_pending_agent_once_per_press() {
    let fixture = Fixture::installed("agent-ready").await;
    fixture.publish(json!([fixture_agent("agent-ready", "1.1.0")]));

    let (status, report) = fixture
        .post("/v2/updates/apply", json!({"operation_id": "press-2"}))
        .await;
    fixture.publish(json!([fixture_agent("agent-ready", "1.2.0")]));
    let (again, repeated) = fixture
        .post("/v2/updates/apply", json!({"operation_id": "press-2"}))
        .await;
    let (_, agents) = fixture.get("/v2/agents").await;
    let (fresh, applied) = fixture
        .post("/v2/updates/apply", json!({"operation_id": "press-3"}))
        .await;

    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["updates"], json!([]));
    assert_eq!(again, StatusCode::OK, "{repeated}");
    assert_eq!(repeated["updates"][0]["installed_version"], "1.1.0");
    assert_eq!(repeated["updates"][0]["available_version"], "1.2.0");
    assert_eq!(repeated["updates"][0]["state"], "ready");
    assert_eq!(agents["agents"][0]["version"], "1.1.0");
    assert_eq!(fresh, StatusCode::OK, "{applied}");
    assert_eq!(applied["updates"], json!([]));
}

#[tokio::test]
async fn applying_everything_leaves_a_rolled_back_version_to_its_own_press() {
    let fixture = Fixture::installed("agent-ready").await;
    fixture.publish(json!([fixture_agent("agent-crash", "1.1.0")]));
    let (_, refused) = fixture
        .post(
            "/v2/updates/agent/fixture-agent/apply",
            json!({"operation_id": "press-2"}),
        )
        .await;
    let (_, before) = fixture.get("/v2/agents").await;

    let (status, report) = fixture
        .post("/v2/updates/apply", json!({"operation_id": "press-3"}))
        .await;
    let (_, after) = fixture.get("/v2/agents").await;

    assert_eq!(refused["update"]["state"], "failed", "{refused}");
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["updates"][0]["state"], "failed");
    assert_eq!(after["agents"][0]["version"], "1.0.0");
    assert_eq!(
        after["agents"][0]["update"], before["agents"][0]["update"],
        "{after}"
    );
}

#[tokio::test]
async fn while_the_owner_is_away_neither_press_updates_anything() {
    let fixture = Fixture::new(json!([fixture_agent("agent-ready", "1.0.0")])).await;
    let (away, turned_on) = fixture.post("/v2/away/on", json!({})).await;

    let mut answers = Vec::new();
    for path in ["/v2/updates/apply", "/v2/updates/agent/fixture-agent/apply"] {
        answers.push(fixture.post(path, json!({"operation_id": "press-1"})).await);
    }
    let (_, agents) = fixture.get("/v2/agents").await;

    assert_eq!(away, StatusCode::OK, "{turned_on}");
    for (status, body) in answers {
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
    }
    assert_eq!(agents["agents"], json!([]), "{agents}");
}
