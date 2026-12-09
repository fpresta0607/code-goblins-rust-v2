#![cfg(target_os = "linux")]

use goblins_core::{
    bridge::{AgentToolCall, BridgeScope},
    projects::RegisterProject,
    resources::ResourcePolicy,
    session::SessionService,
    workflow::WorkflowService,
};
use goblinsd::{
    application::Application,
    control::{ConnectionInfo, Control, router},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, atomic::AtomicBool},
};
use tempfile::TempDir;

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");

fn policy() -> ResourcePolicy {
    ResourcePolicy {
        host_memory_reserve_bytes: 0,
        host_memory_reserve_percent: 0,
        memory_budget_bytes: Some(64 * 1024 * 1024),
        cpu_slot_budget: Some(1),
        max_concurrent_jobs: 1,
        disk_floor_bytes: 0,
        max_snapshot_age_ms: 60_000,
    }
}

struct Fixture {
    root: TempDir,
    application: Arc<Application>,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        fs::create_dir_all(&tools).unwrap();
        fs::write(tools.join("hc"), PEER.replace("\r\n", "\n")).unwrap();
        fs::set_permissions(tools.join("hc"), fs::Permissions::from_mode(0o700)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let state = root.path().join("state");
        let service =
            SessionService::open(&state, &tools.join("hc"), "goblins-gate-test", policy())
                .await
                .unwrap();
        let application = Application::open(
            service.clone(),
            PathBuf::from(env!("CARGO_BIN_EXE_goblinsd")),
            format!("http://{address}"),
        )
        .await
        .unwrap();
        let app = router(Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows: WorkflowService::open(service).await.unwrap(),
            connection: ConnectionInfo {
                protocol_version: 1,
                address,
                instance: "gate-owner-token".into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let quest = state.join("worktrees/main/quest-1");
        fs::create_dir_all(&quest).unwrap();
        application
            .projects
            .register(RegisterProject {
                id: "quest-1".into(),
                name: "Quest".into(),
                cwd: quest,
            })
            .await
            .unwrap();
        let program = state.join("agents/fixture-agent/1.0.0/bin/agent");
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, "").unwrap();
        let database = rusqlite::Connection::open(state.join("state.sqlite3")).unwrap();
        database
            .execute(
                "INSERT INTO harness_chats(id,stored) VALUES('chat-1',?1)",
                [json!({"spec": {"executable": program.canonicalize().unwrap()}}).to_string()],
            )
            .unwrap();
        database
            .execute(
                "INSERT INTO autonomous_tasks_v1(id,stored) VALUES('task-1',?1)",
                [json!({"record": {"worktree_project_id": "quest-1", "project_id": "main", "state": "implementing", "updated_at_ms": 1}}).to_string()],
            )
            .unwrap();
        Self { root, application }
    }

    fn scope() -> BridgeScope {
        BridgeScope {
            chat_id: "chat-1".into(),
            project_id: "quest-1".into(),
            server_ids: BTreeSet::new(),
            browser_ids: BTreeSet::new(),
            read_only: false,
        }
    }

    async fn listed(&self) -> Vec<String> {
        let descriptor = self
            .application
            .bridge
            .prepare(Self::scope())
            .await
            .unwrap();
        tokio::task::spawn_blocking(move || listed_through_the_bridge(&descriptor))
            .await
            .unwrap()
    }

    async fn look(&self) -> anyhow::Result<Value> {
        self.computer(
            &Self::scope(),
            json!({"operation_id": "look-1", "target": {"screen": true}, "action": "screenshot"}),
        )
        .await
    }

    async fn computer(&self, scope: &BridgeScope, arguments: Value) -> anyhow::Result<Value> {
        self.application
            .bridge
            .call(
                scope,
                AgentToolCall {
                    name: "goblins_computer".into(),
                    arguments: arguments.as_object().unwrap().clone(),
                },
            )
            .await
    }
}

fn listed_through_the_bridge(descriptor: &Path) -> Vec<String> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
        .args(["mcp", "--bridge"])
        .arg(descriptor)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let input = child.stdin.as_mut().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut reply = |message: Value, id: u64| {
        writeln!(input, "{message}").unwrap();
        input.flush().unwrap();
        (&mut lines)
            .map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap())
            .find(|answer| answer["id"] == id)
            .unwrap()
    };
    reply(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-03-26", "capabilities": {},
            "clientInfo": {"name": "gate-test", "version": "1"}}}),
        1,
    );
    let listed = reply(
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
        2,
    );
    child.stdin.take();
    child.wait().unwrap();
    listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn test_agent_without_tool_images_gets_no_computer_tools() {
    let f = Fixture::new().await;
    let computer = &f.application.computer;

    let never_qualified = f.listed().await;
    let refused = f.look().await;
    computer
        .record_tool_pictures("fixture-agent", "1.0.0", false)
        .await
        .unwrap();
    let failed = f.listed().await;
    computer
        .record_tool_pictures("fixture-agent", "0.9.0", true)
        .await
        .unwrap();
    let other_version = f.listed().await;
    computer
        .record_tool_pictures("fixture-agent", "1.0.0", true)
        .await
        .unwrap();
    let passed = f.listed().await;

    for listed in [&never_qualified, &failed, &other_version] {
        assert!(
            listed.iter().any(|name| name == "goblins_context_list"),
            "{listed:?}"
        );
        assert!(
            !listed.iter().any(|name| name == "goblins_computer"),
            "{listed:?}"
        );
    }
    let refused = refused.unwrap_err().to_string();
    assert!(refused.contains("no computer tools"), "{refused}");
    assert!(
        passed.iter().any(|name| name == "goblins_computer"),
        "{passed:?}"
    );
    assert!(
        !f.root
            .path()
            .join("state/screens/main/quest-1/x11/X47")
            .exists()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_read_only_review_scope_looks_at_and_acts_on_its_own_quests_screen_only() {
    let f = Fixture::new().await;
    f.application
        .computer
        .record_tool_pictures("fixture-agent", "1.0.0", true)
        .await
        .unwrap();
    let review = |project_id: &str| BridgeScope {
        project_id: project_id.into(),
        read_only: true,
        ..Fixture::scope()
    };
    let screens = f.root.path().join("state/screens/main");

    let looked = f
        .computer(
            &review("quest-1"),
            json!({"operation_id": "review-look", "target": {"screen": true}, "action": "screenshot"}),
        )
        .await
        .unwrap();
    let clicked = f
        .computer(
            &review("quest-1"),
            json!({"operation_id": "review-click", "target": {"screen": true}, "action": "click", "x": 5, "y": 5}),
        )
        .await
        .unwrap();
    let named_another = f
        .computer(
            &review("quest-1"),
            json!({"operation_id": "review-other", "target": {"screen": true, "project_id": "quest-2"}, "action": "screenshot"}),
        )
        .await;
    let no_quest = f
        .computer(
            &review("main"),
            json!({"operation_id": "review-main", "target": {"screen": true}, "action": "screenshot"}),
        )
        .await;

    assert_eq!(looked["state"], "complete", "{looked}");
    assert!(looked["picture"]["sha256"].is_string(), "{looked}");
    assert_eq!(clicked["state"], "complete", "{clicked}");
    assert!(screens.join("quest-1/x11/X47").exists());
    let named_another = named_another.unwrap_err().to_string();
    assert!(named_another.contains("own screen"), "{named_another}");
    let no_quest = no_quest.unwrap_err().to_string();
    assert!(no_quest.contains("belongs to a quest"), "{no_quest}");
    assert!(!screens.join("quest-2").exists());
    assert!(!screens.join("main").exists());
}
