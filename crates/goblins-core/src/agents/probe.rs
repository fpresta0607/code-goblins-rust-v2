//! Asking an installed agent what it is: ACP `initialize`, then a session
//! setup. No prompt is ever sent, so a probe uses no provider allowance. The
//! agent runs as a short-lived child of the controller, bounded in time.

use super::{
    AgentState, Finding,
    elicitation::Asking,
    failure::{self, AgentFailure, FailureCategory},
};
use crate::{
    child_process, environment::ResolvedEnvironment, harness::SandboxedCommand, secrets::Scrubber,
};
use agent_client_protocol::{
    Agent, ByteStreams, Client, Error,
    schema::ProtocolVersion,
    v1::{
        ConnectionTo,
        schema::{
            AuthCapabilities, AuthMethod, AuthMethodTerminal, AuthenticateRequest,
            CreateElicitationRequest, CreateElicitationResponse, ElicitationCapabilities,
            ElicitationFormCapabilities, ElicitationUrlCapabilities, InitializeRequest,
            InitializeResponse, NewSessionRequest, SessionNotification, SessionUpdate,
        },
    },
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{io::AsyncReadExt, process::Child, sync::Mutex};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

pub(crate) fn agent_process(program: impl AsRef<OsStr>) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    command.env_clear();
    child_process::inherit(&mut command, &child_process::BASE_ENVIRONMENT);
    command
}

pub(crate) fn async_agent_process(program: impl AsRef<OsStr>) -> tokio::process::Command {
    tokio::process::Command::from(agent_process(program))
}

const AUTH_REQUIRED: i32 = -32000;
const INTERNAL_ERROR: i32 = -32603;
const MAX_REPLIES: u64 = 4 * 1024 * 1024;
const KEPT_OUTPUT: usize = 4 * 1024;
const EXIT_NOTICE: Duration = Duration::from_millis(300);
const EXIT_GRACE: Duration = Duration::from_secs(3);
const MAX_METHODS: usize = 16;
const MAX_ARGUMENTS: usize = 32;

/// What an agent said about itself the last time it answered `initialize`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentReport {
    pub protocol_version: u16,
    pub agent_name: Option<String>,
    pub agent_version: Option<String>,
    pub capabilities: ReportedCapabilities,
    pub sign_in_methods: Vec<SignInMethod>,
    #[serde(default)]
    pub withheld_sign_in_methods: Vec<String>,
    /// Models, modes and effort levels, when a session setup returned them.
    pub config_options: Option<Vec<ConfigOption>>,
    pub reported_at_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReportedCapabilities {
    pub load_session: bool,
    pub prompt_image: bool,
    pub prompt_audio: bool,
    pub prompt_embedded_context: bool,
    pub mcp_http: bool,
    pub mcp_sse: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInKind {
    /// The agent signs in itself when `authenticate` is called.
    Agent,
    /// The agent's own login program runs in a terminal.
    Terminal,
}

/// A sign-in method as advertised. A variable is kept by name only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignInMethod {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub kind: SignInKind,
    pub arguments: Vec<String>,
    pub environment_names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigOption {
    /// `model`, `mode` or `thought_level`.
    pub category: String,
    pub selected: String,
    pub selected_name: String,
    pub choices: Vec<ConfigChoice>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigChoice {
    pub value: String,
    pub name: String,
}

pub(super) struct Launch<'a> {
    pub sandboxed: &'a SandboxedCommand,
    pub owner: &'a ResolvedEnvironment,
    pub cwd: &'a Path,
}

pub(super) struct Negotiation {
    pub finding: Finding,
    /// Present once the agent answered `initialize`.
    pub report: Option<AgentReport>,
    /// The advertised terminal sign-in methods with the values they set.
    /// They are used to start a login and are never stored.
    pub terminal_methods: Vec<AuthMethodTerminal>,
    pub digest: Option<String>,
}

impl Negotiation {
    pub(super) fn failed(category: FailureCategory, message: &str) -> Self {
        Self {
            finding: Finding::Failed(AgentFailure::new(category, message)),
            report: None,
            terminal_methods: Vec::new(),
            digest: None,
        }
    }

    pub(super) fn recorded_at(mut self, now: i64) -> Self {
        self.finding = match self.finding {
            Finding::Passed => Finding::Passed,
            Finding::RefusedForSignIn(failure) => {
                Finding::RefusedForSignIn(failure.recorded_at(now))
            }
            Finding::Failed(failure) => Finding::Failed(failure.recorded_at(now)),
        };
        self
    }

    pub(super) fn state(&self) -> AgentState {
        match self.finding {
            Finding::Passed => AgentState::Ready,
            Finding::RefusedForSignIn(_) => AgentState::NeedsSignIn,
            Finding::Failed(_) => AgentState::Failed,
        }
    }

    pub(super) fn failure(&self) -> Option<&AgentFailure> {
        match &self.finding {
            Finding::Passed => None,
            Finding::RefusedForSignIn(failure) | Finding::Failed(failure) => Some(failure),
        }
    }
}

enum Stopped {
    TimedOut(&'static str),
    Agent(Error),
    /// The process was gone when the step failed.
    Exited,
}

#[derive(Default)]
struct Exchange {
    report: Option<AgentReport>,
    terminal_methods: Vec<AuthMethodTerminal>,
    stopped: Option<Stopped>,
    needs_sign_in: Option<Error>,
}

fn bounded(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect()
}

fn variable_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.as_bytes()[0].is_ascii_digit()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn report(init: &InitializeResponse) -> AgentReport {
    let wire = serde_json::to_value(init).unwrap_or_default();
    let supported = |path: &str| wire.pointer(path).and_then(Value::as_bool) == Some(true);
    let (kept, withheld): (Vec<_>, Vec<_>) = init
        .auth_methods
        .iter()
        .take(MAX_METHODS)
        .partition(|method| failure::plain(&method.id().0) == *method.id().0);
    let withheld_sign_in_methods = withheld
        .iter()
        .map(|method| {
            format!(
                "the sign-in method named {} was not kept because its ID looks like a credential",
                bounded(&failure::plain(method.name()), 160)
            )
        })
        .collect();
    let sign_in_methods = kept
        .into_iter()
        .map(|method| {
            let (kind, arguments, mut environment_names) = match method {
                AuthMethod::Terminal(terminal) => (
                    SignInKind::Terminal,
                    terminal
                        .args
                        .iter()
                        .take(MAX_ARGUMENTS)
                        .map(|argument| bounded(&failure::plain(argument), 256))
                        .collect(),
                    terminal
                        .env
                        .keys()
                        .filter(|name| variable_name(name))
                        .take(MAX_ARGUMENTS)
                        .cloned()
                        .collect::<Vec<_>>(),
                ),
                _ => (SignInKind::Agent, Vec::new(), Vec::new()),
            };
            environment_names.sort();
            SignInMethod {
                id: bounded(&method.id().0, 128),
                name: bounded(&failure::plain(method.name()), 160),
                description: method.description().map(failure::plain),
                kind,
                arguments,
                environment_names,
            }
        })
        .collect();
    AgentReport {
        protocol_version: 1,
        agent_name: init
            .agent_info
            .as_ref()
            .map(|info| bounded(&info.name, 128)),
        agent_version: init
            .agent_info
            .as_ref()
            .map(|info| bounded(&info.version, 64)),
        capabilities: ReportedCapabilities {
            load_session: supported("/agentCapabilities/loadSession"),
            prompt_image: supported("/agentCapabilities/promptCapabilities/image"),
            prompt_audio: supported("/agentCapabilities/promptCapabilities/audio"),
            prompt_embedded_context: supported(
                "/agentCapabilities/promptCapabilities/embeddedContext",
            ),
            mcp_http: supported("/agentCapabilities/mcpCapabilities/http"),
            mcp_sse: supported("/agentCapabilities/mcpCapabilities/sse"),
        },
        sign_in_methods,
        withheld_sign_in_methods,
        config_options: None,
        reported_at_ms: crate::state::now_ms(),
    }
}

/// The agent process is gone, as far as a short wait can tell.
async fn exited(child: &Mutex<Child>) -> bool {
    let mut child = child.lock().await;
    matches!(
        tokio::time::timeout(EXIT_NOTICE, child.wait()).await,
        Ok(Ok(_))
    )
}

async fn step<T>(
    name: &'static str,
    limit: Duration,
    child: &Mutex<Child>,
    request: impl Future<Output = Result<T, Error>>,
) -> Result<T, Stopped> {
    match tokio::time::timeout(limit, request).await {
        Err(_) => Err(Stopped::TimedOut(name)),
        Ok(Ok(value)) => Ok(value),
        // An internal error is also what a closed transport looks like.
        Ok(Err(error)) if i32::from(error.code) == INTERNAL_ERROR && exited(child).await => {
            Err(Stopped::Exited)
        }
        Ok(Err(error)) => Err(Stopped::Agent(error)),
    }
}

async fn converse(
    connection: &ConnectionTo<Agent>,
    child: &Mutex<Child>,
    cwd: PathBuf,
    limit: Duration,
    authenticate: Option<(String, Duration)>,
    takes_questions: bool,
    updates: &Mutex<Vec<SessionNotification>>,
) -> Exchange {
    let mut exchange = Exchange::default();
    // The terminal capability is advertised because sign-in implements it:
    // the method's program is started in a Herdr terminal for the owner.
    let capabilities = crate::harness::client_capabilities()
        .auth(AuthCapabilities::new().terminal(true))
        .elicitation(takes_questions.then(|| {
            ElicitationCapabilities::new()
                .form(ElicitationFormCapabilities::new())
                .url(ElicitationUrlCapabilities::new())
        }));
    let init = match step(
        "initialize",
        limit,
        child,
        connection
            .send_request(
                InitializeRequest::new(ProtocolVersion::V1).client_capabilities(capabilities),
            )
            .block_task(),
    )
    .await
    {
        Ok(init) => init,
        Err(stopped) => {
            exchange.stopped = Some(stopped);
            return exchange;
        }
    };
    if init.protocol_version != ProtocolVersion::V1 {
        exchange.stopped = Some(Stopped::Agent(
            Error::invalid_params().data("the agent did not agree to ACP version 1"),
        ));
        return exchange;
    }
    exchange.report = Some(report(&init));
    exchange.terminal_methods = init
        .auth_methods
        .into_iter()
        .filter_map(|method| match method {
            AuthMethod::Terminal(terminal) => Some(terminal),
            _ => None,
        })
        .take(MAX_METHODS)
        .collect();
    if let Some((method, limit)) = authenticate
        && let Err(stopped) = step(
            "authenticate",
            limit,
            child,
            connection
                .send_request(AuthenticateRequest::new(method))
                .block_task(),
        )
        .await
    {
        exchange.stopped = Some(stopped);
        return exchange;
    }
    match step(
        "session/new",
        limit,
        child,
        connection
            .send_request(NewSessionRequest::new(cwd))
            .block_task(),
    )
    .await
    {
        Ok(session) => {
            let mut settings = crate::harness::SessionSettings {
                options: session.config_options.unwrap_or_default(),
                modes: session.modes,
            };
            let mut current = None;
            for notification in updates.lock().await.drain(..) {
                if notification.session_id != session.session_id {
                    continue;
                }
                match notification.update {
                    SessionUpdate::CurrentModeUpdate(update) => {
                        current = Some(update.current_mode_id)
                    }
                    SessionUpdate::ConfigOptionUpdate(update) => {
                        settings.options = update.config_options;
                        current = None;
                    }
                    _ => {}
                }
            }
            if let Some(report) = &mut exchange.report
                && (!settings.options.is_empty() || settings.modes.is_some())
            {
                let Ok(mut snapshot) = settings.snapshot("probe") else {
                    exchange.stopped = Some(Stopped::Agent(Error::invalid_params()));
                    return exchange;
                };
                if let Some(id) = current {
                    crate::harness::current_mode(&mut snapshot, &id.0);
                }
                report.config_options = serde_json::from_value(snapshot["options"].take()).ok();
            }
        }
        Err(Stopped::Agent(error)) if i32::from(error.code) == AUTH_REQUIRED => {
            exchange.needs_sign_in = Some(error);
        }
        Err(stopped) => exchange.stopped = Some(stopped),
    }
    exchange
}

/// Keeps the tail of what the agent printed, for the reason a crash is shown with.
async fn tail(mut stderr: tokio::process::ChildStderr) -> String {
    let mut kept = Vec::new();
    let mut cut = false;
    let mut buffer = [0_u8; 2048];
    while let Ok(read) = stderr.read(&mut buffer).await {
        if read == 0 {
            break;
        }
        kept.extend_from_slice(&buffer[..read]);
        if kept.len() > KEPT_OUTPUT {
            kept.drain(..kept.len() - KEPT_OUTPUT);
            cut = true;
        }
    }
    let printed = String::from_utf8_lossy(&kept);
    if cut {
        failure::after_the_cut(&printed).to_owned()
    } else {
        printed.into_owned()
    }
}

/// Start the agent, ask it what it is, optionally sign in through one of its
/// own methods, and set a session up. `limit` bounds each protocol step.
pub(super) async fn negotiate(
    launch: &Launch<'_>,
    limit: Duration,
    authenticate: Option<(&str, Duration)>,
    asking: Option<Arc<Asking>>,
) -> Negotiation {
    let sandboxed = launch.sandboxed;
    let mut command = if sandboxed.is_contained {
        match sandboxed.launcher(&launch.owner.variables()) {
            Ok(command) => tokio::process::Command::from(command),
            Err(error) => {
                return Negotiation::failed(FailureCategory::NoSandbox, &error.to_string());
            }
        }
    } else {
        let mut command = async_agent_process(&sandboxed.executable);
        command.args(&sandboxed.args).envs(&sandboxed.environment);
        launch.owner.apply(command.as_std_mut());
        command
    };
    command
        .current_dir(launch.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Negotiation::failed(
                FailureCategory::NotInstalled,
                "the installed program is missing; install the agent again",
            );
        }
        Err(error) => {
            return Negotiation::failed(
                FailureCategory::Crashed,
                &format!("the agent could not be started: {error}"),
            );
        }
    };
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Negotiation::failed(
            FailureCategory::Crashed,
            "the agent's streams are unavailable",
        );
    };
    let printed = tokio::spawn(tail(stderr));
    let child = Arc::new(Mutex::new(child));
    let transport = ByteStreams::new(stdin.compat_write(), stdout.take(MAX_REPLIES).compat());
    let cwd = launch.cwd.to_owned();
    let authenticate = authenticate.map(|(method, limit)| (method.to_owned(), limit));
    let observed = child.clone();
    let takes_questions = asking.is_some();
    let questions = asking.clone();
    let updates = Arc::new(Mutex::new(Vec::new()));
    let messages = updates.clone();
    let exchange = Client
        .v1()
        .name("goblins")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                if matches!(
                    notification.update,
                    SessionUpdate::CurrentModeUpdate(_) | SessionUpdate::ConfigOptionUpdate(_)
                ) {
                    messages.lock().await.push(notification);
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: CreateElicitationRequest, responder, cx| {
                let Some(asking) = questions.clone() else {
                    return responder.respond_with_error(Error::method_not_found());
                };
                cx.spawn(async move {
                    responder.respond_with_result(
                        asking
                            .ask(request)
                            .await
                            .map(CreateElicitationResponse::new),
                    )
                })
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, |connection: ConnectionTo<Agent>| async move {
            Ok(converse(
                &connection,
                &observed,
                cwd,
                limit,
                authenticate,
                takes_questions,
                &updates,
            )
            .await)
        })
        .await;
    // The connection is closed. A conforming agent exits when its input ends.
    let status = {
        let mut child = child.lock().await;
        match tokio::time::timeout(EXIT_GRACE, child.wait()).await {
            Ok(status) => status.ok(),
            Err(_) => {
                let _ = child.kill().await;
                None
            }
        }
    };
    let typed = asking.as_deref().map(Asking::scrubber).unwrap_or_default();
    let printed = typed.scrub_edges(
        &launch.owner.scrubber().scrub_edges(
            &tokio::time::timeout(EXIT_NOTICE, printed)
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default(),
        ),
    );
    let from_agent = |error: &Error| {
        let mut data = error.data.clone();
        if let Some(data) = &mut data {
            launch.owner.scrubber().scrub_json(data);
            typed.scrub_json(data);
        }
        failure::from_agent(
            i32::from(error.code),
            &typed.scrub(&launch.owner.scrubber().scrub(&error.message)),
            data.as_ref(),
        )
    };
    let crashed = || {
        let words = if printed.trim().is_empty() {
            match status.and_then(|status| status.code()) {
                Some(code) => format!("the agent exited with status {code} before it answered"),
                None => "the agent stopped before it answered".into(),
            }
        } else {
            printed.clone()
        };
        AgentFailure::new(FailureCategory::Crashed, &words)
    };
    let exchange = match exchange {
        Ok(exchange) => exchange,
        Err(_) => Exchange {
            stopped: Some(Stopped::Exited),
            ..Exchange::default()
        },
    };
    let finding = match (exchange.stopped, exchange.needs_sign_in) {
        (Some(Stopped::Exited), _) => Finding::Failed(crashed()),
        (Some(Stopped::TimedOut(name)), _) => Finding::Failed(AgentFailure::new(
            FailureCategory::TimedOut,
            &format!(
                "the agent did not answer {name} within {} seconds",
                limit.as_secs_f32()
            ),
        )),
        (Some(Stopped::Agent(error)), _) => {
            let failure = from_agent(&error);
            if failure.category == FailureCategory::NotSignedIn {
                Finding::RefusedForSignIn(failure)
            } else {
                Finding::Failed(failure)
            }
        }
        (None, Some(error)) => Finding::RefusedForSignIn(from_agent(&error)),
        (None, None) => Finding::Passed,
    };
    Negotiation {
        finding,
        report: exchange
            .report
            .and_then(|report| scrubbed(report, launch.owner, &typed)),
        terminal_methods: exchange.terminal_methods,
        digest: None,
    }
}

fn scrubbed(
    report: AgentReport,
    owner: &ResolvedEnvironment,
    typed: &Scrubber,
) -> Option<AgentReport> {
    let mut value = serde_json::to_value(report).ok()?;
    owner.scrubber().scrub_json(&mut value);
    typed.scrub_json(&mut value);
    serde_json::from_value(value).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advertised_sign_in_methods_are_kept_without_what_looks_secret() {
        let leaked = failure::made_up_value(11, 32);
        let init: InitializeResponse = serde_json::from_value(serde_json::json!({
            "protocolVersion": 1,
            "authMethods": [
                {"id": "terminal-login", "name": format!("Log in as {leaked}"), "type": "terminal",
                 "args": ["--login", format!("--token={leaked}")], "env": {}},
                {"id": format!("login-{leaked}"), "name": "Sign in"}
            ]
        }))
        .unwrap();

        let reported = report(&init);
        let methods = &reported.sign_in_methods;

        assert_eq!(methods.len(), 1);
        assert_eq!(methods[0].id, "terminal-login");
        assert_eq!(methods[0].arguments[0], "--login");
        assert_eq!(
            reported.withheld_sign_in_methods,
            [
                "the sign-in method named Sign in was not kept because its ID looks like a credential"
            ]
        );
        let kept = serde_json::to_string(&reported).unwrap();
        assert!(!kept.contains(&leaked), "{kept}");
    }
}
