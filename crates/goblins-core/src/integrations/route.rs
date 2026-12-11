use super::{ExecutionProvider, HarnessProvider, LocalHerdrProvider, types::*, validate};
use crate::{controller::executable_path, session::SessionStartRequest};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

fn reason(
    reasons: &mut Vec<RouteReason>,
    code: RouteReasonCode,
    severity: ReasonSeverity,
    message: impl Into<String>,
) {
    reasons.push(RouteReason {
        code,
        severity,
        message: message.into(),
    });
}

fn block(reasons: &mut Vec<RouteReason>, code: RouteReasonCode, message: impl Into<String>) {
    reason(reasons, code, ReasonSeverity::Blocker, message);
}

fn in_scope(cwd: &Path, roots: &[PathBuf]) -> bool {
    // Roots are canonicalized once, when their configuration is accepted. Do
    // not re-resolve a subsequently replaced root symlink to a different tree.
    roots.is_empty() || roots.iter().any(|root| cwd.starts_with(root))
}

fn check_scope(cwd: &Path, roots: &[PathBuf], label: &str, reasons: &mut Vec<RouteReason>) {
    if !in_scope(cwd, roots) {
        block(
            reasons,
            RouteReasonCode::ProjectScope,
            format!("{label} does not permit this project directory"),
        );
    }
}

fn project_dir(request: &RouteRequest) -> Result<PathBuf> {
    if !request.project_dir.is_absolute() || request.project_dir.to_str().is_none() {
        return Err(IntegrationError::Invalid(
            "routing requires an absolute UTF-8 project directory".into(),
        ));
    }
    let cwd = request
        .project_dir
        .canonicalize()
        .map_err(|_| IntegrationError::Invalid("project directory could not be resolved".into()))?;
    if !cwd.is_dir() || cwd.to_str().is_none() {
        return Err(IntegrationError::Invalid(
            "project directory must be an existing UTF-8 directory".into(),
        ));
    }
    Ok(cwd)
}

fn native_driver(profile: &HarnessProfile) -> bool {
    profile.protocol == HarnessProtocol::JsonLines && profile.vendor != HarnessVendor::Custom
}

// ACP runs in the same typed child wrapper as native structured drivers.
// Environment admission must reflect that without applying native argv rules.
fn child_environment_driver(profile: &HarnessProfile) -> bool {
    native_driver(profile) || profile.protocol == HarnessProtocol::Acp
}

pub(super) fn environment_has_changes(environment: &EnvironmentProfile) -> bool {
    environment.mode != EnvironmentMode::InheritCore
        || !environment.inherit.is_empty()
        || !environment.set.is_empty()
        || !environment.unset.is_empty()
}

fn credential(
    reference: &SecretReference,
    runtime: &RuntimeSupport,
    reasons: &mut Vec<RouteReason>,
) {
    match reference {
        SecretReference::File { path } => {
            if !runtime.secret_files {
                block(
                    reasons,
                    RouteReasonCode::CredentialUnavailable,
                    "the selected runtime cannot resolve private credential files",
                );
                return;
            }
            let available = std::fs::symlink_metadata(path).is_ok_and(|metadata| {
                if !metadata.is_file()
                    || metadata.file_type().is_symlink()
                    || metadata.len() == 0
                    || metadata.len() > 64 * 1024
                {
                    return false;
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::MetadataExt;
                    metadata.mode() & 0o077 == 0 && metadata.uid() == unsafe { libc::geteuid() }
                }
                #[cfg(not(unix))]
                {
                    false
                }
            });
            if !available {
                block(
                    reasons,
                    RouteReasonCode::CredentialUnavailable,
                    "the referenced credential file is missing, empty, oversized, a symlink, or not owner-only",
                );
            }
        }
        SecretReference::Environment { .. } => {
            if !runtime.inherited_secret_variables {
                block(
                    reasons,
                    RouteReasonCode::CredentialUnavailable,
                    "the selected runtime cannot resolve inherited credential references",
                );
            } else {
                reason(
                    reasons,
                    RouteReasonCode::CredentialUnavailable,
                    ReasonSeverity::Warning,
                    "the referenced credential variable is resolved in the execution environment; routing does not read its value or prove it exists there",
                );
            }
        }
    }
}

#[derive(Clone, Copy)]
enum AuthTarget {
    Terminal,
    Native,
    McpStdio,
    McpHttp,
    Browser,
}

fn auth(
    profile: Option<&AuthProfile>,
    cwd: &Path,
    runtime: &RuntimeSupport,
    target: AuthTarget,
    reasons: &mut Vec<RouteReason>,
) {
    let Some(profile) = profile else {
        return;
    };
    if !profile.enabled {
        block(
            reasons,
            RouteReasonCode::Disabled,
            "the authentication profile is disabled",
        );
    }
    check_scope(
        cwd,
        &profile.project_roots,
        "The authentication profile",
        reasons,
    );
    match profile.readiness {
        AuthReadiness::Unchecked => block(
            reasons,
            RouteReasonCode::AuthUnchecked,
            "authentication has not been prepared; finish the provider login or configure a credential reference and declare it ready",
        ),
        AuthReadiness::NeedsLogin => block(
            reasons,
            RouteReasonCode::AuthNeedsLogin,
            "the authentication profile requires login before execution",
        ),
        AuthReadiness::DeclaredReady => reason(
            reasons,
            RouteReasonCode::AuthDeclared,
            ReasonSeverity::Warning,
            "authentication readiness is an operator declaration; routing does not perform or verify a provider login",
        ),
    }
    let supported = match target {
        AuthTarget::Terminal => profile.kind == AuthKind::ExternalLogin,
        AuthTarget::Native | AuthTarget::McpStdio => matches!(
            profile.kind,
            AuthKind::ExternalLogin | AuthKind::Environment
        ),
        AuthTarget::McpHttp => profile.kind == AuthKind::BearerToken,
        AuthTarget::Browser => false,
    };
    if !supported {
        block(
            reasons,
            RouteReasonCode::CredentialUnavailable,
            "this authentication method is not supported by the selected transport; configure credentials on the endpoint or native child that actually uses them",
        );
    }
    if matches!(target, AuthTarget::Native)
        && profile.kind == AuthKind::Environment
        && !runtime.environment_profiles
    {
        block(
            reasons,
            RouteReasonCode::EnvironmentUnavailable,
            "native child environment injection is not registered",
        );
    }
    if let Some(reference) = &profile.credential {
        credential(reference, runtime, reasons);
    }
}

fn environment(
    profile: Option<&EnvironmentProfile>,
    cwd: &Path,
    runtime: &RuntimeSupport,
    can_apply: bool,
    reasons: &mut Vec<RouteReason>,
) {
    let Some(profile) = profile else {
        return;
    };
    if !profile.enabled {
        block(
            reasons,
            RouteReasonCode::Disabled,
            "the environment profile is disabled",
        );
    }
    check_scope(
        cwd,
        &profile.project_roots,
        "The environment profile",
        reasons,
    );
    if !LocalHerdrProvider.accepts_backend(profile.backend) {
        block(
            reasons,
            RouteReasonCode::EnvironmentUnavailable,
            format!(
                "no execution dispatcher is registered for {:?}",
                profile.backend
            ),
        );
    }
    if environment_has_changes(profile) && (!runtime.environment_profiles || !can_apply) {
        block(
            reasons,
            RouteReasonCode::EnvironmentUnavailable,
            "the selected driver cannot apply this child environment profile",
        );
    }
    for value in profile.set.values() {
        if let EnvironmentValue::Secret { reference } = value {
            credential(reference, runtime, reasons);
        }
    }
}

fn find_auth<'a>(document: &'a CatalogDocument, id: &Option<String>) -> Option<&'a AuthProfile> {
    id.as_ref().and_then(|id| {
        document
            .auth_profiles
            .iter()
            .find(|profile| profile.id == *id)
    })
}

fn find_environment<'a>(
    document: &'a CatalogDocument,
    id: &Option<String>,
) -> Option<&'a EnvironmentProfile> {
    id.as_ref().and_then(|id| {
        document
            .environments
            .iter()
            .find(|profile| profile.id == *id)
    })
}

fn mcp(
    server: &McpServerDefinition,
    snapshot: &CatalogSnapshot,
    cwd: &Path,
    reasons: &mut Vec<RouteReason>,
) {
    if !server.enabled {
        block(
            reasons,
            RouteReasonCode::Disabled,
            "a required MCP server is disabled",
        );
    }
    check_scope(cwd, &server.project_roots, "A required MCP server", reasons);
    if server.allowed_tools.is_empty() {
        block(
            reasons,
            RouteReasonCode::McpUnavailable,
            "a required MCP server has no explicitly allowed tools",
        );
    }
    let kind = match server.transport {
        McpTransport::Stdio { .. } => McpTransportKind::Stdio,
        McpTransport::Http { .. } => McpTransportKind::Http,
    };
    if !snapshot.runtime.mcp_transports.contains(&kind) {
        block(
            reasons,
            RouteReasonCode::McpUnavailable,
            "the required MCP transport is not registered; a catalog entry alone does not connect a server",
        );
    }
    let env = find_environment(&snapshot.document, &server.environment_id);
    let auth_profile = find_auth(&snapshot.document, &server.auth_profile_id);
    match &server.transport {
        McpTransport::Stdio { executable, .. } => {
            if executable_path(executable, cwd).is_err() {
                block(
                    reasons,
                    RouteReasonCode::McpUnavailable,
                    "a required MCP stdio executable is missing or is not executable",
                );
            }
            environment(env, cwd, &snapshot.runtime, true, reasons);
            auth(
                auth_profile,
                cwd,
                &snapshot.runtime,
                AuthTarget::McpStdio,
                reasons,
            );
        }
        McpTransport::Http { .. } => {
            if env.is_some() {
                block(
                    reasons,
                    RouteReasonCode::EnvironmentUnavailable,
                    "HTTP MCP does not apply process environment profiles",
                );
            }
            auth(
                auth_profile,
                cwd,
                &snapshot.runtime,
                AuthTarget::McpHttp,
                reasons,
            );
        }
    }
}

fn selected_browser<'a>(
    document: &'a CatalogDocument,
    profile: &HarnessProfile,
    request: &RouteRequest,
) -> Option<&'a BrowserProfile> {
    request
        .browser_profile_id
        .as_ref()
        .or(profile.browser_profile_id.as_ref())
        .and_then(|id| document.browsers.iter().find(|browser| browser.id == *id))
}

fn requested_servers(request: &RouteRequest, browser: Option<&BrowserProfile>) -> BTreeSet<String> {
    let mut requested = request
        .required_mcp_server_ids
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();
    if browser.is_some_and(|browser| {
        browser.kind == BrowserKind::Controlled
            && browser.control_protocol == Some(BrowserControlProtocol::Mcp)
    }) && let Some(id) = browser.and_then(|browser| browser.mcp_server_id.as_ref())
    {
        requested.insert(id.clone());
    }
    // The configured list is an allowlist. Unrequested servers never launch
    // merely because they were associated with this profile.
    requested
}

fn browser(
    profile: &BrowserProfile,
    snapshot: &CatalogSnapshot,
    cwd: &Path,
    reasons: &mut Vec<RouteReason>,
) {
    if !profile.enabled {
        block(
            reasons,
            RouteReasonCode::Disabled,
            "the selected browser profile is disabled",
        );
    }
    check_scope(cwd, &profile.project_roots, "The browser profile", reasons);
    if profile.kind != BrowserKind::Controlled {
        return;
    }
    if profile
        .control_protocol
        .is_none_or(|protocol| !snapshot.runtime.browser_controls.contains(&protocol))
    {
        block(
            reasons,
            RouteReasonCode::BrowserUnavailable,
            "this browser control protocol has no registered implementation; an endpoint URL alone does not grant browser control",
        );
    }
    if profile.auth_profile_id.is_some() {
        auth(
            find_auth(&snapshot.document, &profile.auth_profile_id),
            cwd,
            &snapshot.runtime,
            AuthTarget::Browser,
            reasons,
        );
    }
}

fn candidate(
    snapshot: &CatalogSnapshot,
    profile: &HarnessProfile,
    request: &RouteRequest,
    cwd: &Path,
    policy_profiles: &BTreeSet<String>,
) -> RouteCandidate {
    let mut reasons = Vec::new();
    if !profile.enabled {
        block(
            &mut reasons,
            RouteReasonCode::Disabled,
            "the harness profile is disabled",
        );
    }
    check_scope(
        cwd,
        &profile.project_roots,
        "The harness profile",
        &mut reasons,
    );
    // An agent installed from the registry is chosen like any other profile
    // once a probe found it ready: its program is an absolute path, so
    // looking at it scans nothing. A hand-added ACP adapter runs only when the
    // request names it or an owner lane approves it, and one this request
    // cannot choose is not looked for: a PATH miss scans every directory, and
    // every decision would pay it for every adapter.
    let installed_agent =
        profile.protocol == HarnessProtocol::Acp && snapshot.agents.contains_key(&profile.id);
    let named_elsewhere = matches!(
        &request.selection,
        RouteSelection::Explicit { profile_id } if *profile_id != profile.id
    );
    let acp_unselected = profile.protocol == HarnessProtocol::Acp
        && !installed_agent
        && match &request.selection {
            RouteSelection::Auto => !policy_profiles.contains(&profile.id),
            RouteSelection::Explicit { .. } => named_elsewhere,
        };
    // An ACP agent runs from the absolute path its install recorded. A bare
    // name is never looked up, so no program on PATH can stand in for one.
    let acp_uninstalled =
        profile.protocol == HarnessProtocol::Acp && !profile.executable.is_absolute();
    // An agent installed from the registry gets work only after a probe of it
    // passed. Its readiness is the probe's finding, never a declaration.
    let acp_not_ready = snapshot.agents.get(&profile.id).filter(|agent| {
        profile.protocol == HarnessProtocol::Acp
            && !(agent.ready && agent.program.as_deref() == Some(profile.executable.as_path()))
    });
    let executable =
        if named_elsewhere || acp_unselected || acp_uninstalled || acp_not_ready.is_some() {
            None
        } else {
            executable_path(&profile.executable, cwd)
                .ok()
                .filter(|path| path.to_str().is_some())
        };
    if acp_unselected {
        block(
            &mut reasons,
            RouteReasonCode::DriverUnavailable,
            "ACP requires an explicit adapter profile or an owner-configured task lane",
        );
    } else if acp_uninstalled {
        block(
            &mut reasons,
            RouteReasonCode::ExecutableMissing,
            "this ACP agent has no installed program; install it from the registry",
        );
    } else if let Some(agent) = acp_not_ready {
        block(
            &mut reasons,
            RouteReasonCode::AgentNotReady,
            if agent.ready {
                "the catalog names a program other than the one a probe passed".to_owned()
            } else {
                agent.reason.clone()
            },
        );
    } else if named_elsewhere {
        block(
            &mut reasons,
            RouteReasonCode::NotRequested,
            "the request names another harness profile, so this profile's program is not looked for",
        );
    } else if executable.is_none() {
        block(
            &mut reasons,
            RouteReasonCode::ExecutableMissing,
            "the configured program is missing, not executable, or has a non-UTF-8 resolved path",
        );
    }
    let driver = snapshot
        .runtime
        .harness_drivers
        .iter()
        .find(|driver| driver.accepts(profile));
    if driver.is_none() {
        block(
            &mut reasons,
            RouteReasonCode::DriverUnavailable,
            "this vendor and protocol have no registered runtime driver",
        );
    }
    let pi_rpc =
        profile.vendor == HarnessVendor::Pi && profile.protocol == HarnessProtocol::JsonRpc;
    if pi_rpc && matches!(request.selection, RouteSelection::Auto) {
        block(
            &mut reasons,
            RouteReasonCode::DriverUnavailable,
            "Select a Pi RPC profile explicitly to enable live steering",
        );
    }
    if (native_driver(profile) || pi_rpc) && !profile.arguments.is_empty() {
        block(
            &mut reasons,
            RouteReasonCode::DriverUnavailable,
            "native structured drivers use typed options; arbitrary exact argument templates cannot be silently replaced by native framing flags",
        );
    }
    let effective_capabilities = driver
        .map(|driver| {
            profile
                .capabilities
                .intersection(&driver.capabilities)
                .copied()
                .collect()
        })
        .unwrap_or_default();
    let env = find_environment(&snapshot.document, &profile.environment_id);
    let backend = env.map_or(EnvironmentBackend::LocalHerdr, |environment| {
        environment.backend
    });
    if request.execution_target != ExecutionTarget::Auto
        && request.execution_target != backend.target()
    {
        block(
            &mut reasons,
            RouteReasonCode::EnvironmentUnavailable,
            format!(
                "requested {:?} execution, profile targets {:?}",
                request.execution_target,
                backend.target()
            ),
        );
    }
    environment(
        env,
        cwd,
        &snapshot.runtime,
        child_environment_driver(profile),
        &mut reasons,
    );
    let auth_profile = find_auth(&snapshot.document, &profile.auth_profile_id);
    auth(
        auth_profile,
        cwd,
        &snapshot.runtime,
        if child_environment_driver(profile) {
            AuthTarget::Native
        } else {
            AuthTarget::Terminal
        },
        &mut reasons,
    );
    if let (Some(environment), Some(auth)) = (env, auth_profile) {
        if let Some(key) = &auth.environment_variable
            && (environment.set.contains_key(key)
                || environment.unset.contains(key)
                || environment.inherit.contains(key))
        {
            block(
                &mut reasons,
                RouteReasonCode::EnvironmentUnavailable,
                "the environment and authentication profiles conflict over the same child variable",
            );
        }
        if auth.kind == AuthKind::ExternalLogin && child_environment_driver(profile) {
            for key in super::dispatch::competing_api_keys(profile.vendor) {
                if environment.set.contains_key(*key)
                    || environment.inherit.iter().any(|value| value == key)
                {
                    block(
                        &mut reasons,
                        RouteReasonCode::EnvironmentUnavailable,
                        "an external-login profile conflicts with explicitly configured API-key authentication",
                    );
                    break;
                }
            }
        }
    }
    let browser_profile = selected_browser(&snapshot.document, profile, request);
    if let Some(browser_profile) = browser_profile {
        browser(browser_profile, snapshot, cwd, &mut reasons);
    }
    let required_servers = requested_servers(request, browser_profile);
    for id in &required_servers {
        if !profile.mcp_server_ids.contains(id) {
            block(
                &mut reasons,
                RouteReasonCode::McpUnavailable,
                format!("MCP server {id} is not allowed by this harness profile"),
            );
        }
        if let Some(server) = snapshot
            .document
            .mcp_servers
            .iter()
            .find(|server| server.id == *id)
        {
            mcp(server, snapshot, cwd, &mut reasons);
        }
    }
    let mut required = request.required_capabilities.clone();
    if !required_servers.is_empty() {
        required.insert(Capability::McpTools);
    }
    if browser_profile.is_some_and(|browser| browser.kind == BrowserKind::Controlled) {
        required.insert(Capability::BrowserControl);
    }
    for capability in required.difference(&effective_capabilities) {
        block(
            &mut reasons,
            RouteReasonCode::CapabilityMissing,
            format!(
                "required capability {} is not available in both this profile and its registered driver",
                serde_json::to_value(capability)
                    .expect("enum serializes")
                    .as_str()
                    .expect("enum is a string")
            ),
        );
    }
    if required.contains(&Capability::BrowserControl)
        && !browser_profile.is_some_and(|browser| browser.kind == BrowserKind::Controlled)
    {
        block(
            &mut reasons,
            RouteReasonCode::BrowserUnavailable,
            "browser control requires an explicit controlled-browser profile; previews and external URLs are display targets only",
        );
    }
    if required.contains(&Capability::McpTools) && required_servers.is_empty() {
        block(
            &mut reasons,
            RouteReasonCode::McpUnavailable,
            "MCP tools require explicitly selected server IDs; configured associations do not automatically enable tool access",
        );
    }
    reason(
        &mut reasons,
        RouteReasonCode::DeclaredCapabilities,
        ReasonSeverity::Info,
        "capabilities are configured declarations intersected with registered transports; executable presence does not verify its identity, version, account, or server connectivity",
    );
    RouteCandidate {
        profile_id: profile.id.clone(),
        label: profile.label.clone(),
        vendor: profile.vendor,
        protocol: profile.protocol,
        eligible: !reasons
            .iter()
            .any(|reason| reason.severity == ReasonSeverity::Blocker),
        rank: profile.rank,
        executable,
        declared_capabilities: profile.capabilities.clone(),
        effective_capabilities,
        reasons,
        offered: snapshot
            .agents
            .get(&profile.id)
            .filter(|_| profile.protocol == HarnessProtocol::Acp)
            .map(|agent| agent.offered.clone())
            .unwrap_or_default(),
    }
}

/// Inspect each ACP profile as an explicit selection, without executing an
/// adapter or claiming that its configured account has authenticated.
pub fn diagnose_acp_profiles(
    snapshot: &CatalogSnapshot,
    cwd: PathBuf,
) -> Result<Vec<RouteCandidate>> {
    let mut request = RouteRequest {
        project_dir: cwd,
        selection: RouteSelection::Auto,
        execution_target: ExecutionTarget::Local,
        required_capabilities: BTreeSet::from([Capability::StructuredChat]),
        required_mcp_server_ids: Vec::new(),
        browser_profile_id: None,
    };
    let cwd = project_dir(&request)?;
    let mut profiles = Vec::new();
    for profile in &snapshot.document.harnesses {
        if profile.protocol != HarnessProtocol::Acp {
            continue;
        }
        request.selection = RouteSelection::Explicit {
            profile_id: profile.id.clone(),
        };
        profiles.push(candidate(
            snapshot,
            profile,
            &request,
            &cwd,
            &BTreeSet::new(),
        ));
    }
    Ok(profiles)
}

pub(super) fn decide(snapshot: &CatalogSnapshot, request: &RouteRequest) -> Result<RouteDecision> {
    decide_for_policy(snapshot, request, &BTreeSet::new())
}

/// This is an internal policy evaluation, not a browser-supplied route grant.
/// The final chosen profile still undergoes explicit resolution at this revision.
pub(super) fn decide_for_policy(
    snapshot: &CatalogSnapshot,
    request: &RouteRequest,
    policy_profiles: &BTreeSet<String>,
) -> Result<RouteDecision> {
    let cwd = project_dir(request)?;
    if let RouteSelection::Explicit { profile_id } = &request.selection {
        validate::id(profile_id)?;
        if !snapshot
            .document
            .harnesses
            .iter()
            .any(|profile| profile.id == *profile_id)
        {
            return Err(IntegrationError::NotFound("harness profile".into()));
        }
    }
    if request.required_mcp_server_ids.len() > 64 {
        return Err(IntegrationError::Invalid(
            "a route may select at most 64 MCP servers".into(),
        ));
    }
    for id in &request.required_mcp_server_ids {
        validate::id(id)?;
        if !snapshot
            .document
            .mcp_servers
            .iter()
            .any(|server| server.id == *id)
        {
            return Err(IntegrationError::NotFound("MCP server".into()));
        }
    }
    if let Some(id) = &request.browser_profile_id {
        validate::id(id)?;
        if !snapshot
            .document
            .browsers
            .iter()
            .any(|browser| browser.id == *id)
        {
            return Err(IntegrationError::NotFound("browser profile".into()));
        }
    }
    let mut candidates = snapshot
        .document
        .harnesses
        .iter()
        .map(|profile| candidate(snapshot, profile, request, &cwd, policy_profiles))
        .collect::<Vec<_>>();
    candidates.sort_by(|a, b| {
        b.rank
            .cmp(&a.rank)
            .then_with(|| a.profile_id.cmp(&b.profile_id))
    });
    let selected_profile_id = candidates
        .iter()
        .find(|candidate| {
            candidate.eligible
                && match &request.selection {
                    RouteSelection::Auto => true,
                    RouteSelection::Explicit { profile_id } => candidate.profile_id == *profile_id,
                }
        })
        .map(|candidate| candidate.profile_id.clone());
    Ok(RouteDecision {
        catalog_revision: snapshot.revision,
        project_dir: cwd,
        selected_profile_id,
        candidates,
    })
}

pub(super) fn resolve(
    snapshot: &CatalogSnapshot,
    request: &ResolveRequest,
) -> Result<ResolvedIntegration> {
    validate::id(&request.session_id)?;
    request
        .resources
        .validate()
        .map_err(|_| IntegrationError::Invalid("resource request is invalid".into()))?;
    if !(-1000..=1000).contains(&request.priority) {
        return Err(IntegrationError::Invalid(
            "priority must be between -1000 and 1000".into(),
        ));
    }
    let decision = decide(snapshot, &request.route)?;
    let selected = decision
        .selected_profile_id
        .as_ref()
        .ok_or(IntegrationError::NoEligibleHarness)?;
    let profile = snapshot
        .document
        .harnesses
        .iter()
        .find(|profile| profile.id == *selected)
        .expect("selected profile exists");
    let candidate = decision
        .candidates
        .iter()
        .find(|candidate| candidate.profile_id == *selected)
        .expect("selected candidate exists");
    let executable = candidate
        .executable
        .as_ref()
        .expect("eligible executable exists");
    let mut argv = vec![
        executable
            .to_str()
            .expect("checked UTF-8 executable")
            .to_owned(),
    ];
    for argument in &profile.arguments {
        argv.push(match argument {
            ArgumentTemplate::Literal { value } => value.clone(),
            ArgumentTemplate::ProjectDir => decision
                .project_dir
                .to_str()
                .expect("checked UTF-8 cwd")
                .to_owned(),
        });
    }
    let browser = selected_browser(&snapshot.document, profile, &request.route).cloned();
    let servers = requested_servers(&request.route, browser.as_ref());
    Ok(ResolvedIntegration {
        catalog_revision: snapshot.revision,
        session: SessionStartRequest {
            id: request.session_id.clone(),
            cwd: decision.project_dir,
            argv,
            resources: request.resources.clone(),
            priority: request.priority,
        },
        harness: profile.clone(),
        environment: find_environment(&snapshot.document, &profile.environment_id).cloned(),
        auth: find_auth(&snapshot.document, &profile.auth_profile_id).cloned(),
        mcp_servers: snapshot
            .document
            .mcp_servers
            .iter()
            .filter(|server| servers.contains(&server.id))
            .cloned()
            .collect(),
        browser,
        warnings: candidate
            .reasons
            .iter()
            .filter(|reason| reason.severity == ReasonSeverity::Warning)
            .cloned()
            .collect(),
    })
}
