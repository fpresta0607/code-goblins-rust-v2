//! Probing an installed agent: `initialize` and a session setup, never a prompt.

use super::*;
use goblins_core::{
    agents::{AgentError, AgentState, FailureCategory, SignInKind},
    integrations::{ReasonSeverity, RouteReasonCode},
};
use std::time::Duration;

#[tokio::test]
async fn a_probe_keeps_only_its_sessions_modes_and_current_selection() {
    let fixture = Fixture::homed("agent-modes").await;
    fixture.sign_in_as("work", "login").await;
    let named = fixture
        .service
        .account("fixture-agent", "work")
        .await
        .unwrap();
    let named_options = named.config_options.unwrap();
    let named_mode = named_options
        .iter()
        .find(|option| option.category == "mode")
        .unwrap();
    assert_eq!(named_mode.selected, "ask");
    let report = fixture
        .service
        .install_record("fixture-agent", "1.0.0")
        .await
        .unwrap()
        .unwrap()
        .report
        .unwrap();

    let options = report.config_options.unwrap();
    let mode = options
        .iter()
        .find(|option| option.category == "mode")
        .unwrap();
    assert_eq!(mode.selected, "plan");
    assert_eq!(mode.selected_name, "Plan");
    assert_eq!(mode.choices.len(), 2);
    assert!(options.iter().any(|option| option.category == "model"));
}

#[tokio::test]
async fn a_newly_installed_agent_is_probed_and_ready_with_what_it_reported() {
    let (fixture, status) = Fixture::installed("agent-ready").await;

    let record = fixture
        .service
        .install_record("fixture-agent", "1.0.0")
        .await
        .unwrap()
        .unwrap();

    assert_eq!(status.state, AgentState::Ready);
    assert_eq!(status.reason, None);
    let report = record.report.clone().expect("a probe leaves a report");
    assert_eq!(report.protocol_version, 1);
    assert_eq!(report.agent_name.as_deref(), Some("fixture-agent"));
    assert_eq!(report.agent_version.as_deref(), Some("9.9.9"));
    assert!(report.capabilities.load_session);
    assert!(report.capabilities.prompt_image);
    assert!(!report.capabilities.prompt_audio);
    let methods: Vec<_> = report
        .sign_in_methods
        .iter()
        .map(|method| (method.id.as_str(), method.kind))
        .collect();
    assert_eq!(
        methods,
        [
            ("login", SignInKind::Agent),
            ("terminal-login", SignInKind::Terminal)
        ]
    );
    let terminal = &report.sign_in_methods[1];
    assert_eq!(terminal.arguments, ["--login"]);
    assert_eq!(terminal.environment_names, ["FAKE_LOGIN_HINT"]);
    let options = report
        .config_options
        .expect("session setup returned options");
    let model = options
        .iter()
        .find(|option| option.category == "model")
        .unwrap();
    assert_eq!(model.selected, "preset");
    let choices: Vec<_> = model
        .choices
        .iter()
        .map(|choice| choice.value.as_str())
        .collect();
    assert_eq!(choices, ["preset", "chosen"]);
    assert!(
        options
            .iter()
            .any(|option| option.category == "thought_level")
    );
    assert!(record.probed_at_ms.is_some());
    // A variable's value is the agent's own business; only its name is kept.
    assert!(
        !serde_json::to_string(&record)
            .unwrap()
            .contains("private-hint-value")
    );
}

#[tokio::test]
async fn a_probe_starts_the_installed_program_and_never_sends_a_prompt() {
    let (fixture, _) = Fixture::installed("agent-ready").await;

    let launches = fs::read_to_string(fixture.agent_state("launches.jsonl")).unwrap();

    assert_eq!(fixture.agent_requests(), ["initialize", "session/new"]);
    let launch: Value = serde_json::from_str(launches.lines().next().unwrap()).unwrap();
    assert_eq!(launch["argv"], json!(["agent-ready"]));
}

#[tokio::test]
async fn an_agent_that_refuses_a_session_for_want_of_sign_in_needs_sign_in() {
    let (fixture, status) = Fixture::installed("agent-auth").await;

    let record = fixture
        .service
        .install_record("fixture-agent", "1.0.0")
        .await
        .unwrap()
        .unwrap();

    assert_eq!(status.state, AgentState::NeedsSignIn);
    let reason = status.reason.expect("the agent's own words are kept");
    assert_eq!(reason.category, FailureCategory::NotSignedIn);
    assert!(
        reason.message.contains("Run the fixture login first"),
        "{}",
        reason.message
    );
    let report = record.report.expect("its sign-in methods are still known");
    assert_eq!(report.sign_in_methods.len(), 2);
    assert_eq!(report.config_options, None);
}

#[tokio::test]
async fn a_probe_on_demand_replaces_the_earlier_result() {
    let (fixture, before) = Fixture::installed("agent-auth").await;
    fs::write(fixture.agent_state("signed-in"), "by hand").unwrap();

    let after = fixture.service.probe("fixture-agent").await.unwrap();

    assert_eq!(before.state, AgentState::NeedsSignIn);
    assert_eq!(after.state, AgentState::Ready);
    assert_eq!(after.reason, None);
    assert_eq!(
        fixture.service.status("fixture-agent").await.unwrap().state,
        AgentState::Ready
    );
}

#[tokio::test]
async fn an_agent_that_exits_before_answering_is_failed_with_what_it_printed() {
    let (_fixture, status) = Fixture::installed("agent-crash").await;

    let reason = status.reason.expect("a failed agent says why");

    assert_eq!(status.state, AgentState::Failed);
    assert_eq!(status.version.as_deref(), Some("1.0.0"));
    assert_eq!(reason.category, FailureCategory::Crashed);
    assert!(
        reason.message.contains("its runtime is missing"),
        "{}",
        reason.message
    );
}

#[tokio::test]
async fn an_agent_that_never_answers_is_failed_when_the_probe_runs_out_of_time() {
    let fixture = Fixture::with(|config| config.probe_timeout = Duration::from_millis(300)).await;
    fixture.registry(json!([fixture.agent(
        "fixture-agent",
        "1.0.0",
        "agent-hang"
    )]));

    let status = fixture.install("fixture-agent").await.unwrap();

    assert_eq!(status.state, AgentState::Failed);
    assert_eq!(status.reason.unwrap().category, FailureCategory::TimedOut);
}

#[tokio::test]
async fn an_agent_whose_program_is_gone_is_failed_as_not_installed() {
    let (fixture, ready) = Fixture::installed("agent-ready").await;
    let folder = fixture.folder("fixture-agent", "1.0.0");
    writable(&folder);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    fs::remove_dir_all(folder.join("node_modules")).unwrap();

    let status = fixture.service.probe("fixture-agent").await.unwrap();

    assert_eq!(ready.state, AgentState::Ready);
    assert_eq!(status.state, AgentState::Failed);
    assert_eq!(
        status.reason.unwrap().category,
        FailureCategory::NotInstalled
    );
}

#[tokio::test]
async fn an_agent_that_was_never_installed_cannot_be_probed() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));

    let error = fixture.service.probe("fixture-agent").await.unwrap_err();

    assert!(matches!(error, AgentError::NotFound(_)), "{error}");
    assert!(fixture.agent_requests().is_empty());
}

#[tokio::test]
async fn an_installed_agent_joins_the_catalog_only_once_a_probe_has_passed() {
    let (fixture, status) = Fixture::installed("agent-auth").await;
    let named = fixture.route_naming("fixture-agent");

    let unlisted = fixture.harness("fixture-agent").await;
    let refused = fixture.catalog.route(&named).await.unwrap_err();
    fs::write(fixture.agent_state("signed-in"), "by hand").unwrap();
    fixture.service.probe("fixture-agent").await.unwrap();
    let allowed = fixture.catalog.route(&named).await.unwrap();

    assert_eq!(status.state, AgentState::NeedsSignIn);
    assert!(unlisted.is_none());
    assert!(
        matches!(
            refused,
            goblins_core::integrations::IntegrationError::NotFound(_)
        ),
        "{refused}"
    );
    assert_eq!(
        allowed.selected_profile_id.as_deref(),
        Some("fixture-agent")
    );
}

#[tokio::test]
async fn an_agent_that_passed_and_was_then_signed_out_is_refused_with_the_reason() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.agent(
        "fixture-agent",
        "1.0.0",
        "agent-auth"
    )]));
    fs::create_dir_all(fixture.agent_state("")).unwrap();
    fs::write(fixture.agent_state("signed-in"), "before").unwrap();
    fixture.install("fixture-agent").await.unwrap();
    fs::remove_file(fixture.agent_state("signed-in")).unwrap();
    fixture.service.probe("fixture-agent").await.unwrap();

    let refused = fixture
        .catalog
        .route(&fixture.route_naming("fixture-agent"))
        .await
        .unwrap();

    assert_eq!(refused.selected_profile_id, None);
    let candidate = refused
        .candidates
        .iter()
        .find(|candidate| candidate.profile_id == "fixture-agent")
        .unwrap();
    assert!(candidate.executable.is_none());
    assert!(candidate.reasons.iter().any(|reason| {
        reason.code == RouteReasonCode::AgentNotReady
            && reason.severity == ReasonSeverity::Blocker
            && reason.message.contains("sign")
    }));
}

#[tokio::test]
async fn readiness_is_known_again_after_a_restart_without_another_probe() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    let probes = fixture.agent_requests().len();

    let (catalog, _service) = fixture.restart().await;
    let decision = catalog
        .route(&fixture.route_naming("fixture-agent"))
        .await
        .unwrap();

    assert_eq!(
        decision.selected_profile_id.as_deref(),
        Some("fixture-agent")
    );
    assert_eq!(fixture.agent_requests().len(), probes);
}
