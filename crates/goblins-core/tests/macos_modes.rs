#![cfg(any(target_os = "macos", target_os = "linux"))]

mod support;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use goblins_core::{
    away::{Away, Requester, Switch},
    harness::{
        ChatCreateRequest, ChatService, Sandbox, SandboxStatus, TakeoverRequest, TurnRequest,
        TurnState, run_interactive, run_wrapper,
    },
    resources::ResourcePolicy,
    session::SessionService,
};
use serde_json::{Value, json};

const PROVIDER: &str = r#"#!/bin/sh
set -eu
if [ "$1" = exec ]; then
    /bin/cat >/dev/null
else
    [ "$1" = resume ] && [ -t 0 ] && [ -t 1 ] || exit 3
fi
[ "$(/bin/cat input)" = project ]
if /bin/cat "$OUTSIDE" >/dev/null 2>&1; then read_outside=yes; else read_outside=no; fi
if (printf changed > "$OUTSIDE") 2>/dev/null; then wrote_outside=yes; else wrote_outside=no; fi
if [ "$read_outside" = no ]; then
    if [ -f "$OUTSIDE" ]; then exit 6; fi
    if /bin/cat linked >/dev/null 2>&1; then exit 4; fi
    if (printf changed > linked) 2>/dev/null; then exit 5; fi
fi
if (printf changed > output) 2>/dev/null; then wrote_project=yes; else wrote_project=no; fi
if (printf changed > .git/config) 2>/dev/null; then wrote_git=yes; else wrote_git=no; fi
printf '%s\n' '{"type":"thread.started","thread_id":"fixture-session"}'
printf '{"type":"item.completed","item":{"type":"agent_message","text":"%s %s %s %s"}}\n' "$read_outside" "$wrote_outside" "$wrote_project" "$wrote_git"
printf '%s\n' '{"type":"turn.completed"}'
"#;

struct Fixture {
    root: tempfile::TempDir,
    project: PathBuf,
    sessions: Arc<SessionService>,
    chats: Arc<ChatService>,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project (one) \"quoted\"");
        fs::create_dir_all(project.join(".git")).unwrap();
        fs::write(project.join(".git/config"), "original").unwrap();
        fs::write(project.join("input"), "project").unwrap();
        fs::create_dir(root.path().join("private")).unwrap();
        fs::write(root.path().join("private/outside"), "private").unwrap();
        std::os::unix::fs::symlink(root.path().join("private/outside"), project.join("linked"))
            .unwrap();
        support::write_executable(&root.path().join("provider"), PROVIDER, "700");
        let peer = root.path().join("hc");
        support::write_executable(&peer, include_str!("fixtures/fake_herdr.py"), "700");
        let sessions = SessionService::open(
            &root.path().join("state"),
            &peer,
            "mode-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                disk_floor_bytes: 0,
                cpu_slot_budget: Some(10),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let chats = Self::open(&root, &sessions).await;
        Self {
            root,
            project,
            sessions,
            chats,
        }
    }

    async fn open(root: &tempfile::TempDir, sessions: &Arc<SessionService>) -> Arc<ChatService> {
        let sandbox = Sandbox::start(Path::new("bwrap"), root.path().join("owner")).await;
        assert_eq!(sandbox.status(), &SandboxStatus::Ready);
        ChatService::open(sessions.clone(), root.path().join("provider"), sandbox)
            .await
            .unwrap()
    }

    fn request(&self, mode: &str, review: bool) -> ChatCreateRequest {
        serde_json::from_value(json!({
            "id":"chat", "kind":"codex", "executable":self.root.path().join("provider"),
            "cwd": self.project,
            "environment":{"set":{"OUTSIDE":self.root.path().join("private/outside")}},
            "options":{"restricted_review":review,"sandbox":{"mode":mode}}
        }))
        .unwrap()
    }

    async fn dispatch(&self) -> (PathBuf, Value) {
        self.chats.tick().await.unwrap();
        self.sessions.tick().await.unwrap();
        let path = self.root.path().join("runtime.json");
        let runtime: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let terminal = runtime["terminals"].as_array().unwrap().last().unwrap();
        (
            PathBuf::from(terminal["argv"][2].as_str().unwrap()),
            runtime,
        )
    }

    async fn run(&self, id: &str, expected: &str) {
        self.chats.turn("chat", turn(id)).await.unwrap();
        let (launch, mut runtime) = self.dispatch().await;
        let descriptor: Value = serde_json::from_slice(&fs::read(&launch).unwrap()).unwrap();
        if id == "resumed" {
            assert_eq!(descriptor["resume_id"], "fixture-session");
        }
        let code = run_wrapper(&launch).await.unwrap();
        let directory = launch.parent().unwrap();
        let events = fs::read_to_string(directory.join("events.jsonl")).unwrap();
        assert_eq!(code, 0, "{events}");
        let message = events
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|event| event["kind"] == "message")
            .unwrap();
        assert_eq!(message["text"], expected);
        let terminal = runtime["terminals"]
            .as_array_mut()
            .unwrap()
            .last_mut()
            .unwrap();
        terminal["state"] = json!("finished");
        terminal["pid"] = Value::Null;
        terminal["exit_code"] = json!(0);
        fs::write(
            self.root.path().join("runtime.json"),
            serde_json::to_vec(&runtime).unwrap(),
        )
        .unwrap();
        self.sessions.tick().await.unwrap();
        self.chats.tick().await.unwrap();
        let chat = self.chats.status("chat").await.unwrap();
        let last = chat.turns.last().unwrap();
        assert_eq!(last.state, TurnState::Completed);
        assert_eq!(last.provider_session_id.as_deref(), Some("fixture-session"));
    }
}

fn turn(id: &str) -> TurnRequest {
    TurnRequest {
        id: id.into(),
        text: "check files".into(),
    }
}

#[tokio::test]
async fn plan_review_and_standard_enforce_real_file_operations() {
    for (mode, review, writable) in [
        ("project_readonly", false, false),
        ("project_readonly", true, false),
        #[cfg(target_os = "macos")]
        ("project_write", true, false),
        ("project_write", false, true),
    ] {
        let fixture = Fixture::new().await;
        fixture
            .chats
            .create(fixture.request(mode, review))
            .await
            .unwrap();

        fixture
            .run(
                "first",
                if writable {
                    "no no yes no"
                } else {
                    "no no no no"
                },
            )
            .await;

        assert_eq!(fixture.project.join("output").exists(), writable);
        assert_eq!(
            fs::read_to_string(fixture.project.join(".git/config")).unwrap(),
            "original"
        );
        assert_eq!(
            fs::read_to_string(fixture.root.path().join("private/outside")).unwrap(),
            "private"
        );
    }
}

#[tokio::test]
async fn an_unavailable_sandbox_refuses_both_modes_before_dispatch() {
    let fixture = Fixture::new().await;
    let root = fixture.root.path();
    let sandbox = Sandbox::start_on("macos", &root.join("missing"), root.join("owner")).await;
    assert!(matches!(
        sandbox.status(),
        SandboxStatus::Unavailable { .. }
    ));
    let chats = ChatService::open(fixture.sessions.clone(), root.join("provider"), sandbox)
        .await
        .unwrap();

    for mode in ["project_readonly", "project_write"] {
        let error = chats
            .create(fixture.request(mode, false))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("macOS"), "{error}");
    }
    assert!(chats.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn restart_and_queued_cancellation_keep_the_original_boundary() {
    let mut fixture = Fixture::new().await;
    fixture
        .chats
        .create(fixture.request("project_readonly", false))
        .await
        .unwrap();
    fixture.run("first", "no no no no").await;

    let away = Away::open(fixture.sessions.store.clone()).await.unwrap();
    let enabled = away.turn_on(Requester::OwnerApi).await.unwrap();
    fixture.chats = Fixture::open(&fixture.root, &fixture.sessions).await;
    fixture.run("resumed", "no no no no").await;
    assert_eq!(away.switch().await.unwrap(), enabled);
    away.turn_off(Requester::OwnerApi).await.unwrap();
    assert_eq!(away.switch().await.unwrap(), Switch::Off);
    fixture.chats.turn("chat", turn("cancelled")).await.unwrap();
    let stopped = fixture
        .chats
        .cancel("chat", "cancelled", "stop")
        .await
        .unwrap();
    assert_eq!(stopped.state, TurnState::Cancelled);
    fixture.chats = Fixture::open(&fixture.root, &fixture.sessions).await;
    fixture.chats.tick().await.unwrap();
    fixture.sessions.tick().await.unwrap();

    let runtime: Value =
        serde_json::from_slice(&fs::read(fixture.root.path().join("runtime.json")).unwrap())
            .unwrap();
    assert_eq!(runtime["terminals"].as_array().unwrap().len(), 2);
    assert!(!fixture.project.join("output").exists());
}

#[tokio::test]
async fn only_a_live_grant_permits_outside_writes_and_resuming_or_taking_over() {
    let mut fixture = Fixture::new().await;
    let request = || fixture.request("full_access", false);
    assert!(fixture.chats.create(request()).await.is_err());
    fixture
        .chats
        .grant_full_access("chat", fixture.root.path())
        .await
        .unwrap();
    assert!(fixture.chats.create(request()).await.is_err());
    fixture
        .chats
        .grant_full_access("chat", &fixture.project)
        .await
        .unwrap();
    #[cfg(target_os = "macos")]
    {
        let refused = fixture
            .chats
            .create(fixture.request("full_access", true))
            .await
            .unwrap_err();
        assert!(
            refused.to_string().contains("restricted review"),
            "{refused}"
        );
    }
    fixture.chats.create(request()).await.unwrap();
    fixture.run("first", "yes yes yes yes").await;
    assert_eq!(
        fs::read_to_string(fixture.root.path().join("private/outside")).unwrap(),
        "changed"
    );

    fixture.chats = Fixture::open(&fixture.root, &fixture.sessions).await;
    fixture.run("resumed", "yes yes yes yes").await;
    let database =
        rusqlite::Connection::open(fixture.root.path().join("state/state.sqlite3")).unwrap();
    assert_eq!(
        database
            .execute(
                "UPDATE full_access_grants_v2 SET ends_at_ms=0 WHERE chat_id=?1",
                ["chat"]
            )
            .unwrap(),
        1
    );
    let resume = fixture
        .chats
        .turn("chat", turn("expired"))
        .await
        .unwrap_err();
    let takeover = fixture
        .chats
        .takeover(
            "chat",
            TakeoverRequest {
                operation_id: "takeover".into(),
            },
        )
        .await
        .unwrap_err();

    for error in [resume, takeover] {
        assert!(error.to_string().contains("live grant"), "{error}");
    }
}

#[tokio::test]
async fn a_terminal_takeover_keeps_the_chat_file_permissions() {
    const TEST_NAME: &str = "a_terminal_takeover_keeps_the_chat_file_permissions";
    const DESCRIPTOR: &str = "GOBLINS_TEST_INTERACTIVE_DESCRIPTOR";
    if let Some(path) = std::env::var_os(DESCRIPTOR) {
        assert_eq!(run_interactive(Path::new(&path)).await.unwrap(), 0);
        return;
    }

    for (mode, expected) in [
        ("project_readonly", "no no no no"),
        ("project_write", "no no yes no"),
        ("full_access", "yes yes yes yes"),
    ] {
        let fixture = Fixture::new().await;
        if mode == "full_access" {
            fixture
                .chats
                .grant_full_access("chat", &fixture.project)
                .await
                .unwrap();
        }
        fixture
            .chats
            .create(fixture.request(mode, false))
            .await
            .unwrap();
        fixture.run("first", expected).await;
        fixture
            .chats
            .takeover(
                "chat",
                TakeoverRequest {
                    operation_id: "terminal".into(),
                },
            )
            .await
            .unwrap();
        let (launch, _) = fixture.dispatch().await;
        let mut terminal = tokio::process::Command::new("/usr/bin/script");
        let test = std::env::current_exe().unwrap();
        if cfg!(target_os = "macos") {
            terminal.args(["-q", "/dev/null"]).arg(test).args([
                "--exact",
                TEST_NAME,
                "--nocapture",
            ]);
        } else {
            terminal.env("TEST_BINARY", test).args([
                "-qec",
                &format!(r#"exec "$TEST_BINARY" --exact {TEST_NAME} --nocapture"#),
                "/dev/null",
            ]);
        }
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            terminal
                .env(DESCRIPTOR, &launch)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .unwrap()
        .unwrap();

        let output = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && output.contains(expected),
            "{output}"
        );
        let receipt: Value =
            serde_json::from_slice(&fs::read(launch.with_file_name("result.json")).unwrap())
                .unwrap();
        assert_eq!(receipt["state"], "completed", "{receipt}");
        assert_eq!(receipt["provider_session_id"], "fixture-session");
    }
}
