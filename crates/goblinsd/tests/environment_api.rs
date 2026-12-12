#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    agents::{AgentConfig, Fetch, FetchFuture},
    controller::write_json,
    resources::ResourcePolicy,
    secrets::{
        Host, Keyring, KeyringFuture, KeyringState, SecretAddress, SecretError, SecretValue,
        StoreChoice, StoredSecret,
    },
    session::SessionService,
    workflow::WorkflowService,
};
use goblinsd::control::{ConnectionInfo, Control, router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    net::SocketAddr,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tempfile::TempDir;
use tower::ServiceExt;

const STAND_IN_AGENT_RECORDS: &str = "state/agents/fixture-agent/home/default/agent-state";
const FAKE_NPM: &str = include_str!("../../goblins-core/tests/fixtures/fake_npm.py");
const FAKE_AGENT: &str = include_str!("../../goblins-core/tests/fixtures/acp_agent.py");
const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const REGISTRY_URL: &str = "https://registry.fixture.invalid/registry.json";
const ACCEPTED_VALUE: &str = "or-good-recognisable-route-9043";
const REGISTRY_VALUE: &str = "token-recognisable-route-6620";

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

#[derive(Default)]
struct MemoryKeyring {
    locked: AtomicBool,
    should_fail_write: AtomicBool,
    items: Mutex<BTreeMap<SecretAddress, SecretValue>>,
}

impl MemoryKeyring {
    fn unlocked(&self) -> goblins_core::secrets::Result<()> {
        if self.locked.load(Ordering::SeqCst) {
            return Err(SecretError::Locked);
        }
        Ok(())
    }
}

impl Keyring for MemoryKeyring {
    fn state(&self) -> KeyringFuture<'_, KeyringState> {
        Box::pin(async {
            Ok(if self.locked.load(Ordering::SeqCst) {
                KeyringState::Locked
            } else {
                KeyringState::Available
            })
        })
    }

    fn find<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<StoredSecret>> {
        Box::pin(async move {
            Ok(self
                .items
                .lock()
                .unwrap()
                .get(address)
                .map(|_| StoredSecret { modified_ms: None }))
        })
    }

    fn read<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<SecretValue>> {
        Box::pin(async move {
            self.unlocked()?;
            Ok(self.items.lock().unwrap().get(address).cloned())
        })
    }

    fn write<'a>(
        &'a self,
        address: &'a SecretAddress,
        value: &'a SecretValue,
    ) -> KeyringFuture<'a, ()> {
        Box::pin(async move {
            self.unlocked()?;
            if self.should_fail_write.load(Ordering::SeqCst) {
                return Err(SecretError::Store("unavailable".into()));
            }
            self.items
                .lock()
                .unwrap()
                .insert(address.clone(), value.clone());
            Ok(())
        })
    }

    fn delete<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, bool> {
        Box::pin(async move {
            self.unlocked()?;
            Ok(self.items.lock().unwrap().remove(address).is_some())
        })
    }

    fn addresses(&self) -> KeyringFuture<'_, Vec<SecretAddress>> {
        Box::pin(async {
            self.unlocked()?;
            Ok(self.items.lock().unwrap().keys().cloned().collect())
        })
    }
}

struct Fixture {
    root: TempDir,
    app: Router,
    application: Arc<goblinsd::application::Application>,
    address: SocketAddr,
    answers: Mutex<Vec<String>>,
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
    async fn new(keyring: Option<Arc<dyn Keyring>>) -> Self {
        Self::with_store(|root| match keyring {
            Some(keyring) => StoreChoice::Supplied(keyring),
            None => StoreChoice::File {
                directory: root.join("secrets"),
            },
        })
        .await
    }

    async fn with_store(store: impl FnOnce(&Path) -> StoreChoice) -> Self {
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
            fs::write(path("tools").join(name), source).unwrap();
            fs::set_permissions(path("tools").join(name), fs::Permissions::from_mode(0o700))
                .unwrap();
        }
        fs::create_dir(path("project")).unwrap();
        let agent = json!({
            "id": "fixture-agent", "name": "Fixture Agent", "version": "1.0.0",
            "description": "A fixture agent",
            "distribution": {"npx": {
                "package": "@fixture/fixture-agent@1.0.0", "args": ["agent-key"],
                "env": {"FAKE_AGENT_STATE": root.path().canonicalize().unwrap().join(STAND_IN_AGENT_RECORDS)}
            }}
        });
        fs::write(
            path("registry.json"),
            json!({"version": "1.0.0", "agents": [agent]}).to_string(),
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
            "goblins-environment-test",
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
        let store = store(root.path());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let application = goblinsd::application::Application::open_with_agents(
            service.clone(),
            std::env::current_exe().unwrap(),
            format!("http://{address}"),
            AgentConfig {
                npm: path("tools/npm"),
                registry_url: REGISTRY_URL.into(),
                fetch,
                agent_variables: json!({"fixture-agent": ["OPENROUTER_API_KEY"]}).to_string(),
                ..AgentConfig::default()
            },
            store,
        )
        .await
        .unwrap();
        let connection = ConnectionInfo {
            protocol_version: 1,
            address,
            instance: "test-instance-token".into(),
            pid: 1,
        };
        write_json(&path("state").join("connection.json"), &connection).unwrap();
        let app = router(Control {
            app: application.clone(),
            sessions: service,
            workflows,
            connection,
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        let served = app.clone();
        tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
        Self {
            root,
            app,
            application,
            address,
            answers: Mutex::new(Vec::new()),
        }
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", self.address.to_string())
            .header("Origin", format!("http://{}", self.address))
            .header("X-Goblins-Token", "test-instance-token")
            .header("Content-Type", "application/json")
            .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        self.answers.lock().unwrap().push(text.clone());
        (
            status,
            serde_json::from_str(&text).unwrap_or_else(|_| json!({"text": text})),
        )
    }

    fn files_containing(&self, needle: &str) -> Vec<PathBuf> {
        fn walk(root: &Path, needle: &str, found: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(root).unwrap() {
                let path = entry.unwrap().path();
                let kind = fs::symlink_metadata(&path).unwrap().file_type();
                if path.ends_with(STAND_IN_AGENT_RECORDS) {
                    continue;
                } else if kind.is_dir() {
                    walk(&path, needle, found);
                } else if kind.is_file()
                    && fs::read(&path)
                        .unwrap()
                        .windows(needle.len())
                        .any(|window| window == needle.as_bytes())
                {
                    found.push(path);
                }
            }
        }
        let mut found = Vec::new();
        for place in ["state", "secrets"] {
            let root = self.root.path().join(place);
            if root.exists() {
                walk(&root, needle, &mut found);
            }
        }
        found
    }

    fn assert_never_shown(&self, secret: &str) {
        for answer in self.answers.lock().unwrap().iter() {
            assert!(
                !answer.contains(secret),
                "a response held the secret: {answer}"
            );
        }
        let holding = self.files_containing(secret);
        assert!(holding.is_empty(), "the secret is stored in {holding:?}");
    }

    fn last_launch(&self) -> Value {
        let launches = fs::read_to_string(
            self.root
                .path()
                .join(STAND_IN_AGENT_RECORDS)
                .join("launches.jsonl"),
        )
        .unwrap();
        serde_json::from_str(launches.lines().last().unwrap()).unwrap()
    }
}

fn key_row<'a>(keys: &'a Value, provider: &str) -> &'a Value {
    keys["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["provider"] == provider)
        .unwrap()
}

#[tokio::test]
async fn every_key_route_keeps_the_key_out_of_answers_records_and_errors() {
    let f = Fixture::new(None).await;
    let (status, installed) = f
        .call(
            "POST",
            "/v2/agents/fixture-agent/install",
            Some(json!({"operation_id": "press-1"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{installed}");
    assert_eq!(installed["agent"]["state"], "needs_sign_in");

    let (_, before) = f.call("GET", "/v2/keys", None).await;
    let (saved_status, saved) = f
        .call(
            "POST",
            "/v2/keys/openrouter",
            Some(json!({"secret": ACCEPTED_VALUE})),
        )
        .await;
    let (_, listed) = f.call("GET", "/v2/keys", None).await;
    let (_, agent) = f.call("GET", "/v2/agents/fixture-agent", None).await;
    let received = f.last_launch();
    let (_, overview) = f.call("GET", "/v2/agents", None).await;
    let (taken_status, taken) = f
        .call(
            "POST",
            "/v2/keys/openrouter/agents/fixture-agent/remove",
            Some(json!({})),
        )
        .await;
    let (_, after_taking) = f.call("GET", "/v2/agents/fixture-agent", None).await;
    let (switch_status, _) = f
        .call("POST", "/v2/secret-store", Some(json!({"store": "system"})))
        .await;
    let refusals = [
        f.call(
            "POST",
            "/v2/keys/openrouter",
            Some(json!({"secret": format!("{ACCEPTED_VALUE} with a space")})),
        )
        .await,
        f.call(
            "POST",
            "/v2/keys/openrouter",
            Some(json!({"secret": ACCEPTED_VALUE, "note": ACCEPTED_VALUE})),
        )
        .await,
        f.call(
            "POST",
            "/v2/keys/openrouter",
            Some(json!({"secret": [ACCEPTED_VALUE]})),
        )
        .await,
        f.call(
            "POST",
            "/v2/keys/openrouter",
            Some(json!({"secret": format!("{ACCEPTED_VALUE}\u{0}")})),
        )
        .await,
    ];
    let unknown = f
        .call(
            "POST",
            "/v2/keys/nobody",
            Some(json!({"secret": ACCEPTED_VALUE})),
        )
        .await;
    let (removed_status, removed) = f
        .call("POST", "/v2/keys/openrouter/remove", Some(json!({})))
        .await;
    let (_, signed_out) = f.call("GET", "/v2/agents/fixture-agent", None).await;

    assert_eq!(before["keyring"], "missing");
    let row = key_row(&before, "openrouter");
    assert_eq!(row["is_set"], false);
    assert_eq!(row["used_for"], json!(["sets OPENROUTER_API_KEY"]));
    assert_eq!(saved_status, StatusCode::OK, "{saved}");
    assert_eq!(saved["key"]["is_set"], true);
    assert_eq!(
        saved["key"]["used_for"],
        json!(["sets OPENROUTER_API_KEY", "signs in Fixture Agent"])
    );
    assert!(saved["key"].get("suffix").is_none());
    assert!(saved["key"]["updated_at_ms"].as_i64().is_some());
    assert_eq!(key_row(&listed, "openrouter")["is_set"], true);
    assert!(key_row(&listed, "openrouter").get("suffix").is_none());
    assert_eq!(
        key_row(&listed, "openrouter")["updated_at_ms"],
        saved["key"]["updated_at_ms"]
    );
    assert_eq!(agent["agent"]["state"], "ready");
    assert_eq!(received["key"], ACCEPTED_VALUE);
    assert_eq!(overview["agents"][0]["state"], "ready");
    assert_eq!(taken_status, StatusCode::OK, "{taken}");
    assert_eq!(taken["key"]["used_for"], json!(["sets OPENROUTER_API_KEY"]));
    assert_eq!(after_taking["agent"]["state"], "needs_sign_in");
    assert_eq!(switch_status, StatusCode::BAD_REQUEST);
    assert_eq!(listed["store"], "file");
    for (status, body) in &refusals {
        assert_eq!(*status, StatusCode::BAD_REQUEST, "{body}");
    }
    assert_eq!(unknown.0, StatusCode::NOT_FOUND, "{}", unknown.1);
    assert_eq!(removed_status, StatusCode::OK, "{removed}");
    assert_eq!(removed["key"]["is_set"], false);
    assert_eq!(signed_out["agent"]["state"], "needs_sign_in");
    f.assert_never_shown(ACCEPTED_VALUE);
}

#[tokio::test]
async fn every_environment_route_keeps_secret_values_out_of_answers_and_records() {
    let f = Fixture::new(None).await;
    let project = f.root.path().join("project").canonicalize().unwrap();
    let (status, registered) = f
        .call(
            "POST",
            "/v2/projects",
            Some(json!({"id": "shop", "name": "Shop", "cwd": project})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{registered}");
    let secret = |value: &str| json!({"is_secret": true, "value": value, "agent_ids": []});

    let (saved_status, saved) = f
        .call(
            "POST",
            "/v2/environment/REGISTRY_TOKEN",
            Some(secret(REGISTRY_VALUE)),
        )
        .await;
    let (plain_status, plain) = f
        .call(
            "POST",
            "/v2/environment/LOG_LEVEL",
            Some(json!({"is_secret": false, "value": "debug", "agent_ids": ["fixture-agent"]})),
        )
        .await;
    let (project_status, _) = f
        .call(
            "POST",
            "/v2/projects/shop/environment/REGISTRY_TOKEN",
            Some(secret(&format!("{REGISTRY_VALUE}-project"))),
        )
        .await;
    let (_, all_projects) = f.call("GET", "/v2/environment", None).await;
    let (_, shop) = f.call("GET", "/v2/projects/shop/environment", None).await;
    let (sensitive_status, sensitive) = f
        .call(
            "POST",
            "/v2/environment/API_TOKEN",
            Some(json!({"is_secret": false, "value": "plain", "agent_ids": []})),
        )
        .await;
    let refusals = [
        f.call(
            "POST",
            "/v2/environment/HOST_NAME",
            Some(json!({"is_secret": true, "value": REGISTRY_VALUE, "agent_ids": REGISTRY_VALUE})),
        )
        .await,
        f.call(
            "POST",
            "/v2/environment/HOST_NAME",
            Some(json!({"is_secret": false, "value": format!("sk-{REGISTRY_VALUE}"), "agent_ids": []})),
        )
        .await,
        f.call(
            "POST",
            "/v2/environment/HOST_NAME",
            Some(json!({"is_secret": true, "value": REGISTRY_VALUE, "agent_ids": ["not an id"]})),
        )
        .await,
        f.call(
            "POST",
            "/v2/environment/1BAD",
            Some(json!({"is_secret": true, "value": REGISTRY_VALUE, "agent_ids": []})),
        )
        .await,
        f.call(
            "POST",
            "/v2/environment/LD_PRELOAD",
            Some(json!({"is_secret": false, "value": "/tmp/hook.so", "agent_ids": []})),
        )
        .await,
        f.call(
            "POST",
            "/v2/environment/NODE_OPTIONS",
            Some(json!({"is_secret": true, "value": REGISTRY_VALUE, "agent_ids": []})),
        )
        .await,
        f.call(
            "POST",
            "/v2/environment/GITHUB_PAT",
            Some(json!({"is_secret": false, "value": "plain", "agent_ids": []})),
        )
        .await,
        f.call(
            "POST",
            "/v2/environment/HOST_NAME",
            Some(json!({"is_secret": false, "value": "postgres://admin:hunter2@db/app", "agent_ids": []})),
        )
        .await,
        f.call(
            "POST",
            "/v2/environment/GOBLINS_TOKEN",
            Some(json!({"is_secret": true, "value": REGISTRY_VALUE, "agent_ids": []})),
        )
        .await,
    ];
    let unknown_project = f
        .call(
            "POST",
            "/v2/projects/nowhere/environment/REGISTRY_TOKEN",
            Some(secret(REGISTRY_VALUE)),
        )
        .await;
    let (removed_status, removed) = f
        .call(
            "POST",
            "/v2/environment/REGISTRY_TOKEN/remove",
            Some(json!({})),
        )
        .await;
    let (missing_status, _) = f
        .call(
            "POST",
            "/v2/environment/REGISTRY_TOKEN/remove",
            Some(json!({})),
        )
        .await;
    let (_, after) = f.call("GET", "/v2/environment", None).await;

    assert_eq!(saved_status, StatusCode::OK, "{saved}");
    assert_eq!(saved["variable"]["is_secret"], true);
    assert!(saved["variable"].get("value").is_none());
    assert!(saved["variable"]["updated_at_ms"].as_i64().is_some());
    assert_eq!(plain_status, StatusCode::OK, "{plain}");
    assert_eq!(plain["variable"]["value"], "debug");
    assert_eq!(plain["variable"]["agent_ids"], json!(["fixture-agent"]));
    assert_eq!(project_status, StatusCode::OK);
    assert_eq!(all_projects["keyring"], "missing");
    assert_eq!(all_projects["requests"], json!([]));
    let names: Vec<&str> = all_projects["variables"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variable| variable["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["LOG_LEVEL", "REGISTRY_TOKEN"]);
    assert_eq!(shop["variables"].as_array().unwrap().len(), 1);
    assert_eq!(shop["variables"][0]["name"], "REGISTRY_TOKEN");
    assert_eq!(sensitive_status, StatusCode::BAD_REQUEST);
    assert!(
        sensitive["error"]
            .as_str()
            .unwrap()
            .contains("only be saved as a secret")
    );
    for (status, body) in &refusals {
        assert_eq!(*status, StatusCode::BAD_REQUEST, "{body}");
    }
    assert_eq!(
        unknown_project.0,
        StatusCode::NOT_FOUND,
        "{}",
        unknown_project.1
    );
    assert_eq!(removed_status, StatusCode::OK, "{removed}");
    assert_eq!(missing_status, StatusCode::NOT_FOUND);
    assert_eq!(after["variables"].as_array().unwrap().len(), 1);
    f.assert_never_shown(REGISTRY_VALUE);
}

#[tokio::test]
async fn a_locked_keyring_is_reported_and_refuses_secrets_without_repeating_them() {
    let keyring = Arc::new(MemoryKeyring::default());
    keyring.locked.store(true, Ordering::SeqCst);
    let f = Fixture::new(Some(keyring)).await;

    let (_, keys) = f.call("GET", "/v2/keys", None).await;
    let (key_status, key) = f
        .call(
            "POST",
            "/v2/keys/openrouter",
            Some(json!({"secret": ACCEPTED_VALUE})),
        )
        .await;
    let (secret_status, secret) = f
        .call(
            "POST",
            "/v2/environment/REGISTRY_TOKEN",
            Some(json!({"is_secret": true, "value": REGISTRY_VALUE, "agent_ids": []})),
        )
        .await;
    let (plain_status, _) = f
        .call(
            "POST",
            "/v2/environment/LOG_LEVEL",
            Some(json!({"is_secret": false, "value": "debug", "agent_ids": []})),
        )
        .await;
    let (_, environment) = f.call("GET", "/v2/environment", None).await;

    assert_eq!(keys["keyring"], "locked");
    assert_eq!(key_status, StatusCode::LOCKED, "{key}");
    assert_eq!(key["keyring"], "locked");
    assert_eq!(secret_status, StatusCode::LOCKED, "{secret}");
    assert_eq!(secret["keyring"], "locked");
    assert_eq!(plain_status, StatusCode::OK);
    assert_eq!(environment["keyring"], "locked");
    f.assert_never_shown(ACCEPTED_VALUE);
    f.assert_never_shown(REGISTRY_VALUE);
}

fn under_wsl_after_an_earlier_keyring(root: &Path) -> StoreChoice {
    let record = root.join("secret-store.json");
    fs::write(&record, json!({"kind": "system"}).to_string()).unwrap();
    fs::set_permissions(&record, fs::Permissions::from_mode(0o600)).unwrap();
    StoreChoice::Recorded {
        fallback: root.join("secrets"),
        record,
        host: Host::Wsl,
    }
}

#[tokio::test]
async fn under_wsl_keys_stay_in_the_engines_file_and_the_switch_route_refuses_the_keyring() {
    let f = Fixture::with_store(under_wsl_after_an_earlier_keyring).await;

    let (_, before) = f.call("GET", "/v2/keys", None).await;
    let (switch_status, switched) = f
        .call("POST", "/v2/secret-store", Some(json!({"store": "system"})))
        .await;
    let (saved_status, saved) = f
        .call(
            "POST",
            "/v2/keys/openrouter",
            Some(json!({"secret": ACCEPTED_VALUE})),
        )
        .await;
    let (_, after) = f.call("GET", "/v2/keys", None).await;

    assert_eq!(before["store"], "file");
    assert_eq!(before["keyring"], "missing");
    assert_eq!(
        before["notice"],
        "Keys saved in the Linux keyring by an earlier version of Goblins are not used on Windows; enter each one again."
    );
    assert_eq!(switch_status, StatusCode::CONFLICT, "{switched}");
    assert_eq!(
        switched["error"],
        "on Windows, Goblins keeps keys in its own encrypted file and never uses the Linux keyring"
    );
    assert_eq!(saved_status, StatusCode::OK, "{saved}");
    assert_eq!(saved["key"]["is_set"], true);
    assert_eq!(after["store"], "file");
    assert!(after.get("notice").is_none(), "{after}");
    assert!(f.root.path().join("secrets/secrets.json").exists());
    f.assert_never_shown(ACCEPTED_VALUE);
}

const TYPED_VALUE: &str = "or-good-typed-recognisable-route-7310";
const ENVIRONMENT_VALUE: &str = "or-good-environment-recognisable-route-7311";
const PROMPT_END: &str = "(typing is hidden): ";

struct Typed {
    status: ExitStatus,
    shown: String,
}

fn key_save(state: &Path, provider: &str) -> Vec<String> {
    [
        env!("CARGO_BIN_EXE_goblinsd"),
        "--state-dir",
        state.to_str().unwrap(),
        "key",
        "save",
        provider,
    ]
    .map(str::to_owned)
    .to_vec()
}

fn at_a_terminal(state: PathBuf, provider: &str, typing: Option<&str>) -> Typed {
    let command = key_save(&state, provider);
    assert!(
        command
            .iter()
            .all(|part| !part.contains(|c: char| c.is_whitespace() || "'\"\\$`;&|".contains(c))),
        "{command:?}"
    );
    let mut script = Command::new("script")
        .args([
            "--quiet",
            "--return",
            "--command",
            &command.join(" "),
            "/dev/null",
        ])
        .env("SHELL", "/bin/sh")
        .env("OPENROUTER_API_KEY", ENVIRONMENT_VALUE)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("the key command needs a terminal, which script from util-linux provides");
    let mut output = script.stdout.take().unwrap();
    let mut shown = Vec::new();
    if let Some(typing) = typing {
        while !String::from_utf8_lossy(&shown).contains(PROMPT_END) {
            let mut chunk = [0_u8; 256];
            let read = output.read(&mut chunk).unwrap();
            assert!(read > 0, "no prompt in {}", String::from_utf8_lossy(&shown));
            shown.extend_from_slice(&chunk[..read]);
        }
        script
            .stdin
            .as_mut()
            .unwrap()
            .write_all(format!("{typing}\n").as_bytes())
            .unwrap();
    }
    output.read_to_end(&mut shown).unwrap();
    drop(script.stdin.take());
    Typed {
        status: script.wait().unwrap(),
        shown: String::from_utf8(shown).unwrap().replace("\r\n", "\n"),
    }
}

#[tokio::test]
async fn a_key_typed_at_the_hidden_prompt_signs_in_its_agents_through_the_engine_and_is_never_shown()
 {
    let f = Fixture::with_store(under_wsl_after_an_earlier_keyring).await;
    let (status, installed) = f
        .call(
            "POST",
            "/v2/agents/fixture-agent/install",
            Some(json!({"operation_id": "press-1"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{installed}");
    let state = f.root.path().join("state");

    let typed =
        tokio::task::spawn_blocking(move || at_a_terminal(state, "openrouter", Some(TYPED_VALUE)))
            .await
            .unwrap();
    let (_, listed) = f.call("GET", "/v2/keys", None).await;
    let received = f.last_launch();

    assert!(typed.status.success(), "{}", typed.shown);
    assert_eq!(
        typed.shown,
        "Keys saved in the Linux keyring by an earlier version of Goblins are not used on Windows; enter each one again.\n\
         OpenRouter key (typing is hidden): \n\
         Saved the OpenRouter key; it signs in Fixture Agent.\n"
    );
    assert_eq!(key_row(&listed, "openrouter")["is_set"], true);
    assert!(listed.get("notice").is_none(), "{listed}");
    assert_eq!(received["key"], TYPED_VALUE);
    assert!(!received["argv"].to_string().contains(TYPED_VALUE));
    f.assert_never_shown(TYPED_VALUE);
}

#[tokio::test]
async fn an_unknown_provider_gets_the_routes_own_refusal_in_plain_words() {
    let f = Fixture::new(None).await;
    let state = f.root.path().join("state");

    let typed =
        tokio::task::spawn_blocking(move || at_a_terminal(state, "nobody", Some(TYPED_VALUE)))
            .await
            .unwrap();

    assert!(!typed.status.success());
    assert_eq!(
        typed.shown,
        "nobody key (typing is hidden): \nError: The key was not saved: not found: provider nobody\n"
    );
    f.assert_never_shown(TYPED_VALUE);
}

#[tokio::test]
async fn with_no_engine_running_the_key_command_says_so_in_one_line() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().to_owned();

    let typed = tokio::task::spawn_blocking(move || at_a_terminal(state, "openrouter", None))
        .await
        .unwrap();

    assert!(!typed.status.success());
    assert_eq!(
        typed.shown,
        "Error: Goblins is not running; start it, then run this again\n"
    );
}

#[tokio::test]
async fn a_listener_that_cannot_prove_it_is_goblins_gets_no_token_no_prompt_and_no_key() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");
    fs::create_dir(&state).unwrap();
    fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let carrying_the_token = Arc::new(Mutex::new(0_usize));
    let counted = carrying_the_token.clone();
    let impostor = Router::new().fallback(move |headers: axum::http::HeaderMap| {
        let counted = counted.clone();
        async move {
            if headers.contains_key("x-goblins-token") {
                *counted.lock().unwrap() += 1;
            }
            axum::Json(
                json!({"proof": "00".repeat(32), "keys": [], "notice": "typed keys go here"}),
            )
        }
    });
    tokio::spawn(async move { axum::serve(listener, impostor).await.unwrap() });
    write_json(
        &state.join("connection.json"),
        &ConnectionInfo {
            protocol_version: 1,
            address,
            instance: "impostor-instance".into(),
            pid: 1,
        },
    )
    .unwrap();

    let typed = tokio::task::spawn_blocking(move || at_a_terminal(state, "openrouter", None))
        .await
        .unwrap();

    assert!(!typed.status.success());
    assert!(
        typed.shown.starts_with(
            "Error: The program at Goblins's recorded address did not prove it is Goblins, so nothing was sent to it: "
        ),
        "{}",
        typed.shown
    );
    assert_eq!(typed.shown.lines().count(), 1, "{}", typed.shown);
    assert!(!typed.shown.contains(PROMPT_END));
    assert_eq!(*carrying_the_token.lock().unwrap(), 0);
}

fn readable_by_its_group(state: &Path) {
    fs::set_permissions(
        state.join("connection.json"),
        fs::Permissions::from_mode(0o640),
    )
    .unwrap();
}

fn linked_from_elsewhere(state: &Path) {
    fs::rename(state.join("connection.json"), state.join("elsewhere.json")).unwrap();
    std::os::unix::fs::symlink(state.join("elsewhere.json"), state.join("connection.json"))
        .unwrap();
}

fn in_a_folder_others_can_write(state: &Path) {
    fs::set_permissions(state, fs::Permissions::from_mode(0o777)).unwrap();
}

#[tokio::test]
async fn a_connection_record_that_is_not_private_gets_no_request_and_no_prompt() {
    for (case, unsafe_record) in [
        ("readable by its group", readable_by_its_group as fn(&Path)),
        ("a link to a record elsewhere", linked_from_elsewhere),
        ("in a folder others can write", in_a_folder_others_can_write),
    ] {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        fs::create_dir(&state).unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        write_json(
            &state.join("connection.json"),
            &ConnectionInfo {
                protocol_version: 1,
                address: listener.local_addr().unwrap(),
                instance: "listener-instance".into(),
                pid: 1,
            },
        )
        .unwrap();
        unsafe_record(&state);

        let typed = tokio::task::spawn_blocking(move || at_a_terminal(state, "openrouter", None))
            .await
            .unwrap();
        let reached = listener.accept();

        assert!(!typed.status.success(), "{case}");
        assert!(
            typed.shown.starts_with(
                "Error: Goblins's connection record was refused, so nothing was sent: "
            ),
            "{case}: {}",
            typed.shown
        );
        assert_eq!(typed.shown.lines().count(), 1, "{case}: {}", typed.shown);
        assert!(!typed.shown.contains(PROMPT_END), "{case}");
        assert_eq!(
            reached.map(|_| ()).map_err(|error| error.kind()),
            Err(std::io::ErrorKind::WouldBlock),
            "{case}"
        );
        fs::set_permissions(root.path().join("state"), fs::Permissions::from_mode(0o700)).unwrap();
    }
}

#[tokio::test]
async fn the_key_command_refuses_input_that_is_not_a_terminal_and_reads_no_environment() {
    let f = Fixture::new(None).await;
    let command = key_save(&f.root.path().join("state"), "openrouter");
    let piped_in = f.root.path().join("typed.txt");
    fs::write(&piped_in, format!("{TYPED_VALUE}\n")).unwrap();

    let refused = tokio::task::spawn_blocking(move || {
        Command::new(&command[0])
            .args(&command[1..])
            .env("OPENROUTER_API_KEY", TYPED_VALUE)
            .stdin(fs::File::open(piped_in).unwrap())
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    let (_, listed) = f.call("GET", "/v2/keys", None).await;

    assert!(!refused.status.success());
    assert!(refused.stdout.is_empty());
    assert_eq!(
        String::from_utf8(refused.stderr).unwrap(),
        "Error: goblinsd key save reads a key only as you type it at a terminal; run it in a terminal, not from a pipe or a file\n"
    );
    assert_eq!(key_row(&listed, "openrouter")["is_set"], false);
    f.assert_never_shown(TYPED_VALUE);
}

impl Fixture {
    async fn ask_for_key(&self, read_only: bool, arguments: Value) -> anyhow::Result<Value> {
        let scope = goblins_core::bridge::BridgeScope {
            chat_id: "goblin-chat".into(),
            project_id: "project".into(),
            server_ids: Default::default(),
            browser_ids: Default::default(),
            read_only,
        };
        self.application.bridge.prepare(scope.clone()).await?;
        let reply = self
            .application
            .bridge
            .call(
                &scope,
                goblins_core::bridge::AgentToolCall {
                    name: "goblins_ask_for_key".into(),
                    arguments: arguments.as_object().unwrap().clone(),
                },
            )
            .await;
        if let Ok(reply) = &reply {
            self.answers.lock().unwrap().push(reply.to_string());
        }
        reply
    }

    fn converse(&self, chat_id: &str, executable: &Path) {
        let stored = json!({"spec":{"executable":executable,"cwd":self.root.path(),"options":{"sandbox":{"mode":"project_readonly"}}}});
        rusqlite::Connection::open(self.root.path().join("state/state.sqlite3"))
            .unwrap()
            .execute(
                "INSERT INTO harness_chats(id,stored) VALUES(?1,?2)",
                rusqlite::params![chat_id, stored.to_string()],
            )
            .unwrap();
    }

    fn converse_with_the_fixture_agent(&self) {
        let state = self.root.path().join("state").canonicalize().unwrap();
        self.converse(
            "goblin-chat",
            &state.join("agents/fixture-agent/1.0.0/agent"),
        );
    }

    async fn register_project(&self) {
        let (status, body) = self
            .call(
                "POST",
                "/v2/projects",
                Some(
                    json!({"id":"project","name":"Project","cwd":self.root.path().join("project")}),
                ),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    async fn key_cards(&self) -> Vec<Value> {
        let (status, listed) = self.call("GET", "/v2/cards", None).await;
        assert_eq!(status, StatusCode::OK, "{listed}");
        listed["cards"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|card| card["kind"] == "key")
            .cloned()
            .collect()
    }
}

#[tokio::test]
async fn a_key_the_work_needs_waits_as_a_card_until_the_owner_saves_it_and_no_one_else_sees_it() {
    let f = Fixture::new(None).await;
    f.register_project().await;
    f.converse_with_the_fixture_agent();
    let provider = json!({"id":"hero-image","provider":"openrouter","why":"Make the hero image"});
    let secret = json!({"id":"payments","variable":"PAYMENTS_SECRET","why":"Charge the test card"});

    let asked = f.ask_for_key(false, provider.clone()).await.unwrap();
    f.ask_for_key(false, secret.clone()).await.unwrap();
    let waiting = f.key_cards().await;
    let (saved_key, _) = f
        .call(
            "POST",
            "/v2/keys/openrouter",
            Some(json!({"secret": ACCEPTED_VALUE})),
        )
        .await;
    let (saved_for_another, _) = f
        .call(
            "POST",
            "/v2/projects/project/environment/PAYMENTS_SECRET",
            Some(json!({"is_secret": true, "value": ACCEPTED_VALUE, "agent_ids": ["other-agent"]})),
        )
        .await;
    let still_waiting = f.key_cards().await;
    let wanted = still_waiting
        .iter()
        .find(|card| card["need"]["kind"] == "project_secret")
        .map(|card| card["need"]["agent_ids"].clone());
    let (saved_secret, _) = f
        .call(
            "POST",
            "/v2/projects/project/environment/PAYMENTS_SECRET",
            Some(json!({"is_secret": true, "value": ACCEPTED_VALUE, "agent_ids": wanted.clone()})),
        )
        .await;
    let closed = f.key_cards().await;
    let told = f.ask_for_key(false, provider).await.unwrap();
    let told_secret = f.ask_for_key(false, secret).await.unwrap();

    assert_eq!(asked, json!({"id":"hero-image","state":"waiting"}));
    assert_eq!(waiting.len(), 2);
    let key = waiting
        .iter()
        .find(|card| card["need"]["kind"] == "provider_key")
        .unwrap();
    assert_eq!(
        key["need"],
        json!({"kind":"provider_key","provider":"openrouter","provider_name":"OpenRouter"})
    );
    assert_eq!(key["project_id"], "project");
    assert_eq!(key["why"], "Make the hero image");
    assert_eq!(
        key["asked_by"],
        json!({"role":"goblin","chat_id":"goblin-chat"})
    );
    assert_eq!(
        key["receives"],
        "Every agent signed in with OpenRouter receives it, in every project"
    );
    let named = waiting
        .iter()
        .find(|card| card["need"]["kind"] == "project_secret")
        .unwrap();
    assert_eq!(
        named["need"],
        json!({"kind":"project_secret","variable":"PAYMENTS_SECRET","agent_ids":["fixture-agent"]})
    );
    assert_eq!(
        named["receives"],
        "Every fixture-agent conversation in Project receives it"
    );
    assert_eq!(saved_for_another, StatusCode::OK);
    assert_eq!(wanted, Some(json!(["fixture-agent", "other-agent"])));
    assert_eq!(saved_key, StatusCode::OK);
    assert_eq!(saved_secret, StatusCode::OK);
    assert!(closed.is_empty(), "{closed:?}");
    assert_eq!(told, json!({"id":"hero-image","state":"saved"}));
    assert_eq!(told_secret, json!({"id":"payments","state":"saved"}));
    f.assert_never_shown(ACCEPTED_VALUE);
}

#[tokio::test]
async fn a_key_request_that_is_unclear_or_carries_a_value_is_refused() {
    let f = Fixture::new(None).await;
    f.register_project().await;
    let right_to_left = String::from_utf16(&[0x202e]).unwrap();
    let cases = [
        json!({"id":"both","provider":"openrouter","variable":"API_TOKEN","why":"Both"}),
        json!({"id":"neither","why":"Nothing named"}),
        json!({"id":"unknown","provider":"made-up-provider","why":"Unknown"}),
        json!({"id":"reserved","variable":"GOBLINS_TOKEN","why":"Reserved"}),
        json!({"id":"spaced","variable":"MY KEY","why":"Spaced"}),
        json!({"id":"hidden","provider":"openrouter","why":format!("Make{right_to_left} it")}),
        json!({"id":"answer","provider":"openrouter","why":"Answered","value":"typed by the goblin"}),
        json!({"id":"elsewhere","provider":"openrouter","why":"Another project","project_id":"other"}),
    ];

    let mut refusals = Vec::new();
    for case in cases {
        refusals.push(f.ask_for_key(false, case).await);
    }
    let read_only = f
        .ask_for_key(
            true,
            json!({"id":"review","provider":"openrouter","why":"Review"}),
        )
        .await;

    for refusal in refusals {
        assert!(refusal.is_err(), "{refusal:?}");
    }
    assert!(read_only.is_err());
    assert!(f.key_cards().await.is_empty());
}

#[tokio::test]
async fn a_key_request_for_a_credential_or_for_no_one_agent_is_refused() {
    let f = Fixture::new(None).await;
    f.register_project().await;
    let ask =
        |variable: &str| json!({"id":variable,"variable":variable,"why":"The deploy needs it"});

    let unrecorded = f.ask_for_key(false, ask("PAYMENTS_SECRET")).await;
    f.converse("goblin-chat", Path::new("/usr/bin/true"));
    let of_no_agent = f.ask_for_key(false, ask("PAYMENTS_SECRET")).await;
    let mut credentials = Vec::new();
    for variable in [
        "GITHUB_TOKEN",
        "gh_token",
        "AWS_SECRET_ACCESS_KEY",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "NPM_TOKEN",
        "CARGO_REGISTRIES_PRIVATE_TOKEN",
        "SSH_AUTH_SOCK",
    ] {
        credentials.push((variable, f.ask_for_key(false, ask(variable)).await));
    }

    assert!(unrecorded.is_err(), "{unrecorded:?}");
    assert!(of_no_agent.is_err(), "{of_no_agent:?}");
    for (variable, refused) in credentials {
        assert!(
            refused
                .as_ref()
                .is_err_and(|error| error.to_string().contains("credential name")),
            "{variable}: {refused:?}"
        );
    }
    assert!(f.key_cards().await.is_empty());
}

#[tokio::test]
async fn failed_keychain_write_marks_only_that_key_not_ready_until_saved() {
    let keyring = Arc::new(MemoryKeyring::default());
    let fixture = Fixture::new(Some(keyring.clone())).await;
    let path = "/v2/keys/openrouter";
    let body = || Some(json!({"secret": ACCEPTED_VALUE}));
    assert_eq!(fixture.call("POST", path, body()).await.0, StatusCode::OK);
    keyring.should_fail_write.store(true, Ordering::SeqCst);

    let (failed, _) = fixture.call("POST", path, body()).await;
    let (_, keys) = fixture.call("GET", "/v2/keys", None).await;
    keyring.should_fail_write.store(false, Ordering::SeqCst);
    let (saved, _) = fixture.call("POST", path, body()).await;
    let (_, repaired) = fixture.call("GET", "/v2/keys", None).await;

    assert!(!failed.is_success());
    assert_eq!(
        key_row(&keys, "openrouter")["failure"],
        "Key not ready. The keychain did not finish saving the change."
    );
    assert!(key_row(&keys, "anthropic").get("failure").is_none());
    assert_eq!(saved, StatusCode::OK);
    assert!(key_row(&repaired, "openrouter").get("failure").is_none());
    fixture.assert_never_shown(ACCEPTED_VALUE);
}
