#![cfg(unix)]

use goblinsd::control::ConnectionInfo;
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const POLICY: &str = r#"{"host_memory_reserve_bytes":0,"host_memory_reserve_percent":0,"memory_budget_bytes":67108864,"cpu_slot_budget":1,"max_concurrent_jobs":1,"disk_floor_bytes":0,"max_snapshot_age_ms":60000}"#;
const STARTING: Duration = Duration::from_secs(20);
const STOPPING: Duration = Duration::from_secs(20);
const BUSY_WINDOW: Duration = Duration::from_secs(3);

struct Engine {
    child: Child,
    root: TempDir,
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Engine {
    fn start() -> Self {
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        fs::create_dir_all(&tools).unwrap();
        let hc = tools.join("hc");
        fs::write(&hc, PEER.replace("\r\n", "\n")).unwrap();
        fs::set_permissions(&hc, fs::Permissions::from_mode(0o700)).unwrap();
        let policy = root.path().join("policy.json");
        fs::write(&policy, POLICY).unwrap();
        let log = fs::File::create(root.path().join("engine.log")).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
            .arg("--state-dir")
            .arg(root.path().join("state"))
            .args(["serve", "--listen", "127.0.0.1:0", "--hc"])
            .arg(&hc)
            .arg("--policy")
            .arg(&policy)
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let mut engine = Self { child, root };
        let deadline = Instant::now() + STARTING;
        while Instant::now() < deadline {
            if engine.connection().is_some_and(|connection| {
                connection.pid == engine.child.id() && engine.cli(&["resources"]).status.success()
            }) {
                return engine;
            }
            assert!(engine.exit().is_none(), "{}", engine.log());
            thread::sleep(Duration::from_millis(50));
        }
        panic!("the engine did not start: {}", engine.log());
    }

    fn state(&self) -> PathBuf {
        self.root.path().join("state")
    }

    fn log(&self) -> String {
        fs::read_to_string(self.root.path().join("engine.log")).unwrap_or_default()
    }

    fn connection(&self) -> Option<ConnectionInfo> {
        fs::read(self.state().join("connection.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    }

    fn cli(&self, words: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_goblinsd"))
            .arg("--state-dir")
            .arg(self.state())
            .args(words)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    fn stop_when_quiet(&self) -> Value {
        let output = self.cli(&["stop", "--when-quiet"]);
        assert!(output.status.success(), "{output:?}\n{}", self.log());
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn exit(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().unwrap()
    }

    fn exit_within(&mut self, limit: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if let Some(status) = self.exit() {
                return Some(status);
            }
            thread::sleep(Duration::from_millis(50));
        }
        None
    }

    fn database(&self) -> rusqlite::Connection {
        let database = rusqlite::Connection::open(self.state().join("state.sqlite3")).unwrap();
        database.busy_timeout(Duration::from_secs(5)).unwrap();
        database
    }
}

fn is_gone(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err()
}

#[test]
fn a_quiet_engine_stops_when_asked_and_leaves_no_connection_record() {
    let mut engine = Engine::start();

    let answer = engine.stop_when_quiet();
    let exited = engine.exit_within(STOPPING);

    assert_eq!(answer["state"], "stopping", "{answer}");
    assert!(
        exited.is_some_and(|status| status.success()),
        "{exited:?}\n{}",
        engine.log()
    );
    assert!(is_gone(&engine.state().join("connection.json")));
}

#[test]
fn a_busy_engine_keeps_serving_until_its_work_ends_and_a_second_ask_changes_nothing() {
    let mut engine = Engine::start();
    engine
        .database()
        .execute(
            "INSERT INTO agent_operations(operation_id,agent_id,kind,request,state,outcome,created_at_ms,updated_at_ms)
             VALUES('busy-1','fixture-agent','install','{}','running','null',1,1)",
            [],
        )
        .unwrap();

    let first = engine.stop_when_quiet();
    let second = engine.stop_when_quiet();
    let early = engine.exit_within(BUSY_WINDOW);
    let still_serving = engine.cli(&["resources"]).status.success();
    engine
        .database()
        .execute(
            "UPDATE agent_operations SET state='succeeded' WHERE operation_id='busy-1'",
            [],
        )
        .unwrap();
    let exited = engine.exit_within(STOPPING);
    let after = engine.cli(&["stop", "--when-quiet"]);

    assert_eq!(first["state"], "waiting", "{first}");
    assert_eq!(
        first["waiting_for"][0],
        "the install of agent fixture-agent is under way"
    );
    assert_eq!(second, first);
    assert_eq!(early, None, "{}", engine.log());
    assert!(still_serving);
    assert!(
        exited.is_some_and(|status| status.success()),
        "{exited:?}\n{}",
        engine.log()
    );
    assert!(is_gone(&engine.state().join("connection.json")));
    assert!(!after.status.success(), "{after:?}");
}

#[test]
fn stop_without_when_quiet_is_refused_and_leaves_the_engine_running() {
    let mut engine = Engine::start();

    let refused = engine.cli(&["stop"]);
    let early = engine.exit_within(Duration::from_secs(1));

    assert!(!refused.status.success());
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("--when-quiet"),
        "{refused:?}"
    );
    assert_eq!(early, None);
}
