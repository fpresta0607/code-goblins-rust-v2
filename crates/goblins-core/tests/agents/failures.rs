//! Failure reasons on the agent: journaled once as a typed event and
//! reflected in the agent's state.

use super::*;
use goblins_core::{
    agents::{AgentState, FailureCategory},
    harness::{ChatCreateRequest, TurnRecord, TurnRequest, TurnState, run_wrapper},
    integrations::RouteReasonCode,
};
use std::time::Duration;

impl Fixture {
    /// One turn of a chat on the installed agent, run through the real ACP
    /// wrapper as Herdr would start it, then seen by the controller.
    async fn turn(&self, chat: &str) -> TurnRecord {
        let record = self
            .service
            .install_record("fixture-agent", "1.0.0")
            .await
            .unwrap()
            .unwrap();
        let request: ChatCreateRequest = serde_json::from_value(json!({
            "id": chat, "kind": "acp", "executable": record.program, "cwd": self.root.path(),
            "environment": {"set": record.environment},
            "options": {"acp_arguments": record.arguments, "timeout_seconds": 10}
        }))
        .unwrap();
        self.chats.create(request).await.unwrap();
        let turn = TurnRequest {
            id: "turn-1".into(),
            text: "Work".into(),
        };
        self.chats.turn(chat, turn).await.unwrap();
        self.chats.tick().await.unwrap();
        self.sessions.tick().await.unwrap();
        let terminal = self.terminals().pop().unwrap();
        let launch = PathBuf::from(terminal["argv"][2].as_str().unwrap());
        run_wrapper(&launch).await.unwrap();
        self.end_terminals().await;
        self.chats.tick().await.unwrap();
        self.chats.status(chat).await.unwrap().turns.remove(0)
    }

    /// What the provider says when the fake agent is next prompted.
    fn limit(&self, words: &str) {
        fs::write(self.path("agent-state/usage-limit"), words).unwrap();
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

#[tokio::test]
async fn the_agent_is_probed_again_once_the_stated_retry_time_has_passed() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture.limit("Usage limit reached. Try again in 1 second.");
    fixture.turn("chat-1").await;
    fixture.service.tick().await.unwrap();
    let limited = fixture.service.status("fixture-agent").await.unwrap();
    let probes = fixture.agent_requests().len();

    fixture.service.tick().await.unwrap();
    let waiting = fixture.agent_requests().len();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    fixture.service.tick().await.unwrap();
    let after = fixture.service.status("fixture-agent").await.unwrap();

    assert_eq!(limited.state, AgentState::Failed);
    assert_eq!(waiting, probes, "nothing is probed before the stated time");
    assert_eq!(after.state, AgentState::Ready);
    assert_eq!(after.reason, None);
}

#[tokio::test]
async fn a_turn_refused_for_want_of_sign_in_marks_the_agent_signed_out() {
    let (fixture, _) = Fixture::installed("agent-auth").await;
    fs::write(fixture.path("agent-state/signed-in"), "for a while").unwrap();
    let signed_in = fixture.service.probe("fixture-agent").await.unwrap();
    fs::remove_file(fixture.path("agent-state/signed-in")).unwrap();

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
