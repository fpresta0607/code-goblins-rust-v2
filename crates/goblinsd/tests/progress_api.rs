#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    controller::write_json,
    resources::ResourcePolicy,
    root_issues::{Failure, Place, RootIssues},
    session::SessionService,
    state::now_ms,
    workflow::WorkflowService,
};
use goblinsd::{
    application::Application,
    control::{ConnectionInfo, Control, router},
};
use http_body_util::BodyExt;
use rusqlite::{Connection, params};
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
const OWNER_TOKEN: &str = "progress-owner-token";
const MINUTE: i64 = 60 * 1000;

struct Fixture {
    root: TempDir,
    sessions: Arc<SessionService>,
    application: Arc<Application>,
    app: Router,
    address: SocketAddr,
    started_at_ms: i64,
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
            "goblins-progress-test",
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
            root,
            sessions: service,
            application,
            app,
            address,
            started_at_ms: now_ms(),
        }
    }

    async fn send(&self, method: &str, path: &str, token: Option<&str>) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", self.address.to_string())
            .header("Origin", format!("http://{}", self.address))
            .header("Content-Type", "application/json");
        if let Some(token) = token {
            request = request.header("X-Goblins-Token", token);
        }
        let response = self
            .app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({})),
        )
    }

    async fn call(&self, method: &str, path: &str) -> (StatusCode, Value) {
        self.send(method, path, Some(OWNER_TOKEN)).await
    }

    async fn ok(&self, method: &str, path: &str) -> Value {
        let (status, value) = self.call(method, path).await;
        assert_eq!(status, StatusCode::OK, "{method} {path}: {value}");
        value
    }

    fn sql(&self) -> Connection {
        Connection::open(self.root.path().join("state/state.sqlite3")).unwrap()
    }

    fn turn(&self, chat: &str, id: &str, state: &str, created_ago_ms: i64, updated_ago_ms: i64) {
        let sql = self.sql();
        sql.execute(
            "INSERT OR IGNORE INTO harness_chats(id,stored) VALUES(?1,'{}')",
            [chat],
        )
        .unwrap();
        let reported = self.started_at_ms - updated_ago_ms;
        let stored = json!({
            "record":{"id":id,"state":state,"provider_session_id":format!("session-{chat}"),
                "created_at_ms":self.started_at_ms - created_ago_ms,"updated_at_ms":reported},
            "usage":{"turn_id":id,"used":1,"size":2,"cost":{"amount":1.5,"currency":"USD"},
                "reported_at_ms":reported},
            "pulse":{"turn_id":id,"tool_calls":4,"tool_failures":1,"reported_at_ms":reported},
            "activity":{"turn_id":id,"label":"Run the tests","reported_at_ms":reported}});
        sql.execute(
            "INSERT INTO harness_turns(chat_id,id,ordinal,stored)
             VALUES(?1,?2,(SELECT COUNT(*) FROM harness_turns WHERE chat_id=?1),?3)",
            params![chat, id, stored.to_string()],
        )
        .unwrap();
    }

    fn quest(&self, chat: &str, quest: &str, project: &str) {
        self.sql()
            .execute(
                "INSERT INTO task_sessions_v1(chat_id,task_id,project_id,started_at_ms) VALUES(?1,?2,?3,1)",
                params![chat, quest, project],
            )
            .unwrap();
    }

    async fn a_root_issue_that_was_not_filed(&self) {
        let issues = RootIssues::open(
            self.sessions.store.clone(),
            self.application.projects.clone(),
            &self.root.path().join("state"),
            PathBuf::from("/nonexistent/forge"),
        )
        .await
        .unwrap();
        let check = vec!["cargo".to_owned(), "test".to_owned()];
        for quest in ["quest-one", "quest-two"] {
            issues
                .observe(
                    "unregistered",
                    quest,
                    &Failure {
                        check: &check,
                        output: "error: the build cache is corrupt\n",
                        place: Place::default(),
                    },
                )
                .await
                .unwrap();
        }
        issues.tick().await.unwrap();
    }
}

#[tokio::test]
async fn the_usage_route_gives_stalls_slow_turns_tool_errors_and_cost_from_the_turn_record() {
    let f = Fixture::new().await;
    f.quest("goblin", "quest-7", "atlas");
    f.quest("elsewhere", "quest-9", "other");
    f.turn("goblin", "quiet", "running", 20 * MINUTE, 15 * MINUTE);
    f.turn("elsewhere", "long", "completed", 120 * MINUTE, 60 * MINUTE);

    let everything = f.ok("GET", "/v2/usage/progress").await;
    let one_project = f.ok("GET", "/v2/usage/progress?project_id=atlas").await;

    let progress = &everything["progress"];
    assert_eq!(progress["turns"], 2, "{everything}");
    assert_eq!(progress["running"], 1);
    assert_eq!(progress["stalled_after_ms"], 10 * MINUTE);
    assert_eq!(progress["slow_after_ms"], 30 * MINUTE);
    assert_eq!(progress["stalled"].as_array().unwrap().len(), 1);
    let quiet = &progress["stalled"][0];
    assert_eq!(
        (
            &quiet["chat_id"],
            &quiet["turn_id"],
            &quiet["quest_id"],
            &quiet["project_id"],
            &quiet["last_step"]
        ),
        (
            &json!("goblin"),
            &json!("quiet"),
            &json!("quest-7"),
            &json!("atlas"),
            &json!("Run the tests")
        )
    );
    assert!(quiet["quiet_ms"].as_i64().unwrap() >= 15 * MINUTE);
    assert_eq!(progress["slow"][0]["turn_id"], "long");
    assert_eq!(progress["slow"][0]["ran_ms"], 60 * MINUTE);
    assert_eq!(
        progress["tools"],
        json!({"turns":2,"calls":8,"failed":2,"rate":0.25})
    );
    assert_eq!(
        progress["cost"],
        json!([{"currency":"USD","amount":3.0,"sessions":2}])
    );
    assert_eq!(progress["sessions_without_cost"], 0);
    assert_eq!(progress["is_cut"], false);
    assert_eq!(one_project["progress"]["turns"], 1, "{one_project}");
    assert_eq!(one_project["progress"]["slow"], json!([]));
    assert_eq!(one_project["progress"]["tools"]["calls"], 4);
}

#[tokio::test]
async fn the_usage_route_refuses_a_bad_project_an_unknown_parameter_and_a_missing_token() {
    let f = Fixture::new().await;
    f.turn("goblin", "quiet", "running", 20 * MINUTE, 15 * MINUTE);

    let (bad_project, said) = f
        .call("GET", "/v2/usage/progress?project_id=..%2Fatlas")
        .await;
    let (unknown_parameter, _) = f.call("GET", "/v2/usage/progress?month=2026-01").await;
    let (no_token, nothing) = f.send("GET", "/v2/usage/progress", None).await;
    let (stale_token, _) = f
        .send("GET", "/v2/usage/progress", Some("stale-token"))
        .await;

    assert_eq!(bad_project, StatusCode::BAD_REQUEST, "{said}");
    assert!(
        said["error"]
            .as_str()
            .unwrap()
            .contains("invalid identifier"),
        "{said}"
    );
    assert_eq!(unknown_parameter, StatusCode::BAD_REQUEST);
    assert_eq!(no_token, StatusCode::FORBIDDEN);
    assert_eq!(nothing.get("progress"), None, "{nothing}");
    assert_eq!(stale_token, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_owner_lists_root_issues_and_asks_again_only_for_one_that_was_not_filed() {
    let f = Fixture::new().await;
    f.a_root_issue_that_was_not_filed().await;

    let listed = f.ok("GET", "/v2/root-issues").await;
    let narrowed = f.ok("GET", "/v2/root-issues?project_id=another").await;
    let asked = f.ok("POST", "/v2/root-issues/1/file").await;
    let (asked_twice, twice) = f.call("POST", "/v2/root-issues/1/file").await;
    let (unknown, missing) = f.call("POST", "/v2/root-issues/99/file").await;
    let (bad_project, _) = f.call("GET", "/v2/root-issues?project_id=..%2Fx").await;

    let issues = listed["root_issues"].as_array().unwrap();
    assert_eq!(issues.len(), 1, "{listed}");
    assert_eq!(
        (
            &issues[0]["id"],
            &issues[0]["project_id"],
            &issues[0]["first_quest"],
            &issues[0]["second_quest"],
            &issues[0]["filing"]["state"]
        ),
        (
            &json!(1),
            &json!("unregistered"),
            &json!("quest-one"),
            &json!("quest-two"),
            &json!("not_filed")
        )
    );
    assert_eq!(narrowed["root_issues"], json!([]));
    assert_eq!(asked["root_issue"]["filing"], json!({"state":"waiting"}));
    assert_eq!(asked_twice, StatusCode::CONFLICT, "{twice}");
    assert_eq!(unknown, StatusCode::NOT_FOUND, "{missing}");
    assert_eq!(bad_project, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_engines_tick_makes_the_filing_pass_for_a_waiting_root_issue() {
    let f = Fixture::new().await;
    f.a_root_issue_that_was_not_filed().await;
    f.ok("POST", "/v2/root-issues/1/file").await;

    f.application.tick().await.unwrap();

    let listed = f.ok("GET", "/v2/root-issues").await;
    assert_eq!(
        listed["root_issues"][0]["filing"]["state"], "not_filed",
        "{listed}"
    );
}

#[tokio::test]
async fn every_root_issue_route_refuses_a_request_without_the_owner_token() {
    let f = Fixture::new().await;
    f.a_root_issue_that_was_not_filed().await;

    for (method, path) in [
        ("GET", "/v2/root-issues"),
        ("POST", "/v2/root-issues/1/file"),
    ] {
        for token in [None, Some("stale-token")] {
            let (status, value) = f.send(method, path, token).await;

            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {value}");
        }
    }
    assert_eq!(
        f.ok("GET", "/v2/root-issues").await["root_issues"][0]["filing"]["state"],
        "not_filed"
    );
}
