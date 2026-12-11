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
};
use tempfile::TempDir;
use tower::ServiceExt;

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const OWNER_TOKEN: &str = "preference-owner-token";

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

struct Fixture {
    _root: TempDir,
    app: Router,
    address: SocketAddr,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        fs::create_dir(&tools).unwrap();
        write_executable(&tools.join("hc"), &PEER.replace("\r\n", "\n"));
        let service = SessionService::open(
            &root.path().join("state"),
            &tools.join("hc"),
            "goblins-preference-test",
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
        write_json(&root.path().join("state/connection.json"), &connection).unwrap();
        let app = router(Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows: WorkflowService::open(service.clone()).await.unwrap(),
            connection,
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        Self {
            _root: root,
            app,
            address,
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
}

#[tokio::test]
async fn the_automatic_update_preference_starts_off_and_keeps_what_the_owner_sets() {
    let fixture = Fixture::new().await;

    let (first, initial) = fixture.call("GET", "/v2/updates/preference", None).await;
    let (set, answer) = fixture
        .call(
            "POST",
            "/v2/updates/preference",
            Some(json!({"is_automatic": true})),
        )
        .await;
    let (_, kept) = fixture.call("GET", "/v2/updates/preference", None).await;

    assert_eq!(first, StatusCode::OK, "{initial}");
    assert_eq!(initial, json!({"is_automatic": false}));
    assert_eq!(set, StatusCode::OK, "{answer}");
    assert_eq!(answer, json!({"is_automatic": true}));
    assert_eq!(kept, json!({"is_automatic": true}));
}

#[tokio::test]
async fn the_preference_refuses_an_unknown_field_and_keeps_the_old_value() {
    let fixture = Fixture::new().await;

    let (status, _) = fixture
        .call(
            "POST",
            "/v2/updates/preference",
            Some(json!({"is_automatic": true, "includes_app": true})),
        )
        .await;
    let (_, kept) = fixture.call("GET", "/v2/updates/preference", None).await;

    assert!(status.is_client_error(), "{status}");
    assert_eq!(kept, json!({"is_automatic": false}));
}

#[tokio::test]
async fn the_preference_routes_refuse_a_caller_without_the_owner_token() {
    let fixture = Fixture::new().await;

    for (method, body) in [("GET", None), ("POST", Some(json!({"is_automatic": true})))] {
        let (status, _) = fixture
            .send(method, "/v2/updates/preference", body, None)
            .await;

        assert_eq!(status, StatusCode::FORBIDDEN, "{method}");
    }
}
