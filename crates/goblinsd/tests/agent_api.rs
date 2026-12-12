//! Owner routes for agents. Herdr is an isolated protocol peer, npm and the
//! registry are local fixtures, and the agent is the shared fake ACP agent.
#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    agents::{
        AgentConfig, AgentModels, Fetch, FetchFuture, ReportedChoice, SelectedOptions, priced,
    },
    decision_model::ModelCatalog,
    resources::ResourcePolicy,
    session::SessionService,
    workflow::WorkflowService,
};
use goblinsd::control::{ConnectionInfo, Control, router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const FAKE_NPM: &str = include_str!("../../goblins-core/tests/fixtures/fake_npm.py");
const FAKE_AGENT: &str = include_str!("../../goblins-core/tests/fixtures/acp_agent.py");
const REGISTRY_URL: &str = "https://registry.fixture.invalid/registry.json";

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");

fn script(source: &str) -> String {
    source.replace("\r\n", "\n")
}

#[derive(Default)]
struct LocalFetch {
    documents: Mutex<BTreeMap<String, PathBuf>>,
}

impl Fetch for LocalFetch {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, _limit: u64) -> FetchFuture<'a> {
        Box::pin(async move {
            let source = self.documents.lock().unwrap().get(url).cloned();
            let source = source.ok_or_else(|| anyhow::anyhow!("fixture network is offline"))?;
            fs::copy(source, destination)?;
            Ok(())
        })
    }
}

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
    listener: std::net::TcpListener,
    root: TempDir,
    app: Router,
    application: Arc<goblinsd::application::Application>,
    sessions: Arc<SessionService>,
}

fn writable(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            fs::set_permissions(entry.path(), fs::Permissions::from_mode(0o700)).unwrap();
            writable(&entry.path());
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        writable(self.root.path());
    }
}

impl Fixture {
    async fn new(agents: Value) -> Self {
        Self::on_host(
            agents,
            goblins_core::agents::SignInHost::Wsl("engine.example".into()),
        )
        .await
    }

    async fn on_host(agents: Value, sign_in_host: goblins_core::agents::SignInHost) -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = |name: &str| root.path().join(name);
        fs::create_dir(path("tools")).unwrap();
        let npm = script(FAKE_NPM).replacen(
            "#!/usr/bin/python3\n",
            &format!(
                "#!/usr/bin/python3\nCHANNEL = None\nAGENT = {}\n",
                json!(script(FAKE_AGENT))
            ),
            1,
        );
        for (name, source) in [("hc", script(PEER)), ("npm", npm)] {
            write_executable(&path("tools").join(name), &source);
        }
        fs::write(
            path("registry.json"),
            json!({"version": "1.0.0", "agents": agents}).to_string(),
        )
        .unwrap();
        let fetch = Arc::new(LocalFetch::default());
        fetch
            .documents
            .lock()
            .unwrap()
            .insert(REGISTRY_URL.into(), path("registry.json"));
        let service = SessionService::open(
            &path("state"),
            &path("tools/hc"),
            "goblins-agent-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(1024 * 1024 * 1024),
                cpu_slot_budget: Some(1),
                max_concurrent_jobs: 1,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 5_000,
            },
        )
        .await
        .unwrap();
        let workflows = WorkflowService::open(service.clone()).await.unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let application = goblinsd::application::Application::open_with_agents(
            service.clone(),
            PathBuf::from(env!("CARGO_BIN_EXE_goblinsd")),
            format!("http://{address}"),
            AgentConfig {
                npm: path("tools/npm"),
                sign_in_host,
                registry_url: REGISTRY_URL.into(),
                fetch,
                // A test changes the registry between two requests.
                registry_max_age: std::time::Duration::ZERO,
                probe_timeout: std::time::Duration::from_secs(60),
                ..AgentConfig::default()
            },
            goblins_core::secrets::StoreChoice::File {
                directory: path("secrets"),
            },
        )
        .await
        .unwrap();
        let app = router(Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows,
            connection: ConnectionInfo {
                protocol_version: 1,
                address,
                instance: "test-instance-token".into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        Self {
            listener,
            root,
            app,
            application,
            sessions: service,
        }
    }

    /// Replaces what the fixture registry lists.
    fn publish(&self, agents: Value) {
        fs::write(
            self.root.path().join("registry.json"),
            json!({"version": "1.0.0", "agents": agents}).to_string(),
        )
        .unwrap();
    }

    /// One press of Install: the request the owner's button sends.
    async fn install(&self, id: &str, operation: &str) -> (StatusCode, Value) {
        self.call(
            "POST",
            &format!("/v2/agents/{id}/install"),
            Some(json!({"operation_id": operation})),
        )
        .await
    }

    /// One press of Sign in for the fixture agent.
    async fn sign_in(&self, body: Value) -> (StatusCode, Value) {
        self.call("POST", "/v2/agents/fixture-agent/sign-in", Some(body))
            .await
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let address = self.listener.local_addr().unwrap();
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", address.to_string())
            .header("Origin", format!("http://{address}"))
            .header("X-Goblins-Token", "test-instance-token")
            .header("Content-Type", "application/json")
            .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!({"text":String::from_utf8_lossy(&bytes)})),
        )
    }
}

fn fixture_agent(mode: &str) -> Value {
    json!({
        "id": "fixture-agent", "name": "Fixture Agent", "version": "1.0.0",
        "description": "A fixture agent",
        "distribution": {"npx": {"package": "@fixture/fixture-agent@1.0.0", "args": [mode]}}
    })
}

#[tokio::test]
async fn a_sign_in_link_is_served_only_while_its_sign_in_is_pending_and_only_as_https() {
    use tokio::io::{AsyncBufReadExt, BufReader};

    let offered = format!(
        "https://login.example.com/authorize?redirect_uri=http%3A%2F%2Flocalhost%3APORT%2Fdone&state={}",
        uuid::Uuid::new_v4()
    );
    let refused = [
        "file:///etc/passwd",
        "http://login.example.com/device",
        "javascript:alert(1)",
        "https://127.0.0.1:8080/callback",
    ];
    let mut agent = fixture_agent("agent-auth");
    let links: Vec<&str> = refused.iter().copied().chain([offered.as_str()]).collect();
    agent["distribution"]["npx"]["env"] = json!({
        "FAKE_OPEN_LINKS": json!(links).to_string(),
        "FAKE_CALLBACK": "yes",
        "FAKE_SIGN_IN_HOLD": "until-the-test-releases-it"
    });
    let f = Fixture::new(json!([agent])).await;
    f.install("fixture-agent", "press-1").await;
    let home = f
        .root
        .path()
        .join("state")
        .canonicalize()
        .unwrap()
        .join("agents/fixture-agent/home/default");
    let made = std::process::Command::new("mkfifo")
        .arg(home.join("auth-opened"))
        .arg(home.join("auth-release"))
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let (_, before) = f
        .call("GET", "/v2/agents/fixture-agent/sign-in-link", None)
        .await;

    let post = f.call(
        "POST",
        "/v2/agents/fixture-agent/sign-in",
        Some(json!({"operation_id": "press-2", "method_id": "login"})),
    );
    tokio::pin!(post);
    let opened = home.join("auth-opened");
    let mut holding = tokio::task::spawn_blocking(move || fs::read_to_string(opened));
    tokio::select! {
        ended = &mut post => {
            fs::write(home.join("auth-opened"), "").unwrap();
            panic!("the sign-in ended before the agent held it open: {ended:?}");
        }
        held = &mut holding => assert_eq!(held.unwrap().unwrap(), "opened\n"),
    }
    let (_, during) = f
        .call("GET", "/v2/agents/fixture-agent/sign-in-link", None)
        .await;
    let attempt = during["link"]["forward"]["attempt"].clone();
    let port = during["link"]["forward"]["port"].as_u64().unwrap();
    let offered = offered.replace("PORT", &port.to_string());
    assert_eq!(
        f.call(
            "POST",
            "/v2/sign-in-forward",
            Some(json!(uuid::Uuid::new_v4()))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let state = f.root.path().join("state");
    let listener = tokio::net::TcpListener::from_std(f.listener.try_clone().unwrap()).unwrap();
    let engine = listener.local_addr().unwrap();
    let connection = ConnectionInfo {
        protocol_version: 1,
        address: engine,
        instance: uuid::Uuid::new_v4().to_string(),
        pid: std::process::id(),
    };
    goblins_core::controller::write_json(&state.join("connection.json"), &connection).unwrap();
    let app = router(Control {
        app: f.application.clone(),
        sessions: f.sessions.clone(),
        workflows: WorkflowService::open(f.sessions.clone()).await.unwrap(),
        connection,
        stopping: Arc::new(AtomicBool::new(false)),
        ui_dist: None,
    });
    let same_port = format!("127.0.0.1:{port}");
    let instance = uuid::Uuid::new_v4().to_string();
    let conflict = router(Control {
        app: f.application.clone(),
        sessions: f.sessions.clone(),
        workflows: WorkflowService::open(f.sessions.clone()).await.unwrap(),
        connection: ConnectionInfo {
            protocol_version: 1,
            address: same_port.parse().unwrap(),
            instance: instance.clone(),
            pid: std::process::id(),
        },
        stopping: Arc::new(AtomicBool::new(false)),
        ui_dist: None,
    });
    let request = Request::post("/v2/sign-in-forward")
        .header("Host", &same_port)
        .header("Origin", format!("http://{same_port}"))
        .header("X-Goblins-Token", instance)
        .header("Content-Type", "application/json")
        .body(Body::from(attempt.to_string()))
        .unwrap();
    assert_eq!(
        conflict.oneshot(request).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    let serving = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut client = tokio::process::Command::new(env!("CARGO_BIN_EXE_goblinsd"))
        .arg("--state-dir")
        .arg(&state)
        .args([
            "agent",
            "forward-sign-in",
            &engine.to_string(),
            attempt.as_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut output = BufReader::new(client.stdout.take().unwrap());
    let mut announced = String::new();
    output.read_line(&mut announced).await.unwrap();
    let announced: Value = serde_json::from_str(&announced).unwrap();
    assert_eq!(announced["address"], format!("127.0.0.1:{port}"));
    assert_eq!(announced["is_localhost"], true);
    assert!(client.try_wait().unwrap().is_none());
    let release = home.join("auth-release");
    tokio::task::spawn_blocking(move || fs::write(release, "released"))
        .await
        .unwrap()
        .unwrap();
    let (status, signed) = post.await;
    let (_, after) = f
        .call("GET", "/v2/agents/fixture-agent/sign-in-link", None)
        .await;

    assert_eq!(status, StatusCode::OK, "{signed}");
    assert_eq!(signed["sign_in"]["outcome"], "signed_in", "{signed}");
    let opened: Vec<(String, i32)> =
        serde_json::from_slice(&fs::read(home.join("opened.json")).unwrap()).unwrap();
    for (link, code) in &opened {
        assert_eq!(*code == 0, link == &offered, "{link} exited {code}");
    }
    assert_eq!(opened.len(), refused.len() + 1);
    assert_eq!(before["link"], Value::Null);
    assert_eq!(during["link"]["url"], offered);
    assert!(client.wait().await.unwrap().success());
    assert_eq!(output.read_line(&mut String::new()).await.unwrap(), 0);
    serving.abort();
    assert_eq!(
        f.call("POST", "/v2/sign-in-forward", Some(attempt)).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(during["link"]["account_id"], "default");
    assert_eq!(after["link"], Value::Null);
}

#[tokio::test]
async fn each_accounts_sign_in_link_stays_its_own_and_a_second_sign_in_for_it_is_refused() {
    let offered = "https://login.example.com/authorize?redirect_uri=http://localhost:48501";
    let mut agent = fixture_agent("agent-auth");
    agent["distribution"]["npx"]["env"] = json!({"FAKE_OPEN_LINKS": json!([offered]).to_string()});
    let f = Fixture::new(json!([agent])).await;
    f.install("fixture-agent", "press-1").await;
    let (started, terminal) = f
        .sign_in(
            json!({"operation_id": "press-2", "method_id": "terminal-login", "account_id": "work"}),
        )
        .await;
    f.sessions.tick().await.unwrap();
    let runtime: Value =
        serde_json::from_slice(&fs::read(f.root.path().join("runtime.json")).unwrap()).unwrap();
    let descriptor = PathBuf::from(runtime["terminals"][0]["argv"][2].as_str().unwrap());
    let login = goblins_core::agents::login_command(&descriptor)
        .await
        .unwrap()
        .output()
        .unwrap();
    let (_, handed) = f
        .call("GET", "/v2/agents/fixture-agent/sign-in-link", None)
        .await;

    let (again, refused) = f
        .sign_in(json!({"operation_id": "press-3", "method_id": "login", "account_id": "work"}))
        .await;
    let (first, signed) = f
        .sign_in(json!({"operation_id": "press-4", "method_id": "login"}))
        .await;
    let (_, kept) = f
        .call("GET", "/v2/agents/fixture-agent/sign-in-link", None)
        .await;

    assert_eq!(started, StatusCode::OK, "{terminal}");
    assert!(
        login.status.success(),
        "{}",
        String::from_utf8_lossy(&login.stderr)
    );
    let work_link = format!("{offered}/work");
    assert_eq!(handed["link"]["url"], work_link, "{handed}");
    assert_eq!(handed["link"]["account_id"], "work");
    assert!(handed["link"].get("forward").is_none());
    assert_eq!(again, StatusCode::CONFLICT, "{refused}");
    assert_eq!(first, StatusCode::OK, "{signed}");
    assert_eq!(signed["sign_in"]["outcome"], "signed_in");
    assert_eq!(kept["link"]["url"], work_link, "{kept}");
    assert_eq!(kept["link"]["account_id"], "work");
}

#[tokio::test]
async fn one_request_installs_an_agent_from_the_registry_and_reports_it() {
    let f = Fixture::new(json!([fixture_agent("agent-ready")])).await;

    let (status, installed) = f.install("fixture-agent", "press-1").await;

    assert_eq!(status, StatusCode::OK, "{installed}");
    assert_eq!(installed["agent"]["id"], "fixture-agent");
    assert_eq!(installed["agent"]["version"], "1.0.0");
    let (status, shown) = f.call("GET", "/v2/agents/fixture-agent", None).await;
    assert_eq!(status, StatusCode::OK, "{shown}");
    assert_eq!(shown["agent"]["version"], "1.0.0");
    assert_eq!(shown["installs"][0]["state"], "installed");
    let program = shown["installs"][0]["program"].as_str().unwrap();
    let state = f.root.path().join("state").canonicalize().unwrap();
    assert!(Path::new(program).starts_with(state.join("agents/fixture-agent/1.0.0")));
    let (_, catalog) = f.call("GET", "/v2/catalog", None).await;
    assert!(
        catalog["document"]["harnesses"]
            .as_array()
            .unwrap()
            .iter()
            .any(|profile| profile["id"] == "fixture-agent" && profile["executable"] == program)
    );
}

#[tokio::test]
async fn an_installed_agent_shows_what_a_probe_found_and_can_be_probed_again() {
    let f = Fixture::new(json!([fixture_agent("agent-ready")])).await;
    let (_, installed) = f.install("fixture-agent", "press-1").await;

    let (status, probed) = f.call("POST", "/v2/agents/fixture-agent/probe", None).await;
    let (_, shown) = f.call("GET", "/v2/agents/fixture-agent", None).await;

    assert_eq!(installed["agent"]["state"], "ready");
    assert_eq!(status, StatusCode::OK, "{probed}");
    assert_eq!(probed["agent"]["state"], "ready");
    assert_eq!(probed["agent"]["reason"], Value::Null);
    let report = &shown["installs"][0]["report"];
    assert_eq!(report["protocol_version"], 1);
    assert_eq!(report["sign_in_methods"][1]["kind"], "terminal");
    assert_eq!(
        report["sign_in_methods"][1]["environment_names"],
        json!(["FAKE_LOGIN_HINT"])
    );
    assert_eq!(report["config_options"][0]["category"], "model");
    assert!(!shown.to_string().contains("private-hint-value"));
    let (_, catalog) = f.call("GET", "/v2/catalog", None).await;
    assert_eq!(catalog["agents"]["fixture-agent"]["ready"], true);
}

#[tokio::test]
async fn an_agent_that_was_never_installed_cannot_be_probed() {
    let f = Fixture::new(json!([fixture_agent("agent-ready")])).await;

    let (status, body) = f.call("POST", "/v2/agents/fixture-agent/probe", None).await;

    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

#[tokio::test]
async fn an_agent_is_signed_in_through_the_method_it_advertises() {
    let f = Fixture::new(json!([fixture_agent("agent-auth")])).await;
    let (_, installed) = f.install("fixture-agent", "press-1").await;

    let (_, asked) = f.sign_in(json!({"operation_id": "press-2"})).await;
    let (status, signed) = f
        .sign_in(json!({"operation_id": "press-3", "method_id": "login"}))
        .await;

    assert_eq!(installed["agent"]["state"], "needs_sign_in");
    assert_eq!(asked["sign_in"]["outcome"], "choose_method");
    assert_eq!(asked["methods"].as_array().unwrap().len(), 2);
    assert_eq!(asked["methods"][1]["kind"], "terminal");
    assert_eq!(status, StatusCode::OK, "{signed}");
    assert_eq!(signed["sign_in"]["outcome"], "signed_in");
    assert_eq!(signed["sign_in"]["session_id"], Value::Null);
    assert_eq!(signed["agent"]["state"], "ready");
}

#[tokio::test]
async fn a_signed_out_agent_waits_as_one_sign_in_card_until_it_signs_in() {
    let f = Fixture::new(json!([fixture_agent("agent-auth")])).await;
    f.install("fixture-agent", "press-1").await;

    let (status, waiting) = f.call("GET", "/v2/cards", None).await;
    let (_, again) = f.call("GET", "/v2/cards", None).await;
    f.sign_in(json!({"operation_id": "press-2", "method_id": "login"}))
        .await;
    let (_, signed_in) = f.call("GET", "/v2/cards", None).await;
    let (refused, _) = f.call("POST", "/v2/cards", Some(json!({}))).await;

    assert_eq!(status, StatusCode::OK, "{waiting}");
    let cards = waiting["cards"].as_array().unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["kind"], "sign_in");
    assert_eq!(cards[0]["id"], "sign-in-fixture-agent-default");
    assert_eq!(cards[0]["agent_id"], "fixture-agent");
    assert_eq!(cards[0]["agent_name"], "Fixture Agent");
    assert_eq!(cards[0]["account"], "default");
    assert!(
        cards[0]["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("Run the fixture login first")),
        "{waiting}"
    );
    assert_eq!(again, waiting);
    assert_eq!(signed_in, json!({"cards": []}));
    assert_eq!(refused, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn a_terminal_sign_in_returns_the_session_a_tile_can_show() {
    let f = Fixture::new(json!([fixture_agent("agent-auth")])).await;
    f.install("fixture-agent", "press-1").await;

    let (status, started) = f
        .sign_in(json!({"operation_id": "press-2", "method_id": "terminal-login"}))
        .await;

    assert_eq!(status, StatusCode::OK, "{started}");
    assert_eq!(started["sign_in"]["outcome"], "terminal_started");
    let session = started["sign_in"]["session_id"].as_str().unwrap();
    assert_eq!(started["agent"]["sign_in"]["session_id"], session);
    let (shown, record) = f
        .call("GET", &format!("/v2/sessions/{session}"), None)
        .await;
    assert_eq!(shown, StatusCode::OK, "{record}");
    assert!(!started.to_string().contains("private-hint-value"));
}

#[tokio::test]
async fn a_sign_in_the_engine_cannot_perform_is_refused() {
    let f = Fixture::new(json!([fixture_agent("agent-auth")])).await;
    f.install("fixture-agent", "press-1").await;

    let (unknown_method, _) = f
        .sign_in(json!({"operation_id": "press-2", "method_id": "made-up"}))
        .await;
    let (account, body) = f
        .sign_in(json!({"operation_id": "press-3", "method_id": "login", "account_id": "../work"}))
        .await;
    let (unknown_agent, _) = f
        .call(
            "POST",
            "/v2/agents/nobody/sign-in",
            Some(json!({"operation_id": "press-4", "method_id": "login"})),
        )
        .await;

    assert_eq!(unknown_method, StatusCode::BAD_REQUEST);
    assert_eq!(account, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(unknown_agent, StatusCode::NOT_FOUND);
    let (_, shown) = f.call("GET", "/v2/agents/fixture-agent", None).await;
    assert_eq!(shown["agent"]["state"], "needs_sign_in");
    let homes = f
        .root
        .path()
        .join("state")
        .canonicalize()
        .unwrap()
        .join("agents/fixture-agent/home");
    let made: Vec<_> = fs::read_dir(homes)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(made, ["default"]);
}

#[tokio::test]
async fn a_second_account_is_signed_in_by_naming_it_and_keeps_to_its_own_home() {
    let f = Fixture::new(json!([fixture_agent("agent-auth")])).await;
    f.install("fixture-agent", "press-1").await;
    f.sign_in(json!({"operation_id": "press-2", "method_id": "login"}))
        .await;

    let (status, signed) = f
        .sign_in(json!({"operation_id": "press-3", "method_id": "login", "account_id": "work"}))
        .await;

    assert_eq!(status, StatusCode::OK, "{signed}");
    assert_eq!(signed["sign_in"]["outcome"], "signed_in");
    assert_eq!(
        signed["account"],
        json!({"id": "work", "state": "signed_in"})
    );
    assert_eq!(signed["agent"]["state"], "ready");
    let homes = f
        .root
        .path()
        .join("state")
        .canonicalize()
        .unwrap()
        .join("agents/fixture-agent/home");
    for account in ["default", "work"] {
        assert_eq!(
            fs::read_to_string(homes.join(account).join("signed-in")).unwrap(),
            "agent"
        );
        let launches = fs::read_to_string(homes.join(account).join("launches.jsonl")).unwrap();
        assert!(launches.lines().all(|line| {
            serde_json::from_str::<Value>(line).unwrap()["home"] == json!(homes.join(account))
        }));
    }
}

#[tokio::test]
async fn an_agent_that_cannot_start_shows_why_in_its_state_and_its_journal() {
    let f = Fixture::new(json!([fixture_agent("agent-crash")])).await;

    let (status, installed) = f.install("fixture-agent", "press-1").await;
    let (_, shown) = f.call("GET", "/v2/agents/fixture-agent", None).await;

    assert_eq!(status, StatusCode::OK, "{installed}");
    assert_eq!(installed["agent"]["state"], "failed");
    assert_eq!(installed["agent"]["reason"]["category"], "crashed");
    let failures: Vec<&Value> = shown["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "agent.failure")
        .collect();
    assert_eq!(failures.len(), 1, "{shown}");
    assert_eq!(failures[0]["data"]["source"], "probe");
    assert!(
        failures[0]["data"]["message"]
            .as_str()
            .unwrap()
            .contains("its runtime is missing")
    );
}

#[tokio::test]
async fn a_chat_that_names_no_agent_runs_on_the_ready_installed_one() {
    let f = Fixture::new(json!([fixture_agent("agent-ready")])).await;
    f.install("fixture-agent", "press-1").await;
    let project = f.root.path().join("project");
    fs::create_dir(&project).unwrap();
    f.call(
        "POST",
        "/v2/projects",
        Some(json!({"id": "project", "name": "Project", "cwd": project})),
    )
    .await;

    let request = serde_json::from_value(json!({"id": "chat-1", "project_id": "project"})).unwrap();
    let resolved = f.application.resolve_chat(request).await.unwrap();

    let folder = f
        .root
        .path()
        .join("state")
        .canonicalize()
        .unwrap()
        .join("agents/fixture-agent/1.0.0");
    assert_eq!(resolved.kind, goblins_core::harness::HarnessKind::Acp);
    assert!(resolved.executable.starts_with(&folder));
    assert_eq!(resolved.options.acp_arguments, ["agent-ready"]);
}

#[test]
fn a_chat_or_task_request_cannot_name_mounts() {
    for named in ["runtime_readonly_paths", "credential_mounts"] {
        let sandbox = json!({"mode": "project_readonly", named: []});

        let chat = serde_json::from_value::<goblinsd::application::CreateChat>(
            json!({"id": "chat-1", "project_id": "project", "sandbox": sandbox}),
        );
        let task =
            serde_json::from_value::<goblinsd::application::TaskAgent>(json!({"sandbox": sandbox}));

        assert!(
            chat.unwrap_err().to_string().contains("unknown field"),
            "{named}"
        );
        assert!(
            task.unwrap_err().to_string().contains("unknown field"),
            "{named}"
        );
    }
}

#[tokio::test]
async fn a_chat_that_names_no_agent_is_refused_while_none_is_ready() {
    let f = Fixture::new(json!([fixture_agent("agent-auth")])).await;
    f.install("fixture-agent", "press-1").await;
    let project = f.root.path().join("project");
    fs::create_dir(&project).unwrap();
    f.call(
        "POST",
        "/v2/projects",
        Some(json!({"id": "project", "name": "Project", "cwd": project})),
    )
    .await;

    let (status, body) = f
        .call(
            "POST",
            "/v2/chats",
            Some(json!({"id": "chat-1", "project_id": "project"})),
        )
        .await;

    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
}

#[tokio::test]
async fn one_read_lists_installed_agents_and_the_ones_on_offer() {
    let mut offered = fixture_agent("agent-ready");
    offered["icon"] = json!("https://cdn.fixture.invalid/fixture-agent.svg");
    let f = Fixture::new(json!([
        offered,
        {"id": "python-agent", "name": "Python Agent", "version": "3.0.0",
         "distribution": {"uvx": {"package": "python-agent==3.0.0"}}}
    ]))
    .await;
    f.install("fixture-agent", "press-1").await;

    let (status, listed) = f.call("GET", "/v2/agents", None).await;

    assert_eq!(status, StatusCode::OK, "{listed}");
    let agent = &listed["agents"][0];
    assert_eq!(agent["id"], "fixture-agent");
    assert_eq!(agent["name"], "Fixture Agent");
    assert_eq!(agent["state"], "ready");
    assert_eq!(agent["version"], "1.0.0");
    assert_eq!(agent["offered_version"], "1.0.0");
    assert_eq!(agent["update_available"], false);
    assert!(
        !listed.to_string().contains("cdn.fixture.invalid"),
        "{listed}"
    );
    assert_eq!(agent["reason"], Value::Null);
    assert_eq!(agent["report"]["sign_in_methods"][0]["id"], "login");
    assert_eq!(listed["agents"].as_array().unwrap().len(), 1);
    let available = &listed["available"][0];
    assert_eq!(available["id"], "python-agent");
    assert_eq!(available["state"], "not_installed");
    assert_eq!(available["installable"], false);
    assert!(
        available["unavailable_reason"]
            .as_str()
            .unwrap()
            .contains("uvx")
    );
    assert_eq!(listed["registry"]["source"], "live");
}

#[tokio::test]
async fn an_agents_models_are_what_it_reported_at_session_setup() {
    let f = Fixture::new(json!([fixture_agent("agent-ready")])).await;
    f.install("fixture-agent", "press-1").await;

    let (status, models) = f.call("GET", "/v2/agents/fixture-agent/models", None).await;
    let (unknown, _) = f.call("GET", "/v2/agents/nobody/models", None).await;

    assert_eq!(status, StatusCode::OK, "{models}");
    assert_eq!(
        models["models"],
        json!([{"id": "preset", "name": "preset"}, {"id": "chosen", "name": "chosen"}])
    );
    assert_eq!(models["efforts"][1], json!({"id": "high", "name": "high"}));
    assert_eq!(models["modes"], json!([]));
    assert_eq!(models["selected"]["model"], "preset");
    assert_eq!(models["version"], "1.0.0");
    assert_eq!(unknown, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn each_account_lists_what_it_was_offered_and_an_account_of_another_agent_is_not_found() {
    let f = Fixture::new(json!([fixture_agent("agent-auth")])).await;
    f.install("fixture-agent", "press-1").await;
    f.sign_in(json!({"operation_id": "press-2", "method_id": "login"}))
        .await;
    f.sign_in(json!({"operation_id": "press-3", "method_id": "login", "account_id": "work"}))
        .await;
    let models = |account: &str| format!("/v2/agents/fixture-agent/accounts/{account}/models");

    let (_, listed) = f.call("GET", "/v2/accounts", None).await;
    let (status, first) = f.call("GET", &models("fixture-agent.default"), None).await;
    let (named_status, named) = f.call("GET", &models("fixture-agent.work"), None).await;
    let (unknown, _) = f.call("GET", &models("fixture-agent.home"), None).await;
    let (elsewhere, _) = f
        .call(
            "GET",
            "/v2/agents/nobody/accounts/fixture-agent.default/models",
            None,
        )
        .await;

    let ids: Vec<_> = listed["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|account| account["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["fixture-agent.default", "fixture-agent.work"]);
    assert_eq!(status, StatusCode::OK, "{first}");
    assert_eq!(named_status, StatusCode::OK, "{named}");
    for (account, offered) in [
        ("fixture-agent.default", &first),
        ("fixture-agent.work", &named),
    ] {
        assert_eq!(offered["account_id"], account);
        assert_eq!(
            offered["models"],
            json!([{"id": "preset", "name": "preset"}, {"id": "chosen", "name": "chosen"}])
        );
        assert_eq!(offered["efforts"][1], json!({"id": "high", "name": "high"}));
        assert_eq!(offered["modes"], json!([]));
        assert!(offered.get("price_list").is_none(), "{offered}");
    }
    assert_eq!(unknown, StatusCode::NOT_FOUND);
    assert_eq!(elsewhere, StatusCode::NOT_FOUND);
}

#[test]
fn an_offered_model_is_priced_from_its_providers_dated_catalog_and_an_unlisted_one_is_not() {
    let catalog = ModelCatalog::parse(
        r#"{"listed":{"id":"listed","name":"Listed","api":"https://listed.test/v1","currency":"USD","price_source":"The public list","models":[
            {"id":"preset","name":"Preset","protocol":"system_one","input_price":0.5,"output_price":2.0,"context_tokens":200000,"tool_call":true,"structured_output":false,"open_weights":false,"dated_ms":1700},
            {"id":"sized","name":"Sized","protocol":"system_one","context_tokens":64000,"tool_call":true,"structured_output":false,"open_weights":false,"dated_ms":1600}
        ]},
        "undated":{"id":"undated","name":"Undated","api":"https://undated.test/v1","currency":"USD","models":[
            {"id":"preset","name":"Preset","protocol":"system_one","input_price":0.5,"output_price":2.0,"tool_call":true,"structured_output":false,"open_weights":false,"dated_ms":1700}
        ]}}"#,
    )
    .unwrap();
    let choice = |id: &str| ReportedChoice {
        id: id.into(),
        name: id.into(),
    };
    let offered = AgentModels {
        agent_id: "fixture-agent".into(),
        version: "1.0.0".into(),
        models: vec![choice("preset"), choice("sized"), choice("other")],
        modes: Vec::new(),
        efforts: vec![choice("high")],
        selected: SelectedOptions::default(),
        reported_at_ms: Some(5),
    };
    let shown = |provider: &str| {
        serde_json::to_value(priced(
            offered.clone(),
            "fixture-agent.key.listed",
            provider,
            &catalog,
        ))
        .unwrap()
    };

    let listed = shown("listed");
    let undated = shown("undated");
    let unknown = shown("fixture-agent");

    assert_eq!(
        listed["models"],
        json!([
            {"id": "preset", "name": "preset", "context_tokens": 200000, "input_price": 0.5, "output_price": 2.0},
            {"id": "sized", "name": "sized", "context_tokens": 64000},
            {"id": "other", "name": "other"}
        ])
    );
    assert_eq!(
        listed["price_list"],
        json!({"source": "The public list", "dated_ms": 1700, "currency": "USD"})
    );
    assert_eq!(listed["efforts"], json!([{"id": "high", "name": "high"}]));
    assert_eq!(
        undated["models"][0],
        json!({"id": "preset", "name": "preset"})
    );
    assert!(undated.get("price_list").is_none(), "{undated}");
    assert_eq!(
        unknown["models"][1],
        json!({"id": "sized", "name": "sized"})
    );
    assert!(unknown.get("price_list").is_none(), "{unknown}");
}

#[tokio::test]
async fn the_setup_status_names_each_dependency_the_ceo_and_the_projects() {
    let f = Fixture::new(json!([])).await;
    let project = f.root.path().join("project");
    fs::create_dir(&project).unwrap();

    let (status, before) = f.call("GET", "/v2/setup", None).await;
    f.call(
        "POST",
        "/v2/projects",
        Some(json!({"id": "project", "name": "Project", "cwd": project})),
    )
    .await;
    let (_, after) = f.call("GET", "/v2/setup", None).await;

    assert_eq!(status, StatusCode::OK, "{before}");
    let dependencies = before["dependencies"].as_array().unwrap();
    let ids: Vec<_> = dependencies
        .iter()
        .map(|dependency| dependency["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "git",
            "node",
            "npm",
            "uv",
            "bubblewrap",
            "xvfb",
            "pasta",
            "herdr_core",
            "browser",
            "keyring"
        ]
    );
    for dependency in dependencies {
        assert!(dependency["found"].is_boolean(), "{dependency}");
        assert!(dependency["name"].is_string(), "{dependency}");
        // A missing program has no version; a found one may or may not print one.
        if dependency["found"] == false {
            assert_eq!(dependency["version"], Value::Null, "{dependency}");
        }
    }
    let herdr = &dependencies[7];
    assert_eq!(herdr["found"], true);
    assert_eq!(herdr["version"], "0.1.23");
    assert_eq!(before["ceo"]["assigned"], false);
    assert_eq!(before["projects"]["registered"], 0);
    assert_eq!(after["projects"]["registered"], 1);
}

#[tokio::test]
async fn the_agent_and_setup_reads_need_the_owner_token() {
    let f = Fixture::new(json!([])).await;

    for path in ["/v2/agents", "/v2/setup", "/v2/agents/fixture-agent/models"] {
        let request = Request::builder()
            .uri(path)
            .header("Host", f.listener.local_addr().unwrap().to_string())
            .body(Body::empty())
            .unwrap();
        let response = f.app.clone().oneshot(request).await.unwrap();

        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
    }
}

#[tokio::test]
async fn an_update_switches_to_the_newer_version_or_keeps_the_old_one_and_says_why() {
    let f = Fixture::new(json!([fixture_agent("agent-ready")])).await;
    f.install("fixture-agent", "press-1").await;
    let newer = |mode: &str, version: &str| {
        let mut agent = fixture_agent(mode);
        agent["version"] = json!(version);
        agent["distribution"]["npx"]["package"] =
            json!(format!("@fixture/fixture-agent@{version}"));
        json!([agent])
    };
    let update = |operation: &'static str| {
        f.call(
            "POST",
            "/v2/agents/fixture-agent/update",
            Some(json!({"operation_id": operation})),
        )
    };

    f.publish(newer("agent-crash", "1.1.0"));
    let (refused_status, refused) = update("press-2").await;
    f.publish(newer("agent-ready", "1.2.0"));
    let (_, offered) = f.call("GET", "/v2/agents", None).await;
    let (status, switched) = update("press-3").await;

    assert_eq!(refused_status, StatusCode::OK, "{refused}");
    assert_eq!(refused["agent"]["version"], "1.0.0");
    assert_eq!(refused["agent"]["state"], "ready");
    assert_eq!(refused["agent"]["update"]["outcome"], "rolled_back");
    assert_eq!(refused["agent"]["update"]["reason"]["category"], "crashed");
    assert_eq!(offered["agents"][0]["update_available"], true);
    assert_eq!(offered["agents"][0]["offered_version"], "1.2.0");
    assert_eq!(status, StatusCode::OK, "{switched}");
    assert_eq!(switched["agent"]["version"], "1.2.0");
    assert_eq!(switched["agent"]["previous_version"], "1.0.0");
    assert_eq!(switched["agent"]["update"]["outcome"], "switched");
}

#[tokio::test]
async fn an_update_of_an_agent_that_is_not_installed_is_refused() {
    let f = Fixture::new(json!([fixture_agent("agent-ready")])).await;

    let (missing, body) = f
        .call(
            "POST",
            "/v2/agents/fixture-agent/update",
            Some(json!({"operation_id": "press-1"})),
        )
        .await;
    let (unkeyed, _) = f
        .call("POST", "/v2/agents/fixture-agent/update", Some(json!({})))
        .await;

    assert_eq!(missing, StatusCode::NOT_FOUND, "{body}");
    assert!(unkeyed.is_client_error());
}

#[tokio::test]
async fn an_agent_that_cannot_be_installed_is_refused_with_a_plain_status() {
    let f = Fixture::new(json!([{
        "id": "python-agent", "name": "Python Agent", "version": "3.0.0",
        "distribution": {"uvx": {"package": "python-agent==3.0.0"}}
    }]))
    .await;

    let (missing, _) = f.install("nobody", "press-1").await;
    let (unsupported, body) = f.install("python-agent", "press-2").await;
    let (replayed, again) = f.install("python-agent", "press-2").await;
    let (reused, _) = f.install("python-agent", "press-1").await;
    let (unkeyed, _) = f
        .call("POST", "/v2/agents/python-agent/install", Some(json!({})))
        .await;
    let (unknown, _) = f.call("GET", "/v2/agents/nobody", None).await;

    assert_eq!(missing, StatusCode::NOT_FOUND);
    assert_eq!(unsupported, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert!(body["error"].as_str().unwrap().contains("uvx"));
    assert_eq!((replayed, &again), (unsupported, &body));
    assert_eq!(reused, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(unkeyed.is_client_error());
    assert_eq!(unknown, StatusCode::NOT_FOUND);
}

fn asking_agent(asked: Value) -> Value {
    let mut agent = fixture_agent("agent-auth-ask");
    agent["distribution"]["npx"]["env"] =
        json!({"FAKE_ELICIT": asked.to_string(), "FAKE_CALLBACK": "yes"});
    agent
}

fn files_holding(folder: &Path, text: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            found.extend(files_holding(&path, text));
        } else if fs::read(&path).is_ok_and(|bytes| {
            bytes
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        }) {
            found.push(path);
        }
    }
    found
}

impl Fixture {
    async fn waiting_for_answer(
        &self,
        operation: &str,
    ) -> (Value, impl Future<Output = (StatusCode, Value)> + '_) {
        let mut press =
            Box::pin(self.sign_in(json!({"operation_id": operation, "method_id": "login"})));
        let card = loop {
            tokio::select! {
                ended = &mut press => panic!("the sign-in ended before it asked: {ended:?}"),
                () = tokio::task::yield_now() => {}
            }
            let (_, listed) = self.call("GET", "/v2/cards", None).await;
            let asked = listed["cards"]
                .as_array()
                .unwrap()
                .iter()
                .find(|card| card["kind"] == "elicitation");
            if let Some(card) = asked {
                break card.clone();
            }
        };
        (card, press)
    }

    async fn sign_in_answering(&self, operation: &str, answer: Value) -> (Value, Value) {
        let (card, press) = self.waiting_for_answer(operation).await;
        let forward = card["ask"]["forward"]["attempt"].as_str().map(|id| {
            self.application
                .agents
                .sign_in_forward(id.parse().unwrap())
                .unwrap()
        });
        let path = format!("/v2/cards/{}/answer", card["id"].as_str().unwrap());
        let (status, answered) = self.call("POST", &path, Some(answer)).await;
        assert_eq!(status, StatusCode::OK, "{answered}");
        let (status, signed) = press.await;
        assert_eq!(status, StatusCode::OK, "{signed}");
        if let Some((_, ended)) = forward {
            assert!(ended.is_cancelled());
        }
        (card, signed["sign_in"].clone())
    }

    fn agent_notes(&self, name: &str) -> Vec<Value> {
        let notes = self
            .root
            .path()
            .join("state/agents/fixture-agent/home/default")
            .join(name);
        fs::read_to_string(notes)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

#[tokio::test]
async fn a_code_the_agent_asks_for_waits_as_a_card_and_goes_only_to_it() {
    let f = Fixture::new(json!([asking_agent(json!({
        "mode": "form",
        "message": "Enter the code from your browser",
        "requestedSchema": {"type": "object", "properties": {"code": {"type": "string", "title": "Sign-in code"}}, "required": ["code"]}
    }))]))
    .await;
    f.install("fixture-agent", "press-1").await;
    let refused_code = format!("no-{}", uuid::Uuid::new_v4().simple());
    let taken_code = format!("ok-{}", uuid::Uuid::new_v4().simple());

    let (card, cancelled) = f
        .sign_in_answering("press-2", json!({"action": "cancel"}))
        .await;
    let (_, declined) = f
        .sign_in_answering("press-3", json!({"action": "decline"}))
        .await;
    let (_, refused) = f
        .sign_in_answering(
            "press-4",
            json!({"action": "accept", "value": refused_code}),
        )
        .await;
    let (_, signed) = f
        .sign_in_answering("press-5", json!({"action": "accept", "value": taken_code}))
        .await;
    let (_, listed) = f.call("GET", "/v2/cards", None).await;

    assert_eq!(card["agent_id"], "fixture-agent");
    assert_eq!(card["agent_name"], "Fixture Agent");
    assert_eq!(card["message"], "Enter the code from your browser");
    assert_eq!(
        card["ask"],
        json!({"kind": "field", "title": "Sign-in code", "receives": "Fixture Agent receives what you type"})
    );
    for outcome in [&cancelled, &declined, &refused] {
        assert_eq!(outcome["outcome"], "not_signed_in", "{outcome}");
    }
    assert_eq!(signed["outcome"], "signed_in", "{signed}");
    assert_eq!(
        f.agent_notes("answers.jsonl"),
        ["cancel", "decline", "accept", "accept"]
    );
    assert_eq!(listed["cards"], json!([]));
    for code in [&refused_code, &taken_code] {
        assert!(!refused.to_string().contains(code.as_str()), "{refused}");
        assert_eq!(files_holding(f.root.path(), code), Vec::<PathBuf>::new());
    }
    let advertised = f.agent_notes("elicitation.jsonl");
    assert_eq!(
        advertised.first(),
        Some(&Value::Null),
        "a probe takes no questions"
    );
    let asked_for: Vec<&Value> = advertised.iter().filter(|said| !said.is_null()).collect();
    assert_eq!(
        asked_for,
        [&json!({"form": {}, "url": {}}); 4],
        "only while signing in"
    );
}

#[tokio::test]
async fn an_address_the_agent_asks_to_open_is_shown_with_its_host_and_only_over_https() {
    let asking = |url: &str| {
        asking_agent(json!({
            "mode": "url", "elicitationId": "device", "url": url, "message": "Approve the device"
        }))
    };
    let f = Fixture::new(json!([asking("https://login.example.com/device?user=1")])).await;
    f.install("fixture-agent", "press-1").await;
    let plain = Fixture::new(json!([asking("http://login.example.com/device")])).await;
    plain.install("fixture-agent", "press-1").await;

    let (card, signed) = f
        .sign_in_answering("press-2", json!({"action": "accept"}))
        .await;
    let (status, unshown) = plain
        .sign_in(json!({"operation_id": "press-2", "method_id": "login"}))
        .await;

    assert_eq!(
        card["ask"],
        json!({"kind": "address", "url": "https://login.example.com/device?user=1", "host": "login.example.com"})
    );
    assert_eq!(signed["outcome"], "signed_in", "{signed}");
    assert_eq!(status, StatusCode::OK, "{unshown}");
    assert_eq!(unshown["sign_in"]["outcome"], "not_signed_in", "{unshown}");
    assert_eq!(plain.agent_notes("answers.jsonl"), ["error"]);
}

#[tokio::test]
async fn hosted_redirects_are_offered_by_both_sign_in_sources_without_forwarding() {
    let link = "https://login.example.com/authorize?redirect_uri=https://console.example.com/oauth/callback";
    let mut agent = asking_agent(json!({
        "mode": "url", "elicitationId": "login", "message": "Sign in", "url": link
    }));
    agent["distribution"]["npx"]["env"]["FAKE_OPEN_LINKS"] = json!(json!([link]).to_string());
    let f = Fixture::new(json!([agent])).await;
    f.install("fixture-agent", "press-1").await;
    let (card, _press) = f.waiting_for_answer("press-2").await;
    let (status, polled) = f
        .call("GET", "/v2/agents/fixture-agent/sign-in-link", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(polled["link"]["url"], link);
    assert!(polled["link"].get("forward").is_none());
    assert_eq!(card["ask"]["url"], link);
    assert!(card["ask"].get("forward").is_none());
}

#[tokio::test]
async fn a_headless_attempt_cannot_open_a_windows_forward() {
    let agent = asking_agent(json!({
        "mode": "url", "elicitationId": "login", "message": "Sign in",
        "url": "https://login.example.com/authorize?redirect_uri=http://localhost:PORT/done"
    }));
    let f = Fixture::on_host(
        json!([agent]),
        goblins_core::agents::SignInHost::Headless("engine.example".into()),
    )
    .await;
    f.install("fixture-agent", "press-1").await;
    let (card, _press) = f.waiting_for_answer("press-2").await;
    let (status, _) = f
        .call(
            "POST",
            "/v2/sign-in-forward",
            Some(card["ask"]["forward"]["attempt"].clone()),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(card["ask"]["forward"]["is_wsl"], false);
    assert_eq!(card["ask"]["forward"]["is_blocked"], false);
}

#[tokio::test]
async fn the_engine_port_stays_blocked_even_when_the_agent_owns_its_ipv6_listener() {
    for is_engine_port in [false, true] {
        let f = Fixture::on_host(
            json!([]),
            goblins_core::agents::SignInHost::Headless("engine.example".into()),
        )
        .await;
        let port = if is_engine_port {
            f.listener.local_addr().unwrap().port()
        } else {
            0
        };
        let mut agent = asking_agent(json!({
            "mode":"url","elicitationId":"login","message":"Sign in",
            "url":"https://login.example.com/authorize?redirect_uri=http://[::1]:PORT/done"
        }));
        agent["distribution"]["npx"]["env"]["FAKE_IPV6_PORT"] = json!(port.to_string());
        f.publish(json!([agent]));
        f.install("fixture-agent", "press-1").await;
        let (card, _press) = f.waiting_for_answer("press-2").await;
        let forward = &card["ask"]["forward"];
        assert_eq!(forward["loopback"], "::1");
        assert_eq!(forward["is_blocked"], is_engine_port);
        if is_engine_port {
            assert_eq!(forward["port"], port);
        }
    }
}

#[tokio::test]
async fn a_second_loopback_link_keeps_the_address_card_lease_alive() {
    let mut agent = asking_agent(json!({
        "mode":"url","elicitationId":"login","message":"Sign in",
        "url":format!("https://login.example.com/authorize?redirect_uri=http://localhost:PORT/card&state={}",uuid::Uuid::new_v4())
    }));
    let browser = format!(
        "https://login.example.com/authorize?redirect_uri=http://localhost:SECOND/browser&state={}",
        uuid::Uuid::new_v4()
    );
    agent["distribution"]["npx"]["env"]["FAKE_OPEN_LINKS"] = json!(json!([browser]).to_string());
    let f = Fixture::new(json!([agent])).await;
    f.install("fixture-agent", "press-1").await;
    let (card, press) = f.waiting_for_answer("press-2").await;
    let lease = |forward: &Value| {
        f.application
            .agents
            .sign_in_forward(forward["attempt"].as_str().unwrap().parse().unwrap())
            .unwrap()
            .1
    };
    let card_lease = lease(&card["ask"]["forward"]);
    let (_, polled) = f
        .call("GET", "/v2/agents/fixture-agent/sign-in-link", None)
        .await;
    let browser_lease = lease(&polled["link"]["forward"]);
    assert_ne!(
        polled["link"]["forward"]["port"],
        card["ask"]["forward"]["port"]
    );
    assert!(!card_lease.is_cancelled());
    assert!(!browser_lease.is_cancelled());
    let path = format!("/v2/cards/{}/answer", card["id"].as_str().unwrap());
    f.call("POST", &path, Some(json!({"action":"cancel"})))
        .await;
    assert_eq!(press.await.0, StatusCode::OK);
    assert!(card_lease.is_cancelled());
    assert!(browser_lease.is_cancelled());
}

#[tokio::test]
async fn a_device_poll_keeps_the_agent_address_live_but_an_unrelated_listener_gets_no_lease() {
    let other = tokio::net::TcpListener::bind("0.0.0.0:0").await.unwrap();
    for (port, blocked) in [
        ("PORT".into(), false),
        (other.local_addr().unwrap().port().to_string(), true),
    ] {
        let mut agent = asking_agent(json!({
            "mode":"url","elicitationId":"login","message":"Sign in",
            "url":format!("https://login.example.com/authorize?redirect_uri=http://localhost:{port}/done&state={}",uuid::Uuid::new_v4())
        }));
        let device = "https://login.example.com/device";
        agent["distribution"]["npx"]["env"]["FAKE_OPEN_LINKS"] = json!(json!([device]).to_string());
        let f = Fixture::new(json!([agent])).await;
        f.install("fixture-agent", "press-1").await;
        let (card, _press) = f.waiting_for_answer("press-2").await;
        let forward = &card["ask"]["forward"];
        assert_eq!(forward["is_blocked"], blocked);
        let (_, polled) = f
            .call("GET", "/v2/agents/fixture-agent/sign-in-link", None)
            .await;
        assert_eq!(polled["link"]["url"], device);
        assert!(polled["link"].get("forward").is_none());
        let attempt = forward["attempt"].as_str().unwrap().parse().unwrap();
        assert_eq!(
            f.application.agents.sign_in_forward(attempt).is_err(),
            blocked
        );
    }
}

#[tokio::test]
async fn cancelled_and_declined_agent_addresses_revoke_the_forward_without_signing_in() {
    for action in ["cancel", "decline"] {
        let f = Fixture::new(json!([asking_agent(json!({
            "mode": "url", "elicitationId": "login", "message": "Sign in",
            "url": format!("https://login.example.com/authorize?redirect_uri=http://localhost:PORT/done&state={}", uuid::Uuid::new_v4())
        }))]))
        .await;
        f.install("fixture-agent", "press-1").await;
        let (card, signed) = f
            .sign_in_answering("press-2", json!({"action":action}))
            .await;
        let forward = &card["ask"]["forward"];
        assert!(forward["port"].as_u64().unwrap() >= 1024);
        assert_eq!(signed["outcome"], "not_signed_in");
        assert_eq!(
            f.call(
                "POST",
                "/v2/sign-in-forward",
                Some(forward["attempt"].clone())
            )
            .await
            .0,
            StatusCode::CONFLICT
        );
    }
}

#[tokio::test]
async fn a_field_with_no_name_to_show_says_only_who_receives_it() {
    let f = Fixture::new(json!([asking_agent(json!({
        "mode": "form",
        "message": "Enter the code",
        "requestedSchema": {"type": "object", "properties": {"": {"type": "string", "title": ""}}, "required": [""]}
    }))]))
    .await;
    f.install("fixture-agent", "press-1").await;

    let (card, _) = f
        .sign_in_answering("press-2", json!({"action": "cancel"}))
        .await;

    assert_eq!(
        card["ask"],
        json!({"kind": "field", "receives": "Fixture Agent receives what you type"})
    );
}

#[tokio::test]
async fn an_address_too_long_to_show_is_refused_to_the_agent() {
    let long = format!("https://login.example.com/{}", "\u{e9}".repeat(1000));
    let f = Fixture::new(json!([asking_agent(json!({
        "mode": "url", "elicitationId": "device", "url": long, "message": "Approve the device"
    }))]))
    .await;
    f.install("fixture-agent", "press-1").await;

    let press = f.sign_in(json!({"operation_id": "press-2", "method_id": "login"}));
    tokio::pin!(press);
    let (status, ended) = loop {
        tokio::select! {
            ended = &mut press => break ended,
            () = tokio::task::yield_now() => {}
        }
        let (_, listed) = f.call("GET", "/v2/cards", None).await;
        let cards = listed["cards"].as_array().unwrap();
        assert!(
            cards.iter().all(|card| card["kind"] != "elicitation"),
            "{cards:?}"
        );
    };

    assert_eq!(status, StatusCode::OK, "{ended}");
    assert_eq!(f.agent_notes("answers.jsonl"), ["error"]);
}
