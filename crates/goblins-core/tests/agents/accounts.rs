use super::*;
use goblins_core::agents::{AccountState, AgentError, AgentState, SignIn, SignInOutcome};

impl Fixture {
    pub(super) async fn homed(mode: &str) -> Self {
        let fixture = Self::new().await;
        fixture.registry(json!([{
            "id": "fixture-agent", "name": "Fixture Agent", "version": "1.0.0",
            "description": "A fixture agent",
            "distribution": {"npx": {
                "package": "@fixture/fixture-agent@1.0.0", "args": [mode],
                "env": {"FAKE_AGENT_STATE": "~/agent-state"}
            }}
        }]));
        fixture.install("fixture-agent").await.unwrap();
        fixture
    }

    pub(super) fn account_home(&self, account: &str) -> PathBuf {
        self.path("state")
            .canonicalize()
            .unwrap()
            .join("agents/fixture-agent/home")
            .join(account)
    }

    pub(super) fn account_state(&self, account: &str, name: &str) -> PathBuf {
        self.account_home(account).join("agent-state").join(name)
    }

    pub(super) async fn sign_in_as(&self, account: &str, method: &str) -> SignIn {
        self.service
            .sign_in_account("fixture-agent", account, &operation(), Some(method))
            .await
            .unwrap()
    }
}

fn contents(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(contents(&path));
        } else {
            found.insert(path.clone(), fs::read(&path).unwrap());
        }
    }
    found
}

fn homes_launched(fixture: &Fixture, account: &str) -> BTreeSet<String> {
    fs::read_to_string(fixture.account_state(account, "launches.jsonl"))
        .unwrap()
        .lines()
        .map(|line| {
            serde_json::from_str::<Value>(line).unwrap()["home"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn a_second_account_signs_in_within_a_home_of_its_own() {
    let fixture = Fixture::homed("agent-auth").await;
    fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("login"))
        .await
        .unwrap();
    let first = contents(&fixture.account_home("default"));

    let signed = fixture.sign_in_as("work", "login").await;

    assert_eq!(signed.outcome, SignInOutcome::SignedIn);
    assert_eq!(signed.agent.state, AgentState::Ready);
    assert_eq!(
        fs::read_to_string(fixture.account_state("work", "signed-in")).unwrap(),
        "agent"
    );
    assert_eq!(
        homes_launched(&fixture, "work"),
        BTreeSet::from([fixture.account_home("work").to_string_lossy().into_owned()])
    );
    assert_eq!(contents(&fixture.account_home("default")), first);
    assert_eq!(
        fs::metadata(fixture.account_home("work"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    let account = fixture
        .service
        .account("fixture-agent", "work")
        .await
        .unwrap();
    assert_eq!(account.state, Some(AccountState::SignedIn));
}

#[tokio::test]
async fn a_second_accounts_login_terminal_runs_in_its_home_and_is_checked_there_when_it_ends() {
    let fixture = Fixture::homed("agent-auth").await;
    fixture
        .service
        .sign_in("fixture-agent", &operation(), Some("login"))
        .await
        .unwrap();
    let first = contents(&fixture.account_home("default"));

    let started = fixture.sign_in_as("work", "terminal-login").await;
    fixture.sessions.tick().await.unwrap();
    let terminal = fixture.terminals().pop().unwrap();
    fixture.end_terminals().await;
    fixture.service.tick().await.unwrap();
    let unsigned = fixture
        .service
        .account("fixture-agent", "work")
        .await
        .unwrap();
    fixture.sign_in_as("work", "terminal-login").await;
    fixture.sessions.tick().await.unwrap();
    fs::write(
        fixture.account_state("work", "signed-in"),
        "in the terminal",
    )
    .unwrap();
    fixture.end_terminals().await;
    fixture.service.tick().await.unwrap();
    let signed = fixture
        .service
        .account("fixture-agent", "work")
        .await
        .unwrap();
    let agent = fixture.service.status("fixture-agent").await.unwrap();

    assert_eq!(started.outcome, SignInOutcome::TerminalStarted);
    assert_eq!(terminal["cwd"], json!(fixture.account_home("work")));
    assert_eq!(unsigned.state, Some(AccountState::SignedOut));
    assert_eq!(signed.state, Some(AccountState::SignedIn));
    assert_eq!(agent.state, AgentState::Ready);
    assert_eq!(agent.sign_in, None);
    assert_eq!(contents(&fixture.account_home("default")), first);
}

#[tokio::test]
async fn an_account_name_that_could_leave_the_agents_folder_is_refused() {
    let fixture = Fixture::homed("agent-auth").await;

    for name in ["../escape", "", ".", "with/slash", "-leading", "a.b"] {
        let refused = fixture
            .service
            .sign_in_account("fixture-agent", name, &operation(), Some("login"))
            .await;
        assert!(
            matches!(refused, Err(AgentError::Invalid(_))),
            "{name}: {refused:?}"
        );
    }

    let homes: Vec<_> = fs::read_dir(fixture.account_home("default").parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(homes, ["default"]);
}

#[tokio::test]
async fn an_account_name_one_disk_could_merge_with_another_is_refused() {
    let fixture = Fixture::homed("agent-auth").await;

    for name in [
        "Work", "WORK", "Default", "DEFAULT", "con", "prn", "aux", "nul", "com1", "com9", "lpt1",
        "lpt9", "COM1",
    ] {
        let refused = fixture
            .service
            .sign_in_account("fixture-agent", name, &operation(), Some("login"))
            .await;
        assert!(
            matches!(refused, Err(AgentError::Invalid(_))),
            "{name}: {refused:?}"
        );
    }
    let first = fixture.sign_in_as("default", "login").await;
    for name in ["work-2_b", "com10", "console"] {
        assert_eq!(
            fixture.sign_in_as(name, "login").await.outcome,
            SignInOutcome::SignedIn,
            "{name}"
        );
    }

    assert_eq!(first.account, None);
    assert_eq!(first.agent.state, AgentState::Ready);
    let homes: BTreeSet<_> = fs::read_dir(fixture.account_home("default").parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(
        homes,
        BTreeSet::from(["com10", "console", "default", "work-2_b"].map(String::from))
    );
}
