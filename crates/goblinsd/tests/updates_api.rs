#![cfg(target_os = "linux")]

mod support;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    agents::{AgentConfig, AgentError, Fetch, FetchFuture},
    auto_update::UpdatePreference,
    resources::ResourcePolicy,
    session::SessionService,
    updates::{
        AutomaticPass, Kind, Part, PendingUpdate, UpdateState, UpdatesReport, apply_automatically,
    },
    workflow::WorkflowService,
};
use goblinsd::{
    control::{ConnectionInfo, Control, router, tick},
    updates_api::{check_and_apply, may_update_by_itself},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::BTreeMap,
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Duration,
};
use tempfile::TempDir;
use tower::ServiceExt;

const FAKE_NPM: &str = include_str!("../../goblins-core/tests/fixtures/fake_npm.py");
const FAKE_AGENT: &str = include_str!("../../goblins-core/tests/fixtures/acp_agent.py");
const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const REGISTRY_URL: &str = "https://registry.fixture.invalid/registry.json";
const PACKAGES: &str = "https://packages.fixture.invalid";
const OWNER_TOKEN: &str = "updates-test-instance";

fn script(source: &str) -> String {
    source.replace("\r\n", "\n")
}

type FetchPause = (
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::oneshot::Receiver<()>,
);

#[derive(Default)]
struct LocalFetch {
    pause: Mutex<Option<FetchPause>>,
    documents: Mutex<BTreeMap<String, PathBuf>>,
}

impl Fetch for LocalFetch {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, _limit: u64) -> FetchFuture<'a> {
        Box::pin(async move {
            let pause = self.pause.lock().unwrap().take();
            if let Some((started, release)) = pause {
                started.send(()).unwrap();
                release.await.unwrap();
            }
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
    control: Control,
    fetch: Arc<LocalFetch>,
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
        Self::with(agents, |_| {}).await
    }

    async fn with(agents: Value, configure: impl FnOnce(&mut AgentConfig)) -> Self {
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
            support::write_executable(&path("tools").join(name), source, "700");
        }
        let fetch = Arc::new(LocalFetch::default());
        fetch
            .documents
            .lock()
            .unwrap()
            .insert(REGISTRY_URL.into(), path("registry.json"));
        let mut config = AgentConfig {
            npm: path("tools/npm"),
            registry_url: REGISTRY_URL.into(),
            fetch: fetch.clone(),
            registry_max_age: std::time::Duration::ZERO,
            probe_timeout: std::time::Duration::from_secs(60),
            package_registry_url: PACKAGES.into(),
            ..AgentConfig::default()
        };
        configure(&mut config);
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
            config,
            goblins_core::secrets::StoreChoice::File {
                directory: path("secrets"),
            },
        )
        .await
        .unwrap();
        let control = Control {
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
        };
        let fixture = Self {
            root,
            app: router(control.clone()),
            control,
            fetch,
        };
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

    async fn recorded(programs: Value) -> Self {
        let fixture = Self::with(json!([fixture_agent("agent-ready", "1.0.0")]), |config| {
            config.agent_programs = programs.to_string();
        })
        .await;
        let state = fixture.root.path().join("state").canonicalize().unwrap();
        let folder = state.join("agents/fixture-agent/1.0.0");
        let package = folder.join("node_modules/@fixture/fixture-agent");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&package)
            .unwrap();
        fs::write(
            package.join("package.json"),
            json!({"name": "@fixture/fixture-agent", "version": "1.0.0"}).to_string(),
        )
        .unwrap();
        let install = json!({
            "agent_id": "fixture-agent", "name": "Fixture Agent", "version": "1.0.0",
            "state": "installed", "distribution": "npx", "source": "@fixture/fixture-agent@1.0.0",
            "registry": "live", "checksum": null, "directory": folder,
            "program": folder.join("node_modules/.bin/fixture-agent"), "arguments": [],
            "environment": {}, "error": null, "started_at_ms": 1, "finished_at_ms": 2
        });
        let status = json!({
            "id": "fixture-agent", "name": "Fixture Agent", "state": "ready", "version": "1.0.0",
            "reason": null, "updated_at_ms": 2
        });
        let database = rusqlite::Connection::open(state.join("state.sqlite3")).unwrap();
        database
            .execute(
                "INSERT INTO agent_installs(agent_id,version,record) VALUES('fixture-agent','1.0.0',?1)",
                [install.to_string()],
            )
            .unwrap();
        database
            .execute(
                "INSERT INTO agent_status(agent_id,record) VALUES('fixture-agent',?1)",
                [status.to_string()],
            )
            .unwrap();
        fixture
    }

    fn offer(&self, package: &str, version: &str) {
        let file = self
            .root
            .path()
            .join(format!("offer-{}.json", package.replace('/', "-")));
        fs::write(
            &file,
            json!({"name": package, "version": version}).to_string(),
        )
        .unwrap();
        self.fetch
            .documents
            .lock()
            .unwrap()
            .insert(format!("{PACKAGES}/{package}/latest"), file);
    }

    fn operations(&self) -> Vec<(String, String)> {
        let database =
            rusqlite::Connection::open(self.root.path().join("state/state.sqlite3")).unwrap();
        let mut statement = database
            .prepare("SELECT operation_id,kind FROM agent_operations WHERE agent_id='fixture-agent' AND kind='update' ORDER BY created_at_ms")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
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
    let app = answers[0].1["error"].as_str().unwrap();
    assert!(app.contains("Update Code Goblins"), "{app}");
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

    let (_, cards) = fixture.get("/v2/cards").await;
    let updates = cards["cards"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|card| card["kind"] == "update_ready")
        .collect::<Vec<_>>();
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0]["version"], "1.1.0");
    assert_eq!(fixture.get("/v2/cards").await.1, cards);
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
            "installed_version": "1.0.0", "available_version": "1.1.0", "part": "adapter",
            "summary": "", "state": "ready", "is_restart_required": false
        }])
    );
    assert_eq!(
        parts(&offered, "agent", "fixture-agent"),
        ["program", "packages"]
    );
}

#[tokio::test]
async fn an_update_the_automatic_pass_refused_shows_on_its_row_with_the_reason() {
    let fixture = Fixture::recorded(packaged()).await;
    fixture.publish(json!([fixture_agent("agent-ready", "1.1.0")]));
    fixture
        .control
        .app
        .automatic_refusals
        .record(&AutomaticPass {
            refused: vec![goblins_core::updates::Refused {
                update: ready_adapter("fixture-agent"),
                error: AgentError::Failed("the new version did not pass its check".into()),
            }],
            ..AutomaticPass::default()
        });

    let (status, report) = fixture.get("/v2/updates").await;

    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["updates"][0]["id"], "fixture-agent", "{report}");
    assert_eq!(report["updates"][0]["state"], "failed", "{report}");
    assert_eq!(
        report["updates"][0]["reason"],
        "Not updated by itself: the new version did not pass its check"
    );
}

#[tokio::test]
async fn a_failed_card_refresh_does_not_undo_a_successful_update() {
    let fixture = Fixture::installed("agent-ready").await;
    fixture.publish(json!([fixture_agent("agent-ready", "1.1.0")]));
    fixture
        .state_database()
        .execute("DROP TABLE ready_updates_v1", [])
        .unwrap();

    let (status, reply) = fixture
        .post(
            "/v2/updates/agent/fixture-agent/apply",
            json!({"operation_id":"press-2"}),
        )
        .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(reply["is_adapter_current"], true);
    assert_eq!(reply["update"]["installed_version"], "1.1.0");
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

const PACKAGED_PROGRAM: &str = r#"{"fixture-agent": {"kind": "package", "name": "Fixture CLI", "package": "@fixture/fixture-agent"}}"#;

fn packaged() -> Value {
    serde_json::from_str(PACKAGED_PROGRAM).unwrap()
}

#[tokio::test]
async fn the_report_lists_an_agents_program_beside_its_current_adapter_with_both_versions() {
    let fixture = Fixture::recorded(packaged()).await;
    fixture.offer("@fixture/fixture-agent", "1.2.0");

    let (status, report) = fixture.get("/v2/updates").await;

    assert_eq!(status, StatusCode::OK, "{report}");
    let updates = report["updates"].as_array().unwrap();
    assert_eq!(updates.len(), 1, "{report}");
    let program = &updates[0];
    assert_eq!(
        (
            &program["kind"],
            &program["id"],
            &program["part"],
            &program["name"]
        ),
        (
            &json!("agent"),
            &json!("fixture-agent"),
            &json!("program"),
            &json!("Fixture CLI")
        )
    );
    assert_eq!(program["installed_version"], "1.0.0");
    assert_eq!(program["available_version"], "1.2.0");
    assert_eq!(program["state"], "elsewhere");
    assert!(
        program["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty())
    );
    assert_eq!(parts(&report, "agent", "fixture-agent"), ["packages"]);
}

#[tokio::test]
async fn a_program_press_uses_only_the_catalog_command_and_replays_without_running_it_again() {
    let fixture = Fixture::with(json!([fixture_agent("agent-ready", "1.0.0")]), |config| {
        config.agent_programs = json!({"fixture-agent": {
            "kind": "owner", "name": "Fixture CLI", "program": "cat",
            "version_arguments": ["program-version"], "package": "fixture-cli",
            "update_command": ["npm", "install", "--global", "fixture-cli"]
        }})
        .to_string();
    })
    .await;
    let (installed, body) = fixture
        .post(
            "/v2/agents/fixture-agent/install",
            json!({"operation_id":"install"}),
        )
        .await;
    assert_eq!(installed, StatusCode::OK, "{body}");
    let root = fixture.root.path();
    let version = root.join("state/agents/fixture-agent/home/default/program-version");
    fs::write(&version, "1.0.0").unwrap();
    fixture.offer("fixture-cli", "1.2.0");
    support::write_executable(
        &root.join("tools/npm"),
        r#"#!/bin/sh
set -eu
[ "$*" = "install --global fixture-cli" ]
root=$(dirname "$0")/..
echo called >> "$root/calls"
echo 1.2.0 > "$root/state/agents/fixture-agent/home/default/program-version"
"#,
        "700",
    );
    let path = "/v2/updates/agent/fixture-agent/apply";
    let request = json!({"operation_id": "owner-press", "program_version": "1.2.0"});
    let (stale, _) = fixture
        .post(
            path,
            json!({"operation_id":"old", "program_version":"1.1.0"}),
        )
        .await;
    let (injected, _) = fixture
        .post(
            path,
            json!({"operation_id":"bad", "program_version":"1.2.0", "update_command":["other"]}),
        )
        .await;
    assert_eq!(stale, StatusCode::CONFLICT);
    assert_eq!(injected, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(!root.join("calls").exists());

    let (status, reply) = fixture.post(path, request.clone()).await;
    let replay = fixture.post(path, request).await;

    assert_eq!(status, StatusCode::OK, "{reply}");
    assert_eq!(reply["installed_version"], "1.2.0");
    assert_eq!(replay, (status, reply));
    assert_eq!(fs::read_to_string(root.join("calls")).unwrap(), "called\n");
    let (_, report) = fixture.get("/v2/updates").await;
    assert_eq!(report["updates"], json!([]), "{report}");
}

#[tokio::test]
async fn a_program_whose_offer_cannot_be_read_is_unchecked_with_the_reason() {
    let fixture = Fixture::recorded(packaged()).await;

    let (status, report) = fixture.get("/v2/updates").await;

    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(report["updates"], json!([]), "{report}");
    let program = report["unchecked"]
        .as_array()
        .unwrap()
        .iter()
        .find(|part| part["id"] == "fixture-agent" && part["part"] == "program")
        .unwrap();
    assert_eq!(program["installed_version"], "1.0.0");
    assert!(
        program["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("package registry")),
        "{program}"
    );
}

#[tokio::test]
async fn the_periodic_check_reads_programs_and_applies_nothing_while_the_preference_is_off() {
    let fixture = Fixture::recorded(packaged()).await;
    fixture.offer("@fixture/fixture-agent", "1.2.0");
    fixture.publish(json!([fixture_agent("agent-ready", "1.1.0")]));

    let pass = check_and_apply(&fixture.control).await.unwrap();
    let programs = fixture.control.app.agents.programs().await.unwrap();

    assert!(pass.applied.is_empty() && pass.refused.is_empty());
    assert_eq!(programs.len(), 1);
    assert_eq!(programs[0].offered_version.as_deref(), Some("1.2.0"));
    assert!(fixture.operations().is_empty());
}

#[tokio::test]
async fn while_the_owner_is_away_the_periodic_check_updates_nothing_by_itself() {
    let fixture = Fixture::recorded(packaged()).await;
    fixture.publish(json!([fixture_agent("agent-ready", "1.1.0")]));
    let (set, _) = fixture
        .post("/v2/updates/preference", json!({"is_automatic": true}))
        .await;
    let (away, turned_on) = fixture.post("/v2/away/on", json!({})).await;

    let refused = check_and_apply(&fixture.control).await;

    assert_eq!(set, StatusCode::OK);
    assert_eq!(away, StatusCode::OK, "{turned_on}");
    assert!(refused.is_err());
    assert!(fixture.operations().is_empty());
}

#[tokio::test]
async fn with_the_preference_on_an_idle_agent_goes_through_the_press_path_once_per_check() {
    let fixture = Fixture::recorded(packaged()).await;
    fixture.publish(json!([fixture_agent("agent-ready", "1.1.0")]));
    let (set, _) = fixture
        .post("/v2/updates/preference", json!({"is_automatic": true}))
        .await;

    let pass = check_and_apply(&fixture.control).await.unwrap();
    let operations = fixture.operations();

    assert_eq!(set, StatusCode::OK);
    assert_eq!(operations.len(), 1, "{operations:?}");
    assert!(operations[0].0.starts_with("auto."), "{operations:?}");
    assert_eq!(pass.stopped, None);
    match (&pass.applied[..], &pass.refused[..]) {
        ([applied], []) => {
            assert!(applied.is_adapter_current, "{applied:?}");
            assert_eq!(applied.update.installed_version, "1.1.0");
        }
        ([], [refused]) => {
            assert_eq!(
                (refused.update.id.as_str(), refused.update.part),
                ("fixture-agent", Part::Adapter)
            );
            assert!(
                matches!(&refused.error, AgentError::Unsupported(reason) if reason.contains("sandbox")),
                "only a host without the agent sandbox may refuse this update: {refused:?}"
            );
        }
        _ => panic!("one check applies or refuses the one ready adapter: {pass:?}"),
    }
}

fn ready_adapter(id: &str) -> PendingUpdate {
    PendingUpdate {
        kind: Kind::Agent,
        id: id.into(),
        part: Part::Adapter,
        name: id.into(),
        installed_version: "1.0.0".into(),
        available_version: "1.1.0".into(),
        summary: String::new(),
        state: UpdateState::Ready,
        reason: None,
        is_restart_required: false,
    }
}

fn ghost_then_fixture() -> UpdatesReport {
    UpdatesReport {
        app_version: "2.0.0".into(),
        checked_at_ms: Some(42),
        updates: vec![ready_adapter("ghost-agent"), ready_adapter("fixture-agent")],
        unchecked: Vec::new(),
    }
}

const AUTOMATIC: UpdatePreference = UpdatePreference { is_automatic: true };

fn refused_ids(pass: &AutomaticPass) -> Vec<&str> {
    pass.refused
        .iter()
        .map(|refused| refused.update.id.as_str())
        .collect()
}

#[tokio::test]
async fn turning_away_on_or_the_preference_off_mid_pass_stops_the_agents_after_it() {
    let turn_off: [(&str, Value); 2] = [
        ("/v2/away/on", json!({})),
        ("/v2/updates/preference", json!({"is_automatic": false})),
    ];
    for (path, body) in turn_off {
        let fixture = Fixture::recorded(packaged()).await;
        fixture.publish(json!([fixture_agent("agent-ready", "1.1.0")]));
        let (set, _) = fixture
            .post("/v2/updates/preference", json!({"is_automatic": true}))
            .await;
        let gates = Cell::new(0);

        let pass = apply_automatically(
            &fixture.control.app.agents,
            &ghost_then_fixture(),
            AUTOMATIC,
            || {
                gates.set(gates.get() + 1);
                let is_second = gates.get() == 2;
                let (fixture, body) = (&fixture, body.clone());
                async move {
                    if is_second {
                        let (status, answer) = fixture.post(path, body).await;
                        assert_eq!(status, StatusCode::OK, "{answer}");
                    }
                    may_update_by_itself(&fixture.control).await
                }
            },
        )
        .await;

        assert_eq!(set, StatusCode::OK);
        assert_eq!(gates.get(), 2, "{path}");
        assert_eq!(refused_ids(&pass), ["ghost-agent"], "{path}");
        assert!(pass.applied.is_empty(), "{path}");
        assert!(pass.stopped.is_some(), "{path}");
        assert!(fixture.operations().is_empty(), "{path}");
    }
}

#[tokio::test]
async fn an_error_mid_pass_keeps_what_the_pass_already_did() {
    let fixture = Fixture::recorded(packaged()).await;
    let state = fixture.root.path().join("state/state.sqlite3");
    let gates = Cell::new(0);

    let pass = apply_automatically(
        &fixture.control.app.agents,
        &ghost_then_fixture(),
        AUTOMATIC,
        || {
            gates.set(gates.get() + 1);
            rusqlite::Connection::open(&state)
                .unwrap()
                .execute(
                    "INSERT OR REPLACE INTO agent_status(agent_id,record) VALUES('broken',?1)",
                    [json!({"not": "a status"}).to_string()],
                )
                .unwrap();
            async { Ok(()) }
        },
    )
    .await;

    assert_eq!(gates.get(), 1);
    assert_eq!(refused_ids(&pass), ["ghost-agent"]);
    assert!(
        pass.stopped.as_deref().is_some_and(
            |reason| reason.starts_with("which agents are in a turn could not be read")
        ),
        "{pass:?}"
    );
    assert!(fixture.operations().is_empty());
}

#[tokio::test]
async fn each_automatic_check_applies_under_its_own_automatic_operation() {
    let fixture = Fixture::recorded(packaged()).await;
    let mut passes = Vec::new();

    for (checked_at_ms, offered) in [(1, "1.1.0"), (2, "1.2.0")] {
        fixture.publish(json!([fixture_agent("agent-ready", offered)]));
        let report = UpdatesReport {
            checked_at_ms: Some(checked_at_ms),
            updates: vec![PendingUpdate {
                available_version: offered.into(),
                ..ready_adapter("fixture-agent")
            }],
            ..ghost_then_fixture()
        };
        passes.push(
            apply_automatically(&fixture.control.app.agents, &report, AUTOMATIC, || async {
                Ok(())
            })
            .await,
        );
    }
    let operations = fixture.operations();

    for pass in &passes {
        assert_eq!(pass.applied.len() + pass.refused.len(), 1, "{pass:?}");
        assert_eq!(pass.stopped, None);
    }
    assert_eq!(operations.len(), 2, "{operations:?}");
    assert!(
        operations
            .iter()
            .all(|(operation, _)| operation.starts_with("auto.")),
        "{operations:?}"
    );
    assert_ne!(operations[0].0, operations[1].0);
}

#[tokio::test]
async fn the_engine_tick_starts_the_periodic_check_with_the_preference_off() {
    let fixture = Fixture::recorded(packaged()).await;
    fixture.offer("@fixture/fixture-agent", "1.2.0");
    fixture.publish(json!([fixture_agent("agent-ready", "1.1.0")]));
    let agents = &fixture.control.app.agents;
    let before = agents.programs().await.unwrap();

    tick(&fixture.control).await;
    tokio::time::timeout(
        Duration::from_secs(10),
        fixture.control.app.engine_stop.drain(),
    )
    .await
    .unwrap();
    let programs = agents.programs().await.unwrap();

    assert!(before.is_empty(), "{before:?}");
    assert_eq!(programs.len(), 1, "{programs:?}");
    assert_eq!(programs[0].offered_version.as_deref(), Some("1.2.0"));
    assert!(fixture.operations().is_empty());
}

#[tokio::test]
async fn a_quiet_stop_waits_for_the_periodic_check_the_tick_started() {
    let fixture = Fixture::recorded(packaged()).await;
    fixture.offer("@fixture/fixture-agent", "1.2.0");
    fixture.publish(json!([fixture_agent("agent-ready", "1.1.0")]));
    let agents = &fixture.control.app.agents;

    tick(&fixture.control).await;
    let (stopped, answer) = fixture.post("/v2/engine/stop-if-quiet", json!({})).await;
    tokio::time::timeout(
        Duration::from_secs(10),
        fixture.control.app.engine_stop.drain(),
    )
    .await
    .unwrap();
    let programs = agents.programs().await.unwrap();

    assert_eq!(stopped, StatusCode::OK, "{answer}");
    assert_eq!(
        programs.len(),
        1,
        "the stop returned while the check it did not wait for was still running: {programs:?}"
    );
}

#[tokio::test]
async fn an_abandoned_manual_update_stays_tracked_through_shutdown() {
    let fixture = Fixture::installed("agent-ready").await;
    fixture.publish(json!([fixture_agent("agent-ready", "1.1.0")]));
    let (started, ready) = tokio::sync::oneshot::channel();
    let (finish, release) = tokio::sync::oneshot::channel();
    *fixture.fetch.pause.lock().unwrap() = Some((started, release));
    let mut request = Box::pin(fixture.post(
        "/v2/updates/agent/fixture-agent/apply",
        json!({"operation_id":"press-2"}),
    ));
    tokio::time::timeout(Duration::from_secs(10), async {
        tokio::select! {
            result = &mut request => panic!("update returned early: {result:?}"),
            result = ready => result.unwrap(),
        }
    })
    .await
    .unwrap();
    drop(request);

    let (status, _) = fixture.post("/v2/engine/stop-if-quiet", json!({})).await;
    let mut draining = Box::pin(fixture.control.app.engine_stop.drain());
    let is_waiting = futures_util::poll!(&mut draining).is_pending();
    finish.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(20), draining)
        .await
        .unwrap();

    assert_eq!(status, StatusCode::OK);
    assert!(is_waiting);
    let current = fixture
        .control
        .app
        .agents
        .status("fixture-agent")
        .await
        .unwrap();
    assert_eq!(current.version.as_deref(), Some("1.1.0"));
}

const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

fn app_row(report: &Value) -> Option<&Value> {
    report["updates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["kind"] == "app")
}

fn app_part(report: &Value) -> Option<&Value> {
    report["unchecked"]
        .as_array()
        .unwrap()
        .iter()
        .find(|part| part["kind"] == "app")
}

#[tokio::test]
async fn the_shells_report_of_a_return_shows_on_the_app_row_with_its_reason() {
    let fixture = Fixture::new(json!([])).await;
    let returned = json!({
        "version": "9.0.0", "previous_version": ENGINE_VERSION, "outcome": "returned",
        "reason": "the new engine did not start: it exited before it answered"
    });

    let (status, recorded) = fixture.post("/v2/updates/app/report", returned).await;
    let (_, report) = fixture.get("/v2/updates").await;

    assert_eq!(status, StatusCode::OK, "{recorded}");
    assert_eq!(recorded["recorded"]["outcome"], "returned");
    let row = app_row(&report).unwrap_or_else(|| panic!("{report}"));
    assert_eq!(row["state"], "failed");
    assert_eq!(row["installed_version"], ENGINE_VERSION);
    assert_eq!(row["available_version"], "9.0.0");
    let reason = row["reason"].as_str().unwrap();
    assert!(
        reason.contains("returned to") && reason.contains("exited before it answered"),
        "{reason}"
    );
    assert!(app_part(&report).is_none(), "{report}");
}

#[tokio::test]
async fn a_switch_and_then_a_refusal_each_replace_the_last_app_outcome() {
    let fixture = Fixture::new(json!([])).await;
    let switched =
        json!({"version": ENGINE_VERSION, "previous_version": "1.9.0", "outcome": "switched"});
    let refused = json!({
        "version": "9.0.0", "previous_version": ENGINE_VERSION, "outcome": "refused",
        "reason": "the package's signature was refused"
    });

    let (switched_status, _) = fixture.post("/v2/updates/app/report", switched).await;
    let (_, after_switch) = fixture.get("/v2/updates").await;
    let (refused_status, _) = fixture.post("/v2/updates/app/report", refused).await;
    let (_, after_refusal) = fixture.get("/v2/updates").await;

    assert_eq!(switched_status, StatusCode::OK);
    assert!(app_row(&after_switch).is_none(), "{after_switch}");
    let part = app_part(&after_switch).unwrap();
    assert!(
        part["reason"]
            .as_str()
            .unwrap()
            .contains(&format!("from 1.9.0 to {ENGINE_VERSION}")),
        "{part}"
    );
    assert_eq!(refused_status, StatusCode::OK);
    let row = app_row(&after_refusal).unwrap();
    assert_eq!(row["state"], "failed");
    assert!(
        row["reason"]
            .as_str()
            .unwrap()
            .contains("signature was refused")
    );
}

#[tokio::test]
async fn an_app_report_is_checked_strictly_and_needs_the_owner_token() {
    let fixture = Fixture::new(json!([])).await;
    let switched =
        json!({"version": ENGINE_VERSION, "previous_version": "1.9.0", "outcome": "switched"});
    let mut extra = switched.clone();
    extra["installed_by"] = json!("someone");
    let cases = [
        (extra, StatusCode::UNPROCESSABLE_ENTITY),
        (
            json!({"version": ENGINE_VERSION, "previous_version": "1.9.0"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"version": ENGINE_VERSION, "previous_version": "1.9.0", "outcome": "switched", "reason": "why"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"version": "9.0.0", "previous_version": ENGINE_VERSION, "outcome": "refused", "reason": "a\nb"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"version": "1.9.0", "previous_version": ENGINE_VERSION, "outcome": "refused", "reason": "older"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"version": "9.0.0", "previous_version": "8.0.0", "outcome": "switched"}),
            StatusCode::CONFLICT,
        ),
    ];

    for (body, expected) in cases {
        let (status, answer) = fixture.post("/v2/updates/app/report", body.clone()).await;

        assert_eq!(status, expected, "{body}: {answer}");
    }
    let (unowned, _) = fixture
        .call("POST", "/v2/updates/app/report", None, Some(switched))
        .await;
    let (_, report) = fixture.get("/v2/updates").await;

    assert_eq!(unowned, StatusCode::FORBIDDEN);
    assert!(app_row(&report).is_none(), "{report}");
    assert!(
        !app_part(&report).unwrap()["reason"]
            .as_str()
            .unwrap()
            .contains("last app update"),
        "{report}"
    );
}

const STOP: &str = "/v2/engine/stop-when-quiet";

impl Fixture {
    fn state_database(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.root.path().join("state/state.sqlite3")).unwrap()
    }

    fn start_operation(&self) {
        self.state_database()
            .execute(
                "INSERT INTO agent_operations(operation_id,agent_id,kind,request,state,outcome,created_at_ms,updated_at_ms)
                 VALUES('busy-1','fixture-agent','update','{}','running','null',1,1)",
                [],
            )
            .unwrap();
    }

    fn finish_operation(&self) {
        self.state_database()
            .execute(
                "UPDATE agent_operations SET state='succeeded' WHERE operation_id='busy-1'",
                [],
            )
            .unwrap();
    }

    async fn ticked_until_stopping(&self) -> bool {
        let stop = &self.control.app.stop_when_quiet;
        for _ in 0..200 {
            tick(&self.control).await;
            if stop.is_stopping() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        false
    }
}

#[tokio::test]
async fn a_quiet_engine_asked_to_stop_when_quiet_stops_at_once() {
    let fixture = Fixture::new(json!([])).await;
    let stop = fixture.control.app.stop_when_quiet.clone();

    let before = stop.is_stopping();
    let (status, answer) = fixture.post(STOP, json!({})).await;
    let stopped = tokio::time::timeout(Duration::from_secs(5), stop.stopped()).await;

    assert!(!before);
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer, json!({"state": "stopping"}));
    assert!(stopped.is_ok());
}

#[tokio::test]
async fn a_busy_engine_waits_refusing_nothing_and_stops_once_the_work_ends() {
    let fixture = Fixture::new(json!([])).await;
    let stop = fixture.control.app.stop_when_quiet.clone();
    fixture.start_operation();

    let (status, first) = fixture.post(STOP, json!({})).await;
    let (again, second) = fixture.post(STOP, json!({})).await;
    let (still_open, report) = fixture.get("/v2/updates").await;
    let early = fixture.ticked_until_stopping().await;
    fixture.finish_operation();
    let later = fixture.ticked_until_stopping().await;
    let (after, last) = fixture.post(STOP, json!({})).await;

    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(first["state"], "waiting");
    assert_eq!(
        first["waiting_for"],
        json!(["the update of agent fixture-agent is under way"])
    );
    assert_eq!((again, &second), (StatusCode::OK, &first));
    assert_eq!(still_open, StatusCode::OK, "{report}");
    assert!(!early, "the engine stopped while an update was under way");
    assert!(later, "the engine did not stop once the update ended");
    assert!(
        tokio::time::timeout(Duration::from_secs(5), stop.stopped())
            .await
            .is_ok()
    );
    assert_eq!(
        (after, last),
        (StatusCode::OK, json!({"state": "stopping"}))
    );
}

#[tokio::test]
async fn the_engine_tick_never_stops_an_engine_no_one_asked_to_stop() {
    let fixture = Fixture::new(json!([])).await;

    let stopped = fixture.ticked_until_stopping().await;
    let (unowned, _) = fixture.call("POST", STOP, None, None).await;

    assert!(!stopped);
    assert_eq!(unowned, StatusCode::FORBIDDEN);
    assert!(!fixture.control.app.stop_when_quiet.is_asked());
}
