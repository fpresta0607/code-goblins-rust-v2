#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    controller::write_json, resources::ResourcePolicy, session::SessionService,
    workflow::WorkflowService,
};
use goblinsd::{
    application::Application,
    control::{ConnectionInfo, Control, router},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    net::SocketAddr,
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};
use tempfile::TempDir;
use tower::ServiceExt;

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const OWNER_TOKEN: &str = "engine-owner-token";

fn write_executable(path: &Path, contents: &str) {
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
        .write_all(contents.as_bytes())
        .unwrap();
    assert!(writer.wait().unwrap().success());
}

struct Engine {
    sessions: Arc<SessionService>,
    application: Arc<Application>,
    app: Router,
    address: SocketAddr,
}

impl Engine {
    /// An engine on the state folder under `root`, listening on a new port.
    async fn start(root: &Path) -> Self {
        let tools = root.join("tools");
        if !tools.exists() {
            fs::create_dir(&tools).unwrap();
            write_executable(&tools.join("hc"), &PEER.replace("\r\n", "\n"));
        }
        let service = SessionService::open(
            &root.join("state"),
            &tools.join("hc"),
            "goblins-engine-test",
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
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let application = Application::open(
            service.clone(),
            std::env::current_exe().unwrap(),
            format!("http://{address}"),
        )
        .await
        .unwrap();
        let connection = ConnectionInfo {
            protocol_version: 1,
            address,
            instance: OWNER_TOKEN.into(),
            pid: std::process::id(),
        };
        write_json(&root.join("state/connection.json"), &connection).unwrap();
        let app = router(Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows: WorkflowService::open(service.clone()).await.unwrap(),
            connection,
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        Self {
            sessions: service,
            application,
            app,
            address,
        }
    }

    async fn stop(self) {
        let closed = self.sessions.store.when_closed();
        drop(self);
        tokio::time::timeout(Duration::from_secs(10), closed)
            .await
            .expect("the stopped engine lets go of its state");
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
            .header("Host", self.address.to_string())
            .header("Origin", format!("http://{}", self.address))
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

    async fn is_asked_to_stop(&self) -> bool {
        tokio::time::timeout(
            Duration::from_millis(100),
            self.application.engine_stop.requested(),
        )
        .await
        .is_ok()
    }
}

fn root() -> TempDir {
    tempfile::tempdir().unwrap()
}

#[tokio::test]
async fn drafts_and_the_tile_layout_survive_an_engine_restart_on_a_new_port() {
    let root = root();
    let first = Engine::start(root.path()).await;
    let drafts = json!([["ceo", "half a thought"]]).to_string();
    let layout = json!({"tiles": ["ceo", "git"]}).to_string();
    for (key, value) in [("goblins-drafts", &drafts), ("goblins-tiles", &layout)] {
        let (kept, body) = first
            .call(
                "PUT",
                "/v2/ui-state",
                Some(json!({"key": key, "value": value})),
            )
            .await;
        assert_eq!(kept, StatusCode::NO_CONTENT, "{body}");
    }
    let first_address = first.address;
    first.stop().await;

    let second = Engine::start(root.path()).await;
    let (status, read) = second.call("GET", "/v2/ui-state", None).await;

    assert_ne!(second.address, first_address);
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(
        read,
        json!({"entries": {"goblins-drafts": drafts, "goblins-tiles": layout}})
    );
}

#[tokio::test]
async fn home_state_is_the_owners_alone_and_a_bad_entry_is_refused() {
    let root = root();
    let engine = Engine::start(root.path()).await;

    let (read, _) = engine.send("GET", "/v2/ui-state", None, None).await;
    let (written, _) = engine
        .send(
            "PUT",
            "/v2/ui-state",
            Some(json!({"key": "goblins-drafts", "value": "[]"})),
            Some("stale-token"),
        )
        .await;
    let (named, refusal) = engine
        .call(
            "PUT",
            "/v2/ui-state",
            Some(json!({"key": "../goblins", "value": "[]"})),
        )
        .await;
    let (_, entries) = engine.call("GET", "/v2/ui-state", None).await;

    assert_eq!(read, StatusCode::FORBIDDEN);
    assert_eq!(written, StatusCode::FORBIDDEN);
    assert_eq!(named, StatusCode::BAD_REQUEST, "{refusal}");
    assert!(refusal["error"].as_str().unwrap().contains("Home entry"));
    assert_eq!(entries, json!({"entries": {}}));
}

#[tokio::test]
async fn an_idle_engine_stops_and_takes_no_new_work_while_it_stops() {
    let root = root();
    let engine = Engine::start(root.path()).await;

    let (status, answer) = engine
        .call("POST", "/v2/engine/stop-when-quiet", None)
        .await;
    let (late, refusal) = engine
        .call(
            "PUT",
            "/v2/ui-state",
            Some(json!({"key": "goblins-drafts", "value": "[]"})),
        )
        .await;
    let (read, _) = engine.call("GET", "/v2/ui-state", None).await;

    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer, json!({"stopped": true}));
    assert!(engine.is_asked_to_stop().await);
    assert_eq!(late, StatusCode::SERVICE_UNAVAILABLE, "{refusal}");
    assert_eq!(
        read,
        StatusCode::OK,
        "reading stays open until the engine is gone"
    );
}

#[tokio::test]
async fn an_engine_with_queued_work_keeps_running_and_says_what_it_waits_for() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let (queued, session) = engine
        .call(
            "POST",
            "/v2/sessions",
            Some(json!({
                "id": "queued-job",
                "cwd": root.path(),
                "argv": ["/bin/sleep", "30"],
            })),
        )
        .await;
    assert!(queued.is_success(), "{session}");

    let (status, answer) = engine
        .call("POST", "/v2/engine/stop-when-quiet", None)
        .await;
    let (after, _) = engine
        .call(
            "PUT",
            "/v2/ui-state",
            Some(json!({"key": "goblins-drafts", "value": "[]"})),
        )
        .await;

    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert_eq!(answer["queued_jobs"], 1, "{answer}");
    assert_eq!(answer["active_jobs"], 0, "{answer}");
    assert_eq!(answer["turns"], 0, "{answer}");
    assert!(!engine.is_asked_to_stop().await);
    assert_eq!(
        after,
        StatusCode::NO_CONTENT,
        "a refused stop lifts its fence"
    );
}

#[tokio::test]
async fn only_the_owner_stops_the_engine() {
    let root = root();
    let engine = Engine::start(root.path()).await;

    let (status, _) = engine
        .send("POST", "/v2/engine/stop-when-quiet", None, None)
        .await;

    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(!engine.is_asked_to_stop().await);
}
