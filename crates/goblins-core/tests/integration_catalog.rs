#![cfg(unix)]

use goblins_core::{
    harness::{HarnessOptions, McpBridgeConfig},
    integrations::*,
    resources::ResourceRequest,
    state::StateStore,
};
use rusqlite::Connection;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::TempDir;

struct Fixture {
    root: TempDir,
    database: PathBuf,
    service: Arc<IntegrationService>,
}
impl Fixture {
    async fn new() -> Self {
        let root = TempDir::new().unwrap();
        let database = root.path().join("state.sqlite3");
        let service = IntegrationService::open(StateStore::open(&database).unwrap())
            .await
            .unwrap();
        Self {
            root,
            database,
            service,
        }
    }
    fn route(&self) -> RouteRequest {
        RouteRequest {
            project_dir: self.root.path().to_owned(),
            selection: RouteSelection::Auto,
            execution_target: ExecutionTarget::Auto,
            required_capabilities: BTreeSet::new(),
            required_mcp_server_ids: Vec::new(),
            browser_profile_id: None,
        }
    }
    async fn replace(&self, document: CatalogDocument) -> CatalogSnapshot {
        let revision = self.service.catalog().await.unwrap().revision;
        self.service.replace(revision, document).await.unwrap()
    }
    async fn resolve(&self, route: RouteRequest) -> Result<ResolvedIntegration> {
        self.service
            .resolve(&ResolveRequest {
                catalog_revision: self.service.catalog().await.unwrap().revision,
                session_id: "test-session".into(),
                route,
                resources: ResourceRequest::default(),
                priority: 0,
            })
            .await
    }
}

fn terminal(id: &str) -> HarnessProfile {
    serde_json::from_value(json!({"id":id,"label":id,"vendor":"custom","enabled":true,"executable":"/bin/sh","protocol":"terminal","capabilities":["terminal","streaming"]})).unwrap()
}

fn native(id: &str, vendor: HarnessVendor) -> HarnessProfile {
    let mut value = terminal(id);
    value.vendor = vendor;
    value.protocol = HarnessProtocol::JsonLines;
    value.capabilities = BTreeSet::from([
        Capability::Coding,
        Capability::Review,
        Capability::StructuredChat,
        Capability::Streaming,
        Capability::Resume,
        Capability::McpTools,
        Capability::BrowserControl,
    ]);
    value
}

fn native_support() -> RuntimeSupport {
    let mut support = RuntimeSupport::default();
    for vendor in [
        HarnessVendor::ClaudeCode,
        HarnessVendor::Codex,
        HarnessVendor::Pi,
    ] {
        support.harness_drivers.push(DriverSupport {
            vendor,
            protocol: HarnessProtocol::JsonLines,
            capabilities: native("test", vendor).capabilities,
        });
    }
    support.environment_profiles = true;
    support.secret_files = true;
    support.inherited_secret_variables = true;
    support
}

fn local_environment(id: &str) -> EnvironmentProfile {
    serde_json::from_value(json!({"id":id,"label":id,"enabled":true,"backend":"local_herdr"}))
        .unwrap()
}

fn external_login(id: &str) -> AuthProfile {
    serde_json::from_value(json!({"id":id,"label":id,"enabled":true,"kind":"external_login","readiness":"declared_ready"})).unwrap()
}

fn server(id: &str) -> McpServerDefinition {
    serde_json::from_value(json!({"id":id,"label":id,"enabled":true,"transport":{"kind":"stdio","executable":"/bin/sh"},"allowed_tools":["browser_navigate","browser_snapshot"]})).unwrap()
}

fn has_blocker(decision: &RouteDecision, id: &str, code: RouteReasonCode) -> bool {
    decision
        .candidates
        .iter()
        .find(|c| c.profile_id == id)
        .unwrap()
        .reasons
        .iter()
        .any(|r| r.code == code && r.severity == ReasonSeverity::Blocker)
}

fn write_private(path: &Path, value: &str) {
    std::fs::write(path, value).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

#[tokio::test]
async fn seeds_require_prepared_provider_auth_but_never_lock_the_shell_behind_login() {
    let fixture = Fixture::new().await;
    let catalog = fixture.service.catalog().await.unwrap();
    assert_eq!(catalog.revision, 1);
    assert_eq!(catalog.document.harnesses.len(), 7);
    assert!(
        catalog
            .document
            .auth_profiles
            .iter()
            .all(|auth| auth.readiness == AuthReadiness::Unchecked && auth.credential.is_none())
    );
    assert!(
        catalog
            .document
            .harnesses
            .iter()
            .filter(|profile| profile.protocol != HarnessProtocol::Acp)
            .all(|profile| profile.arguments.is_empty())
    );
    let decision = fixture.service.route(&fixture.route()).await.unwrap();
    assert_eq!(decision.selected_profile_id.as_deref(), Some("shell"));
    assert!(has_blocker(
        &decision,
        "claude-code",
        RouteReasonCode::AuthUnchecked
    ));
    assert!(has_blocker(
        &decision,
        "codex",
        RouteReasonCode::DriverUnavailable
    ));
    let resolved = fixture.resolve(fixture.route()).await.unwrap();
    assert!(resolved.to_terminal_request().is_ok());
    assert!(
        resolved
            .to_chat_request("chat".into(), None, None, HarnessOptions::default())
            .is_err()
    );
}

const REGISTRY: &str = r#"{"version":"1.2.0","extensions":[],"agents":[
  {"id":"ready-agent","name":"Ready Agent","version":"1.0.0","homepage":"https://example.invalid",
   "distribution":{
     "binary":{
       "linux-x86_64":{"archive":"https://example.invalid/a.tgz","cmd":"./bin/sh","args":["--acp"],"sha256":"00"},
       "windows-x86_64":{"archive":"https://example.invalid/a.zip","cmd":"./bin\\agent.exe"}},
     "npx":{"package":"@example/ready@1.0.0"}}},
  {"id":"missing-agent","name":"Missing Agent","version":"2.0.0",
   "distribution":{
     "npx":{"package":"@example/missing@2.0.0","args":["acp","--stdio"]},
     "container":{"image":"a distribution kind this build does not know"}}},
  {"id":"python-agent","name":"Python Agent","version":"3.0.0",
   "distribution":{"uvx":{"package":"python-agent==3.0.0"}}}
]}"#;

fn installed_profile(id: &str, program: &str) -> HarnessProfile {
    harness_profile(
        id,
        id,
        Path::new(program),
        &["--acp".to_owned()],
        &BTreeMap::new(),
    )
    .unwrap()
    .0
}

#[test]
fn an_installed_registry_agent_becomes_an_acp_profile_through_one_function() {
    let program = Path::new("/state/agents/ready-agent/1.0.0/bin/agent");
    let variables = BTreeMap::from([("AGENT_MODE".to_owned(), "acp".to_owned())]);

    let (profile, carried) = harness_profile(
        "ready-agent",
        "Ready Agent",
        program,
        &["--acp".to_owned()],
        &variables,
    )
    .unwrap();

    assert_eq!(
        serde_json::to_value(&profile).unwrap(),
        json!({
            "id":"ready-agent","label":"Ready Agent","vendor":"custom","enabled":true,
            "executable":"/state/agents/ready-agent/1.0.0/bin/agent",
            "arguments":[{"kind":"literal","value":"--acp"}],"protocol":"acp",
            "capabilities":["coding","review","structured_chat","streaming","resume","mcp_tools"],
            "rank":0,"project_roots":[],"environment_id":"ready-agent-env","auth_profile_id":null,
            "mcp_server_ids":[],"browser_profile_id":null
        })
    );
    let carried = carried.expect("distribution variables travel in an environment profile");
    assert_eq!(carried.id, "ready-agent-env");
    assert!(matches!(
        carried.set.get("AGENT_MODE"),
        Some(EnvironmentValue::Literal { value }) if value == "acp"
    ));
    let (plain, none) =
        harness_profile("ready-agent", "Ready Agent", program, &[], &BTreeMap::new()).unwrap();
    assert_eq!(plain.environment_id, None);
    assert!(none.is_none());
}

#[test]
fn the_platform_binary_is_preferred_and_a_package_is_the_fallback() {
    let agents = parse_registry(REGISTRY.as_bytes()).unwrap();
    let choice = |id: &str, platform: &str| {
        let agent = agents.iter().find(|agent| agent.id == id).unwrap();
        match agent.distribution.choose(platform) {
            Some(DistributionChoice::Binary(binary)) => format!("binary {}", binary.cmd),
            Some(DistributionChoice::Npx(package)) => format!("npx {}", package.package),
            Some(DistributionChoice::Uvx(package)) => format!("uvx {}", package.package),
            None => "none".into(),
        }
    };

    assert_eq!(choice("ready-agent", "linux-x86_64"), "binary ./bin/sh");
    assert_eq!(
        choice("ready-agent", "darwin-aarch64"),
        "npx @example/ready@1.0.0"
    );
    assert_eq!(
        choice("missing-agent", "linux-x86_64"),
        "npx @example/missing@2.0.0"
    );
    assert_eq!(
        choice("python-agent", "linux-x86_64"),
        "uvx python-agent==3.0.0"
    );
}

#[test]
fn an_unusable_profile_or_registry_is_refused_with_its_reason() {
    let refused = |program: &str, variables: &[(&str, &str)]| {
        let variables = variables
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        harness_profile("agent", "Agent", Path::new(program), &[], &variables)
            .unwrap_err()
            .to_string()
    };
    assert!(refused("npx", &[]).contains("absolute"));
    assert!(refused("bin/agent", &[]).contains("absolute"));
    assert!(refused("/opt/agent", &[("API_TOKEN", "value")]).contains("API_TOKEN"));
    assert!(refused("/opt/agent", &[("GOBLINS_HOME", "value")]).contains("GOBLINS_HOME"));

    let duplicate = json!({"version":"1.0.0","agents":[
        {"id":"agent","name":"A","version":"1","distribution":{}},
        {"id":"agent","name":"B","version":"1","distribution":{}}
    ]});
    assert!(parse_registry(duplicate.to_string().as_bytes()).is_err());
    assert!(parse_registry(br#"{"version":"2.0.0","agents":[]}"#).is_err());
    assert!(parse_registry(b"not json").is_err());
}

#[tokio::test]
async fn starter_agents_are_offered_not_seeded_and_a_missing_program_is_not_ready() {
    let seeds = seeded_agents().unwrap();
    let ids: Vec<_> = seeds.iter().map(|agent| agent.id.as_str()).collect();
    // The data's own order: the first entry is the one a new owner starts with.
    assert_eq!(
        ids,
        ["pi-acp", "claude-acp", "codex-acp", "gemini", "opencode"]
    );
    for platform in [
        "linux-x86_64",
        "linux-aarch64",
        "darwin-aarch64",
        "darwin-x86_64",
    ] {
        for agent in &seeds {
            assert!(agent.distribution.choose(platform).is_some());
        }
    }

    let fixture = Fixture::new().await;
    let catalog = fixture.service.catalog().await.unwrap();
    assert!(
        catalog
            .document
            .harnesses
            .iter()
            .all(|profile| profile.protocol != HarnessProtocol::Acp),
        "no agent is runnable before it is installed"
    );

    let mut support = native_support();
    support.harness_drivers.push(DriverSupport {
        vendor: HarnessVendor::Custom,
        protocol: HarnessProtocol::Acp,
        capabilities: BTreeSet::from([Capability::StructuredChat, Capability::Streaming]),
    });
    fixture.service.set_runtime_support(support).unwrap();
    let snapshot = fixture
        .replace(CatalogDocument {
            harnesses: vec![
                installed_profile("ready-agent", "/bin/sh"),
                installed_profile("missing-agent", "/nonexistent/goblins-agent"),
            ],
            ..CatalogDocument::default()
        })
        .await;
    let diagnosed = diagnose_acp_profiles(&snapshot, fixture.root.path().to_owned()).unwrap();
    let candidate = |id: &str| {
        diagnosed
            .iter()
            .find(|candidate| candidate.profile_id == id)
            .unwrap()
    };
    assert!(candidate("ready-agent").eligible);
    let missing = candidate("missing-agent");
    assert!(!missing.eligible);
    assert!(missing.executable.is_none());
    assert!(missing.reasons.iter().any(|reason| {
        reason.code == RouteReasonCode::ExecutableMissing
            && reason.severity == ReasonSeverity::Blocker
            && reason.message.contains("missing")
    }));
    // Nothing else is chosen in its place.
    let mut route = fixture.route();
    route.required_capabilities = BTreeSet::from([Capability::StructuredChat]);
    route.selection = RouteSelection::Explicit {
        profile_id: "missing-agent".into(),
    };
    let decision = fixture.service.route(&route).await.unwrap();
    assert_eq!(decision.selected_profile_id, None);
    assert!(matches!(
        fixture.resolve(route).await,
        Err(IntegrationError::NoEligibleHarness)
    ));
}

#[test]
fn each_provider_key_signs_in_exactly_its_pinned_registry_agents_through_catalog_variables() {
    let reads: BTreeMap<String, BTreeSet<String>> =
        serde_json::from_str(include_str!("../catalog/agent-variables.json")).unwrap();
    let providers: BTreeMap<String, goblins_core::environment::Provider> =
        serde_json::from_str(include_str!("../catalog/providers.json")).unwrap();
    let registry: BTreeSet<String> = seeded_agents()
        .unwrap()
        .into_iter()
        .map(|agent| agent.id)
        .collect();
    let signed_in_by: BTreeMap<&str, BTreeSet<&str>> = providers
        .iter()
        .map(|(id, provider)| {
            let agents = reads
                .iter()
                .filter(|(_, names)| provider.variables.iter().any(|name| names.contains(name)))
                .map(|(agent, _)| agent.as_str())
                .collect();
            (id.as_str(), agents)
        })
        .collect();
    let pinned: BTreeMap<&str, BTreeSet<&str>> = [
        ("alibaba", vec!["opencode"]),
        ("anthropic", vec!["claude-acp", "opencode", "pi-acp"]),
        ("deepseek", vec!["opencode", "pi-acp"]),
        ("google", vec!["gemini", "opencode", "pi-acp"]),
        ("groq", vec!["opencode", "pi-acp"]),
        ("mistral", vec!["opencode", "pi-acp"]),
        ("moonshotai", vec!["opencode", "pi-acp"]),
        ("openai", vec!["codex-acp", "opencode", "pi-acp"]),
        ("openrouter", vec!["opencode", "pi-acp"]),
        ("xai", vec!["opencode", "pi-acp"]),
        ("zai", vec!["opencode"]),
    ]
    .into_iter()
    .map(|(provider, agents)| (provider, agents.into_iter().collect()))
    .collect();

    for (agent, names) in &reads {
        assert!(
            registry.contains(agent),
            "{agent} is not in the registry seed"
        );
        for name in names {
            assert!(
                providers
                    .values()
                    .any(|provider| provider.variables.contains(name)),
                "{agent} reads {name}, which no catalog provider sets"
            );
        }
    }
    assert_eq!(signed_in_by, pinned);
}

#[tokio::test]
async fn an_acp_program_is_never_looked_up_on_path() {
    let fixture = Fixture::new().await;
    let mut support = native_support();
    support.harness_drivers.push(DriverSupport {
        vendor: HarnessVendor::Custom,
        protocol: HarnessProtocol::Acp,
        capabilities: BTreeSet::from([Capability::StructuredChat, Capability::Streaming]),
    });
    fixture.service.set_runtime_support(support).unwrap();
    // `sh` is on PATH, so a lookup would find it.
    let mut named = installed_profile("named-agent", "/bin/sh");
    named.executable = "sh".into();
    fixture
        .replace(CatalogDocument {
            harnesses: vec![
                installed_profile("ready-agent", "/bin/sh"),
                named,
                terminal("shell"),
            ],
            ..CatalogDocument::default()
        })
        .await;
    let explicit = |id: &str| {
        let mut route = fixture.route();
        route.selection = RouteSelection::Explicit {
            profile_id: id.into(),
        };
        route
    };
    for route in [fixture.route(), explicit("shell"), explicit("named-agent")] {
        let decision = fixture.service.route(&route).await.unwrap();
        let unselected = decision
            .candidates
            .iter()
            .find(|candidate| candidate.profile_id == "ready-agent")
            .unwrap();
        assert!(unselected.executable.is_none());
        assert!(!unselected.eligible);
        assert!(has_blocker(
            &decision,
            "ready-agent",
            RouteReasonCode::DriverUnavailable
        ));
        assert!(!has_blocker(
            &decision,
            "ready-agent",
            RouteReasonCode::ExecutableMissing
        ));
    }
    let selected = fixture
        .service
        .route(&explicit("ready-agent"))
        .await
        .unwrap();
    assert_eq!(selected.selected_profile_id.as_deref(), Some("ready-agent"));
    assert!(
        selected
            .candidates
            .iter()
            .find(|candidate| candidate.profile_id == "ready-agent")
            .unwrap()
            .executable
            .is_some()
    );
    assert!(has_blocker(
        &selected,
        "named-agent",
        RouteReasonCode::DriverUnavailable
    ));

    let named = fixture
        .service
        .route(&explicit("named-agent"))
        .await
        .unwrap();
    assert_eq!(named.selected_profile_id, None);
    let candidate = named
        .candidates
        .iter()
        .find(|candidate| candidate.profile_id == "named-agent")
        .unwrap();
    assert!(candidate.executable.is_none());
    assert!(candidate.reasons.iter().any(|reason| {
        reason.code == RouteReasonCode::ExecutableMissing && reason.message.contains("install")
    }));
}

#[tokio::test]
async fn an_explicit_request_does_not_look_for_the_programs_of_profiles_it_does_not_name() {
    let fixture = Fixture::new().await;
    fixture
        .replace(CatalogDocument {
            harnesses: vec![terminal("named"), terminal("unnamed")],
            ..CatalogDocument::default()
        })
        .await;
    let mut route = fixture.route();
    route.selection = RouteSelection::Explicit {
        profile_id: "named".into(),
    };

    let decision = fixture.service.route(&route).await.unwrap();

    let candidate = |id: &str| {
        decision
            .candidates
            .iter()
            .find(|candidate| candidate.profile_id == id)
            .unwrap()
    };
    assert!(candidate("named").executable.is_some());
    assert!(candidate("unnamed").executable.is_none());
    assert!(!candidate("unnamed").eligible);
    assert!(has_blocker(
        &decision,
        "unnamed",
        RouteReasonCode::NotRequested
    ));
    assert!(!has_blocker(
        &decision,
        "unnamed",
        RouteReasonCode::ExecutableMissing
    ));
}

#[tokio::test]
async fn concurrent_catalog_replacements_are_compare_and_swap_and_survive_reopen() {
    let fixture = Fixture::new().await;
    let mut first = CatalogDocument::default();
    first.harnesses.push(terminal("first"));
    let mut second = CatalogDocument::default();
    second.harnesses.push(terminal("second"));
    let (a, b) = tokio::join!(
        fixture.service.replace(1, first),
        fixture.service.replace(1, second)
    );
    assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
    assert!(matches!(
        (&a, &b),
        (Ok(_), Err(IntegrationError::Conflict)) | (Err(IntegrationError::Conflict), Ok(_))
    ));
    let winning = a.or(b).unwrap();
    let reopened = IntegrationService::open(StateStore::open(&fixture.database).unwrap())
        .await
        .unwrap();
    let snapshot = reopened.catalog().await.unwrap();
    assert_eq!(snapshot.revision, 2);
    assert_eq!(
        snapshot.document.harnesses[0].id,
        winning.document.harnesses[0].id
    );
    let old = ResolveRequest {
        catalog_revision: 1,
        session_id: "old".into(),
        route: fixture.route(),
        resources: ResourceRequest::default(),
        priority: 0,
    };
    assert!(matches!(
        reopened.resolve(&old).await,
        Err(IntegrationError::Conflict)
    ));
    let connection = Connection::open(&fixture.database).unwrap();
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM integration_events", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 2);
    assert!(
        connection
            .execute("UPDATE integration_events SET kind='rewritten'", [])
            .is_err()
    );
}

#[tokio::test]
async fn invalid_references_and_duplicate_ids_never_replace_the_previous_catalog() {
    let fixture = Fixture::new().await;
    let mut bad = CatalogDocument::default();
    let mut profile = terminal("one");
    profile.auth_profile_id = Some("missing".into());
    bad.harnesses.push(profile);
    assert!(matches!(
        fixture.service.replace(1, bad).await,
        Err(IntegrationError::Invalid(_))
    ));
    let bad = CatalogDocument {
        harnesses: vec![terminal("same"), terminal("same")],
        ..Default::default()
    };
    assert!(fixture.service.replace(1, bad).await.is_err());
    assert_eq!(fixture.service.catalog().await.unwrap().revision, 1);
    assert!(serde_json::from_value::<AuthProfile>(json!({"id":"auth","label":"auth","kind":"external_login","password":"must-not-be-accepted"})).is_err());
    assert!(
        serde_json::from_value::<RouteRequest>(
            json!({"project_dir":"/tmp","runtime":{"harness_drivers":[]}})
        )
        .is_err()
    );
}

#[tokio::test]
async fn deterministic_rank_and_explicit_selection_never_fall_back_to_a_different_harness() {
    let fixture = Fixture::new().await;
    let mut high = terminal("disabled-high");
    high.rank = 100;
    high.enabled = false;
    fixture
        .replace(CatalogDocument {
            harnesses: vec![terminal("zulu"), terminal("alpha"), high],
            ..Default::default()
        })
        .await;
    let decision = fixture.service.route(&fixture.route()).await.unwrap();
    assert_eq!(decision.selected_profile_id.as_deref(), Some("alpha"));
    assert_eq!(decision.candidates[0].profile_id, "disabled-high");
    let mut request = fixture.route();
    request.selection = RouteSelection::Explicit {
        profile_id: "disabled-high".into(),
    };
    let decision = fixture.service.route(&request).await.unwrap();
    assert!(decision.selected_profile_id.is_none());
    assert!(matches!(
        fixture.resolve(request).await,
        Err(IntegrationError::NoEligibleHarness)
    ));
}

#[tokio::test]
async fn scope_uses_path_components_and_rejects_symlink_escape_and_replaced_roots() {
    let fixture = Fixture::new().await;
    let allowed = fixture.root.path().join("allowed");
    let sibling = fixture.root.path().join("allowed-other");
    std::fs::create_dir(&allowed).unwrap();
    std::fs::create_dir(&sibling).unwrap();
    symlink(&sibling, allowed.join("escape")).unwrap();
    let mut profile = terminal("limited");
    profile.project_roots = vec![allowed.clone()];
    fixture
        .replace(CatalogDocument {
            harnesses: vec![profile],
            ..Default::default()
        })
        .await;
    let mut request = fixture.route();
    request.project_dir = allowed.clone();
    assert!(
        fixture
            .service
            .route(&request)
            .await
            .unwrap()
            .selected_profile_id
            .is_some()
    );
    for cwd in [sibling.clone(), allowed.join("escape")] {
        request.project_dir = cwd;
        assert!(has_blocker(
            &fixture.service.route(&request).await.unwrap(),
            "limited",
            RouteReasonCode::ProjectScope
        ));
    }
    std::fs::rename(&allowed, fixture.root.path().join("old-allowed")).unwrap();
    symlink(&sibling, &allowed).unwrap();
    request.project_dir = allowed;
    assert!(has_blocker(
        &fixture.service.route(&request).await.unwrap(),
        "limited",
        RouteReasonCode::ProjectScope
    ));
}

#[tokio::test]
async fn all_associated_auth_and_environment_scopes_are_intersected() {
    let fixture = Fixture::new().await;
    let outside = TempDir::new().unwrap();
    let mut profile = terminal("limited");
    profile.environment_id = Some("env".into());
    profile.auth_profile_id = Some("auth".into());
    let mut env = local_environment("env");
    env.project_roots = vec![outside.path().to_owned()];
    let mut auth = external_login("auth");
    auth.project_roots = vec![outside.path().to_owned()];
    fixture
        .replace(CatalogDocument {
            harnesses: vec![profile],
            environments: vec![env],
            auth_profiles: vec![auth],
            ..Default::default()
        })
        .await;
    let decision = fixture.service.route(&fixture.route()).await.unwrap();
    assert_eq!(
        decision.candidates[0]
            .reasons
            .iter()
            .filter(|r| r.code == RouteReasonCode::ProjectScope)
            .count(),
        2
    );
}

#[tokio::test]
async fn installed_terminal_does_not_become_structured_chat_and_driver_registration_is_exact() {
    let fixture = Fixture::new().await;
    fixture
        .replace(CatalogDocument {
            harnesses: vec![
                terminal("shell"),
                native("claude", HarnessVendor::ClaudeCode),
                native("codex", HarnessVendor::Codex),
            ],
            ..Default::default()
        })
        .await;
    let mut request = fixture.route();
    request
        .required_capabilities
        .insert(Capability::StructuredChat);
    let decision = fixture.service.route(&request).await.unwrap();
    assert!(decision.selected_profile_id.is_none());
    assert!(has_blocker(
        &decision,
        "shell",
        RouteReasonCode::CapabilityMissing
    ));
    let mut support = native_support();
    support
        .harness_drivers
        .retain(|driver| driver.vendor != HarnessVendor::Codex);
    fixture.service.set_runtime_support(support).unwrap();
    let decision = fixture.service.route(&request).await.unwrap();
    assert_eq!(decision.selected_profile_id.as_deref(), Some("claude"));
    assert!(has_blocker(
        &decision,
        "codex",
        RouteReasonCode::DriverUnavailable
    ));
    let mut invalid = RuntimeSupport::default();
    invalid.harness_drivers[0]
        .capabilities
        .insert(Capability::StructuredChat);
    assert!(fixture.service.set_runtime_support(invalid).is_err());
}

#[tokio::test]
async fn exact_arguments_are_not_shell_expanded_and_native_drivers_do_not_discard_them() {
    let fixture = Fixture::new().await;
    let mut profile = terminal("custom");
    profile.arguments = vec![
        ArgumentTemplate::Literal {
            value: "$(touch SHOULD_NOT_EXIST) $HOME *".into(),
        },
        ArgumentTemplate::ProjectDir,
    ];
    fixture
        .replace(CatalogDocument {
            harnesses: vec![profile.clone()],
            ..Default::default()
        })
        .await;
    let resolved = fixture.resolve(fixture.route()).await.unwrap();
    assert_eq!(
        resolved.session.argv[1],
        "$(touch SHOULD_NOT_EXIST) $HOME *"
    );
    assert_eq!(
        resolved.session.argv[2],
        fixture
            .root
            .path()
            .canonicalize()
            .unwrap()
            .to_str()
            .unwrap()
    );
    assert!(!fixture.root.path().join("SHOULD_NOT_EXIST").exists());
    profile.vendor = HarnessVendor::ClaudeCode;
    profile.protocol = HarnessProtocol::JsonLines;
    fixture
        .replace(CatalogDocument {
            harnesses: vec![profile],
            ..Default::default()
        })
        .await;
    fixture
        .service
        .set_runtime_support(native_support())
        .unwrap();
    assert!(has_blocker(
        &fixture.service.route(&fixture.route()).await.unwrap(),
        "custom",
        RouteReasonCode::DriverUnavailable
    ));
}

#[tokio::test]
async fn credential_references_are_never_read_into_catalog_events_routes_or_driver_configuration() {
    let fixture = Fixture::new().await;
    let secret = &["sk", "THIS-VALUE-MUST-STAY-IN-THE-PRIVATE-FILE"].join("-");
    let path = fixture.root.path().join("auth.secret");
    write_private(&path, secret);
    let mut profile = native("codex", HarnessVendor::Codex);
    profile.auth_profile_id = Some("auth".into());
    profile.environment_id = Some("env".into());
    let auth = AuthProfile {
        id: "auth".into(),
        label: "API credential".into(),
        enabled: true,
        kind: AuthKind::Environment,
        readiness: AuthReadiness::DeclaredReady,
        credential: Some(SecretReference::File { path: path.clone() }),
        environment_variable: Some("OPENAI_API_KEY".into()),
        login_url: None,
        project_roots: Vec::new(),
    };
    let mut env = local_environment("env");
    env.set.insert(
        "LANG".into(),
        EnvironmentValue::Literal {
            value: "C.UTF-8".into(),
        },
    );
    fixture
        .replace(CatalogDocument {
            harnesses: vec![profile],
            auth_profiles: vec![auth],
            environments: vec![env],
            ..Default::default()
        })
        .await;
    fixture
        .service
        .set_runtime_support(native_support())
        .unwrap();
    let resolved = fixture.resolve(fixture.route()).await.unwrap();
    let chat = resolved
        .to_chat_request("chat".into(), None, None, HarnessOptions::default())
        .unwrap();
    assert_eq!(
        chat.environment.secret_files.get("OPENAI_API_KEY"),
        Some(&path)
    );
    assert_eq!(
        chat.environment.set.get("LANG").map(String::as_str),
        Some("C.UTF-8")
    );
    assert!(!serde_json::to_string(&chat).unwrap().contains(secret));
    assert!(!serde_json::to_string(&resolved).unwrap().contains(secret));
    assert!(
        !serde_json::to_string(&fixture.service.export().await.unwrap())
            .unwrap()
            .contains(secret)
    );
    let connection = Connection::open(&fixture.database).unwrap();
    let stored: String = connection
        .query_row("SELECT document FROM integration_catalog", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(!stored.contains(secret));
    let event: String = connection
        .query_row(
            "SELECT group_concat(kind,'|') FROM integration_events",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!event.contains(secret));
    assert!(!resolved.session.argv.iter().any(|arg| arg.contains(secret)));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(has_blocker(
        &fixture.service.route(&fixture.route()).await.unwrap(),
        "codex",
        RouteReasonCode::CredentialUnavailable
    ));
}

#[tokio::test]
async fn public_configuration_rejects_obvious_credentials_without_echoing_values() {
    let fixture = Fixture::new().await;
    let secret = &["sk", "private-not-for-public-catalog"].join("-");
    let mut env = local_environment("env");
    env.set.insert(
        "OPENAI_API_KEY".into(),
        EnvironmentValue::Literal {
            value: secret.into(),
        },
    );
    let error = fixture
        .service
        .replace(
            1,
            CatalogDocument {
                environments: vec![env],
                ..Default::default()
            },
        )
        .await
        .unwrap_err();
    assert!(!error.to_string().contains(secret));
    let mut profile = terminal("shell");
    profile.arguments.push(ArgumentTemplate::Literal {
        value: format!("--token={secret}"),
    });
    assert!(
        fixture
            .service
            .replace(
                1,
                CatalogDocument {
                    harnesses: vec![profile],
                    ..Default::default()
                }
            )
            .await
            .is_err()
    );
    let mut env = local_environment("env");
    env.set.insert(
        "LANG".into(),
        EnvironmentValue::Literal {
            value: secret.into(),
        },
    );
    assert!(
        fixture
            .service
            .replace(
                1,
                CatalogDocument {
                    environments: vec![env],
                    ..Default::default()
                }
            )
            .await
            .is_err()
    );
    assert_eq!(fixture.service.catalog().await.unwrap().revision, 1);
}

#[tokio::test]
async fn environment_references_preserve_sources_and_are_never_silently_ignored_by_terminal_dispatch()
 {
    let fixture = Fixture::new().await;
    fixture
        .service
        .set_runtime_support(native_support())
        .unwrap();
    let mut env = local_environment("env");
    env.mode = EnvironmentMode::Allowlist;
    env.inherit = vec!["HOME".into(), "PATH".into()];
    env.set.insert(
        "PROVIDER_TOKEN".into(),
        EnvironmentValue::Secret {
            reference: SecretReference::Environment {
                name: "PRIVATE_SOURCE_TOKEN".into(),
            },
        },
    );
    let mut profile = native("native", HarnessVendor::Pi);
    profile.environment_id = Some("env".into());
    let mut shell = terminal("shell");
    shell.environment_id = Some("env".into());
    fixture
        .replace(CatalogDocument {
            harnesses: vec![profile, shell],
            environments: vec![env],
            ..Default::default()
        })
        .await;
    let decision = fixture.service.route(&fixture.route()).await.unwrap();
    assert!(has_blocker(
        &decision,
        "shell",
        RouteReasonCode::EnvironmentUnavailable
    ));
    let resolved = fixture.resolve(fixture.route()).await.unwrap();
    let chat = resolved
        .to_chat_request("chat".into(), None, None, HarnessOptions::default())
        .unwrap();
    assert_eq!(
        chat.environment
            .secret_environment
            .get("PROVIDER_TOKEN")
            .map(String::as_str),
        Some("PRIVATE_SOURCE_TOKEN")
    );
    assert_eq!(
        chat.environment.mode,
        goblins_core::harness::EnvironmentMode::Allowlist
    );
    assert!(resolved.to_terminal_request().is_err());
}

#[tokio::test]
async fn external_login_removes_competing_provider_api_credentials_and_rejects_explicit_conflicts()
{
    let fixture = Fixture::new().await;
    fixture
        .service
        .set_runtime_support(native_support())
        .unwrap();
    let mut profile = native("codex", HarnessVendor::Codex);
    profile.auth_profile_id = Some("login".into());
    profile.environment_id = Some("env".into());
    let mut document = CatalogDocument {
        harnesses: vec![profile],
        auth_profiles: vec![external_login("login")],
        environments: vec![local_environment("env")],
        ..Default::default()
    };
    fixture.replace(document.clone()).await;
    let chat = fixture
        .resolve(fixture.route())
        .await
        .unwrap()
        .to_chat_request("chat".into(), None, None, HarnessOptions::default())
        .unwrap();
    assert_eq!(
        chat.environment.unset,
        vec!["CODEX_API_KEY", "OPENAI_API_KEY"]
    );
    document.environments[0].set.insert(
        "OPENAI_API_KEY".into(),
        EnvironmentValue::Secret {
            reference: SecretReference::Environment {
                name: "OTHER_API_KEY".into(),
            },
        },
    );
    fixture.replace(document).await;
    assert!(has_blocker(
        &fixture.service.route(&fixture.route()).await.unwrap(),
        "codex",
        RouteReasonCode::EnvironmentUnavailable
    ));
}

#[tokio::test]
async fn mcp_registry_requires_transport_and_explicit_tool_access_and_browser_control_requires_real_support()
 {
    let fixture = Fixture::new().await;
    let mut profile = native("claude", HarnessVendor::ClaudeCode);
    profile.mcp_server_ids = vec!["browser".into()];
    let browser = BrowserProfile {
        id: "preview".into(),
        label: "Preview".into(),
        enabled: true,
        kind: BrowserKind::Controlled,
        url: "http://localhost:3000/".into(),
        control_protocol: Some(BrowserControlProtocol::Mcp),
        mcp_server_id: Some("browser".into()),
        auth_profile_id: None,
        project_roots: Vec::new(),
    };
    let mut document = CatalogDocument {
        harnesses: vec![profile],
        mcp_servers: vec![server("browser")],
        browsers: vec![browser],
        ..Default::default()
    };
    fixture.replace(document.clone()).await;
    fixture
        .service
        .set_runtime_support(native_support())
        .unwrap();
    let mut request = fixture.route();
    request.browser_profile_id = Some("preview".into());
    let decision = fixture.service.route(&request).await.unwrap();
    assert!(has_blocker(
        &decision,
        "claude",
        RouteReasonCode::McpUnavailable
    ));
    assert!(has_blocker(
        &decision,
        "claude",
        RouteReasonCode::BrowserUnavailable
    ));
    let mut support = native_support();
    support.mcp_transports.insert(McpTransportKind::Stdio);
    support.browser_controls.insert(BrowserControlProtocol::Mcp);
    fixture.service.set_runtime_support(support).unwrap();
    let resolved = fixture.resolve(request.clone()).await.unwrap();
    assert_eq!(resolved.mcp_servers[0].id, "browser");
    assert!(resolved.mcp_servers[0].approval_required);
    assert!(
        resolved
            .to_chat_request("chat".into(), None, None, HarnessOptions::default())
            .is_err()
    );
    let options = HarnessOptions {
        mcp_bridge: Some(McpBridgeConfig {
            command: "/bin/sh".into(),
            args: vec![],
        }),
        ..Default::default()
    };
    assert!(
        resolved
            .to_chat_request("chat".into(), None, None, options)
            .is_ok()
    );
    document.mcp_servers[0].allowed_tools.clear();
    fixture.replace(document).await;
    assert!(has_blocker(
        &fixture.service.route(&request).await.unwrap(),
        "claude",
        RouteReasonCode::McpUnavailable
    ));
}

#[tokio::test]
async fn unrequested_servers_are_not_attached_and_preview_urls_do_not_grant_browser_control() {
    let fixture = Fixture::new().await;
    fixture
        .service
        .set_runtime_support(native_support())
        .unwrap();
    let mut profile = native("native", HarnessVendor::Pi);
    profile.mcp_server_ids = vec!["configured".into()];
    let browser = BrowserProfile {
        id: "web".into(),
        label: "Website".into(),
        enabled: true,
        kind: BrowserKind::ExternalUrl,
        url: "https://example.com/".into(),
        control_protocol: None,
        mcp_server_id: None,
        auth_profile_id: None,
        project_roots: Vec::new(),
    };
    fixture
        .replace(CatalogDocument {
            harnesses: vec![profile],
            mcp_servers: vec![server("configured")],
            browsers: vec![browser],
            ..Default::default()
        })
        .await;
    let resolved = fixture.resolve(fixture.route()).await.unwrap();
    assert!(resolved.mcp_servers.is_empty());
    let mut request = fixture.route();
    request.browser_profile_id = Some("web".into());
    request
        .required_capabilities
        .insert(Capability::BrowserControl);
    assert!(has_blocker(
        &fixture.service.route(&request).await.unwrap(),
        "native",
        RouteReasonCode::BrowserUnavailable
    ));
}

#[test]
fn endpoint_urls_are_http_only_and_cannot_embed_credentials_or_dynamic_auth_query_strings() {
    assert_eq!(
        safe_http_url("https://example.com").unwrap(),
        "https://example.com/"
    );
    assert_eq!(
        safe_http_url("http://[::1]:3000/path").unwrap(),
        "http://[::1]:3000/path"
    );
    for input in [
        "https://user:secret@example.com/",
        "https://user%40mail@example.com/",
        "https://example.com/?token=secret",
        "https://example.com/#secret",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://example.com\\@other.example/",
        " https://example.com/",
        "https://example.com/\n",
    ] {
        let error = safe_http_url(input).unwrap_err();
        assert!(!error.to_string().contains("secret"));
    }
}

#[tokio::test]
async fn browser_selection_cannot_bypass_harness_tool_allowlists_or_server_project_scope() {
    let fixture = Fixture::new().await;
    let outside = TempDir::new().unwrap();
    let mut support = native_support();
    support.mcp_transports.insert(McpTransportKind::Stdio);
    support.browser_controls.insert(BrowserControlProtocol::Mcp);
    fixture.service.set_runtime_support(support).unwrap();
    let mut mcp = server("browser");
    mcp.project_roots = vec![outside.path().to_owned()];
    let browser = BrowserProfile {
        id: "browser".into(),
        label: "Browser".into(),
        enabled: true,
        kind: BrowserKind::Controlled,
        url: "http://localhost:3000/".into(),
        control_protocol: Some(BrowserControlProtocol::Mcp),
        mcp_server_id: Some("browser".into()),
        auth_profile_id: None,
        project_roots: Vec::new(),
    };
    fixture
        .replace(CatalogDocument {
            harnesses: vec![native("native", HarnessVendor::ClaudeCode)],
            mcp_servers: vec![mcp],
            browsers: vec![browser],
            ..Default::default()
        })
        .await;
    let mut request = fixture.route();
    request.browser_profile_id = Some("browser".into());
    let decision = fixture.service.route(&request).await.unwrap();
    assert!(decision.selected_profile_id.is_none());
    assert!(has_blocker(
        &decision,
        "native",
        RouteReasonCode::McpUnavailable
    ));
    assert!(has_blocker(
        &decision,
        "native",
        RouteReasonCode::ProjectScope
    ));
}

#[tokio::test]
async fn explicit_target_never_falls_back_to_local() {
    let fixture = Fixture::new().await;
    let mut catalog = CatalogDocument::default();
    catalog.harnesses.push(terminal("shell"));
    fixture.replace(catalog).await;
    for target in [
        ExecutionTarget::Local,
        ExecutionTarget::Auto,
        ExecutionTarget::Remote,
        ExecutionTarget::Cloud,
    ] {
        let mut route = fixture.route();
        route.execution_target = target;
        let decision = fixture.service.route(&route).await.unwrap();
        assert_eq!(
            decision.selected_profile_id.is_some(),
            matches!(target, ExecutionTarget::Auto | ExecutionTarget::Local)
        );
    }
}

#[tokio::test]
async fn owner_task_lanes_can_select_acp_without_enabling_unconfigured_auto_chat() {
    use goblins_core::delivery_policy::DispatchPolicy;

    let fixture = Fixture::new().await;
    let mut adapter = native("approved-acp", HarnessVendor::Custom);
    adapter.protocol = HarnessProtocol::Acp;
    adapter.capabilities.remove(&Capability::BrowserControl);
    adapter.auth_profile_id = Some("ready".into());
    let mut unrelated = adapter.clone();
    unrelated.id = "unrelated-acp".into();
    unrelated.rank = 10;
    let mut disabled = adapter.clone();
    disabled.id = "disabled-acp".into();
    disabled.enabled = false;
    let mut support = native_support();
    support.harness_drivers.push(DriverSupport {
        vendor: HarnessVendor::Custom,
        protocol: HarnessProtocol::Acp,
        capabilities: adapter.capabilities.clone(),
    });
    fixture.service.set_runtime_support(support).unwrap();
    fixture
        .replace(CatalogDocument {
            harnesses: vec![adapter, unrelated, disabled],
            auth_profiles: vec![external_login("ready")],
            ..Default::default()
        })
        .await;

    let policy: DispatchPolicy = serde_json::from_value(json!({
        "default_lane": "build",
        "escalation_lane": "build",
        "review_lane": "build",
        "lanes": {
            "build": {
                "profile_id": "approved-acp",
                "alternate_profiles": ["disabled-acp"],
                "model": "chosen",
                "effort": "high"
            }
        }
    }))
    .unwrap();
    policy.validate().unwrap();
    let order = vec!["build".to_owned()];
    let approved = policy.approved_profiles(&order).unwrap();
    let mut route = fixture.route();
    route.required_capabilities = BTreeSet::from([Capability::Coding, Capability::StructuredChat]);
    let ordinary = fixture.service.route(&route).await.unwrap();
    assert!(ordinary.selected_profile_id.is_none());
    let decision = fixture
        .service
        .route_for_policy(&route, &approved)
        .await
        .unwrap();
    assert!(has_blocker(
        &decision,
        "unrelated-acp",
        RouteReasonCode::DriverUnavailable
    ));
    assert!(has_blocker(
        &decision,
        "disabled-acp",
        RouteReasonCode::Disabled
    ));
    let choice = policy.choose(&order, &decision.candidates, 0, &[]).unwrap();
    assert_eq!(choice.profile_id, "approved-acp");
    assert_eq!(choice.model, "chosen");
    assert!(choice.effort.is_some());

    // Resolve again through the ordinary catalog with explicit selection.
    route.selection = RouteSelection::Explicit {
        profile_id: choice.profile_id,
    };
    assert_eq!(
        fixture.resolve(route).await.unwrap().harness.protocol,
        HarnessProtocol::Acp
    );
}

#[tokio::test]
async fn acp_readiness_supports_explicit_scoped_credentials_without_launching_adapter() {
    let fixture = Fixture::new().await;
    let secret = "test-only-private-acp-credential";
    let path = fixture.root.path().join("acp.secret");
    write_private(&path, secret);
    let mut profile = native("custom-acp", HarnessVendor::Custom);
    profile.protocol = HarnessProtocol::Acp;
    profile.auth_profile_id = Some("acp-auth".into());
    profile.environment_id = Some("acp-env".into());
    profile.arguments = vec![ArgumentTemplate::Literal {
        value: "--acp".into(),
    }];
    let mut support = native_support();
    support.harness_drivers.push(DriverSupport {
        vendor: HarnessVendor::Custom,
        protocol: HarnessProtocol::Acp,
        capabilities: profile.capabilities.clone(),
    });
    fixture.service.set_runtime_support(support).unwrap();
    let auth = AuthProfile {
        id: "acp-auth".into(),
        label: "Explicit credential".into(),
        enabled: true,
        kind: AuthKind::Environment,
        readiness: AuthReadiness::DeclaredReady,
        credential: Some(SecretReference::File { path: path.clone() }),
        environment_variable: Some("TEST_ACP_TOKEN".into()),
        login_url: None,
        project_roots: Vec::new(),
    };
    let mut env = local_environment("acp-env");
    env.mode = EnvironmentMode::Allowlist;
    env.inherit = vec!["PATH".into()];
    let mut document = CatalogDocument {
        harnesses: vec![profile],
        auth_profiles: vec![auth],
        environments: vec![env],
        ..Default::default()
    };
    let snapshot = fixture.replace(document.clone()).await;
    let profiles = diagnose_acp_profiles(&snapshot, fixture.root.path().to_owned()).unwrap();
    assert_eq!(profiles.len(), 1);
    assert!(profiles[0].eligible);
    assert!(!serde_json::to_string(&profiles).unwrap().contains(secret));
    let mut route = fixture.route();
    route
        .required_capabilities
        .insert(Capability::StructuredChat);
    assert!(
        fixture
            .service
            .route(&route)
            .await
            .unwrap()
            .selected_profile_id
            .is_none()
    );
    route.selection = RouteSelection::Explicit {
        profile_id: "custom-acp".into(),
    };
    let resolved = fixture.resolve(route).await.unwrap();
    let chat = resolved
        .to_chat_request("chat".into(), None, None, HarnessOptions::default())
        .unwrap();
    assert_eq!(chat.options.acp_arguments, vec!["--acp"]);
    assert_eq!(
        chat.environment.secret_files.get("TEST_ACP_TOKEN"),
        Some(&path)
    );
    assert!(!serde_json::to_string(&chat).unwrap().contains(secret));

    document.auth_profiles[0].readiness = AuthReadiness::NeedsLogin;
    let snapshot = fixture.replace(document).await;
    let profiles = diagnose_acp_profiles(&snapshot, fixture.root.path().to_owned()).unwrap();
    assert!(!profiles[0].eligible);
    assert!(profiles[0].reasons.iter().any(|reason| {
        reason.code == RouteReasonCode::AuthNeedsLogin && reason.severity == ReasonSeverity::Blocker
    }));
}
