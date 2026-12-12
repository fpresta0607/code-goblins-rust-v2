use super::*;
use goblins_core::{
    agents::{
        AgentDefaults, AgentError, AgentModels, ReportedChoice, SelectedOptions, priced, utc_time,
    },
    decision_model::ModelCatalog,
};

const ACCOUNT: &str = "fixture-agent.default";

fn catalog(models: &str) -> ModelCatalog {
    let document = r#"{
        "openrouter": {"id": "openrouter", "name": "OpenRouter", "currency": "USD", "price_source": "models.dev", "models": [MODELS]},
        "maker": {"id": "maker", "name": "Maker", "currency": "USD", "price_source": "models.dev", "models": [
            {"id": "deep", "name": "Deep", "protocol": "system_one", "input_price": 3, "output_price": 15, "context_tokens": 1000000, "tool_call": true, "structured_output": false, "open_weights": false, "dated_ms": 30}
        ]},
        "other": {"id": "other", "name": "Other", "currency": "EUR", "price_source": "another list", "models": [
            {"id": "far", "name": "Far", "protocol": "system_one", "input_price": 1, "output_price": 1, "context_tokens": 8000, "tool_call": true, "structured_output": false, "open_weights": false, "dated_ms": 10}
        ]}
    }"#;
    ModelCatalog::parse(&document.replace("MODELS", models)).unwrap()
}

fn listed(id: &str, name: &str, input: f64, output: f64, dated_ms: i64) -> String {
    format!(
        r#"{{"id": "{id}", "name": "{name}", "protocol": "system_one", "input_price": {input}, "output_price": {output}, "context_tokens": 400000, "tool_call": true, "structured_output": false, "open_weights": false, "dated_ms": {dated_ms}}}"#
    )
}

impl Fixture {
    async fn chat_without_a_model(&self, id: &str) -> Value {
        self.chat_model(id, None).await
    }

    async fn chat_model(&self, id: &str, model: Option<&str>) -> Value {
        let record = self
            .service
            .install_record("fixture-agent", "1.0.0")
            .await
            .unwrap()
            .unwrap();
        let request: ChatCreateRequest = serde_json::from_value(json!({
            "id": id, "model":model, "kind": "acp", "executable": record.program, "cwd": self.project(),
            "options": {"acp_arguments": record.arguments, "timeout_seconds": 10}
        }))
        .unwrap();
        self.chats.create(request).await.unwrap();
        let stored: String = rusqlite::Connection::open(self.path("state/state.sqlite3"))
            .unwrap()
            .query_row(
                "SELECT stored FROM harness_chats WHERE id=?1",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        let stored: Value = serde_json::from_str(&stored).unwrap();
        json!({"model": stored["spec"]["model"], "effort": stored["spec"]["options"]["effort"]})
    }
}

fn defaults(model: Option<&str>, effort: Option<&str>) -> AgentDefaults {
    AgentDefaults {
        model: model.map(Into::into),
        effort: effort.map(Into::into),
    }
}

#[tokio::test]
async fn an_accounts_models_carry_context_price_and_the_owners_defaults_from_the_dated_catalog() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    let catalog = catalog(&listed("preset", "Preset", 1.25, 10.0, 20));
    fixture
        .service
        .set_defaults("fixture-agent", defaults(Some("preset"), Some("high")))
        .await
        .unwrap();

    let models = fixture
        .service
        .account_models("fixture-agent", ACCOUNT, &catalog)
        .await
        .unwrap();
    let unknown = fixture
        .service
        .account_models("fixture-agent", "fixture-agent.nobody", &catalog)
        .await
        .unwrap_err();

    let listed = serde_json::to_value(&models).unwrap();
    assert_eq!(
        listed["models"],
        json!([
            {"id": "preset", "name": "preset", "context_tokens": 400_000, "input_price": 1.25, "output_price": 10.0},
            {"id": "chosen", "name": "chosen"}
        ])
    );
    assert_eq!(
        listed["price_list"],
        json!({"source": "models.dev", "dated_ms": 20, "currency": "USD"})
    );
    assert_eq!(listed["settable_efforts"], json!(["medium", "high"]));
    assert_eq!(
        listed["defaults"],
        json!({"model": "preset", "effort": "high"})
    );
    assert!(matches!(unknown, AgentError::NotFound(_)), "{unknown}");
}

fn offered_models(ids: &[(&str, &str)]) -> AgentModels {
    AgentModels {
        agent_id: "fixture-agent".into(),
        version: "1.0.0".into(),
        models: ids
            .iter()
            .map(|(id, name)| ReportedChoice {
                id: (*id).into(),
                name: (*name).into(),
            })
            .collect(),
        modes: Vec::new(),
        efforts: vec![
            ReportedChoice {
                id: "high".into(),
                name: "High".into(),
            },
            ReportedChoice {
                id: "max".into(),
                name: "Max".into(),
            },
        ],
        selected: SelectedOptions::default(),
        reported_at_ms: Some(5),
    }
}

#[test]
fn a_provider_the_catalog_lists_is_the_billing_authority_and_a_makers_price_is_never_borrowed() {
    let catalog = catalog(
        &[
            listed("own", "Own", 1.0, 2.0, 50),
            listed("named-elsewhere", "Fixture Large", 4.0, 8.0, 40),
        ]
        .join(","),
    );
    let offered = offered_models(&[
        ("own", "Own"),
        ("large", "fixture large"),
        ("maker/deep", "Deep"),
        ("openrouter/own", "Own"),
    ]);

    let shown = serde_json::to_value(priced(offered, ACCOUNT, "openrouter", &catalog)).unwrap();

    assert_eq!(
        shown["models"],
        json!([
            {"id": "own", "name": "Own", "context_tokens": 400_000, "input_price": 1.0, "output_price": 2.0},
            {"id": "large", "name": "fixture large", "context_tokens": 400_000, "input_price": 4.0, "output_price": 8.0},
            {"id": "maker/deep", "name": "Deep"},
            {"id": "openrouter/own", "name": "Own", "context_tokens": 400_000, "input_price": 1.0, "output_price": 2.0}
        ])
    );
    assert_eq!(
        shown["price_list"],
        json!({"source": "models.dev", "dated_ms": 40, "currency": "USD"})
    );
    assert_eq!(shown["settable_efforts"], json!(["high"]));
}

#[test]
fn an_account_of_a_provider_the_catalog_does_not_list_is_priced_by_the_maker_named_in_the_id() {
    let catalog = catalog("");
    let offered = offered_models(&[
        ("maker/deep", "Deep"),
        ("other/far", "Far"),
        ("maker/missing", "Missing"),
        ("deep", "Deep"),
    ]);

    let shown =
        serde_json::to_value(priced(offered, "pi-acp.default", "pi-acp", &catalog)).unwrap();

    assert_eq!(
        shown["models"],
        json!([
            {"id": "maker/deep", "name": "Deep", "context_tokens": 1_000_000, "input_price": 3.0, "output_price": 15.0},
            {"id": "other/far", "name": "Far", "context_tokens": 8000},
            {"id": "maker/missing", "name": "Missing"},
            {"id": "deep", "name": "Deep"}
        ])
    );
    assert_eq!(
        shown["price_list"],
        json!({"source": "models.dev", "dated_ms": 30, "currency": "USD"})
    );
}

#[test]
fn the_embedded_catalog_prices_the_models_claude_code_codex_and_pi_offer() {
    let catalog = ModelCatalog::embedded();
    let offered = |agent: &str, ids: &[(&str, &str)]| AgentModels {
        agent_id: agent.into(),
        version: "1.0.0".into(),
        models: ids
            .iter()
            .map(|(id, name)| ReportedChoice {
                id: (*id).into(),
                name: (*name).into(),
            })
            .collect(),
        modes: Vec::new(),
        efforts: Vec::new(),
        selected: SelectedOptions::default(),
        reported_at_ms: None,
    };
    let anthropic = catalog.provider("anthropic").unwrap().models[0].clone();
    let openai = catalog.provider("openai").unwrap().models[0].clone();
    let google = catalog.provider("google").unwrap().models[0].clone();

    for (agent, provider, ids) in [
        (
            "claude-acp",
            "anthropic",
            vec![
                (anthropic.id.clone(), "Default".to_owned()),
                ("default".to_owned(), anthropic.name.clone()),
            ],
        ),
        (
            "codex-acp",
            "openai",
            vec![(openai.id.clone(), openai.name.clone())],
        ),
        (
            "pi-acp",
            "pi-acp",
            vec![
                (format!("google/{}", google.id), google.name.clone()),
                (
                    format!("anthropic/{}", anthropic.id),
                    anthropic.name.clone(),
                ),
            ],
        ),
    ] {
        let ids: Vec<(&str, &str)> = ids
            .iter()
            .map(|(id, name)| (id.as_str(), name.as_str()))
            .collect();
        let shown = priced(
            offered(agent, &ids),
            &format!("{agent}.default"),
            provider,
            catalog,
        );

        assert!(
            shown
                .models
                .iter()
                .all(|model| model.input_price.is_some() && model.context_tokens.is_some()),
            "{agent}: {:?}",
            shown.models
        );
        let list = shown.price_list.unwrap();
        assert_eq!(
            (list.source.as_str(), list.currency.as_str()),
            ("models.dev", "USD")
        );
        assert_eq!(&utc_time(list.dated_ms)[..10], "2026-12-11");
    }
}

#[tokio::test]
async fn a_default_is_one_the_agent_offered_and_a_new_session_starts_with_it() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    let before = fixture.chat_without_a_model("before").await;

    let refused = [
        defaults(Some("invented"), None),
        defaults(None, Some("low")),
        defaults(None, Some("chosen")),
        defaults(Some("chosen"), Some("high")),
    ];
    let mut refusals = Vec::new();
    for chosen in refused {
        refusals.push(
            fixture
                .service
                .set_defaults("fixture-agent", chosen)
                .await
                .unwrap_err(),
        );
    }
    let saved = fixture
        .service
        .set_defaults("fixture-agent", defaults(Some("preset"), Some("high")))
        .await
        .unwrap();
    let after = fixture.chat_without_a_model("after").await;
    let listed = fixture
        .service
        .account_models("fixture-agent", ACCOUNT, &catalog(""))
        .await
        .unwrap();
    fixture
        .service
        .set_defaults("fixture-agent", defaults(None, None))
        .await
        .unwrap();
    let reset = fixture.chat_without_a_model("reset").await;

    for refusal in refusals {
        assert!(matches!(refusal, AgentError::Invalid(_)), "{refusal}");
    }
    assert_eq!(before, json!({"model": null, "effort": null}));
    assert_eq!(saved, defaults(Some("preset"), Some("high")));
    assert_eq!(after, json!({"model": "preset", "effort": "high"}));
    assert_eq!(listed.defaults, defaults(Some("preset"), Some("high")));
    assert_eq!(reset, json!({"model": null, "effort": null}));
}

#[tokio::test]
async fn a_default_the_running_version_no_longer_offers_is_left_out_of_a_new_session() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    rusqlite::Connection::open(fixture.path("state/state.sqlite3"))
        .unwrap()
        .execute(
            "INSERT INTO agent_defaults_v1(agent_id,model,effort,changed_at_ms) VALUES('fixture-agent','retired','xhigh',1)",
            [],
        )
        .unwrap();

    let started = fixture.chat_without_a_model("chat").await;

    assert_eq!(started, json!({"model": null, "effort": null}));
}

#[tokio::test]
async fn a_model_chosen_alone_keeps_no_effort_the_agent_never_confirmed_for_it() {
    let (fixture, _) = Fixture::installed("agent-ready").await;

    let saved_pair = fixture
        .service
        .set_defaults("fixture-agent", defaults(Some("preset"), Some("high")))
        .await
        .unwrap();
    let switched = fixture
        .service
        .set_defaults("fixture-agent", defaults(Some("chosen"), None))
        .await
        .unwrap();
    let read_back = fixture.service.defaults("fixture-agent").await.unwrap();

    assert_eq!(saved_pair, defaults(Some("preset"), Some("high")));
    assert_eq!(switched, defaults(Some("chosen"), None));
    assert_eq!(read_back, defaults(Some("chosen"), None));
}

#[tokio::test]
async fn an_effort_saved_beside_a_model_the_agent_did_not_confirm_it_for_starts_nothing() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    rusqlite::Connection::open(fixture.path("state/state.sqlite3"))
        .unwrap()
        .execute(
            "INSERT INTO agent_defaults_v1(agent_id,model,effort,changed_at_ms) VALUES('fixture-agent','chosen','high',1)",
            [],
        )
        .unwrap();

    let started = fixture.chat_without_a_model("chat").await;

    assert_eq!(started, json!({"model": "chosen", "effort": null}));
}

#[tokio::test]
async fn effort_requires_a_model_even_when_the_agent_reports_the_level() {
    let (fixture, _) = Fixture::installed("agent-ready").await;

    let result = fixture
        .service
        .set_defaults("fixture-agent", defaults(None, Some("high")))
        .await;

    assert!(matches!(result, Err(AgentError::Invalid(_))));
}

#[tokio::test]
async fn an_explicit_model_does_not_inherit_another_models_effort() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture
        .service
        .set_defaults("fixture-agent", defaults(Some("preset"), Some("high")))
        .await
        .unwrap();

    let chosen = fixture.chat_model("different", Some("chosen")).await;

    assert_eq!(chosen, json!({"model":"chosen","effort":null}));
}
