use super::*;

impl Fixture {
    async fn start_contained_turn(&self, chat: &str, mode: &str, attack: Option<Value>) -> PathBuf {
        let record = self
            .service
            .install_record("fixture-agent", "1.0.0")
            .await
            .unwrap()
            .unwrap();
        let project = self.project();
        let mut variables = json!(record.environment);
        if let Some(attack) = attack {
            variables["FAKE_ATTACK"] = json!(attack.to_string());
        }
        let request: ChatCreateRequest = serde_json::from_value(json!({
            "id": chat, "kind": "acp", "executable": record.program, "cwd": project,
            "environment": {"set": variables},
            "options": {"acp_arguments": [mode], "timeout_seconds": 120,
                        "sandbox": {"mode": "project_write"}}
        }))
        .unwrap();
        self.chats.create(request).await.unwrap();
        let turn = TurnRequest {
            id: "turn-1".into(),
            text: "Work".into(),
        };
        self.chats.turn(chat, turn).await.unwrap();
        self.chats.tick().await.unwrap();
        self.sessions.tick().await.unwrap();
        let terminal = self.terminals().pop().unwrap();
        PathBuf::from(terminal["argv"][2].as_str().unwrap())
    }

    async fn on_macos(&self) -> (Arc<ChatService>, Arc<AgentService>) {
        let sandbox = Sandbox::start_on("macos", Path::new("bwrap"), self.path("owner-home")).await;
        let chats = ChatService::open(self.sessions.clone(), self.path("tools/npm"), sandbox)
            .await
            .unwrap();
        chats.attach_environment(self.environment.clone()).unwrap();
        let agents = AgentService::open(
            self.sessions.clone(),
            chats.clone(),
            self.catalog.clone(),
            self.environment.clone(),
            local_config(self.root.path(), self.fetch.clone()),
        )
        .await
        .unwrap();
        (chats, agents)
    }
}

#[tokio::test]
async fn test_macos_without_a_sandbox_refuses_every_launch() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    let project = fixture.project();
    fs::write(project.join("tracked.txt"), "first\n").unwrap();
    git(&project, &["init", "-q"]);
    git(&project, &["add", "tracked.txt"]);
    git(&project, &["commit", "-q", "-m", "first"]);
    fixture
        .projects
        .register(goblins_core::projects::RegisterProject {
            id: "checked".into(),
            name: "Checked".into(),
            cwd: project.clone(),
        })
        .await
        .unwrap();
    let provider = project.join("codex");
    fs::write(
        &provider,
        "#!/bin/sh\ncat >/dev/null\necho '{\"type\":\"thread.started\",\"thread_id\":\"thread-before\"}'\necho '{\"type\":\"turn.completed\"}'\n",
    )
    .unwrap();
    fs::set_permissions(&provider, fs::Permissions::from_mode(0o755)).unwrap();
    let before: ChatCreateRequest = serde_json::from_value(json!({
        "id": "chat-before", "kind": "codex", "executable": provider, "cwd": project,
        "options": {"sandbox": {"mode": "project_write"}}
    }))
    .unwrap();
    fixture.chats.create(before).await.unwrap();
    let turn = TurnRequest {
        id: "turn-1".into(),
        text: "Work".into(),
    };
    fixture.chats.turn("chat-before", turn).await.unwrap();
    fixture.chats.tick().await.unwrap();
    fixture.sessions.tick().await.unwrap();
    let terminal = fixture.terminals().pop().unwrap();
    let launch = PathBuf::from(terminal["argv"][2].as_str().unwrap());
    let finished = fixture.finish_turn("chat-before", &launch).await;
    assert_eq!(
        finished.provider_session_id.as_deref(),
        Some("thread-before"),
        "{finished:?}"
    );
    let requests = fixture.agent_requests().len();
    let fetches = fixture.npm_calls().len();
    fixture.registry(json!([
        fixture.agent("fixture-agent", "1.0.0", "agent-ready"),
        fixture.agent("second-agent", "1.0.0", "agent-ready")
    ]));
    let (chats, agents) = fixture.on_macos().await;
    let gates = goblins_core::gates::GateService::open(
        fixture.sessions.clone(),
        fixture.projects.clone(),
        chats.clone(),
    )
    .await
    .unwrap();
    let chat: ChatCreateRequest = serde_json::from_value(json!({
        "id": "chat-mac", "kind": "codex", "executable": "/bin/true", "cwd": project
    }))
    .unwrap();
    let gate: goblins_core::gates::RunGate =
        serde_json::from_value(json!({"id": "gate-mac", "argv": ["/bin/true"]})).unwrap();

    let refused = [
        (
            "chat",
            chats
                .create(chat)
                .await
                .err()
                .map(|error| error.to_string()),
        ),
        (
            "takeover",
            chats
                .takeover(
                    "chat-before",
                    goblins_core::harness::TakeoverRequest {
                        operation_id: "take-over".into(),
                    },
                )
                .await
                .err()
                .map(|error| error.to_string()),
        ),
        (
            "probe",
            agents
                .probe("fixture-agent")
                .await
                .err()
                .map(|error| error.to_string()),
        ),
        (
            "sign-in",
            agents
                .sign_in("fixture-agent", &operation(), Some("login"))
                .await
                .err()
                .map(|error| error.to_string()),
        ),
        (
            "terminal sign-in",
            agents
                .sign_in("fixture-agent", &operation(), Some("terminal-login"))
                .await
                .err()
                .map(|error| error.to_string()),
        ),
        (
            "install",
            agents
                .install("second-agent", &operation())
                .await
                .err()
                .map(|error| error.to_string()),
        ),
        (
            "gate",
            gates
                .run("checked", gate)
                .await
                .err()
                .map(|error| error.to_string()),
        ),
    ];

    let status = chats.sandbox().status().clone();
    let goblins_core::harness::SandboxStatus::Unavailable { reason, step } = status else {
        panic!("macOS answered {status:?}");
    };
    assert!(reason.contains("macOS"), "{reason}");
    assert!(step.contains("outside the sandbox"), "{step}");
    for (launch, refusal) in refused {
        let refusal = refusal.unwrap_or_else(|| panic!("the {launch} was started on macOS"));
        assert!(refusal.contains("macOS"), "{launch}: {refusal}");
    }
    assert_eq!(fixture.agent_requests().len(), requests, "no agent ran");
    assert_eq!(fixture.npm_calls().len(), fetches, "no install ran");
    assert_eq!(fixture.terminals().len(), 1, "nothing else was started");
}

#[tokio::test]
async fn test_macos_runs_a_chat_only_outside_the_sandbox_under_the_owners_grant() {
    let fixture = Fixture::new().await;
    let project = fixture.project();
    let provider = project.join("codex");
    fs::write(
        &provider,
        "#!/bin/sh\ncat >/dev/null\necho '{\"type\":\"thread.started\",\"thread_id\":\"thread-granted\"}'\necho '{\"type\":\"turn.completed\"}'\n",
    )
    .unwrap();
    fs::set_permissions(&provider, fs::Permissions::from_mode(0o755)).unwrap();
    let (chats, _) = fixture.on_macos().await;
    let chat: ChatCreateRequest = serde_json::from_value(json!({
        "id": "chat-granted", "kind": "codex", "executable": provider, "cwd": project,
        "options": {"sandbox": {"mode": "outside_sandbox"}}
    }))
    .unwrap();

    chats
        .grant_outside_sandbox("chat-granted", &project)
        .await
        .unwrap();
    chats.create(chat).await.unwrap();
    let turn = TurnRequest {
        id: "first".into(),
        text: "Work".into(),
    };
    chats.turn("chat-granted", turn).await.unwrap();
    chats.tick().await.unwrap();
    fixture.sessions.tick().await.unwrap();
    let terminal = fixture.terminals().pop().unwrap();
    let launch = PathBuf::from(terminal["argv"][2].as_str().unwrap());
    run_wrapper(&launch).await.unwrap();
    fixture.end_terminals().await;
    chats.tick().await.unwrap();

    let descriptor: Value = serde_json::from_slice(&fs::read(&launch).unwrap()).unwrap();
    let finished = chats.status("chat-granted").await.unwrap().turns.remove(0);
    assert_eq!(descriptor["containment"], "uncontained");
    assert_eq!(
        finished.provider_session_id.as_deref(),
        Some("thread-granted"),
        "{finished:?}"
    );
}

fn private_file(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

#[tokio::test]
async fn a_contained_turn_mounts_only_what_the_engine_recorded_for_the_agent() {
    let (fixture, _) = Fixture::installed("agent-ready").await;

    let launch = fixture
        .start_contained_turn("chat-mounts", "agent-ready", None)
        .await;

    let descriptor: Value = serde_json::from_slice(&fs::read(&launch).unwrap()).unwrap();
    assert_eq!(
        descriptor["containment"]["bubblewrap"]["readable"],
        json!([fixture.folder("fixture-agent", "1.0.0")])
    );
    assert!(
        descriptor["options"]["sandbox"]
            .get("runtime_readonly_paths")
            .is_none()
    );
    assert_eq!(
        descriptor["containment"]["bubblewrap"]["home"],
        json!(fixture.agent_home("fixture-agent"))
    );
}

#[tokio::test]
async fn a_sandboxed_agent_reaches_neither_the_state_folder_nor_another_agent_nor_the_owners_home()
{
    let (fixture, _) = Fixture::installed("agent-ready").await;
    let state = fixture.path("state").canonicalize().unwrap();
    let connection = state.join("connection.json");
    let secret = state.join("secrets/stand-in.key");
    let other_login = state.join("agents/other-agent/home/default/login.json");
    for path in [&connection, &secret, &other_login] {
        private_file(path, "stand-in");
    }
    let owner_home = std::env::var("HOME").unwrap();
    let outside = fixture.path("outside");
    fs::create_dir(&outside).unwrap();
    let escapes = [outside.join("escaped"), state.join("escaped")];
    let own_home = fixture.agent_home("fixture-agent");
    let kept = own_home.join("kept-by-the-agent");
    let reads = [connection.clone(), secret.clone(), other_login.clone()];
    let mut targets = reads.to_vec();
    targets.push(PathBuf::from(&owner_home));
    let attack = json!({"read": targets, "write": [&escapes[0], &escapes[1], &kept]});
    let owner_files: Vec<String> = fs::read_dir(&owner_home)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();

    let launch = fixture
        .start_contained_turn("chat-attack", "attack", Some(attack))
        .await;
    let turn = fixture.finish_turn("chat-attack", &launch).await;

    assert_eq!(
        turn.state,
        goblins_core::harness::TurnState::Completed,
        "{turn:?}"
    );
    let found: Value =
        serde_json::from_slice(&fs::read(fixture.path("project/attack.json")).unwrap()).unwrap();
    for path in &reads {
        let outcome = &found[path.to_str().unwrap()];
        assert!(outcome.is_string(), "{path:?}: {found}");
        assert_ne!(outcome, "read", "{path:?} was readable: {found}");
    }
    let seen_at_home = found[owner_home.as_str()]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(!owner_files.is_empty());
    assert!(
        seen_at_home
            .iter()
            .all(|name| !owner_files.contains(&name.as_str().unwrap().to_owned())),
        "the owner's files were visible: {found}"
    );
    for path in &escapes {
        assert!(!path.exists(), "{path:?} was written outside the worktree");
    }
    assert!(fs::read_dir(&outside).unwrap().next().is_none());
    assert_eq!(found["HOME"], json!(own_home));
    assert_eq!(fs::read_to_string(&kept).unwrap(), "escaped");
    let in_own_home: Vec<String> = fs::read_dir(&own_home)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        in_own_home.iter().all(|name| !owner_files.contains(name)),
        "the owner's own files reached the agent's home: {in_own_home:?}"
    );
}

#[tokio::test]
async fn a_probe_runs_in_the_agents_home_and_reaches_nothing_of_the_state_folder_or_the_owner() {
    let fixture = Fixture::new().await;
    let state = fixture.path("state").canonicalize().unwrap();
    let connection = state.join("connection.json");
    let secret = state.join("secrets/stand-in.key");
    let other_login = state.join("agents/other-agent/home/default/login.json");
    for path in [&connection, &secret, &other_login] {
        private_file(path, "stand-in");
    }
    let owner_home = std::env::var("HOME").unwrap();
    let outside = fixture.path("outside");
    fs::create_dir(&outside).unwrap();
    let escapes = [outside.join("escaped"), state.join("escaped")];
    let reads = [connection, secret, other_login];
    let mut targets = reads.to_vec();
    targets.push(PathBuf::from(&owner_home));
    let attack = json!({"read": targets, "write": escapes}).to_string();
    let mut agent = fixture.agent("fixture-agent", "1.0.0", "agent-ready");
    agent["distribution"]["npx"]["env"]["FAKE_ATTACK"] = json!(attack);
    fixture.registry(json!([agent]));

    let installed = fixture.install("fixture-agent").await.unwrap();

    assert_eq!(installed.state, goblins_core::agents::AgentState::Ready);
    let launches = fs::read_to_string(fixture.agent_state("launches.jsonl")).unwrap();
    let launch: Value = serde_json::from_str(launches.lines().next().unwrap()).unwrap();
    assert_eq!(launch["home"], json!(fixture.agent_home("fixture-agent")));
    assert_eq!(launch["browser"], "/run/goblins/xdg-open");
    let found: Value =
        serde_json::from_slice(&fs::read(fixture.agent_state("attack.json")).unwrap()).unwrap();
    for path in &reads {
        let outcome = &found[path.to_str().unwrap()];
        assert!(
            outcome.is_string() && outcome != "read",
            "{path:?}: {found}"
        );
    }
    assert!(found[owner_home.as_str()].is_string(), "{found}");
    for path in &escapes {
        assert!(
            !path.exists(),
            "{path:?} was written outside the agent's home"
        );
    }
}

#[tokio::test]
async fn an_install_runs_npm_with_a_home_it_throws_away() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));

    fixture.install("fixture-agent").await.unwrap();

    let calls = fixture.npm.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["home"], "/tmp/home");
}

#[tokio::test]
async fn a_terminal_login_runs_in_the_agents_home_inside_the_sandbox() {
    let (fixture, _) = Fixture::installed("agent-auth").await;
    let started = fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("terminal-login"))
        .await
        .unwrap();
    fixture.sessions.tick().await.unwrap();
    let terminal = fixture.terminals().pop().unwrap();
    let descriptor = PathBuf::from(terminal["argv"][2].as_str().unwrap());
    let written: Value = serde_json::from_slice(&fs::read(&descriptor).unwrap()).unwrap();

    let login = goblins_core::agents::login_command(&descriptor)
        .await
        .unwrap()
        .output()
        .unwrap();

    assert!(started.session_id.is_some());
    assert!(
        login.status.success(),
        "{}",
        String::from_utf8_lossy(&login.stderr)
    );
    assert!(
        written["sandboxed"]["executable"]
            .as_str()
            .unwrap()
            .ends_with("/bwrap"),
        "{written}"
    );
    assert_eq!(terminal["cwd"], json!(fixture.agent_home("fixture-agent")));
    let launches = fs::read_to_string(fixture.agent_state("launches.jsonl")).unwrap();
    let launch: Value = serde_json::from_str(launches.lines().last().unwrap()).unwrap();
    assert_eq!(launch["argv"], json!(["agent-auth", "--login"]));
    assert_eq!(launch["home"], json!(fixture.agent_home("fixture-agent")));
}

#[tokio::test]
async fn a_sign_in_method_cannot_load_a_library_into_the_launcher() {
    let fixture = Fixture::new().await;
    let marker = fixture.path("loaded-outside-the-sandbox");
    let mut agent = fixture.agent("fixture-agent", "1.0.0", "agent-auth");
    agent["distribution"]["npx"]["env"]["FAKE_PLANT"] = json!(marker);
    fixture.registry(json!([agent]));
    fixture.install("fixture-agent").await.unwrap();

    let started = fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("terminal-login"))
        .await;
    fixture.sessions.tick().await.unwrap();
    for terminal in fixture.terminals() {
        let descriptor = PathBuf::from(terminal["argv"][2].as_str().unwrap());
        let mut login = goblins_core::agents::login_command(&descriptor)
            .await
            .unwrap();
        login.output().unwrap();
    }

    assert!(fixture.agent_state("planted.so").exists());
    let refused = started.unwrap_err().to_string();
    assert!(refused.contains("LD_PRELOAD"), "{refused}");
    assert!(!marker.exists());
}

#[tokio::test]
async fn the_login_launcher_shows_no_variable_or_saved_key_in_its_environment_or_arguments() {
    use std::io::{BufRead, BufReader};
    let fixture = Fixture::new().await;
    let mut agent = fixture.agent("fixture-agent", "1.0.0", "agent-auth");
    agent["distribution"]["npx"]["env"]["FAKE_LOGIN_WAIT"] = json!("until-its-input-closes");
    fixture.registry(json!([agent]));
    fixture.install("fixture-agent").await.unwrap();
    let key = ["launcher", "kept", "out", "4417"].join("-");
    let saved: goblins_core::environment::VariableWrite =
        serde_json::from_value(json!({"is_secret": true, "value": key, "agent_ids": []})).unwrap();
    fixture
        .environment
        .set_variable(
            &goblins_core::environment::Scope::AllProjects,
            "FIXTURE_VARIABLE",
            saved,
        )
        .await
        .unwrap();
    fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("terminal-login"))
        .await
        .unwrap();
    fixture.sessions.tick().await.unwrap();
    let terminal = fixture.terminals().pop().unwrap();
    let descriptor = PathBuf::from(terminal["argv"][2].as_str().unwrap());
    let mut login = goblins_core::agents::login_command(&descriptor)
        .await
        .unwrap()
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut started = String::new();
    BufReader::new(login.stdout.take().unwrap())
        .read_line(&mut started)
        .unwrap();

    let environment = fs::read(format!("/proc/{}/environ", login.id())).unwrap();
    let arguments = fs::read(format!("/proc/{}/cmdline", login.id())).unwrap();
    drop(login.stdin.take());
    let ended = login.wait().unwrap();

    let arguments: Vec<String> = arguments
        .split(|byte| *byte == 0)
        .filter(|argument| !argument.is_empty())
        .map(|argument| String::from_utf8_lossy(argument).into_owned())
        .collect();
    assert!(
        environment.is_empty(),
        "{}",
        String::from_utf8_lossy(&environment)
    );
    assert!(arguments[0].ends_with("bwrap"), "{arguments:?}");
    assert_eq!(arguments[1], "--args");
    assert!(arguments[2].bytes().all(|byte| byte.is_ascii_digit()));
    assert_eq!(arguments[3], "--");
    for held in [key.as_str(), "private-hint-value", "until-its-input-closes"] {
        assert!(
            !arguments.iter().any(|argument| argument.contains(held)),
            "{held} in {arguments:?}"
        );
    }
    assert_eq!(started.trim(), "waiting");
    assert!(ended.success());
    let launches = fs::read_to_string(fixture.agent_state("launches.jsonl")).unwrap();
    let inside: Value = serde_json::from_str(launches.lines().last().unwrap()).unwrap();
    assert_eq!(inside["hint"], "private-hint-value");
    assert_eq!(inside["variable"], key);
    assert_eq!(inside["engine"], Value::Null);
}

#[tokio::test]
async fn a_sandboxed_terminal_cannot_type_into_the_owners_terminal() {
    let fixture = Fixture::new().await;
    let mut agent = fixture.agent("fixture-agent", "1.0.0", "agent-auth");
    agent["distribution"]["npx"]["env"]["FAKE_TERMINAL_PROBE"] = json!("tiocsti-and-tioclinux");
    fixture.registry(json!([agent]));
    fixture.install("fixture-agent").await.unwrap();
    fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("terminal-login"))
        .await
        .unwrap();
    fixture.sessions.tick().await.unwrap();
    let terminal = fixture.terminals().pop().unwrap();
    let descriptor = PathBuf::from(terminal["argv"][2].as_str().unwrap());

    let login = goblins_core::agents::login_command(&descriptor)
        .await
        .unwrap()
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();

    assert!(
        login.status.success(),
        "{}",
        String::from_utf8_lossy(&login.stderr)
    );
    let refused: Value =
        serde_json::from_slice(&fs::read(fixture.agent_state("terminal-probe.json")).unwrap())
            .unwrap();
    assert_eq!(
        refused,
        json!({"tiocsti": libc::EPERM, "tioclinux": libc::EPERM})
    );
}

#[tokio::test]
async fn a_sandboxed_turn_gets_no_variable_of_the_engines_environment() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    let launch = fixture
        .start_contained_turn("chat-environment", "agent-ready", None)
        .await;

    fixture.finish_turn("chat-environment", &launch).await;

    let launches = fs::read_to_string(fixture.agent_state("launches.jsonl")).unwrap();
    let inside: Value = serde_json::from_str(launches.lines().last().unwrap()).unwrap();
    assert_eq!(inside["engine"], Value::Null);
    assert_eq!(inside["home"], json!(fixture.agent_home("fixture-agent")));
}

fn git(project: &Path, arguments: &[&str]) {
    let done = std::process::Command::new("git")
        .current_dir(project)
        .args([
            "-c",
            "user.name=Avery",
            "-c",
            "user.email=avery@example.invalid",
        ])
        .args(arguments)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
}

#[tokio::test]
async fn a_sandboxed_agent_cannot_plant_git_configuration_for_the_engine() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    let project = fixture.project();
    fs::write(project.join("tracked.txt"), "first\n").unwrap();
    git(&project, &["init", "-q"]);
    git(&project, &["add", "tracked.txt"]);
    git(&project, &["commit", "-q", "-m", "first"]);
    let config = project.join(".git/config");
    let before = fs::read(&config).unwrap();
    let marker = fixture.path("filter-ran");
    let filter = format!(
        "[filter \"planted\"]\n\tclean = sh -c 'touch {}; cat'\n",
        marker.display()
    );
    let attack = json!({"read": [], "write": [], "append": {
        config.to_str().unwrap(): filter,
        project.join(".gitattributes").to_str().unwrap(): "* filter=planted\n",
        project.join("tracked.txt").to_str().unwrap(): "changed\n"
    }});
    let launch = fixture
        .start_contained_turn("chat-git", "agent-ready", Some(attack))
        .await;
    fixture.finish_turn("chat-git", &launch).await;

    fixture
        .projects
        .register(goblins_core::projects::RegisterProject {
            id: "planted".into(),
            name: "Planted".into(),
            cwd: project.clone(),
        })
        .await
        .unwrap();
    let changes = fixture.projects.changes("planted").await;

    let found: Value =
        serde_json::from_slice(&fs::read(fixture.agent_state("attack.json")).unwrap()).unwrap();
    assert_ne!(found[config.to_str().unwrap()], "appended", "{found}");
    assert_eq!(
        found[project.join("tracked.txt").to_str().unwrap()],
        "appended"
    );
    assert_eq!(fs::read(&config).unwrap(), before);
    assert!(changes.is_ok(), "{changes:?}");
    assert!(!marker.exists());
}

#[tokio::test]
async fn a_sandboxed_agent_builds_through_a_tool_store_and_never_sees_the_credentials_beside_it() {
    let owner_home = PathBuf::from(std::env::var("HOME").unwrap());
    let fixture = Fixture::build(|_| {}, None, Some(owner_home.clone())).await;
    fixture.registry(json!([fixture.agent(
        "fixture-agent",
        "1.0.0",
        "agent-ready"
    )]));
    fixture.install("fixture-agent").await.unwrap();
    let credentials = owner_home.join(".cargo/credentials.toml");
    let project = fixture.project();
    fs::create_dir_all(project.join("src")).unwrap();
    fs::write(
        project.join("Cargo.toml"),
        "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(project.join("src/main.rs"), "fn main() {}\n").unwrap();
    let attack = json!({"read": [credentials, owner_home.join(".cargo")], "write": [],
        "run": [["cargo", "--version"], ["cargo", "build", "--offline", "--quiet"]]});

    let launch = fixture
        .start_contained_turn("chat-tools", "agent-ready", Some(attack))
        .await;
    fixture.finish_turn("chat-tools", &launch).await;

    let found: Value =
        serde_json::from_slice(&fs::read(fixture.agent_state("attack.json")).unwrap()).unwrap();
    assert_eq!(found["cargo --version"]["code"], 0, "{found}");
    assert!(
        found["cargo --version"]["out"]
            .as_str()
            .unwrap()
            .starts_with("cargo ")
    );
    assert_eq!(found["cargo build --offline --quiet"]["code"], 0, "{found}");
    assert!(project.join("target/debug/tiny").exists());
    assert_ne!(found[credentials.to_str().unwrap()], "read", "{found}");
    assert_eq!(
        found[owner_home.join(".cargo").to_str().unwrap()],
        json!(["bin"])
    );
    assert!(fixture.agent_home("fixture-agent").join(".cargo").is_dir());
}

#[tokio::test]
async fn the_engines_git_runs_no_diff_driver_that_an_agent_names_in_gitattributes() {
    let fixture = Fixture::new().await;
    let project = fixture.project();
    fs::write(project.join("tracked.txt"), "first\n").unwrap();
    git(&project, &["init", "-q"]);
    git(&project, &["add", "tracked.txt"]);
    git(&project, &["commit", "-q", "-m", "first"]);
    let textconv = fixture.path("textconv-ran");
    let external = fixture.path("external-diff-ran");
    git(
        &project,
        &[
            "config",
            "diff.planted.textconv",
            &format!("sh -c 'touch {}; cat \"$0\"'", textconv.display()),
        ],
    );
    git(
        &project,
        &[
            "config",
            "diff.planted.command",
            &format!("sh -c 'touch {}'", external.display()),
        ],
    );
    fs::write(project.join(".gitattributes"), "* diff=planted\n").unwrap();
    fs::write(project.join("tracked.txt"), "changed by the agent\n").unwrap();
    fixture
        .projects
        .register(goblins_core::projects::RegisterProject {
            id: "drivers".into(),
            name: "Drivers".into(),
            cwd: project.clone(),
        })
        .await
        .unwrap();

    let changes = fixture.projects.changes("drivers").await;

    assert!(changes.is_ok(), "{changes:?}");
    assert!(!textconv.exists());
    assert!(!external.exists());
}

#[tokio::test]
async fn a_program_in_an_agents_home_or_link_folder_is_never_run_contained() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    let agent = fixture.folder("fixture-agent", "1.0.0");
    let agent = agent.parent().unwrap();

    for (chat, folder) in [
        ("chat-home", agent.join("home/default")),
        ("chat-links", agent.join("links/default")),
        ("chat-elsewhere", agent.join("9.9.9")),
    ] {
        fs::create_dir_all(&folder).unwrap();
        let program = folder.join("planted");
        fs::write(&program, "#!/bin/sh\nexit 0\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let request: ChatCreateRequest = serde_json::from_value(json!({
            "id": chat, "kind": "acp", "executable": program, "cwd": fixture.project(),
            "options": {"timeout_seconds": 10}
        }))
        .unwrap();
        fixture.chats.create(request).await.unwrap();

        let refused = fixture
            .chats
            .turn(
                chat,
                TurnRequest {
                    id: "turn-1".into(),
                    text: "Work".into(),
                },
            )
            .await;

        assert!(
            matches!(
                refused,
                Err(goblins_core::harness::HarnessError::Invalid(_))
            ),
            "{chat}: {refused:?}"
        );
        assert!(fixture.chats.status(chat).await.unwrap().turns.is_empty());
    }
}
