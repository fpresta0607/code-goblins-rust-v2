use super::*;
use goblins_core::{
    agents::{AgentError, AgentState},
    environment::{EnvironmentError, Scope, Variable, VariableWrite},
    harness::{HarnessError, TurnState},
    projects::RegisterProject,
    secrets::{KeyringFuture, KeyringState, SecretAddress, SecretError, SecretValue, StoredSecret},
};
use std::sync::atomic::{AtomicBool, Ordering};

const GOOD_KEY: &str = "sk-or-good-recognisable-7731";
const BAD_KEY: &str = "sk-or-bad-recognisable-7731";
const TOKEN: &str = "registry-token-recognisable-5512";

#[derive(Default)]
struct MemoryKeyring {
    locked: AtomicBool,
    items: Mutex<BTreeMap<SecretAddress, SecretValue>>,
}

impl MemoryKeyring {
    fn unlocked(&self) -> goblins_core::secrets::Result<()> {
        if self.locked.load(Ordering::SeqCst) {
            return Err(SecretError::Locked);
        }
        Ok(())
    }
}

impl Keyring for MemoryKeyring {
    fn state(&self) -> KeyringFuture<'_, KeyringState> {
        Box::pin(async {
            Ok(if self.locked.load(Ordering::SeqCst) {
                KeyringState::Locked
            } else {
                KeyringState::Available
            })
        })
    }

    fn find<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<StoredSecret>> {
        Box::pin(async move {
            Ok(self
                .items
                .lock()
                .unwrap()
                .get(address)
                .map(|_| StoredSecret { modified_ms: None }))
        })
    }

    fn read<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, Option<SecretValue>> {
        Box::pin(async move {
            self.unlocked()?;
            Ok(self.items.lock().unwrap().get(address).cloned())
        })
    }

    fn write<'a>(
        &'a self,
        address: &'a SecretAddress,
        value: &'a SecretValue,
    ) -> KeyringFuture<'a, ()> {
        Box::pin(async move {
            self.unlocked()?;
            self.items
                .lock()
                .unwrap()
                .insert(address.clone(), value.clone());
            Ok(())
        })
    }

    fn delete<'a>(&'a self, address: &'a SecretAddress) -> KeyringFuture<'a, bool> {
        Box::pin(async move {
            self.unlocked()?;
            Ok(self.items.lock().unwrap().remove(address).is_some())
        })
    }
}

impl Fixture {
    fn last_launch(&self) -> Value {
        let launches = fs::read_to_string(self.path("agent-state/launches.jsonl")).unwrap();
        serde_json::from_str(launches.lines().last().unwrap()).unwrap()
    }

    async fn save_key(&self, value: &str) {
        self.environment
            .save_key("openrouter", &SecretValue::new(value.into()).unwrap())
            .await
            .unwrap();
        self.service.sign_in_with_key("openrouter").await.unwrap();
    }

    async fn variable(&self, scope: Scope, name: &str, write: Value) -> Variable {
        let write: VariableWrite = serde_json::from_value(write).unwrap();
        self.environment
            .set_variable(&scope, name, write)
            .await
            .unwrap()
    }

    async fn run_turn(&self, chat: &str) -> TurnRecord {
        let launch = self.start_turn(chat).await;
        let described = fs::read_to_string(&launch).unwrap();
        for secret in [GOOD_KEY, TOKEN] {
            assert!(
                !described.contains(secret),
                "the launch descriptor holds a value"
            );
        }
        self.finish_turn(chat, &launch).await
    }

    fn assert_stored_nowhere(&self, secrets: &[&str]) {
        for secret in secrets {
            for place in ["state", "secrets"] {
                let holding = files_containing(&self.path(place), secret);
                assert!(holding.is_empty(), "{secret} is in {holding:?}");
            }
        }
    }
}

#[tokio::test]
async fn a_saved_key_signs_in_an_agent_that_reads_its_variable_after_a_probe() {
    let (fixture, installed) = Fixture::installed("agent-key").await;
    assert_eq!(installed.state, AgentState::NeedsSignIn);

    fixture.save_key(GOOD_KEY).await;

    let signed = fixture.service.status("fixture-agent").await.unwrap();
    assert_eq!(signed.state, AgentState::Ready);
    let key = fixture.environment.key("openrouter").await.unwrap();
    assert!(key.is_set);
    assert_eq!(key.agent_ids, ["fixture-agent"]);
    let launch = fixture.last_launch();
    assert_eq!(launch["key"], GOOD_KEY);
    assert_eq!(launch["engine"], Value::Null);
    let reprobed = fixture.service.probe("fixture-agent").await.unwrap();
    assert_eq!(reprobed.state, AgentState::Ready);
    fixture.assert_stored_nowhere(&[GOOD_KEY]);
}

#[tokio::test]
async fn a_refused_key_signs_nothing_in_and_a_replaced_key_is_probed_again() {
    let (fixture, _) = Fixture::installed("agent-key").await;

    fixture.save_key(BAD_KEY).await;
    let refused = fixture.service.status("fixture-agent").await.unwrap();
    fixture.save_key(GOOD_KEY).await;
    let signed = fixture.service.status("fixture-agent").await.unwrap();
    fixture.save_key(BAD_KEY).await;
    let replaced = fixture.service.status("fixture-agent").await.unwrap();

    assert_eq!(refused.state, AgentState::NeedsSignIn);
    assert_eq!(signed.state, AgentState::Ready);
    assert_eq!(replaced.state, AgentState::NeedsSignIn);
    let reason = replaced.reason.unwrap().message;
    assert!(reason.contains("[redacted]"), "{reason}");
    assert!(!reason.contains(BAD_KEY));
    assert_eq!(
        fixture
            .environment
            .key("openrouter")
            .await
            .unwrap()
            .agent_ids,
        ["fixture-agent"]
    );
    fixture.assert_stored_nowhere(&[GOOD_KEY, BAD_KEY]);
}

#[tokio::test]
async fn removing_a_key_signs_its_agents_out_after_a_probe() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    fixture.save_key(GOOD_KEY).await;

    let signed_out = fixture.environment.remove_key("openrouter").await.unwrap();
    fixture.service.probe_agents(&signed_out).await.unwrap();

    assert_eq!(signed_out, ["fixture-agent"]);
    let key = fixture.environment.key("openrouter").await.unwrap();
    assert!(!key.is_set);
    assert!(key.agent_ids.is_empty());
    let status = fixture.service.status("fixture-agent").await.unwrap();
    assert_eq!(status.state, AgentState::NeedsSignIn);
    assert_eq!(fixture.last_launch()["key"], "");
}

#[tokio::test]
async fn a_session_gets_its_key_and_named_secret_through_its_environment_only() {
    let (fixture, _) = Fixture::installed("agent-key").await;
    fixture.save_key(GOOD_KEY).await;
    fixture
        .variable(
            Scope::AllProjects,
            "REGISTRY_TOKEN",
            json!({"is_secret": true, "value": TOKEN, "agent_ids": ["fixture-agent"]}),
        )
        .await;

    let turn = fixture.run_turn("chat-with-key").await;

    assert_eq!(turn.state, TurnState::Completed, "{:?}", turn.error);
    let launch = fixture.last_launch();
    assert_eq!(launch["key"], GOOD_KEY);
    assert_eq!(launch["token"], TOKEN);
    assert_eq!(launch["engine"], Value::Null);
    let chat =
        serde_json::to_string(&fixture.chats.status("chat-with-key").await.unwrap()).unwrap();
    assert!(!chat.contains(GOOD_KEY) && !chat.contains(TOKEN));
    assert!(
        !files_containing(
            &fixture.path("state"),
            "my key is [redacted] and my token is [redacted]"
        )
        .is_empty()
    );
    fixture.assert_stored_nowhere(&[GOOD_KEY, TOKEN]);
}

#[tokio::test]
async fn a_variable_reaches_only_the_agents_named_for_it() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture
        .variable(
            Scope::AllProjects,
            "REGISTRY_TOKEN",
            json!({"is_secret": true, "value": TOKEN, "agent_ids": ["another-agent"]}),
        )
        .await;
    fixture
        .variable(
            Scope::AllProjects,
            "FIXTURE_VARIABLE",
            json!({"is_secret": false, "value": "for every agent", "agent_ids": []}),
        )
        .await;

    fixture.run_turn("chat-not-named").await;
    let unnamed = fixture.last_launch();
    fixture
        .variable(
            Scope::AllProjects,
            "REGISTRY_TOKEN",
            json!({"is_secret": true, "agent_ids": ["fixture-agent"]}),
        )
        .await;
    fixture.run_turn("chat-named").await;
    let named = fixture.last_launch();

    assert_eq!(unnamed["token"], Value::Null);
    assert_eq!(unnamed["variable"], "for every agent");
    assert_eq!(named["token"], TOKEN);
    fixture.assert_stored_nowhere(&[TOKEN]);
}

#[tokio::test]
async fn a_projects_own_value_wins_over_the_value_for_all_projects() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    fixture
        .projects
        .register(RegisterProject {
            id: "shop".into(),
            name: "Shop".into(),
            cwd: fixture.root.path().to_owned(),
        })
        .await
        .unwrap();
    let plain = |value: &str| json!({"is_secret": false, "value": value, "agent_ids": []});
    fixture
        .variable(
            Scope::AllProjects,
            "FIXTURE_VARIABLE",
            plain("all projects"),
        )
        .await;
    fixture
        .variable(
            Scope::Project("shop".into()),
            "FIXTURE_VARIABLE",
            plain("this project"),
        )
        .await;

    fixture.run_turn("chat-in-project").await;
    let in_project = fixture.last_launch();
    fixture
        .environment
        .remove_variable(&Scope::Project("shop".into()), "FIXTURE_VARIABLE")
        .await
        .unwrap();
    fixture.run_turn("chat-after-removal").await;
    let after_removal = fixture.last_launch();

    assert_eq!(in_project["variable"], "this project");
    assert_eq!(after_removal["variable"], "all projects");
}

#[tokio::test]
async fn a_locked_keyring_stops_a_session_and_a_probe_before_the_agent_starts() {
    let keyring = Arc::new(MemoryKeyring::default());
    let fixture = Fixture::build(|_| {}, Some(keyring.clone())).await;
    fixture.registry(json!([fixture.agent(
        "fixture-agent",
        "1.0.0",
        "agent-ready"
    )]));
    fixture.install("fixture-agent").await.unwrap();
    fixture
        .variable(
            Scope::AllProjects,
            "REGISTRY_TOKEN",
            json!({"is_secret": true, "value": TOKEN, "agent_ids": []}),
        )
        .await;
    let launches_before = fs::read_to_string(fixture.path("agent-state/launches.jsonl"))
        .unwrap()
        .lines()
        .count();

    keyring.locked.store(true, Ordering::SeqCst);
    let record = fixture
        .service
        .install_record("fixture-agent", "1.0.0")
        .await
        .unwrap()
        .unwrap();
    let request: goblins_core::harness::ChatCreateRequest = serde_json::from_value(json!({
        "id": "chat-locked", "kind": "acp", "executable": record.program, "cwd": fixture.root.path(),
        "options": {"acp_arguments": record.arguments}
    }))
    .unwrap();
    fixture.chats.create(request).await.unwrap();
    let refused = fixture
        .chats
        .turn(
            "chat-locked",
            TurnRequest {
                id: "turn-1".into(),
                text: "Work".into(),
            },
        )
        .await
        .unwrap_err();
    let probe = fixture.service.probe("fixture-agent").await.unwrap_err();

    assert!(
        matches!(
            refused,
            HarnessError::Environment(EnvironmentError::Secrets(SecretError::Locked))
        ),
        "{refused}"
    );
    assert!(
        matches!(
            probe,
            AgentError::Environment(EnvironmentError::Secrets(SecretError::Locked))
        ),
        "{probe}"
    );
    assert_eq!(
        fixture.environment.keyring_state().await.unwrap(),
        KeyringState::Locked
    );
    assert!(
        fixture
            .chats
            .status("chat-locked")
            .await
            .unwrap()
            .turns
            .is_empty()
    );
    let launches_after = fs::read_to_string(fixture.path("agent-state/launches.jsonl"))
        .unwrap()
        .lines()
        .count();
    assert_eq!(launches_after, launches_before);
}
