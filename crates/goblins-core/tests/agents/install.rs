//! Installing a registry agent into its own versioned folder.

use super::*;
use goblins_core::{
    agents::{AgentError, AgentState, FailureCategory, InstallState},
    integrations::{ArgumentTemplate, CatalogDocument, EnvironmentValue, HarnessProtocol},
};
use std::time::Duration;

fn literal_arguments(profile: &HarnessProfile) -> Vec<String> {
    profile
        .arguments
        .iter()
        .map(|argument| match argument {
            ArgumentTemplate::Literal { value } => value.clone(),
            ArgumentTemplate::ProjectDir => unreachable!("registry arguments are literal"),
        })
        .collect()
}

#[tokio::test]
async fn an_npx_agent_is_installed_at_its_exact_version_into_its_own_folder() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));

    let status = fixture.install("fixture-agent").await.unwrap();

    assert_eq!(status.state, AgentState::Ready);
    assert_eq!(status.version.as_deref(), Some("1.0.0"));
    let folder = fixture.folder("fixture-agent", "1.0.0");
    let record = fixture
        .service
        .install_record("fixture-agent", "1.0.0")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.state, InstallState::Installed);
    assert_eq!(record.distribution, "npx");
    assert_eq!(
        record.program.as_deref(),
        Some(folder.join("node_modules/.bin/fixture-agent").as_path())
    );
    assert!(folder.join("node_modules/.bin/fixture-agent").is_file());
    let calls = fixture.npm_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0][0], "install");
    assert_eq!(
        calls[0][3..6],
        ["--ignore-scripts", "--no-audit", "--no-fund"]
    );
    assert_eq!(calls[0][6], "@fixture/fixture-agent@1.0.0");
}

#[tokio::test]
async fn an_installed_agent_joins_the_catalog_with_its_arguments_and_variables() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    let mut owned = fixture.catalog.catalog().await.unwrap();
    let before = owned.document.harnesses.len();
    owned
        .document
        .harnesses
        .retain(|profile| profile.id != "pi");
    fixture
        .catalog
        .replace(owned.revision, owned.document)
        .await
        .unwrap();

    fixture.install("fixture-agent").await.unwrap();

    let catalog = fixture.catalog.catalog().await.unwrap();
    assert_eq!(catalog.document.harnesses.len(), before);
    let profile = fixture.harness("fixture-agent").await.unwrap();
    assert_eq!(profile.protocol, HarnessProtocol::Acp);
    assert_eq!(
        profile.executable,
        fixture
            .folder("fixture-agent", "1.0.0")
            .join("node_modules/.bin/fixture-agent")
    );
    assert!(profile.executable.is_absolute());
    assert_eq!(literal_arguments(&profile), ["agent-ready"]);
    let environment = catalog
        .document
        .environments
        .iter()
        .find(|environment| Some(&environment.id) == profile.environment_id.as_ref())
        .expect("the distribution variables travel in an environment profile");
    assert!(matches!(
        environment.set.get("FAKE_AGENT_STATE"),
        Some(EnvironmentValue::Literal { value }) if value.ends_with("agent-state")
    ));
}

#[tokio::test]
async fn an_owner_setting_on_an_existing_profile_survives_the_install() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    let existing: HarnessProfile = serde_json::from_value(json!({
        "id": "fixture-agent", "label": "Old entry", "vendor": "custom", "enabled": true,
        "executable": "npx", "protocol": "acp", "rank": 7,
        "arguments": [{"kind": "literal", "value": "@fixture/fixture-agent@0.9.0"}],
        "capabilities": ["structured_chat", "streaming"]
    }))
    .unwrap();
    let revision = fixture.catalog.catalog().await.unwrap().revision;
    fixture
        .catalog
        .replace(
            revision,
            CatalogDocument {
                harnesses: vec![existing],
                ..CatalogDocument::default()
            },
        )
        .await
        .unwrap();

    fixture.install("fixture-agent").await.unwrap();

    let profile = fixture.harness("fixture-agent").await.unwrap();
    assert_eq!(profile.rank, 7);
    assert!(profile.executable.is_absolute());
    assert_eq!(literal_arguments(&profile), ["agent-ready"]);
}

#[tokio::test]
async fn installing_the_same_version_again_fetches_nothing() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    let first = fixture.install("fixture-agent").await.unwrap();

    let second = fixture.install("fixture-agent").await.unwrap();

    assert_eq!(second.version, first.version);
    assert_eq!(fixture.npm_calls().len(), 1);
}

#[tokio::test]
async fn a_binary_agent_is_downloaded_checked_against_its_checksum_and_unpacked() {
    let fixture = Fixture::new().await;
    let (archive, digest) = fixture.archive();
    fixture.serve(ARCHIVE_URL, archive);
    fixture.registry(json!([fixture.binary_agent(Some(&digest))]));

    let status = fixture.install("binary-agent").await.unwrap();

    assert_eq!(status.state, AgentState::Ready);
    let program = fixture
        .folder("binary-agent", "3.1.0")
        .join("bin/fixture-agent");
    let record = fixture
        .service
        .install_record("binary-agent", "3.1.0")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.distribution, "binary");
    assert_eq!(record.checksum.as_deref(), Some(digest.as_str()));
    assert_eq!(record.program.as_deref(), Some(program.as_path()));
    assert!(program.metadata().unwrap().permissions().mode() & 0o111 != 0);
    assert_eq!(
        fixture.harness("binary-agent").await.unwrap().executable,
        program
    );
    assert!(fixture.npm_calls().is_empty());
}

#[tokio::test]
async fn an_archive_with_the_wrong_checksum_is_refused_and_nothing_becomes_runnable() {
    let fixture = Fixture::new().await;
    let (archive, digest) = fixture.archive();
    fixture.serve(ARCHIVE_URL, archive);
    fixture.registry(json!([fixture.binary_agent(Some(&"0".repeat(64)))]));

    let error = fixture.install("binary-agent").await.unwrap_err();

    assert!(matches!(error, AgentError::Install(_)), "{error}");
    assert!(error.to_string().contains("checksum"));
    let status = fixture.service.status("binary-agent").await.unwrap();
    assert_eq!(status.state, AgentState::Failed);
    assert_eq!(status.version, None);
    let shown = status.reason.unwrap().message;
    assert!(shown.contains("checksum"), "{shown}");
    assert!(shown.contains(&"0".repeat(64)), "{shown}");
    assert!(shown.contains(&digest), "{shown}");
    assert!(!fixture.folder("binary-agent", "3.1.0").exists());
    assert!(fixture.harness("binary-agent").await.is_none());
    let record = fixture
        .service
        .install_record("binary-agent", "3.1.0")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.state, InstallState::Failed);
    assert_eq!(record.program, None);
}

#[tokio::test]
async fn an_archive_without_a_published_checksum_is_refused_before_it_is_downloaded() {
    let fixture = Fixture::new().await;
    let (archive, _) = fixture.archive();
    fixture.serve(ARCHIVE_URL, archive);
    fixture.registry(json!([fixture.binary_agent(None)]));

    let refused = fixture.install("binary-agent").await.unwrap_err();

    assert!(matches!(refused, AgentError::Invalid(_)), "{refused}");
    assert!(refused.to_string().contains("SHA-256"), "{refused}");
    assert!(
        !fixture
            .fetch
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|url| url == ARCHIVE_URL)
    );
}

#[tokio::test]
async fn an_archive_holding_a_link_is_refused_and_nothing_of_it_stays() {
    let fixture = Fixture::new().await;
    fs::create_dir_all(fixture.path("payload/bin")).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", fixture.path("payload/bin/escape")).unwrap();
    let (archive, digest) = fixture.archive();
    fixture.serve(ARCHIVE_URL, archive);
    fixture.registry(json!([fixture.binary_agent(Some(&digest))]));

    let refused = fixture.install("binary-agent").await.unwrap_err();

    assert!(matches!(refused, AgentError::Install(_)), "{refused}");
    assert!(refused.to_string().contains("link"), "{refused}");
    assert!(!fixture.folder("binary-agent", "3.1.0").exists());
}

#[tokio::test]
async fn a_package_that_is_not_one_exact_registry_release_is_refused_before_npm_runs() {
    for package in [
        "https://example.invalid/fixture-agent-1.0.0.tgz",
        "git+https://example.invalid/fixture-agent.git#1.0.0",
        "github:fixture/fixture-agent",
        "file:../fixture-agent",
        "@fixture/fixture-agent@latest",
        "@fixture/fixture-agent@^1.0.0",
        "@fixture/fixture-agent@1.0.1",
        "@fixture/fixture-agent",
        "-fixture-agent@1.0.0",
    ] {
        let fixture = Fixture::new().await;
        let mut agent = fixture.npx_agent("fixture-agent", "1.0.0");
        agent["distribution"]["npx"]["package"] = json!(package);
        fixture.registry(json!([agent]));

        let refused = fixture.install("fixture-agent").await.unwrap_err();

        assert!(
            matches!(refused, AgentError::Invalid(_)),
            "{package}: {refused}"
        );
        assert!(fixture.npm_calls().is_empty(), "{package}");
    }
}

#[tokio::test]
async fn the_installed_files_are_read_only_and_a_change_made_anyway_fails_the_next_probe() {
    let (fixture, ready) = Fixture::installed("agent-ready").await;
    let folder = fixture.folder("fixture-agent", "1.0.0");
    let script = folder.join("node_modules/@fixture/fixture-agent/agent.py");
    let mut changed = fs::read_to_string(&script).unwrap();
    changed.push_str("\nprint('changed')\n");

    let edited = fs::write(&script, &changed).unwrap_err();
    let added = fs::write(folder.join("cache.json"), "{}").unwrap_err();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(&script, changed).unwrap();
    let probed = fixture.service.probe("fixture-agent").await.unwrap();

    assert_eq!(edited.kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(added.kind(), std::io::ErrorKind::PermissionDenied);
    assert_eq!(ready.state, AgentState::Ready);
    assert_eq!(probed.state, AgentState::Failed);
    let reason = probed.reason.unwrap();
    assert_eq!(reason.category, FailureCategory::NotInstalled);
    assert!(reason.message.contains("not the ones that were installed"));
    assert!(
        fixture
            .service
            .install_record("fixture-agent", "1.0.0")
            .await
            .unwrap()
            .unwrap()
            .digest
            .is_some()
    );
}

#[tokio::test]
async fn files_that_cannot_be_read_fail_the_probe_and_pin_nothing() {
    let (fixture, _) = Fixture::installed("agent-ready").await;
    rusqlite::Connection::open(fixture.path("state/state.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE agent_installs SET record=json_remove(record,'$.digest')",
            [],
        )
        .unwrap();
    let folder = fixture.folder("fixture-agent", "1.0.0");
    let locked = folder.join("locked");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let digest = || async {
        fixture
            .service
            .install_record("fixture-agent", "1.0.0")
            .await
            .unwrap()
            .unwrap()
            .digest
    };

    let failed = fixture.service.probe("fixture-agent").await.unwrap();
    let unpinned = digest().await;
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    fs::remove_dir(&locked).unwrap();
    let passed = fixture.service.probe("fixture-agent").await.unwrap();
    let pinned = digest().await;

    assert_eq!(failed.state, AgentState::Failed);
    let reason = failed.reason.unwrap();
    assert_eq!(reason.category, FailureCategory::NotInstalled);
    assert!(reason.message.contains("could not be read"), "{reason:?}");
    assert_eq!(unpinned, None);
    assert_eq!(passed.state, AgentState::Ready);
    assert!(pinned.is_some());
}

#[tokio::test]
async fn an_agent_published_only_for_uvx_is_refused_with_that_reason() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([{
        "id": "python-agent", "name": "Python Agent", "version": "3.0.0",
        "distribution": {"uvx": {"package": "python-agent==3.0.0"}}
    }]));

    let error = fixture.install("python-agent").await.unwrap_err();

    assert!(error.to_string().contains("uvx"), "{error}");
    assert!(fixture.npm_calls().is_empty());
    assert!(fixture.harness("python-agent").await.is_none());
}

#[tokio::test]
async fn an_unknown_agent_and_an_unsafe_version_are_refused_before_anything_is_fetched() {
    let fixture = Fixture::new().await;
    let mut escaping = fixture.npx_agent("escaping-agent", "1.0.0");
    escaping["version"] = json!("../1.0.0");
    fixture.registry(json!([escaping]));

    let missing = fixture.install("nobody").await.unwrap_err();
    let unsafe_version = fixture.install("escaping-agent").await.unwrap_err();

    assert!(matches!(missing, AgentError::NotFound(_)), "{missing}");
    assert!(
        matches!(unsafe_version, AgentError::Invalid(_)),
        "{unsafe_version}"
    );
    assert!(fixture.npm_calls().is_empty());
}

#[tokio::test]
async fn an_install_refused_before_it_starts_leaves_its_operation_id_unused() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([]));

    let missing = fixture
        .service
        .install("fixture-agent", "press-1")
        .await
        .unwrap_err();
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    let installed = fixture
        .service
        .install("fixture-agent", "press-1")
        .await
        .unwrap();

    assert!(matches!(missing, AgentError::NotFound(_)), "{missing}");
    assert_eq!(installed.version.as_deref(), Some("1.0.0"));
}

#[tokio::test]
async fn a_version_that_is_not_one_exact_release_is_refused_before_anything_is_fetched() {
    for version in [
        "probe", "logins", "latest", "^1.0.0", "1.0", "1.0.0-", "v1.0.0",
    ] {
        let fixture = Fixture::new().await;
        let mut agent = fixture.npx_agent("fixture-agent", "1.0.0");
        agent["version"] = json!(version);
        agent["distribution"]["npx"]["package"] =
            json!(format!("@fixture/fixture-agent@{version}"));
        fixture.registry(json!([agent]));

        let refused = fixture.install("fixture-agent").await.unwrap_err();

        assert!(
            matches!(refused, AgentError::Invalid(_)),
            "{version}: {refused}"
        );
        assert!(fixture.npm_calls().is_empty(), "{version}");
        assert!(
            !fixture
                .path("state/agents/fixture-agent")
                .join(version)
                .exists()
        );
    }
}

#[tokio::test]
async fn the_starter_data_is_used_when_the_registry_cannot_be_fetched() {
    let fixture = Fixture::new().await;

    let status = fixture.install("codex-acp").await.unwrap();

    assert_eq!(
        fixture.fetch.requests.lock().unwrap().as_slice(),
        [REGISTRY_URL]
    );
    let version = status.version.unwrap();
    assert_eq!(
        fixture.npm_calls()[0][6],
        format!("@agentclientprotocol/codex-acp@{version}")
    );
    let record = fixture
        .service
        .install_record("codex-acp", &version)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.registry, "starter");
}

#[tokio::test]
async fn a_package_that_is_not_the_registry_version_is_refused() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    fs::write(fixture.path("tools/npm-version"), "1.0.1").unwrap();

    let error = fixture.install("fixture-agent").await.unwrap_err();

    assert!(error.to_string().contains("1.0.1"), "{error}");
    assert!(!fixture.folder("fixture-agent", "1.0.0").exists());
    assert!(fixture.harness("fixture-agent").await.is_none());
}

#[tokio::test]
async fn a_failed_package_fetch_reports_what_the_package_manager_said() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    fs::write(fixture.path("tools/npm-fail"), "").unwrap();

    let error = fixture.install("fixture-agent").await.unwrap_err();

    assert!(error.to_string().contains("404 Not Found"), "{error}");
    let status = fixture.service.status("fixture-agent").await.unwrap();
    assert_eq!(status.state, AgentState::Failed);
    // A second request is the owner's own retry, and it is allowed to succeed.
    fs::remove_file(fixture.path("tools/npm-fail")).unwrap();
    let retried = fixture.install("fixture-agent").await.unwrap();
    assert_eq!(retried.state, AgentState::Ready);
}

#[tokio::test]
async fn an_install_that_runs_out_of_time_is_stopped_and_recorded_as_failed() {
    let fixture = Fixture::with(|config| config.install_timeout = Duration::from_millis(300)).await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    fs::write(fixture.path("tools/npm-hang"), "").unwrap();

    let error = fixture.install("fixture-agent").await.unwrap_err();

    assert!(error.to_string().contains("time"), "{error}");
    let agent = fixture.folder("fixture-agent", "1.0.0");
    assert!(!agent.exists());
    let leftovers: Vec<_> = fs::read_dir(agent.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name != "home")
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[tokio::test]
async fn an_install_cut_off_by_a_restart_is_shown_as_failed_and_never_resumed() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    fs::write(fixture.path("tools/npm-hang"), "").unwrap();
    let running = {
        let service = fixture.service.clone();
        tokio::spawn(async move { service.install("fixture-agent", "press-1").await })
    };
    while fixture.npm_calls().is_empty() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    running.abort();
    let _ = running.await;

    let (_catalog, reopened) = fixture.restart().await;
    let repeated = reopened
        .install("fixture-agent", "press-1")
        .await
        .unwrap_err();

    let record = reopened
        .install_record("fixture-agent", "1.0.0")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.state, InstallState::Failed);
    assert!(record.error.unwrap().contains("interrupted"));
    assert_eq!(
        reopened.status("fixture-agent").await.unwrap().state,
        AgentState::Failed
    );
    assert!(matches!(repeated, AgentError::Conflict(_)), "{repeated}");
    assert!(repeated.to_string().contains("uncertain"));
    assert_eq!(fixture.npm_calls().len(), 1);
    assert!(fixture.harness("fixture-agent").await.is_none());
}

#[tokio::test]
async fn repeating_an_operation_returns_its_recorded_outcome_without_a_second_install() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    fs::write(fixture.path("tools/npm-fail"), "").unwrap();
    let install = |operation: &'static str| fixture.service.install("fixture-agent", operation);
    let failed = install("press-1").await.unwrap_err();
    fs::remove_file(fixture.path("tools/npm-fail")).unwrap();

    let repeated = install("press-1").await.unwrap_err();
    let fresh = install("press-2").await.unwrap();
    let replayed = install("press-2").await.unwrap();

    assert!(matches!(repeated, AgentError::Install(_)), "{repeated}");
    assert_eq!(repeated.to_string(), failed.to_string());
    assert_eq!(fresh.state, AgentState::Ready);
    assert_eq!(replayed.version, fresh.version);
    assert_eq!(fixture.npm_calls().len(), 2);
}

#[tokio::test]
async fn an_operation_id_cannot_be_reused_for_a_different_request() {
    let fixture = Fixture::new().await;
    fixture.registry(json!([
        fixture.npx_agent("fixture-agent", "1.0.0"),
        fixture.npx_agent("other-agent", "1.0.0")
    ]));
    fixture
        .service
        .install("fixture-agent", "press-1")
        .await
        .unwrap();

    let reused = fixture
        .service
        .install("other-agent", "press-1")
        .await
        .unwrap_err();
    let malformed = fixture
        .service
        .install("other-agent", "not an id")
        .await
        .unwrap_err();

    assert!(matches!(reused, AgentError::Conflict(_)), "{reused}");
    assert!(matches!(malformed, AgentError::Invalid(_)), "{malformed}");
    assert_eq!(fixture.npm_calls().len(), 1);
    assert!(fixture.harness("other-agent").await.is_none());
}
