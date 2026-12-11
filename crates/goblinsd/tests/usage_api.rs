#![cfg(target_os = "linux")]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    agents::{AgentConfig, Fetch, FetchFuture, PRICE_CATALOG_URL},
    decision_model::{GhFuture, GhReader},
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
struct FakeGh {
    items: Mutex<Option<Value>>,
    calls: Mutex<Vec<Vec<String>>>,
}

impl GhReader for FakeGh {
    fn read<'a>(&'a self, _cwd: &'a Path, args: Vec<String>) -> GhFuture<'a> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(args.clone());
            let items = self.items.lock().unwrap().clone();
            let items = items.ok_or_else(|| {
                anyhow::anyhow!("To get started with GitHub CLI, please run:  gh auth login")
            })?;
            Ok(match args[1].as_str() {
                "user" => b"octo-owner\n".to_vec(),
                _ => items.to_string().into_bytes(),
            })
        })
    }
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
    application: Arc<goblinsd::application::Application>,
    gh: Arc<FakeGh>,
    fetch: Arc<LocalFetch>,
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
        let gh = Arc::new(FakeGh::default());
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
                fetch: fetch.clone(),
                probe_timeout: std::time::Duration::from_secs(60),
                agent_variables,
                gh: gh.clone(),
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
        Self {
            root,
            app,
            application,
            gh,
            fetch,
        }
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

const OWNER_YES: &str = "Yes, spend on the fixture agent this month";
const ACCOUNT_MODELS: &str = "/v2/agents/fixture-agent/accounts/fixture-agent.default/models";

fn billing_items() -> Value {
    json!([
        {"repositoryName": "octo-owner/site", "unitType": "Minutes", "quantity": 340, "netAmount": 0.48},
        {"repositoryName": "octo-owner/engine", "unitType": "Minutes", "quantity": 1210, "netAmount": 2.5},
        {"repositoryName": "octo-owner/site", "unitType": "Minutes", "quantity": 20, "netAmount": 0}
    ])
}

impl Fixture {
    fn sql(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.root.path().join("state/state.sqlite3")).unwrap()
    }

    fn serve(&self, url: &str, document: Value) {
        let file = self
            .root
            .path()
            .join(format!("{}.json", uuid::Uuid::new_v4()));
        fs::write(&file, document.to_string()).unwrap();
        self.fetch
            .documents
            .lock()
            .unwrap()
            .insert(url.into(), file);
    }

    async fn ceo_heard(&self, owner_words: &str) {
        let project = self.root.path().join("project");
        fs::create_dir_all(&project).unwrap();
        let (status, body) = self
            .post(
                "/v2/projects",
                json!({"id": "project", "name": "Project", "cwd": project}),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let sql = self.sql();
        sql.execute(
            "INSERT INTO harness_chats(id,stored) VALUES('ceo',?1)",
            [json!({"spec": {"executable": "/bin/true", "cwd": project}}).to_string()],
        )
        .unwrap();
        sql.execute(
            "INSERT INTO portfolio_ceo_v1(singleton,project_id,chat_id) VALUES(1,'project','ceo')",
            [],
        )
        .unwrap();
        sql.execute(
            "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES('ceo','owner-1',0,?1)",
            [
                json!({"record": {"id": "owner-1", "text": owner_words, "state": "completed",
                               "session_id": "ceo-session", "updated_at_ms": 1}})
                .to_string(),
            ],
        )
        .unwrap();
    }

    async fn ceo_calls(&self, name: &str, arguments: Value) -> anyhow::Result<Value> {
        let scope = goblins_core::bridge::BridgeScope {
            chat_id: "ceo".into(),
            project_id: "project".into(),
            server_ids: Default::default(),
            browser_ids: Default::default(),
            read_only: false,
        };
        self.application.bridge.prepare(scope.clone()).await?;
        self.application
            .bridge
            .call(
                &scope,
                goblins_core::bridge::AgentToolCall {
                    name: name.into(),
                    arguments: arguments.as_object().unwrap().clone(),
                },
            )
            .await
    }

    async fn signed_in_by_key() -> Self {
        let fixture = Self::running(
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
        assert_eq!(saved, StatusCode::OK, "{key}");
        fixture
    }
}

#[tokio::test]
async fn usage_lists_github_actions_minutes_and_cost_by_repository_from_the_owners_gh() {
    let fixture = Fixture::new().await;
    *fixture.gh.items.lock().unwrap() = Some(billing_items());
    let month = this_month();

    let (status, usage) = fixture.get(&format!("/v2/usage?month={month}")).await;

    assert_eq!(status, StatusCode::OK, "{usage}");
    assert_eq!(
        usage["actions"],
        json!({"currency": "USD", "repositories": [
            {"repository": "octo-owner/engine", "minutes": 1210.0, "cost": 2.5},
            {"repository": "octo-owner/site", "minutes": 360.0, "cost": 0.48}
        ]})
    );
    assert_eq!(usage.get("actions_failure"), None);
    let calls = fixture.gh.calls.lock().unwrap().clone();
    let (year, number) = month.split_once('-').unwrap();
    assert_eq!(calls[0], ["api", "user", "--jq", ".login"]);
    assert_eq!(
        calls[1][1],
        format!(
            "/users/octo-owner/settings/billing/usage?year={year}&month={}",
            number.trim_start_matches('0')
        )
    );
}

#[tokio::test]
async fn a_failed_github_read_is_one_plain_line_beside_the_last_good_figures() {
    let fixture = Fixture::new().await;
    let month = this_month();
    let (_, never_read) = fixture.get(&format!("/v2/usage?month={month}")).await;
    fixture
        .sql()
        .execute("DELETE FROM actions_usage_v1", [])
        .unwrap();
    *fixture.gh.items.lock().unwrap() = Some(billing_items());
    let (_, good) = fixture.get(&format!("/v2/usage?month={month}")).await;
    *fixture.gh.items.lock().unwrap() = None;
    fixture
        .sql()
        .execute("UPDATE actions_usage_v1 SET asked_at_ms=0", [])
        .unwrap();

    let (status, kept) = fixture.get(&format!("/v2/usage?month={month}")).await;
    let (_, again) = fixture.get(&format!("/v2/usage?month={month}")).await;

    let failure = "GitHub Actions usage could not be read: To get started with GitHub CLI, please run: gh auth login";
    assert_eq!(never_read.get("actions"), None);
    assert_eq!(never_read["actions_failure"], failure);
    assert_eq!(status, StatusCode::OK, "{kept}");
    assert_eq!(kept["actions"], good["actions"]);
    assert_eq!(kept["actions_failure"], failure);
    assert_eq!(again, kept);
    assert_eq!(fixture.gh.calls.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn an_accounts_models_list_what_the_agent_reported_with_the_dated_catalogs_prices() {
    let fixture = Fixture::signed_in_twice().await;
    fixture.serve(
        PRICE_CATALOG_URL,
        json!({"openai": {"name": "OpenAI", "models": {"chosen": {
            "name": "Chosen", "limit": {"context": 200000}, "cost": {"input": 3, "output": 15},
            "modalities": {"output": ["text"]}
        }}}}),
    );

    let (refreshed, list) = fixture
        .call(
            "POST",
            "/v2/model-prices/refresh",
            Some(OWNER_TOKEN),
            Some(json!({})),
        )
        .await;
    let (status, models) = fixture.get(ACCOUNT_MODELS).await;
    let (missing, _) = fixture
        .get("/v2/agents/fixture-agent/accounts/fixture-agent.nobody/models")
        .await;
    let (unknown, _) = fixture
        .get("/v2/agents/nobody/accounts/nobody.default/models")
        .await;

    assert_eq!(refreshed, StatusCode::OK, "{list}");
    assert_eq!(list["price_list"]["source"], "models.dev");
    assert_eq!(status, StatusCode::OK, "{models}");
    assert_eq!(
        models["models"],
        json!([
            {"id": "preset", "name": "preset"},
            {"id": "chosen", "name": "chosen", "context_tokens": 200000, "input_price": 3.0, "output_price": 15.0}
        ])
    );
    assert_eq!(
        models["efforts"],
        json!([{"id": "medium", "name": "medium"}, {"id": "high", "name": "high"}])
    );
    assert_eq!(models["price_list"], list["price_list"]);
    assert_eq!(missing, StatusCode::NOT_FOUND);
    assert_eq!(unknown, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_price_refresh_that_fails_says_so_in_one_line_and_keeps_the_dated_list() {
    let fixture = Fixture::signed_in_twice().await;

    let (status, refused) = fixture
        .call(
            "POST",
            "/v2/model-prices/refresh",
            Some(OWNER_TOKEN),
            Some(json!({})),
        )
        .await;
    let (_, models) = fixture.get(ACCOUNT_MODELS).await;

    assert_eq!(status, StatusCode::BAD_GATEWAY, "{refused}");
    assert_eq!(
        refused["error"],
        "The price list could not be refreshed, so the one of 2026-12-11 stays: fixture network is offline"
    );
    assert_eq!(models.get("price_list"), None, "{models}");
}

#[tokio::test]
async fn the_owner_picks_a_default_model_and_effort_among_what_the_agent_offered() {
    let fixture = Fixture::signed_in_twice().await;

    let (status, saved) = fixture
        .post(
            "/v2/agents/fixture-agent/defaults",
            json!({"model": "chosen", "effort": "high"}),
        )
        .await;
    let (_, models) = fixture.get(ACCOUNT_MODELS).await;
    let mut refused = Vec::new();
    for body in [
        json!({"model": "invented", "effort": null}),
        json!({"model": null, "effort": "xhigh"}),
        json!({"model": "chosen", "effort": "high", "mode": "plan"}),
    ] {
        refused.push(
            fixture
                .post("/v2/agents/fixture-agent/defaults", body)
                .await
                .0,
        );
    }
    let (reset, cleared) = fixture
        .post(
            "/v2/agents/fixture-agent/defaults",
            json!({"model": null, "effort": null}),
        )
        .await;

    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(
        saved,
        json!({"defaults": {"model": "chosen", "effort": "high"}})
    );
    assert_eq!(
        models["defaults"],
        json!({"model": "chosen", "effort": "high"})
    );
    assert_eq!(models["settable_efforts"], json!(["medium", "high"]));
    assert_eq!(refused[0], StatusCode::BAD_REQUEST);
    assert_eq!(refused[1], StatusCode::BAD_REQUEST);
    assert!(refused[2].is_client_error(), "{}", refused[2]);
    assert_eq!(reset, StatusCode::OK);
    assert_eq!(cleared, json!({"defaults": {}}));
}

#[tokio::test]
async fn models_defaults_and_prices_are_not_reached_without_the_owners_token() {
    let fixture = Fixture::signed_in_twice().await;

    for (method, path) in [
        ("GET", ACCOUNT_MODELS),
        ("POST", "/v2/agents/fixture-agent/defaults"),
        ("POST", "/v2/model-prices/refresh"),
    ] {
        let body = Some(json!({"model": "chosen", "effort": null}));
        let (missing, _) = fixture.call(method, path, None, body.clone()).await;
        let (stale, _) = fixture
            .call(method, path, Some("another-instance"), body)
            .await;
        assert_eq!(missing, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(stale, StatusCode::FORBIDDEN, "{path}");
    }
}

#[tokio::test]
async fn a_quest_on_a_saved_key_waits_for_the_owners_yes_quoted_from_the_chat() {
    let fixture = Fixture::signed_in_by_key().await;
    fixture.ceo_heard(OWNER_YES).await;
    let template = json!({"selection": {"mode": "explicit", "profile_id": "fixture-agent"}});
    let quest = |id: &str| {
        json!({"id": id, "project_id": "project", "title": "Check the notes",
               "instruction": "Check the notes.", "worker": template, "reviewer": template,
               "gate": {"argv": ["/bin/true"]}})
    };

    let (held, refusal) = fixture.post("/v2/tasks", quest("held")).await;
    let warned = fixture.ceo_calls("goblins_spend", json!({})).await.unwrap();
    let misquoted = fixture
        .ceo_calls(
            "goblins_spend_allow",
            json!({"agent_id": "fixture-agent", "owner_words": "Yes, spend"}),
        )
        .await
        .unwrap_err();
    let allowed = fixture
        .ceo_calls(
            "goblins_spend_allow",
            json!({"agent_id": "fixture-agent", "owner_words": OWNER_YES}),
        )
        .await
        .unwrap();
    let after = fixture.ceo_calls("goblins_spend", json!({})).await.unwrap();
    let program = fixture
        .application
        .agents
        .install_record("fixture-agent", "1.0.0")
        .await
        .unwrap()
        .unwrap()
        .program
        .unwrap();
    let still_held = fixture
        .application
        .agents
        .spend_refusal(&program)
        .await
        .unwrap();

    assert_eq!(held, StatusCode::CONFLICT, "{refusal}");
    assert_eq!(
        refusal["error"],
        "fixture-agent runs on the owner's OpenRouter key and is charged per use; the CEO tells him in the chat what it would cost and records his yes with goblins_spend_allow before a quest starts on it"
    );
    assert_eq!(warned["per_use"][0]["provider_name"], "OpenRouter");
    assert_eq!(warned["per_use"][0]["is_allowed"], false);
    assert_eq!(warned["price_list"]["source"], "models.dev");
    assert!(
        misquoted.to_string().contains("owner's newest message"),
        "{misquoted}"
    );
    assert_eq!(allowed["allowed"]["owner_words"], OWNER_YES);
    assert_eq!(allowed["allowed"]["month"], this_month());
    assert_eq!(after["per_use"][0]["is_allowed"], true);
    assert_eq!(still_held, None);
}

#[tokio::test]
async fn only_the_assigned_ceo_reads_spend_and_records_the_owners_yes() {
    let fixture = Fixture::signed_in_by_key().await;
    fixture.ceo_heard(OWNER_YES).await;
    let scope = goblins_core::bridge::BridgeScope {
        chat_id: "goblin".into(),
        project_id: "project".into(),
        server_ids: Default::default(),
        browser_ids: Default::default(),
        read_only: false,
    };
    fixture
        .application
        .bridge
        .prepare(scope.clone())
        .await
        .unwrap();

    let mut refusals = Vec::new();
    for (name, arguments) in [
        ("goblins_spend", json!({})),
        (
            "goblins_spend_allow",
            json!({"agent_id": "fixture-agent", "owner_words": OWNER_YES}),
        ),
    ] {
        refusals.push(
            fixture
                .application
                .bridge
                .call(
                    &scope,
                    goblins_core::bridge::AgentToolCall {
                        name: name.into(),
                        arguments: arguments.as_object().unwrap().clone(),
                    },
                )
                .await
                .unwrap_err(),
        );
    }
    let (_, after) = (
        (),
        fixture.ceo_calls("goblins_spend", json!({})).await.unwrap(),
    );

    for refusal in refusals {
        assert!(
            refusal.to_string().contains("only the assigned CEO"),
            "{refusal}"
        );
    }
    assert_eq!(after["per_use"][0]["is_allowed"], false);
}
