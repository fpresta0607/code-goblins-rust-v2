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
    control: Control,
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
        let control = Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows: WorkflowService::open(service.clone()).await.unwrap(),
            connection,
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        };
        let app = router(control.clone());
        Self {
            control,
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
        let mut body = body;
        if path == "/v2/ui-state"
            && let Some(entry) = &mut body
            && entry.get("base").is_none()
        {
            entry["base"] = json!("");
            entry["writer"] = json!("home");
            entry["sequence"] = json!(1);
        }
        self.send(method, path, body, Some(OWNER_TOKEN)).await
    }

    async fn assert_pending_while_chats_locked(&self, future: &mut (impl Future + Unpin)) {
        self.application
            .chats
            .when_quiet(Path::new("/"), |_| async {
                assert!(futures_util::poll!(future).is_pending());
                Ok::<_, goblins_core::harness::HarnessError>(())
            })
            .await
            .unwrap();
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
    let layout = json!({
        "root": {
            "type": "tile",
            "tile": {
                "id": "report",
                "content": {
                    "kind": "artifact",
                    "chatId": "ceo",
                    "turnId": "release",
                    "blockId": "release:2:1"
                }
            }
        },
        "maximizedId": "report"
    })
    .to_string();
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
        json!({"entries": {"goblins-drafts": drafts, "goblins-tiles": layout},"revisions":{"goblins-drafts":"home:1","goblins-tiles":"home:1"}})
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
    assert_eq!(entries, json!({"entries": {}, "revisions":{}}));
}

#[tokio::test]
async fn a_message_still_reading_its_body_at_stop_is_refused() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let chats = &engine.application.chats;
    chats
        .grant_full_access("chat-one", root.path())
        .await
        .unwrap();
    chats
        .create(
            serde_json::from_value(json!({
                "id": "chat-one", "kind": "codex", "executable": "/bin/sh",
                "cwd": root.path(), "options": {"sandbox": {"mode": "full_access"}}
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let (send, receive) = tokio::sync::oneshot::channel::<String>();
    let body = Body::from_stream(futures_util::stream::once(receive));
    let request = Request::builder()
        .method("POST")
        .uri("/v2/chats/chat-one/queue")
        .header("Host", engine.address.to_string())
        .header("Origin", format!("http://{}", engine.address))
        .header("Content-Type", "application/json")
        .header("X-Goblins-Token", OWNER_TOKEN)
        .body(body)
        .unwrap();
    let mut queued = Box::pin(engine.app.clone().oneshot(request));
    assert!(futures_util::poll!(&mut queued).is_pending());

    let (status, answer) = engine.call("POST", STOP, None).await;
    send.send(json!({"id":"later","text":"Next"}).to_string())
        .unwrap();
    let response = tokio::time::timeout(Duration::from_secs(5), queued)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(response.status(), StatusCode::CONFLICT);
    assert!(chats.pending_messages().await.unwrap().is_empty());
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
    let backup = root.path().join("backup");
    let (_, plan) = engine
        .call("GET", "/v2/storage/uninstall-plan?remove_data=true", None)
        .await;
    let (refused, _) = engine
        .call(
            "POST",
            "/v2/storage/uninstall",
            Some(json!({
                "path":backup,"remove_data":true,"confirmation":plan["confirmation"]
            })),
        )
        .await;
    assert_eq!(refused, StatusCode::CONFLICT);
    assert!(!backup.exists());

    let (status, answer) = engine.call("POST", "/v2/engine/stop-if-quiet", None).await;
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
        "a refused stop leaves the engine available"
    );
}

#[tokio::test]
async fn only_the_owner_stops_the_engine() {
    let root = root();
    let engine = Engine::start(root.path()).await;

    let (status, _) = engine
        .send("POST", "/v2/engine/stop-if-quiet", None, None)
        .await;

    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(!engine.is_asked_to_stop().await);
}

const STOP: &str = "/v2/engine/stop-if-quiet";

fn keep_draft() -> Option<Value> {
    Some(json!({"key": "goblins-drafts", "value": "[]"}))
}

#[tokio::test]
async fn one_stop_owns_the_decision_and_a_dropped_attempt_releases_it() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let mut first = Box::pin(engine.call("POST", STOP, None));
    engine.assert_pending_while_chats_locked(&mut first).await;

    let concurrent = engine.call("POST", STOP, None);
    let (second, refusal) = tokio::time::timeout(Duration::from_secs(5), concurrent)
        .await
        .expect("a concurrent stop must be refused without waiting for the first");
    drop(first);
    assert!(!engine.sessions.store.shutdown.is_cancelled());
    let (finished, answer) = engine.call("POST", STOP, None).await;

    assert_eq!(second, StatusCode::SERVICE_UNAVAILABLE, "{refusal}");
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

    engine.stop().await;
    let restarted = Engine::start(root.path()).await;
    let chats = &restarted.application.chats;
    assert_eq!(chats.pending_messages().await.unwrap().len(), 1);
    chats.tick().await.unwrap();
    assert!(chats.pending_messages().await.unwrap().is_empty());
    assert!(chats.has_turns("chat-one").await.unwrap());
    let (refused, counts) = restarted.call("POST", STOP, None).await;
    assert_eq!(refused, StatusCode::CONFLICT, "{counts}");
    assert_eq!(counts["turns"], 1);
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
async fn a_request_with_the_wrong_owner_token_is_refused() {
    let root = root();
    let engine = Engine::start(root.path()).await;

    let (status, _) = engine
        .send("PUT", "/v2/ui-state", keep_draft(), Some("stale-token"))
        .await;

    assert_eq!(status, StatusCode::FORBIDDEN);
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
                Some(json!({"key": key, "value": value, "base":if value.is_empty() {"home:1"} else {""}, "writer":"home", "sequence":if value.is_empty() {2} else {1}})),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    }

    let (_, read) = engine.call("GET", "/v2/ui-state", None).await;

    assert_eq!(read["entries"], json!({"draft.pip": "{\"at\":2}"}));
}

#[tokio::test]
async fn waiting_turn_message_and_session_refuse_admission_after_shutdown() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let chats = &engine.application.chats;
    let request = || TurnRequest {
        id: "late".into(),
        text: "Next".into(),
    };
    let mut turn = Box::pin(chats.turn("chat-one", request()));
    let mut message = Box::pin(chats.enqueue("chat-one", request()));
    let mut session = Box::pin(
        engine.sessions.start(
            serde_json::from_value(json!({
                "id":"late-job","cwd":root.path(),"argv":["/bin/true"],
                "resources":{"memory_bytes":1048576,"cpu_slots":1}
            }))
            .unwrap(),
        ),
    );

    tokio::time::timeout(Duration::from_secs(5), async {
        chats
            .when_quiet(Path::new("/"), |_| async {
                let _guard = engine.sessions.hold_admission().await;
                assert!(futures_util::poll!(&mut turn).is_pending());
                assert!(futures_util::poll!(&mut message).is_pending());
                assert!(futures_util::poll!(&mut session).is_pending());
                engine.sessions.store.shutdown.cancel();
                Ok::<_, goblins_core::harness::HarnessError>(())
            })
            .await
            .unwrap();
        let (turn, message, session) = tokio::join!(turn, message, session);
        let errors = [
            turn.err().map(|error| error.to_string()),
            message.err().map(|error| error.to_string()),
            session.err().map(|error| error.to_string()),
        ];
        assert!(
            errors.iter().all(|error| error
                .as_ref()
                .is_some_and(|text| text.contains("engine is stopping"))),
            "{errors:?}"
        );
        assert!(engine.sessions.list().await.unwrap().is_empty());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn quiet_stop_counts_direct_admission_and_pauses_launch_until_refusal() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let mut stopping = Box::pin(engine.call("POST", STOP, None));
    let mut ticking = Box::pin(goblinsd::control::tick(&engine.control));
    tokio::time::timeout(Duration::from_secs(10), async {
        engine
            .application
            .chats
            .when_quiet(Path::new("/"), |_| async {
                assert!(futures_util::poll!(&mut stopping).is_pending());
                engine
                    .sessions
                    .start(
                        serde_json::from_value(json!({
                            "id":"racing-job","cwd":root.path(),"argv":["/bin/true"],
                            "resources":{"memory_bytes":1048576,"cpu_slots":1}
                        }))
                        .unwrap(),
                    )
                    .await
                    .unwrap();
                assert!(futures_util::poll!(&mut ticking).is_pending());
                engine.sessions.list().await.unwrap();
                Ok::<_, goblins_core::harness::HarnessError>(())
            })
            .await
            .unwrap();

        let (status, counts) = stopping.await;
        assert_eq!(status, StatusCode::CONFLICT, "{counts}");
        assert_eq!(counts["queued_jobs"], 1);
        ticking.await;
        assert_ne!(
            engine.sessions.list().await.unwrap()[0].launch_state,
            "queued"
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn engine_drain_waits_for_mutations_detached_from_core_requests() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let held = engine.sessions.store.tasks.token();
    let mut draining = Box::pin(engine.application.engine_stop.drain());

    assert!(futures_util::poll!(&mut draining).is_pending());
    drop(held);

    tokio::time::timeout(Duration::from_secs(5), draining)
        .await
        .unwrap();
}

#[tokio::test]
async fn signal_stop_waits_for_dispatch_and_the_next_start_launches_once() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let chats = &engine.application.chats;
    chats
        .grant_full_access("chat-one", root.path())
        .await
        .unwrap();
    chats
        .create(
            serde_json::from_value(json!({
                "id": "chat-one", "kind": "codex", "executable": "/bin/sh",
                "cwd": root.path(), "options": {"sandbox": {"mode": "full_access"}},
                "resources":{"memory_bytes":1048576,"cpu_slots":1}
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let turn = chats
        .turn(
            "chat-one",
            TurnRequest {
                id: "queued".into(),
                text: "Work".into(),
            },
        )
        .await
        .unwrap();

    tokio::time::timeout(Duration::from_secs(10), async {
        let held = engine.sessions.hold_admission().await;
        let mut tick = Box::pin(goblinsd::control::tick(&engine.control));
        assert!(futures_util::poll!(&mut tick).is_pending());
        let mut signal = Box::pin(engine.application.engine_stop.stop_after_tick());
        assert!(futures_util::poll!(&mut signal).is_pending());
        drop(held);
        tokio::join!(tick, signal);
    })
    .await
    .unwrap();
    assert!(engine.sessions.store.shutdown.is_cancelled());
    engine.stop().await;
    let restarted = Engine::start(root.path()).await;

    assert_eq!(
        restarted
            .sessions
            .status(&turn.session_id)
            .await
            .unwrap()
            .launch_state,
        "queued"
    );
    assert_eq!(
        restarted
            .application
            .chats
            .status("chat-one")
            .await
            .unwrap()
            .turns[0]
            .state,
        goblins_core::harness::TurnState::Queued
    );
    restarted.sessions.tick().await.unwrap();
    restarted.application.chats.tick().await.unwrap();
    restarted.sessions.tick().await.unwrap();
    assert_eq!(restarted.sessions.list().await.unwrap().len(), 1);
    assert_eq!(
        restarted
            .sessions
            .status(&turn.session_id)
            .await
            .unwrap()
            .launch_state,
        "running"
    );
}

#[tokio::test]
async fn quiet_stop_waits_for_an_already_running_tick() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let mut ticking = Box::pin(goblinsd::control::tick(&engine.control));
    engine.assert_pending_while_chats_locked(&mut ticking).await;
    let mut stopping = Box::pin(engine.call("POST", STOP, None));
    assert!(futures_util::poll!(&mut stopping).is_pending());
    engine.sessions.list().await.unwrap();

    assert!(futures_util::poll!(&mut stopping).is_pending());
    tokio::time::timeout(Duration::from_secs(10), ticking)
        .await
        .unwrap();
    assert_eq!(stopping.await.0, StatusCode::OK);
}

#[tokio::test]
async fn same_chat_rejects_an_old_window_and_out_of_order_unload() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let write =
        |writer: &str, sequence: u64, base: &str, value: &str| {
            engine.call("PUT", "/v2/ui-state", Some(json!({
            "key":"draft.ceo", "value":value, "base":base, "writer":writer, "sequence":sequence
        })))
        };
    let first = write("one", 1, "", "first").await;
    let latest = write("one", 3, "", "latest").await;
    let late = write("one", 2, "", "older").await;
    let other = write("two", 1, "", "competing").await;
    let clear = write("two", 2, "one:1", "").await;
    let (_, read) = engine.call("GET", "/v2/ui-state", None).await;

    assert_eq!(first.0, StatusCode::NO_CONTENT);
    assert_eq!(latest.0, StatusCode::NO_CONTENT);
    for refused in [late, other, clear] {
        assert_eq!(refused.0, StatusCode::CONFLICT);
    }
    assert_eq!(read["entries"]["draft.ceo"], "latest");
    assert_eq!(read["revisions"]["draft.ceo"], "one:3");
    assert_eq!(write("two", 3, "one:3", "").await.0, StatusCode::NO_CONTENT);
    assert_eq!(
        write("one", 4, "one:3", "stale").await.0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn uninstall_blocks_new_landings_installs_updates_and_preparation() {
    let root = root();
    let engine = Engine::start(root.path()).await;
    let (_, plan) = engine.call("GET", "/v2/storage/uninstall-plan", None).await;
    let (status, result) = engine.call("POST", "/v2/storage/uninstall", Some(json!({
        "path":root.path().join("backup"), "remove_data":false, "confirmation":plan["confirmation"]
    }))).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{result}");

    for (path, request) in [
        ("/v2/tasks/missing/land", json!({"id":"late"})),
        ("/v2/agents/missing/install", json!({"operation_id":"late"})),
        ("/v2/agents/missing/update", json!({"operation_id":"late"})),
        ("/v2/setup/parts", json!({"operation_id":"late"})),
        ("/v2/setup/prepare", json!({"step":"late"})),
    ] {
        let (status, refusal) = engine.call("POST", path, Some(request)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{path} {refusal}");
    }
}
