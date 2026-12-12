#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    controller::write_json, resources::ResourcePolicy, session::SessionService, state::now_ms,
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
const OWNER_TOKEN: &str = "storage-owner-token";
const CONTRACT_KINDS: [&str; 6] = [
    "worktrees",
    "build_caches",
    "package_stores",
    "agents",
    "logs",
    "history",
];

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
    root: TempDir,
    application: Arc<Application>,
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

    async fn measured(&self) {
        self.application.storage.tick(now_ms()).await.unwrap();
    }
}

fn assert_web_contract(report: &Value) {
    let kinds = report["kinds"].as_array().unwrap();
    let names: Vec<&str> = kinds
        .iter()
        .map(|entry| entry["kind"].as_str().unwrap())
        .collect();
    assert_eq!(names, CONTRACT_KINDS, "{report}");
    for entry in kinds {
        assert!(entry["bytes"].is_u64(), "{entry}");
        assert!(entry["is_regenerable"].is_boolean(), "{entry}");
    }
    assert!(report["regenerable_limit_bytes"].as_u64().unwrap() > 0);
    assert!(report["measured_at_ms"].is_u64(), "{report}");
    assert!(report["reclaimable_bytes"].is_u64(), "{report}");
}

#[tokio::test]
async fn the_storage_report_waits_for_the_first_walk_and_then_keeps_the_web_contract() {
    let fixture = Fixture::new().await;

    let (before, refused) = fixture.call("GET", "/v2/storage", None).await;
    fixture.measured().await;
    let (after, report) = fixture.call("GET", "/v2/storage", None).await;

    assert_eq!(before, StatusCode::SERVICE_UNAVAILABLE, "{refused}");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("not been measured")
    );
    assert_eq!(after, StatusCode::OK, "{report}");
    assert_web_contract(&report);
    let history = &report["kinds"][5];
    assert!(history["bytes"].as_u64().unwrap() > 0, "{report}");
    assert_eq!(history["is_regenerable"], false);
}

#[tokio::test]
async fn the_owner_sets_the_limit_and_a_limit_below_one_gigabyte_is_refused() {
    let fixture = Fixture::new().await;
    fixture.measured().await;

    let (raised, report) = fixture
        .call(
            "POST",
            "/v2/storage/limit",
            Some(json!({"regenerable_limit_bytes": 50_000_000_000u64})),
        )
        .await;
    let (tiny, refused) = fixture
        .call(
            "POST",
            "/v2/storage/limit",
            Some(json!({"regenerable_limit_bytes": 1})),
        )
        .await;
    let (_, kept) = fixture.call("GET", "/v2/storage", None).await;

    assert_eq!(raised, StatusCode::OK, "{report}");
    assert_web_contract(&report);
    assert_eq!(report["regenerable_limit_bytes"], 50_000_000_000u64);
    assert_eq!(tiny, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(kept["regenerable_limit_bytes"], 50_000_000_000u64);
}

#[tokio::test]
async fn retention_shows_the_policy_and_refuses_to_make_protected_work_removable() {
    let fixture = Fixture::new().await;

    let (read, policy) = fixture.call("GET", "/v2/storage/retention", None).await;
    let (changed, longer) = fixture
        .call(
            "POST",
            "/v2/storage/retention",
            Some(json!({"operation_id": "keep-worktrees-longer", "kinds": [
                {"kind": "worktrees", "keep_days": 10, "keep_count": 0, "action": "delete"}
            ]})),
        )
        .await;
    let (protected, refused) = fixture
        .call(
            "POST",
            "/v2/storage/retention",
            Some(json!({"operation_id": "clear-unlanded", "kinds": [
                {"kind": "unlanded_work", "keep_days": 1, "keep_count": 0, "action": "delete"}
            ]})),
        )
        .await;

    assert_eq!(read, StatusCode::OK, "{policy}");
    let tables = policy["tables"].as_array().unwrap();
    assert_eq!(tables.len(), 14);
    assert!(
        tables
            .iter()
            .any(|rule| rule["table"] == "agent_programs_v1" && rule["follows"] == "engine"),
    );
    assert!(
        tables
            .iter()
            .any(|rule| rule["table"] == "owner_key_requests_v1" && rule["follows"] == "engine"),
        "{policy}"
    );
    assert_eq!(changed, StatusCode::OK, "{longer}");
    let worktrees = longer["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["kind"] == "worktrees")
        .unwrap();
    assert_eq!(worktrees["keep_days"], 10);
    assert_eq!(worktrees["seed"]["keep_days"], 3);
    assert_eq!(protected, StatusCode::BAD_REQUEST, "{refused}");
}

#[tokio::test]
async fn storage_routes_refuse_a_caller_without_the_owner_token() {
    let fixture = Fixture::new().await;
    fixture.measured().await;

    for (method, path, body) in [
        ("GET", "/v2/storage", None),
        (
            "POST",
            "/v2/storage/limit",
            Some(json!({"regenerable_limit_bytes": 50_000_000_000u64})),
        ),
        ("GET", "/v2/storage/retention", None),
        (
            "POST",
            "/v2/storage/clear",
            Some(json!({"operation_id": "clear-without-token"})),
        ),
    ] {
        let (status, _) = fixture.send(method, path, body, None).await;

        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
}

#[tokio::test]
async fn clearing_starts_a_pass_and_an_operation_that_is_not_an_identifier_is_refused() {
    let fixture = Fixture::new().await;
    fixture.measured().await;

    let (cleared, report) = fixture
        .call(
            "POST",
            "/v2/storage/clear",
            Some(json!({"operation_id": "clear-one"})),
        )
        .await;
    let (repeated, _) = fixture
        .call(
            "POST",
            "/v2/storage/clear",
            Some(json!({"operation_id": "clear-one"})),
        )
        .await;
    let (outside, refused) = fixture
        .call(
            "POST",
            "/v2/storage/clear",
            Some(json!({"operation_id": "../outside"})),
        )
        .await;

    assert_eq!(cleared, StatusCode::OK, "{report}");
    assert_web_contract(&report);
    assert_eq!(repeated, StatusCode::OK);
    assert_eq!(outside, StatusCode::BAD_REQUEST, "{refused}");
}

fn aged(path: &std::path::Path, days: u64) {
    let then = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
    for entry in [path.to_path_buf(), path.join("clip.wav")] {
        fs::File::open(&entry).unwrap().set_modified(then).unwrap();
    }
}

#[tokio::test]
async fn a_pass_clears_a_day_old_leftover_and_keeps_a_fresh_one() {
    let fixture = Fixture::new().await;
    let state = fixture.root.path().join("state");
    for scratch in ["old-scratch", "new-scratch"] {
        fs::create_dir_all(state.join("speech-tmp").join(scratch)).unwrap();
        fs::write(state.join("speech-tmp").join(scratch).join("clip.wav"), "x").unwrap();
    }
    aged(&state.join("speech-tmp/old-scratch"), 2);
    fixture.measured().await;
    fixture
        .call(
            "POST",
            "/v2/storage/clear",
            Some(json!({"operation_id": "clear-leftovers"})),
        )
        .await;

    for _ in 0..40 {
        fixture
            .application
            .housekeeping
            .tick(now_ms())
            .await
            .unwrap();
    }

    assert!(!state.join("speech-tmp/old-scratch").exists());
    assert!(state.join("speech-tmp/new-scratch/clip.wav").exists());
    let trash = state.join(".trash");
    assert!(!trash.exists() || fs::read_dir(&trash).unwrap().next().is_none());
}

const SETTLED_IN_JANUARY_2025: i64 = 1_735_689_600_000;

fn settle_a_quest(state: &std::path::Path, id: &str) {
    let db = rusqlite::Connection::open(state.join("state.sqlite3")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let stored = json!({"record": {
        "project_id": "shop",
        "state": "ready",
        "cleanup": "removed",
        "updated_at_ms": SETTLED_IN_JANUARY_2025,
        "steps": [],
    }});
    db.execute(
        "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2)",
        rusqlite::params![id, stored.to_string()],
    )
    .unwrap();
}

#[tokio::test]
async fn an_archived_quest_reads_back_and_its_month_goes_only_on_the_owners_press() {
    let fixture = Fixture::new().await;
    settle_a_quest(&fixture.root.path().join("state"), "quest-old");
    let archive = fixture.application.housekeeping.archive();
    let mut cursor = None;
    loop {
        match archive.step(cursor.clone(), now_ms()).await.unwrap() {
            goblins_core::archive::Step::Finished => break,
            goblins_core::archive::Step::Examined(next) => cursor = Some(next),
            goblins_core::archive::Step::Working => {}
            goblins_core::archive::Step::Held { why, .. } => panic!("{why}"),
        }
    }

    let (read, archived) = fixture
        .call("GET", "/v2/storage/archive/task/quest-old", None)
        .await;
    let (missing, _) = fixture
        .call("GET", "/v2/storage/archive/task/quest-never", None)
        .await;
    let (listed, page) = fixture.call("GET", "/v2/storage/archive/task", None).await;
    let (unknown_kind, _) = fixture.call("GET", "/v2/storage/archive/tasks", None).await;
    let (current, refused_current) = fixture
        .call(
            "POST",
            "/v2/storage/archive/delete",
            Some(json!({"operation_id": "forget-now", "through_month": "2999-01"})),
        )
        .await;
    let (malformed, _) = fixture
        .call(
            "POST",
            "/v2/storage/archive/delete",
            Some(json!({"operation_id": "forget-bad", "through_month": "2025-13"})),
        )
        .await;
    let (deleted, months) = fixture
        .call(
            "POST",
            "/v2/storage/archive/delete",
            Some(json!({"operation_id": "forget-2025-01", "through_month": "2025-01"})),
        )
        .await;
    let (gone, _) = fixture
        .call("GET", "/v2/storage/archive/task/quest-old", None)
        .await;

    assert_eq!(read, StatusCode::OK, "{archived}");
    assert_eq!(archived["record"]["state"], "ready");
    assert_eq!(archived["archived"]["month"], "2025-01");
    assert_eq!(missing, StatusCode::NOT_FOUND);
    assert_eq!(listed, StatusCode::OK, "{page}");
    assert_eq!(page["units"][0]["id"], "quest-old");
    assert_eq!(page["units"][0]["month"], "2025-01");
    assert_eq!(unknown_kind, StatusCode::NOT_FOUND);
    assert_eq!(current, StatusCode::BAD_REQUEST, "{refused_current}");
    assert_eq!(malformed, StatusCode::BAD_REQUEST);
    assert_eq!(deleted, StatusCode::OK, "{months}");
    assert_eq!(months["months"], json!(["2025-01"]));
    assert_eq!(months["units"], 1);
    assert_eq!(gone, StatusCode::NOT_FOUND);
    assert!(
        !fixture
            .root
            .path()
            .join("state/archive/2025-01.sqlite3")
            .exists()
    );
}

fn settle_a_quest_with_a_finished_turn(state: &std::path::Path, id: &str) -> std::path::PathBuf {
    let db = rusqlite::Connection::open(state.join("state.sqlite3")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let (chat, session, instance) = (
        format!("chat-{id}"),
        format!("session-{id}"),
        format!("instance-{id}"),
    );
    let stored = json!({"record": {
        "project_id": "shop",
        "state": "ready",
        "cleanup": "removed",
        "updated_at_ms": SETTLED_IN_JANUARY_2025,
        "steps": [{"chat_id": chat}],
    }});
    let finished = |session: Option<&str>| {
        json!({"record": {"state": "completed", "session_id": session, "updated_at_ms": 0}})
            .to_string()
    };
    db.execute(
        "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2)",
        rusqlite::params![id, stored.to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO harness_chats(id,stored) VALUES(?1,?2)",
        rusqlite::params![chat, json!({"instance_id": instance}).to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES(?1,'turn-1',1,?2)",
        rusqlite::params![chat, finished(Some(&session))],
    )
    .unwrap();
    db.execute(
        "INSERT INTO sessions(id,request_digest,priority,created_at_ms,data)
         VALUES(?1,'digest',0,0,'{\"record\":{\"updated_at_ms\":0,\"launch_state\":\"exited\"}}')",
        [&session],
    )
    .unwrap();
    db.execute(
        "INSERT INTO session_events(session_id,kind,payload,created_at_ms) VALUES(?1,'started','{}',0)",
        [&session],
    )
    .unwrap();
    db.execute(
        "INSERT INTO harness_chats(id,stored) VALUES('newer','{\"instance_id\":\"newer\"}')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES('newer','turn-1',1,?1)",
        [finished(None)],
    )
    .unwrap();
    let turn = state.join("chats").join(&instance).join("turn-1");
    fs::create_dir_all(&turn).unwrap();
    fs::write(
        turn.join("journal.jsonl"),
        "{\"settled\":true}\n".repeat(64),
    )
    .unwrap();
    turn
}

fn count(state: &std::path::Path, query: &str, id: &str) -> i64 {
    rusqlite::Connection::open(state.join("state.sqlite3"))
        .unwrap()
        .query_row(query, [id], |row| row.get(0))
        .unwrap()
}

#[tokio::test]
async fn the_controllers_own_tick_archives_a_settled_quest_with_its_sessions_journals_and_turn_folders()
 {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new().await;
    let state = fixture.root.path().join("state");
    let turn = settle_a_quest_with_a_finished_turn(&state, "quest-old");
    const ARCHIVED: &str = "SELECT count(*) FROM archive_index_v1 WHERE id=?1 AND state='archived'";

    let mut ticks = 0;
    while count(&state, ARCHIVED, "quest-old") == 0 {
        ticks += 1;
        assert!(ticks <= 200, "the tick never archived the settled quest");
        fixture.application.tick().await.unwrap();
    }

    assert_eq!(
        count(
            &state,
            "SELECT count(*) FROM autonomous_tasks_v1 WHERE id=?1",
            "quest-old"
        ),
        0
    );
    for (query, id) in [
        (
            "SELECT count(*) FROM harness_chats WHERE id=?1",
            "chat-quest-old",
        ),
        (
            "SELECT count(*) FROM harness_turns WHERE chat_id=?1",
            "chat-quest-old",
        ),
        (
            "SELECT count(*) FROM sessions WHERE id=?1",
            "session-quest-old",
        ),
        (
            "SELECT count(*) FROM session_events WHERE session_id=?1",
            "session-quest-old",
        ),
    ] {
        assert_eq!(count(&state, query, id), 0, "{query}");
    }
    assert_eq!(
        count(
            &state,
            "SELECT count(*) FROM harness_chats WHERE id=?1",
            "newer"
        ),
        1,
        "a chat that is not the quest's stays live"
    );
    assert!(
        !turn.exists(),
        "the turn folder and its journal left the live state"
    );
    let month = state.join("archive/2025-01.sqlite3");
    assert_eq!(
        fs::metadata(&month).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let (read, archived) = fixture
        .call("GET", "/v2/storage/archive/task/quest-old", None)
        .await;
    assert_eq!(read, StatusCode::OK, "{archived}");
    assert_eq!(archived["record"]["state"], "ready");
}

const GIGABYTE: u64 = 1_000_000_000;

fn measured_as(state: &std::path::Path, unit: &str, bytes: u64, modified_at_ms: i64) {
    let db = rusqlite::Connection::open(state.join("state.sqlite3")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let changed = db
        .execute(
            "UPDATE storage_units_v1 SET bytes=?2,modified_at_ms=?3 WHERE unit=?1",
            rusqlite::params![unit, bytes as i64, modified_at_ms],
        )
        .unwrap();
    assert_eq!(changed, 1, "{unit} was not measured");
}

fn an_unlanded_quest_owns(state: &std::path::Path, worktree: &std::path::Path) {
    let db = rusqlite::Connection::open(state.join("state.sqlite3")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let stored = json!({"record": {
        "state": "ready",
        "cleanup": "retained",
        "updated_at_ms": SETTLED_IN_JANUARY_2025,
        "follow_ups": [],
        "worktree": {"id": "unlanded", "project_id": "shop", "path": worktree},
    }});
    db.execute(
        "INSERT INTO autonomous_tasks_v1(id,stored) VALUES('unlanded',?1)",
        [stored.to_string()],
    )
    .unwrap();
}

async fn a_whole_pass(fixture: &Fixture) {
    for _ in 0..80 {
        fixture
            .application
            .housekeeping
            .tick(now_ms())
            .await
            .unwrap();
    }
}

async fn leftovers_beside_unlanded_work(
    fixture: &Fixture,
    unlanded_bytes: u64,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let state = fixture.root.path().join("state").canonicalize().unwrap();
    for scratch in ["first", "second", "third"] {
        fs::create_dir_all(state.join("speech-tmp").join(scratch)).unwrap();
        fs::write(state.join("speech-tmp").join(scratch).join("clip.wav"), "x").unwrap();
    }
    let worktree = state.join("worktrees/shop/unlanded");
    fs::create_dir_all(&worktree).unwrap();
    fs::write(worktree.join("draft.txt"), "unsaved\n").unwrap();
    an_unlanded_quest_owns(&state, &worktree);
    fixture.measured().await;
    let now = now_ms();
    measured_as(
        &state,
        "worktrees/shop/unlanded",
        unlanded_bytes,
        now - 5_000,
    );
    measured_as(&state, "speech-tmp/first", GIGABYTE, now - 4_000);
    measured_as(&state, "speech-tmp/second", GIGABYTE, now - 3_000);
    measured_as(&state, "speech-tmp/third", GIGABYTE, now - 2_000);
    (state, worktree)
}

fn leftovers_left(state: &std::path::Path) -> Vec<bool> {
    ["first", "second", "third"]
        .map(|scratch| state.join("speech-tmp").join(scratch).exists())
        .to_vec()
}

#[tokio::test]
async fn unlanded_work_far_over_the_limit_clears_nothing_while_rebuildable_data_is_under_it() {
    let fixture = Fixture::new().await;
    let (state, worktree) = leftovers_beside_unlanded_work(&fixture, 40 * GIGABYTE).await;

    let (lowered, report) = fixture
        .call(
            "POST",
            "/v2/storage/limit",
            Some(json!({"regenerable_limit_bytes": 4 * GIGABYTE})),
        )
        .await;
    a_whole_pass(&fixture).await;

    assert_eq!(lowered, StatusCode::OK, "{report}");
    assert_eq!(leftovers_left(&state), [true, true, true]);
    assert_eq!(
        fs::read_to_string(worktree.join("draft.txt")).unwrap(),
        "unsaved\n"
    );
    assert_eq!(report["regenerable_bytes"], 3 * GIGABYTE, "{report}");
    assert_eq!(report["held_bytes"], 40 * GIGABYTE, "{report}");
}

#[tokio::test]
async fn over_the_owners_limit_the_oldest_leftovers_go_first_until_under_and_unlanded_work_stays() {
    let fixture = Fixture::new().await;
    let (state, worktree) = leftovers_beside_unlanded_work(&fixture, 3 * GIGABYTE).await;

    a_whole_pass(&fixture).await;
    let under_the_seed_limit = leftovers_left(&state);
    let (lowered, report) = fixture
        .call(
            "POST",
            "/v2/storage/limit",
            Some(json!({"regenerable_limit_bytes": GIGABYTE})),
        )
        .await;
    a_whole_pass(&fixture).await;
    let (_, after) = fixture.call("GET", "/v2/storage", None).await;

    assert_eq!(under_the_seed_limit, [true, true, true]);
    assert_eq!(lowered, StatusCode::OK, "{report}");
    assert_eq!(report["regenerable_bytes"], 3 * GIGABYTE, "{report}");
    assert_eq!(report["held_bytes"], 3 * GIGABYTE, "{report}");
    assert_eq!(leftovers_left(&state), [false, false, true]);
    assert!(state.join("speech-tmp/third/clip.wav").exists());
    assert_eq!(
        fs::read_to_string(worktree.join("draft.txt")).unwrap(),
        "unsaved\n"
    );
    assert_eq!(after["regenerable_bytes"], GIGABYTE, "{after}");
    assert_eq!(after["held_bytes"], 3 * GIGABYTE, "{after}");
    let held: Vec<&str> = after["held"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["what"].as_str().unwrap())
        .collect();
    assert!(held.contains(&"worktrees/shop/unlanded"), "{after}");
}

#[tokio::test]
async fn the_storage_report_counts_the_ceo_turns_the_archive_keeps_live() {
    let fixture = Fixture::new().await;
    let db = rusqlite::Connection::open(fixture.root.path().join("state/state.sqlite3")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    db.execute(
        "INSERT INTO harness_chats(id,stored) VALUES('ceo','{\"instance_id\":\"instance-ceo\"}')",
        [],
    )
    .unwrap();
    for (ordinal, turn) in ["turn-1", "turn-2", "turn-3"].iter().enumerate() {
        db.execute(
            "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES('ceo',?1,?2,'{\"record\":{\"state\":\"completed\",\"updated_at_ms\":0}}')",
            rusqlite::params![turn, ordinal as i64],
        )
        .unwrap();
    }
    for turn in ["turn-1", "turn-2", "gone"] {
        db.execute(
            "INSERT INTO archive_kept_turns_v1(chat_id,turn_id,why,kept_at_ms) VALUES('ceo',?1,'a file is a link',0)",
            [turn],
        )
        .unwrap();
    }
    drop(db);

    fixture.measured().await;
    let (status, report) = fixture.call("GET", "/v2/storage", None).await;

    assert_eq!(status, StatusCode::OK, "{report}");
    let kept: Vec<&Value> = report["held"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["what"] == "ceo_turns")
        .collect();
    assert_eq!(kept.len(), 1, "{report}");
    let why = kept[0]["why"].as_str().unwrap();
    assert!(why.starts_with("2 CEO turns stay in the CEO chat"), "{why}");
    assert!(why.contains("7 days"), "{why}");
}
