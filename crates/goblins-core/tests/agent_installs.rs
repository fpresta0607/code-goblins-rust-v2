//! Installing registry agents into versioned folders. The package fetch and
//! the archive download are local fixtures: no test here reaches npm, the
//! registry or a real adapter.
#![cfg(unix)]

use goblins_core::{
    agents::{AgentConfig, AgentError, AgentService, AgentState, Fetch, FetchFuture, InstallState},
    integrations::{
        ArgumentTemplate, CatalogDocument, EnvironmentValue, HarnessProfile, HarnessProtocol,
        IntegrationService, host_platform,
    },
    state::StateStore,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tempfile::TempDir;

const FAKE_NPM: &str = include_str!("fixtures/fake_npm.py");
const FAKE_AGENT: &str = include_str!("fixtures/acp_agent.py");
const REGISTRY_URL: &str = "https://registry.fixture.invalid/registry.json";
const ARCHIVE_URL: &str = "https://downloads.fixture.invalid/agent.tar.gz";

/// A checkout may hold the fixtures with CRLF line endings, which an
/// interpreter line cannot carry.
fn script(source: &str) -> String {
    source.replace("\r\n", "\n")
}

/// Serves named local files in place of the network, and remembers what was asked.
#[derive(Default)]
struct LocalFetch {
    documents: Mutex<BTreeMap<String, PathBuf>>,
    requests: Mutex<Vec<String>>,
}

impl Fetch for LocalFetch {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, limit: u64) -> FetchFuture<'a> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(url.to_owned());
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
    fetch: Arc<LocalFetch>,
    store: StateStore,
    catalog: Arc<IntegrationService>,
    service: Arc<AgentService>,
}

impl Fixture {
    async fn new() -> Self {
        Self::with(|_| {}).await
    }

    async fn with(configure: impl FnOnce(&mut AgentConfig)) -> Self {
        let root = TempDir::new().unwrap();
        let tools = root.path().join("tools");
        fs::create_dir(&tools).unwrap();
        fs::write(tools.join("npm"), script(FAKE_NPM)).unwrap();
        fs::set_permissions(tools.join("npm"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(tools.join("agent.py"), script(FAKE_AGENT)).unwrap();
        let state = root.path().join("state");
        fs::create_dir(&state).unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
        let store = StateStore::open(state.join("state.sqlite3")).unwrap();
        let catalog = IntegrationService::open(store.clone()).await.unwrap();
        let fetch = Arc::new(LocalFetch::default());
        let mut config = AgentConfig {
            npm: tools.join("npm"),
            registry_url: REGISTRY_URL.into(),
            fetch: fetch.clone(),
            ..AgentConfig::default()
        };
        configure(&mut config);
        let service = AgentService::open(store.clone(), catalog.clone(), &state, config)
            .await
            .unwrap();
        Self {
            root,
            fetch,
            store,
            catalog,
            service,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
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

    fn npx_agent(&self, id: &str, version: &str) -> Value {
        json!({
            "id": id, "name": "Fixture Agent", "version": version, "description": "A fixture agent",
            "distribution": {"npx": {
                "package": format!("@fixture/{id}@{version}"),
                "args": ["agent-ready"],
                "env": {"FAKE_AGENT_STATE": self.path("agent-state")}
            }}
        })
    }

    fn npm_calls(&self) -> Vec<Vec<String>> {
        fs::read_to_string(self.path("tools/npm.log"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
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

fn literal_arguments(profile: &HarnessProfile) -> Vec<String> {
    profile
        .arguments
        .iter()
        .map(|argument| match argument {
            ArgumentTemplate::Literal { value } => value.clone(),
            ArgumentTemplate::ProjectDir => unreachable!("registry arguments are literal"),
        })
        .collect()
}

#[tokio::test]
async fn an_npx_agent_is_installed_at_its_exact_version_into_its_own_folder() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));

    let status = fixture.service.install("fixture-agent").await.unwrap();

    assert_eq!(status.state, AgentState::Installed);
    assert_eq!(status.version.as_deref(), Some("1.0.0"));
    let folder = fixture.folder("fixture-agent", "1.0.0");
    let record = fixture
        .service
        .install_record("fixture-agent", "1.0.0")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.state, InstallState::Installed);
    assert_eq!(record.distribution, "npx");
    assert_eq!(
        record.program.as_deref(),
        Some(folder.join("node_modules/.bin/fixture-agent").as_path())
    );
    assert!(folder.join("node_modules/.bin/fixture-agent").is_file());
    let calls = fixture.npm_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0][0], "install");
    assert_eq!(calls[0][3], "--ignore-scripts");
    assert_eq!(calls[0][4], "@fixture/fixture-agent@1.0.0");
}

#[tokio::test]
async fn an_installed_agent_joins_the_catalog_with_its_arguments_and_variables() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    let mut owned = fixture.catalog.catalog().await.unwrap();
    let before = owned.document.harnesses.len();
    owned
        .document
        .harnesses
        .retain(|profile| profile.id != "pi");
    fixture
        .catalog
        .replace(owned.revision, owned.document)
        .await
        .unwrap();

    fixture.service.install("fixture-agent").await.unwrap();

    let catalog = fixture.catalog.catalog().await.unwrap();
    assert_eq!(catalog.document.harnesses.len(), before);
    let profile = fixture.harness("fixture-agent").await.unwrap();
    assert_eq!(profile.protocol, HarnessProtocol::Acp);
    assert_eq!(
        profile.executable,
        fixture
            .folder("fixture-agent", "1.0.0")
            .join("node_modules/.bin/fixture-agent")
    );
    assert!(profile.executable.is_absolute());
    assert_eq!(literal_arguments(&profile), ["agent-ready"]);
    let environment = catalog
        .document
        .environments
        .iter()
        .find(|environment| Some(&environment.id) == profile.environment_id.as_ref())
        .expect("the distribution variables travel in an environment profile");
    assert!(matches!(
        environment.set.get("FAKE_AGENT_STATE"),
        Some(EnvironmentValue::Literal { value }) if value.ends_with("agent-state")
    ));
}

#[tokio::test]
async fn an_owner_setting_on_an_existing_profile_survives_the_install() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    let existing: HarnessProfile = serde_json::from_value(json!({
        "id": "fixture-agent", "label": "Old entry", "vendor": "custom", "enabled": true,
        "executable": "npx", "protocol": "acp", "rank": 7,
        "arguments": [{"kind": "literal", "value": "@fixture/fixture-agent@0.9.0"}],
        "capabilities": ["structured_chat", "streaming"]
    }))
    .unwrap();
    let revision = fixture.catalog.catalog().await.unwrap().revision;
    fixture
        .catalog
        .replace(
            revision,
            CatalogDocument {
                harnesses: vec![existing],
                ..CatalogDocument::default()
            },
        )
        .await
        .unwrap();

    fixture.service.install("fixture-agent").await.unwrap();

    let profile = fixture.harness("fixture-agent").await.unwrap();
    assert_eq!(profile.rank, 7);
    assert!(profile.executable.is_absolute());
    assert_eq!(literal_arguments(&profile), ["agent-ready"]);
}

#[tokio::test]
async fn installing_the_same_version_again_fetches_nothing() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    let first = fixture.service.install("fixture-agent").await.unwrap();

    let second = fixture.service.install("fixture-agent").await.unwrap();

    assert_eq!(second.version, first.version);
    assert_eq!(fixture.npm_calls().len(), 1);
}

#[tokio::test]
async fn a_binary_agent_is_downloaded_checked_against_its_checksum_and_unpacked() {
    let fixture = Fixture::new().await;
    let (archive, digest) = fixture.archive();
    fixture.serve(ARCHIVE_URL, archive);
    fixture.registry(json!([fixture.binary_agent(Some(&digest))]));

    let status = fixture.service.install("binary-agent").await.unwrap();

    assert_eq!(status.state, AgentState::Installed);
    let program = fixture
        .folder("binary-agent", "3.1.0")
        .join("bin/fixture-agent");
    let record = fixture
        .service
        .install_record("binary-agent", "3.1.0")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.distribution, "binary");
    assert_eq!(record.checksum.as_deref(), Some(digest.as_str()));
    assert_eq!(record.program.as_deref(), Some(program.as_path()));
    assert!(program.metadata().unwrap().permissions().mode() & 0o111 != 0);
    assert_eq!(
        fixture.harness("binary-agent").await.unwrap().executable,
        program
    );
    assert!(fixture.npm_calls().is_empty());
}

#[tokio::test]
async fn an_archive_with_the_wrong_checksum_is_refused_and_nothing_becomes_runnable() {
    let fixture = Fixture::new().await;
    let (archive, _) = fixture.archive();
    fixture.serve(ARCHIVE_URL, archive);
    fixture.registry(json!([fixture.binary_agent(Some(&"0".repeat(64)))]));

    let error = fixture.service.install("binary-agent").await.unwrap_err();

    assert!(matches!(error, AgentError::Install(_)), "{error}");
    assert!(error.to_string().contains("checksum"));
    let status = fixture.service.status("binary-agent").await.unwrap();
    assert_eq!(status.state, AgentState::Failed);
    assert_eq!(status.version, None);
    assert!(status.reason.unwrap().message.contains("checksum"));
    assert!(!fixture.folder("binary-agent", "3.1.0").exists());
    assert!(fixture.harness("binary-agent").await.is_none());
    let record = fixture
        .service
        .install_record("binary-agent", "3.1.0")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.state, InstallState::Failed);
    assert_eq!(record.program, None);
}

#[tokio::test]
async fn an_archive_without_a_published_checksum_is_installed_and_recorded_as_unchecked() {
    let fixture = Fixture::new().await;
    let (archive, _) = fixture.archive();
    fixture.serve(ARCHIVE_URL, archive);
    fixture.registry(json!([fixture.binary_agent(None)]));

    fixture.service.install("binary-agent").await.unwrap();

    let record = fixture
        .service
        .install_record("binary-agent", "3.1.0")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.state, InstallState::Installed);
    assert_eq!(record.checksum, None);
}

#[tokio::test]
async fn an_agent_published_only_for_uvx_is_refused_with_that_reason() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([{
        "id": "python-agent", "name": "Python Agent", "version": "3.0.0",
        "distribution": {"uvx": {"package": "python-agent==3.0.0"}}
    }]));

    let error = fixture.service.install("python-agent").await.unwrap_err();

    assert!(error.to_string().contains("uvx"), "{error}");
    assert!(fixture.npm_calls().is_empty());
    assert!(fixture.harness("python-agent").await.is_none());
}

#[tokio::test]
async fn an_unknown_agent_and_an_unsafe_version_are_refused_before_anything_is_fetched() {
    let fixture = Fixture::new().await;
    let mut escaping = fixture.npx_agent("escaping-agent", "1.0.0");
    escaping["version"] = json!("../1.0.0");
    fixture.registry(json!([escaping]));

    let missing = fixture.service.install("nobody").await.unwrap_err();
    let unsafe_version = fixture.service.install("escaping-agent").await.unwrap_err();

    assert!(matches!(missing, AgentError::NotFound(_)), "{missing}");
    assert!(
        matches!(unsafe_version, AgentError::Invalid(_)),
        "{unsafe_version}"
    );
    assert!(fixture.npm_calls().is_empty());
}

#[tokio::test]
async fn the_starter_data_is_used_when_the_registry_cannot_be_fetched() {
    let fixture = Fixture::new().await;

    let status = fixture.service.install("codex-acp").await.unwrap();

    assert_eq!(status.state, AgentState::Installed);
    assert_eq!(
        fixture.fetch.requests.lock().unwrap().as_slice(),
        [REGISTRY_URL]
    );
    let version = status.version.unwrap();
    assert_eq!(
        fixture.npm_calls()[0][4],
        format!("@agentclientprotocol/codex-acp@{version}")
    );
    let record = fixture
        .service
        .install_record("codex-acp", &version)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.registry, "starter");
}

#[tokio::test]
async fn a_package_that_is_not_the_registry_version_is_refused() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    fs::write(fixture.path("tools/npm-version"), "1.0.1").unwrap();

    let error = fixture.service.install("fixture-agent").await.unwrap_err();

    assert!(error.to_string().contains("1.0.1"), "{error}");
    assert!(!fixture.folder("fixture-agent", "1.0.0").exists());
    assert!(fixture.harness("fixture-agent").await.is_none());
}

#[tokio::test]
async fn a_failed_package_fetch_reports_what_the_package_manager_said() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    fs::write(fixture.path("tools/npm-fail"), "").unwrap();

    let error = fixture.service.install("fixture-agent").await.unwrap_err();

    assert!(error.to_string().contains("404 Not Found"), "{error}");
    let status = fixture.service.status("fixture-agent").await.unwrap();
    assert_eq!(status.state, AgentState::Failed);
    // A second request is the owner's own retry, and it is allowed to succeed.
    fs::remove_file(fixture.path("tools/npm-fail")).unwrap();
    let retried = fixture.service.install("fixture-agent").await.unwrap();
    assert_eq!(retried.state, AgentState::Installed);
}

#[tokio::test]
async fn an_install_that_runs_out_of_time_is_stopped_and_recorded_as_failed() {
    let fixture = Fixture::with(|config| config.install_timeout = Duration::from_millis(300)).await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    fs::write(fixture.path("tools/npm-hang"), "").unwrap();

    let error = fixture.service.install("fixture-agent").await.unwrap_err();

    assert!(error.to_string().contains("time"), "{error}");
    let agent = fixture.folder("fixture-agent", "1.0.0");
    assert!(!agent.exists());
    let leftovers: Vec<_> = fs::read_dir(agent.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[tokio::test]
async fn an_install_cut_off_by_a_restart_is_shown_as_failed_and_never_resumed() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    fs::write(fixture.path("tools/npm-hang"), "").unwrap();
    let running = {
        let service = fixture.service.clone();
        tokio::spawn(async move { service.install("fixture-agent").await })
    };
    while fixture.npm_calls().is_empty() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    running.abort();
    let _ = running.await;

    let reopened = AgentService::open(
        fixture.store.clone(),
        fixture.catalog.clone(),
        &fixture.path("state"),
        AgentConfig::default(),
    )
    .await
    .unwrap();

    let record = reopened
        .install_record("fixture-agent", "1.0.0")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.state, InstallState::Failed);
    assert!(record.error.unwrap().contains("interrupted"));
    assert_eq!(
        reopened.status("fixture-agent").await.unwrap().state,
        AgentState::Failed
    );
    assert_eq!(fixture.npm_calls().len(), 1);
    assert!(fixture.harness("fixture-agent").await.is_none());
}
