#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    away::{DecisionRequest, Subject},
    controller::{private_dir, write_json},
    harness::{
        ChatCreateRequest, HarnessKind, HarnessOptions, PermissionKind, PermissionOption,
        PermissionRequest, SandboxMode, SandboxPolicy, TurnRequest,
    },
    resources::{ResourcePolicy, ResourceRequest},
    session::SessionService,
    state::now_ms,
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
    net::SocketAddr,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const OWNER_TOKEN: &str = "away-owner-token";

struct Fixture {
    root: TempDir,
    sessions: Arc<SessionService>,
    application: Arc<Application>,
    app: Router,
    address: SocketAddr,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        fs::create_dir(&tools).unwrap();
        fs::write(tools.join("hc"), PEER.replace("\r\n", "\n")).unwrap();
        fs::set_permissions(tools.join("hc"), fs::Permissions::from_mode(0o700)).unwrap();
        let service = SessionService::open(
            &root.path().join("state"),
            &tools.join("hc"),
            "goblins-away-test",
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
        let served = app.clone();
        tokio::spawn(async move { axum::serve(listener, served).await });
        Self {
            root,
            sessions: service,
            application,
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

    async fn ok(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (status, value) = self.call(method, path, body).await;
        assert_eq!(status, StatusCode::OK, "{method} {path}: {value}");
        value
    }

    async fn ceo_decides(&self) -> i64 {
        self.application
            .away
            .decide(DecisionRequest {
                id: "schema".into(),
                question: "Which schema?".into(),
                options: vec!["v1".into(), "v2".into()],
                decided: "v2".into(),
                evidence: "v2 keeps the old readers working.".into(),
                deletes_data: false,
                subject: Subject::Choice,
            })
            .await
            .unwrap()
            .seq
    }

    async fn raises_a_permission_request(&self) -> (PermissionRequest, PathBuf) {
        let chats = &self.application.chats;
        let project = self.root.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        chats
            .create(ChatCreateRequest {
                id: "acp-goblin".into(),
                title: None,
                kind: HarnessKind::Acp,
                executable: "/bin/true".into(),
                cwd: project,
                model: None,
                resources: ResourceRequest {
                    memory_bytes: 1024 * 1024,
                    disk_bytes: 0,
                    ..Default::default()
                },
                priority: 0,
                environment: Default::default(),
                options: HarnessOptions {
                    sandbox: SandboxPolicy {
                        mode: SandboxMode::ProjectWrite,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            })
            .await
            .unwrap();
        chats
            .turn(
                "acp-goblin",
                TurnRequest {
                    id: "turn-1".into(),
                    text: "Run the migration.".into(),
                },
            )
            .await
            .unwrap();
        chats.tick().await.unwrap();
        self.sessions.tick().await.unwrap();
        chats.tick().await.unwrap();
        let stored: String = self
            .sql()
            .query_row(
                "SELECT stored FROM harness_turns WHERE chat_id='acp-goblin' AND id='turn-1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let stored: Value = serde_json::from_str(&stored).unwrap();
        assert_eq!(stored["record"]["state"], "running");
        let directory = PathBuf::from(stored["directory"].as_str().unwrap()).join("permissions");
        private_dir(&directory).unwrap();
        let request = PermissionRequest {
            id: uuid::Uuid::new_v4().to_string(),
            turn_id: "turn-1".into(),
            title: "Run the migration".into(),
            tool_kind: "execute".into(),
            options: vec![PermissionOption {
                index: 0,
                kind: PermissionKind::AllowOnce,
                label: "Allow once".into(),
            }],
            command: Some("make migrate".into()),
            folder: "/work".into(),
            paths: Vec::new(),
            paths_unknown: false,
            changes: Vec::new(),
            is_whole: true,
            has_hidden_characters: false,
            is_outside_sandbox: false,
            grant: Some("a".repeat(64)),
            raw_input: Some(r#"{"command":"make migrate"}"#.into()),
            created_at_ms: now_ms(),
        };
        let file = directory.join(format!("{}.request.json", request.id));
        write_json(&file, &request).unwrap();
        (request, file)
    }

    fn sql(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.root.path().join("state/state.sqlite3")).unwrap()
    }

    fn corrupt_the_switch(&self) {
        self.sql()
            .execute(
                "UPDATE away_switch_v1 SET stored='{\"state\":' WHERE singleton=1",
                [],
            )
            .unwrap();
    }

    async fn cli(&self, arguments: &[&str]) -> (bool, Value, String) {
        let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_goblinsd"))
            .arg("--state-dir")
            .arg(self.root.path().join("state"))
            .arg("away")
            .args(arguments)
            .output()
            .await
            .unwrap();
        (
            output.status.success(),
            serde_json::from_slice(&output.stdout).unwrap_or(Value::Null),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    }
}

#[tokio::test]
async fn the_owner_switches_away_reads_its_report_and_changes_a_decision() {
    let f = Fixture::new().await;

    let before = f.ok("GET", "/v2/away", None).await;
    let on = f
        .ok("POST", "/v2/away/on", Some(json!({"from":"terminal"})))
        .await;
    let seq = f.ceo_decides().await;
    let while_on = f.ok("GET", "/v2/away", None).await;
    let off = f.ok("POST", "/v2/away/off", None).await;
    let report = f.ok("GET", "/v2/away/report", None).await;
    let stretch = on["away"]["stretch"]["id"].as_str().unwrap();
    let named = f
        .ok(
            "GET",
            &format!("/v2/away/report?stretch_id={stretch}"),
            None,
        )
        .await;
    let change_path = report["report"]["decided_for_owner"][0]["change"]
        .as_str()
        .unwrap()
        .to_owned();
    let changed = f
        .ok("POST", &change_path, Some(json!({"text":"Use v1 instead"})))
        .await;
    let after = f.ok("GET", "/v2/away", None).await;

    assert_eq!(before["switch"], json!({"state":"off"}));
    assert_eq!(on["away"]["state"], "on");
    assert_eq!(
        on["away"]["stretch"]["turned_on_by"],
        json!({"by":"owner_api"})
    );
    assert_eq!(while_on["records"][0]["seq"], seq);
    assert_eq!(off["away"], json!({"state":"off"}));
    assert_eq!(report["report"]["stretch"]["id"], stretch);
    assert_eq!(named, report);
    assert_eq!(change_path, format!("/v2/away/decisions/{seq}/change"));
    assert_eq!(report["report"]["decided_for_owner"][0]["seq"], seq);
    assert_eq!(changed["change"]["decision_seq"], seq);
    assert_eq!(changed["change"]["text"], "Use v1 instead");
    assert_eq!(after["last_report"], stretch);
}

#[tokio::test]
async fn every_away_route_refuses_a_request_without_the_owner_token() {
    let f = Fixture::new().await;
    for (method, path, body) in [
        ("GET", "/v2/away", None),
        ("POST", "/v2/away/on", None),
        ("POST", "/v2/away/off", None),
        ("GET", "/v2/away/report", None),
        (
            "POST",
            "/v2/away/decisions/1/change",
            Some(json!({"text":"Use v1"})),
        ),
    ] {
        for token in [None, Some("stale-token")] {
            let (status, value) = f.send(method, path, body.clone(), token).await;

            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {value}");
        }
    }
    assert_eq!(
        f.ok("GET", "/v2/away", None).await["switch"]["state"],
        "off"
    );
}

#[tokio::test]
async fn away_routes_say_what_is_wrong_and_only_the_owners_off_resets_an_unreadable_switch() {
    let f = Fixture::new().await;

    let (no_report, missing) = f.call("GET", "/v2/away/report", None).await;
    let (no_decision, unknown) = f
        .call(
            "POST",
            "/v2/away/decisions/99/change",
            Some(json!({"text":"Use v1"})),
        )
        .await;
    let (empty_change, _) = f
        .call(
            "POST",
            "/v2/away/decisions/1/change",
            Some(json!({"text":" "})),
        )
        .await;
    f.ok("POST", "/v2/away/on", None).await;
    f.corrupt_the_switch();
    let unreadable = f.ok("GET", "/v2/away", None).await;
    let (turned_on, refused) = f.call("POST", "/v2/away/on", None).await;
    let reset = f.ok("POST", "/v2/away/off", None).await;
    let report = f.ok("GET", "/v2/away/report", None).await;

    assert_eq!(no_report, StatusCode::NOT_FOUND, "{missing}");
    assert_eq!(missing["error"], "no return report is saved");
    assert_eq!(no_decision, StatusCode::NOT_FOUND, "{unknown}");
    assert_eq!(empty_change, StatusCode::BAD_REQUEST);
    assert_eq!(unreadable["switch"]["state"], "unreadable");
    assert_eq!(turned_on, StatusCode::CONFLICT, "{refused}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("until the owner resets it")
    );
    assert_eq!(reset["away"], json!({"state":"off"}));
    assert_eq!(report["report"]["is_reset"], true);
}

#[tokio::test]
async fn the_cli_in_the_owners_terminal_switches_away_and_reads_the_report() {
    let f = Fixture::new().await;

    let status = f.cli(&["status"]).await;
    let on = f.cli(&["on"]).await;
    let seq = f.ceo_decides().await;
    let off = f.cli(&["off"]).await;
    let report = f.cli(&["report"]).await;
    let stretch = on.1["away"]["stretch"]["id"].as_str().unwrap().to_owned();
    let named = f.cli(&["report", "--stretch", &stretch]).await;
    let changed = f
        .cli(&["change", &seq.to_string(), "--text", "Use v1 instead"])
        .await;

    assert!(status.0, "{}", status.2);
    assert_eq!(status.1["switch"], json!({"state":"off"}));
    assert!(on.0, "{}", on.2);
    assert_eq!(
        on.1["away"]["stretch"]["turned_on_by"],
        json!({"by":"owner_api"})
    );
    assert!(off.0, "{}", off.2);
    assert_eq!(off.1["away"], json!({"state":"off"}));
    assert!(report.0, "{}", report.2);
    assert_eq!(
        report.1["report"]["ending"]["turned_off_by"],
        json!({"by":"owner_api"})
    );
    assert_eq!(report.1["report"]["decided_for_owner"][0]["seq"], seq);
    assert_eq!(named.1, report.1);
    assert!(changed.0, "{}", changed.2);
    assert_eq!(changed.1["change"]["text"], "Use v1 instead");
}

#[tokio::test]
async fn the_cli_reports_a_refusal_and_exits_with_an_error() {
    let f = Fixture::new().await;

    let report = f.cli(&["report"]).await;
    let change = f.cli(&["change", "99", "--text", "Use v1"]).await;
    let bad_stretch = f.cli(&["report", "--stretch", "../other"]).await;
    f.cli(&["on"]).await;
    f.corrupt_the_switch();
    let on = f.cli(&["on"]).await;
    let status = f.cli(&["status"]).await;

    assert!(!report.0);
    assert!(report.2.contains("404"), "{}", report.2);
    assert!(!change.0);
    assert!(
        change.2.contains("no Away decision has that number"),
        "{}",
        change.2
    );
    assert!(!bad_stretch.0);
    assert!(!on.0);
    assert!(on.2.contains("409"), "{}", on.2);
    assert!(status.0, "{}", status.2);
    assert_eq!(status.1["switch"]["state"], "unreadable");
}

#[tokio::test]
async fn a_failing_part_of_the_controller_tick_never_stops_the_others() {
    let f = Fixture::new().await;
    f.ok("POST", "/v2/away/on", None).await;
    f.sql()
        .execute_batch(
            "CREATE TRIGGER stop_before_the_report BEFORE INSERT ON away_reports_v1
             BEGIN SELECT RAISE(ABORT,'the report cannot be written'); END;",
        )
        .unwrap();
    let (stopped, _) = f.call("POST", "/v2/away/off", None).await;
    let wake_cursors_before = f
        .sql()
        .query_row("SELECT count(*) FROM ceo_wake_v1", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap();

    let failed = f.application.tick().await;
    let wake_cursors_after = f
        .sql()
        .query_row("SELECT count(*) FROM ceo_wake_v1", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap();
    f.sql()
        .execute_batch("DROP TRIGGER stop_before_the_report;")
        .unwrap();
    let recovered = f.application.tick().await;

    assert_eq!(stopped, StatusCode::INTERNAL_SERVER_ERROR);
    let failed = failed.unwrap_err().to_string();
    assert!(failed.starts_with("away: "), "{failed}");
    assert!(failed.contains("the report cannot be written"), "{failed}");
    assert_eq!((wake_cursors_before, wake_cursors_after), (0, 1));
    assert!(recovered.is_ok(), "{recovered:?}");
    assert_eq!(
        f.ok("GET", "/v2/away", None).await["switch"],
        json!({"state":"off"})
    );
}

#[tokio::test]
async fn the_owners_own_steps_are_refused_while_away_is_on_or_unreadable() {
    let f = Fixture::new().await;
    let steps = [
        ("/v2/tasks/missing/cleanup", None),
        ("/v2/projects/missing/worktrees/missing/remove", None),
        ("/v2/projects/missing/repository-index/clear", None),
        ("/v2/projects/missing/speech/missing/delete", None),
        ("/v2/tasks/missing/land", Some(json!({"id":"land-missing"}))),
        ("/v2/merge-train/missing/remove", None),
        (
            "/v2/mobile/pairing",
            Some(json!({"label":"phone","project_ids":[]})),
        ),
        ("/v2/phone/pairing", Some(json!({"label":"phone"}))),
    ];
    let mut while_off = Vec::new();
    for (path, body) in &steps {
        while_off.push(f.call("POST", path, body.clone()).await);
    }
    f.ok("POST", "/v2/away/on", None).await;
    let mut while_on = Vec::new();
    for (path, body) in &steps {
        while_on.push(f.call("POST", path, body.clone()).await);
    }
    f.corrupt_the_switch();
    let mut while_unreadable = Vec::new();
    for (path, body) in &steps {
        while_unreadable.push(f.call("POST", path, body.clone()).await);
    }

    for (status, value) in while_off {
        assert!(
            !value["error"]
                .as_str()
                .unwrap_or_default()
                .contains("the owner's alone"),
            "{status}: {value}"
        );
    }
    for (status, value) in while_on.into_iter().chain(while_unreadable) {
        assert_eq!(status, StatusCode::CONFLICT, "{value}");
        assert!(
            value["error"]
                .as_str()
                .unwrap()
                .contains("the owner's alone"),
            "{value}"
        );
    }
}

#[tokio::test]
async fn a_permission_is_allowed_in_this_chat_only_for_an_offered_allow_option() {
    let f = Fixture::new().await;
    let (request, _) = f.raises_a_permission_request().await;
    let route = format!(
        "/v2/chats/acp-goblin/turns/turn-1/permissions/{}",
        request.id
    );

    let (unnamed_scope, _) = f
        .call(
            "POST",
            &route,
            Some(json!({"option_index": 0, "scope": "forever"})),
        )
        .await;
    let (unoffered, _) = f
        .call(
            "POST",
            &route,
            Some(json!({"option_index": 7, "scope": "chat"})),
        )
        .await;
    let (declined_for_the_chat, _) = f
        .call(
            "POST",
            &route,
            Some(json!({"option_index": null, "scope": "chat"})),
        )
        .await;
    let (allowed, answer) = f
        .call(
            "POST",
            &route,
            Some(json!({"option_index": 0, "scope": "chat"})),
        )
        .await;
    let chat = f.ok("GET", "/v2/chats/acp-goblin", None).await;

    assert!(unnamed_scope.is_client_error());
    assert_eq!(unoffered, StatusCode::BAD_REQUEST);
    assert_eq!(declined_for_the_chat, StatusCode::BAD_REQUEST);
    assert_eq!(allowed, StatusCode::OK, "{answer}");
    assert_eq!(
        chat["chat"]["permissions"]["allowed_in_chat"],
        json!(["a".repeat(64)])
    );
}

#[tokio::test]
async fn a_permission_request_raised_while_away_never_expires_when_a_later_tick_step_fails() {
    let f = Fixture::new().await;
    f.ok("POST", "/v2/away/on", None).await;
    let (request, _) = f.raises_a_permission_request().await;
    f.sql()
        .execute_batch(
            "CREATE TRIGGER stop_the_wake BEFORE INSERT ON ceo_wake_v1
             BEGIN SELECT RAISE(ABORT,'the wake cannot be written'); END;",
        )
        .unwrap();

    let failed = f.application.tick().await;
    let shown_while_away = f.ok("GET", "/v2/acp/permissions", None).await;
    f.ok("POST", "/v2/away/off", None).await;
    f.sql()
        .execute_batch("DROP TRIGGER stop_the_wake;")
        .unwrap();
    let recovered = f.application.tick().await;
    let shown_after = f.ok("GET", "/v2/acp/permissions", None).await;
    let report = f.ok("GET", "/v2/away/report", None).await;

    let failed = failed.unwrap_err().to_string();
    assert!(failed.contains("ceo wake: "), "{failed}");
    assert!(!failed.contains("held permissions"), "{failed}");
    assert_eq!(shown_while_away["permissions"], json!([]));
    assert!(recovered.is_ok(), "{recovered:?}");
    assert_eq!(shown_after["permissions"][0]["id"], request.id.as_str());
    assert_eq!(
        report["report"]["needs_owner"],
        json!([{"kind":"permission","chat_id":"acp-goblin","request_id":request.id,
            "title":"Run the migration","waiting_since_ms":request.created_at_ms}])
    );
}
