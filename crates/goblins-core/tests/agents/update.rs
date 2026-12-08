//! Updating an installed agent beside its running version, with rollback.

use super::*;
use goblins_core::{
    agents::{AgentError, AgentState, FailureCategory, UpdateOutcome},
    harness::TurnState,
};

impl Fixture {
    /// The fake agent installed at 1.0.0 and ready, with 1.1.0 then published
    /// to start in `newer`.
    async fn with_update(newer: &str) -> Self {
        let (fixture, status) = Self::installed("agent-ready").await;
        assert_eq!(status.state, AgentState::Ready);
        fixture.registry(json!([fixture.agent("fixture-agent", "1.1.0", newer)]));
        fixture
    }

    async fn update(&self) -> goblins_core::agents::Result<AgentStatus> {
        self.service.update("fixture-agent", &operation()).await
    }

    async fn running_version(&self) -> String {
        let program = self.harness("fixture-agent").await.unwrap().executable;
        let folder = self.service.install_folder(&program).unwrap();
        folder.file_name().unwrap().to_string_lossy().into_owned()
    }
}

#[tokio::test]
async fn a_newer_version_is_installed_beside_the_old_one_and_takes_over_once_its_probe_passes() {
    let fixture = Fixture::with_update("agent-ready").await;

    let updated = fixture
        .service
        .update("fixture-agent", "press-1")
        .await
        .unwrap();
    let repeated = fixture
        .service
        .update("fixture-agent", "press-1")
        .await
        .unwrap();
    let overview = fixture.service.overview().await.unwrap();

    assert_eq!(updated.version.as_deref(), Some("1.1.0"));
    assert_eq!(updated.previous_version.as_deref(), Some("1.0.0"));
    assert_eq!(updated.state, AgentState::Ready);
    let record = updated.update.expect("what the update did is kept");
    assert_eq!(record.outcome, UpdateOutcome::Switched);
    assert_eq!(record.version, "1.1.0");
    assert_eq!(record.from_version, "1.0.0");
    assert_eq!(fixture.running_version().await, "1.1.0");
    // The version that worked before is still on disk.
    assert!(fixture.folder("fixture-agent", "1.0.0").is_dir());
    assert!(fixture.folder("fixture-agent", "1.1.0").is_dir());
    assert_eq!(repeated.version.as_deref(), Some("1.1.0"));
    assert_eq!(fixture.npm_calls().len(), 2);
    assert!(!overview.agents[0].update_available);
    assert_eq!(
        overview.agents[0].report.as_ref().unwrap().protocol_version,
        1
    );
}

#[tokio::test]
async fn a_newer_version_whose_probe_fails_never_takes_over_and_the_reason_is_kept() {
    let fixture = Fixture::with_update("agent-crash").await;

    let status = fixture.update().await.unwrap();
    let decision = fixture
        .catalog
        .route(&fixture.route(RouteSelection::Auto))
        .await
        .unwrap();

    assert_eq!(status.version.as_deref(), Some("1.0.0"));
    assert_eq!(status.state, AgentState::Ready);
    let record = status.update.expect("the failed update says why");
    assert_eq!(record.outcome, UpdateOutcome::RolledBack);
    assert_eq!(record.version, "1.1.0");
    let reason = record.reason.unwrap();
    assert_eq!(reason.category, FailureCategory::Crashed);
    assert!(reason.message.contains("its runtime is missing"));
    assert_eq!(fixture.running_version().await, "1.0.0");
    assert_eq!(
        decision.selected_profile_id.as_deref(),
        Some("fixture-agent")
    );
}

#[tokio::test]
async fn a_newer_version_refused_for_want_of_sign_in_needs_sign_in_and_is_not_a_failed_update() {
    let fixture = Fixture::with_update("agent-auth").await;

    let status = fixture.update().await.unwrap();
    let signed = fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("login"))
        .await
        .unwrap();

    assert_eq!(status.version.as_deref(), Some("1.1.0"));
    assert_eq!(status.previous_version.as_deref(), Some("1.0.0"));
    assert_eq!(status.state, AgentState::NeedsSignIn);
    assert_eq!(
        status.reason.unwrap().category,
        FailureCategory::NotSignedIn
    );
    let record = status.update.unwrap();
    assert_eq!(record.outcome, UpdateOutcome::Switched);
    assert_eq!(record.reason, None);
    assert_eq!(signed.agent.version.as_deref(), Some("1.1.0"));
    assert_eq!(signed.agent.state, AgentState::Ready);
    assert_eq!(fixture.running_version().await, "1.1.0");
}

#[tokio::test]
async fn a_newer_version_that_cannot_be_fetched_leaves_the_agent_as_it_was() {
    let fixture = Fixture::with_update("agent-ready").await;
    fs::write(fixture.path("tools/npm-fail"), "").unwrap();

    let status = fixture.update().await.unwrap();

    assert_eq!(status.version.as_deref(), Some("1.0.0"));
    assert_eq!(status.state, AgentState::Ready);
    let record = status.update.unwrap();
    assert_eq!(record.outcome, UpdateOutcome::RolledBack);
    let reason = record.reason.unwrap();
    assert_eq!(reason.category, FailureCategory::InstallFailed);
    assert!(reason.message.contains("404 Not Found"));
    assert!(!fixture.folder("fixture-agent", "1.1.0").exists());
    assert_eq!(fixture.running_version().await, "1.0.0");
}

#[tokio::test]
async fn an_update_waits_for_a_running_turn_and_switches_once_it_has_ended() {
    let fixture = Fixture::with_update("agent-ready").await;
    let launch = fixture.start_turn("chat-1").await;

    let waiting = fixture.update().await.unwrap();
    fixture.service.tick().await.unwrap();
    let still_waiting = fixture.service.status("fixture-agent").await.unwrap();
    let during = fixture.running_version().await;
    let turn = fixture.finish_turn("chat-1", &launch).await;
    fixture.service.tick().await.unwrap();
    let after = fixture.service.status("fixture-agent").await.unwrap();

    assert_eq!(waiting.version.as_deref(), Some("1.0.0"));
    assert_eq!(
        waiting.update.as_ref().unwrap().outcome,
        UpdateOutcome::WaitingForTurn
    );
    assert_eq!(still_waiting.version.as_deref(), Some("1.0.0"));
    assert_eq!(during, "1.0.0");
    assert_eq!(turn.state, TurnState::Completed);
    assert_eq!(after.version.as_deref(), Some("1.1.0"));
    assert_eq!(after.update.unwrap().outcome, UpdateOutcome::Switched);
    assert_eq!(fixture.running_version().await, "1.1.0");
}

#[tokio::test]
async fn an_update_needs_an_installed_agent_and_a_different_offered_version() {
    let (fixture, installed) = Fixture::installed("agent-ready").await;

    let current = fixture.update().await.unwrap();
    let unknown = fixture
        .service
        .update("nobody", &operation())
        .await
        .unwrap_err();

    assert_eq!(current.version, installed.version);
    assert!(current.update.is_none());
    assert_eq!(fixture.npm_calls().len(), 1);
    assert!(matches!(unknown, AgentError::NotFound(_)), "{unknown}");
}
