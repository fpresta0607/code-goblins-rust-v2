//! Failure reasons on the agent: journaled once as a typed event and
//! reflected in the agent's state.

use super::*;
use goblins_core::{
    agents::{AgentState, FailureCategory},
    harness::{TurnRecord, TurnState},
    integrations::RouteReasonCode,
};

impl Fixture {
    /// One whole turn of a chat on the installed agent.
    async fn turn(&self, chat: &str) -> TurnRecord {
        let launch = self.start_turn(chat).await;
        self.finish_turn(chat, &launch).await
    }

    /// What the provider says when the fake agent is next prompted.
    fn limit(&self, words: &str) {
        fs::write(self.agent_state("usage-limit"), words).unwrap();
    }

    /// The typed failure events journaled for the agent, oldest first.
    async fn failures(&self) -> Vec<Value> {
        self.service
            .events("fixture-agent", 100)
            .await
            .unwrap()
            .into_iter()
            .filter(|event| event.kind == "agent.failure")
            .map(|event| event.data)
            .collect()
    }
}

#[tokio::test]
async fn a_usage_limit_in_a_turn_is_on_the_turn_and_takes_the_agent_out_of_routing() {
    let (fixture, ready) = Fixture::installed("agent-ready").await;
    fixture.limit("You've hit your usage limit. Try again in 2 hours 5 minutes.");

    let turn = fixture.turn("chat-1").await;
    fixture.service.tick().await.unwrap();
    let status = fixture.service.status("fixture-agent").await.unwrap();
    let decision = fixture
        .catalog
        .route(&fixture.route_naming("fixture-agent"))
        .await
        .unwrap();

    assert_eq!(ready.state, AgentState::Ready);
    assert_eq!(turn.state, TurnState::Failed);
    let shown = turn.failure.expect("the turn says why it failed");
    assert_eq!(shown.category, FailureCategory::UsageLimit);
    assert!(
        turn.error
            .unwrap()
            .contains("Try again in 2 hours 5 minutes")
    );
    assert_eq!(status.state, AgentState::Failed);
    let reason = status.reason.unwrap();
    assert_eq!(reason.category, FailureCategory::UsageLimit);
    assert_eq!(reason.retry_at_ms, shown.retry_at_ms);
    assert!(reason.retry_at_ms.unwrap() > reason.at_ms);
    assert_eq!(decision.selected_profile_id, None);
    assert!(decision.candidates.iter().any(|candidate| {
        candidate.profile_id == "fixture-agent"
            && candidate.reasons.iter().any(|reason| {
                reason.code == RouteReasonCode::AgentNotReady
                    && reason.message.contains("usage limit")
            })
    }));
}

#[tokio::test]
async fn a_turn_failure_is_journaled_once_however_often_the_controller_looks() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture.limit("Rate limit exceeded for this plan.");
    fixture.turn("chat-1").await;

    for _ in 0..3 {
        fixture.service.tick().await.unwrap();
    }
    let (_catalog, restarted) = fixture.restart().await;
    restarted.tick().await.unwrap();

    let failures = fixture.failures().await;
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0]["category"], "usage_limit");
    assert_eq!(failures[0]["source"], "turn");
    assert_eq!(failures[0]["chat_id"], "chat-1");
    assert_eq!(failures[0]["turn_id"], "turn-1");
    assert_eq!(failures[0]["retry_at_ms"], Value::Null);
}

const STATED_WAIT_MS: i64 = 1_000;

#[tokio::test]
async fn the_agent_is_probed_again_once_the_stated_retry_time_has_passed() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture.limit("Usage limit reached. Try again in 1 second.");
    fixture.turn("chat-1").await;
    fixture.service.tick().await.unwrap();
    let limited = fixture.service.status("fixture-agent").await.unwrap();
    let probes = fixture.agent_requests().len();

    fixture.clock.advance(STATED_WAIT_MS - 1);
    fixture.service.tick().await.unwrap();
    let waiting = fixture.agent_requests().len();
    fixture.clock.advance(1);
    fixture.service.tick().await.unwrap();
    let after = fixture.service.status("fixture-agent").await.unwrap();

    assert_eq!(limited.state, AgentState::Failed);
    assert_eq!(waiting, probes, "nothing is probed before the stated time");
    assert_eq!(after.state, AgentState::Ready);
    assert_eq!(after.reason, None);
    let reason = limited.reason.unwrap();
    assert_eq!(
        (reason.at_ms, reason.retry_at_ms),
        (CLOCK_START_MS, Some(CLOCK_START_MS + STATED_WAIT_MS)),
        "the stated wait is placed on the engine's clock from when the engine read the failure"
    );
}

#[tokio::test]
async fn a_turn_refused_for_want_of_sign_in_marks_the_agent_signed_out() {
    let (fixture, _) = Fixture::installed("agent-auth").await;
    fs::write(fixture.agent_state("signed-in"), "for a while").unwrap();
    let signed_in = fixture.service.probe("fixture-agent").await.unwrap();
    fs::remove_file(fixture.agent_state("signed-in")).unwrap();

    let turn = fixture.turn("chat-1").await;
    fixture.service.tick().await.unwrap();
    let status = fixture.service.status("fixture-agent").await.unwrap();

    assert_eq!(signed_in.state, AgentState::Ready);
    assert_eq!(turn.state, TurnState::Failed);
    assert_eq!(status.state, AgentState::NeedsSignIn);
    assert_eq!(
        status.reason.unwrap().category,
        FailureCategory::NotSignedIn
    );
}

#[tokio::test]
async fn a_failure_that_does_not_stop_the_agent_working_is_journaled_and_leaves_it_ready() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture.limit("The model is overloaded, please try later.");

    let turn = fixture.turn("chat-1").await;
    fixture.service.tick().await.unwrap();

    assert_eq!(turn.failure.unwrap().category, FailureCategory::Other);
    assert_eq!(
        fixture.service.status("fixture-agent").await.unwrap().state,
        AgentState::Ready
    );
    let failures = fixture.failures().await;
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0]["category"], "other");
    assert!(
        failures[0]["message"]
            .as_str()
            .unwrap()
            .contains("overloaded")
    );
}

const STEPS_A_DEEPER_INDEX_CAN_ADD: u64 = 64;

async fn steps_of_a_look_behind(finished: usize) -> u64 {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture.turn("chat-1").await;
    fixture.service.tick().await.unwrap();
    let mut database = rusqlite::Connection::open(fixture.path("state/state.sqlite3")).unwrap();
    let history = database.transaction().unwrap();
    for number in 0..finished {
        let chat = format!("finished-{number}");
        let turn = json!({"record":{"state":"completed","updated_at_ms":number}});
        history
            .execute(
                "INSERT INTO harness_chats(id,stored) VALUES(?1,'{}')",
                [&chat],
            )
            .unwrap();
        history
            .execute(
                "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES(?1,'turn',0,?2)",
                rusqlite::params![chat, turn.to_string()],
            )
            .unwrap();
    }
    history.commit().unwrap();

    let before = fixture.sessions.store.steps();
    fixture.service.tick().await.unwrap();
    fixture.sessions.store.steps() - before
}

#[tokio::test]
async fn the_controller_reads_no_turn_that_finished_before_its_last_look() {
    let few = steps_of_a_look_behind(100).await;
    let many = steps_of_a_look_behind(5_000).await;

    assert!(
        many <= few + STEPS_A_DEEPER_INDEX_CAN_ADD,
        "SQLite steps of a look behind 100 and 5000 older turns: {few}, {many}"
    );
}

#[tokio::test]
async fn more_failed_turns_than_one_look_takes_in_the_same_millisecond_are_each_journaled_once() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture.limit("The model is overloaded, please try later.");
    fixture.turn("chat-1").await;
    fixture.service.tick().await.unwrap();
    let copies = 300;
    rusqlite::Connection::open(fixture.path("state/state.sqlite3"))
        .unwrap()
        .execute_batch(&format!(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<{copies})
             INSERT INTO harness_chats(id,stored) SELECT 'copy-'||i,stored FROM harness_chats,n WHERE id='chat-1';
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<{copies})
             INSERT INTO harness_turns(chat_id,id,ordinal,stored)
             SELECT 'copy-'||i,id,ordinal,json_set(stored,'$.record.updated_at_ms',json_extract(stored,'$.record.updated_at_ms')+1)
             FROM harness_turns,n WHERE chat_id='chat-1';"
        ))
        .unwrap();

    for _ in 0..3 {
        fixture.service.tick().await.unwrap();
    }

    let journaled: Vec<String> = fixture
        .service
        .events("fixture-agent", 500)
        .await
        .unwrap()
        .into_iter()
        .filter(|event| event.kind == "agent.failure")
        .map(|event| event.data["chat_id"].as_str().unwrap().to_owned())
        .collect();
    let distinct: BTreeSet<&String> = journaled.iter().collect();
    assert_eq!((journaled.len(), distinct.len()), (copies + 1, copies + 1));
}

#[tokio::test]
async fn a_probe_that_fails_journals_one_typed_failure() {
    let (fixture, status) = Fixture::installed("agent-crash").await;

    let failures = fixture.failures().await;

    assert_eq!(status.state, AgentState::Failed);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_eq!(failures[0]["category"], "crashed");
    assert_eq!(failures[0]["source"], "probe");
    assert!(
        failures[0]["message"]
            .as_str()
            .unwrap()
            .contains("its runtime is missing")
    );
}

#[tokio::test]
async fn a_sign_in_that_stops_being_accepted_raises_the_same_card_with_the_agents_words_cleaned() {
    let (fixture, _) = Fixture::installed("agent-auth").await;
    fs::write(fixture.agent_state("signed-in"), "for a while").unwrap();
    fixture.service.probe("fixture-agent").await.unwrap();
    let before = fixture.service.sign_in_cards().await.unwrap();
    let override_mark = char::from_u32(0x202e).unwrap();
    fs::write(
        fixture.agent_state("refusal-words"),
        format!(
            "Your session expired{override_mark} at noon
sign in again {}",
            "x".repeat(600)
        ),
    )
    .unwrap();
    fs::remove_file(fixture.agent_state("signed-in")).unwrap();

    fixture.turn("chat-1").await;
    fixture.service.tick().await.unwrap();
    let cards = fixture.service.sign_in_cards().await.unwrap();

    assert!(before.is_empty());
    assert_eq!(cards.len(), 1);
    let card = &cards[0];
    assert_eq!(card.id, "sign-in-fixture-agent-default");
    assert_eq!(card.cause, goblins_core::agents::SignInCause::Expired);
    let reason = card.reason.as_deref().unwrap();
    assert!(
        reason.contains("Your session expired at noon sign in again"),
        "{reason}"
    );
    assert!(!reason.contains(override_mark));
    assert!(!reason.chars().any(char::is_control));
    assert!(reason.ends_with("..."), "{reason}");
    assert!(reason.chars().count() <= 483, "{reason}");
}

#[tokio::test]
async fn an_agent_that_was_never_signed_in_has_a_card_that_is_not_called_expired() {
    let (fixture, _) = Fixture::installed("agent-auth").await;

    let cards = fixture.service.sign_in_cards().await.unwrap();

    assert_eq!(cards.len(), 1);
    assert_eq!(
        cards[0].cause,
        goblins_core::agents::SignInCause::NotSignedIn
    );
}
