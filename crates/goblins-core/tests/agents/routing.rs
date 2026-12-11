//! Automatic routing to an installed agent that a probe found ready.

use super::*;
use goblins_core::{
    agents::{AccountState, AgentState, FailureCategory},
    integrations::{RouteDecision, RouteReasonCode},
};

impl Fixture {
    async fn automatic(&self) -> RouteDecision {
        self.catalog
            .route(&self.route(RouteSelection::Auto))
            .await
            .unwrap()
    }
}

fn blocked_by(decision: &RouteDecision, id: &str, code: RouteReasonCode) -> bool {
    decision.candidates.iter().any(|candidate| {
        candidate.profile_id == id && candidate.reasons.iter().any(|reason| reason.code == code)
    })
}

#[tokio::test]
async fn a_ready_installed_agent_is_chosen_without_being_named() {
    let (fixture, status) = Fixture::installed("agent-ready").await;

    let decision = fixture.automatic().await;
    let by_policy = fixture
        .catalog
        .route_for_policy(&fixture.route(RouteSelection::Auto), &BTreeSet::new())
        .await
        .unwrap();

    assert_eq!(status.state, AgentState::Ready);
    assert_eq!(
        decision.selected_profile_id.as_deref(),
        Some("fixture-agent")
    );
    let chosen = decision
        .candidates
        .iter()
        .find(|candidate| candidate.profile_id == "fixture-agent")
        .unwrap();
    assert!(chosen.eligible);
    assert!(chosen.executable.as_ref().unwrap().is_absolute());
    // An owner lane does not have to approve an agent that a probe found ready.
    assert_eq!(
        by_policy.selected_profile_id.as_deref(),
        Some("fixture-agent")
    );
}

#[tokio::test]
async fn an_agent_that_is_not_ready_is_never_chosen_automatically() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fs::write(
        fixture.agent_state("usage-limit"),
        "Usage limit reached. Try again in 2 hours.",
    )
    .unwrap();
    let launch = fixture.start_turn("chat-1").await;
    fixture.finish_turn("chat-1", &launch).await;
    fixture.service.tick().await.unwrap();
    let status = fixture.service.status("fixture-agent").await.unwrap();

    let decision = fixture.automatic().await;

    assert_eq!(status.state, AgentState::Failed);
    assert_eq!(decision.selected_profile_id, None);
    assert!(blocked_by(
        &decision,
        "fixture-agent",
        RouteReasonCode::AgentNotReady
    ));
}

#[tokio::test]
async fn an_agent_that_never_passed_a_probe_is_not_in_the_catalog_to_choose() {
    let (fixture, status) = Fixture::installed("agent-auth").await;

    let decision = fixture.automatic().await;

    assert_eq!(status.state, AgentState::NeedsSignIn);
    assert_eq!(decision.selected_profile_id, None);
    assert!(
        decision
            .candidates
            .iter()
            .all(|candidate| candidate.profile_id != "fixture-agent")
    );
}

#[tokio::test]
async fn rank_orders_ready_agents_as_it_orders_any_other_profile() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([
        fixture.agent("fixture-agent", "1.0.0", "agent-ready"),
        fixture.agent("another-agent", "1.0.0", "agent-ready")
    ]));
    fixture.install("fixture-agent").await.unwrap();
    fixture.install("another-agent").await.unwrap();
    let by_name = fixture.automatic().await;

    let mut catalog = fixture.catalog.catalog().await.unwrap();
    for profile in &mut catalog.document.harnesses {
        if profile.id == "fixture-agent" {
            profile.rank = 10;
        }
    }
    fixture
        .catalog
        .replace(catalog.revision, catalog.document)
        .await
        .unwrap();
    let by_rank = fixture.automatic().await;

    assert_eq!(
        by_name.selected_profile_id.as_deref(),
        Some("another-agent")
    );
    assert_eq!(
        by_rank.selected_profile_id.as_deref(),
        Some("fixture-agent")
    );
}

#[tokio::test]
async fn a_hand_added_acp_profile_is_still_run_only_when_named_and_never_searched_for() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    let mut catalog = fixture.catalog.catalog().await.unwrap();
    let mut by_hand = fixture.harness("fixture-agent").await.unwrap();
    by_hand.id = "by-hand".into();
    by_hand.rank = 100;
    // `sh` is on PATH, so a lookup would find it.
    by_hand.executable = "sh".into();
    catalog.document.harnesses.push(by_hand);
    fixture
        .catalog
        .replace(catalog.revision, catalog.document)
        .await
        .unwrap();

    let decision = fixture.automatic().await;

    assert_eq!(
        decision.selected_profile_id.as_deref(),
        Some("fixture-agent")
    );
    assert!(blocked_by(
        &decision,
        "by-hand",
        RouteReasonCode::DriverUnavailable
    ));
    let unsearched = decision
        .candidates
        .iter()
        .find(|candidate| candidate.profile_id == "by-hand")
        .unwrap();
    assert!(unsearched.executable.is_none());
}

#[tokio::test]
async fn the_folder_a_contained_turn_must_see_is_the_agents_own_version_folder() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    let program = fixture.harness("fixture-agent").await.unwrap().executable;

    let folder = fixture.service.install_folder(&program);
    let elsewhere = fixture.service.install_folder(Path::new("/usr/bin/env"));

    assert_eq!(folder, Some(fixture.folder("fixture-agent", "1.0.0")));
    assert_eq!(elsewhere, None);
}

#[tokio::test]
async fn an_agent_whose_install_record_is_gone_is_not_run_even_when_named() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    rusqlite::Connection::open(fixture.path("state/state.sqlite3"))
        .unwrap()
        .execute(
            "DELETE FROM agent_installs WHERE agent_id='fixture-agent'",
            [],
        )
        .unwrap();

    let (catalog, _service) = fixture.restart().await;
    let decision = catalog
        .route(&fixture.route_naming("fixture-agent"))
        .await
        .unwrap();

    assert_eq!(decision.selected_profile_id, None);
    assert!(blocked_by(
        &decision,
        "fixture-agent",
        RouteReasonCode::AgentNotReady
    ));
}

impl Fixture {
    async fn signed_in_twice() -> Self {
        let fixture = Self::homed("agent-auth").await;
        fixture
            .service
            .sign_in("fixture-agent", &operation(), Some("login"))
            .await
            .unwrap();
        fixture.sign_in_as("work", "login").await;
        fixture
    }

    fn at_limit(&self, account: &str) {
        fs::write(
            self.account_state(account, "usage-limit"),
            "Usage limit reached. Try again in 2 hours.",
        )
        .unwrap();
    }
}

fn mounted_home(launch: &Path) -> Value {
    let descriptor: Value = serde_json::from_slice(&fs::read(launch).unwrap()).unwrap();
    descriptor["containment"]["bubblewrap"]["home"].clone()
}

fn keys_launched(fixture: &Fixture, account: &str) -> Vec<String> {
    fs::read_to_string(fixture.account_state(account, "launches.jsonl"))
        .unwrap()
        .lines()
        .map(|line| {
            serde_json::from_str::<Value>(line).unwrap()["key"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn a_saved_key_signs_in_only_the_first_account_and_reaches_no_named_home() {
    let key = ["or", "good", "first", "account"].join("-");
    let fixture = Fixture::homed("agent-key").await;
    fixture.save_key(&key).await;
    fixture.sign_in_as("pending", "terminal-login").await;
    fixture.sign_in_as("work", "login").await;
    fixture.at_limit("default");
    let limited = fixture.start_turn("chat-1").await;
    fixture.finish_turn("chat-1", &limited).await;
    fixture.service.tick().await.unwrap();

    let moved = fixture.start_turn("chat-2").await;
    let finished = fixture.finish_turn("chat-2", &moved).await;

    let pending = fixture
        .service
        .account("fixture-agent", "pending")
        .await
        .unwrap();
    assert_eq!(pending.state, Some(AccountState::SignedOut));
    assert_eq!(mounted_home(&moved), json!(fixture.account_home("work")));
    assert_eq!(finished.state, goblins_core::harness::TurnState::Completed);
    assert!(keys_launched(&fixture, "default").contains(&key));
    for account in ["pending", "work"] {
        let keys = keys_launched(&fixture, account);
        assert!(
            !keys.is_empty() && keys.iter().all(String::is_empty),
            "{account}: {keys:?}"
        );
    }
}

#[tokio::test]
async fn new_work_moves_to_the_next_account_when_the_first_reaches_its_limit() {
    let fixture = Fixture::signed_in_twice().await;
    fixture.at_limit("default");
    let limited = fixture.start_turn("chat-1").await;
    let first_home = mounted_home(&limited);
    fixture.finish_turn("chat-1", &limited).await;
    fixture.service.tick().await.unwrap();

    let decision = fixture.automatic().await;
    let moved = fixture.start_turn("chat-2").await;
    let second_home = mounted_home(&moved);
    let finished = fixture.finish_turn("chat-2", &moved).await;

    let status = fixture.service.status("fixture-agent").await.unwrap();
    assert_eq!(status.state, AgentState::Failed);
    assert_eq!(
        decision.selected_profile_id.as_deref(),
        Some("fixture-agent")
    );
    assert_eq!(first_home, json!(fixture.account_home("default")));
    assert_eq!(second_home, json!(fixture.account_home("work")));
    assert_eq!(finished.state, goblins_core::harness::TurnState::Completed);
}

#[tokio::test]
async fn an_agent_with_every_account_at_its_limit_is_not_chosen() {
    let fixture = Fixture::signed_in_twice().await;
    fixture.at_limit("default");
    fixture.at_limit("work");
    for chat in ["chat-1", "chat-2"] {
        let launch = fixture.start_turn(chat).await;
        fixture.finish_turn(chat, &launch).await;
        fixture.service.tick().await.unwrap();
    }

    let decision = fixture.automatic().await;
    let work = fixture
        .service
        .account("fixture-agent", "work")
        .await
        .unwrap();

    assert_eq!(decision.selected_profile_id, None);
    assert!(blocked_by(
        &decision,
        "fixture-agent",
        RouteReasonCode::AgentNotReady
    ));
    let limit = work.limit.unwrap();
    assert_eq!(
        limit.category,
        goblins_core::agents::FailureCategory::UsageLimit
    );
    assert!(limit.retry_at_ms.is_some());
}

#[tokio::test]
async fn a_chat_started_while_every_account_is_held_is_refused_naming_each_and_until_when() {
    let fixture = Fixture::signed_in_twice().await;
    fixture.at_limit("default");
    fixture.at_limit("work");
    for chat in ["chat-1", "chat-2"] {
        let launch = fixture.start_turn(chat).await;
        fixture.finish_turn(chat, &launch).await;
        fixture.service.tick().await.unwrap();
    }
    let record = fixture
        .service
        .install_record("fixture-agent", "1.0.0")
        .await
        .unwrap()
        .unwrap();
    let request: ChatCreateRequest = serde_json::from_value(json!({
        "id": "chat-3", "kind": "acp", "executable": record.program, "cwd": fixture.project(),
        "options": {"acp_arguments": record.arguments, "timeout_seconds": 10}
    }))
    .unwrap();
    fixture.chats.create(request).await.unwrap();

    let refused = fixture
        .chats
        .turn(
            "chat-3",
            TurnRequest {
                id: "turn-1".into(),
                text: "Work".into(),
            },
        )
        .await;
    let decision = fixture.automatic().await;

    let held = "every account of Fixture Agent is held: default is at its usage limit until 1970-01-01T02:16:40Z; work is at its usage limit until 1970-01-01T02:16:40Z";
    assert_eq!(refused.unwrap_err().to_string(), held);
    assert!(
        fixture
            .chats
            .status("chat-3")
            .await
            .unwrap()
            .turns
            .is_empty()
    );
    let routed = decision
        .candidates
        .iter()
        .find(|candidate| candidate.profile_id == "fixture-agent")
        .unwrap();
    assert!(
        routed.reasons.iter().any(|reason| {
            reason.code == RouteReasonCode::AgentNotReady && reason.message == held
        }),
        "{:?}",
        routed.reasons
    );
}

#[tokio::test]
async fn a_session_stays_with_its_account_after_that_account_reaches_its_limit() {
    let fixture = Fixture::signed_in_twice().await;
    fixture.at_limit("default");
    let first = fixture.start_turn("chat-1").await;
    fixture.finish_turn("chat-1", &first).await;
    fixture.service.tick().await.unwrap();

    fixture
        .chats
        .turn(
            "chat-1",
            TurnRequest {
                id: "turn-2".into(),
                text: "Work".into(),
            },
        )
        .await
        .unwrap();
    fixture.chats.tick().await.unwrap();
    fixture.sessions.tick().await.unwrap();
    let terminal = fixture.terminals().pop().unwrap();
    let second = PathBuf::from(terminal["argv"][2].as_str().unwrap());

    assert_eq!(
        mounted_home(&second),
        json!(fixture.account_home("default"))
    );
}

impl Fixture {
    fn owner_state(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let state = self.path(name);
        fs::create_dir_all(&state).unwrap();
        for (file, text) in files {
            fs::write(state.join(file), text).unwrap();
        }
        state
    }

    async fn owner_turn(&self, chat: &str, owner_state: &Path) -> TurnRecord {
        let record = self
            .service
            .install_record("fixture-agent", "1.0.0")
            .await
            .unwrap()
            .unwrap();
        let project = self.project();
        let request: ChatCreateRequest = serde_json::from_value(json!({
            "id": chat, "kind": "acp", "executable": record.program, "cwd": project,
            "environment": {"set": {"FAKE_AGENT_STATE": owner_state}},
            "options": {"acp_arguments": record.arguments, "timeout_seconds": 10,
                        "sandbox": {"mode": "outside_sandbox"}}
        }))
        .unwrap();
        self.chats
            .grant_outside_sandbox(chat, &project)
            .await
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
        self.finish_turn(chat, &launch).await
    }
}

const OWNER_AT_LIMIT: [(&str, &str); 2] = [
    ("signed-in", "the owner"),
    ("usage-limit", "Usage limit reached. Try again in 2 hours."),
];

#[tokio::test]
async fn a_turn_run_outside_the_sandbox_charges_no_account_of_its_agent() {
    let fixture = Fixture::signed_in_twice().await;
    fixture.at_limit("default");
    let limited = fixture.start_turn("chat-1").await;
    fixture.finish_turn("chat-1", &limited).await;
    fixture.service.tick().await.unwrap();
    let owner_state = fixture.owner_state("owner-agent-state", &OWNER_AT_LIMIT);

    let finished = fixture.owner_turn("chat-owner", &owner_state).await;
    fixture.service.tick().await.unwrap();

    let work = fixture
        .service
        .account("fixture-agent", "work")
        .await
        .unwrap();
    assert_eq!(finished.state, goblins_core::harness::TurnState::Failed);
    assert_eq!(work.limit, None);
    assert!(work.is_available());
}

#[tokio::test]
async fn a_turn_outside_the_sandbox_at_a_limit_or_signed_out_leaves_the_first_account_as_it_was() {
    let fixture = Fixture::signed_in_twice().await;
    let at_limit = fixture.owner_state("owner-at-limit", &OWNER_AT_LIMIT);
    let signed_out = fixture.owner_state("owner-signed-out", &[]);

    let limited = fixture.owner_turn("chat-limited", &at_limit).await;
    fixture.service.tick().await.unwrap();
    let refused = fixture.owner_turn("chat-signed-out", &signed_out).await;
    fixture.service.tick().await.unwrap();

    let category = |turn: &TurnRecord| turn.failure.as_ref().map(|failure| failure.category);
    assert_eq!(category(&limited), Some(FailureCategory::UsageLimit));
    assert_eq!(category(&refused), Some(FailureCategory::NotSignedIn));
    let status = fixture.service.status("fixture-agent").await.unwrap();
    assert_eq!((status.state, status.reason), (AgentState::Ready, None));
    let first = fixture
        .service
        .account("fixture-agent", "default")
        .await
        .unwrap();
    assert_eq!(first.state, Some(AccountState::SignedIn));
    assert_eq!(first.limit, None);
    assert_eq!(
        fixture.automatic().await.selected_profile_id.as_deref(),
        Some("fixture-agent")
    );
}

#[tokio::test]
async fn a_named_account_held_by_a_limit_with_no_stated_reset_comes_back_when_the_agent_answers() {
    let fixture = Fixture::signed_in_twice().await;
    for account in ["default", "work"] {
        fs::write(
            fixture.account_state(account, "usage-limit"),
            "Usage limit reached.",
        )
        .unwrap();
    }
    let first = fixture.start_turn("chat-1").await;
    fixture.finish_turn("chat-1", &first).await;
    fixture.service.tick().await.unwrap();
    let second = fixture.start_turn("chat-2").await;
    fixture.finish_turn("chat-2", &second).await;
    fixture.service.tick().await.unwrap();
    fixture.clock.advance(30 * 24 * 3_600_000);
    fixture.service.tick().await.unwrap();
    let held = fixture
        .service
        .account("fixture-agent", "work")
        .await
        .unwrap();

    fixture.service.probe("fixture-agent").await.unwrap();

    let back = fixture
        .service
        .account("fixture-agent", "work")
        .await
        .unwrap();
    assert_eq!(mounted_home(&second), json!(fixture.account_home("work")));
    let limit = held.limit.as_ref().unwrap();
    assert_eq!(
        (limit.category, limit.retry_at_ms),
        (FailureCategory::UsageLimit, None)
    );
    assert!(!held.is_available());
    assert!(back.is_available(), "{back:?}");
}

#[tokio::test]
async fn a_turn_stored_before_accounts_existed_still_ends_on_the_first_account() {
    let fixture = Fixture::signed_in_twice().await;
    fixture.at_limit("default");
    let launch = fixture.start_turn("chat-1").await;
    fixture.finish_turn("chat-1", &launch).await;
    rusqlite::Connection::open(fixture.path("state/state.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE harness_turns SET stored=json_remove(stored,'$.account')",
            [],
        )
        .unwrap();

    fixture.service.tick().await.unwrap();

    let status = fixture.service.status("fixture-agent").await.unwrap();
    assert_eq!(status.state, AgentState::Failed);
    assert_eq!(
        status.reason.map(|reason| reason.category),
        Some(FailureCategory::UsageLimit)
    );
}
