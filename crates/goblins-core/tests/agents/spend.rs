use super::*;
use goblins_core::{
    agents::{AgentError, SpendState},
    decision_model::ModelCatalog,
    harness::{HarnessError, TurnState},
    secrets::SecretValue,
};

fn saved_key() -> String {
    ["or-good", "spend-check"].join("-")
}

fn catalog_without_prices() -> ModelCatalog {
    ModelCatalog::parse(
        r#"{"openrouter":{"id":"openrouter","name":"OpenRouter","currency":"USD","price_source":"a list","models":[
            {"id":"preset","name":"Preset","protocol":"system_one","input_price":1.25,"output_price":10,"context_tokens":1000,"tool_call":true,"structured_output":false,"open_weights":false,"dated_ms":20}
        ]}}"#,
    )
    .unwrap()
}

impl Fixture {
    async fn open_chat(&self, id: &str) {
        self.open_model(id, None).await;
    }

    async fn open_model(&self, id: &str, model: Option<&str>) {
        self.open_environment(id, model, json!({})).await;
    }

    async fn open_environment(&self, id: &str, model: Option<&str>, environment: Value) {
        let record = self
            .service
            .install_record("fixture-agent", "1.0.0")
            .await
            .unwrap()
            .unwrap();
        let mut request: ChatCreateRequest = serde_json::from_value(json!({
            "id": id, "model": model, "environment": environment, "kind": "acp", "executable": record.program, "cwd": self.project(),
            "options": {"acp_arguments": record.arguments, "timeout_seconds": 10}
        }))
        .unwrap();
        request.environment.set.extend(record.environment);
        self.chats.create(request).await.unwrap();
    }

    fn quest(&self, task: &str, chats: &[&str]) {
        let steps: Vec<_> = chats.iter().map(|chat| json!({"chat_id": chat})).collect();
        let database = rusqlite::Connection::open(self.path("state/state.sqlite3")).unwrap();
        database
            .execute(
                "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2)",
                rusqlite::params![
                    task,
                    json!({"record": {"project_id": "project", "state": "implementing", "updated_at_ms": 1, "title": "Fix login", "steps": steps}}).to_string()
                ],
            )
            .unwrap();
    }

    async fn start(&self, chat: &str, turn: &str) -> Result<TurnRecord, HarnessError> {
        self.chats
            .turn(
                chat,
                TurnRequest {
                    id: turn.into(),
                    text: "Work".into(),
                },
            )
            .await
    }

    async fn only_card(&self) -> String {
        let mut cards = self.service.spend_cards().await.unwrap();
        assert_eq!(cards.len(), 1, "{cards:?}");
        cards.remove(0).id
    }
}

#[tokio::test]
async fn a_quest_stage_on_a_saved_key_waits_for_the_owners_press_and_starts_once() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    fixture.save_key(&saved_key()).await;
    fixture.open_chat("stage-1").await;
    fixture.quest("quest-1", &["stage-1"]);

    let held = fixture.start("stage-1", "turn-1").await.unwrap_err();
    let held_again = fixture.start("stage-1", "turn-1").await.unwrap_err();
    let id = fixture.only_card().await;
    let turns_while_held = fixture.chats.status("stage-1").await.unwrap().turns.len();
    fixture.service.decide_spend(&id, true).await.unwrap();
    let second_press = fixture.service.decide_spend(&id, true).await.unwrap_err();
    let started = fixture.start("stage-1", "turn-1").await.unwrap();
    let replayed = fixture.start("stage-1", "turn-1").await.unwrap();
    let after = fixture
        .service
        .spend(ModelCatalog::embedded())
        .await
        .unwrap();

    for refusal in [held, held_again] {
        assert!(
            matches!(&refusal, HarnessError::AccountsHeld(reason)
                if reason == "waiting for the owner to allow spending on the OpenRouter key"),
            "{refusal}"
        );
    }
    assert_eq!(turns_while_held, 0);
    assert!(
        matches!(second_press, AgentError::Conflict(_)),
        "{second_press}"
    );
    assert_eq!(started.id, "turn-1");
    assert_eq!(replayed.id, started.id);
    assert!(fixture.service.spend_cards().await.unwrap().is_empty());
    assert_eq!(after.requests.len(), 1);
    assert_eq!(after.requests[0].state, SpendState::Approved);
}

#[tokio::test]
async fn a_declined_stage_stays_held_and_starts_nothing() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    fixture.save_key(&saved_key()).await;
    fixture.open_chat("stage-1").await;
    fixture.quest("quest-1", &["stage-1"]);
    fixture.start("stage-1", "turn-1").await.unwrap_err();
    let id = fixture.only_card().await;

    fixture.service.decide_spend(&id, false).await.unwrap();
    let refused = fixture.start("stage-1", "turn-1").await.unwrap_err();

    assert!(
        matches!(&refused, HarnessError::AccountsHeld(reason)
            if reason == "the owner declined spending on the OpenRouter key for this quest"),
        "{refused}"
    );
    assert!(
        fixture
            .chats
            .status("stage-1")
            .await
            .unwrap()
            .turns
            .is_empty()
    );
}

#[tokio::test]
async fn a_later_stage_that_reaches_a_newly_enabled_key_stops_and_raises_a_request() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture.open_chat("stage-1").await;
    fixture.open_chat("stage-2").await;
    fixture.quest("quest-1", &["stage-1", "stage-2"]);
    let on_the_plan = fixture.start("stage-1", "turn-1").await.unwrap();
    assert!(fixture.service.spend_cards().await.unwrap().is_empty());

    fixture
        .environment
        .save_key("openrouter", &SecretValue::new(saved_key()).unwrap())
        .await
        .unwrap();
    fixture
        .environment
        .record_sign_in("openrouter", "fixture-agent")
        .await
        .unwrap();
    let later = fixture.start("stage-2", "turn-1").await.unwrap_err();

    assert_eq!(on_the_plan.id, "turn-1");
    assert!(matches!(later, HarnessError::AccountsHeld(_)), "{later}");
    let id = fixture.only_card().await;
    let cards = fixture.service.spend_cards().await.unwrap();
    assert_eq!(
        (cards[0].chat_id.as_str(), cards[0].task_id.as_str()),
        ("stage-2", "quest-1")
    );
    assert!(id.starts_with("spend-"));
}

#[tokio::test]
async fn a_conversation_that_is_no_stage_of_a_quest_is_never_held_for_spend() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    fixture.save_key(&saved_key()).await;
    fixture.open_chat("owners-chat").await;

    let started = fixture.start("owners-chat", "turn-1").await.unwrap();

    assert_eq!(started.id, "turn-1");
    assert!(fixture.service.spend_cards().await.unwrap().is_empty());
}

#[tokio::test]
async fn what_the_ceo_reads_lists_each_key_at_its_billing_providers_rate_and_each_request() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    fixture.save_key(&saved_key()).await;
    fixture.open_chat("stage-1").await;
    fixture.quest("quest-1", &["stage-1"]);
    fixture.start("stage-1", "turn-1").await.unwrap_err();

    let view = fixture
        .service
        .spend(&catalog_without_prices())
        .await
        .unwrap();

    let listed = serde_json::to_value(&view).unwrap();
    assert_eq!(
        listed["per_use"],
        json!([{"agent_id": "fixture-agent", "provider": "openrouter", "provider_name": "OpenRouter",
                "model": "preset", "input_price": 1.25, "output_price": 10.0,
                "price_list": {"source": "a list", "dated_ms": 20, "currency": "USD"}}])
    );
    assert_eq!(listed["plans_at_limit"], json!([]));
    assert_eq!(listed["month"], "1970-01");
    assert_eq!(listed["requests"][0]["state"], "pending");
    assert_eq!(listed["requests"][0]["quest"], "Fix login");
    assert_eq!(listed["requests"][0]["model"], "preset");
}

impl Fixture {
    async fn approved_stage(&self) -> String {
        self.save_key(&saved_key()).await;
        self.open_chat("first").await;
        self.quest("quest", &["first", "second", "third"]);
        self.start("first", "start").await.unwrap_err();
        let id = self.only_card().await;
        self.service.decide_spend(&id, true).await.unwrap();
        self.start("first", "start").await.unwrap();
        id
    }

    async fn launch_path(&self) -> PathBuf {
        self.chats.tick().await.unwrap();
        self.sessions.tick().await.unwrap();
        PathBuf::from(self.terminals().pop().unwrap()["argv"][2].as_str().unwrap())
    }
}

#[tokio::test]
async fn one_approval_runs_three_stages_but_no_other_quest() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    let id = fixture.approved_stage().await;

    for stage in ["first", "second", "third"] {
        if stage != "first" {
            fixture.open_chat(stage).await;
            fixture.start(stage, "start").await.unwrap();
        }
        let launch = fixture.launch_path().await;
        let finished = fixture.finish_turn(stage, &launch).await;
        assert_eq!(finished.state, TurnState::Completed, "{finished:?}");
    }
    fixture.open_chat("fourth").await;
    fixture.quest("another", &["fourth"]);
    let result = fixture.start("fourth", "start").await;

    assert!(matches!(result, Err(HarnessError::AccountsHeld(_))));
    assert_ne!(fixture.only_card().await, id);
}

#[tokio::test]
async fn changing_the_stage_model_requires_another_approval() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    let id = fixture.approved_stage().await;
    fixture.open_model("second", Some("chosen")).await;

    let result = fixture.start("second", "start").await;

    assert!(matches!(result, Err(HarnessError::AccountsHeld(_))));
    assert_ne!(fixture.only_card().await, id);
}

#[tokio::test]
async fn the_model_in_the_quote_is_in_the_launch_even_without_a_default() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    fixture.approved_stage().await;

    let launch = fixture.launch_path().await;
    let descriptor: Value = serde_json::from_slice(&fs::read(launch).unwrap()).unwrap();

    assert_eq!(descriptor["model"], "preset");
}

#[tokio::test]
async fn each_save_and_removal_advances_the_generation_even_for_the_same_value() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    let database = rusqlite::Connection::open(fixture.path("state/state.sqlite3")).unwrap();

    fixture.save_key(&saved_key()).await;
    fixture.environment.remove_key("openrouter").await.unwrap();
    fixture.save_key(&saved_key()).await;

    let generation: i64 = database
        .query_row(
            "SELECT generation FROM credential_generations_v1 WHERE address LIKE '%openrouter%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(generation, 3);
}

#[tokio::test]
async fn a_queued_session_cannot_launch_with_a_replaced_key() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    let original = fixture.approved_stage().await;
    fixture.chats.tick().await.unwrap();

    fixture
        .environment
        .save_key("openrouter", &SecretValue::new(saved_key()).unwrap())
        .await
        .unwrap();
    fixture.sessions.tick().await.unwrap();

    assert!(fixture.terminals().is_empty());
    let replacement = fixture.only_card().await;
    assert_ne!(replacement, original);
    assert!(fixture.service.spend_approvals().await.unwrap().is_empty());
    fixture
        .service
        .decide_spend(&replacement, true)
        .await
        .unwrap();
    fixture.sessions.tick().await.unwrap();
    assert_eq!(fixture.terminals().len(), 1);
}

#[tokio::test]
async fn replacing_a_key_after_admission_holds_the_wrapper_before_the_agent_runs() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    let original = fixture.approved_stage().await;
    let launch = fixture.launch_path().await;
    fixture
        .environment
        .save_key("openrouter", &SecretValue::new(saved_key()).unwrap())
        .await
        .unwrap();

    run_wrapper(&launch).await.unwrap();
    fixture.end_terminals().await;
    fixture.chats.tick().await.unwrap();

    let replacement = fixture.only_card().await;
    assert_ne!(replacement, original);
    assert_eq!(
        fixture.chats.status("first").await.unwrap().turns[0].state,
        TurnState::Queued
    );
    fixture
        .service
        .decide_spend(&replacement, true)
        .await
        .unwrap();
    let resumed = fixture.launch_path().await;
    let finished = fixture.finish_turn("first", &resumed).await;
    assert_eq!(finished.state, TurnState::Completed);
    assert_eq!(fixture.chats.status("first").await.unwrap().turns.len(), 1);
}

#[tokio::test]
async fn a_standard_variable_override_still_needs_the_providers_approval() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture
        .environment
        .set_variable(
            &goblins_core::environment::Scope::AllProjects,
            "OPENROUTER_API_KEY",
            serde_json::from_value(json!({"is_secret":true,"value":saved_key(),"agent_ids":[]}))
                .unwrap(),
        )
        .await
        .unwrap();
    fixture.open_chat("first").await;
    fixture.quest("quest", &["first"]);

    let result = fixture.start("first", "start").await;

    assert!(matches!(result, Err(HarnessError::AccountsHeld(_))));
    assert_eq!(
        fixture.service.spend_cards().await.unwrap()[0].provider,
        "openrouter"
    );
}

#[tokio::test]
async fn the_agents_environment_omits_keys_outside_the_approval() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    fixture.save_key(&saved_key()).await;
    fixture
        .environment
        .save_key("openai", &SecretValue::new(saved_key()).unwrap())
        .await
        .unwrap();
    fixture
        .environment
        .record_sign_in("openai", "fixture-agent")
        .await
        .unwrap();
    let catalog = ModelCatalog::embedded();
    let model = &catalog.provider("openai").unwrap().models[0].id;
    fixture.open_model("first", Some(model)).await;
    fixture.quest("quest", &["first"]);
    fixture.start("first", "start").await.unwrap_err();
    let id = fixture.only_card().await;
    fixture.service.decide_spend(&id, true).await.unwrap();

    fixture.start("first", "start").await.unwrap();
    let launch = fixture.launch_path().await;
    let descriptor: Value = serde_json::from_slice(&fs::read(launch).unwrap()).unwrap();
    let keys = descriptor["delivered"]["secrets"].as_object().unwrap();

    assert!(keys.contains_key("OPENAI_API_KEY"));
    assert!(!keys.contains_key("OPENROUTER_API_KEY"));
}

#[tokio::test]
async fn cancellation_and_supersession_free_pending_slots_immediately() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    fixture.save_key(&saved_key()).await;
    fixture.open_chat("first").await;
    fixture.quest("quest", &["first"]);
    fixture.start("first", "start").await.unwrap_err();
    let first = fixture.only_card().await;

    fixture
        .environment
        .save_key("openrouter", &SecretValue::new(saved_key()).unwrap())
        .await
        .unwrap();
    assert!(fixture.service.spend_cards().await.unwrap().is_empty());
    fixture.start("first", "start").await.unwrap_err();
    let current = fixture.service.spend_cards().await.unwrap();
    let database = rusqlite::Connection::open(fixture.path("state/state.sqlite3")).unwrap();
    database.execute("UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.state','cancelled') WHERE id='quest'",[]).unwrap();

    assert!(fixture.service.spend_cards().await.unwrap().is_empty());
    assert_eq!(current.len(), 1);
    assert_ne!(current[0].id, first);
    assert!(fixture.service.decide_spend(&first, true).await.is_err());
}

#[tokio::test]
async fn a_reopened_chat_holds_a_recorded_turn_on_a_new_generation() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    let original = fixture.approved_stage().await;
    fixture
        .environment
        .save_key("openrouter", &SecretValue::new(saved_key()).unwrap())
        .await
        .unwrap();
    let recovered = ChatService::open(
        fixture.sessions.clone(),
        fixture.path("tools/npm"),
        Sandbox::start(Path::new("bwrap"), fixture.path("owner-home")).await,
    )
    .await
    .unwrap();
    recovered
        .attach_environment(fixture.environment.clone())
        .unwrap();

    recovered.tick().await.unwrap();
    let chat = recovered.status("first").await.unwrap();

    assert_ne!(fixture.only_card().await, original);
    assert_eq!(chat.turns[0].state, TurnState::Queued);
    assert!(
        chat.turns[0]
            .error
            .as_ref()
            .unwrap()
            .contains("allow spending")
    );
    assert!(fixture.terminals().is_empty());
}

#[tokio::test]
async fn restoring_a_quest_with_a_newer_key_requires_fresh_approval() {
    let (mut fixture, _) = Fixture::installed("agent-key").await;
    let original = fixture.approved_stage().await;
    fixture.open_model("third", Some("chosen")).await;
    fixture.start("third", "start").await.unwrap_err();
    let pending = fixture.only_card().await;
    let backup = fixture.path("backup");
    let state = fixture.path("state");
    goblins_core::backup::write(&state, &backup).unwrap();
    fixture
        .environment
        .save_key(
            "openrouter",
            &SecretValue::new(format!("{}-new", saved_key())).unwrap(),
        )
        .await
        .unwrap();
    let root = std::mem::replace(&mut fixture.root, TempDir::new().unwrap());
    drop(fixture);

    goblins_core::backup::restore(&backup, &state).unwrap();
    let restored = Fixture::build_at(root, |_| {}, None, None).await;
    let before = restored.service.spend_cards().await.unwrap();
    restored.open_chat("second").await;
    let result = restored.start("second", "start").await;

    assert!(matches!(result, Err(HarnessError::AccountsHeld(_))));
    assert!(before.is_empty());
    assert!(restored.service.decide_spend(&pending, true).await.is_err());
    assert_ne!(restored.only_card().await, original);
    let database = rusqlite::Connection::open(state.join("state.sqlite3")).unwrap();
    let generation: i64 = database
        .query_row(
            "SELECT generation FROM credential_generations_v1 WHERE address LIKE '%openrouter%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(generation > 1);
}

#[tokio::test]
async fn withdrawing_a_provider_key_retires_requests_and_blocks_delivery() {
    assert_withdrawal(false).await;
}

#[tokio::test]
async fn narrowing_a_secret_audience_retires_requests_and_blocks_delivery() {
    assert_withdrawal(true).await;
}

async fn assert_withdrawal(is_variable: bool) {
    use goblins_core::environment::Scope;
    let (fixture, _) = Fixture::installed("agent-ready").await;
    let scope = Scope::AllProjects;
    let name = "OPENROUTER_API_KEY";
    if is_variable {
        fixture
            .environment
            .set_variable(
                &scope,
                name,
                serde_json::from_value(
                    json!({"is_secret": true, "value": saved_key(), "agent_ids": []}),
                )
                .unwrap(),
            )
            .await
            .unwrap();
    } else {
        fixture
            .environment
            .save_key("openrouter", &SecretValue::new(saved_key()).unwrap())
            .await
            .unwrap();
        fixture
            .environment
            .record_sign_in("openrouter", "fixture-agent")
            .await
            .unwrap();
    }
    fixture.open_chat("first").await;
    fixture.open_model("second", Some("chosen")).await;
    fixture.quest("quest", &["first", "second"]);
    fixture.start("first", "start").await.unwrap_err();
    let original = fixture.only_card().await;
    fixture.service.decide_spend(&original, true).await.unwrap();
    fixture.start("first", "start").await.unwrap();
    fixture.start("second", "start").await.unwrap_err();
    let pending = fixture.only_card().await;
    let launch = fixture.launch_path().await;

    if is_variable {
        fixture
            .environment
            .set_variable(
                &scope,
                name,
                serde_json::from_value(json!({"is_secret": true, "agent_ids": ["other"]})).unwrap(),
            )
            .await
            .unwrap();
    } else {
        fixture
            .environment
            .take_away("openrouter", "fixture-agent")
            .await
            .unwrap();
    }
    run_wrapper(&launch).await.unwrap();
    let view = fixture
        .service
        .spend(ModelCatalog::embedded())
        .await
        .unwrap();

    assert!(launch.with_file_name("spend-held.json").exists());
    assert!(fixture.service.decide_spend(&pending, true).await.is_err());
    assert!(
        view.requests
            .iter()
            .all(|request| request.state == SpendState::Consumed)
    );
    fixture.end_terminals().await;
    fixture.chats.tick().await.unwrap();
    fixture.sessions.tick().await.unwrap();
    assert!(fixture.service.spend_cards().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_quest_refuses_untracked_provider_references_even_without_a_saved_key() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture.quest("quest", &["file", "reference", "inherited", "literal"]);
    for (chat, environment) in [
        (
            "file",
            json!({"secret_files":{"OPENROUTER_API_KEY":fixture.path("private")}}),
        ),
        (
            "reference",
            json!({"secret_environment":{"OPENROUTER_API_KEY":"PROFILE_VALUE"}}),
        ),
        ("inherited", json!({"inherit":["OPENROUTER_API_KEY"]})),
        ("literal", json!({"set":{"OPENROUTER_API_KEY":saved_key()}})),
    ] {
        fixture.open_environment(chat, None, environment).await;

        let result = fixture.start(chat, "start").await;

        assert!(
            matches!(result, Err(HarnessError::AccountsHeld(reason)) if reason == "OPENROUTER_API_KEY must come from a saved key or secret variable for this quest")
        );
        assert!(fixture.chats.status(chat).await.unwrap().turns.is_empty());
    }
}

#[tokio::test]
async fn a_legacy_quest_is_gated_again_before_launch_even_if_already_queued() {
    for is_queued in [true, false] {
        let (fixture, _) = Fixture::installed("agent-key").await;
        fixture.approved_stage().await;
        if is_queued {
            fixture.chats.tick().await.unwrap();
        }
        let database = rusqlite::Connection::open(fixture.path("state/state.sqlite3")).unwrap();
        let file: String = database
            .query_row(
                "SELECT json_extract(stored,'$.session_request.argv[2]') FROM harness_turns WHERE chat_id='first'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let mut descriptor: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        descriptor["delivered"]
            .as_object_mut()
            .unwrap()
            .remove("spend_database");
        descriptor.as_object_mut().unwrap().remove("model");
        fs::write(&file, serde_json::to_vec(&descriptor).unwrap()).unwrap();
        database
            .execute_batch("DELETE FROM spend_launches_v1; DELETE FROM spend_requests_v1;")
            .unwrap();

        if !is_queued {
            fixture.chats.tick().await.unwrap();
        }
        fixture.sessions.tick().await.unwrap();

        assert!(fixture.terminals().is_empty());
        let id = fixture.only_card().await;
        fixture.service.decide_spend(&id, true).await.unwrap();
        let launch = fixture.launch_path().await;
        let updated: Value = serde_json::from_slice(&fs::read(&launch).unwrap()).unwrap();
        assert!(updated["delivered"]["spend_database"].is_string());
        assert_eq!(updated["model"], "preset");
        assert_eq!(
            fixture.finish_turn("first", &launch).await.state,
            TurnState::Completed
        );
    }
}

#[tokio::test]
async fn changing_an_unreported_agent_default_requires_approval_for_the_next_stage() {
    let (fixture, _) = Fixture::installed("agent-unconfirmed").await;
    fixture
        .environment
        .save_key("openrouter", &SecretValue::new(saved_key()).unwrap())
        .await
        .unwrap();
    fixture
        .environment
        .record_sign_in("openrouter", "fixture-agent")
        .await
        .unwrap();
    fixture.open_chat("first").await;
    fixture.quest("quest", &["first", "second"]);
    fixture.start("first", "start").await.unwrap_err();
    let id = fixture.only_card().await;
    fixture.service.decide_spend(&id, true).await.unwrap();
    fixture.start("first", "start").await.unwrap();
    let launch = fixture.launch_path().await;
    assert_eq!(
        fixture.finish_turn("first", &launch).await.state,
        TurnState::Completed
    );

    fs::write(fixture.agent_state("default-model"), "chosen").unwrap();
    fixture.open_chat("second").await;
    let result = fixture.start("second", "start").await;

    assert!(matches!(result, Err(HarnessError::AccountsHeld(_))));
    let second = fixture.only_card().await;
    assert_ne!(second, id);
    fixture.service.decide_spend(&second, true).await.unwrap();
    fixture.start("second", "start").await.unwrap();
    let launch = fixture.launch_path().await;
    assert_eq!(
        fixture.finish_turn("second", &launch).await.state,
        TurnState::Completed
    );
    let defaults = fs::read_to_string(fixture.agent_state("defaults.jsonl")).unwrap();
    assert!(defaults.ends_with("\"preset\"\n\"chosen\"\n"));
}

#[tokio::test]
async fn quest_spend_checks_provider_sources_case_and_competing_names() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture.quest("quest", &["source", "lower", "codex", "anthropic"]);
    let mut refused = Vec::new();
    for (chat, name, environment) in [
        (
            "source",
            "OPENROUTER_API_KEY",
            json!({"secret_environment":{"PROFILE_VALUE":"OPENROUTER_API_KEY"}}),
        ),
        (
            "lower",
            "openrouter_api_key",
            json!({"inherit":["openrouter_api_key"]}),
        ),
        (
            "codex",
            "CODEX_API_KEY",
            json!({"inherit":["CODEX_API_KEY"]}),
        ),
        (
            "anthropic",
            "ANTHROPIC_AUTH_TOKEN",
            json!({"inherit":["ANTHROPIC_AUTH_TOKEN"]}),
        ),
    ] {
        fixture.open_environment(chat, None, environment).await;

        let result = fixture.start(chat, "start").await;

        if matches!(result, Err(HarnessError::AccountsHeld(reason)) if reason.starts_with(name)) {
            refused.push(chat);
        }
    }
    assert_eq!(refused, ["source", "lower", "codex", "anthropic"]);
}

#[tokio::test]
async fn concurrent_spend_on_two_stages_shares_one_confirmed_approval() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    let approved = fixture.approved_stage().await;
    fixture.open_chat("second").await;
    fixture.open_chat("third").await;

    let (second, third) = tokio::try_join!(
        fixture.start("second", "start"),
        fixture.start("third", "start")
    )
    .unwrap();

    assert_ne!(second.session_id, third.session_id);
    let view = fixture
        .service
        .spend(ModelCatalog::embedded())
        .await
        .unwrap();
    assert_eq!(view.requests.len(), 1);
    assert_eq!(view.requests[0].card.id, approved);
    assert_eq!(view.requests[0].state, SpendState::Approved);
}

#[tokio::test]
async fn withdrawing_spend_keeps_the_finished_stage_and_holds_the_next_for_fresh_approval() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    let approved = fixture.approved_stage().await;
    let launch = fixture.launch_path().await;
    let finished = fixture.finish_turn("first", &launch).await;
    fixture.open_chat("second").await;

    fixture.service.withdraw_spend(&approved).await.unwrap();
    let next = fixture.start("second", "start").await;

    assert_eq!(finished.state, TurnState::Completed);
    assert!(matches!(next, Err(HarnessError::AccountsHeld(_))));
    assert_ne!(fixture.only_card().await, approved);
    assert!(fixture.service.spend_approvals().await.unwrap().is_empty());
}
