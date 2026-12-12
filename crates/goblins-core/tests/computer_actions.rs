#![cfg(target_os = "linux")]

use goblins_core::{
    computer::{ComputerService, MouseButton, ScreenAction},
    harness::{Sandbox, SandboxStatus},
    projects::{ProjectService, RegisterProject},
    screens::{DisplayName, ScreenService},
    state::{Clock, StateStore},
};
use serde_json::{Map, Value, json};
use std::{
    fs,
    os::{
        fd::{FromRawFd, OwnedFd},
        unix::{
            ffi::OsStrExt,
            fs::{DirBuilderExt, PermissionsExt},
        },
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
    task::{Context, Poll, Waker},
};
use tempfile::TempDir;

const STAND_IN_SCREEN: &str = r#"#!/usr/bin/python3
import base64,json,os,struct,sys,zlib
from pathlib import Path
folder=Path('/tmp/.X11-unix')
if '/quest-held/x11 ' in open('/proc/self/mountinfo').read():
    os.mkfifo(folder/'hold'); open(folder/'hold').read()
def chunk(kind,data): return struct.pack('>I',len(data))+kind+data+struct.pack('>I',zlib.crc32(kind+data)&0xffffffff)
def picture(seen):
    rows=b''.join(b'\x00'+bytes([seen%256,40,40])*8 for _ in range(5))
    return b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',8,5,8,2,0,0,0))+chunk(b'IDAT',zlib.compress(rows))+chunk(b'IEND',b'')
seen=0
for line in sys.stdin:
    request=json.loads(line)
    if 'id' not in request: continue
    method=request['method']; p=request.get('params',{})
    if method=='initialize': result={'protocolVersion':p['protocolVersion'],'capabilities':{'tools':{}},'serverInfo':{'name':'stand-in screen','version':'1'}}
    elif method=='tools/call':
        arguments=p.get('arguments',{})
        with (folder/'acts.jsonl').open('a') as log: log.write(json.dumps(arguments)+'\n')
        if arguments.get('text')=='lose the answer': sys.exit(3)
        if arguments.get('text')=='wait at the gate':
            open(folder/'arrived','w').close(); open(folder/'gate').read()
        seen+=1
        result={'content':[{'type':'image','data':base64.b64encode(picture(seen)).decode(),'mimeType':'image/png'}],'isError':False}
    else: result={}
    print(json.dumps({'jsonrpc':'2.0','id':request['id'],'result':result}),flush=True)
"#;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const STAND_IN_DISPLAY: u16 = 4501;

struct SetClock(AtomicI64);

impl Clock for SetClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct Fixture {
    root: TempDir,
    clock: Arc<SetClock>,
    store: StateStore,
    projects: Arc<ProjectService>,
    screens: Arc<ScreenService>,
    computer: Arc<ComputerService>,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        let clock = Arc::new(SetClock(AtomicI64::new(1_800_000_000_000)));
        let store =
            StateStore::open_with_clock(root.path().join("state.sqlite3"), clock.clone()).unwrap();
        let projects = ProjectService::open(store.clone(), state.clone())
            .await
            .unwrap();
        let quest = state.join("worktrees/main/quest-1");
        fs::create_dir_all(&quest).unwrap();
        projects
            .register(RegisterProject {
                id: "quest-1".into(),
                name: "Quest".into(),
                cwd: quest,
            })
            .await
            .unwrap();
        let script = root.path().join("stand-in-screen");
        fs::write(&script, STAND_IN_SCREEN).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        let sandbox = Sandbox::start(Path::new("bwrap"), root.path().join("home")).await;
        assert_eq!(sandbox.status(), &SandboxStatus::Ready);
        let screens = ScreenService::new(
            store.clone(),
            &state,
            sandbox,
            vec![script.to_string_lossy().into()],
            DisplayName::hold(STAND_IN_DISPLAY),
        )
        .unwrap();
        let computer = ComputerService::open(store.clone(), projects.clone(), screens.clone())
            .await
            .unwrap();
        Self {
            root,
            clock,
            store,
            projects,
            screens,
            computer,
        }
    }

    fn pass(&self, milliseconds: i64) {
        self.clock.0.fetch_add(milliseconds, Ordering::SeqCst);
    }

    async fn act(&self, operation_id: &str, action: Value) -> Value {
        let mut arguments = action.as_object().unwrap().clone();
        arguments.insert("operation_id".into(), operation_id.into());
        arguments.insert("target".into(), json!({"screen": true}));
        self.computer
            .act("quest-1", "chat-1", arguments)
            .await
            .unwrap()
    }

    fn acts_seen(&self) -> usize {
        fs::read_to_string(self.state().join("screens/main/quest-1/x11/acts.jsonl"))
            .unwrap_or_default()
            .lines()
            .count()
    }

    fn state(&self) -> PathBuf {
        self.root.path().join("state").canonicalize().unwrap()
    }

    fn leave_pending(&self, operation_id: &str, action: ScreenAction) {
        use sha2::Digest;
        let encoded = serde_json::to_vec(&action).unwrap();
        let digest = hex::encode(sha2::Sha256::digest(&encoded));
        let database = rusqlite::Connection::open(self.root.path().join("state.sqlite3")).unwrap();
        database
            .execute(
                "INSERT INTO computer_actions_v1(project_id,operation_id,chat_id,digest,action,state,created_at_ms,updated_at_ms) VALUES('quest-1',?1,'chat-1',?2,?3,'pending',1,1)",
                rusqlite::params![operation_id, digest, String::from_utf8(encoded).unwrap()],
            )
            .unwrap();
    }

    fn picture_file(&self, reply: &Value) -> PathBuf {
        self.state()
            .join("computer/quest-1")
            .join(reply["picture"]["sha256"].as_str().unwrap())
    }
}

#[tokio::test]
async fn test_every_action_has_a_record_and_picture() {
    let f = Fixture::new().await;
    let actions = [
        json!({"action": "screenshot"}),
        json!({"action": "click", "x": 40, "y": 30}),
        json!({"action": "type", "text": "hello"}),
        json!({"action": "key", "keys": "ctrl+a"}),
        json!({"action": "scroll", "x": 10, "y": 10, "delta_y": 3}),
        json!({"action": "zoom", "x": 0, "y": 0, "width": 200, "height": 100}),
    ];
    let mut replies = Vec::new();

    for (index, action) in actions.iter().enumerate() {
        replies.push(f.act(&format!("act-{index}"), action.clone()).await);
        f.pass(1000);
    }

    let records = f.computer.actions("quest-1", 100).await.unwrap();
    assert_eq!(records.len(), actions.len());
    assert_eq!(f.acts_seen(), actions.len());
    for reply in &replies {
        assert_eq!(reply["state"], "complete", "{reply}");
        assert_eq!(reply["goblins_pictures"][0]["media_type"], "image/png");
        let kept = f.picture_file(reply);
        assert!(kept.is_file(), "{kept:?}");
        assert_eq!(fs::metadata(&kept).unwrap().permissions().mode() & 0o077, 0);
    }
    for record in &records {
        assert!(record.picture.is_some(), "{record:?}");
        assert_eq!(record.chat_id, "chat-1");
    }

    f.pass(13 * DAY_MS);
    f.computer.sweep().await.unwrap();
    assert_eq!(
        f.computer.actions("quest-1", 100).await.unwrap().len(),
        actions.len()
    );
    f.pass(2 * DAY_MS);
    f.computer.sweep().await.unwrap();

    assert!(f.computer.actions("quest-1", 100).await.unwrap().is_empty());
    for reply in &replies {
        assert!(!f.picture_file(reply).exists(), "{reply}");
    }
}

#[tokio::test]
async fn test_sixth_action_in_a_second_is_refused() {
    let f = Fixture::new().await;
    for index in 0..5 {
        let reply = f
            .act(&format!("look-{index}"), json!({"action": "screenshot"}))
            .await;
        assert_eq!(reply["state"], "complete", "{reply}");
    }

    let sixth = f.act("look-5", json!({"action": "screenshot"})).await;

    assert_eq!(sixth["state"], "refused", "{sixth}");
    assert_eq!(sixth["refusal"], "rate");
    assert_eq!(f.acts_seen(), 5);
    assert!(
        f.computer
            .record("quest-1", "look-5")
            .await
            .unwrap()
            .is_none()
    );
    f.pass(1001);
    let later = f.act("look-5", json!({"action": "screenshot"})).await;
    assert_eq!(later["state"], "complete", "{later}");
    assert_eq!(f.acts_seen(), 6);
}

#[tokio::test]
async fn test_uncertain_action_is_never_resent() {
    let f = Fixture::new().await;
    let lost = json!({"action": "type", "text": "lose the answer"});

    let first = f.act("type-1", lost.clone()).await;
    f.pass(2000);
    let again = f.act("type-1", lost.clone()).await;

    assert_eq!(first["state"], "uncertain", "{first}");
    assert_eq!(again["state"], "uncertain", "{again}");
    assert_eq!(f.acts_seen(), 1);
    let mut other = Map::new();
    other.insert("operation_id".into(), "type-1".into());
    other.insert("target".into(), json!({"screen": true}));
    other.insert("action".into(), "screenshot".into());
    let rebound = f.computer.act("quest-1", "chat-1", other).await;
    assert!(rebound.is_err(), "{rebound:?}");

    f.leave_pending(
        "click-pending",
        ScreenAction::Click {
            x: 5,
            y: 5,
            button: MouseButton::Left,
            clicks: 1,
        },
    );
    let reopened = ComputerService::open(f.store.clone(), f.projects.clone(), f.screens.clone())
        .await
        .unwrap();
    let pending = reopened
        .record("quest-1", "click-pending")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(serde_json::to_value(pending.state).unwrap(), "uncertain");
    let mut replayed = Map::new();
    replayed.insert("operation_id".into(), "click-pending".into());
    replayed.insert("target".into(), json!({"screen": true}));
    replayed.insert("action".into(), "click".into());
    replayed.insert("x".into(), 5.into());
    replayed.insert("y".into(), 5.into());
    let reply = reopened.act("quest-1", "chat-1", replayed).await.unwrap();
    assert_eq!(reply["state"], "uncertain", "{reply}");
    assert_eq!(f.acts_seen(), 1);
}

#[tokio::test]
async fn a_project_keeps_its_newest_action_records_and_every_uncertain_one() {
    let f = Fixture::new().await;
    let kept = goblins_core::computer::ACTIONS_KEPT_PER_PROJECT;
    let mut database = rusqlite::Connection::open(f.root.path().join("state.sqlite3")).unwrap();
    let rows = database.transaction().unwrap();
    rows.execute(
        "INSERT INTO computer_actions_v1(project_id,operation_id,chat_id,digest,action,state,created_at_ms,updated_at_ms) VALUES('quest-1','lost-0','chat-1','-','{}','uncertain',1,1)",
        [],
    )
    .unwrap();
    for index in 0..kept - 2 {
        rows.execute(
            "INSERT INTO computer_actions_v1(project_id,operation_id,chat_id,digest,action,state,created_at_ms,updated_at_ms) VALUES('quest-1',?1,'chat-1','-','{}','complete',?2,?2)",
            rusqlite::params![format!("old-{index}"), 2 + index],
        )
        .unwrap();
    }
    for index in 0..10 {
        rows.execute(
            "INSERT INTO computer_actions_v1(project_id,operation_id,chat_id,digest,action,state,created_at_ms,updated_at_ms) VALUES('quest-2',?1,'chat-2','-','{}','complete',1,1)",
            rusqlite::params![format!("other-{index}")],
        )
        .unwrap();
    }
    rows.commit().unwrap();
    let count = |project: &str| -> i64 {
        database
            .query_row(
                "SELECT COUNT(*) FROM computer_actions_v1 WHERE project_id=?1",
                [project],
                |row| row.get(0),
            )
            .unwrap()
    };
    let exists = |operation: &str| -> bool {
        database
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM computer_actions_v1 WHERE operation_id=?1)",
                [operation],
                |row| row.get(0),
            )
            .unwrap()
    };

    f.act("at-the-limit", json!({"action": "screenshot"})).await;
    let at_the_limit = count("quest-1");
    f.pass(1000);
    f.act("over-the-limit", json!({"action": "screenshot"}))
        .await;

    assert_eq!(at_the_limit, kept);
    assert_eq!(count("quest-1"), kept);
    assert!(!exists("old-0"), "the oldest complete record stayed");
    assert!(exists("old-1"));
    assert!(exists("lost-0"), "an uncertain record made room");
    assert!(exists("over-the-limit"));
    assert_eq!(count("quest-2"), 10);
}

#[tokio::test]
async fn an_action_whose_picture_made_room_answers_that_it_is_no_longer_kept() {
    let f = Fixture::new().await;
    let first = f.act("first", json!({"action": "screenshot"})).await;
    let database = rusqlite::Connection::open(f.root.path().join("state.sqlite3")).unwrap();
    for index in 0..goblins_core::pictures::PICTURE_LIMITS.files {
        database
            .execute(
                "INSERT INTO tool_pictures_v1 VALUES('quest-1',?1,'image/png',1,1,10,?2)",
                rusqlite::params![format!("{index:064x}"), 1_800_000_000_001_i64 + index],
            )
            .unwrap();
    }
    f.pass(1000);

    f.act("second", json!({"action": "screenshot"})).await;
    let replayed = f.act("first", json!({"action": "screenshot"})).await;

    assert!(!f.picture_file(&first).exists());
    assert_eq!(
        replayed["pictures_not_kept"][0]["note"],
        goblins_core::shows::MADE_ROOM
    );
    assert!(replayed.get("goblins_pictures").is_none(), "{replayed}");
}

fn fifo(path: &Path) {
    let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_request_still_resolves_its_record_and_take_waits_for_the_answer() {
    let f = Fixture::new().await;
    f.act("open", json!({"action": "screenshot"})).await;
    let x11 = f.state().join("screens/main/quest-1/x11");
    for name in ["arrived", "gate"] {
        fifo(&x11.join(name));
    }
    let computer = f.computer.clone();
    let acting = tokio::spawn(async move {
        let mut arguments = Map::new();
        arguments.insert("operation_id".into(), "gated".into());
        arguments.insert("target".into(), json!({"screen": true}));
        arguments.insert("action".into(), "type".into());
        arguments.insert("text".into(), "wait at the gate".into());
        computer.act("quest-1", "chat-1", arguments).await
    });
    let arrived = x11.join("arrived");
    tokio::task::spawn_blocking(move || fs::read(arrived).unwrap())
        .await
        .unwrap();

    acting.abort();
    let dropped = acting.await;
    let is_tracked = !f.store.tasks.is_empty();
    let screen = f.screens.running("quest-1").await.unwrap();
    let mut take = std::pin::pin!(screen.driving.take());
    let is_taken_early = take
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
        .is_ready();
    let while_acting = f
        .computer
        .record("quest-1", "gated")
        .await
        .unwrap()
        .unwrap();
    let gate = x11.join("gate");
    tokio::task::spawn_blocking(move || fs::write(gate, b"open").unwrap())
        .await
        .unwrap();
    take.await.unwrap();
    assert!(is_tracked);
    f.store.tasks.close();
    tokio::time::timeout(std::time::Duration::from_secs(5), f.store.tasks.wait())
        .await
        .unwrap();
    let resolved = f
        .computer
        .record("quest-1", "gated")
        .await
        .unwrap()
        .unwrap();

    assert!(dropped.unwrap_err().is_cancelled());
    assert!(
        !is_taken_early,
        "the owner took control while the connector was still typing"
    );
    assert_eq!(serde_json::to_value(while_acting.state).unwrap(), "pending");
    assert_eq!(serde_json::to_value(resolved.state).unwrap(), "complete");
    assert!(resolved.picture.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_quests_screen_is_reachable_while_the_first_is_starting() {
    let f = Fixture::new().await;
    f.act("open", json!({"action": "screenshot"})).await;
    let held_quest = f.state().join("worktrees/main/quest-held");
    let held_sockets = f.state().join("screens/main/quest-held/x11");
    fs::create_dir_all(&held_quest).unwrap();
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&held_sockets)
        .unwrap();
    let watcher = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    assert!(watcher >= 0);
    let created =
        unsafe { tokio::io::unix::AsyncFd::register(OwnedFd::from_raw_fd(watcher)) }.unwrap();
    let folder = std::ffi::CString::new(held_sockets.as_os_str().as_bytes()).unwrap();
    assert!(unsafe { libc::inotify_add_watch(watcher, folder.as_ptr(), libc::IN_CREATE) } >= 0);
    let screens = f.screens.clone();
    let mut starting =
        tokio::spawn(async move { screens.open("quest-held", &held_quest).await.map(|_| ()) });
    tokio::select! {
        readable = created.readable() => drop(readable.unwrap()),
        started = &mut starting => panic!("the held screen was not held: {started:?}"),
    }

    let mut reaching = std::pin::pin!(f.screens.running("quest-1"));
    let reached = reaching
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()));
    let hold = held_sockets.join("hold");
    tokio::task::spawn_blocking(move || fs::write(hold, b"go").unwrap())
        .await
        .unwrap();
    let started = starting.await.unwrap();

    assert!(
        matches!(reached, Poll::Ready(Some(_))),
        "the running screen waited for another quest's screen to start"
    );
    started.unwrap();
    assert!(f.screens.running("quest-held").await.is_some());
}

fn screen_action(operation_id: &str, action: Value) -> Map<String, Value> {
    let mut arguments = action.as_object().unwrap().clone();
    arguments.insert("operation_id".into(), operation_id.into());
    arguments.insert("target".into(), json!({"screen": true}));
    arguments
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_dropped_once_its_turn_is_granted_still_finishes_its_action() {
    let f = Fixture::new().await;
    f.act("open", json!({"action": "screenshot"})).await;
    let screen = f.screens.running("quest-1").await.unwrap();
    let mut driver = screen.driving.watch();
    driver.borrow_and_update();
    let mut writer = rusqlite::Connection::open(f.root.path().join("state.sqlite3")).unwrap();
    let held = writer
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .unwrap();
    f.pass(1000);
    let computer = f.computer.clone();
    let acting = tokio::spawn(async move {
        computer
            .act(
                "quest-1",
                "chat-1",
                screen_action("dropped", json!({"action": "screenshot"})),
            )
            .await
    });
    driver.changed().await.unwrap();

    acting.abort();
    let dropped = acting.await;
    held.rollback().unwrap();
    screen.driving.take().await.unwrap();
    let record = f.computer.record("quest-1", "dropped").await.unwrap();

    assert!(dropped.unwrap_err().is_cancelled());
    let record = record.expect("the dropped request left no record of its action");
    assert_eq!(serde_json::to_value(record.state).unwrap(), "complete");
}

fn fill_records(f: &Fixture, project_id: &str, count: i64, from_ms: i64) {
    let mut database = rusqlite::Connection::open(f.root.path().join("state.sqlite3")).unwrap();
    let rows = database.transaction().unwrap();
    for index in 0..count {
        rows.execute(
            "INSERT INTO computer_actions_v1(project_id,operation_id,chat_id,digest,action,state,created_at_ms,updated_at_ms) VALUES(?1,?2,'chat-1','-','{\"action\":\"screenshot\"}','complete',?3,?3)",
            rusqlite::params![project_id, format!("filler-{index}"), from_ms + index],
        )
        .unwrap();
    }
    rows.commit().unwrap();
}

#[tokio::test]
async fn a_resent_operation_whose_record_made_room_is_answered_as_done_and_never_runs() {
    let f = Fixture::new().await;
    let typed = json!({"action": "type", "text": "only once"});
    let first = f.act("first", typed.clone()).await;
    fill_records(
        &f,
        "quest-1",
        goblins_core::computer::ACTIONS_KEPT_PER_PROJECT - 1,
        1_800_000_000_001,
    );
    f.pass(10_000);
    f.act("trigger", json!({"action": "screenshot"})).await;
    let seen = f.acts_seen();

    let again = f.act("first", typed).await;
    let other = f
        .computer
        .act(
            "quest-1",
            "chat-1",
            screen_action("first", json!({"action": "type", "text": "twice"})),
        )
        .await;

    assert!(
        f.computer
            .record("quest-1", "first")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(f.acts_seen(), seen, "an evicted action ran again");
    assert_eq!(again["state"], "complete", "{again}");
    assert_eq!(again["detail"], "detail no longer kept", "{again}");
    assert_eq!(again["picture"]["sha256"], first["picture"]["sha256"]);
    let other = other.unwrap_err().to_string();
    assert!(other.contains("already bound"), "{other}");
}

#[tokio::test]
async fn compact_lines_are_capped_per_project_and_count_what_they_drop() {
    let f = Fixture::new().await;
    let compact_kept = goblins_core::computer::EVICTED_KEPT_PER_PROJECT;
    let mut database = rusqlite::Connection::open(f.root.path().join("state.sqlite3")).unwrap();
    let rows = database.transaction().unwrap();
    for (project, count) in [("quest-1", compact_kept), ("quest-2", 3)] {
        for index in 0..count {
            rows.execute(
                "INSERT INTO computer_actions_evicted_v1(project_id,operation_id,kind,digest,picture_sha256,created_at_ms) VALUES(?1,?2,'screenshot','-',NULL,?3)",
                rusqlite::params![project, format!("compact-{index}"), 1_000 + index],
            )
            .unwrap();
        }
    }
    rows.commit().unwrap();
    f.act("first", json!({"action": "screenshot"})).await;
    fill_records(
        &f,
        "quest-1",
        goblins_core::computer::ACTIONS_KEPT_PER_PROJECT - 1,
        1_800_000_000_001,
    );
    f.pass(10_000);

    f.act("trigger", json!({"action": "screenshot"})).await;

    let count = |project: &str| -> i64 {
        database
            .query_row(
                "SELECT COUNT(*) FROM computer_actions_evicted_v1 WHERE project_id=?1",
                [project],
                |row| row.get(0),
            )
            .unwrap()
    };
    let dropped: i64 = database
        .query_row(
            "SELECT dropped FROM computer_actions_dropped_v1 WHERE project_id='quest-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let oldest_is_kept: bool = database
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM computer_actions_evicted_v1 WHERE project_id='quest-1' AND operation_id='compact-0')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let first_is_kept: bool = database
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM computer_actions_evicted_v1 WHERE project_id='quest-1' AND operation_id='first')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count("quest-1"), compact_kept);
    assert_eq!(count("quest-2"), 3);
    assert_eq!(dropped, 1);
    assert!(!oldest_is_kept);
    assert!(first_is_kept);
}

#[tokio::test]
async fn typed_text_in_the_actions_list_shows_its_hidden_characters_escaped() {
    let f = Fixture::new().await;
    f.act(
        "typed",
        json!({"action": "type", "text": "ok\u{202e}live\u{200b}"}),
    )
    .await;

    let listed = f.computer.actions("quest-1", 10).await.unwrap();

    let ScreenAction::Type { text } = &listed[0].action else {
        panic!("the listed action is not the typed text");
    };
    assert_eq!(text, &["\"ok", "u202elive", "u200b\""].join("\\"));
}
