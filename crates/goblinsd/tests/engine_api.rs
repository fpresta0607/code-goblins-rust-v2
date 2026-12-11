#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    controller::write_json,
    harness::{ChatCreateRequest, TurnRequest},
    resources::ResourcePolicy,
    session::SessionService,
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

const STOP: &str = "/v2/engine/stop-when-quiet";

fn keep_draft() -> Option<Value> {
    Some(json!({"key": "goblins-drafts", "value": "[]"}))
}

async fn is_still_waiting<T>(future: &mut (impl std::future::Future<Output = T> + Unpin)) -> bool {
    tokio::time::timeout(Duration::ZERO, future).await.is_err()
}

#[tokio::test]
async fn a_request_admitted_before_the_stop_finishes_before_the_engine_is_called_quiet() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let admitted = engine.application.engine_stop.admit().unwrap();
    let mut stop = Box::pin(engine.call("POST", STOP, None));

    let is_waiting = is_still_waiting(&mut stop).await;
    let (late, refusal) = engine.call("PUT", "/v2/ui-state", keep_draft()).await;
    let asked_while_waiting = engine.is_asked_to_stop().await;
    drop(admitted);
    let (status, answer) = stop.await;

    assert!(is_waiting, "the stop waits for the work it admitted");
    assert_eq!(late, StatusCode::SERVICE_UNAVAILABLE, "{refusal}");
    assert!(!asked_while_waiting);
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(engine.is_asked_to_stop().await);
}

#[tokio::test]
async fn a_stop_dropped_while_it_waits_lifts_its_fence() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let admitted = engine.application.engine_stop.admit().unwrap();
    let mut stop = Box::pin(engine.call("POST", STOP, None));
    assert!(is_still_waiting(&mut stop).await);

    drop(stop);
    let (after, body) = engine.call("PUT", "/v2/ui-state", keep_draft()).await;

    assert_eq!(after, StatusCode::NO_CONTENT, "{body}");
    drop(admitted);
}

#[tokio::test]
async fn a_second_stop_is_refused_without_lifting_the_first_ones_fence() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let admitted = engine.application.engine_stop.admit().unwrap();
    let mut first = Box::pin(engine.call("POST", STOP, None));
    assert!(is_still_waiting(&mut first).await);

    let (second, refusal) = engine.call("POST", STOP, None).await;
    let (late, _) = engine.call("PUT", "/v2/ui-state", keep_draft()).await;
    drop(admitted);
    let (finished, answer) = first.await;

    assert_eq!(second, StatusCode::SERVICE_UNAVAILABLE, "{refusal}");
    assert_eq!(late, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(finished, StatusCode::OK, "{answer}");
    assert!(engine.is_asked_to_stop().await);
}

#[tokio::test]
async fn a_message_queued_with_no_turn_yet_keeps_the_engine_running() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let chats = &engine.application.chats;
    chats
        .grant_full_access("chat-one", root.path())
        .await
        .unwrap();
    let request: ChatCreateRequest = serde_json::from_value(json!({
        "id": "chat-one", "kind": "codex", "executable": "/bin/sh",
        "cwd": root.path(), "options": {"sandbox": {"mode": "full_access"}}
    }))
    .unwrap();
    chats.create(request).await.unwrap();
    chats
        .enqueue(
            "chat-one",
            TurnRequest {
                id: "later".into(),
                text: "Then this".into(),
            },
        )
        .await
        .unwrap();

    let (status, answer) = engine.call("POST", STOP, None).await;

    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert_eq!(answer["turns"], 0, "{answer}");
    assert_eq!(answer["queued_messages"], 1, "{answer}");
    assert!(!engine.is_asked_to_stop().await);
}

#[tokio::test]
async fn the_engine_says_what_it_is_running_and_only_to_its_owner() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let (idle_status, idle) = engine.call("GET", "/v2/engine/work", None).await;
    let (queued, session) = engine
        .call(
            "POST",
            "/v2/sessions",
            Some(json!({"id": "work-job", "cwd": root.path(), "argv": ["/bin/sleep", "30"]})),
        )
        .await;
    assert!(queued.is_success(), "{session}");

    let (busy_status, busy) = engine.call("GET", "/v2/engine/work", None).await;
    let (unauthorized, _) = engine
        .send("GET", "/v2/engine/work", None, Some("stale-token"))
        .await;

    assert_eq!(idle_status, StatusCode::OK, "{idle}");
    assert_eq!(
        [
            idle["turns"].clone(),
            idle["queued_messages"].clone(),
            idle["active_jobs"].clone(),
            idle["queued_jobs"].clone()
        ],
        [json!(0), json!(0), json!(0), json!(0)],
        "{idle}"
    );
    assert_eq!(busy_status, StatusCode::OK, "{busy}");
    assert_eq!(busy["queued_jobs"], 1, "{busy}");
    assert_eq!(unauthorized, StatusCode::FORBIDDEN);
    assert!(!engine.is_asked_to_stop().await, "looking never stops it");
}

fn never_finished(
    method: &str,
    path: &str,
    authorization: Option<(&str, &str)>,
    address: SocketAddr,
) -> Request<Body> {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("Host", address.to_string())
        .header("Origin", format!("http://{address}"))
        .header("Content-Type", "application/json");
    if let Some((name, value)) = authorization {
        request = request.header(name, value);
    }
    request
        .body(Body::from_stream(futures_util::stream::pending::<
            Result<axum::body::Bytes, std::io::Error>,
        >()))
        .unwrap()
}

#[tokio::test]
async fn a_request_that_never_sends_its_body_does_not_delay_a_quiet_stop() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let app = engine.app.clone();
    let request = never_finished(
        "PUT",
        "/v2/ui-state",
        Some(("X-Goblins-Token", OWNER_TOKEN)),
        engine.address,
    );
    let held = tokio::spawn(async move { app.oneshot(request).await });
    tokio::task::yield_now().await;

    let stopped =
        tokio::time::timeout(Duration::from_secs(5), engine.call("POST", STOP, None)).await;

    let (status, answer) = stopped.expect("the stop does not wait for a body that never comes");
    assert_eq!(status, StatusCode::OK, "{answer}");
    held.abort();
}

#[tokio::test]
async fn a_request_with_a_bad_credential_and_no_body_does_not_delay_a_quiet_stop() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let app = engine.app.clone();
    let request = never_finished(
        "POST",
        "/v2/agent/tools/call",
        Some(("Authorization", "Bearer not-a-capability")),
        engine.address,
    );
    let held = tokio::spawn(async move { app.oneshot(request).await });
    tokio::task::yield_now().await;

    let stopped =
        tokio::time::timeout(Duration::from_secs(5), engine.call("POST", STOP, None)).await;

    let (status, answer) = stopped.expect("the stop does not wait for an unauthenticated request");
    assert_eq!(status, StatusCode::OK, "{answer}");
    held.abort();
}

#[tokio::test]
async fn a_request_with_the_wrong_owner_token_is_refused_without_taking_a_permit() {
    let root = root();
    let engine = Engine::start(root.path()).await;

    let (status, _) = engine
        .send("PUT", "/v2/ui-state", keep_draft(), Some("stale-token"))
        .await;
    let admitted = engine.application.engine_stop.admit();

    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(admitted.is_some());
}

#[tokio::test]
async fn each_chats_draft_is_its_own_entry_and_an_empty_value_forgets_it() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    for (key, value) in [
        ("draft.ceo", "{\"at\":1}"),
        ("draft.pip", "{\"at\":2}"),
        ("draft.ceo", ""),
    ] {
        let (status, body) = engine
            .call(
                "PUT",
                "/v2/ui-state",
                Some(json!({"key": key, "value": value})),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    }

    let (_, read) = engine.call("GET", "/v2/ui-state", None).await;

    assert_eq!(read, json!({"entries": {"draft.pip": "{\"at\":2}"}}));
}
