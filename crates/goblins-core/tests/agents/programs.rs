use super::*;
use goblins_core::agents::{AgentProgram, ProgramFinding, ProgramSource, program_finding};

const PACKAGES: &str = "https://packages.fixture.invalid";

async fn configured(programs: Value) -> Fixture {
    Fixture::with(|config| {
        config.agent_programs = programs.to_string();
        config.package_registry_url = PACKAGES.into();
    })
    .await
}

async fn installed_with(programs: Value) -> Fixture {
    let fixture = configured(programs).await;
    fixture.registry(json!([fixture.npx_agent("fixture-agent", "1.0.0")]));
    fixture.install("fixture-agent").await.unwrap();
    fixture
}

async fn recorded_with(programs: Value) -> Fixture {
    record(configured(programs).await)
}

fn record(fixture: Fixture) -> Fixture {
    let folder = fixture.folder("fixture-agent", "1.0.0");
    let package = folder.join("node_modules/@fixture/fixture-agent");
    std::os::unix::fs::DirBuilderExt::mode(fs::DirBuilder::new().recursive(true), 0o700)
        .create(&package)
        .unwrap();
    fs::write(
        package.join("package.json"),
        json!({"name": "@fixture/fixture-agent", "version": "1.0.0"}).to_string(),
    )
    .unwrap();
    let install = json!({
        "agent_id": "fixture-agent", "name": "Fixture Agent", "version": "1.0.0",
        "state": "installed", "distribution": "npx", "source": "@fixture/fixture-agent@1.0.0",
        "registry": "live", "checksum": null, "directory": folder,
        "program": folder.join("node_modules/.bin/fixture-agent"), "arguments": [],
        "environment": {}, "error": null, "started_at_ms": 1, "finished_at_ms": 2
    });
    let status = json!({
        "id": "fixture-agent", "name": "Fixture Agent", "state": "ready", "version": "1.0.0",
        "reason": null, "updated_at_ms": 2
    });
    let database = rusqlite::Connection::open(fixture.path("state/state.sqlite3")).unwrap();
    database
        .execute(
            "INSERT INTO agent_installs(agent_id,version,record) VALUES('fixture-agent','1.0.0',?1)",
            [install.to_string()],
        )
        .unwrap();
    database
        .execute(
            "INSERT INTO agent_status(agent_id,record) VALUES('fixture-agent',?1)",
            [status.to_string()],
        )
        .unwrap();
    fixture
}

fn offer(fixture: &Fixture, package: &str, version: &str) {
    let file = fixture.path(&format!("offer-{}.json", package.replace('/', "-")));
    fs::write(
        &file,
        json!({"name": package, "version": version}).to_string(),
    )
    .unwrap();
    fixture.serve(&format!("{PACKAGES}/{package}/latest"), file);
}

fn numbered(offered: &str, installed: &str) -> Option<bool> {
    let parts = |text: &str| {
        text.split('.')
            .map(|part| part.parse::<u64>().ok())
            .collect::<Option<Vec<u64>>>()
    };
    Some(parts(offered)? > parts(installed)?)
}

#[tokio::test]
async fn a_program_in_the_adapters_folder_is_read_from_its_package_and_offered_from_the_registry() {
    let fixture = recorded_with(json!({
        "fixture-agent": {"kind": "package", "name": "Fixture CLI", "package": "@fixture/fixture-agent"}
    }))
    .await;
    offer(&fixture, "@fixture/fixture-agent", "1.2.0");

    let program = fixture.service.read_program("fixture-agent").await.unwrap();

    assert_eq!(program.source, ProgramSource::Package);
    assert_eq!(program.name.as_deref(), Some("Fixture CLI"));
    assert_eq!(program.adapter_version, "1.0.0");
    assert_eq!(program.installed_version.as_deref(), Some("1.0.0"));
    assert_eq!(program.offered_version.as_deref(), Some("1.2.0"));
    assert_eq!(
        program_finding(&program, "1.0.0", numbered),
        ProgramFinding::Update {
            installed: "1.0.0".into(),
            offered: "1.2.0".into(),
            update_command: None,
        }
    );
    assert_eq!(fixture.service.programs().await.unwrap(), [program]);
}

#[tokio::test]
async fn an_agent_the_catalog_does_not_name_is_recorded_as_unknown_and_never_current() {
    let fixture = recorded_with(json!({})).await;

    let program = fixture.service.read_program("fixture-agent").await.unwrap();

    assert_eq!(program.source, ProgramSource::Unknown);
    assert_eq!(program.installed_version, None);
    assert!(matches!(
        program_finding(&program, "1.0.0", numbered),
        ProgramFinding::Unchecked(_)
    ));
    assert!(
        fixture
            .fetch
            .requests
            .lock()
            .unwrap()
            .iter()
            .all(|url| !url.starts_with(PACKAGES))
    );
}

#[tokio::test]
async fn an_owner_installed_program_keeps_its_update_command_and_says_why_its_version_is_missing() {
    let fixture = recorded_with(json!({
        "fixture-agent": {
            "kind": "owner", "name": "Fixture CLI", "program": "goblins-fixture-absent",
            "version_arguments": ["--version"], "package": "fixture-cli",
            "update_command": ["npm", "install", "--global", "fixture-cli"]
        }
    }))
    .await;

    let program: AgentProgram = fixture.service.read_program("fixture-agent").await.unwrap();

    assert_eq!(program.source, ProgramSource::Owner);
    assert_eq!(program.installed_version, None);
    assert!(program.installed_unread.is_some());
    assert_eq!(program.offered_version, None);
    assert!(
        program
            .offered_unread
            .as_deref()
            .is_some_and(|reason| reason.contains("package registry")),
        "{program:?}"
    );
    assert_eq!(
        program.update_command.as_deref(),
        Some(&["npm", "install", "--global", "fixture-cli"].map(str::to_owned)[..])
    );
    assert!(matches!(
        program_finding(&program, "1.0.0", numbered),
        ProgramFinding::Unchecked(_)
    ));
}

#[tokio::test]
async fn a_busy_agent_refuses_its_owner_command_and_keeps_the_turn() {
    let fixture = installed_with(json!({"fixture-agent": {
        "kind": "owner", "name": "Fixture CLI", "program": "cat",
        "version_arguments": ["program-version"], "package": "fixture-cli",
        "update_command": ["npm", "install", "--global", "fixture-cli"]
    }}))
    .await;
    fs::write(
        fixture.agent_home("fixture-agent").join("program-version"),
        "1.0.0",
    )
    .unwrap();
    offer(&fixture, "fixture-cli", "1.2.0");
    let launch = fixture.start_turn("chat-owner-update").await;
    let calls = fixture.npm_calls();

    let result = fixture
        .service
        .update_owner_program("fixture-agent", "busy-press", "1.2.0")
        .await;

    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("Finish this agent")
    );
    assert_eq!(fixture.npm_calls(), calls);
    fixture.finish_turn("chat-owner-update", &launch).await;
}

#[tokio::test]
async fn an_agent_with_a_running_turn_is_not_idle_until_the_turn_ends() {
    let fixture = installed_with(json!({})).await;
    let idle = fixture.service.activity().await.unwrap();
    let launch = fixture.start_turn("chat-busy").await;

    let busy = fixture.service.activity().await.unwrap();
    fixture.finish_turn("chat-busy", &launch).await;
    let after = fixture.service.activity().await.unwrap();

    assert!(idle.is_quiet());
    assert!(busy.agents_in_a_turn.contains("fixture-agent"));
    assert!(after.is_quiet());
}

#[tokio::test]
async fn a_check_keeps_a_reading_as_long_as_a_fetched_registry_and_reads_again_after() {
    let fixture = record(
        Fixture::with(|config| {
            config.agent_programs = json!({
                "fixture-agent": {"kind": "package", "name": "Fixture CLI", "package": "@fixture/fixture-agent"}
            })
            .to_string();
            config.package_registry_url = PACKAGES.into();
            config.registry_max_age = std::time::Duration::from_secs(60);
        })
        .await,
    );
    let agents = fixture.service.overview().await.unwrap().agents;
    offer(&fixture, "@fixture/fixture-agent", "1.2.0");

    let first = fixture.service.read_programs(&agents).await;
    offer(&fixture, "@fixture/fixture-agent", "1.3.0");
    fixture.clock.advance(59_000);
    let kept = fixture.service.read_programs(&agents).await;
    fixture.clock.advance(1_000);
    let again = fixture.service.read_programs(&agents).await;

    let offered = |readings: &[goblins_core::agents::ProgramReading]| {
        readings
            .iter()
            .map(|reading| {
                assert_eq!(reading.agent_id, "fixture-agent");
                reading.program.clone().unwrap().offered_version
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(offered(&first), [Some("1.2.0".to_owned())]);
    assert_eq!(offered(&kept), [Some("1.2.0".to_owned())]);
    assert_eq!(offered(&again), [Some("1.3.0".to_owned())]);
}

#[tokio::test]
async fn a_program_that_cannot_be_read_comes_back_with_the_reason_beside_the_others() {
    let fixture = recorded_with(json!({})).await;
    let mut agents = fixture.service.overview().await.unwrap().agents;
    let mut missing = agents[0].clone();
    missing.id = "missing-agent".into();
    agents.push(missing);

    let readings = fixture.service.read_programs(&agents).await;

    assert_eq!(readings.len(), 2);
    assert_eq!(
        readings[0].program.as_ref().map(|program| program.source),
        Ok(ProgramSource::Unknown)
    );
    assert_eq!(readings[1].agent_id, "missing-agent");
    assert!(
        readings[1]
            .program
            .as_ref()
            .is_err_and(|reason| !reason.is_empty()),
        "{:?}",
        readings[1]
    );
}

#[tokio::test]
async fn two_checks_at_once_read_an_agents_program_once() {
    let fixture = record(
        Fixture::with(|config| {
            config.agent_programs = json!({
                "fixture-agent": {"kind": "package", "name": "Fixture CLI", "package": "@fixture/fixture-agent"}
            })
            .to_string();
            config.package_registry_url = PACKAGES.into();
            config.registry_max_age = std::time::Duration::from_secs(60);
        })
        .await,
    );
    let agents = fixture.service.overview().await.unwrap().agents;
    offer(&fixture, "@fixture/fixture-agent", "1.2.0");

    let (first, second) = tokio::join!(
        fixture.service.read_programs(&agents),
        fixture.service.read_programs(&agents)
    );

    let read = |readings: &[goblins_core::agents::ProgramReading]| {
        readings
            .iter()
            .map(|reading| reading.program.clone().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(read(&first), read(&second));
    assert_eq!(
        fixture
            .fetch
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|url| url.starts_with(PACKAGES))
            .count(),
        1
    );
}
