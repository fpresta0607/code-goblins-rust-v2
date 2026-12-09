#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{resources::ResourcePolicy, session::SessionService, workflow::WorkflowService};
use goblinsd::{
    application::Application,
    control::{ConnectionInfo, Control, router},
};
use http_body_util::BodyExt;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    sync::{Arc, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:32133";
const INSTANCE: &str = "storage-instance";
const GIGABYTE: u64 = 1_000_000_000;

#[derive(Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Worktrees,
    BuildCaches,
    PackageStores,
    Agents,
    Logs,
    History,
    Temporary,
    Other,
}

#[derive(Deserialize)]
struct KindShape {
    kind: Kind,
    bytes: u64,
    regenerable_bytes: u64,
}

#[derive(Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
enum Level {
    Ok,
    Hold,
    Unknown,
}

#[derive(Deserialize)]
struct DiskShape {
    free_bytes: Option<u64>,
    floor_bytes: u64,
    level: Level,
}

#[derive(Deserialize)]
struct ProjectShape {
    project_id: String,
    bytes: u64,
}

#[derive(Deserialize)]
struct DayShape {
    at_ms: u64,
    bytes: u64,
}

#[derive(Deserialize)]
struct HeldShape {
    what: String,
    why: String,
}

#[derive(Deserialize, PartialEq, Eq, Debug)]
struct RemovedShape {
    what: String,
    why: String,
    bytes: Option<u64>,
    at_ms: u64,
}

#[derive(Deserialize)]
struct StorageShape {
    kinds: Vec<KindShape>,
    regenerable_limit_bytes: u64,
    measured_at_ms: Option<u64>,
    reclaimable_bytes: u64,
    disk: DiskShape,
    projects: Vec<ProjectShape>,
    trend: Vec<DayShape>,
    held: Vec<HeldShape>,
    removed: Vec<RemovedShape>,
}

#[derive(Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
enum Class {
    Regenerable,
    History,
    Protected,
}

#[derive(Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
enum Action {
    Delete,
    Archive,
    Keep,
}

#[derive(Deserialize)]
struct RetentionKindShape {
    kind: String,
    class: Class,
    keep_days: Option<u64>,
    keep_count: Option<u64>,
    action: Action,
}

#[derive(Deserialize)]
struct RetentionEntryShape {
    #[serde(flatten)]
    current: RetentionKindShape,
    seed: RetentionKindShape,
}

#[derive(Deserialize)]
struct RetentionShape {
    regenerable_limit_bytes: u64,
    seed_regenerable_limit_bytes: u64,
    kinds: Vec<RetentionEntryShape>,
}

fn storage_report(value: &Value) -> StorageShape {
    let report: StorageShape = serde_json::from_value(value.clone()).unwrap();
    assert!(report.regenerable_limit_bytes > 0);
    assert!(report.reclaimable_bytes <= report.kinds.iter().map(|kind| kind.bytes).sum());
    assert!(
        report
            .kinds
            .iter()
            .all(|kind| kind.regenerable_bytes <= kind.bytes)
    );
    let expected_level = match report.disk.free_bytes {
        None => Level::Unknown,
        Some(free) if free < report.disk.floor_bytes => Level::Hold,
        Some(_) => Level::Ok,
    };
    assert_eq!(report.disk.level, expected_level);
    assert!(
        report
            .projects
            .iter()
            .all(|project| !project.project_id.is_empty() && project.bytes > 0)
    );
    assert!(
        report
            .trend
            .iter()
            .all(|day| day.at_ms > 0 || day.bytes == 0)
    );
    assert!(
        report
            .held
            .iter()
            .all(|held| !held.what.is_empty() && !held.why.is_empty())
    );
    assert!(
        report.removed.iter().all(|removed| !removed.what.is_empty()
            && !removed.why.is_empty()
            && removed.at_ms > 0)
    );
    report
}

fn retention_view(value: &Value) -> RetentionShape {
    let view: RetentionShape = serde_json::from_value(value.clone()).unwrap();
    assert!(view.regenerable_limit_bytes > 0 && view.seed_regenerable_limit_bytes > 0);
    for entry in &view.kinds {
        for kind in [&entry.current, &entry.seed] {
            assert!(!kind.kind.is_empty());
            assert!(kind.keep_days.is_none_or(|days| days > 0));
            assert_eq!(kind.keep_days.is_none(), kind.keep_count.is_none());
            assert_eq!(kind.class == Class::Protected, kind.action == Action::Keep);
        }
        assert_eq!(entry.current.kind, entry.seed.kind);
    }
    view
}

struct Fixture {
    _root: TempDir,
    _peer: TempDir,
    state: std::path::PathBuf,
    application: Arc<Application>,
    app: Router,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let peer = tempfile::tempdir().unwrap();
        let executable = peer.path().join("hc-fixture");
        fs::write(&executable, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();
        let service = SessionService::open(
            &root.path().join("state"),
            &executable,
            "goblins-storage-test",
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
        let application = Application::open(
            service.clone(),
            std::env::current_exe().unwrap(),
            format!("http://{HOST}"),
        )
        .await
        .unwrap();
        let control = Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows: WorkflowService::open(service.clone()).await.unwrap(),
            connection: ConnectionInfo {
                protocol_version: 1,
                address: HOST.parse().unwrap(),
                instance: INSTANCE.into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        };
        Self {
            state: service.state_dir.clone(),
            _root: root,
            _peer: peer,
            application,
            app: router(control),
        }
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        is_owner: bool,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", HOST)
            .header("Origin", format!("http://{HOST}"))
            .header("Content-Type", "application/json");
        if is_owner {
            request = request.header("X-Goblins-Token", INSTANCE);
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
        self.send(method, path, body, true).await
    }
}

fn write(path: &std::path::Path, bytes: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; bytes]).unwrap();
}

#[tokio::test]
async fn storage_reports_nothing_measured_before_the_first_walk() {
    let fixture = Fixture::new().await;

    let (status, value) = fixture.call("GET", "/v2/storage", None).await;

    assert_eq!(status, StatusCode::OK, "{value}");
    let report = storage_report(&value);
    assert_eq!(report.measured_at_ms, None);
    assert!(report.kinds.is_empty());
    assert_eq!(report.regenerable_limit_bytes, 20 * GIGABYTE);
}

#[tokio::test]
async fn storage_reports_what_a_walk_measured_in_the_web_contract() {
    let fixture = Fixture::new().await;
    write(
        &fixture.state.join("worktrees/project/w1/src/main.rs"),
        1000,
    );
    write(
        &fixture.state.join("worktrees/project/w1/target/debug/app"),
        4000,
    );
    fixture
        .application
        .storage
        .tick(goblins_core::state::now_ms())
        .await
        .unwrap();

    let (status, value) = fixture.call("GET", "/v2/storage", None).await;

    assert_eq!(status, StatusCode::OK, "{value}");
    let report = storage_report(&value);
    assert!(report.measured_at_ms.is_some());
    let kind = |wanted: Kind| {
        let found = report
            .kinds
            .iter()
            .find(|kind| kind.kind == wanted)
            .unwrap();
        (found.bytes, found.regenerable_bytes)
    };
    assert_eq!(kind(Kind::Worktrees), (1000, 0));
    assert_eq!(kind(Kind::BuildCaches), (4000, 4000));
    assert_eq!(
        report
            .projects
            .iter()
            .map(|project| (project.project_id.as_str(), project.bytes))
            .collect::<Vec<_>>(),
        [("project", 5000)]
    );
    assert_eq!(report.trend.len(), 1);
}

#[tokio::test]
async fn retention_change_applies_once_and_both_routes_answer_in_the_web_contract() {
    let fixture = Fixture::new().await;
    let change = json!({
        "operation_id": "retention-1",
        "regenerable_limit_bytes": 50 * GIGABYTE,
        "kinds": [{"kind": "worktrees", "keep_days": 7, "keep_count": 2, "action": "delete"}]
    });

    let (first_status, first) = fixture
        .call("POST", "/v2/storage/retention", Some(change.clone()))
        .await;
    let (again_status, again) = fixture
        .call("POST", "/v2/storage/retention", Some(change))
        .await;
    let (read_status, read) = fixture.call("GET", "/v2/storage/retention", None).await;
    let (_, storage) = fixture.call("GET", "/v2/storage", None).await;

    assert_eq!(
        (first_status, again_status, read_status),
        (StatusCode::OK, StatusCode::OK, StatusCode::OK)
    );
    assert_eq!(first, again);
    assert_eq!(first, read);
    let view = retention_view(&read);
    assert_eq!(view.regenerable_limit_bytes, 50 * GIGABYTE);
    assert_eq!(view.seed_regenerable_limit_bytes, 20 * GIGABYTE);
    let worktrees = view
        .kinds
        .iter()
        .find(|entry| entry.current.kind == "worktrees")
        .unwrap();
    assert_eq!(
        (worktrees.current.keep_days, worktrees.current.keep_count),
        (Some(7), Some(2))
    );
    assert_eq!(worktrees.seed.keep_days, Some(3));
    assert_eq!(
        storage_report(&storage).regenerable_limit_bytes,
        50 * GIGABYTE
    );
}

#[tokio::test]
async fn retention_change_refuses_what_the_rules_do_not_allow() {
    let fixture = Fixture::new().await;
    fixture
        .call(
            "POST",
            "/v2/storage/retention",
            Some(json!({"operation_id": "used", "regenerable_limit_bytes": 30 * GIGABYTE})),
        )
        .await;

    for (case, body, expected) in [
        (
            "a protected kind made removable",
            json!({"operation_id": "a", "kinds": [{"kind": "secrets", "keep_days": 1, "keep_count": 0, "action": "delete"}]}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "a limit out of bounds",
            json!({"operation_id": "b", "regenerable_limit_bytes": 1}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "a field the route does not take",
            json!({"operation_id": "c", "regenerable_limit_bytes": 30 * GIGABYTE, "force": true}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "no operation",
            json!({"regenerable_limit_bytes": 30 * GIGABYTE}),
            StatusCode::BAD_REQUEST,
        ),
        (
            "an operation already used for another change",
            json!({"operation_id": "used", "regenerable_limit_bytes": 40 * GIGABYTE}),
            StatusCode::CONFLICT,
        ),
    ] {
        let (status, value) = fixture
            .call("POST", "/v2/storage/retention", Some(body))
            .await;

        assert_eq!(status, expected, "{case}: {value}");
        assert!(
            value["error"]
                .as_str()
                .is_some_and(|error| !error.is_empty()),
            "{case}"
        );
    }
    let (_, read) = fixture.call("GET", "/v2/storage/retention", None).await;
    assert_eq!(retention_view(&read).regenerable_limit_bytes, 30 * GIGABYTE);
}

#[tokio::test]
async fn storage_routes_refuse_a_caller_without_the_owner_token() {
    let fixture = Fixture::new().await;

    for (method, path) in [
        ("GET", "/v2/storage"),
        ("GET", "/v2/storage/retention"),
        ("POST", "/v2/storage/retention"),
        ("POST", "/v2/storage/clear"),
    ] {
        let body = (method == "POST")
            .then(|| json!({"operation_id": "x", "regenerable_limit_bytes": 30 * GIGABYTE}));

        let (status, _) = fixture.send(method, path, body, false).await;

        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
}

fn settled(path: &std::path::Path, bytes: usize, age_ms: i64) {
    write(path, bytes);
    let at = std::time::SystemTime::now() - std::time::Duration::from_millis(age_ms as u64);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

const DAY_MS: i64 = 86_400_000;

#[tokio::test]
async fn clear_removes_settled_leftovers_once_records_each_and_keeps_fresh_ones() {
    let fixture = Fixture::new().await;
    let state = &fixture.state;
    settled(&state.join("chats/c1/.write-old"), 100, 2 * DAY_MS);
    settled(&state.join("agents/.registry-old"), 50, 3 * DAY_MS);
    settled(&state.join("shipping/fresh.md"), 20, 0);
    fixture
        .application
        .storage
        .tick(goblins_core::state::now_ms())
        .await
        .unwrap();
    let (_, before) = fixture.call("GET", "/v2/storage", None).await;

    let (status, value) = fixture
        .call(
            "POST",
            "/v2/storage/clear",
            Some(json!({"operation_id": "clear-1"})),
        )
        .await;
    settled(&state.join("chats/c2/.write-later"), 10, 2 * DAY_MS);
    let (again_status, again) = fixture
        .call(
            "POST",
            "/v2/storage/clear",
            Some(json!({"operation_id": "clear-1"})),
        )
        .await;

    assert_eq!(storage_report(&before).reclaimable_bytes, 150);
    assert_eq!(
        (status, again_status),
        (StatusCode::OK, StatusCode::OK),
        "{value}"
    );
    let report = storage_report(&value);
    let mut removed: Vec<(String, Option<u64>)> = report
        .removed
        .iter()
        .map(|removed| (removed.what.clone(), removed.bytes))
        .collect();
    removed.sort();
    assert_eq!(
        removed,
        [
            ("agents/.registry-old".to_owned(), Some(50)),
            ("chats/c1/.write-old".to_owned(), Some(100)),
        ]
    );
    assert_eq!(report.reclaimable_bytes, 0);
    assert!(!state.join("chats/c1/.write-old").exists());
    assert!(!state.join("agents/.registry-old").exists());
    assert!(state.join("shipping/fresh.md").exists());
    assert!(state.join("chats/c2/.write-later").exists());
    assert_eq!(fs::read_dir(state.join(".trash")).unwrap().count(), 0);
    assert_eq!(storage_report(&again).removed.len(), 2);
}

#[tokio::test]
async fn clear_refuses_a_request_it_does_not_take() {
    let fixture = Fixture::new().await;

    for (case, body) in [
        ("nothing", json!({})),
        (
            "an operation that is not an identifier",
            json!({"operation_id": "../clear"}),
        ),
        (
            "a field the route does not take",
            json!({"operation_id": "clear-2", "everything": true}),
        ),
    ] {
        let (status, value) = fixture.call("POST", "/v2/storage/clear", Some(body)).await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{case}: {value}");
        assert!(
            value["error"]
                .as_str()
                .is_some_and(|error| !error.is_empty()),
            "{case}"
        );
    }
}
