#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    agents::AgentConfig, controller::write_json, resources::ResourcePolicy, secrets::StoreChoice,
    session::SessionService, workflow::WorkflowService,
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
    sync::{Arc, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const OWNER_TOKEN: &str = "decision-owner-token";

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
        fs::write(tools.join("hc"), PEER.replace("\r\n", "\n")).unwrap();
        fs::set_permissions(tools.join("hc"), fs::Permissions::from_mode(0o700)).unwrap();
        let service = SessionService::open(
            &root.path().join("state"),
            &tools.join("hc"),
            "goblins-decision-test",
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
        let application = Application::open_with_agents(
            service.clone(),
            std::env::current_exe().unwrap(),
            format!("http://{address}"),
            AgentConfig::default(),
            StoreChoice::File {
                directory: root.path().join("secrets"),
            },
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
            app: application,
            sessions: service.clone(),
            workflows: WorkflowService::open(service).await.unwrap(),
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
async fn the_owner_reads_and_changes_the_decision_model_and_a_stale_change_is_refused() {
    let fixture = Fixture::new().await;

    let (read, view) = fixture.call("GET", "/v2/decision-model", None).await;
    let revision = view["decision_model"]["revision"].as_i64().unwrap();
    let change = |revision: i64| {
        json!({
            "revision": revision, "enabled": false, "provider_id": null, "model_id": null,
            "daily_cap": 50, "confidence_floor": 0.9, "uses": {"kind": true, "triage": false},
            "lane_may_go_down": false
        })
    };
    let (changed, after) = fixture
        .call("POST", "/v2/decision-model", Some(change(revision)))
        .await;
    let (stale, _) = fixture
        .call("POST", "/v2/decision-model", Some(change(revision)))
        .await;
    let (widened, _) = fixture
        .call(
            "POST",
            "/v2/decision-model",
            Some(json!({"revision": revision + 1, "daily_cap": 5000})),
        )
        .await;
    let (anonymous, _) = fixture
        .send(
            "POST",
            "/v2/decision-model",
            Some(change(revision + 1)),
            None,
        )
        .await;
    let (decisions, listed) = fixture
        .call("GET", "/v2/decision-model/decisions?limit=5", None)
        .await;

    assert_eq!(read, StatusCode::OK);
    assert_eq!(view["decision_model"]["state"], json!("off"));
    assert_eq!(changed, StatusCode::OK);
    assert_eq!(after["decision_model"]["daily_cap"], json!(50));
    assert_eq!(after["decision_model"]["lane_may_go_down"], json!(false));
    assert_eq!(stale, StatusCode::BAD_REQUEST);
    assert_eq!(widened.as_u16() / 100, 4);
    assert_eq!(anonymous.as_u16() / 100, 4);
    assert_eq!(decisions, StatusCode::OK);
    assert_eq!(listed["decisions"], json!([]));
}

#[tokio::test]
async fn the_ceiling_cards_and_routes_answer_and_refuse_what_is_not_there() {
    let fixture = Fixture::new().await;
    let (_, read) = fixture.call("GET", "/v2/decision-model", None).await;
    let revision = read["decision_model"]["revision"].as_i64().unwrap();

    let (set, view) = fixture
        .call(
            "POST",
            "/v2/decision-model/ceiling",
            Some(json!({"ceiling": {"per_million": 1.5, "currency": "USD"}, "revision": revision})),
        )
        .await;
    let (stale_ceiling, ceiling_refusal) = fixture
        .call(
            "POST",
            "/v2/decision-model/ceiling",
            Some(json!({"ceiling": null, "revision": revision})),
        )
        .await;
    let (stale_change, change_refusal) = fixture
        .call(
            "POST",
            "/v2/decision-model",
            Some(json!({
                "revision": revision, "enabled": false, "provider_id": null, "model_id": null,
                "daily_cap": 50, "confidence_floor": 0.9, "uses": {"kind": true, "triage": false},
                "lane_may_go_down": false
            })),
        )
        .await;
    let (negative, _) = fixture
        .call(
            "POST",
            "/v2/decision-model/ceiling",
            Some(
                json!({"ceiling": {"per_million": -1, "currency": "USD"}, "revision": revision + 1}),
            ),
        )
        .await;
    let (cards, listed) = fixture.call("GET", "/v2/decision-model/cards", None).await;
    let (missing_card, _) = fixture
        .call(
            "POST",
            "/v2/decision-model/cards/none/apply",
            Some(json!({"digest": "none"})),
        )
        .await;
    let (unknown_project, _) = fixture
        .call(
            "POST",
            "/v2/decision-model/projects",
            Some(
                json!({"revision": view["decision_model"]["revision"], "project_ids": ["nowhere"]}),
            ),
        )
        .await;
    let (missing_route, _) = fixture.call("GET", "/v2/tasks/none/route", None).await;

    assert_eq!(set, StatusCode::OK);
    assert_eq!(
        view["decision_model"]["ceiling"],
        json!({"per_million": 1.5, "currency": "USD"})
    );
    assert_eq!(stale_ceiling, StatusCode::BAD_REQUEST);
    assert_eq!(stale_ceiling, stale_change);
    assert_eq!(ceiling_refusal, change_refusal);
    assert_eq!(negative, StatusCode::BAD_REQUEST);
    assert_eq!(cards, StatusCode::OK);
    assert_eq!(listed["cards"], json!([]));
    assert_eq!(missing_card, StatusCode::BAD_REQUEST);
    assert_eq!(unknown_project, StatusCode::BAD_REQUEST);
    assert_eq!(missing_route.as_u16() / 100, 4);
}

#[tokio::test]
async fn a_v1_routing_table_is_a_dry_run_until_applied_and_imports_once() {
    let fixture = Fixture::new().await;
    let table = json!({
        "default_lane": "build", "escalate_to": "deep", "review_lane": "check",
        "lanes": {
            "build": {"harness": "claude", "model": "m-build"},
            "deep": {"harness": "codex", "model": "m-deep", "effort": "high"},
            "check": {"harness": "codex", "model": "m-check"}
        },
        "rules": []
    });
    let mut unmapped = table.clone();
    unmapped["lanes"]["build"]["harness"] = json!("elsewhere");
    let import = |routing: &Value, apply: Option<bool>| {
        let mut body = json!({ "routing": routing });
        if let Some(apply) = apply {
            body["apply"] = json!(apply);
        }
        fixture.call("POST", "/v2/decision-model/v1-import", Some(body))
    };

    let (refused, _) = import(&unmapped, Some(true)).await;
    let (dry, planned) = import(&table, None).await;
    let (written, imported) = import(&table, Some(true)).await;
    let (again, repeated) = import(&table, Some(true)).await;

    assert_eq!(refused, StatusCode::BAD_REQUEST);
    assert_eq!(dry, StatusCode::OK);
    assert_eq!(planned["import"]["is_dry_run"], json!(true));
    assert_eq!(planned["import"]["routing_written"], json!(false));
    assert_eq!(planned["import"]["not_carried"], json!(["rules"]));
    assert_eq!(written, StatusCode::OK);
    assert_eq!(imported["import"]["routing_written"], json!(true));
    assert_eq!(imported["import"]["lanes"], json!(3));
    assert_eq!(again, StatusCode::OK);
    assert_eq!(repeated["import"]["routing_written"], json!(false));
}

#[tokio::test]
async fn only_a_quest_without_a_recorded_route_answers_not_found() {
    let fixture = Fixture::new().await;
    let (_, read) = fixture.call("GET", "/v2/decision-model", None).await;
    let revision = read["decision_model"]["revision"].as_i64().unwrap();
    let settings = |revision: i64, daily_cap: u32| {
        json!({
            "revision": revision, "enabled": false, "provider_id": null, "model_id": null,
            "daily_cap": daily_cap, "confidence_floor": 0.8, "uses": {"kind": true, "triage": false},
            "lane_may_go_down": true
        })
    };
    let item = |index: usize| json!({"id": format!("item-{index}"), "project_id": "atlas", "input": "Fix the crash.", "label": "debug"});
    let scoring = |items: Vec<Value>| json!({"use": "kind", "items": items, "budget_micros": 10, "floor": 0.8});
    let failures = [
        (
            "POST",
            "/v2/decision-model".to_owned(),
            Some(settings(revision - 1, 10)),
            StatusCode::BAD_REQUEST,
        ),
        (
            "POST",
            "/v2/decision-model".to_owned(),
            Some(settings(revision, 5000)),
            StatusCode::BAD_REQUEST,
        ),
        (
            "POST",
            "/v2/decision-model".to_owned(),
            Some(json!({"revision": revision})),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "POST",
            "/v2/decision-model/projects".to_owned(),
            Some(json!({"revision": revision, "project_ids": ["../elsewhere"]})),
            StatusCode::BAD_REQUEST,
        ),
        (
            "POST",
            "/v2/decision-model/projects".to_owned(),
            Some(json!({"revision": revision, "project_ids": ["unregistered"]})),
            StatusCode::BAD_REQUEST,
        ),
        (
            "POST",
            "/v2/decision-model/address/confirm".to_owned(),
            Some(json!({"revision": revision - 1})),
            StatusCode::BAD_REQUEST,
        ),
        (
            "POST",
            "/v2/decision-model/ceiling".to_owned(),
            Some(json!({"ceiling": null, "revision": revision - 1})),
            StatusCode::BAD_REQUEST,
        ),
        (
            "GET",
            "/v2/decision-model/decisions?limit=0".to_owned(),
            None,
            StatusCode::BAD_REQUEST,
        ),
        (
            "GET",
            "/v2/decision-model/decisions?limit=many".to_owned(),
            None,
            StatusCode::BAD_REQUEST,
        ),
        (
            "POST",
            "/v2/decision-model/score".to_owned(),
            Some(scoring(vec![item(0)])),
            StatusCode::BAD_REQUEST,
        ),
        (
            "POST",
            "/v2/decision-model/score".to_owned(),
            Some(scoring((0..301).map(item).collect())),
            StatusCode::BAD_REQUEST,
        ),
        (
            "POST",
            "/v2/decision-model/v1-import".to_owned(),
            Some(json!({"routing": []})),
            StatusCode::BAD_REQUEST,
        ),
        (
            "POST",
            "/v2/decision-model/cards/unknown/apply".to_owned(),
            Some(json!({"digest": "unknown"})),
            StatusCode::BAD_REQUEST,
        ),
        (
            "POST",
            "/v2/decision-model/cards/unknown/apply".to_owned(),
            Some(json!({})),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "POST",
            "/v2/decision-model/cards/unknown/decline".to_owned(),
            Some(json!({"digest": "unknown"})),
            StatusCode::BAD_REQUEST,
        ),
        (
            "GET",
            "/v2/tasks/unknown/route".to_owned(),
            None,
            StatusCode::BAD_REQUEST,
        ),
        (
            "GET",
            "/v2/tasks/..%2Felsewhere/route".to_owned(),
            None,
            StatusCode::BAD_REQUEST,
        ),
    ];

    for (method, path, body, expected) in failures {
        let (status, reply) = fixture.call(method, &path, body).await;
        assert_eq!(status, expected, "{method} {path}: {reply}");
    }
    let (listed, cards) = fixture.call("GET", "/v2/decision-model/cards", None).await;
    let (anonymous, _) = fixture
        .send("GET", "/v2/decision-model/cards", None, None)
        .await;
    assert_eq!(listed, StatusCode::OK, "{cards}");
    assert_ne!(anonymous, StatusCode::NOT_FOUND);
    assert_eq!(anonymous.as_u16() / 100, 4);
}

#[tokio::test]
async fn an_applied_import_of_an_unpriced_model_needs_its_own_flag() {
    let fixture = Fixture::new().await;
    let table = json!({
        "default_lane": "build", "escalate_to": "deep", "review_lane": "check",
        "lanes": {
            "build": {"harness": "claude", "model": "m-build"},
            "deep": {"harness": "codex", "model": "m-deep", "effort": "high"},
            "check": {"harness": "codex", "model": "m-check"}
        },
        "decide": {"model": "typesafe/jev-1.14", "api": "system-one", "uses": {"kind": true}, "projects": []}
    });

    let (planned, plan) = fixture
        .call(
            "POST",
            "/v2/decision-model/v1-import",
            Some(json!({"routing": table})),
        )
        .await;
    let (refused, refusal) = fixture
        .call(
            "POST",
            "/v2/decision-model/v1-import",
            Some(json!({"routing": table, "apply": true})),
        )
        .await;
    let (_, untouched) = fixture.call("GET", "/v2/decision-model", None).await;
    let (allowed, _) = fixture
        .call(
            "POST",
            "/v2/decision-model/v1-import",
            Some(json!({"routing": table, "apply": true, "allow_unbounded_model": true})),
        )
        .await;
    let (_, imported) = fixture.call("GET", "/v2/decision-model", None).await;

    assert_eq!(planned, StatusCode::OK, "{plan}");
    assert_eq!(plan["import"]["is_model_bounded"], json!(false));
    assert_eq!(refused, StatusCode::BAD_REQUEST, "{refusal}");
    assert!(
        refusal["error"]
            .as_str()
            .unwrap()
            .contains("--allow-unbounded-model"),
        "{refusal}"
    );
    assert_ne!(
        untouched["decision_model"]["model"]["id"],
        json!("typesafe/jev-1.14")
    );
    assert_eq!(allowed, StatusCode::OK);
    assert_eq!(
        imported["decision_model"]["model"]["id"],
        json!("typesafe/jev-1.14")
    );
    assert_eq!(
        imported["decision_model"]["model"]["is_owner_choice"],
        json!(false)
    );
}
