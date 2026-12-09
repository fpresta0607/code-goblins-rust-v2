//! The one read behind the first-run screen and Settings.

use super::*;
use goblins_core::agents::{AgentError, AgentState, FailureCategory};

#[tokio::test]
async fn an_installed_agent_is_listed_with_its_state_and_what_the_registry_now_offers() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    let mut newer = fixture.agent("fixture-agent", "1.1.0", "agent-ready");
    newer["icon"] = json!("https://cdn.fixture.invalid/fixture-agent.svg");
    fixture.registry(json!([newer]));

    let overview = fixture.service.overview().await.unwrap();

    assert_eq!(overview.agents.len(), 1);
    let agent = &overview.agents[0];
    assert_eq!(agent.id, "fixture-agent");
    assert_eq!(agent.name, "Fixture Agent");
    assert_eq!(agent.state, AgentState::Ready);
    assert_eq!(agent.version, "1.0.0");
    assert_eq!(agent.offered_version.as_deref(), Some("1.1.0"));
    assert!(agent.update_available);
    assert!(
        !serde_json::to_string(&overview)
            .unwrap()
            .contains("cdn.fixture.invalid")
    );
    assert_eq!(agent.reason, None);
    let report = agent.report.as_ref().expect("what the agent reported");
    assert_eq!(report.sign_in_methods.len(), 2);
    assert!(agent.probed_at_ms.is_some());
    assert!(overview.available.is_empty());
    assert_eq!(overview.registry.source, "live");
}

#[tokio::test]
async fn agents_that_can_be_installed_are_listed_in_the_registrys_own_order() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([
        fixture.npx_agent("zeta-agent", "2.0.0"),
        {"id": "python-agent", "name": "Python Agent", "version": "3.0.0",
         "distribution": {"uvx": {"package": "python-agent==3.0.0"}}},
        fixture.npx_agent("alpha-agent", "1.0.0")
    ]));

    let overview = fixture.service.overview().await.unwrap();

    let listed: Vec<_> = overview
        .available
        .iter()
        .map(|agent| (agent.id.as_str(), agent.installable))
        .collect();
    assert_eq!(
        listed,
        [
            ("zeta-agent", true),
            ("python-agent", false),
            ("alpha-agent", true)
        ]
    );
    assert!(overview.agents.is_empty());
    let python = &overview.available[1];
    assert_eq!(python.state, AgentState::NotInstalled);
    assert_eq!(python.version, "3.0.0");
    assert_eq!(python.distributions, ["uvx"]);
    assert!(python.unavailable_reason.as_ref().unwrap().contains("uvx"));
    assert_eq!(overview.available[0].unavailable_reason, None);
}

#[tokio::test]
async fn an_agent_whose_install_failed_is_offered_again_with_the_reason() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    fs::write(fixture.path("tools/npm-fail"), "").unwrap();
    fixture.install("fixture-agent").await.unwrap_err();

    let overview = fixture.service.overview().await.unwrap();

    assert!(overview.agents.is_empty());
    let offered = &overview.available[0];
    assert_eq!(offered.state, AgentState::Failed);
    let reason = offered.reason.as_ref().unwrap();
    assert_eq!(reason.category, FailureCategory::InstallFailed);
    assert!(reason.message.contains("404 Not Found"));
}

#[tokio::test]
async fn the_starter_agents_are_offered_in_their_own_order_when_the_registry_is_unreachable() {
    let fixture = Fixture::new().await;

    let overview = fixture.service.overview().await.unwrap();

    let ids: Vec<_> = overview
        .available
        .iter()
        .map(|agent| agent.id.as_str())
        .collect();
    assert_eq!(overview.registry.source, "starter");
    assert_eq!(
        ids,
        ["pi-acp", "claude-acp", "codex-acp", "gemini", "opencode"]
    );
    assert!(overview.available.iter().all(|agent| agent.installable));
}

#[tokio::test]
async fn every_agent_reads_as_not_ready_when_the_start_check_fails() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture.registry(json!([
        fixture.npx_agent("fixture-agent", "1.0.0"),
        fixture.npx_agent("other-agent", "1.0.0")
    ]));
    let requests = fixture.agent_requests().len();

    let service = fixture.restart_without_sandbox().await;
    let overview = service.overview().await.unwrap();
    let probed = service.probe("fixture-agent").await.unwrap_err();
    let installed = service
        .install("other-agent", &operation())
        .await
        .unwrap_err();
    let decision = fixture
        .catalog
        .route(&fixture.route_naming("fixture-agent"))
        .await
        .unwrap();

    let goblins_core::harness::SandboxStatus::Unavailable { reason, step } = &overview.sandbox
    else {
        panic!(
            "the sandbox passed a check that cannot pass: {:?}",
            overview.sandbox
        );
    };
    assert!(
        reason.contains("No permissions to create new namespace"),
        "{reason}"
    );
    assert!(step.contains("user namespaces"), "{step}");
    assert_eq!(overview.agents.len(), 1);
    for agent in &overview.agents {
        assert_eq!(agent.state, AgentState::Failed);
        let held = agent.reason.as_ref().unwrap();
        assert_eq!(held.category, FailureCategory::NoSandbox);
        assert_eq!(held.message, *reason);
    }
    for refused in [&probed, &installed] {
        assert!(matches!(refused, AgentError::Unsupported(_)), "{refused}");
        assert!(refused.to_string().contains(step.as_str()), "{refused}");
    }
    assert_eq!(decision.selected_profile_id, None);
    assert_eq!(fixture.agent_requests().len(), requests, "no agent ran");
    assert_eq!(fixture.npm_calls().len(), 1, "no install ran");
}

#[tokio::test]
async fn models_modes_and_efforts_are_the_ones_the_agent_reported() {
    let (fixture, _) = Fixture::installed("agent-ready").await;

    let models = fixture.service.models("fixture-agent").await.unwrap();
    let unknown = fixture.service.models("nobody").await.unwrap_err();

    let ids = |choices: &[goblins_core::agents::ReportedChoice]| {
        choices
            .iter()
            .map(|choice| choice.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(models.version, "1.0.0");
    assert_eq!(ids(&models.models), ["preset", "chosen"]);
    assert_eq!(ids(&models.efforts), ["medium", "high"]);
    assert!(models.modes.is_empty());
    assert_eq!(models.selected.model.as_deref(), Some("preset"));
    assert_eq!(models.selected.effort.as_deref(), Some("medium"));
    assert_eq!(models.selected.mode, None);
    assert!(models.reported_at_ms.is_some());
    assert!(matches!(unknown, AgentError::NotFound(_)), "{unknown}");
}

#[tokio::test]
async fn an_agent_that_never_set_a_session_up_reports_no_models() {
    let (fixture, status) = Fixture::installed("agent-auth").await;

    let models = fixture.service.models("fixture-agent").await.unwrap();

    assert_eq!(status.state, AgentState::NeedsSignIn);
    assert!(models.models.is_empty() && models.modes.is_empty() && models.efforts.is_empty());
    assert_eq!(models.selected.model, None);
}
