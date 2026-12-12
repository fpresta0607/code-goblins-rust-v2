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
        let record = self
            .service
            .install_record("fixture-agent", "1.0.0")
            .await
            .unwrap()
            .unwrap();
        let request: ChatCreateRequest = serde_json::from_value(json!({
            "id": id, "model": model, "kind": "acp", "executable": record.program, "cwd": self.project(),
            "options": {"acp_arguments": record.arguments, "timeout_seconds": 10}
        }))
        .unwrap();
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
