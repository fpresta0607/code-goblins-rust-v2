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
        let record = self
            .service
            .install_record("fixture-agent", "1.0.0")
            .await
            .unwrap()
            .unwrap();
        let request: ChatCreateRequest = serde_json::from_value(json!({
            "id": id, "kind": "acp", "executable": record.program, "cwd": self.project(),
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
        .set_defaults("fixture-agent", defaults(Some("chosen"), Some("high")))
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
        json!({"model": "chosen", "effort": "high"})
    );
    assert!(matches!(unknown, AgentError::NotFound(_)), "{unknown}");
}

#[test]
fn a_model_is_found_by_its_id_its_makers_prefix_or_its_name_and_priced_from_one_list() {
    let catalog = catalog(
        &[
            listed("own", "Own", 1.0, 2.0, 50),
            listed("named-elsewhere", "Fixture Large", 4.0, 8.0, 40),
        ]
        .join(","),
    );
    let choice = |id: &str, name: &str| ReportedChoice {
        id: id.into(),
        name: name.into(),
    };
    let offered = AgentModels {
        agent_id: "fixture-agent".into(),
        version: "1.0.0".into(),
        models: vec![
            choice("own", "Own"),
            choice("maker/deep", "Deep"),
            choice("large", "fixture large"),
            choice("other/far", "Far"),
            choice("maker/missing", "Missing"),
        ],
        modes: Vec::new(),
        efforts: vec![choice("high", "High"), choice("max", "Max")],
        selected: SelectedOptions::default(),
        reported_at_ms: Some(5),
    };

    let shown = serde_json::to_value(priced(offered, ACCOUNT, "openrouter", &catalog)).unwrap();

    assert_eq!(
        shown["models"],
        json!([
            {"id": "own", "name": "Own", "context_tokens": 400_000, "input_price": 1.0, "output_price": 2.0},
            {"id": "maker/deep", "name": "Deep", "context_tokens": 1_000_000, "input_price": 3.0, "output_price": 15.0},
            {"id": "large", "name": "fixture large", "context_tokens": 400_000, "input_price": 4.0, "output_price": 8.0},
            {"id": "other/far", "name": "Far", "context_tokens": 8000},
            {"id": "maker/missing", "name": "Missing"}
        ])
    );
    assert_eq!(
        shown["price_list"],
        json!({"source": "models.dev", "dated_ms": 30, "currency": "USD"})
    );
    assert_eq!(shown["settable_efforts"], json!(["high"]));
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
        .set_defaults("fixture-agent", defaults(Some("chosen"), Some("high")))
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
    assert_eq!(saved, defaults(Some("chosen"), Some("high")));
    assert_eq!(after, json!({"model": "chosen", "effort": "high"}));
    assert_eq!(listed.defaults, defaults(Some("chosen"), Some("high")));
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
async fn work_on_a_saved_key_is_held_until_the_owner_says_yes_and_a_plan_is_not() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    let program = fixture
        .service
        .install_record("fixture-agent", "1.0.0")
        .await
        .unwrap()
        .unwrap()
        .program
        .unwrap();
    let on_a_plan = fixture.service.spend_refusal(&program).await.unwrap();
    fixture
        .save_key(&["or-good", "spend-check"].join("-"))
        .await;

    let held = fixture.service.spend_refusal(&program).await.unwrap();
    let elsewhere = fixture
        .service
        .spend_refusal(&fixture.path("tools/npm"))
        .await
        .unwrap();
    let spend = fixture
        .service
        .spend(&catalog(&listed("preset", "Preset", 1.25, 10.0, 20)))
        .await
        .unwrap();
    let unquoted = fixture
        .service
        .allow_spend("fixture-agent", "Yes, spend on it")
        .await
        .unwrap_err();

    assert_eq!(on_a_plan, None);
    assert_eq!(
        held.as_deref(),
        Some(
            "fixture-agent runs on the owner's OpenRouter key and is charged per use; the CEO tells him in the chat what it would cost and records his yes with goblins_spend_allow before a quest starts on it"
        )
    );
    assert_eq!(elsewhere, None);
    let listed = serde_json::to_value(&spend).unwrap();
    assert_eq!(
        listed["per_use"],
        json!([{"agent_id": "fixture-agent", "provider": "openrouter", "provider_name": "OpenRouter",
                "model": "preset", "input_price": 1.25, "output_price": 10.0,
                "price_list": {"source": "models.dev", "dated_ms": 20, "currency": "USD"},
                "is_allowed": false}])
    );
    assert_eq!(listed["plans_at_limit"], json!([]));
    assert_eq!(listed["month"], "1970-01");
    assert!(matches!(unquoted, AgentError::Invalid(_)), "{unquoted}");
}
