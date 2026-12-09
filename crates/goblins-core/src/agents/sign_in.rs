//! Signing an agent in through a method it advertises over ACP.
//!
//! An `agent` method is the agent's own flow: the engine calls `authenticate`
//! and then sets a session up to see whether it worked. A `terminal` method is
//! the agent's own login program: the engine starts it as a Herdr session with
//! the method's arguments and variables and hands back the session, so the
//! owner types into Herdr's terminal and the engine never reads what is typed.

use super::{
    AgentError, AgentService, AgentState, AgentStatus, Event, InstallRecord, Result, SignInKind,
    SignInMethod, life,
    login::{LOGIN_COMMAND, LoginLaunch},
    safe_id,
};
use crate::{
    controller::{private_dir, write_json},
    environment::Delivery,
    resources::ResourceRequest,
    session::{SessionError, SessionStartRequest},
    state::now_ms,
};
use agent_client_protocol::v1::schema::AuthMethodTerminal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};
use uuid::Uuid;

const MAX_LOGIN_ARGUMENTS: usize = 64;
const MAX_VALUE: usize = 8 * 1024;
const MAX_LINK: usize = 4096;
const LINK_FILE: &str = "link.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignInLink {
    pub url: String,
    pub at_ms: i64,
}

fn https_link(text: &str) -> Option<String> {
    let url = url::Url::parse(text).ok()?;
    (text.len() <= MAX_LINK && super::install::https_url(&url).is_ok()).then(|| url.into())
}

pub fn hand_out_link(text: &str) -> Result<()> {
    let url = https_link(text).ok_or_else(|| {
        AgentError::Invalid(
            "only an https address to a public host is handed to the owner's browser".into(),
        )
    })?;
    write_json(
        &Path::new(crate::harness::LINK_OUTBOX).join(LINK_FILE),
        &SignInLink {
            url,
            at_ms: now_ms(),
        },
    )?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInOutcome {
    /// The agent's own method succeeded and a session was then created.
    SignedIn,
    /// The agent's login program was queued as a Herdr terminal session.
    TerminalStarted,
    /// No method was named and the agent advertises several. Nothing was started.
    ChooseMethod,
    /// The method ran and the agent is still not ready. Its state says why.
    NotSignedIn,
}

/// A login terminal the owner has not finished with yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingSignIn {
    pub session_id: String,
    pub method_id: String,
    pub started_at_ms: i64,
}

/// What one sign-in request did, with the agent as it is now.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignIn {
    pub agent: AgentStatus,
    pub outcome: SignInOutcome,
    pub method_id: Option<String>,
    /// The Herdr session a terminal method runs in.
    pub session_id: Option<String>,
    /// Every sign-in method the agent advertises.
    pub methods: Vec<SignInMethod>,
}

fn login_launch(
    record: &InstallRecord,
    program: &Path,
    method: &AuthMethodTerminal,
    delivered: Delivery,
) -> Result<LoginLaunch> {
    let mut environment: BTreeMap<String, String> = record.environment.clone();
    environment.extend(method.env.iter().map(|(n, v)| (n.clone(), v.clone())));
    for (name, value) in &environment {
        let usable = !name.is_empty()
            && name.len() <= 128
            && !name.as_bytes()[0].is_ascii_digit()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            && !["GOBLINS_", "HC_", "HERDR_"]
                .iter()
                .any(|reserved| name.starts_with(reserved))
            && !crate::child_process::steers_the_loader(name)
            && name != "PATH"
            && value.len() <= MAX_VALUE
            && !value.contains('\0');
        if !usable {
            return Err(AgentError::Invalid(format!(
                "the sign-in method sets a variable the engine will not pass on: {}",
                name.chars().take(64).collect::<String>()
            )));
        }
    }
    if method.args.len() > MAX_LOGIN_ARGUMENTS
        || method
            .args
            .iter()
            .any(|argument| argument.len() > MAX_VALUE || argument.contains('\0'))
    {
        return Err(AgentError::Invalid(
            "the sign-in method's arguments exceed their bounds".into(),
        ));
    }
    Ok(LoginLaunch {
        is_contained: false,
        program: program.to_owned(),
        arguments: record
            .arguments
            .iter()
            .chain(&method.args)
            .cloned()
            .collect(),
        environment,
        delivered,
    })
}

fn advertised<'a>(
    methods: &'a [SignInMethod],
    agent_id: &str,
    method_id: &str,
) -> Result<&'a SignInMethod> {
    methods
        .iter()
        .find(|method| method.id == method_id)
        .ok_or_else(|| {
            AgentError::Invalid(format!("{agent_id} does not advertise that sign-in method"))
        })
}

impl AgentService {
    pub async fn sign_in_link(&self, agent_id: &str) -> Result<Option<SignInLink>> {
        let is_signing_in = self.status(agent_id).await?.sign_in.is_some()
            || self.agents_signing_in.lock().await.contains(agent_id);
        if !is_signing_in {
            return Ok(None);
        }
        let file = self.directory.join(agent_id).join("links").join(LINK_FILE);
        let bytes = match crate::harness::read_private_bytes(&file, MAX_LINK + 128) {
            Ok(bytes) => bytes,
            Err(_) if !file.exists() => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let handed: SignInLink = serde_json::from_slice(&bytes)?;
        Ok(https_link(&handed.url).map(|url| SignInLink { url, ..handed }))
    }

    /// Sign an agent in with one of the methods it advertises. Without a
    /// method the only one is used, or the choices are returned when there are
    /// several. The operation ID is the owner's one request: repeating it
    /// returns what that request did and starts nothing again.
    pub async fn sign_in(
        &self,
        agent_id: &str,
        operation_id: &str,
        method_id: Option<&str>,
    ) -> Result<SignIn> {
        safe_id(agent_id)?;
        let _guard = self.mutations.lock().await;
        let request = json!({"method_id": method_id});
        let done = match self
            .recorded(operation_id, agent_id, "sign_in", &request)
            .await?
        {
            Some(recorded) => recorded?,
            None => {
                let (_, record) = self.signing_in(agent_id).await?;
                if let (Some(id), Some(report)) = (method_id, &record.report) {
                    advertised(&report.sign_in_methods, agent_id, id)?;
                }
                self.begin(operation_id, agent_id, "sign_in", &request)
                    .await?;
                let result = self.sign_in_locked(agent_id, method_id).await;
                self.finish(operation_id, result.as_ref().map(Value::clone))
                    .await?;
                result?
            }
        };
        let (agent, record) = self.signing_in(agent_id).await?;
        let text = |name: &str| done[name].as_str().map(str::to_owned);
        Ok(SignIn {
            agent,
            outcome: serde_json::from_value(done["outcome"].clone())?,
            method_id: text("method_id"),
            session_id: text("session_id"),
            methods: record
                .report
                .map(|report| report.sign_in_methods)
                .unwrap_or_default(),
        })
    }

    async fn signing_in(&self, agent_id: &str) -> Result<(AgentStatus, InstallRecord)> {
        let status = self.status(agent_id).await?;
        let Some(version) = life::awaits_sign_in(&status).map(str::to_owned) else {
            return self.active(agent_id).await;
        };
        let record = self
            .install_record(agent_id, &version)
            .await?
            .ok_or_else(|| AgentError::NotFound(format!("{agent_id} {version}")))?;
        Ok((status, record))
    }

    async fn sign_in_locked(&self, agent_id: &str, method_id: Option<&str>) -> Result<Value> {
        let handed_out = self.directory.join(agent_id).join("links").join(LINK_FILE);
        match std::fs::remove_file(&handed_out) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        let (mut status, mut record) = self.signing_in(agent_id).await?;
        if record.report.is_none() {
            // Its methods are not known until it has answered a probe.
            let found = self.negotiate(&record, None).await?;
            self.probed(record, found).await?;
            (status, record) = self.signing_in(agent_id).await?;
        }
        let methods = record
            .report
            .as_ref()
            .map(|report| report.sign_in_methods.clone())
            .unwrap_or_default();
        let method = match method_id {
            Some(id) => advertised(&methods, agent_id, id)?,
            None => match methods.as_slice() {
                [only] => only,
                [] => {
                    return Err(AgentError::Conflict(format!(
                        "{agent_id} advertises no sign-in method"
                    )));
                }
                _ => return Ok(json!({"outcome": SignInOutcome::ChooseMethod})),
            },
        };
        match method.kind {
            SignInKind::Agent => {
                let limit = self.config.sign_in_timeout;
                self.agents_signing_in
                    .lock()
                    .await
                    .insert(agent_id.to_owned());
                let found = self.negotiate(&record, Some((&method.id, limit))).await;
                self.agents_signing_in.lock().await.remove(agent_id);
                let found = found?;
                let outcome = if found.state() == AgentState::Ready {
                    SignInOutcome::SignedIn
                } else {
                    SignInOutcome::NotSignedIn
                };
                self.probed(record, found).await?;
                self.switch_when_quiet(agent_id).await?;
                Ok(json!({"outcome": outcome, "method_id": method.id}))
            }
            SignInKind::Terminal => self.start_login(status, record, &method.id).await,
        }
    }

    /// Queue the agent's own login program as a Herdr terminal session.
    async fn start_login(
        &self,
        status: AgentStatus,
        record: InstallRecord,
        method_id: &str,
    ) -> Result<Value> {
        if let Some(pending) = &status.sign_in {
            return Err(AgentError::Conflict(format!(
                "a login terminal is already open for this agent: session {}",
                pending.session_id
            )));
        }
        // The method's arguments and the values it sets are read from the
        // agent now. The agent's own records keep a variable by name only.
        let mut found = self.negotiate(&record, None).await?;
        let method = std::mem::take(&mut found.terminal_methods)
            .into_iter()
            .find(|method| &*method.id.0 == method_id);
        let program = record.program.clone();
        let agent_id = record.agent_id.clone();
        let launch = record.clone();
        self.probed(record, found).await?;
        let (Some(method), Some(program)) = (method, program) else {
            return Err(AgentError::Conflict(
                "the agent no longer offers this terminal sign-in".into(),
            ));
        };
        let session_id = format!("agent-sign-in-{}", Uuid::new_v4());
        let delivered = self.environment.login_delivery(&agent_id).await?;
        let logins = self.directory.join(&agent_id).join("logins");
        private_dir(&logins)?;
        let descriptor = logins.join(format!("{session_id}.json"));
        let mut login = login_launch(&launch, &program, &method, delivered)?;
        let contained = self.chats.sandbox().agent_launch(
            &self.directory,
            self.chats.wrapper_program(),
            &self.chats.tool_mounts().await?,
            crate::harness::AgentRun {
                is_terminal: true,
                agent: &agent_id,
                version: &launch.directory,
                program: &login.program,
                arguments: &login.arguments,
                environment: &login.environment,
            },
        )?;
        login.program = contained.executable;
        login.arguments = contained.args;
        login.environment = contained.environment;
        login.is_contained = contained.is_contained;
        write_json(&descriptor, &login)?;
        let cwd = crate::harness::agent_home(&self.directory, &agent_id);
        self.sessions
            .start(SessionStartRequest {
                id: session_id.clone(),
                argv: vec![
                    self.chats.wrapper_program().to_string_lossy().into_owned(),
                    LOGIN_COMMAND.into(),
                    descriptor.to_string_lossy().into_owned(),
                ],
                cwd,
                resources: ResourceRequest {
                    memory_bytes: 256 * 1024 * 1024,
                    cpu_slots: 1,
                    disk_bytes: 0,
                    max_processes: 64,
                    ..ResourceRequest::default()
                },
                priority: 0,
            })
            .await?;
        let started = Event::LoginStarted(PendingSignIn {
            session_id: session_id.clone(),
            method_id: method_id.to_owned(),
            started_at_ms: now_ms(),
        });
        self.record_event(&agent_id, &status.name, &started).await?;
        Ok(json!({
            "outcome": SignInOutcome::TerminalStarted,
            "method_id": method_id,
            "session_id": session_id
        }))
    }

    /// Once an agent's login terminal has ended, the agent is probed again,
    /// so its state is what it now reports.
    pub(super) async fn finish_login(&self, agent_id: &str) -> Result<()> {
        let waiting = self.status(agent_id).await?;
        let Some(pending) = &waiting.sign_in else {
            return Ok(());
        };
        let ended = match self.sessions.status(&pending.session_id).await {
            Ok(session) => {
                matches!(session.launch_state.as_str(), "finished" | "cancelled")
                    && !session.reservation_held
            }
            Err(SessionError::NotFound(_)) => true,
            Err(error) => return Err(error.into()),
        };
        if !ended {
            return Ok(());
        }
        let (_, record) = self.signing_in(agent_id).await?;
        let found = self.negotiate(&record, None).await?;
        self.probed(record, found).await?;
        self.record_event(agent_id, &waiting.name, &Event::LoginEnded)
            .await?;
        self.switch_when_quiet(agent_id).await?;
        Ok(())
    }
}
