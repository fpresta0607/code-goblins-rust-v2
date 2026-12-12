//! Updating an installed agent beside its running version, with rollback.

use super::*;
use goblins_core::{
    agents::{AgentError, AgentState, CandidateStage, FailureCategory, Stage, UpdateOutcome},
    harness::TurnState,
    integrations::RouteReasonCode,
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

    async fn routed_version(&self) -> Option<String> {
        let decision = self
            .catalog
            .route(&self.route(RouteSelection::Auto))
            .await
            .unwrap();
        decision.selected_profile_id.as_ref()?;
        let program = decision
            .candidates
            .iter()
            .find(|candidate| candidate.profile_id == "fixture-agent")?
            .executable
            .clone()?;
        let folder = self.service.install_folder(&program)?;
        Some(folder.file_name()?.to_string_lossy().into_owned())
    }

    fn launched_version(&self, launch: &Path) -> String {
        let descriptor: Value = serde_json::from_slice(&fs::read(launch).unwrap()).unwrap();
        let program = PathBuf::from(descriptor["executable"].as_str().unwrap());
        let folder = self.service.install_folder(&program).unwrap();
        folder.file_name().unwrap().to_string_lossy().into_owned()
    }

    fn waiting_for(status: &AgentStatus) -> Vec<String> {
        match status.candidate.as_ref().map(|candidate| &candidate.stage) {
            Some(CandidateStage::WaitingForQuiet { waiting_for }) => waiting_for.clone(),
            other => panic!("not waiting for a quiet moment: {other:?}"),
        }
    }

    fn database(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.path("state/state.sqlite3")).unwrap()
    }
}

#[tokio::test]
async fn a_turn_failure_journaled_just_before_a_stop_still_returns_the_update_after_a_restart() {
    let fixture = Fixture::with_update("agent-ready").await;
    fixture.update().await.unwrap();
    fs::write(fixture.agent_state("crash-on-prompt-1.1.0"), "").unwrap();
    let launch = fixture.start_turn("chat-1").await;
    fixture.finish_turn("chat-1", &launch).await;
    let database = fixture.database();
    database
        .execute_batch(
            "CREATE TRIGGER stop_here BEFORE UPDATE ON agent_status
             BEGIN SELECT RAISE(ABORT,'the controller stopped'); END;",
        )
        .unwrap();

    let stopped = fixture.service.tick().await;
    let journaled: i64 = database
        .query_row(
            "SELECT COUNT(*) FROM agent_events WHERE kind='agent.failure'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let before = fixture.service.status("fixture-agent").await.unwrap();
    database.execute_batch("DROP TRIGGER stop_here").unwrap();
    let (_catalog, restarted) = fixture.restart().await;
    restarted.tick().await.unwrap();
    let after = restarted.status("fixture-agent").await.unwrap();

    assert!(stopped.is_err());
    assert_eq!(journaled, 1);
    assert_eq!(before.version.as_deref(), Some("1.1.0"));
    assert_eq!(after.version.as_deref(), Some("1.0.0"));
    let record = after.update.unwrap();
    assert_eq!(record.outcome, UpdateOutcome::Returned);
    assert_eq!(record.reason.unwrap().category, FailureCategory::Crashed);
}

#[tokio::test]
async fn a_second_update_before_the_first_has_worked_keeps_the_version_that_worked() {
    let fixture = Fixture::with_update("agent-ready").await;
    fixture.update().await.unwrap();
    let (_catalog, restarted) = fixture.restart().await;
    fixture.registry(json!([fixture.agent(
        "fixture-agent",
        "1.2.0",
        "agent-ready"
    )]));
    let second = restarted
        .update("fixture-agent", &operation())
        .await
        .unwrap();
    let (_catalog, again) = fixture.restart().await;
    fs::write(fixture.agent_state("crash-on-prompt-1.2.0"), "").unwrap();
    let launch = fixture.start_turn("chat-1").await;
    fixture.finish_turn("chat-1", &launch).await;
    again.tick().await.unwrap();
    let after = again.status("fixture-agent").await.unwrap();

    assert_eq!(second.version.as_deref(), Some("1.2.0"));
    assert_eq!(second.previous_version.as_deref(), Some("1.0.0"));
    assert_eq!(fixture.launched_version(&launch), "1.2.0");
    assert_eq!(after.version.as_deref(), Some("1.0.0"));
    let record = after.update.unwrap();
    assert_eq!(record.outcome, UpdateOutcome::Returned);
    assert_eq!(record.version, "1.2.0");
}

#[tokio::test]
async fn an_update_waiting_for_quiet_is_probed_again_after_a_restart_before_it_takes_over() {
    let fixture = Fixture::with_update("agent-ready").await;
    let launch = fixture.start_turn("chat-1").await;
    let waiting = fixture.update().await.unwrap();
    let script = fixture
        .folder("fixture-agent", "1.1.0")
        .join("node_modules/@fixture/fixture-agent/agent.py");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o600)).unwrap();
    support::write_executable(&script, "#!/usr/bin/python3\nraise SystemExit(9)\n", "700");

    let (_catalog, restarted) = fixture.restart().await;
    let after_restart = restarted.status("fixture-agent").await.unwrap();
    fixture.finish_turn("chat-1", &launch).await;
    restarted.tick().await.unwrap();
    let after = restarted.status("fixture-agent").await.unwrap();

    assert_eq!(Fixture::waiting_for(&waiting).len(), 1);
    assert_eq!(
        goblins_core::agents::stage(&after_restart),
        Stage::UpdatePending
    );
    assert_eq!(after.version.as_deref(), Some("1.0.0"));
    assert_eq!(after.candidate, None);
    let record = after.update.unwrap();
    assert_eq!(record.outcome, UpdateOutcome::RolledBack);
    assert_eq!(
        record.reason.unwrap().category,
        FailureCategory::NotInstalled
    );
}

#[tokio::test]
async fn a_switched_version_whose_first_turn_brings_no_answer_returns() {
    let fixture = Fixture::with_update("agent-ready").await;
    fixture.update().await.unwrap();
    fs::write(fixture.agent_state("say-nothing"), "").unwrap();

    let launch = fixture.start_turn("chat-1").await;
    fixture.finish_turn("chat-1", &launch).await;
    fixture.service.tick().await.unwrap();
    let status = fixture.service.status("fixture-agent").await.unwrap();

    assert_eq!(status.version.as_deref(), Some("1.0.0"));
    let record = status.update.unwrap();
    assert_eq!(record.outcome, UpdateOutcome::Returned);
    assert_eq!(record.reason.unwrap().category, FailureCategory::NoAnswer);
}

#[tokio::test]
async fn an_unclear_first_turn_failure_returns_only_when_a_fresh_probe_fails_too() {
    for probe_fails in [false, true] {
        let fixture = Fixture::with_update("agent-ready").await;
        fixture.update().await.unwrap();
        fs::write(
            fixture.agent_state("usage-limit"),
            "the connection to the provider was reset",
        )
        .unwrap();
        if probe_fails {
            fs::write(fixture.agent_state("refuse-session-1.1.0"), "").unwrap();
        }

        let launch = fixture.start_turn("chat-1").await;
        let turn = fixture.finish_turn("chat-1", &launch).await;
        let probes = fixture.agent_requests().len();
        fixture.service.tick().await.unwrap();
        let status = fixture.service.status("fixture-agent").await.unwrap();

        assert_eq!(turn.failure.unwrap().category, FailureCategory::Other);
        assert!(fixture.agent_requests().len() > probes, "a fresh probe ran");
        if probe_fails {
            assert_eq!(status.version.as_deref(), Some("1.0.0"));
            assert_eq!(status.update.unwrap().outcome, UpdateOutcome::Returned);
        } else {
            assert_eq!(status.version.as_deref(), Some("1.1.0"));
            assert_eq!(status.state, AgentState::Ready);
            assert_eq!(status.previous_version.as_deref(), Some("1.0.0"));
        }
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
    assert_eq!(fixture.routed_version().await.as_deref(), Some("1.1.0"));
    // The version that worked before is still on disk.
    assert!(fixture.folder("fixture-agent", "1.0.0").is_dir());
    assert!(fixture.folder("fixture-agent", "1.1.0").is_dir());
    assert_eq!(repeated.version.as_deref(), Some("1.1.0"));
    assert_eq!(fixture.npm_calls().len(), 2);
    assert!(!overview.agents[0].update_available);
    assert_eq!(overview.agents[0].stage, Stage::Switched);
    assert_eq!(
        overview.agents[0].report.as_ref().unwrap().protocol_version,
        1
    );
}

#[tokio::test]
async fn a_newer_version_whose_probe_fails_never_takes_over_and_the_reason_is_kept() {
    let fixture = Fixture::with_update("agent-crash").await;

    let status = fixture
        .service
        .update("fixture-agent", "press-1")
        .await
        .unwrap();
    let recorded: String = fixture
        .database()
        .query_row(
            "SELECT outcome FROM agent_operations WHERE operation_id='press-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();

    assert_eq!(
        serde_json::from_str::<Value>(&recorded).unwrap()["outcome"],
        "rolled_back"
    );
    assert_eq!(status.version.as_deref(), Some("1.0.0"));
    assert_eq!(status.state, AgentState::Ready);
    assert_eq!(status.candidate, None);
    let record = status.update.expect("the failed update says why");
    assert_eq!(record.outcome, UpdateOutcome::RolledBack);
    assert_eq!(record.version, "1.1.0");
    let reason = record.reason.unwrap();
    assert_eq!(reason.category, FailureCategory::Crashed);
    assert!(reason.message.contains("its runtime is missing"));
    assert_eq!(fixture.running_version().await, "1.0.0");
    assert_eq!(fixture.routed_version().await.as_deref(), Some("1.0.0"));
}

#[tokio::test]
async fn a_newer_version_that_asks_for_a_fresh_sign_in_waits_while_the_running_one_keeps_working() {
    let fixture = Fixture::with_update("agent-auth").await;

    let waiting = fixture.update().await.unwrap();
    fixture.service.tick().await.unwrap();
    let routed_while_waiting = fixture.routed_version().await;
    let running_while_waiting = fixture.running_version().await;
    let signed = fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("login"))
        .await
        .unwrap();

    assert_eq!(waiting.version.as_deref(), Some("1.0.0"));
    assert_eq!(waiting.state, AgentState::Ready);
    assert_eq!(
        goblins_core::agents::stage(&waiting),
        Stage::WaitingForSignIn
    );
    let record = waiting.update.as_ref().unwrap();
    assert_eq!(record.outcome, UpdateOutcome::WaitingForSignIn);
    assert_eq!(
        record.reason.as_ref().unwrap().category,
        FailureCategory::NotSignedIn
    );
    assert!(matches!(
        waiting.candidate.as_ref().map(|candidate| &candidate.stage),
        Some(CandidateStage::WaitingForSignIn { .. })
    ));
    assert_eq!(routed_while_waiting.as_deref(), Some("1.0.0"));
    assert_eq!(running_while_waiting, "1.0.0");
    assert_eq!(signed.agent.version.as_deref(), Some("1.1.0"));
    assert_eq!(signed.agent.previous_version.as_deref(), Some("1.0.0"));
    assert_eq!(signed.agent.state, AgentState::Ready);
    assert_eq!(
        signed.agent.update.unwrap().outcome,
        UpdateOutcome::Switched
    );
    assert_eq!(fixture.running_version().await, "1.1.0");
    assert_eq!(fixture.routed_version().await.as_deref(), Some("1.1.0"));
}

#[tokio::test]
async fn a_newer_version_that_cannot_be_fetched_leaves_the_agent_as_it_was() {
    let fixture = Fixture::with_update("agent-ready").await;
    fixture.npm_answers("fail", None);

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
async fn an_update_waits_for_a_queued_turn_says_so_and_switches_once_it_has_ended() {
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
        UpdateOutcome::WaitingForQuiet
    );
    let reasons = Fixture::waiting_for(&still_waiting);
    assert_eq!(reasons.len(), 1, "{reasons:?}");
    assert!(reasons[0].contains("turn-1 of chat chat-1"), "{reasons:?}");
    assert_eq!(still_waiting.version.as_deref(), Some("1.0.0"));
    assert_eq!(during, "1.0.0");
    assert_eq!(fixture.launched_version(&launch), "1.0.0");
    assert_eq!(turn.state, TurnState::Completed);
    assert_eq!(after.version.as_deref(), Some("1.1.0"));
    assert_eq!(after.update.unwrap().outcome, UpdateOutcome::Switched);
    assert_eq!(fixture.running_version().await, "1.1.0");
}

#[tokio::test]
async fn an_update_waits_for_its_agents_turn_however_many_other_turns_are_queued() {
    let fixture = Fixture::with_update("agent-ready").await;
    let agent = fixture
        .service
        .install_record("fixture-agent", "1.0.0")
        .await
        .unwrap()
        .unwrap()
        .program
        .unwrap();
    let others = (0..256).map(|index| (format!("other-{index}"), fixture.path("tools/npm")));
    for (chat, executable) in others.chain([("work-1".to_owned(), agent)]) {
        let request: ChatCreateRequest = serde_json::from_value(json!({
            "id": chat, "kind": "acp", "executable": executable,
            "cwd": fixture.project(), "options": {"timeout_seconds": 10}
        }))
        .unwrap();
        fixture.chats.create(request).await.unwrap();
        let turn = TurnRequest {
            id: "turn-1".into(),
            text: "Work".into(),
        };
        fixture.chats.turn(&chat, turn).await.unwrap();
    }

    let waiting = fixture.update().await.unwrap();

    assert_eq!(waiting.version.as_deref(), Some("1.0.0"));
    let reasons = Fixture::waiting_for(&waiting);
    assert_eq!(reasons.len(), 1, "{reasons:?}");
    assert!(reasons[0].contains("of chat work-1"), "{reasons:?}");
}

#[tokio::test]
async fn a_turn_left_uncertain_by_a_stop_holds_the_switch_until_the_owner_settles_it() {
    let fixture = Fixture::with_update("agent-ready").await;
    fixture.start_turn("chat-1").await;
    fixture.end_terminals().await;
    fixture.chats.tick().await.unwrap();
    let uncertain = fixture.chats.status("chat-1").await.unwrap().turns[0].state;

    let waiting = fixture.update().await.unwrap();
    let (_catalog, restarted) = fixture.restart().await;
    restarted.tick().await.unwrap();
    let after_restart = restarted.status("fixture-agent").await.unwrap();
    fixture
        .chats
        .cancel("chat-1", "turn-1", "settle-1")
        .await
        .unwrap();
    restarted.tick().await.unwrap();
    let settled = restarted.status("fixture-agent").await.unwrap();

    assert_eq!(uncertain, TurnState::Uncertain);
    assert_eq!(waiting.version.as_deref(), Some("1.0.0"));
    let reasons = Fixture::waiting_for(&after_restart);
    assert!(
        reasons[0].contains("uncertain; reconcile or cancel it"),
        "{reasons:?}"
    );
    assert_eq!(after_restart.version.as_deref(), Some("1.0.0"));
    assert_eq!(settled.version.as_deref(), Some("1.1.0"));
}

#[tokio::test]
async fn a_turn_asked_for_while_the_switch_runs_waits_for_it_and_then_runs_the_new_version() {
    let fixture = Fixture::with_update("agent-ready").await;
    let record = fixture
        .service
        .install_record("fixture-agent", "1.0.0")
        .await
        .unwrap()
        .unwrap();
    let request: goblins_core::harness::ChatCreateRequest = serde_json::from_value(json!({
        "id": "chat-1", "kind": "acp", "executable": record.program, "cwd": fixture.project(),
        "environment": {"set": record.environment},
        "options": {"acp_arguments": record.arguments, "timeout_seconds": 10}
    }))
    .unwrap();
    fixture.chats.create(request).await.unwrap();
    fixture.update().await.unwrap();
    let home = fixture.folder("fixture-agent", "1.0.0");
    let home = home.parent().unwrap().to_owned();
    let chats = fixture.chats.clone();

    let admitted = fixture
        .chats
        .when_quiet(&home, |active| async move {
            let asked = tokio::spawn(async move {
                chats
                    .turn(
                        "chat-1",
                        TurnRequest {
                            id: "turn-1".into(),
                            text: "Work".into(),
                        },
                    )
                    .await
            });
            for _ in 0..50 {
                tokio::task::yield_now().await;
            }
            let held = !asked.is_finished();
            Ok::<_, goblins_core::harness::HarnessError>((active, held, asked))
        })
        .await
        .unwrap();
    let (active, held, asked) = admitted;
    asked.await.unwrap().unwrap();
    fixture.chats.tick().await.unwrap();
    fixture.sessions.tick().await.unwrap();
    let launch = PathBuf::from(
        fixture.terminals().pop().unwrap()["argv"][2]
            .as_str()
            .unwrap(),
    );

    assert!(active.is_empty(), "{active:?}");
    assert!(held, "a turn was admitted while the switch held admission");
    assert_eq!(fixture.launched_version(&launch), "1.1.0");
}

#[tokio::test]
async fn an_existing_conversation_moves_to_the_new_version_at_its_next_turn() {
    let fixture = Fixture::with_update("agent-ready").await;
    let launch = fixture.start_turn("chat-1").await;
    fixture.finish_turn("chat-1", &launch).await;

    fixture.update().await.unwrap();
    fixture
        .chats
        .turn(
            "chat-1",
            TurnRequest {
                id: "turn-2".into(),
                text: "More".into(),
            },
        )
        .await
        .unwrap();
    fixture.chats.tick().await.unwrap();
    fixture.sessions.tick().await.unwrap();
    let next = PathBuf::from(
        fixture.terminals().pop().unwrap()["argv"][2]
            .as_str()
            .unwrap(),
    );
    let descriptor: Value = serde_json::from_slice(&fs::read(&next).unwrap()).unwrap();

    assert_eq!(fixture.launched_version(&launch), "1.0.0");
    assert_eq!(fixture.launched_version(&next), "1.1.0");
    assert_eq!(descriptor["resume_id"], "probe-session");
}

#[tokio::test]
async fn a_conversation_stays_on_its_version_when_the_new_one_cannot_load_its_session() {
    let fixture = Fixture::with_update("agent-fresh").await;
    let launch = fixture.start_turn("chat-1").await;
    fixture.finish_turn("chat-1", &launch).await;

    fixture.update().await.unwrap();
    fixture
        .chats
        .turn(
            "chat-1",
            TurnRequest {
                id: "turn-2".into(),
                text: "More".into(),
            },
        )
        .await
        .unwrap();
    fixture.chats.tick().await.unwrap();
    fixture.sessions.tick().await.unwrap();
    let next = PathBuf::from(
        fixture.terminals().pop().unwrap()["argv"][2]
            .as_str()
            .unwrap(),
    );

    assert_eq!(fixture.running_version().await, "1.1.0");
    assert_eq!(fixture.launched_version(&next), "1.0.0");
}

#[tokio::test]
async fn a_switched_version_whose_first_work_crashes_returns_to_the_one_that_worked() {
    let fixture = Fixture::with_update("agent-ready").await;
    fixture.update().await.unwrap();
    fs::write(fixture.agent_state("crash-on-prompt-1.1.0"), "").unwrap();

    let launch = fixture.start_turn("chat-1").await;
    let turn = fixture.finish_turn("chat-1", &launch).await;
    fixture.service.tick().await.unwrap();
    let status = fixture.service.status("fixture-agent").await.unwrap();

    assert_eq!(fixture.launched_version(&launch), "1.1.0");
    assert_eq!(turn.failure.unwrap().category, FailureCategory::Crashed);
    assert_eq!(status.version.as_deref(), Some("1.0.0"));
    assert_eq!(status.state, AgentState::Ready);
    assert_eq!(status.previous_version, None);
    let record = status.update.unwrap();
    assert_eq!(record.outcome, UpdateOutcome::Returned);
    assert_eq!(record.version, "1.1.0");
    assert_eq!(record.reason.unwrap().category, FailureCategory::Crashed);
    assert_eq!(fixture.running_version().await, "1.0.0");
    assert_eq!(fixture.routed_version().await.as_deref(), Some("1.0.0"));
}

#[tokio::test]
async fn a_switched_version_that_has_worked_once_is_kept_when_a_later_turn_crashes() {
    let fixture = Fixture::with_update("agent-ready").await;
    fixture.update().await.unwrap();
    let first = fixture.start_turn("chat-1").await;
    fixture.finish_turn("chat-1", &first).await;
    fixture.service.tick().await.unwrap();
    let worked = fixture.service.status("fixture-agent").await.unwrap();
    fs::write(fixture.agent_state("crash-on-prompt-1.1.0"), "").unwrap();

    let second = fixture.start_turn("chat-2").await;
    fixture.finish_turn("chat-2", &second).await;
    fixture.service.tick().await.unwrap();
    let status = fixture.service.status("fixture-agent").await.unwrap();

    assert_eq!(worked.previous_version, None);
    assert_eq!(status.version.as_deref(), Some("1.1.0"));
}

#[tokio::test]
async fn a_switched_version_refused_for_want_of_sign_in_needs_sign_in_and_is_not_returned() {
    let fixture = Fixture::with_update("agent-ready").await;
    fixture.update().await.unwrap();
    fs::write(
        fixture.agent_state("usage-limit"),
        "Not logged in. Please run /login",
    )
    .unwrap();

    let launch = fixture.start_turn("chat-1").await;
    fixture.finish_turn("chat-1", &launch).await;
    fixture.service.tick().await.unwrap();
    let status = fixture.service.status("fixture-agent").await.unwrap();

    assert_eq!(status.version.as_deref(), Some("1.1.0"));
    assert_eq!(status.state, AgentState::NeedsSignIn);
    assert_eq!(status.previous_version.as_deref(), Some("1.0.0"));
}

#[tokio::test]
async fn a_catalog_left_on_a_version_that_did_not_pass_is_never_routed_and_is_put_back_on_restart()
{
    let fixture = Fixture::with_update("agent-auth").await;
    fixture.update().await.unwrap();
    let newer = fixture
        .service
        .install_record("fixture-agent", "1.1.0")
        .await
        .unwrap()
        .unwrap();
    let mut catalog = fixture.catalog.catalog().await.unwrap();
    for profile in &mut catalog.document.harnesses {
        if profile.id == "fixture-agent" {
            profile.executable = newer.program.clone().unwrap();
        }
    }
    fixture
        .catalog
        .replace(catalog.revision, catalog.document)
        .await
        .unwrap();

    let stopped = fixture
        .catalog
        .route(&fixture.route(RouteSelection::Auto))
        .await
        .unwrap();
    let (catalog, _service) = fixture.restart().await;
    let restarted = catalog
        .route(&fixture.route(RouteSelection::Auto))
        .await
        .unwrap();

    assert_eq!(stopped.selected_profile_id, None);
    assert!(stopped.candidates.iter().any(|candidate| {
        candidate.profile_id == "fixture-agent"
            && candidate
                .reasons
                .iter()
                .any(|reason| reason.code == RouteReasonCode::AgentNotReady)
    }));
    assert_eq!(
        restarted.selected_profile_id.as_deref(),
        Some("fixture-agent")
    );
    assert_eq!(fixture.running_version().await, "1.0.0");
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

#[tokio::test]
async fn an_update_refused_before_it_starts_leaves_its_operation_id_unused() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.agent(
        "fixture-agent",
        "1.0.0",
        "agent-ready"
    )]));

    let missing = fixture
        .service
        .update("fixture-agent", "press-1")
        .await
        .unwrap_err();
    fixture.install("fixture-agent").await.unwrap();
    fixture.registry(json!([fixture.agent(
        "fixture-agent",
        "1.1.0",
        "agent-ready"
    )]));
    let updated = fixture
        .service
        .update("fixture-agent", "press-1")
        .await
        .unwrap();

    assert!(matches!(missing, AgentError::NotFound(_)), "{missing}");
    assert_eq!(updated.version.as_deref(), Some("1.1.0"));
}

#[tokio::test]
async fn dropping_an_update_after_begin_keeps_the_old_version_and_never_repeats_the_request() {
    let fixture = Fixture::with_update("agent-ready").await;
    let mut offered = fixture.binary_agent(Some(&"a".repeat(64)));
    offered["id"] = json!("fixture-agent");
    offered["version"] = json!("1.1.0");
    fixture.registry(json!([offered]));
    let id = operation();
    let mut update = Box::pin(fixture.service.update("fixture-agent", &id));
    let started = fixture.fetch.archive_started.notified();

    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::select! {
            () = started => {},
            result = &mut update => panic!("update ended early: {result:?}"),
        }
    })
    .await
    .unwrap();
    drop(update);
    let (_, reopened) = fixture.restart().await;

    let state: String = fixture
        .database()
        .query_row(
            "SELECT state FROM agent_operations WHERE operation_id=?1",
            [&id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(state, "uncertain");
    assert!(matches!(
        reopened.update("fixture-agent", &id).await,
        Err(AgentError::Conflict(_))
    ));
    reopened.tick().await.unwrap();
    let status = reopened.status("fixture-agent").await.unwrap();
    assert_eq!(status.version.as_deref(), Some("1.0.0"));
    assert!(status.candidate.is_none());
}
