use super::*;
use goblins_core::{
    agents::{AgentError, SpendState},
    decision_model::ModelCatalog,
    harness::HarnessError,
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
    assert_eq!(after.requests[0].state, SpendState::Consumed);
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
            if reason == "the owner declined spending on the OpenRouter key for this stage"),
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
