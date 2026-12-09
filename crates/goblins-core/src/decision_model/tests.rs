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
        "usage": {"prompt_tokens": 100, "completion_tokens": 10}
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
        .service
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
        .service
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
            db.execute_batch(
                "DROP TABLE decision_settings_v1; DROP TABLE decision_disclosure_v1; DROP TABLE price_ceiling_v1;
                 DROP TABLE decision_calls_v1; DROP TABLE decision_notices_v1;",
            )?;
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
    let decision_files = ["decision_model", "classification", "decision_api"];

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
        .service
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
