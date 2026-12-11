//! Signing an agent in through the methods it advertises.

use super::*;
use goblins_core::agents::{AgentError, AgentState, FailureCategory, SignInOutcome};

impl Fixture {
    /// An installed agent that refuses sessions until it is signed in.
    async fn signed_out(mode: &str) -> Self {
        let fixture = Self::new().await;
        fixture.registry(json!([fixture.agent("fixture-agent", "1.0.0", mode)]));
        let status = fixture.install("fixture-agent").await.unwrap();
        assert_eq!(status.state, AgentState::NeedsSignIn);
        fixture
    }
}

#[tokio::test]
async fn a_first_install_that_needs_a_sign_in_tells_routing_so() {
    let fixture = Fixture::signed_out("agent-auth").await;

    let snapshot = fixture.catalog.catalog().await.unwrap();

    let readiness = &snapshot.agents["fixture-agent"];
    assert!(!readiness.ready);
    assert!(
        readiness.reason.contains("needs a sign-in"),
        "{}",
        readiness.reason
    );
}

#[tokio::test]
async fn the_agents_own_method_signs_it_in_and_a_session_then_proves_it() {
    let fixture = Fixture::signed_out("agent-auth").await;

    let signed = fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("login"))
        .await
        .unwrap();

    assert_eq!(signed.outcome, SignInOutcome::SignedIn);
    assert_eq!(signed.method_id.as_deref(), Some("login"));
    assert_eq!(signed.session_id, None);
    assert_eq!(signed.agent.state, AgentState::Ready);
    assert_eq!(signed.agent.reason, None);
    assert_eq!(
        fixture.agent_requests()[2..],
        ["initialize", "authenticate", "session/new"]
    );
}

#[tokio::test]
async fn a_refused_sign_in_leaves_the_agent_signed_out_with_its_own_words() {
    let fixture = Fixture::signed_out("agent-auth-refused").await;

    let refused = fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("login"))
        .await
        .unwrap();

    assert_eq!(refused.outcome, SignInOutcome::NotSignedIn);
    assert_eq!(refused.agent.state, AgentState::NeedsSignIn);
    let reason = refused.agent.reason.unwrap();
    assert_eq!(reason.category, FailureCategory::NotSignedIn);
    assert!(reason.message.contains("was refused"), "{}", reason.message);
}

#[tokio::test]
async fn a_terminal_method_starts_the_agents_own_login_as_a_herdr_session() {
    let fixture = Fixture::signed_out("agent-auth").await;

    let started = fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("terminal-login"))
        .await
        .unwrap();
    fixture.sessions.tick().await.unwrap();

    assert_eq!(started.outcome, SignInOutcome::TerminalStarted);
    let session_id = started
        .session_id
        .clone()
        .expect("the UI shows this session in a tile");
    assert_eq!(
        fixture.sessions.status(&session_id).await.unwrap().id,
        session_id
    );
    assert_eq!(started.agent.state, AgentState::NeedsSignIn);
    assert_eq!(
        started.agent.sign_in.as_ref().unwrap().session_id,
        session_id
    );
    let terminals = fixture.terminals();
    assert_eq!(terminals.len(), 1);
    let argv: Vec<&str> = terminals[0]["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|argument| argument.as_str().unwrap())
        .collect();
    assert_eq!(argv.len(), 3);
    assert_eq!(argv[1], goblins_core::agents::LOGIN_COMMAND);
    let descriptor = PathBuf::from(argv[2]);
    assert_eq!(
        fs::metadata(&descriptor).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let kept = format!(
        "{}{}{}{}",
        serde_json::to_string(&started).unwrap(),
        serde_json::to_string(&fixture.service.installs("fixture-agent").await.unwrap()).unwrap(),
        serde_json::to_string(&fixture.sessions.status(&session_id).await.unwrap()).unwrap(),
        String::from_utf8_lossy(&fs::read(fixture.path("runtime.json")).unwrap()),
    );
    assert!(!kept.contains("private-hint-value"));
    let agent_files = fixture.folder("fixture-agent", "1.0.0");
    let holding: Vec<PathBuf> = files_containing(&fixture.path("state"), "private-hint-value")
        .into_iter()
        .filter(|path| {
            !path.starts_with(&agent_files)
                && !path.starts_with(fixture.agent_home("fixture-agent"))
        })
        .collect();
    assert_eq!(holding, [descriptor.canonicalize().unwrap()]);

    let login = goblins_core::agents::login_command(&descriptor)
        .await
        .unwrap()
        .output()
        .unwrap();

    assert!(login.status.success());
    assert!(!descriptor.exists());
    let launched: Value = serde_json::from_str(
        fs::read_to_string(fixture.agent_state("launches.jsonl"))
            .unwrap()
            .lines()
            .last()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(launched["argv"], json!(["agent-auth", "--login"]));
    assert_eq!(launched["hint"], "private-hint-value");
    assert_eq!(launched["engine"], Value::Null);
}

#[tokio::test]
async fn the_agent_is_probed_again_when_its_login_terminal_ends() {
    let fixture = Fixture::signed_out("agent-auth").await;
    fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("terminal-login"))
        .await
        .unwrap();
    fixture.sessions.tick().await.unwrap();
    let before = fixture.agent_requests().len();

    fixture.service.tick().await.unwrap();
    let waiting = fixture.service.status("fixture-agent").await.unwrap();
    let unprobed = fixture.agent_requests().len();
    fs::write(fixture.agent_state("signed-in"), "in the terminal").unwrap();
    fixture.end_terminals().await;
    fixture.service.tick().await.unwrap();
    let after = fixture.service.status("fixture-agent").await.unwrap();

    assert_eq!(waiting.state, AgentState::NeedsSignIn);
    assert!(waiting.sign_in.is_some());
    assert_eq!(unprobed, before, "a live login terminal is left alone");
    assert_eq!(after.state, AgentState::Ready);
    assert_eq!(after.sign_in, None);
}

#[tokio::test]
async fn a_login_terminal_that_ends_across_a_stop_is_cleared_and_can_be_opened_again() {
    let fixture = Fixture::signed_out("agent-auth").await;
    fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("terminal-login"))
        .await
        .unwrap();
    fixture.sessions.tick().await.unwrap();
    fixture.end_terminals().await;

    let (_catalog, restarted) = fixture.restart().await;
    restarted.tick().await.unwrap();
    let after = restarted.status("fixture-agent").await.unwrap();
    let probes = fixture.agent_requests().len();
    restarted.tick().await.unwrap();
    let probes_later = fixture.agent_requests().len();
    let again = restarted
        .sign_in("fixture-agent", &operation(), Some("terminal-login"))
        .await
        .unwrap();

    assert_eq!(after.state, AgentState::NeedsSignIn);
    assert_eq!(after.sign_in, None);
    assert_eq!(probes_later, probes, "an ended login is probed once");
    assert_eq!(again.outcome, SignInOutcome::TerminalStarted);
}

#[tokio::test]
async fn an_agent_whose_ended_login_cannot_be_recorded_does_not_hold_up_the_others() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([
        fixture.agent("fixture-agent", "1.0.0", "agent-auth"),
        fixture.agent("other-agent", "1.0.0", "agent-auth")
    ]));
    for id in ["fixture-agent", "other-agent"] {
        fixture.install(id).await.unwrap();
        fixture
            .service
            .sign_in(id, &operation(), Some("terminal-login"))
            .await
            .unwrap();
    }
    fixture.sessions.tick().await.unwrap();
    fixture.end_terminals().await;
    rusqlite::Connection::open(fixture.path("state/state.sqlite3"))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER stop_one BEFORE UPDATE ON agent_status
             WHEN old.agent_id='fixture-agent'
             BEGIN SELECT RAISE(ABORT,'this agent cannot be written'); END;",
        )
        .unwrap();

    let ticked = fixture.service.tick().await;
    let stuck = fixture.service.status("fixture-agent").await.unwrap();
    let other = fixture.service.status("other-agent").await.unwrap();

    assert!(ticked.is_err());
    assert!(stuck.sign_in.is_some());
    assert_eq!(other.sign_in, None);
    assert_eq!(other.state, AgentState::NeedsSignIn);
}

#[tokio::test]
async fn a_sign_in_that_names_no_method_lists_the_choices_and_starts_nothing() {
    let fixture = Fixture::signed_out("agent-auth").await;
    let before = fixture.agent_requests().len();

    let asked = fixture
        .service
        .sign_in("fixture-agent", &operation(), None)
        .await
        .unwrap();

    assert_eq!(asked.outcome, SignInOutcome::ChooseMethod);
    assert_eq!(asked.method_id, None);
    let offered: Vec<_> = asked.methods.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(offered, ["login", "terminal-login"]);
    assert_eq!(fixture.agent_requests().len(), before);
    assert!(fixture.sessions.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_method_the_agent_did_not_advertise_is_refused() {
    let fixture = Fixture::signed_out("agent-auth").await;

    let unknown = fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("made-up"))
        .await
        .unwrap_err();
    let missing = fixture
        .service
        .sign_in("nobody", &operation(), Some("login"))
        .await
        .unwrap_err();

    assert!(matches!(unknown, AgentError::Invalid(_)), "{unknown}");
    assert!(matches!(missing, AgentError::NotFound(_)), "{missing}");
    assert!(fixture.sessions.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_sign_in_refused_before_it_starts_leaves_its_operation_id_unused() {
    let fixture = Fixture::signed_out("agent-auth").await;

    let refused = fixture
        .service
        .sign_in("fixture-agent", "press-1", Some("made-up"))
        .await
        .unwrap_err();
    let signed = fixture
        .service
        .sign_in("fixture-agent", "press-1", Some("login"))
        .await
        .unwrap();

    assert!(matches!(refused, AgentError::Invalid(_)), "{refused}");
    assert_eq!(signed.outcome, SignInOutcome::SignedIn);
}

#[tokio::test]
async fn repeating_a_sign_in_operation_starts_no_second_terminal() {
    let fixture = Fixture::signed_out("agent-auth").await;
    let sign_in = || {
        fixture
            .service
            .sign_in("fixture-agent", "press-1", Some("terminal-login"))
    };
    let first = sign_in().await.unwrap();

    let repeated = sign_in().await.unwrap();

    assert_eq!(repeated.outcome, SignInOutcome::TerminalStarted);
    assert_eq!(repeated.session_id, first.session_id);
    assert_eq!(fixture.sessions.list().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_signed_out_agent_raises_one_sign_in_card_that_closes_when_it_signs_in() {
    let fixture = Fixture::signed_out("agent-auth").await;

    let first = fixture.service.sign_in_cards().await.unwrap();
    fixture.service.probe("fixture-agent").await.unwrap();
    let after_a_probe = fixture.service.sign_in_cards().await.unwrap();
    fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("login"))
        .await
        .unwrap();
    let signed_in = fixture.service.sign_in_cards().await.unwrap();

    assert_eq!(first.len(), 1);
    let card = &first[0];
    assert_eq!(card.id, "sign-in-fixture-agent-default");
    assert_eq!(card.agent_id, "fixture-agent");
    assert_eq!(card.account, "default");
    assert_eq!(card.version.as_deref(), Some("1.0.0"));
    assert_eq!(card.session_id, None);
    assert!(
        card.reason
            .as_deref()
            .is_some_and(|reason| reason.contains("Run the fixture login first")),
        "{card:?}"
    );
    assert_eq!(after_a_probe.len(), 1);
    assert_eq!(after_a_probe[0].id, card.id);
    assert_eq!(after_a_probe[0].created_at_ms, card.created_at_ms);
    assert!(signed_in.is_empty());
}

#[tokio::test]
async fn a_sign_in_card_names_the_login_terminal_while_it_is_open() {
    let fixture = Fixture::signed_out("agent-auth").await;
    let started = fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("terminal-login"))
        .await
        .unwrap();
    fixture.sessions.tick().await.unwrap();

    let open = fixture.service.sign_in_cards().await.unwrap();
    fs::write(fixture.agent_state("signed-in"), "in the terminal").unwrap();
    fixture.end_terminals().await;
    fixture.service.tick().await.unwrap();
    let closed = fixture.service.sign_in_cards().await.unwrap();

    assert_eq!(open.len(), 1);
    assert_eq!(open[0].session_id, started.session_id);
    assert!(closed.is_empty());
}
