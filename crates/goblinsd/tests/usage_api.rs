#![cfg(target_os = "linux")]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    agents::{AgentConfig, Fetch, FetchFuture},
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
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const FAKE_NPM: &str = include_str!("../../goblins-core/tests/fixtures/fake_npm.py");
const FAKE_AGENT: &str = include_str!("../../goblins-core/tests/fixtures/acp_agent.py");
const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const REGISTRY_URL: &str = "https://registry.fixture.invalid/registry.json";
const OWNER_TOKEN: &str = "usage-test-instance";
const SAVED_VALUE: &str = "or-good-usage-route-value";
const LIMIT_WORDS: &str = "You've hit your usage limit. Try again in 2 hours.";
const LIMIT_WITHOUT_RESET: &str = "You've hit your usage limit.";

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

struct Fixture {
    root: TempDir,
    app: Router,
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
        Self::running("agent-auth", AgentConfig::default().agent_variables).await
    }

    async fn running(mode: &str, agent_variables: String) -> Self {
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
        let agent = json!({
            "id": "fixture-agent", "name": "Fixture Agent", "version": "1.0.0",
            "description": "A fixture agent",
            "distribution": {"npx": {"package": "@fixture/fixture-agent@1.0.0", "args": [mode]}}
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
            "goblins-usage-test",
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
        let application = goblinsd::application::Application::open_with_agents(
            service.clone(),
            PathBuf::from(env!("CARGO_BIN_EXE_goblinsd")),
            "http://127.0.0.1:32124".into(),
            AgentConfig {
                npm: path("tools/npm"),
                registry_url: REGISTRY_URL.into(),
                fetch,
                probe_timeout: std::time::Duration::from_secs(60),
                agent_variables,
                ..AgentConfig::default()
            },
            goblins_core::secrets::StoreChoice::File {
                directory: path("secrets"),
            },
        )
        .await
        .unwrap();
        let app = router(Control {
            app: application,
            sessions: service,
            workflows,
            connection: ConnectionInfo {
                protocol_version: 1,
                address: "127.0.0.1:32124".parse().unwrap(),
                instance: OWNER_TOKEN.into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        Self { root, app }
    }

    async fn signed_in_twice() -> Self {
        let fixture = Self::new().await;
        fixture
            .post(
                "/v2/agents/fixture-agent/install",
                json!({"operation_id": "press-1"}),
            )
            .await;
        for (operation, account) in [("press-2", None), ("press-3", Some("work"))] {
            let mut body = json!({"operation_id": operation, "method_id": "login"});
            if let Some(account) = account {
                body["account_id"] = json!(account);
            }
            let (status, signed) = fixture.post("/v2/agents/fixture-agent/sign-in", body).await;
            assert_eq!(status, StatusCode::OK, "{signed}");
        }
        fixture
    }

    fn home(&self, account: &str) -> PathBuf {
        self.root
            .path()
            .join("state")
            .canonicalize()
            .unwrap()
            .join("agents/fixture-agent/home")
            .join(account)
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.call("POST", path, Some(OWNER_TOKEN), Some(body)).await
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call("GET", path, Some(OWNER_TOKEN), None).await
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", "127.0.0.1:32124")
            .header("Origin", "http://127.0.0.1:32124")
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
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!({"text": String::from_utf8_lossy(&bytes)})),
        )
    }
}

fn this_month() -> String {
    goblinsd::usage_api::utc_month(goblins_core::state::now_ms())
}

#[test]
fn a_month_is_read_in_utc_on_both_sides_of_its_edges() {
    for (at_ms, month) in [
        (0, "1970-01"),
        (951_868_799_999, "2000-02"),
        (951_868_800_000, "2000-03"),
        (1_709_208_000_000, "2024-02"),
        (1_798_761_599_999, "2026-12"),
        (1_798_761_600_000, "2027-01"),
    ] {
        assert_eq!(goblinsd::usage_api::utc_month(at_ms), month, "{at_ms}");
    }
}

#[tokio::test]
async fn accounts_list_each_account_signed_in_and_only_what_it_reported() {
    let fixture = Fixture::signed_in_twice().await;

    let (status, listed) = fixture.get("/v2/accounts").await;

    assert_eq!(status, StatusCode::OK, "{listed}");
    let account = |id: &str| {
        json!({
            "id": id, "agent_id": "fixture-agent", "provider": "fixture-agent",
            "provider_name": "Fixture Agent", "billing": "plan", "state": "signed_in"
        })
    };
    assert_eq!(
        listed,
        json!({"accounts": [account("fixture-agent.default"), account("fixture-agent.work")]})
    );
}

#[tokio::test]
async fn accounts_and_usage_are_not_read_without_the_owners_token() {
    let fixture = Fixture::signed_in_twice().await;
    let month = this_month();

    for path in [
        "/v2/accounts".to_owned(),
        format!("/v2/usage?month={month}"),
    ] {
        let (missing, _) = fixture.call("GET", &path, None, None).await;
        let (stale, _) = fixture
            .call("GET", &path, Some("another-instance"), None)
            .await;
        assert_eq!(missing, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(stale, StatusCode::FORBIDDEN, "{path}");
    }
}

#[tokio::test]
async fn usage_shows_a_plan_at_its_stated_limit_and_no_figure_nobody_reported() {
    for (words, states_a_reset) in [(LIMIT_WORDS, true), (LIMIT_WITHOUT_RESET, false)] {
        let fixture = Fixture::signed_in_twice().await;
        fs::write(fixture.home("default").join("session-limit"), words).unwrap();
        let (probed, _) = fixture
            .call(
                "POST",
                "/v2/agents/fixture-agent/probe",
                Some(OWNER_TOKEN),
                None,
            )
            .await;
        let (saved, _) = fixture
            .post("/v2/keys/openrouter", json!({"secret": SAVED_VALUE}))
            .await;
        let asked_at = goblins_core::state::now_ms();
        let month = this_month();

        let (status, usage) = fixture.get(&format!("/v2/usage?month={month}")).await;

        assert_eq!(probed, StatusCode::OK);
        assert_eq!(saved, StatusCode::OK);
        assert_eq!(status, StatusCode::OK, "{usage}");
        assert_eq!(usage["month"], json!(month));
        let plans = usage["plans"].as_array().unwrap();
        assert_eq!(plans.len(), 2, "{usage}");
        assert_eq!(plans[0]["account_id"], "fixture-agent.default");
        assert_eq!(plans[0].get("used_ratio"), None, "{usage}");
        let limit = plans[0]["limit"]["message"].as_str().unwrap_or_default();
        assert!(limit.contains(words), "{usage}");
        assert!(plans[0]["limit"]["reached_at_ms"].as_i64().unwrap() <= asked_at);
        match plans[0].get("resets_at_ms").and_then(Value::as_i64) {
            Some(resets) => assert!(
                states_a_reset && (asked_at + 7_100_000..=asked_at + 7_300_000).contains(&resets),
                "{resets}"
            ),
            None => assert!(!states_a_reset, "{usage}"),
        }
        assert_eq!(
            plans[1],
            json!({"account_id": "fixture-agent.work", "provider": "fixture-agent"})
        );
        assert_eq!(usage["keys"], json!([{"provider": "openrouter"}]));
        assert_eq!(usage.get("actions"), None);
        assert!(!usage.to_string().contains(SAVED_VALUE));
    }
}

#[tokio::test]
async fn a_usage_month_that_is_not_one_is_refused() {
    let fixture = Fixture::new().await;

    for path in [
        "/v2/usage",
        "/v2/usage?month=2026-13",
        "/v2/usage?month=2026-1",
        "/v2/usage?month=26-12-01",
        "/v2/usage?month=2026-12&month_end=2026-12",
    ] {
        let (status, _) = fixture.get(path).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
    }
}

#[tokio::test]
async fn an_agent_signed_in_by_a_saved_key_is_a_per_use_account_of_that_keys_provider() {
    let fixture = Fixture::running(
        "agent-key",
        json!({"fixture-agent": ["OPENROUTER_API_KEY"]}).to_string(),
    )
    .await;
    fixture
        .post(
            "/v2/agents/fixture-agent/install",
            json!({"operation_id": "press-1"}),
        )
        .await;
    let (saved, key) = fixture
        .post("/v2/keys/openrouter", json!({"secret": SAVED_VALUE}))
        .await;

    let (status, listed) = fixture.get("/v2/accounts").await;
    let (_, usage) = fixture
        .get(&format!("/v2/usage?month={}", this_month()))
        .await;

    assert_eq!(saved, StatusCode::OK, "{key}");
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(
        listed,
        json!({"accounts": [{
            "id": "fixture-agent.key.openrouter", "agent_id": "fixture-agent",
            "provider": "openrouter", "provider_name": "OpenRouter",
            "billing": "per_use", "state": "signed_in"
        }]})
    );
    assert_eq!(usage["plans"], json!([]));
    assert_eq!(usage["keys"], json!([{"provider": "openrouter"}]));
    assert!(!listed.to_string().contains(SAVED_VALUE));
}
