use super::*;
use goblins_core::agents::{AgentDefaults, AgentError, PRICE_CATALOG_URL};

const ACCOUNT: &str = "fixture-agent.default";

fn listing(models: Value) -> Value {
    json!({"openai": {"name": "OpenAI", "models": models}})
}

fn priced(context: u64, input: f64, output: f64) -> Value {
    json!({"name": "Preset", "limit": {"context": context}, "cost": {"input": input, "output": output},
           "modalities": {"output": ["text"]}})
}

impl Fixture {
    fn list_prices(&self, document: Value) {
        let file = self.path("models-dev.json");
        fs::write(&file, document.to_string()).unwrap();
        self.serve(PRICE_CATALOG_URL, file);
    }

    fn take_prices_offline(&self) {
        self.fetch
            .documents
            .lock()
            .unwrap()
            .remove(PRICE_CATALOG_URL);
    }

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
async fn an_accounts_models_carry_context_and_price_from_the_refreshed_catalog_with_its_date() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture.list_prices(listing(json!({"preset": priced(400_000, 1.25, 10.0)})));

    let refreshed = fixture.service.refresh_prices().await.unwrap();
    let models = fixture
        .service
        .account_models("fixture-agent", ACCOUNT)
        .await
        .unwrap();

    assert_eq!(refreshed.taken_at_ms, CLOCK_START_MS);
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
        json!({"source": "models.dev", "dated_ms": CLOCK_START_MS, "currency": "USD"})
    );
    assert_eq!(listed["billing"], "plan");
    assert_eq!(listed["settable_efforts"], json!(["medium", "high"]));
    assert_eq!(listed["defaults"], json!({}));
}

#[tokio::test]
async fn a_refresh_that_fails_keeps_the_last_good_prices_and_says_so_in_one_line() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture.list_prices(listing(json!({"preset": priced(400_000, 1.25, 10.0)})));
    fixture.service.refresh_prices().await.unwrap();
    fixture.clock.advance(86_400_000);

    let mut failures = Vec::new();
    fixture.list_prices(json!({"openai": {"models": {}}}));
    failures.push(fixture.service.refresh_prices().await.unwrap_err());
    fixture.take_prices_offline();
    failures.push(fixture.service.refresh_prices().await.unwrap_err());
    let kept = fixture
        .service
        .account_models("fixture-agent", ACCOUNT)
        .await
        .unwrap();

    for failure in failures {
        let AgentError::Failed(line) = failure else {
            panic!("{failure}");
        };
        assert!(
            line.starts_with(
                "The price list could not be refreshed, so the one of 1970-01-01 stays: "
            ),
            "{line}"
        );
        assert!(!line.contains('\n'), "{line}");
    }
    assert_eq!(kept.models[0].input_price, Some(1.25));
    assert_eq!(
        kept.price_list.map(|list| list.dated_ms),
        Some(CLOCK_START_MS)
    );
}

#[tokio::test]
async fn without_a_refresh_the_committed_catalog_prices_what_it_lists_and_nothing_else() {
    let (fixture, _) = Fixture::installed("agent-ready").await;

    let models = fixture
        .service
        .account_models("fixture-agent", ACCOUNT)
        .await
        .unwrap();
    let unknown = fixture
        .service
        .account_models("fixture-agent", "fixture-agent.nobody")
        .await
        .unwrap_err();

    assert!(
        models
            .models
            .iter()
            .all(|model| model.input_price.is_none())
    );
    assert_eq!(models.price_list, None);
    assert!(matches!(unknown, AgentError::NotFound(_)), "{unknown}");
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
        .account_models("fixture-agent", ACCOUNT)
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
    let spend = fixture.service.spend().await.unwrap();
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
                "model": "preset", "is_allowed": false}])
    );
    assert_eq!(listed["plans_at_limit"], json!([]));
    assert_eq!(listed["month"], "1970-01");
    assert!(matches!(unquoted, AgentError::Invalid(_)), "{unquoted}");
}
