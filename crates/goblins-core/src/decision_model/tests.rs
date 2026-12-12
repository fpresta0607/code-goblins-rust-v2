use super::stand_in::{Answer, StandIn};
use super::*;
use crate::secrets::StoreChoice;
use serde_json::{Value, json};

struct Fixture {
    _dir: tempfile::TempDir,
    store: StateStore,
    secrets: Arc<SecretStore>,
    service: DecisionService,
}

fn catalog(address: &str) -> ModelCatalog {
    ModelCatalog::parse(
        &json!({
            "p": {"id": "p", "name": "P", "env": ["P_API_KEY"], "api": address, "currency": "USD", "price_source": "stand-in list", "models": [
                {"id": "cheap", "name": "Cheap", "protocol": "chat_schema", "input_price": 0.1, "output_price": 0.3, "tool_call": true, "structured_output": true, "open_weights": true, "dated_ms": 5},
                {"id": "dear", "name": "Dear", "protocol": "chat_schema", "input_price": 2.0, "output_price": 8.0, "tool_call": true, "structured_output": true, "open_weights": true, "dated_ms": 5},
                {"id": "one", "name": "One", "protocol": "system_one", "tool_call": false, "structured_output": false, "open_weights": false, "dated_ms": 5}
            ]},
            "q": {"id": "q", "name": "Q", "env": ["Q_API_KEY"]}
        })
        .to_string(),
    )
    .unwrap()
}

pub(super) fn test_key(seed: usize) -> String {
    (0..40)
        .map(|index| char::from(b'a' + ((index * 7 + seed) % 26) as u8))
        .collect()
}

pub(super) fn chat_answer(value: &str, certainty: f64) -> Answer {
    Answer::json(json!({
        "choices": [{"message": {"content": json!({"value": value, "certainty": certainty}).to_string()}}],
        "usage": {"prompt_tokens": 400, "completion_tokens": 10}
    }))
}

async fn fixture(address: &str) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let store = StateStore::open(dir.path().join("state.sqlite")).unwrap();
    let secrets = Arc::new(SecretStore::new(StoreChoice::File {
        directory: dir.path().join("secrets"),
    }));
    store
        .call(|db, _| {
            db.execute_batch(
                "INSERT INTO projects_v1(id,name,cwd,created_at_ms) VALUES('atlas','Atlas','/work/atlas',0),('vault','Vault','/work/vault',0);",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let service =
        DecisionService::open_with_catalog(store.clone(), secrets.clone(), catalog(address))
            .await
            .unwrap();
    Fixture {
        _dir: dir,
        store,
        secrets,
        service,
    }
}

impl Fixture {
    async fn save_key(&self, provider: &str, value: &str) {
        self.secrets
            .write(
                &SecretAddress::provider(provider),
                &SecretValue::new(value.into()).unwrap(),
            )
            .await
            .unwrap();
    }

    async fn turn_on(&self, model_id: Option<&str>) -> Settings {
        let revision = self.service.settings().await.unwrap().revision;
        let settings = self
            .service
            .change(
                SettingsChange {
                    revision,
                    enabled: true,
                    provider_id: Some("p".into()),
                    model_id: model_id.map(Into::into),
                    daily_cap: 10,
                    confidence_floor: 0.8,
                    uses: Uses {
                        kind: true,
                        triage: true,
                    },
                    lane_may_go_down: true,
                },
                ChangedBy::Owner,
            )
            .await
            .unwrap();
        self.service
            .grant(settings.revision, vec!["atlas".into()], ChangedBy::Owner)
            .await
            .unwrap()
    }

    async fn set_ceiling(&self, ceiling: Option<Ceiling>) -> Result<Settings> {
        let revision = self.service.settings().await.unwrap().revision;
        self.service.set_ceiling(ceiling, revision).await
    }

    async fn reopen(&self, address: &str) -> DecisionService {
        DecisionService::open_with_catalog(
            self.store.clone(),
            self.secrets.clone(),
            catalog(address),
        )
        .await
        .unwrap()
    }

    async fn reason_of(&self, service: &DecisionService, task: &str) -> ReasonCode {
        service
            .decision(Use::Kind, task)
            .await
            .unwrap()
            .unwrap()
            .reason
    }
}

#[tokio::test]
async fn the_key_comes_from_the_store_by_provider_id() {
    let server = StandIn::start(vec![chat_answer("debug", 0.9)]).await;
    let fixture = fixture(&server.address).await;
    fixture.turn_on(None).await;
    let key = test_key(3);
    fixture.save_key("q", &test_key(5)).await;

    let without = fixture
        .service
        .ask_kind("first", "atlas", "Fix the crash in the upload list.")
        .await
        .unwrap();
    fixture.save_key("p", &key).await;
    let with = fixture
        .service
        .ask_kind("second", "atlas", "Fix the crash in the upload list.")
        .await
        .unwrap();

    assert_eq!(without.class, None);
    assert_eq!(
        fixture.reason_of(&fixture.service, "first").await,
        ReasonCode::NoKey
    );
    assert_eq!(with.class, Some(TaskClass::Debug));
    let seen = server.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].path, "/v1/chat/completions");
    assert_eq!(seen[0].authorization, Some(format!("Bearer {key}")));
    assert_eq!(seen[0].raw.matches(key.as_str()).count(), 1);
}

#[tokio::test]
async fn a_changed_catalog_address_stops_calls_until_confirmed() {
    let server = StandIn::start(vec![chat_answer("build", 0.95)]).await;
    let fixture = fixture("https://old.example.test/v1").await;
    fixture.turn_on(None).await;
    fixture.save_key("p", &test_key(1)).await;
    let moved = fixture.reopen(&server.address).await;

    let stopped = moved
        .ask_kind("first", "atlas", "Add a settings page.")
        .await
        .unwrap();
    let state = moved.view().await.unwrap().state;
    let revision = moved.settings().await.unwrap().revision;
    moved.confirm_address(revision).await.unwrap();
    let resumed = moved
        .ask_kind("second", "atlas", "Add a settings page.")
        .await
        .unwrap();

    assert_eq!(stopped.class, None);
    assert_eq!(
        fixture.reason_of(&moved, "first").await,
        ReasonCode::AddressChanged
    );
    assert_eq!(state, ModelState::AddressChanged);
    assert_eq!(resumed.class, Some(TaskClass::Build));
    assert_eq!(server.seen().len(), 1);
}

#[tokio::test]
async fn a_model_over_the_ceiling_runs_only_as_the_owners_choice() {
    let server = StandIn::start(vec![chat_answer("build", 0.9)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(2)).await;
    fixture
        .set_ceiling(Some(Ceiling {
            per_million: 1.0,
            currency: "USD".into(),
        }))
        .await
        .unwrap();
    fixture.turn_on(Some("dear")).await;

    let chosen = fixture
        .service
        .ask_kind("chosen", "atlas", "Add a settings page.")
        .await
        .unwrap();
    fixture
        .store
        .call(|db, _| {
            db.execute(
                "UPDATE decision_settings_v1 SET model_is_owner_choice=0",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let imported = fixture
        .service
        .ask_kind("imported", "atlas", "Add a settings page.")
        .await
        .unwrap();
    let view = fixture.service.view().await.unwrap();

    assert_eq!(chosen.class, Some(TaskClass::Build));
    assert_eq!(imported.class, None);
    assert_eq!(
        fixture.reason_of(&fixture.service, "imported").await,
        ReasonCode::OverCeiling
    );
    assert!(view.model.unwrap().is_over_ceiling);
    assert_eq!(server.seen().len(), 1);
}

#[tokio::test]
async fn with_no_saved_choice_the_default_under_the_ceiling_is_asked() {
    let server = StandIn::start(vec![chat_answer("build", 0.9)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(2)).await;
    fixture.turn_on(None).await;

    fixture
        .service
        .ask_kind("first", "atlas", "Add a settings page.")
        .await
        .unwrap();
    fixture
        .set_ceiling(Some(Ceiling {
            per_million: 0.05,
            currency: "USD".into(),
        }))
        .await
        .unwrap();
    fixture
        .service
        .ask_kind("second", "atlas", "Add a settings page.")
        .await
        .unwrap();

    assert_eq!(server.seen()[0].body["model"], json!("cheap"));
    assert_eq!(
        fixture.reason_of(&fixture.service, "second").await,
        ReasonCode::OverCeiling
    );
}

#[tokio::test]
async fn nothing_is_sent_for_a_project_not_granted_or_while_off() {
    let server = StandIn::start(vec![chat_answer("build", 0.9)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(2)).await;

    fixture
        .service
        .ask_kind("off", "atlas", "Add a page.")
        .await
        .unwrap();
    fixture.turn_on(None).await;
    fixture
        .service
        .ask_kind("elsewhere", "vault", "Add a page.")
        .await
        .unwrap();

    assert_eq!(
        fixture.reason_of(&fixture.service, "off").await,
        ReasonCode::Off
    );
    assert_eq!(
        fixture.reason_of(&fixture.service, "elsewhere").await,
        ReasonCode::NotGranted
    );
    assert!(server.seen().is_empty());
}

#[tokio::test]
async fn only_registered_projects_are_granted_and_a_stale_revision_is_refused() {
    let fixture = fixture("https://p.example.test/v1").await;
    let revision = fixture.service.settings().await.unwrap().revision;

    let unknown = fixture
        .service
        .grant(revision, vec!["nowhere".into()], ChangedBy::Owner)
        .await;
    let granted = fixture
        .service
        .grant(revision, vec!["vault".into()], ChangedBy::Owner)
        .await
        .unwrap();
    let stale = fixture
        .service
        .grant(revision, vec!["atlas".into()], ChangedBy::Owner)
        .await;
    let projects = fixture.service.view().await.unwrap().projects;

    assert!(unknown.is_err());
    assert_eq!(granted.revision, revision + 1);
    assert!(stale.is_err());
    let may_send: Vec<(&str, bool)> = projects
        .iter()
        .map(|project| (project.id.as_str(), project.may_send))
        .collect();
    assert_eq!(may_send, [("atlas", false), ("vault", true)]);
    assert_eq!(projects[1].granted_by.as_deref(), Some("owner"));
}

#[tokio::test]
async fn old_decisions_migrate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite");
    let store = StateStore::open(&path).unwrap();
    store
        .call(|db, _| {
            let later: Vec<String> = db
                .prepare(
                    "SELECT name FROM sqlite_master WHERE type='table' AND (name LIKE 'decision%' OR name='price_ceiling_v1')",
                )?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for table in later {
                db.execute_batch(&format!("DROP TABLE {table}"))?;
            }
            db.execute_batch(SCHEMA.migrations[0])?;
            db.execute_batch(
                "INSERT INTO routing_decisions_v1 VALUES
                    ('answered','atlas','a1','old-model',10,'{\"proposed\":\"deep\",\"confidence\":0.93,\"reason\":\"answered\"}'),
                    ('low','atlas','a2','old-model',11,'{\"proposed\":null,\"confidence\":0.5,\"reason\":\"below-confidence-floor\"}'),
                    ('lost','atlas','a3','old-model',12,NULL),
                    ('refused','atlas','a4','old-model',13,'{\"proposed\":null,\"confidence\":null,\"reason\":\"provider-rejected\"}');
                 UPDATE routing_decisions_schema SET version=1;",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    drop(store);

    let reopened = StateStore::open(&path).unwrap();
    let service = DecisionService::open_with_catalog(
        reopened,
        Arc::new(SecretStore::new(StoreChoice::File {
            directory: dir.path().join("secrets"),
        })),
        catalog("https://p.example.test/v1"),
    )
    .await
    .unwrap();
    let decisions = service.decisions(10).await.unwrap();

    let migrated: Vec<(String, Outcome, ReasonCode, Option<String>)> = decisions
        .into_iter()
        .map(|decision| {
            (
                decision.item,
                decision.outcome,
                decision.reason,
                decision.proposed,
            )
        })
        .collect();
    assert_eq!(
        migrated,
        [
            (
                "refused".into(),
                Outcome::Failed,
                ReasonCode::HttpError,
                None
            ),
            (
                "lost".into(),
                Outcome::Uncertain,
                ReasonCode::PreviousCallUncertain,
                None
            ),
            (
                "low".into(),
                Outcome::Abstained,
                ReasonCode::BelowFloor,
                None
            ),
            (
                "answered".into(),
                Outcome::Answered,
                ReasonCode::Answered,
                Some("architecture".into())
            ),
        ]
    );
}

fn engine_sources(root: &std::path::Path) -> Vec<(std::path::PathBuf, String)> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                found.push((path, text));
            }
        }
    }
    found
}

#[test]
fn no_provider_address_in_engine_code() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let sources: Vec<_> = ["goblins-core", "goblinsd"]
        .iter()
        .flat_map(|name| engine_sources(&crates.join(name).join("src")))
        .collect();
    let embedded = ModelCatalog::embedded();
    let mut addresses = Vec::new();
    let mut model_ids = Vec::new();
    for provider in embedded.providers() {
        if let Some(api) = &provider.api {
            addresses.push(url::Url::parse(api).unwrap().host_str().unwrap().to_owned());
        }
        model_ids.extend(provider.models.iter().map(|model| model.id.clone()));
    }
    let registry: Value =
        serde_json::from_str(include_str!("../../agents/registry-seed.json")).unwrap();
    let agent_words: Vec<String> = registry["agents"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|agent| {
            [
                agent["id"].as_str().unwrap(),
                agent["name"].as_str().unwrap(),
            ]
        })
        .map(str::to_lowercase)
        .collect();
    let provider_words: Vec<String> = embedded
        .providers()
        .iter()
        .flat_map(|provider| [provider.id.to_lowercase(), provider.name.to_lowercase()])
        .collect();
    let decision_files = [
        "decision_model",
        "classification",
        "decision_api",
        "decide_command",
        "v1_import",
    ];

    let mut problems = Vec::new();
    for (path, text) in &sources {
        for needle in addresses.iter().chain(&model_ids) {
            if text.contains(needle.as_str()) {
                problems.push(format!("{} names {needle}", path.display()));
            }
        }
        let is_decision_file = path.components().any(|part| {
            decision_files
                .iter()
                .any(|name| part.as_os_str().to_string_lossy().starts_with(name))
        });
        if is_decision_file {
            let lower = text.to_lowercase();
            for word in provider_words.iter().chain(&agent_words) {
                let pattern = regex::Regex::new(&format!(r"\b{}\b", regex::escape(word))).unwrap();
                if pattern.is_match(&lower) {
                    problems.push(format!("{} names {word}", path.display()));
                }
            }
        }
    }

    assert!(!addresses.is_empty() && !model_ids.is_empty());
    assert!(problems.is_empty(), "{problems:#?}");
}

#[tokio::test]
async fn the_settings_reply_parses_against_the_web_fixture() {
    let server = StandIn::start(vec![chat_answer("debug", 0.9), Answer::status(500)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(4)).await;
    fixture
        .set_ceiling(Some(Ceiling {
            per_million: 5.0,
            currency: "USD".into(),
        }))
        .await
        .unwrap();
    fixture.turn_on(None).await;
    fixture
        .service
        .ask_kind("first", "atlas", "Fix the crash.")
        .await
        .unwrap();
    fixture
        .service
        .ask_kind("second", "atlas", "Add a page.")
        .await
        .unwrap();
    fixture
        .service
        .ask_kind("third", "vault", "Add a page.")
        .await
        .unwrap();

    let settings = json!({"decision_model": fixture.service.view().await.unwrap()});
    let decisions = json!({"decisions": fixture.service.decisions(20).await.unwrap()});

    shape::assert_fits(&settings, &shape::fixture("decision-model.json"));
    shape::assert_fits(&decisions, &shape::fixture("decision-model-decisions.json"));
}

async fn insert_unfinished(store: &StateStore, item: &str, brief: &str) {
    let (item, sent) = (item.to_owned(), digest(&task_ask(brief)));
    store
        .call(move |db, clock| {
            db.execute(
                "INSERT INTO decision_calls_v1(use,item,project_id,input_sha256,provider_id,model_id,started_at_ms,outcome,reason_code)
                 VALUES('kind',?1,'atlas',?2,'p','cheap',?3,'uncertain','previous_call_uncertain')",
                params![item, sent, clock.now_ms()],
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

async fn with_cap(fixture: &Fixture, cap: u32) {
    let settings = fixture.service.settings().await.unwrap();
    fixture
        .service
        .change(
            SettingsChange {
                revision: settings.revision,
                enabled: true,
                provider_id: settings.provider_id,
                model_id: settings.model_id,
                daily_cap: cap,
                confidence_floor: settings.confidence_floor,
                uses: settings.uses,
                lane_may_go_down: settings.lane_may_go_down,
            },
            ChangedBy::Owner,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn reservations_survive_reopen_and_do_not_repeat_uncertain_calls() {
    let server = StandIn::start(vec![chat_answer("build", 0.9), chat_answer("build", 0.9)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(1)).await;
    fixture.turn_on(None).await;
    with_cap(&fixture, 2).await;
    let brief = "Add a settings page.";
    insert_unfinished(&fixture.store, "first", brief).await;

    let restarted = fixture.reopen(&server.address).await;
    let again = restarted.ask_kind("first", "atlas", brief).await.unwrap();
    let second = restarted.ask_kind("second", "atlas", brief).await.unwrap();
    let third = restarted.ask_kind("third", "atlas", brief).await.unwrap();
    let rebound = restarted.ask_kind("first", "atlas", "Other words.").await;

    assert_eq!(again.class, None);
    assert_eq!(
        fixture.reason_of(&restarted, "first").await,
        ReasonCode::PreviousCallUncertain
    );
    assert_eq!(second.class, Some(TaskClass::Build));
    assert_eq!(third.class, None);
    assert_eq!(
        fixture.reason_of(&restarted, "third").await,
        ReasonCode::OverCap
    );
    assert!(rebound.is_err());
    assert_eq!(server.seen().len(), 1);
}

#[tokio::test]
async fn an_unfinished_call_is_uncertain_at_open_and_counted() {
    let fixture = fixture("https://p.example.test/v1").await;
    fixture.turn_on(None).await;
    insert_unfinished(&fixture.store, "crashed", "Add a page.").await;

    let reopened = fixture.reopen("https://p.example.test/v1").await;
    let window = reopened.view().await.unwrap().window;
    let decision = reopened
        .decision(Use::Kind, "crashed")
        .await
        .unwrap()
        .unwrap();
    let finished: Option<i64> = fixture
        .store
        .call(|db, _| {
            Ok(db.query_row(
                "SELECT finished_at_ms FROM decision_calls_v1 WHERE item='crashed'",
                [],
                |row| row.get(0),
            )?)
        })
        .await
        .unwrap();

    assert!(finished.is_some());
    assert_eq!((window.calls, window.uncertain), (1, 1));
    assert_eq!(decision.outcome, Outcome::Uncertain);
    assert_eq!(decision.reason, ReasonCode::PreviousCallUncertain);
}

#[tokio::test]
async fn a_reply_without_usage_counts_its_worst_case() {
    let without_usage = Answer::json(json!({
        "choices": [{"message": {"content": json!({"value": "build", "certainty": 0.9}).to_string()}}]
    }));
    let server = StandIn::start(vec![chat_answer("build", 0.9), without_usage]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(1)).await;
    fixture.turn_on(None).await;

    fixture
        .service
        .ask_kind("reported", "atlas", "Add a page.")
        .await
        .unwrap();
    fixture
        .service
        .ask_kind("unreported", "atlas", "Add a page.")
        .await
        .unwrap();
    let reported = fixture
        .service
        .decision(Use::Kind, "reported")
        .await
        .unwrap()
        .unwrap();
    let unreported = fixture
        .service
        .decision(Use::Kind, "unreported")
        .await
        .unwrap()
        .unwrap();
    let window = fixture.service.view().await.unwrap().window;

    let body_bytes = server.seen()[1].body.to_string().len() as f64;
    let worst_micros = (body_bytes * 0.1 + wire::MAX_OUTPUT_TOKENS as f64 * 0.3).ceil();
    assert_eq!(reported.cost_source, Some(CostSource::ReportedTokens));
    assert_eq!(reported.cost, Some(43.0 / 1_000_000.0));
    assert_eq!(unreported.cost_source, Some(CostSource::WorstCase));
    assert_eq!(unreported.cost, Some(worst_micros / 1_000_000.0));
    assert_eq!(window.spent, Some((43.0 + worst_micros) / 1_000_000.0));
}

#[tokio::test]
async fn an_ask_holding_a_stored_secret_is_not_sent() {
    let server = StandIn::start(vec![chat_answer("build", 0.9)]).await;
    let fixture = fixture(&server.address).await;
    let key = test_key(1);
    let variable = test_key(9);
    fixture.save_key("p", &key).await;
    fixture
        .secrets
        .write(
            &SecretAddress::variable("all", "SERVICE_PASSWORD"),
            &SecretValue::new(variable.clone()).unwrap(),
        )
        .await
        .unwrap();
    fixture
        .store
        .call(|db, _| {
            db.execute(
                "INSERT INTO environment_variables(scope,name,is_secret,value,agent_ids,updated_at_ms) VALUES('all','SERVICE_PASSWORD',1,NULL,'[]',0)",
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    fixture.turn_on(None).await;

    fixture
        .service
        .ask_kind(
            "key",
            "atlas",
            &format!("Fix the client; it sends {key} twice."),
        )
        .await
        .unwrap();
    fixture
        .service
        .ask_kind(
            "variable",
            "atlas",
            &format!("Fix sign in with {variable}."),
        )
        .await
        .unwrap();
    fixture
        .service
        .ask_kind("clean", "atlas", "Fix sign in.")
        .await
        .unwrap();

    assert_eq!(
        fixture.reason_of(&fixture.service, "key").await,
        ReasonCode::AskHeldSecret
    );
    assert_eq!(
        fixture.reason_of(&fixture.service, "variable").await,
        ReasonCode::AskHeldSecret
    );
    assert_eq!(server.seen().len(), 1);
    assert!(!server.seen()[0].raw.contains(&variable));
}

#[tokio::test]
async fn one_notice_per_failure_run() {
    let server = StandIn::start(vec![
        Answer::status(500),
        Answer::status(502),
        chat_answer("build", 0.9),
        Answer::status(429),
        Answer::status(402),
    ])
    .await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(1)).await;
    fixture.turn_on(None).await;

    for task in ["one", "two", "three", "four", "five"] {
        fixture
            .service
            .ask_kind(task, "atlas", "Add a page.")
            .await
            .unwrap();
    }
    let notices: Vec<String> = fixture
        .store
        .call(|db, _| {
            Ok(db
                .prepare("SELECT reason_code FROM decision_notices_v1 ORDER BY seq")?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
        .unwrap();
    let view = fixture.service.view().await.unwrap();

    assert_eq!(notices, ["http_error", "rate_limited"]);
    assert_eq!(view.state, ModelState::Failing);
    assert_eq!(view.last_failure.unwrap().reason, ReasonCode::RateLimited);
    assert_eq!(
        fixture.reason_of(&fixture.service, "five").await,
        ReasonCode::NoCredit
    );
}

#[tokio::test]
async fn the_key_is_absent_from_record_and_body() {
    let server = StandIn::start(vec![chat_answer("debug", 0.9), Answer::status(401)]).await;
    let fixture = fixture(&server.address).await;
    let key = test_key(6);
    fixture.save_key("p", &key).await;
    fixture.turn_on(None).await;

    fixture
        .service
        .ask_kind("one", "atlas", "Fix the crash.")
        .await
        .unwrap();
    fixture
        .service
        .ask_kind("two", "atlas", "Fix the other crash.")
        .await
        .unwrap();
    let stored: Vec<String> = fixture
        .store
        .call(|db, _| {
            let mut text = Vec::new();
            for table in [
                "decision_settings_v1",
                "decision_disclosure_v1",
                "decision_calls_v1",
                "decision_notices_v1",
            ] {
                let mut statement = db.prepare(&format!("SELECT * FROM {table}"))?;
                let columns = statement.column_count();
                let mut rows = statement.query([])?;
                while let Some(row) = rows.next()? {
                    for column in 0..columns {
                        text.push(match row.get_ref(column)? {
                            rusqlite::types::ValueRef::Text(bytes)
                            | rusqlite::types::ValueRef::Blob(bytes) => {
                                String::from_utf8_lossy(bytes).into_owned()
                            }
                            other => format!("{other:?}"),
                        });
                    }
                }
            }
            Ok(text)
        })
        .await
        .unwrap();
    let replies = json!({
        "view": fixture.service.view().await.unwrap(),
        "decisions": fixture.service.decisions(20).await.unwrap(),
    })
    .to_string();

    assert_eq!(
        fixture.reason_of(&fixture.service, "two").await,
        ReasonCode::KeyRejected
    );
    assert!(stored.iter().all(|value| !value.contains(&key)));
    assert!(!replies.contains(&key));
    for seen in server.seen() {
        assert!(!seen.body.to_string().contains(&key));
        assert_eq!(seen.raw.matches(key.as_str()).count(), 1);
    }
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    let target = StandIn::start(vec![chat_answer("build", 0.9)]).await;
    let mut redirect = Answer::status(307);
    redirect
        .headers
        .push(("Location", format!("{}/chat/completions", target.address)));
    let server = StandIn::start(vec![redirect]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(1)).await;
    fixture.turn_on(None).await;

    let answer = fixture
        .service
        .ask_kind("moved", "atlas", "Add a page.")
        .await
        .unwrap();

    assert_eq!(answer.class, None);
    assert_eq!(
        fixture.reason_of(&fixture.service, "moved").await,
        ReasonCode::HttpError
    );
    assert_eq!(server.seen().len(), 1);
    assert!(target.seen().is_empty());
}

fn stage_choice(
    wanted: &str,
    selected: &str,
    model: &str,
) -> crate::delivery_policy::DispatchChoice {
    crate::delivery_policy::DispatchChoice {
        wanted: wanted.into(),
        selected: selected.into(),
        profile_id: "main-account".into(),
        vendor: crate::integrations::HarnessVendor::Custom,
        model: model.into(),
        effort: Some(crate::delivery_policy::Effort::High),
        notes: vec![format!(
            "{selected}/main-account: eligible by catalog and configured policy"
        )],
    }
}

fn ordinary_checking() -> crate::checking::TaskTier {
    crate::checking::TaskTier {
        tier: crate::checking::CheckingTier::Deep,
        reasons: vec!["ordinary change with no risk path".into()],
        raises: vec![crate::checking::TierRaise {
            from: crate::checking::CheckingTier::Standard,
            to: crate::checking::CheckingTier::Deep,
            reasons: vec!["large diff: 512 lines exceeds 400".into()],
            gate_id: "verify".into(),
        }],
        skipped: Vec::new(),
    }
}

#[tokio::test]
async fn the_route_reply_parses_against_the_web_fixture() {
    let server = StandIn::start(vec![chat_answer("debug", 0.9)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(1)).await;
    fixture.turn_on(None).await;
    let asked = fixture
        .service
        .ask_kind("task-17", "atlas", "Add retries to the export job.")
        .await
        .unwrap();
    let settled = settle(Settling {
        rules: crate::classification::assess("Add retries to the export job."),
        declared: None,
        answered: asked.class,
        lane_may_go_down: true,
        tier: crate::checking::CheckingTier::Standard,
        policy: None,
    });
    fixture
        .service
        .record_route(
            asked.call_id,
            TaskClass::Build,
            settled.assessment.class,
            settled.effect,
        )
        .await
        .unwrap();
    let routing = std::collections::BTreeMap::from([
        ("plan".to_owned(), stage_choice("build", "build", "cheap")),
        (
            "review".to_owned(),
            stage_choice("verify", "alternate", "elsewhere"),
        ),
    ]);
    let checking = ordinary_checking();

    let decision = fixture
        .service
        .decision(Use::Kind, "task-17")
        .await
        .unwrap()
        .unwrap();
    let route = quest_route(RouteFacts {
        decision,
        routing: &routing,
        checking: &checking,
        policy: None,
        catalog: fixture.service.catalog(),
    })
    .unwrap();

    shape::assert_fits(
        &json!({"route": route}),
        &shape::fixture("quest-route.json"),
    );
    assert_eq!(
        (route.class, route.class_by, route.rules_class),
        (TaskClass::Debug, ClassBy::DecisionModel, TaskClass::Build)
    );
    let raised: Vec<(RaisedBy, crate::checking::CheckingTier)> = route
        .tier_raises
        .iter()
        .map(|raise| (raise.by, raise.to))
        .collect();
    assert_eq!(
        raised,
        [
            (RaisedBy::Rules, crate::checking::CheckingTier::Standard),
            (RaisedBy::Gate, crate::checking::CheckingTier::Deep)
        ]
    );
    let stages: Vec<&str> = route
        .stages
        .iter()
        .map(|stage| stage.stage.as_str())
        .collect();
    assert_eq!(stages, ["plan", "review"]);
}

#[test]
fn needs_are_null_without_a_catalog_fact() {
    let catalog = catalog("https://p.example.test/v1");
    let routing = std::collections::BTreeMap::from([
        ("plan".to_owned(), stage_choice("build", "build", "cheap")),
        (
            "implement".to_owned(),
            stage_choice("build", "build", "elsewhere"),
        ),
    ]);
    let checking = ordinary_checking();
    let decision = Decision {
        call_id: 1,
        use_: Use::Kind,
        item: "task".into(),
        task_id: Some("task".into()),
        project_id: "atlas".into(),
        at_ms: 0,
        model: None,
        outcome: Outcome::NotAsked,
        proposed: None,
        confidence: None,
        reason: ReasonCode::Off,
        rules_class: Some(TaskClass::Build),
        class: Some(TaskClass::Build),
        effect: None,
        cost: None,
        cost_source: None,
    };

    let route = quest_route(RouteFacts {
        decision,
        routing: &routing,
        checking: &checking,
        policy: None,
        catalog: &catalog,
    })
    .unwrap();

    let known: Vec<(&str, Option<f64>)> = route.stages[0]
        .needs
        .iter()
        .map(|need| (need.axis, need.model))
        .collect();
    assert_eq!(
        known,
        [
            ("coding", None),
            ("reasoning", None),
            ("speed", None),
            ("cost", Some(0.97)),
            ("context", None),
            ("tools", Some(1.0))
        ]
    );
    assert!(
        route.stages[1]
            .needs
            .iter()
            .all(|need| need.model.is_none())
    );
    assert_eq!(route.class_by, ClassBy::Rules);
    assert!(
        route.stages[0]
            .needs
            .iter()
            .all(|need| (0.0..=1.0).contains(&need.need))
    );
}

#[tokio::test]
async fn a_task_is_routed_by_its_rules_class_with_the_model_off() {
    let fixture = fixture("https://p.example.test/v1").await;

    let asked = fixture
        .service
        .ask_kind("quiet", "atlas", "Fix the crash.")
        .await
        .unwrap();
    let settled = settle(Settling {
        rules: crate::classification::assess("Fix the crash."),
        declared: None,
        answered: asked.class,
        lane_may_go_down: true,
        tier: crate::checking::CheckingTier::Standard,
        policy: None,
    });
    fixture
        .service
        .record_route(
            asked.call_id,
            TaskClass::Debug,
            settled.assessment.class,
            settled.effect,
        )
        .await
        .unwrap();
    let decision = fixture
        .service
        .decision(Use::Kind, "quiet")
        .await
        .unwrap()
        .unwrap();

    assert_eq!(decision.outcome, Outcome::NotAsked);
    assert_eq!(decision.reason, ReasonCode::Off);
    assert_eq!(decision.class, Some(TaskClass::Debug));
    assert_eq!(decision.rules_class, Some(TaskClass::Debug));
}

async fn with_ceo(fixture: &Fixture, turns: &[(&str, &str)]) {
    let turns: Vec<(String, String)> = turns
        .iter()
        .map(|(id, text)| ((*id).to_owned(), (*text).to_owned()))
        .collect();
    fixture
        .store
        .call(move |db, _| {
            db.execute("INSERT INTO harness_chats(id,stored) VALUES('ceo','{}')", [])?;
            db.execute(
                "INSERT INTO portfolio_ceo_v1(singleton,project_id,chat_id) VALUES(1,'atlas','ceo')",
                [],
            )?;
            for (ordinal, (id, text)) in turns.iter().enumerate() {
                db.execute(
                    "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES('ceo',?1,?2,?3)",
                    params![id, ordinal as i64, json!({"record": {"text": text, "state": "completed", "updated_at_ms": ordinal}}).to_string()],
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn the_ceo_turns_it_on_only_quoting_the_newest_owner_message() {
    let fixture = fixture("https://p.example.test/v1").await;
    let revision = fixture.service.settings().await.unwrap().revision;
    fixture.service.confirm_address(revision).await.unwrap();
    with_ceo(
        &fixture,
        &[
            ("owner-1", "Turn the decision model on please."),
            (
                "owner-2",
                "Also turn the decision model on, with its cap low.",
            ),
            ("ceo-wake-1", "Turn the decision model on please."),
        ],
    )
    .await;
    let switch = |args: Value| call_tool(&fixture.service, "goblins_decision_model_switch", args);

    let older =
        switch(json!({"on": true, "owner_words": "Turn the decision model on please."})).await;
    let unquoted = switch(json!({"on": true})).await;
    let newest = switch(
        json!({"on": true, "owner_words": "Also  turn the decision model on,   with its cap low."}),
    )
    .await
    .unwrap();
    switch(json!({"on": false})).await.unwrap();
    let replayed = switch(
        json!({"on": true, "owner_words": "Also turn the decision model on, with its cap low."}),
    )
    .await;
    let settings = fixture.service.settings().await.unwrap();

    assert!(older.is_err());
    assert!(unquoted.is_err());
    assert_eq!(newest["enabled"], json!(true));
    assert!(replayed.is_err());
    assert!(!settings.enabled);
    assert_eq!(settings.changed_by, ChangedBy::CeoAtOwnersMessage);
}

#[tokio::test]
async fn the_ceo_may_always_turn_it_off() {
    let fixture = fixture("https://p.example.test/v1").await;
    fixture.turn_on(None).await;
    with_ceo(&fixture, &[]).await;
    crate::away::Away::open(fixture.store.clone())
        .await
        .unwrap()
        .turn_on(crate::away::Requester::OwnerApi)
        .await
        .unwrap();

    let off = call_tool(
        &fixture.service,
        "goblins_decision_model_switch",
        json!({"on": false}),
    )
    .await
    .unwrap();

    assert_eq!(off["enabled"], json!(false));
    assert!(!fixture.service.settings().await.unwrap().enabled);
}

#[tokio::test]
async fn only_the_owner_changes_cap_model_or_projects() {
    let fixture = fixture("https://p.example.test/v1").await;
    let before = fixture.turn_on(None).await;
    with_ceo(&fixture, &[("owner-1", "Turn it on.")]).await;

    let widened = [
        (
            "goblins_decision_model_switch",
            json!({"on": true, "owner_words": "Turn it on.", "daily_cap": 1000}),
        ),
        (
            "goblins_decision_model_switch",
            json!({"on": false, "model_id": "dear"}),
        ),
        (
            "goblins_decision_model_switch",
            json!({"on": false, "project_ids": ["vault"]}),
        ),
        ("goblins_decision_model", json!({"daily_cap": 1000})),
        ("goblins_decision_model_set", json!({"daily_cap": 1000})),
        (
            "goblins_decision_model_propose",
            json!({"project_ids": ["vault"], "ceiling": 9}),
        ),
    ];
    let mut refused = Vec::new();
    for (tool, args) in widened {
        refused.push(call_tool(&fixture.service, tool, args).await.is_err());
    }
    let proposed = call_tool(
        &fixture.service,
        "goblins_decision_model_propose",
        json!({"model_id": "dear", "daily_cap": 999, "project_ids": ["vault"]}),
    )
    .await
    .unwrap();
    let after = fixture.service.settings().await.unwrap();
    let granted: Vec<String> = fixture
        .service
        .view()
        .await
        .unwrap()
        .projects
        .into_iter()
        .filter(|project| project.may_send)
        .map(|project| project.id)
        .collect();

    assert_eq!(refused, [true; 6]);
    assert_eq!(proposed["status"], json!("owner_review_required"));
    assert_eq!(
        (after.revision, after.daily_cap, after.model_id),
        (before.revision, before.daily_cap, None)
    );
    assert_eq!(granted, ["atlas"]);
    let names: Vec<&str> = tool_definitions()
        .iter()
        .map(|(name, _, _, _)| *name)
        .collect();
    assert!(
        names
            .iter()
            .all(|name| name.starts_with("goblins_decision_model") || *name == "goblins_triage")
    );
}

#[tokio::test]
async fn a_card_applies_exactly_what_it_showed() {
    let fixture = fixture("https://p.example.test/v1").await;
    fixture.turn_on(None).await;
    let card = fixture
        .service
        .propose_card(CardChanges {
            model_id: Some("dear".into()),
            daily_cap: Some(50),
            project_ids: vec!["vault".into()],
        })
        .await
        .unwrap();

    let wrong = fixture
        .service
        .settle_card(&card.id, "not the digest", true)
        .await;
    let untouched = fixture.service.settings().await.unwrap();
    let applied = fixture
        .service
        .settle_card(&card.id, &card.digest, true)
        .await
        .unwrap();
    let again = fixture
        .service
        .settle_card(&card.id, &card.digest, true)
        .await;
    let granted: Vec<String> = fixture
        .service
        .view()
        .await
        .unwrap()
        .projects
        .into_iter()
        .filter(|project| project.may_send)
        .map(|project| project.id)
        .collect();
    let second = fixture
        .service
        .propose_card(CardChanges {
            model_id: None,
            daily_cap: Some(70),
            project_ids: vec!["atlas".into()],
        })
        .await
        .unwrap();
    fixture.set_ceiling(None).await.unwrap();
    let stale = fixture
        .service
        .settle_card(&second.id, &second.digest, true)
        .await;
    let last = fixture.service.settings().await.unwrap();

    assert!(card.text.contains("Dear") && card.text.contains("50") && card.text.contains("Vault"));
    assert!(wrong.is_err());
    assert_eq!((untouched.model_id, untouched.daily_cap), (None, 10));
    assert_eq!(applied.model_id.as_deref(), Some("dear"));
    assert!(applied.model_is_owner_choice);
    assert_eq!(applied.daily_cap, 50);
    assert_eq!(applied.changed_by, ChangedBy::OwnerCard);
    assert!(again.is_err());
    assert_eq!(granted, ["vault"]);
    assert!(stale.is_err());
    assert_eq!(last.daily_cap, 50);
    assert!(fixture.service.cards().await.unwrap().is_empty());
}

#[tokio::test]
async fn no_card_while_away() {
    let fixture = fixture("https://p.example.test/v1").await;
    fixture.turn_on(None).await;
    crate::away::Away::open(fixture.store.clone())
        .await
        .unwrap()
        .turn_on(crate::away::Requester::OwnerApi)
        .await
        .unwrap();

    let refused = fixture
        .service
        .propose_card(CardChanges {
            model_id: None,
            daily_cap: Some(20),
            project_ids: vec![],
        })
        .await;

    assert!(refused.is_err());
    assert!(fixture.service.cards().await.unwrap().is_empty());
}

struct RecordingGh {
    calls: std::sync::Mutex<Vec<Vec<String>>>,
}

impl GhReader for RecordingGh {
    fn read<'a>(&'a self, _cwd: &'a std::path::Path, args: Vec<String>) -> GhFuture<'a> {
        self.calls.lock().unwrap().push(args.clone());
        Box::pin(async move {
            let reply = match (args[0].as_str(), args[1].as_str()) {
                ("repo", "view") => json!({"nameWithOwner": "acme/atlas"}),
                ("issue", "view") => {
                    json!({"number": 12, "title": "Export stalls", "body": "The export stalls on large files.", "state": "OPEN"})
                }
                ("pr", "list") => {
                    json!([{"number": 30, "title": "Stream the export", "mergedAt": "2026-12-01T00:00:00Z", "body": "Fixes #12 by streaming.", "files": [{"path": "src/export.rs"}]}])
                }
                ("issue", "list") => {
                    json!([{"number": 12, "title": "Export stalls", "state": "OPEN"}, {"number": 14, "title": "Export hangs", "state": "OPEN"}])
                }
                _ => Value::Null,
            };
            Ok(reply.to_string().into_bytes())
        })
    }
}

#[tokio::test]
async fn triage_never_closes_labels_or_comments() {
    let server = StandIn::start(vec![chat_answer("already_fixed", 0.95)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(1)).await;
    fixture.turn_on(None).await;
    let gh = Arc::new(RecordingGh {
        calls: std::sync::Mutex::new(Vec::new()),
    });
    let service = fixture.reopen(&server.address).await.with_gh(gh.clone());

    let report = service.triage("atlas", 12).await.unwrap();

    assert_eq!(report.issue, "acme/atlas#12");
    assert_eq!(report.proposal, Some(TriageAnswer::AlreadyFixed));
    assert_eq!(report.read_before_closing, ["acme/atlas#30 (pull request)"]);
    let calls = gh.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 4);
    for call in &calls {
        assert!(
            GH_READS
                .iter()
                .any(|read| read[0] == call[0] && read[1] == call[1]),
            "{call:?}"
        );
        assert!(
            call.iter().all(
                |arg| !["close", "edit", "comment", "--add-label", "delete", "merge"]
                    .contains(&arg.as_str())
            ),
            "{call:?}"
        );
    }
    let sent = server.seen()[0].body.to_string();
    assert!(sent.contains("mentions #12") && !sent.contains("Fixes #12"));
}

#[test]
fn triage_removes_closing_keywords() {
    let cases = [
        ("Fixes #12 by streaming.", "mentions #12 by streaming."),
        (
            "This closes acme/atlas#3 and resolves #4.",
            "This mentions acme/atlas#3 and mentions #4.",
        ),
        ("Resolved: #9", "mentions: #9"),
        (
            "A fix for the prefix, see #5.",
            "A fix for the prefix, see #5.",
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(without_closing_keywords(text), expected, "{text}");
    }
}

fn kind_items(labels: &[&str]) -> Vec<ScoreItem> {
    labels
        .iter()
        .enumerate()
        .map(|(index, label)| ScoreItem {
            id: format!("item-{index}"),
            project_id: "atlas".into(),
            input: format!("Fix the crash number {index} in the export job."),
            label: (*label).to_owned(),
        })
        .collect()
}

#[tokio::test]
async fn score_refuses_unknown_labels_first() {
    let server = StandIn::start(vec![chat_answer("debug", 0.9)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(1)).await;
    fixture.turn_on(None).await;
    let limits = ScoreLimits {
        budget_micros: 10_000,
        floor: 0.6,
    };

    let refused = fixture
        .service
        .score(Use::Kind, &kind_items(&["debug", "feature"]), limits)
        .await;
    let malformed = fixture
        .service
        .score(
            Use::Triage,
            &[ScoreItem {
                id: "a".into(),
                project_id: "atlas".into(),
                input: "{\"repository\":\"acme/atlas\"}".into(),
                label: "open".into(),
            }],
            limits,
        )
        .await;

    assert!(refused.is_err());
    assert!(malformed.is_err());
    assert!(server.seen().is_empty());
}

#[tokio::test]
async fn score_stops_before_the_budget() {
    let unreported = || {
        Answer::json(json!({
            "choices": [{"message": {"content": json!({"value": "debug", "certainty": 0.9}).to_string()}}]
        }))
    };
    let server = StandIn::start(vec![unreported(), unreported(), unreported(), unreported()]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(1)).await;
    fixture.turn_on(None).await;
    let limits = ScoreLimits {
        budget_micros: 1_500,
        floor: 0.6,
    };

    let report = fixture
        .service
        .score(Use::Kind, &kind_items(&["debug"; 4]), limits)
        .await
        .unwrap();

    let asked = server.seen().len();
    assert!(report.is_stopped_at_limit);
    assert!(asked >= 1 && report.unasked >= 1);
    assert_eq!(asked + report.unasked, 4);
    assert!(report.spent * 1_000_000.0 <= 1_500.0);
    assert_eq!(report.right_answered as usize, asked);
}

#[tokio::test]
async fn score_rejudges_reused_answers_at_this_floor() {
    let server = StandIn::start(vec![chat_answer("debug", 0.7)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(1)).await;
    fixture.turn_on(None).await;
    let items = kind_items(&["debug"]);
    let at = |floor| ScoreLimits {
        budget_micros: 100_000,
        floor,
    };

    let low = fixture
        .service
        .score(Use::Kind, &items, at(0.6))
        .await
        .unwrap();
    let high = fixture
        .service
        .score(Use::Kind, &items, at(0.9))
        .await
        .unwrap();

    assert_eq!((low.answered, low.abstained, low.right_answered), (1, 0, 1));
    assert_eq!(
        (high.answered, high.abstained, high.right_proposed),
        (0, 1, 1)
    );
    assert_eq!(server.seen().len(), 1);
}

async fn add_owner_turn(fixture: &Fixture, id: &str, text: &str) {
    let (id, text) = (id.to_owned(), text.to_owned());
    fixture
        .store
        .call(move |db, _| {
            let ordinal: i64 = db.query_row(
                "SELECT COALESCE(MAX(ordinal),-1)+1 FROM harness_turns WHERE chat_id='ceo'",
                [],
                |row| row.get(0),
            )?;
            db.execute(
                "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES('ceo',?1,?2,?3)",
                params![id, ordinal, json!({"record": {"text": text, "state": "completed", "updated_at_ms": ordinal}}).to_string()],
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn the_ceo_switch_needs_the_owners_newest_unused_words_about_the_decision_model() {
    let fixture = fixture("https://p.example.test/v1").await;
    with_ceo(
        &fixture,
        &[("owner-1", "Please turn the decision model on.")],
    )
    .await;
    let revision = fixture.service.settings().await.unwrap().revision;
    fixture.service.confirm_address(revision).await.unwrap();
    let switch = |words: &str| {
        call_tool(
            &fixture.service,
            "goblins_decision_model_switch",
            json!({"on": true, "owner_words": words}),
        )
    };

    let before_the_last_change = switch("Please turn the decision model on.").await;
    add_owner_turn(&fixture, "owner-2", "Keep the cap low and carry on.").await;
    let unrelated = switch("Keep the cap low and carry on.").await;
    add_owner_turn(&fixture, "owner-3", "Turn the decision model on.").await;
    add_owner_turn(&fixture, "owner-4", "Thanks.").await;
    let not_newest = switch("Turn the decision model on.").await;
    add_owner_turn(&fixture, "owner-5", "Turn the Decision Model on now.").await;
    let accepted = switch("Turn the Decision Model on now.").await.unwrap();
    call_tool(
        &fixture.service,
        "goblins_decision_model_switch",
        json!({"on": false}),
    )
    .await
    .unwrap();
    let used = switch("Turn the Decision Model on now.").await;
    add_owner_turn(&fixture, "owner-6", "Switch JEV back on.").await;
    let by_its_name = switch("Switch JEV back on.").await.unwrap();
    let switches: i64 = fixture
        .store
        .call(|db, _| {
            Ok(
                db.query_row("SELECT count(*) FROM decision_switches_v1", [], |row| {
                    row.get(0)
                })?,
            )
        })
        .await
        .unwrap();

    assert!(before_the_last_change.is_err());
    assert!(unrelated.is_err());
    assert!(not_newest.is_err());
    assert_eq!(accepted["enabled"], json!(true));
    assert!(used.is_err());
    assert_eq!(by_its_name["enabled"], json!(true));
    assert_eq!(switches, 2);
}

struct HostileGh {
    calls: std::sync::Mutex<Vec<Vec<String>>>,
    title: String,
}

impl GhReader for HostileGh {
    fn read<'a>(&'a self, _cwd: &'a std::path::Path, args: Vec<String>) -> GhFuture<'a> {
        self.calls.lock().unwrap().push(args.clone());
        Box::pin(async move {
            let reply = match (args[0].as_str(), args[1].as_str()) {
                ("repo", "view") => json!({"nameWithOwner": "acme/atlas"}),
                ("issue", "view") => {
                    json!({"number": 12, "title": self.title, "body": "The export stalls on large files.", "state": "OPEN"})
                }
                ("pr", "list") => json!([]),
                ("issue", "list") => json!([
                    {"number": 14, "title": "Export hangs", "state": "OPEN", "url": "https://github.com/acme/atlas/issues/14"},
                    {"number": 99, "title": "Payroll export for the other team", "state": "OPEN", "url": "https://github.com/other/private/issues/99"},
                    {"number": 15, "title": "Export is slow", "state": "OPEN"}
                ]),
                _ => Value::Null,
            };
            Ok(reply.to_string().into_bytes())
        })
    }
}

#[tokio::test]
async fn triage_searches_only_the_projects_own_repository() {
    let server = StandIn::start(vec![chat_answer("duplicate", 0.95)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(1)).await;
    fixture.turn_on(None).await;
    let qualifiers = [
        "repo:other/private",
        "org:other",
        "user:other",
        "owner:other",
        "is:closed",
        "is:private",
        "in:body",
        "label:\"security\"",
        "author:someone",
        "assignee:someone",
        "mentions:someone",
        "involves:someone",
        "state:closed",
        "sort:created-desc",
        "-label:wontfix",
        "OR",
        "NOT",
    ];
    let gh = Arc::new(HostileGh {
        calls: std::sync::Mutex::new(Vec::new()),
        title: format!("Export stalls {}", qualifiers.join(" ")),
    });
    let service = fixture.reopen(&server.address).await.with_gh(gh.clone());

    let report = service.triage("atlas", 12).await.unwrap();

    let calls = gh.calls.lock().unwrap().clone();
    let search = calls
        .iter()
        .find(|call| call[0] == "issue" && call[1] == "list")
        .and_then(|call| {
            call.iter()
                .position(|arg| arg == "--search")
                .map(|at| call[at + 1].clone())
        })
        .unwrap();
    assert!(
        search.chars().all(|character| character.is_lowercase()
            || character.is_ascii_digit()
            || character == ' '),
        "{search}"
    );
    assert!(
        search.starts_with("export stalls repo other private org other"),
        "{search}"
    );
    let sent = server.seen()[0].body.to_string();
    assert!(sent.contains("Export hangs") && !sent.contains("Payroll export"));
    assert_eq!(report.proposal, Some(TriageAnswer::Duplicate));
    assert_eq!(report.read_before_closing, ["acme/atlas#14 (issue)"]);
}

#[tokio::test]
async fn a_card_says_when_its_model_is_over_the_ceiling_or_unpriced() {
    let fixture = fixture("https://p.example.test/v1").await;
    fixture.turn_on(None).await;
    fixture
        .set_ceiling(Some(Ceiling {
            per_million: 1.0,
            currency: "USD".into(),
        }))
        .await
        .unwrap();
    let card = |model: &str| {
        fixture.service.propose_card(CardChanges {
            model_id: Some(model.into()),
            daily_cap: None,
            project_ids: vec!["atlas".into()],
        })
    };

    let cheap = card("cheap").await.unwrap();
    let dear = card("dear").await.unwrap();
    let unpriced = card("one").await.unwrap();

    assert!(
        cheap
            .text
            .contains("ask Cheap at 0.1 USD in and 0.3 USD out per million tokens,"),
        "{}",
        cheap.text
    );
    assert!(!cheap.text.contains("ceiling"), "{}", cheap.text);
    assert!(
        dear.text
            .contains("which is over the price ceiling of 1 USD per million tokens"),
        "{}",
        dear.text
    );
    assert!(
        unpriced
            .text
            .contains("has no listed price, so what it spends cannot be bounded in money"),
        "{}",
        unpriced.text
    );
}

#[tokio::test]
async fn the_settings_reply_bounds_a_day_in_money_or_says_it_cannot() {
    let fixture = fixture("https://p.example.test/v1").await;
    let priced_settings = fixture.turn_on(Some("cheap")).await;
    let priced = serde_json::to_value(fixture.service.view().await.unwrap()).unwrap();
    fixture
        .service
        .change(
            SettingsChange {
                revision: priced_settings.revision,
                enabled: true,
                provider_id: Some("p".into()),
                model_id: Some("one".into()),
                daily_cap: 10,
                confidence_floor: 0.8,
                uses: Uses {
                    kind: true,
                    triage: true,
                },
                lane_may_go_down: true,
            },
            ChangedBy::Owner,
        )
        .await
        .unwrap();
    let unpriced = serde_json::to_value(fixture.service.view().await.unwrap()).unwrap();

    let per_call = priced["window"]["worst_case_per_call"].as_f64().unwrap();
    let per_day = priced["window"]["worst_case_per_day"].as_f64().unwrap();
    assert!((per_day - per_call * 10.0).abs() < 1e-9, "{priced:#}");
    assert_eq!(priced["window"]["is_spend_bounded"], json!(true));
    assert_eq!(unpriced["window"]["is_spend_bounded"], json!(false));
    assert!(unpriced["window"].get("worst_case_per_day").is_none());
    assert!(unpriced["window"].get("worst_case_per_call").is_none());
    for reply in [priced, unpriced] {
        shape::assert_fits(
            &json!({"decision_model": reply}),
            &shape::fixture("decision-model.json"),
        );
    }
}

#[tokio::test]
async fn pressing_apply_and_decline_together_settles_a_card_once() {
    for is_apply_first in [true, false] {
        let fixture = fixture("https://p.example.test/v1").await;
        let before = fixture.turn_on(None).await;
        let card = fixture
            .service
            .propose_card(CardChanges {
                model_id: Some("dear".into()),
                daily_cap: Some(50),
                project_ids: vec!["vault".into()],
            })
            .await
            .unwrap();

        let (first, second) = tokio::join!(
            fixture
                .service
                .settle_card(&card.id, &card.digest, is_apply_first),
            fixture
                .service
                .settle_card(&card.id, &card.digest, !is_apply_first),
        );
        let after = fixture.service.settings().await.unwrap();
        let card_id = card.id.clone();
        let state: String = fixture
            .store
            .call(move |db, _| {
                Ok(db.query_row(
                    "SELECT state FROM decision_cards_v1 WHERE id=?1",
                    [card_id],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap();

        assert_eq!(
            u8::from(first.is_ok()) + u8::from(second.is_ok()),
            1,
            "{first:?} {second:?}"
        );
        match state.as_str() {
            "applied" => {
                assert_eq!(after.daily_cap, 50);
                assert_eq!(after.revision, before.revision + 1);
            }
            "declined" => {
                assert_eq!(after.daily_cap, before.daily_cap);
                assert_eq!(after.revision, before.revision);
            }
            other => panic!("the card was left {other}"),
        }
    }
}

#[tokio::test]
async fn a_switch_off_or_a_revoked_grant_before_the_reservation_sends_nothing() {
    for is_revoking in [false, true] {
        let server = StandIn::start(vec![chat_answer("debug", 0.9)]).await;
        let fixture = fixture(&server.address).await;
        fixture.save_key("p", &test_key(6)).await;
        let on = fixture.turn_on(None).await;
        let (reached, release) = fixture.service.pause_after_the_gate_reads().await;
        let stop = async {
            reached.await.unwrap();
            if is_revoking {
                fixture
                    .service
                    .grant(on.revision, vec![], ChangedBy::Owner)
                    .await
                    .unwrap();
            } else {
                fixture
                    .service
                    .change(
                        SettingsChange {
                            revision: on.revision,
                            enabled: false,
                            provider_id: Some("p".into()),
                            model_id: None,
                            daily_cap: 10,
                            confidence_floor: 0.8,
                            uses: Uses {
                                kind: true,
                                triage: true,
                            },
                            lane_may_go_down: true,
                        },
                        ChangedBy::Owner,
                    )
                    .await
                    .unwrap();
            }
            release.send(()).unwrap();
        };

        let (answer, ()) = tokio::join!(
            fixture
                .service
                .ask_kind("raced", "atlas", "Fix the crash in the upload list."),
            stop
        );

        assert_eq!(answer.unwrap().class, None);
        assert!(server.seen().is_empty());
        assert_eq!(
            fixture.reason_of(&fixture.service, "raced").await,
            if is_revoking {
                ReasonCode::NotGranted
            } else {
                ReasonCode::Off
            }
        );
    }
}

#[tokio::test]
async fn the_ceo_cannot_turn_it_on_at_a_moved_address_until_the_owner_confirms() {
    let fixture = fixture("https://old.example.test/v1").await;
    let on = fixture.turn_on(None).await;
    fixture
        .service
        .change(
            SettingsChange {
                revision: on.revision,
                enabled: false,
                provider_id: Some("p".into()),
                model_id: None,
                daily_cap: 10,
                confidence_floor: 0.8,
                uses: Uses {
                    kind: true,
                    triage: true,
                },
                lane_may_go_down: true,
            },
            ChangedBy::Owner,
        )
        .await
        .unwrap();
    with_ceo(&fixture, &[]).await;
    let moved = fixture.reopen("https://new.example.test/v1").await;
    let switch = |words: &'static str| {
        call_tool(
            &moved,
            "goblins_decision_model_switch",
            json!({"on": true, "owner_words": words}),
        )
    };

    add_owner_turn(&fixture, "owner-1", "Turn the decision model back on.").await;
    let refused = switch("Turn the decision model back on.").await;
    let unchanged = moved.settings().await.unwrap();
    moved.confirm_address(unchanged.revision).await.unwrap();
    add_owner_turn(&fixture, "owner-2", "Now turn the decision model on.").await;
    let accepted = switch("Now turn the decision model on.").await.unwrap();
    let settings = moved.settings().await.unwrap();

    assert!(refused.is_err());
    assert!(!unchanged.enabled);
    assert_eq!(
        unchanged.address.as_deref(),
        Some("https://old.example.test/v1")
    );
    assert_eq!(accepted["enabled"], json!(true));
    assert_eq!(
        settings.address.as_deref(),
        Some("https://new.example.test/v1")
    );
}

#[tokio::test]
async fn score_refuses_too_many_items_or_a_long_input_before_any_call() {
    let server = StandIn::start(vec![]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(7)).await;
    fixture.turn_on(None).await;
    let limits = ScoreLimits {
        budget_micros: 1_000_000_000,
        floor: 0.8,
    };
    let many: Vec<ScoreItem> = (0..301)
        .map(|index| ScoreItem {
            id: format!("item-{index}"),
            project_id: "atlas".into(),
            input: format!("Fix the crash number {index}."),
            label: "debug".into(),
        })
        .collect();
    let mut long = kind_items(&["debug", "debug"]);
    long[1].input = "word ".repeat(3000);

    let too_many = fixture.service.score(Use::Kind, &many, limits).await;
    let too_long = fixture.service.score(Use::Kind, &long, limits).await;

    let too_many = format!("{:#}", too_many.unwrap_err());
    assert!(too_many.contains("300"), "{too_many}");
    let too_long = format!("{:#}", too_long.unwrap_err());
    assert!(too_long.contains("item-1"), "{too_long}");
    assert!(server.seen().is_empty());
}

#[tokio::test]
async fn score_counts_the_worst_case_when_usage_is_missing_or_implausible() {
    let content = json!({"value": "debug", "certainty": 0.9}).to_string();
    let server = StandIn::start(vec![
        Answer::json(json!({"choices": [{"message": {"content": content.clone()}}]})),
        Answer::json(json!({
            "choices": [{"message": {"content": content}}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1}
        })),
    ])
    .await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(7)).await;
    fixture.turn_on(Some("cheap")).await;
    let limits = ScoreLimits {
        budget_micros: 10_000_000,
        floor: 0.8,
    };

    let report = fixture
        .service
        .score(Use::Kind, &kind_items(&["debug", "debug"]), limits)
        .await
        .unwrap();

    let worst: f64 = server
        .seen()
        .iter()
        .map(|seen| {
            (seen.body.to_string().len() as f64 * 0.1 + wire::MAX_OUTPUT_TOKENS as f64 * 0.3).ceil()
        })
        .sum();
    assert_eq!(server.seen().len(), 2);
    assert_eq!(report.spent, worst / 1_000_000.0);
}

#[tokio::test]
async fn old_scores_are_pruned_with_the_other_tables() {
    let fixture = fixture("https://p.example.test/v1").await;

    let kept: Vec<String> = fixture
        .store
        .call(|db, clock| {
            let now = clock.now_ms();
            db.execute(
                "INSERT INTO decision_scores_v1(use,model_id,input_sha256,item,outcome,counted_micros,ms,at_ms)
                 VALUES('kind','cheap','a','old','failed',0,0,?1),('kind','cheap','b','new','failed',0,0,?2)",
                params![now - KEEP_CALLS_MS - 1, now],
            )?;
            prune(db, now)?;
            Ok(db
                .prepare("SELECT item FROM decision_scores_v1")?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
        .unwrap();

    assert_eq!(kept, ["new"]);
}

#[tokio::test]
async fn a_brief_holding_a_credential_shape_is_not_sent() {
    let server = StandIn::start(vec![chat_answer("build", 0.9)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(8)).await;
    fixture.turn_on(None).await;
    let access_key_id = format!(
        "{}{}",
        ["AK", "IA"].concat(),
        test_key(1)[..16].to_ascii_uppercase()
    );
    let forge_token = format!("{}{}", ["gh", "p_"].concat(), &test_key(2)[..36]);
    let key_header = ["-----BEGIN RSA ", "PRIVATE", " KEY-----"].concat();
    let connection = format!("{}://app:{}@db.internal:5432/app", "postgres", test_key(3));
    let briefs = [
        format!("Rotate the deploy user {access_key_id} after the release."),
        format!("Use {forge_token} for the mirror."),
        format!("Install this key on the runner:\n{key_header}\nMIIEow"),
        format!("Point the service at {connection} and restart it."),
    ];

    for (index, brief) in briefs.iter().enumerate() {
        let task = format!("held-{index}");
        let answer = fixture
            .service
            .ask_kind(&task, "atlas", brief)
            .await
            .unwrap();
        assert_eq!(answer.class, None, "{brief}");
        assert_eq!(
            fixture.reason_of(&fixture.service, &task).await,
            ReasonCode::AskHeldSecret,
            "{brief}"
        );
    }
    let plain = fixture
        .service
        .ask_kind(
            "plain",
            "atlas",
            "Add basic auth and a bearer token check to the admin page.",
        )
        .await
        .unwrap();

    assert_eq!(plain.class, Some(TaskClass::Build));
    assert_eq!(server.seen().len(), 1);
}

#[tokio::test]
async fn eight_stale_cards_do_not_block_a_new_proposal() {
    let fixture = fixture("https://p.example.test/v1").await;
    fixture.turn_on(None).await;
    for cap in 0..8 {
        fixture
            .service
            .propose_card(CardChanges {
                model_id: None,
                daily_cap: Some(20 + cap),
                project_ids: vec![],
            })
            .await
            .unwrap();
    }
    fixture.set_ceiling(None).await.unwrap();

    let fresh = fixture
        .service
        .propose_card(CardChanges {
            model_id: None,
            daily_cap: Some(99),
            project_ids: vec![],
        })
        .await
        .unwrap();
    let shown = fixture.service.cards().await.unwrap();

    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].id, fresh.id);
}

#[tokio::test]
async fn housekeeping_prunes_old_cards_switches_scores_and_not_asked_calls() {
    let fixture = fixture("https://p.example.test/v1").await;

    fixture
        .store
        .call(|db, clock| {
            let now = clock.now_ms();
            let old = now - KEEP_CALLS_MS - 1;
            db.execute(
                "INSERT INTO decision_cards_v1(id,created_at_ms,settings_revision,digest,text,changes,state,settled_at_ms)
                 VALUES('old-card',?1,1,'d','t','{\"project_ids\":[]}','declined',?1),
                       ('new-card',?2,1,'d','t','{\"project_ids\":[]}','declined',?2)",
                params![old, now],
            )?;
            db.execute(
                "INSERT INTO decision_switches_v1(chat_id,turn_id,at_ms) VALUES('ceo','old-switch',?1),('ceo','new-switch',?2)",
                params![old, now],
            )?;
            db.execute(
                "INSERT INTO decision_scores_v1(use,model_id,input_sha256,item,outcome,counted_micros,ms,at_ms)
                 VALUES('kind','cheap','a','old-score','failed',0,0,?1),('kind','cheap','b','new-score','failed',0,0,?2)",
                params![old, now],
            )?;
            db.execute(
                "INSERT INTO decision_calls_v1(use,item,project_id,input_sha256,started_at_ms,finished_at_ms,outcome,reason_code)
                 VALUES('kind','old-call','atlas','a',?1,?1,'not_asked','off'),('kind','new-call','atlas','b',?2,?2,'not_asked','off')",
                params![old, now],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    fixture.service.housekeep().await.unwrap();
    let kept: Vec<String> = fixture
        .store
        .call(|db, _| {
            Ok(db
                .prepare(
                    "SELECT id FROM decision_cards_v1 UNION ALL SELECT turn_id FROM decision_switches_v1
                     UNION ALL SELECT item FROM decision_scores_v1 UNION ALL SELECT item FROM decision_calls_v1",
                )?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
        .unwrap();

    assert_eq!(kept, ["new-card", "new-switch", "new-score", "new-call"]);
}

#[tokio::test]
async fn a_card_names_each_projects_path() {
    let fixture = fixture("https://p.example.test/v1").await;
    fixture.turn_on(None).await;

    let card = fixture
        .service
        .propose_card(CardChanges {
            model_id: None,
            daily_cap: None,
            project_ids: vec!["atlas".into(), "vault".into()],
        })
        .await
        .unwrap();

    assert!(
        card.text.contains(
            "send briefs from these projects:\n- Atlas (/work/atlas)\n- Vault (/work/vault)"
        ),
        "{}",
        card.text
    );
}

#[tokio::test]
async fn a_stale_ceiling_write_is_refused_like_a_stale_settings_write() {
    let fixture = fixture("https://p.example.test/v1").await;
    let read = fixture.service.settings().await.unwrap().revision;
    let ceiling = Ceiling {
        per_million: 1.0,
        currency: "USD".into(),
    };
    fixture
        .service
        .set_ceiling(Some(ceiling.clone()), read)
        .await
        .unwrap();

    let stale_ceiling = fixture.service.set_ceiling(None, read).await.unwrap_err();
    let stale_change = fixture
        .service
        .change(
            SettingsChange {
                revision: read,
                enabled: false,
                provider_id: None,
                model_id: None,
                daily_cap: 10,
                confidence_floor: 0.8,
                uses: Uses {
                    kind: true,
                    triage: false,
                },
                lane_may_go_down: true,
            },
            ChangedBy::Owner,
        )
        .await
        .unwrap_err();

    assert_eq!(stale_ceiling.to_string(), stale_change.to_string());
    assert_eq!(fixture.service.view().await.unwrap().ceiling, Some(ceiling));
}

#[tokio::test]
async fn an_older_card_never_grants_again_a_project_revoked_since() {
    let fixture = fixture("https://p.example.test/v1").await;
    let on = fixture.turn_on(None).await;
    let both = fixture
        .service
        .grant(
            on.revision,
            vec!["atlas".into(), "vault".into()],
            ChangedBy::Owner,
        )
        .await
        .unwrap();
    let card = fixture
        .service
        .propose_card(CardChanges {
            model_id: None,
            daily_cap: Some(30),
            project_ids: vec!["atlas".into(), "vault".into()],
        })
        .await
        .unwrap();
    let revoked = fixture
        .service
        .grant(both.revision, vec!["atlas".into()], ChangedBy::Owner)
        .await
        .unwrap();
    let card_id = card.id.clone();
    let revision = revoked.revision;
    fixture
        .store
        .call(move |db, _| {
            db.execute(
                "INSERT INTO decision_cards_v1(id,created_at_ms,settings_revision,digest,text,changes,state)
                 SELECT 'forged',created_at_ms,?2,digest,text,changes,'pending' FROM decision_cards_v1 WHERE id=?1",
                params![card_id, revision],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let forged = fixture
        .service
        .settle_card("forged", &card.digest, true)
        .await;
    let older = fixture
        .service
        .settle_card(&card.id, &card.digest, true)
        .await;
    let settings = fixture.service.settings().await.unwrap();
    let granted: Vec<String> = fixture
        .service
        .view()
        .await
        .unwrap()
        .projects
        .into_iter()
        .filter(|project| project.may_send)
        .map(|project| project.id)
        .collect();
    let replacement = fixture
        .service
        .propose_card(CardChanges {
            model_id: None,
            daily_cap: Some(30),
            project_ids: vec!["atlas".into(), "vault".into()],
        })
        .await
        .unwrap();

    assert!(forged.is_err());
    assert!(older.is_err());
    assert_eq!(granted, ["atlas"]);
    assert_eq!(
        (settings.revision, settings.daily_cap),
        (revoked.revision, revoked.daily_cap)
    );
    assert_ne!(replacement.digest, card.digest);
    let shown: Vec<String> = fixture
        .service
        .cards()
        .await
        .unwrap()
        .into_iter()
        .map(|card| card.id)
        .collect();
    assert!(shown.contains(&replacement.id) && !shown.contains(&card.id));
}

#[tokio::test]
async fn the_ceo_switch_needs_one_plain_sentence_asking_for_that_direction() {
    let fixture = fixture("https://p.example.test/v1").await;
    let revision = fixture.service.settings().await.unwrap().revision;
    fixture.service.confirm_address(revision).await.unwrap();
    with_ceo(&fixture, &[]).await;
    let asks = [
        (true, "Do not turn on the decision model.", false),
        (true, "Turn the decision model off.", false),
        (true, "Should I turn on JEV?", false),
        (true, "Turn on the decision. Model answers can wait.", false),
        (true, "I don't want the decision model on.", false),
        (true, "Never use JEV for this.", false),
        (true, "Use JEV without a cap.", false),
        (true, "Turn the decision model on and off again.", false),
        (true, "Turn the decision model on.", true),
        (false, "Turn the decision model on.", false),
        (false, "Do not turn the decision model off.", false),
        (false, "Should I turn off JEV?", false),
        (false, "Turn the decision model off.", true),
    ];

    for (index, (on, words, is_accepted)) in asks.into_iter().enumerate() {
        add_owner_turn(&fixture, &format!("owner-{index}"), words).await;
        let switched = call_tool(
            &fixture.service,
            "goblins_decision_model_switch",
            json!({"on": on, "owner_words": words}),
        )
        .await;
        let enabled = fixture.service.settings().await.unwrap().enabled;

        match switched {
            Ok(reply) => {
                assert!(is_accepted, "{on} {words}: {reply}");
                assert_eq!(enabled, on, "{words}");
            }
            Err(error) => {
                assert!(!is_accepted, "{on} {words}: {error:#}");
                assert!(
                    format!("{error:#}").contains("press the decision model switch in Settings"),
                    "{words}: {error:#}"
                );
                assert_eq!(enabled, !on, "{words}");
            }
        }
    }
}

#[tokio::test]
async fn a_settings_change_before_the_reservation_sends_nothing() {
    let server = StandIn::start(vec![chat_answer("debug", 0.9)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(6)).await;
    let on = fixture.turn_on(None).await;
    let (reached, release) = fixture.service.pause_after_the_gate_reads().await;

    let (answer, ceiling) = tokio::join!(
        fixture
            .service
            .ask_kind("raced", "atlas", "Fix the crash in the upload list."),
        async {
            reached.await.unwrap();
            let ceiling = fixture
                .service
                .set_ceiling(
                    Some(Ceiling {
                        per_million: 5.0,
                        currency: "USD".into(),
                    }),
                    on.revision,
                )
                .await;
            release.send(()).unwrap();
            ceiling
        },
    );

    ceiling.unwrap();
    assert_eq!(answer.unwrap().class, None);
    assert!(server.seen().is_empty());
    assert_eq!(
        fixture.reason_of(&fixture.service, "raced").await.name(),
        "settings_changed"
    );
}

#[tokio::test]
async fn score_goes_through_the_gate() {
    let server = StandIn::start(vec![chat_answer("debug", 0.9), chat_answer("debug", 0.9)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(7)).await;
    let limits = ScoreLimits {
        budget_micros: 1_000_000,
        floor: 0.8,
    };
    let on = fixture.turn_on(None).await;
    let off = |revision: i64, model_id: Option<&str>, enabled: bool| SettingsChange {
        revision,
        enabled,
        provider_id: Some("p".into()),
        model_id: model_id.map(Into::into),
        daily_cap: 10,
        confidence_floor: 0.8,
        uses: Uses {
            kind: true,
            triage: true,
        },
        lane_may_go_down: true,
    };
    fixture
        .service
        .change(off(on.revision, None, false), ChangedBy::Owner)
        .await
        .unwrap();

    let while_off = fixture
        .service
        .score(Use::Kind, &kind_items(&["debug"]), limits)
        .await;
    fixture.turn_on(None).await;
    let mut elsewhere = kind_items(&["debug"]);
    elsewhere[0].project_id = "vault".into();
    let ungranted = fixture.service.score(Use::Kind, &elsewhere, limits).await;
    with_cap(&fixture, 1).await;
    let capped = fixture
        .service
        .score(Use::Kind, &kind_items(&["debug", "debug"]), limits)
        .await
        .unwrap();
    let revision = fixture.service.settings().await.unwrap().revision;
    fixture
        .service
        .change(off(revision, Some("one"), true), ChangedBy::Owner)
        .await
        .unwrap();
    let unpriced = fixture
        .service
        .score(Use::Kind, &kind_items(&["build"]), limits)
        .await;

    assert!(format!("{:#}", while_off.unwrap_err()).contains("decision model is off"),);
    assert!(format!("{:#}", ungranted.unwrap_err()).contains("vault"));
    assert!(capped.is_stopped_at_limit);
    assert_eq!((capped.unasked, capped.answered), (1, 1));
    assert!(format!("{:#}", unpriced.unwrap_err()).contains("no listed price"));
    assert_eq!(server.seen().len(), 1);
    let window = fixture.service.view().await.unwrap().window;
    assert_eq!(window.calls, 1);
}

#[tokio::test]
async fn a_brief_holding_a_provider_key_shape_is_not_sent() {
    let server = StandIn::start(vec![chat_answer("build", 0.9)]).await;
    let fixture = fixture(&server.address).await;
    fixture.save_key("p", &test_key(8)).await;
    fixture.turn_on(None).await;
    let keys = [
        format!("{}{}", ["s", "k-"].concat(), "a".repeat(32)),
        format!("{}{}", ["AI", "za"].concat(), "a".repeat(35)),
        format!("{}{}", ["xo", "xb-"].concat(), "1".repeat(24)),
        format!("{}{}", ["np", "m_"].concat(), "a".repeat(36)),
        format!("{}{}", ["h", "f_"].concat(), "a".repeat(34)),
    ];

    for (index, key) in keys.iter().enumerate() {
        let task = format!("key-{index}");
        let answer = fixture
            .service
            .ask_kind(
                &task,
                "atlas",
                &format!("Configure the client with {key} today."),
            )
            .await
            .unwrap();
        assert_eq!(answer.class, None, "{index}");
        assert_eq!(
            fixture.reason_of(&fixture.service, &task).await,
            ReasonCode::AskHeldSecret,
            "{index}"
        );
    }
    let plain = fixture
        .service
        .ask_kind(
            "plain",
            "atlas",
            "Use sk-learn, the hf_hub client and npm_config_prefix in the build step.",
        )
        .await
        .unwrap();

    assert_eq!(plain.class, Some(TaskClass::Build));
    assert_eq!(server.seen().len(), 1);
}

#[tokio::test]
async fn an_owner_message_older_than_the_upgrade_does_not_switch_it_on() {
    let fixture = fixture("https://p.example.test/v1").await;
    with_ceo(&fixture, &[("owner-1", "Turn the decision model on.")]).await;
    let revision = fixture.service.settings().await.unwrap().revision;
    fixture.service.confirm_address(revision).await.unwrap();
    fixture
        .store
        .call(|db, _| {
            db.execute_batch(
                "UPDATE decision_settings_v1 SET turns_seen=0;
                 UPDATE routing_decisions_schema SET version=5;",
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let path = fixture._dir.path().join("state.sqlite");

    let upgraded = DecisionService::open_with_catalog(
        StateStore::open(&path).unwrap(),
        fixture.secrets.clone(),
        catalog("https://p.example.test/v1"),
    )
    .await
    .unwrap();
    let switched = call_tool(
        &upgraded,
        "goblins_decision_model_switch",
        json!({"on": true, "owner_words": "Turn the decision model on."}),
    )
    .await;

    assert!(switched.is_err());
    assert!(!upgraded.settings().await.unwrap().enabled);
}

#[tokio::test]
async fn a_card_expires_after_a_week_and_lists_clean_names_one_to_a_line() {
    let fixture = fixture("https://p.example.test/v1").await;
    let on = fixture.turn_on(None).await;
    let revision = on.revision;
    let hidden_name = format!("Mirror{}gnp.exe\nInjected", '\u{202E}');
    fixture
        .store
        .call(move |db, clock| {
            let week_ago = clock.now_ms() - 8 * 86_400_000;
            for index in 0..8 {
                db.execute(
                    "INSERT INTO decision_cards_v1(id,created_at_ms,settings_revision,digest,text,changes,state)
                     VALUES(?1,?2,?3,'d','t','{\"project_ids\":[]}','pending')",
                    params![format!("old-{index}"), week_ago, revision],
                )?;
            }
            db.execute(
                "INSERT INTO projects_v1(id,name,cwd,created_at_ms) VALUES('mirror',?1,'/work/mirror',0)",
                [hidden_name],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let card = fixture
        .service
        .propose_card(CardChanges {
            model_id: None,
            daily_cap: Some(30),
            project_ids: vec!["atlas".into(), "mirror".into()],
        })
        .await
        .unwrap();
    let shown: Vec<String> = fixture
        .service
        .cards()
        .await
        .unwrap()
        .into_iter()
        .map(|card| card.id)
        .collect();

    assert_eq!(shown, std::slice::from_ref(&card.id));
    assert!(
        card.text.ends_with(
            "make at most 30 calls in any 24 hours, send briefs from these projects:\n- Atlas (/work/atlas)\n- Mirrorgnp.exe Injected (/work/mirror)"
        ),
        "{}",
        card.text
    );
}

#[tokio::test]
async fn switching_off_a_model_already_off_changes_nothing() {
    let fixture = fixture("https://p.example.test/v1").await;
    with_ceo(&fixture, &[]).await;
    let card = fixture
        .service
        .propose_card(CardChanges {
            model_id: None,
            daily_cap: Some(20),
            project_ids: vec![],
        })
        .await
        .unwrap();
    let before = fixture.service.settings().await.unwrap();

    let off = call_tool(
        &fixture.service,
        "goblins_decision_model_switch",
        json!({"on": false}),
    )
    .await
    .unwrap();
    let after = fixture.service.settings().await.unwrap();
    let shown: Vec<String> = fixture
        .service
        .cards()
        .await
        .unwrap()
        .into_iter()
        .map(|card| card.id)
        .collect();

    assert_eq!(off["revision"], json!(before.revision));
    assert_eq!(after, before);
    assert_eq!(shown, [card.id]);
}
