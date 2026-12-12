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
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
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

fn shell(script: &str, path: &Path, input: &str) {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", script])
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    writer
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    assert!(writer.wait().unwrap().success(), "{script}");
}

fn write_executable(path: &Path, contents: &str) {
    shell("cat > \"$0\" && chmod 700 \"$0\"", path, contents);
}

struct Fixture {
    root: TempDir,
    store: goblins_core::state::StateStore,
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
            store: service.store.clone(),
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

fn aged(path: &std::path::Path, seconds: u64) {
    let then = std::time::SystemTime::now() - std::time::Duration::from_secs(seconds);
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
    aged(&state.join("speech-tmp/old-scratch"), 2 * 86_400);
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

fn finish_a_chat_whose_turn_replied(state: &std::path::Path) {
    let db = rusqlite::Connection::open(state.join("state.sqlite3")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    let turn = state.join("chats/instance-talk/turn-1");
    db.execute(
        "INSERT INTO harness_chats(id,stored) VALUES('talk',?1)",
        [json!({"instance_id": "instance-talk", "updated_at_ms": SETTLED_IN_JANUARY_2025, "spec": {"cwd": "/work/shop", "environment": {"set": {"API_TOKEN": "kept-out"}}}}).to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES('talk','turn-1',0,?1)",
        [json!({"directory": turn, "record": {"id": "turn-1", "state": "completed", "text": "Why is the build red?", "updated_at_ms": SETTLED_IN_JANUARY_2025}}).to_string()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO harness_chats(id,stored) VALUES('newer','{\"instance_id\":\"newer\"}')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES('newer','turn-1',0,?1)",
        [json!({"record": {"state": "completed", "updated_at_ms": now_ms()}}).to_string()],
    )
    .unwrap();
    fs::create_dir_all(&turn).unwrap();
    let events = [
        ("user", Some("Why is the build red?")),
        ("text_delta", Some("A test ")),
        ("text_delta", Some("fails.")),
        ("message", Some("A test fails.")),
        ("tool_start", None),
        ("message", Some("I fixed the test.")),
        ("message", Some("I fixed the test.")),
    ];
    let journal: String = events
        .iter()
        .enumerate()
        .map(|(at, (kind, text))| {
            let event = json!({"seq": at + 1, "turn_id": "turn-1", "kind": kind, "text": text, "data": {}, "created_at_ms": 0});
            format!("{event}\n")
        })
        .collect();
    fs::write(turn.join("events.jsonl"), journal).unwrap();
}

#[tokio::test]
async fn an_archived_chat_reads_back_its_agents_replies_from_the_archive() {
    let fixture = Fixture::new().await;
    let state = fixture.root.path().join("state");
    finish_a_chat_whose_turn_replied(&state);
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
    assert!(
        !state.join("chats/instance-talk").exists(),
        "the turn folder and its journal left the live state"
    );

    let (read, archived) = fixture
        .call("GET", "/v2/storage/archive/chat/talk", None)
        .await;

    assert_eq!(read, StatusCode::OK, "{archived}");
    assert_eq!(archived["turns"][0]["text"], "Why is the build red?");
    assert_eq!(archived["record"]["spec"]["cwd"], "/work/shop");
    assert!(
        !archived.to_string().contains("kept-out"),
        "the chat's environment never leaves the archive: {archived}"
    );
    assert_eq!(
        archived["replies"],
        json!([{"turn_id": "turn-1", "messages": ["A test fails.", "I fixed the test."]}])
    );
    assert_eq!(
        count(
            &state,
            "SELECT count(*) FROM harness_chats WHERE id=?1",
            "talk"
        ),
        0,
        "reading the archive leaves the chat archived"
    );
    let (again, _) = fixture
        .call("GET", "/v2/storage/archive/chat/talk", None)
        .await;
    assert_eq!(again, StatusCode::OK);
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
async fn a_measurement_schedules_cleanup_at_the_limit_and_stops_below_it() {
    for (bytes, removed) in [(GIGABYTE - 1, 0), (GIGABYTE, 1), (GIGABYTE + 1, 2)] {
        let fixture = Fixture::new().await;
        let state = state_of(&fixture);
        fixture.measured().await;
        let (status, report) = fixture
            .call(
                "POST",
                "/v2/storage/limit",
                Some(json!({"regenerable_limit_bytes": GIGABYTE})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{report}");
        a_whole_pass(&fixture).await;
        let due = next_due_ms(&state);
        for (name, size, seconds) in [
            ("first", 1, 60),
            ("second", 1, 40),
            ("third", bytes - 2, 20),
        ] {
            let folder = state.join("speech-tmp").join(name);
            fs::create_dir_all(&folder).unwrap();
            let file = fs::File::create(folder.join("clip.wav")).unwrap();
            file.set_len(size).unwrap();
            aged(&folder, seconds);
        }

        fixture.application.storage.measure_soon();
        fixture.measured().await;
        assert_eq!(next_due_ms(&state) < due, removed > 0, "{bytes}");
        a_whole_pass(&fixture).await;

        assert_eq!(leftovers_left(&state), [removed == 0, removed < 2, true]);
        let next = next_due_ms(&state);
        fixture.application.storage.measure_soon();
        fixture.measured().await;
        assert_eq!(next_due_ms(&state), next, "{bytes}");
        let (_, after) = fixture.call("GET", "/v2/storage", None).await;
        assert_eq!(after["regenerable_bytes"], GIGABYTE - 1, "{bytes}");
    }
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
    assert_eq!(leftovers_left(&state), [false, false, false]);
    assert_eq!(
        fs::read_to_string(worktree.join("draft.txt")).unwrap(),
        "unsaved\n"
    );
    assert_eq!(after["regenerable_bytes"], 0, "{after}");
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

const OLDEST_FIRST: [(&str, u64); 6] = [
    ("worktrees/shop/unlanded", 3 * GIGABYTE),
    ("agents/codex/1.0", 2 * GIGABYTE),
    ("speech-tmp/first", GIGABYTE),
    ("agents/codex/0.9", GIGABYTE),
    ("speech-tmp/second", GIGABYTE),
    ("speech-tmp/third", GIGABYTE),
];
const PROTECTED: [&str; 2] = ["worktrees/shop/unlanded", "agents/codex/1.0"];

fn marker_of(unit: &str) -> String {
    format!("{}.bin", unit.rsplit('/').next().unwrap())
}

fn holds(folder: &std::path::Path, name: &str) -> bool {
    fs::read_dir(folder).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry.file_name() == name
                || (entry.file_type().unwrap().is_dir() && holds(&entry.path(), name))
        })
    })
}

fn a_disk_with(
    state: &std::path::Path,
    free_before: u64,
) -> impl Fn(&std::path::Path) -> Option<u64> + Send + Sync + 'static {
    a_disk_reading(state, Arc::new(AtomicU64::new(free_before)))
}

fn a_disk_reading(
    state: &std::path::Path,
    free_before: Arc<AtomicU64>,
) -> impl Fn(&std::path::Path) -> Option<u64> + Send + Sync + 'static {
    let state = state.to_path_buf();
    move |asked: &std::path::Path| {
        let free_before = free_before.load(Ordering::SeqCst);
        assert_eq!(asked, state, "the free space of another folder was asked");
        let freed: u64 = OLDEST_FIRST
            .iter()
            .filter(|(unit, _)| {
                !state.join(unit).exists() && !holds(&state.join(".trash"), &marker_of(unit))
            })
            .map(|(_, bytes)| bytes)
            .sum();
        Some(free_before + freed)
    }
}

fn an_agent_installed(state: &std::path::Path, version: &str, finished_at_ms: i64) {
    let db = rusqlite::Connection::open(state.join("state.sqlite3")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    db.execute(
        "INSERT INTO agent_installs(agent_id,version,record) VALUES('codex',?1,?2)",
        rusqlite::params![
            version,
            json!({"state": "installed", "finished_at_ms": finished_at_ms}).to_string()
        ],
    )
    .unwrap();
}

fn the_agent_runs(state: &std::path::Path, version: &str) {
    let db = rusqlite::Connection::open(state.join("state.sqlite3")).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
    db.execute(
        "INSERT INTO agent_status(agent_id,record) VALUES('codex',?1)",
        [json!({"version": version}).to_string()],
    )
    .unwrap();
}

async fn rebuildable_data_beside_protected_work(fixture: &Fixture) -> std::path::PathBuf {
    let state = fixture.root.path().join("state").canonicalize().unwrap();
    for (unit, _) in OLDEST_FIRST {
        fs::create_dir_all(state.join(unit)).unwrap();
        fs::write(state.join(unit).join(marker_of(unit)), "x").unwrap();
    }
    fs::write(state.join(PROTECTED[0]).join("draft.txt"), "unsaved\n").unwrap();
    an_unlanded_quest_owns(&state, &state.join(PROTECTED[0]));
    let now = now_ms();
    an_agent_installed(&state, "0.9", now - 60_000);
    an_agent_installed(&state, "1.0", now - 30_000);
    the_agent_runs(&state, "1.0");
    fixture.measured().await;
    for (age, (unit, bytes)) in OLDEST_FIRST.iter().enumerate() {
        measured_as(&state, unit, *bytes, now - 10_000 + age as i64 * 1_000);
    }
    state
}

fn housekeeping_state(state: &std::path::Path) -> String {
    rusqlite::Connection::open(state.join("state.sqlite3"))
        .unwrap()
        .query_row(
            "SELECT state FROM housekeeping_v1 WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

fn logged(state: &std::path::Path, outcome: &str) -> Vec<String> {
    let db = rusqlite::Connection::open(state.join("state.sqlite3")).unwrap();
    let mut statement = db
        .prepare("SELECT unit FROM housekeeping_log_v1 WHERE outcome=?1 ORDER BY seq")
        .unwrap();
    statement
        .query_map([outcome], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[tokio::test]
async fn at_the_owners_cap_with_the_disk_low_but_not_full_the_oldest_rebuildable_data_goes_first_until_the_disk_is_comfortable_and_protected_work_stays()
 {
    const FLOOR: u64 = GIGABYTE;
    const COMFORTABLE: u64 = 4 * FLOOR;
    for (case, limit, free_before, expected_removed) in [
        (
            "at the cap with a comfortable disk only the oldest goes",
            4 * GIGABYTE,
            COMFORTABLE,
            vec!["speech-tmp/first"],
        ),
        (
            "at the cap one byte short of a comfortable disk only the oldest goes",
            4 * GIGABYTE,
            COMFORTABLE - 1,
            vec!["speech-tmp/first"],
        ),
        (
            "at the cap with the disk at the floor the oldest go until it is comfortable",
            4 * GIGABYTE,
            FLOOR,
            vec!["speech-tmp/first", "agents/codex/0.9", "speech-tmp/second"],
        ),
        (
            "a byte over the cap the disk keeps the pass going past the cap",
            4 * GIGABYTE - 1,
            COMFORTABLE - FLOOR - FLOOR / 2,
            vec!["speech-tmp/first", "agents/codex/0.9"],
        ),
        (
            "one byte from full every rebuildable unit goes and protected work still stays",
            4 * GIGABYTE,
            1,
            vec![
                "speech-tmp/first",
                "agents/codex/0.9",
                "speech-tmp/second",
                "speech-tmp/third",
            ],
        ),
    ] {
        let fixture = Fixture::new().await;
        let state = rebuildable_data_beside_protected_work(&fixture).await;
        let (set, report) = fixture
            .call(
                "POST",
                "/v2/storage/limit",
                Some(json!({"regenerable_limit_bytes": limit})),
            )
            .await;
        let housekeeping = goblins_core::housekeeping::Housekeeping::new(
            fixture.store.clone(),
            &state,
            fixture.application.projects.clone(),
            fixture.application.tasks.clone(),
            FLOOR,
        )
        .reading_free_space_with(a_disk_with(&state, free_before));

        housekeeping.tick(now_ms()).await.unwrap();
        let mut ticks = 1;
        while housekeeping_state(&state) != "idle" {
            ticks += 1;
            assert!(ticks <= 400, "{case}: the pass never finished");
            housekeeping.tick(now_ms()).await.unwrap();
        }

        assert_eq!(set, StatusCode::OK, "{case}: {report}");
        assert_eq!(
            report["regenerable_bytes"],
            4 * GIGABYTE,
            "{case}: {report}"
        );
        assert_eq!(logged(&state, "removed"), expected_removed, "{case}");
        assert_eq!(logged(&state, "held"), [PROTECTED[0]], "{case}");
        for (unit, _) in OLDEST_FIRST {
            assert_eq!(
                state.join(unit).join(marker_of(unit)).exists(),
                !expected_removed.contains(&unit),
                "{case}: {unit}"
            );
        }
        assert_eq!(
            fs::read_to_string(state.join(PROTECTED[0]).join("draft.txt")).unwrap(),
            "unsaved\n",
            "{case}"
        );
        let trash = state.join(".trash");
        assert!(
            !trash.exists() || fs::read_dir(&trash).unwrap().next().is_none(),
            "{case}"
        );
        let (_, after) = fixture.call("GET", "/v2/storage", None).await;
        let left = 4 * GIGABYTE - expected_removed.len() as u64 * GIGABYTE;
        assert_eq!(after["regenerable_bytes"], left, "{case}: {after}");
        assert!(left < limit, "{case}");
        let comfortable_after = free_before + (4 * GIGABYTE - left) >= COMFORTABLE;
        assert!(comfortable_after, "{case}");
        if let Some(newest_removed) = expected_removed.last() {
            let one_fewer = free_before + (4 * GIGABYTE - left) - GIGABYTE;
            let needed_the_newest = one_fewer < COMFORTABLE || left + GIGABYTE >= limit;
            assert!(
                needed_the_newest,
                "{case}: {newest_removed} went without need"
            );
        }
    }
}

#[tokio::test]
async fn low_disk_breaks_age_ties_by_path_and_stops_when_only_protected_data_remains() {
    let fixture = Fixture::new().await;
    let state = rebuildable_data_beside_protected_work(&fixture).await;
    let installing = state.join("agents/other/1.0");
    fs::create_dir_all(&installing).unwrap();
    fs::write(installing.join("partial"), "installing").unwrap();
    rusqlite::Connection::open(state.join("state.sqlite3"))
        .unwrap()
        .execute(
            "INSERT INTO agent_installs(agent_id,version,record) VALUES('other','1.0',?1)",
            [json!({"state": "installing", "started_at_ms": now_ms()}).to_string()],
        )
        .unwrap();
    fixture.application.storage.measure_soon();
    fixture.measured().await;
    let now = now_ms();
    for (unit, bytes) in OLDEST_FIRST {
        measured_as(&state, unit, bytes, now);
    }
    measured_as(&state, "agents/other/1.0", GIGABYTE, now - 1);
    let housekeeping = goblins_core::housekeeping::Housekeeping::new(
        fixture.store.clone(),
        &state,
        fixture.application.projects.clone(),
        fixture.application.tasks.clone(),
        2 * GIGABYTE,
    )
    .reading_free_space_with(a_disk_with(&state, 1));

    housekeeping.tick(now).await.unwrap();
    for _ in 0..400 {
        if housekeeping_state(&state) == "idle" {
            break;
        }
        housekeeping.tick(now).await.unwrap();
    }

    assert_eq!(housekeeping_state(&state), "idle");
    assert_eq!(
        logged(&state, "removed"),
        [
            "agents/codex/0.9",
            "speech-tmp/first",
            "speech-tmp/second",
            "speech-tmp/third"
        ]
    );
    let (_, after) = fixture.call("GET", "/v2/storage", None).await;
    assert_eq!(after["regenerable_bytes"], 0, "{after}");
    assert_eq!(
        fs::read_to_string(installing.join("partial")).unwrap(),
        "installing"
    );
    assert_eq!(
        fs::read_to_string(state.join(PROTECTED[0]).join("draft.txt")).unwrap(),
        "unsaved\n"
    );
    assert!(state.join(PROTECTED[1]).exists());
    housekeeping.tick(now + 1).await.unwrap();
    assert_eq!(housekeeping_state(&state), "idle");
}

fn next_due_ms(state: &std::path::Path) -> i64 {
    rusqlite::Connection::open(state.join("state.sqlite3"))
        .unwrap()
        .query_row(
            "SELECT next_due_ms FROM housekeeping_v1 WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

#[tokio::test]
async fn when_the_disk_runs_low_between_passes_a_pass_begins_long_before_it_is_due_and_clears_the_oldest_rebuildable_data_only()
 {
    const FLOOR: u64 = GIGABYTE;
    const COMFORTABLE: u64 = 4 * FLOOR;
    const MINUTE_MS: i64 = 60 * 1000;
    let fixture = Fixture::new().await;
    let state = rebuildable_data_beside_protected_work(&fixture).await;
    let (set, report) = fixture
        .call(
            "POST",
            "/v2/storage/limit",
            Some(json!({"regenerable_limit_bytes": 10 * GIGABYTE})),
        )
        .await;
    let free = Arc::new(AtomicU64::new(COMFORTABLE));
    let housekeeping = goblins_core::housekeeping::Housekeeping::new(
        fixture.store.clone(),
        &state,
        fixture.application.projects.clone(),
        fixture.application.tasks.clone(),
        FLOOR,
    )
    .reading_free_space_with(a_disk_reading(&state, free.clone()));
    let ended = now_ms();
    let mut ticks = 0;
    loop {
        housekeeping.tick(ended).await.unwrap();
        ticks += 1;
        assert!(ticks <= 400, "the comfortable pass never finished");
        if housekeeping_state(&state) == "idle" {
            break;
        }
    }
    let due = next_due_ms(&state);

    free.store(COMFORTABLE - 1, Ordering::SeqCst);
    housekeeping.tick(ended + 5 * MINUTE_MS).await.unwrap();
    let within_the_gap = housekeeping_state(&state);
    free.store(COMFORTABLE, Ordering::SeqCst);
    housekeeping.tick(ended + 60 * MINUTE_MS).await.unwrap();
    let comfortable_before_due = housekeeping_state(&state);
    free.store(COMFORTABLE - 1, Ordering::SeqCst);
    let low = ended + 60 * MINUTE_MS;
    housekeeping.tick(low).await.unwrap();
    let low_before_due = housekeeping_state(&state);
    let mut ticks = 1;
    while housekeeping_state(&state) != "idle" {
        ticks += 1;
        assert!(ticks <= 400, "the early pass never finished");
        housekeeping.tick(low).await.unwrap();
    }

    assert_eq!(set, StatusCode::OK, "{report}");
    assert_eq!(due, ended + goblins_core::housekeeping::PASS_EVERY_MS);
    assert_eq!(within_the_gap, "idle");
    assert_eq!(comfortable_before_due, "idle");
    assert_ne!(low_before_due, "idle");
    assert!(low < due - 4 * 60 * MINUTE_MS);
    assert_eq!(logged(&state, "removed"), ["speech-tmp/first"]);
    assert_eq!(logged(&state, "held"), [PROTECTED[0]]);
    for (unit, _) in OLDEST_FIRST {
        assert_eq!(
            state.join(unit).join(marker_of(unit)).exists(),
            unit != "speech-tmp/first",
            "{unit}"
        );
    }
    assert_eq!(
        fs::read_to_string(state.join(PROTECTED[0]).join("draft.txt")).unwrap(),
        "unsaved\n"
    );
    assert_eq!(
        next_due_ms(&state),
        low + goblins_core::housekeeping::PASS_EVERY_MS
    );
}

fn state_of(fixture: &Fixture) -> std::path::PathBuf {
    fixture.root.path().join("state").canonicalize().unwrap()
}

fn holds_question(database: &Path, id: &str) -> bool {
    let db =
        rusqlite::Connection::open_with_flags(database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM owner_questions WHERE id=?1)",
        [id],
        |row| row.get(0),
    )
    .unwrap()
}

async fn ask(fixture: &Fixture, id: &str) {
    fixture
        .application
        .questions
        .ask(goblins_core::questions::Question {
            id: id.into(),
            project_id: "one".into(),
            prompt: "Keep this?".into(),
            choices: vec!["Yes".into()],
            recommended: Some(0),
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_backup_from_settings_is_taken_while_the_engine_runs_and_restores() {
    let fixture = Fixture::new().await;
    ask(&fixture, "asked-before-the-backup").await;
    let target = fixture.root.path().canonicalize().unwrap().join("backups");
    fs::create_dir(&target).unwrap();
    let path = target.join("first");

    let (taken, backup) = fixture
        .call(
            "POST",
            "/v2/storage/backup",
            Some(json!({"operation_id": "backup-one", "path": path})),
        )
        .await;
    ask(&fixture, "asked-after-the-backup").await;

    assert_eq!(taken, StatusCode::OK, "{backup}");
    assert_eq!(backup["operation_id"], "backup-one");
    assert_eq!(backup["backup"], json!(path));
    assert_eq!(backup["state_dir"], json!(state_of(&fixture)));
    let files = backup["files"].as_array().unwrap();
    let listed: u64 = files
        .iter()
        .map(|file| file["bytes"].as_u64().unwrap())
        .sum();
    assert!(listed > 0, "{backup}");
    assert_eq!(backup["bytes"], listed);
    assert!(backup["left_out"].is_array(), "{backup}");
    assert!(backup["keys"].as_str().unwrap().contains("Saved keys"));
    goblins_core::backup::verify(&path).unwrap();

    let restored_state = fixture.root.path().join("restored");
    goblins_core::backup::restore(&path, &restored_state).unwrap();
    let database = restored_state.join(goblins_core::backup::DATABASE);
    assert!(holds_question(&database, "asked-before-the-backup"));
    assert!(!holds_question(&database, "asked-after-the-backup"));
}

#[tokio::test]
async fn a_repeated_backup_press_answers_once_and_a_new_path_under_the_same_operation_is_refused() {
    let fixture = Fixture::new().await;
    let root = fixture.root.path().canonicalize().unwrap();
    let path = root.join("pressed-once");
    let body = json!({"operation_id": "backup-pressed", "path": path});

    let (first, taken) = fixture
        .call("POST", "/v2/storage/backup", Some(body.clone()))
        .await;
    let (again, repeated) = fixture.call("POST", "/v2/storage/backup", Some(body)).await;
    let (moved, refused) = fixture
        .call(
            "POST",
            "/v2/storage/backup",
            Some(json!({"operation_id": "backup-pressed", "path": root.join("elsewhere")})),
        )
        .await;

    assert_eq!(first, StatusCode::OK, "{taken}");
    assert_eq!(again, StatusCode::OK, "{repeated}");
    assert_eq!(repeated, taken);
    assert_eq!(moved, StatusCode::CONFLICT, "{refused}");
    assert!(!root.join("elsewhere").exists());
}

#[tokio::test]
async fn a_backup_path_that_exists_is_relative_or_reaches_into_the_state_is_refused() {
    let fixture = Fixture::new().await;
    let root = fixture.root.path().canonicalize().unwrap();
    let state = state_of(&fixture);
    let taken = root.join("taken");
    fs::create_dir(&taken).unwrap();
    fs::write(taken.join("mine.txt"), "mine\n").unwrap();
    std::os::unix::fs::symlink(&state, root.join("into-state")).unwrap();

    for (index, (path, expected)) in [
        (json!(taken), StatusCode::CONFLICT),
        (json!("relative/backup"), StatusCode::BAD_REQUEST),
        (json!(""), StatusCode::BAD_REQUEST),
        (json!(state.join("backup")), StatusCode::BAD_REQUEST),
        (
            json!(root.join("into-state/backup")),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!(format!("{}/../backup", taken.display())),
            StatusCode::BAD_REQUEST,
        ),
        (json!(root.join("missing/backup")), StatusCode::BAD_REQUEST),
    ]
    .into_iter()
    .enumerate()
    {
        let (status, refused) = fixture
            .call(
                "POST",
                "/v2/storage/backup",
                Some(json!({"operation_id": format!("refused-{index}"), "path": path})),
            )
            .await;

        assert_eq!(status, expected, "{path}: {refused}");
        assert!(
            refused["error"]
                .as_str()
                .is_some_and(|error| !error.is_empty()),
            "{refused}"
        );
    }
    assert_eq!(
        fs::read_to_string(taken.join("mine.txt")).unwrap(),
        "mine\n"
    );
    assert_eq!(fs::read_dir(&taken).unwrap().count(), 1);
    assert!(!state.join("backup").exists());
    assert!(!root.join("backup").exists());
}

#[tokio::test]
async fn backup_and_the_uninstall_plan_refuse_a_caller_without_the_owner_token() {
    let fixture = Fixture::new().await;
    let path = fixture.root.path().join("no-token");

    let (backup, _) = fixture
        .send(
            "POST",
            "/v2/storage/backup",
            Some(json!({"operation_id": "no-token", "path": path})),
            None,
        )
        .await;
    let (plan, _) = fixture
        .send("GET", "/v2/storage/uninstall-plan", None, None)
        .await;

    assert_eq!(backup, StatusCode::FORBIDDEN);
    assert_eq!(plan, StatusCode::FORBIDDEN);
    assert!(!path.exists());
}

async fn a_project_with_worktrees(fixture: &Fixture) -> (std::path::PathBuf, std::path::PathBuf) {
    let project = fixture.root.path().canonicalize().unwrap().join("project");
    fs::create_dir(&project).unwrap();
    shell(
        "cd \"$0\" && git init -q -b main && git -c user.name=t -c user.email=t@example.com commit -q --allow-empty -m first",
        &project,
        "",
    );
    let projects = &fixture.application.projects;
    projects
        .register(goblins_core::projects::RegisterProject {
            id: "one".into(),
            name: "One".into(),
            cwd: project.clone(),
        })
        .await
        .unwrap();
    for id in ["clear", "unlanded"] {
        projects.create_worktree("one", id, "HEAD").await.unwrap();
    }
    let unlanded = state_of(fixture).join("worktrees/one/unlanded");
    shell(
        "cd \"$0\" && echo work > work.txt && git add work.txt && git -c user.name=t -c user.email=t@example.com commit -q -m work",
        &unlanded,
        "",
    );
    (project, unlanded)
}

fn why_kept(plan: &Value, path: &Path) -> String {
    plan["keeps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|keep| keep["path"] == json!(path))
        .unwrap_or_else(|| panic!("{} is not listed as kept: {plan}", path.display()))["why"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn removed_paths(plan: &Value) -> Vec<String> {
    plan["removes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|removal| removal["path"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn the_uninstall_plan_keeps_unlanded_work_and_the_project_and_removes_nothing() {
    let fixture = Fixture::new().await;
    let (project, unlanded) = a_project_with_worktrees(&fixture).await;
    let state = state_of(&fixture);
    let clear = state.join("worktrees/one/clear");

    let (read, plan) = fixture
        .call("GET", "/v2/storage/uninstall-plan?remove_data=true", None)
        .await;
    let (kept_data, plain) = fixture
        .call("GET", "/v2/storage/uninstall-plan", None)
        .await;

    assert_eq!(read, StatusCode::OK, "{plan}");
    assert_eq!(plan["state_dir"], json!(state));
    assert_eq!(plan["remove_data"], true);
    assert!(plan["install_dir"].is_null(), "{plan}");
    assert!(why_kept(&plan, &unlanded).contains("have not landed"));
    assert!(why_kept(&plan, &project).contains("never touched"));
    let removes = removed_paths(&plan);
    assert!(removes.contains(&clear.display().to_string()), "{plan}");
    assert!(
        removes.contains(&state.join("state.sqlite3").display().to_string()),
        "{plan}"
    );
    assert!(!removes.contains(&unlanded.display().to_string()));
    for removal in plan["removes"].as_array().unwrap() {
        assert!(!removal["what"].as_str().unwrap().is_empty(), "{removal}");
    }
    assert!(
        plan["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|note| note.as_str().unwrap().contains("No branch"))
    );
    assert!(clear.is_dir());
    assert_eq!(
        fs::read_to_string(unlanded.join("work.txt")).unwrap(),
        "work\n"
    );
    assert!(state.join("state.sqlite3").is_file());

    assert_eq!(kept_data, StatusCode::OK, "{plain}");
    assert_eq!(plain["remove_data"], false);
    assert!(removed_paths(&plain).is_empty(), "{plain}");
    assert!(why_kept(&plain, &state).contains("engine data stays"));
}

#[tokio::test]
async fn uninstall_requires_the_owner_a_new_external_backup_and_explicit_confirmation() {
    let fixture = Fixture::new().await;
    let path = "/v2/storage/uninstall";
    let target = fixture.root.path().join("safe");
    let (_, plan) = fixture
        .call("GET", "/v2/storage/uninstall-plan?remove_data=true", None)
        .await;
    let request = json!({"path":target,"remove_data":true,"confirmation":plan["confirmation"]});
    let (unauthorized, _) = fixture
        .send("POST", path, Some(request.clone()), None)
        .await;
    assert_eq!(unauthorized, StatusCode::FORBIDDEN);
    for refused in [
        json!({"path":target,"remove_data":true,"confirm":true}),
        json!({"path":target,"remove_data":false,"confirmation":plan["confirmation"]}),
        json!({"path":target,"remove_data":true,"confirmation":plan["confirmation"],"state_dir":target}),
        json!({"path":state_of(&fixture).join("unsafe"),"remove_data":true,"confirmation":plan["confirmation"]}),
        request,
    ] {
        let (status, _) = fixture.call("POST", path, Some(refused)).await;
        assert!(status.is_client_error());
        assert!(!fixture.store.shutdown.is_cancelled());
    }
    let (_, plan) = fixture
        .call("GET", "/v2/storage/uninstall-plan?remove_data=true", None)
        .await;
    let request = json!({"path":target,"remove_data":true,"confirmation":plan["confirmation"]});
    let (accepted, answer) = fixture.call("POST", path, Some(request)).await;
    assert_eq!(accepted, StatusCode::ACCEPTED, "{answer}");
    assert_eq!(answer["backup"], target.to_str().unwrap());
    assert_eq!(answer["remove_data"], true);
    assert!(fixture.store.shutdown.is_cancelled());
    assert!(!target.exists());
    assert!(state_of(&fixture).join("state.sqlite3").exists());
}

#[tokio::test]
async fn uninstall_is_refused_during_landings_installs_and_agent_operations() {
    let fixture = Fixture::new().await;
    let db = rusqlite::Connection::open(state_of(&fixture).join("state.sqlite3")).unwrap();
    for (insert, expected, clear) in [
        (
            "INSERT INTO merge_train_v1(id,project_id,position,task_id,state,data) VALUES('l','p',1,'t','merging','{}')",
            "landing l",
            "DELETE FROM merge_train_v1",
        ),
        (
            r#"INSERT INTO agent_installs(agent_id,version,record) VALUES('pi','1.0.0','{"state":"installing"}')"#,
            "install of 1.0.0",
            "DELETE FROM agent_installs",
        ),
        (
            "INSERT INTO agent_operations(operation_id,agent_id,kind,request,state,outcome,created_at_ms,updated_at_ms) VALUES('o','pi','update','{}','running','null',1,1)",
            "update of agent pi",
            "DELETE FROM agent_operations",
        ),
    ] {
        let (_, plan) = fixture
            .call("GET", "/v2/storage/uninstall-plan?remove_data=true", None)
            .await;
        db.execute_batch(insert).unwrap();
        let request = json!({"path":fixture.root.path().join("safe"), "remove_data":true,"confirmation":plan["confirmation"]});
        let (status, reply) = fixture
            .call("POST", "/v2/storage/uninstall", Some(request))
            .await;
        assert_eq!(status, StatusCode::CONFLICT, "{reply}");
        assert!(
            reply["waiting_for"].to_string().contains(expected),
            "{reply}"
        );
        assert!(!fixture.store.shutdown.is_cancelled());
        assert!(!fixture.root.path().join("safe.uninstall.txt").exists());
        db.execute_batch(clear).unwrap();
    }
}

#[tokio::test]
async fn uninstall_rechecks_away_state_files_and_receipt_before_stopping() {
    let fixture = Fixture::new().await;
    let target = fixture.root.path().join("safe");
    let receipt = target.with_added_extension("uninstall.txt");
    let policy = state_of(&fixture).join("dispatch-policy.json");
    for failure in ["linked", "receipt", "away"] {
        let (_, plan) = fixture
            .call("GET", "/v2/storage/uninstall-plan?remove_data=true", None)
            .await;
        match failure {
            "linked" => {
                std::os::unix::fs::symlink(state_of(&fixture).join("state.sqlite3"), &policy)
                    .unwrap()
            }
            "receipt" => fs::write(&receipt, b"keep").unwrap(),
            _ => {
                let (status, _) = fixture
                    .call("POST", "/v2/away/on", Some(json!({"from":"terminal"})))
                    .await;
                assert!(status.is_success());
            }
        }
        let request = json!({"path":target,"remove_data":true,"confirmation":plan["confirmation"]});
        let (status, reply) = fixture
            .call("POST", "/v2/storage/uninstall", Some(request))
            .await;
        assert!(!status.is_success(), "{failure} {reply}");
        assert!(!fixture.store.shutdown.is_cancelled());
        assert!(!target.exists());
        match failure {
            "linked" => fs::remove_file(&policy).unwrap(),
            "receipt" => {
                assert_eq!(fs::read(&receipt).unwrap(), b"keep");
                fs::remove_file(&receipt).unwrap();
            }
            _ => assert_eq!(status, StatusCode::CONFLICT),
        }
    }
}
