//! Registry agents from install to update. The package fetch, the archive
//! download and the registry are local fixtures, and the agent is the shared
//! fake ACP agent: no test here reaches npm, the registry, a real adapter or
//! an account.
#![cfg(target_os = "linux")]

mod accounts;
mod actions;
mod failures;
mod install;
mod keys;
mod models;
mod overview;
mod probe;
mod programs;
mod routing;
mod sandbox;
mod sign_in;
mod spend;
mod update;

use goblins_core::{
    agents::{AgentConfig, AgentService, AgentStatus, Fetch, FetchFuture},
    environment::EnvironmentService,
    harness::{ChatCreateRequest, ChatService, Sandbox, TurnRecord, TurnRequest, run_wrapper},
    integrations::{
        Capability, DriverSupport, ExecutionTarget, HarnessProfile, HarnessProtocol, HarnessVendor,
        IntegrationService, RouteRequest, RouteSelection, RuntimeSupport, host_platform,
    },
    projects::ProjectService,
    resources::ResourcePolicy,
    secrets::{Keyring, SecretStore, StoreChoice},
    session::SessionService,
    state::Clock,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
    },
};
use tempfile::TempDir;

const CLOCK_START_MS: i64 = 1_000_000;

struct TestClock(AtomicI64);

impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

impl TestClock {
    fn advance(&self, milliseconds: i64) {
        self.0.fetch_add(milliseconds, Ordering::SeqCst);
    }
}

const FAKE_NPM: &str = include_str!("../fixtures/fake_npm.py");
const FAKE_AGENT: &str = include_str!("../fixtures/acp_agent.py");
const FAKE_HERDR: &str = include_str!("../fixtures/fake_herdr.py");
const REGISTRY_URL: &str = "https://registry.fixture.invalid/registry.json";
const ARCHIVE_URL: &str = "https://downloads.fixture.invalid/agent.tar.gz";

/// A checkout may hold the fixtures with CRLF line endings, which an
/// interpreter line cannot carry.
fn script(source: &str) -> String {
    source.replace("\r\n", "\n")
}

#[derive(Default)]
struct NpmChannel {
    calls: Mutex<Vec<Value>>,
    answer: Mutex<Value>,
}

fn npm_channel() -> (String, Arc<NpmChannel>) {
    use std::io::{BufRead, BufReader, Write};
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixListener};
    let name = format!("goblins-fake-npm-{}", uuid::Uuid::new_v4());
    let address = SocketAddr::from_abstract_name(name.as_bytes()).unwrap();
    let listener = UnixListener::bind_addr(&address).unwrap();
    let channel = Arc::new(NpmChannel::default());
    *channel.answer.lock().unwrap() = json!({"behaviour": "install", "version": null});
    let serving = channel.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            serving
                .calls
                .lock()
                .unwrap()
                .push(serde_json::from_str(&line).unwrap());
            let answer = serving.answer.lock().unwrap().to_string();
            writeln!(stream, "{answer}").unwrap();
        }
    });
    (name, channel)
}

fn fake_npm(channel: Option<&str>) -> String {
    let prelude = format!(
        "#!/usr/bin/python3\nCHANNEL = {}\nAGENT = {}\n",
        channel.map_or("None".into(), |name| json!(name).to_string()),
        json!(script(FAKE_AGENT))
    );
    script(FAKE_NPM).replacen("#!/usr/bin/python3\n", &prelude, 1)
}

/// A fresh owner request: each press of a button carries its own ID.
fn operation() -> String {
    format!("op-{}", uuid::Uuid::new_v4())
}

fn files_containing(root: &Path, needle: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        let kind = fs::symlink_metadata(&path).unwrap().file_type();
        if kind.is_dir() {
            found.extend(files_containing(&path, needle));
        } else if kind.is_file()
            && fs::read(&path)
                .unwrap()
                .windows(needle.len())
                .any(|window| window == needle.as_bytes())
        {
            found.push(path.canonicalize().unwrap());
        }
    }
    found
}

/// The drivers the daemon registers, as far as an ACP agent needs them.
fn acp_support() -> RuntimeSupport {
    let mut support = RuntimeSupport::default();
    support.harness_drivers.push(DriverSupport {
        vendor: HarnessVendor::Custom,
        protocol: HarnessProtocol::Acp,
        capabilities: BTreeSet::from([
            Capability::Coding,
            Capability::Review,
            Capability::StructuredChat,
            Capability::Streaming,
            Capability::Resume,
            Capability::McpTools,
        ]),
    });
    support.environment_profiles = true;
    support
}

/// Serves named local files in place of the network, and remembers what was asked.
#[derive(Default)]
struct LocalFetch {
    archive_started: tokio::sync::Notify,
    documents: Mutex<BTreeMap<String, PathBuf>>,
    requests: Mutex<Vec<String>>,
}

impl Fetch for LocalFetch {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, limit: u64) -> FetchFuture<'a> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(url.to_owned());
            if url == ARCHIVE_URL && !self.documents.lock().unwrap().contains_key(url) {
                self.archive_started.notify_one();
                std::future::pending::<()>().await;
            }
            let source = self.documents.lock().unwrap().get(url).cloned();
            let source = source.ok_or_else(|| anyhow::anyhow!("fixture network is offline"))?;
            anyhow::ensure!(
                fs::metadata(&source)?.len() <= limit,
                "fixture is too large"
            );
            fs::copy(source, destination)?;
            Ok(())
        })
    }
}

struct Fixture {
    root: TempDir,
    clock: Arc<TestClock>,
    fetch: Arc<LocalFetch>,
    npm: Arc<NpmChannel>,
    sessions: Arc<SessionService>,
    chats: Arc<ChatService>,
    catalog: Arc<IntegrationService>,
    projects: Arc<ProjectService>,
    environment: Arc<EnvironmentService>,
    service: Arc<AgentService>,
}

fn local_config(root: &Path, fetch: Arc<LocalFetch>) -> AgentConfig {
    AgentConfig {
        npm: root.join("tools/npm"),
        registry_url: REGISTRY_URL.into(),
        fetch,
        // A test changes the registry between two reads.
        registry_max_age: std::time::Duration::ZERO,
        agent_variables: json!({"fixture-agent": ["OPENROUTER_API_KEY"]}).to_string(),
        ..AgentConfig::default()
    }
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
    async fn new() -> Self {
        Self::with(|_| {}).await
    }

    async fn with(configure: impl FnOnce(&mut AgentConfig)) -> Self {
        Self::build(configure, None, None).await
    }

    async fn build(
        configure: impl FnOnce(&mut AgentConfig),
        keyring: Option<Arc<dyn Keyring>>,
        owner_home: Option<PathBuf>,
    ) -> Self {
        Self::build_at(TempDir::new().unwrap(), configure, keyring, owner_home).await
    }

    async fn build_at(
        root: TempDir,
        configure: impl FnOnce(&mut AgentConfig),
        keyring: Option<Arc<dyn Keyring>>,
        owner_home: Option<PathBuf>,
    ) -> Self {
        let owner_home = owner_home.unwrap_or_else(|| root.path().join("owner-home"));
        let tools = root.path().join("tools");
        fs::create_dir_all(&tools).unwrap();
        let (channel, npm) = npm_channel();
        for (name, source) in [
            ("npm", fake_npm(Some(&channel))),
            ("hc", script(FAKE_HERDR)),
        ] {
            fs::write(tools.join(name), source).unwrap();
            fs::set_permissions(tools.join(name), fs::Permissions::from_mode(0o700)).unwrap();
        }
        let clock = Arc::new(TestClock(AtomicI64::new(CLOCK_START_MS)));
        let sessions = SessionService::open_with_clock(
            &root.path().join("state"),
            &tools.join("hc"),
            "goblins-agents-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(8 * 1024 * 1024 * 1024),
                cpu_slot_budget: Some(2),
                max_concurrent_jobs: 2,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 5_000,
            },
            clock.clone(),
        )
        .await
        .unwrap();
        let catalog = IntegrationService::open(sessions.store.clone())
            .await
            .unwrap();
        catalog.set_runtime_support(acp_support()).unwrap();
        let fetch = Arc::new(LocalFetch::default());
        let mut config = local_config(root.path(), fetch.clone());
        configure(&mut config);
        // The chat service needs some program as its wrapper; no test here lets Herdr run it.
        let chats = ChatService::open(
            sessions.clone(),
            tools.join("npm"),
            Sandbox::start(Path::new("bwrap"), owner_home).await,
        )
        .await
        .unwrap();
        let projects = ProjectService::open(sessions.store.clone(), sessions.state_dir.clone())
            .await
            .unwrap();
        let environment = EnvironmentService::open(
            sessions.store.clone(),
            Arc::new(SecretStore::new(match keyring {
                Some(keyring) => StoreChoice::Supplied(keyring),
                None => StoreChoice::File {
                    directory: root.path().join("secrets"),
                },
            })),
            projects.clone(),
            &sessions.state_dir,
        )
        .await
        .unwrap();
        chats.attach_environment(environment.clone()).unwrap();
        let service = AgentService::open(
            sessions.clone(),
            chats.clone(),
            catalog.clone(),
            environment.clone(),
            config,
        )
        .await
        .unwrap();
        Self {
            root,
            clock,
            fetch,
            npm,
            sessions,
            chats,
            catalog,
            projects,
            environment,
            service,
        }
    }

    /// The fake agent installed from the registry and probed, started in `mode`.
    async fn installed(mode: &str) -> (Self, AgentStatus) {
        let fixture = Self::new().await;
        fixture.registry(json!([fixture.agent("fixture-agent", "1.0.0", mode)]));
        let status = fixture.install("fixture-agent").await.unwrap();
        (fixture, status)
    }

    /// The protocol methods the fake agent was sent, in order.
    fn agent_requests(&self) -> Vec<String> {
        fs::read_to_string(self.agent_state("requests.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// The terminals the fake Herdr was asked to run.
    fn terminals(&self) -> Vec<Value> {
        let runtime: Value =
            serde_json::from_slice(&fs::read(self.path("runtime.json")).unwrap_or_default())
                .unwrap_or_else(|_| json!({"terminals": []}));
        runtime["terminals"].as_array().cloned().unwrap_or_default()
    }

    /// Starts one turn of a new chat on the fake agent's 1.0.0 install and
    /// has Herdr hold its terminal. Returns the turn's launch descriptor.
    async fn start_turn(&self, chat: &str) -> PathBuf {
        let record = self
            .service
            .install_record("fixture-agent", "1.0.0")
            .await
            .unwrap()
            .unwrap();
        let request: ChatCreateRequest = serde_json::from_value(json!({
            "id": chat, "kind": "acp", "executable": record.program, "cwd": self.project(),
            "environment": {"set": record.environment},
            "options": {"acp_arguments": record.arguments, "timeout_seconds": 10}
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

    /// Runs the started turn through the real ACP wrapper, as Herdr would,
    /// and lets the controller see how it ended.
    async fn finish_turn(&self, chat: &str, launch: &Path) -> TurnRecord {
        run_wrapper(launch).await.unwrap();
        self.end_terminals().await;
        self.chats.tick().await.unwrap();
        self.chats.status(chat).await.unwrap().turns.remove(0)
    }

    /// Every terminal Herdr holds has ended, as when a program exits.
    async fn end_terminals(&self) {
        let mut runtime: Value =
            serde_json::from_slice(&fs::read(self.path("runtime.json")).unwrap()).unwrap();
        for terminal in runtime["terminals"].as_array_mut().unwrap() {
            terminal["state"] = json!("finished");
            terminal["exit_code"] = json!(0);
            terminal["pid"] = Value::Null;
        }
        fs::write(self.path("runtime.json"), runtime.to_string()).unwrap();
        self.sessions.tick().await.unwrap();
    }

    /// What a controller restart does: a new catalog service and a new agent
    /// service over the same state.
    async fn restart(&self) -> (Arc<IntegrationService>, Arc<AgentService>) {
        let catalog = IntegrationService::open(self.sessions.store.clone())
            .await
            .unwrap();
        catalog.set_runtime_support(acp_support()).unwrap();
        let service = AgentService::open(
            self.sessions.clone(),
            self.chats.clone(),
            catalog.clone(),
            self.environment.clone(),
            local_config(self.root.path(), self.fetch.clone()),
        )
        .await
        .unwrap();
        (catalog, service)
    }

    async fn restart_without_sandbox(&self) -> Arc<AgentService> {
        let refusing = self.path("tools/bwrap");
        fs::write(
            &refusing,
            "#!/bin/sh\necho 'bwrap: No permissions to create new namespace' >&2\nexit 1\n",
        )
        .unwrap();
        fs::set_permissions(&refusing, fs::Permissions::from_mode(0o700)).unwrap();
        let chats = ChatService::open(
            self.sessions.clone(),
            self.path("tools/npm"),
            Sandbox::start(&refusing, self.path("owner-home")).await,
        )
        .await
        .unwrap();
        chats.attach_environment(self.environment.clone()).unwrap();
        AgentService::open(
            self.sessions.clone(),
            chats,
            self.catalog.clone(),
            self.environment.clone(),
            local_config(self.root.path(), self.fetch.clone()),
        )
        .await
        .unwrap()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn project(&self) -> PathBuf {
        let project = self.path("project");
        fs::create_dir_all(&project).unwrap();
        project
    }

    fn agent_home(&self, id: &str) -> PathBuf {
        let home = self
            .path("state")
            .canonicalize()
            .unwrap()
            .join("agents")
            .join(id)
            .join("home/default");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&home)
            .unwrap();
        home
    }

    fn agent_state(&self, name: &str) -> PathBuf {
        self.agent_home("fixture-agent")
            .join("agent-state")
            .join(name)
    }

    fn serve(&self, url: &str, file: PathBuf) {
        self.fetch
            .documents
            .lock()
            .unwrap()
            .insert(url.to_owned(), file);
    }

    /// Publishes these entries as the live registry.
    fn registry(&self, agents: Value) {
        let file = self.path("registry.json");
        fs::write(
            &file,
            json!({"version": "1.0.0", "agents": agents}).to_string(),
        )
        .unwrap();
        self.serve(REGISTRY_URL, file);
    }

    /// A registry entry for the fake agent as an npm package, started in `mode`.
    fn agent(&self, id: &str, version: &str, mode: &str) -> Value {
        json!({
            "id": id, "name": "Fixture Agent", "version": version, "description": "A fixture agent",
            "distribution": {"npx": {
                "package": format!("@fixture/{id}@{version}"),
                "args": [mode],
                "env": {"FAKE_AGENT_STATE": self.agent_home(id).join("agent-state")}
            }}
        })
    }

    fn npx_agent(&self, id: &str, version: &str) -> Value {
        self.agent(id, version, "agent-ready")
    }

    /// One owner request to install, under its own operation ID.
    async fn install(&self, id: &str) -> goblins_core::agents::Result<AgentStatus> {
        self.service.install(id, &operation()).await
    }

    /// A structured chat request for this fixture's directory.
    fn route(&self, selection: RouteSelection) -> RouteRequest {
        RouteRequest {
            project_dir: self.root.path().to_owned(),
            selection,
            execution_target: ExecutionTarget::Auto,
            required_capabilities: BTreeSet::from([Capability::StructuredChat]),
            required_mcp_server_ids: Vec::new(),
            browser_profile_id: None,
        }
    }

    fn route_naming(&self, id: &str) -> RouteRequest {
        self.route(RouteSelection::Explicit {
            profile_id: id.into(),
        })
    }

    fn npm_calls(&self) -> Vec<Vec<String>> {
        self.npm
            .calls
            .lock()
            .unwrap()
            .iter()
            .map(|call| serde_json::from_value(call["args"].clone()).unwrap())
            .collect()
    }

    fn npm_answers(&self, behaviour: &str, version: Option<&str>) {
        *self.npm.answer.lock().unwrap() = json!({"behaviour": behaviour, "version": version});
    }

    fn folder(&self, id: &str, version: &str) -> PathBuf {
        self.path("state")
            .canonicalize()
            .unwrap()
            .join("agents")
            .join(id)
            .join(version)
    }

    async fn harness(&self, id: &str) -> Option<HarnessProfile> {
        let catalog = self.catalog.catalog().await.unwrap();
        catalog
            .document
            .harnesses
            .into_iter()
            .find(|profile| profile.id == id)
    }

    /// Packs one executable agent script as the platform's binary archive.
    fn archive(&self) -> (PathBuf, String) {
        let payload = self.path("payload");
        fs::create_dir_all(payload.join("bin")).unwrap();
        let program = payload.join("bin/fixture-agent");
        fs::write(
            &program,
            format!("#!/usr/bin/python3\n{}", script(FAKE_AGENT)),
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let archive = self.path("agent.tar.gz");
        let packed = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&payload)
            .arg(".")
            .status()
            .unwrap();
        assert!(packed.success());
        let digest = hex::encode(Sha256::digest(fs::read(&archive).unwrap()));
        (archive, digest)
    }

    fn binary_agent(&self, sha256: Option<&str>) -> Value {
        json!({
            "id": "binary-agent", "name": "Binary Agent", "version": "3.1.0",
            "distribution": {"binary": {host_platform(): {
                "archive": ARCHIVE_URL, "cmd": "./bin/fixture-agent", "args": ["agent-ready"],
                "sha256": sha256
            }}}
        })
    }
}
