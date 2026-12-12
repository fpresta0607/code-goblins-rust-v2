mod bridge;

use super::{
    MAX_JOURNAL, PermissionDecision, PermissionKind, PermissionRequest, SandboxNetwork,
    SandboxedCommand, client_capabilities, permission, sandbox, wrapper::acp,
};
use agent_client_protocol::{
    Agent, ByteStreams, Client, Error,
    schema::ProtocolVersion,
    v1::{
        ConnectionTo,
        schema::{
            ContentBlock, InitializeRequest, LoadSessionRequest, NewSessionRequest, PromptRequest,
            RequestPermissionOutcome, RequestPermissionRequest, RequestPermissionResponse,
            SelectedPermissionOutcome, SessionId, SessionNotification, StopReason, TextContent,
        },
    },
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{io::AsyncReadExt, net::UnixListener, sync::Notify};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
use uuid::Uuid;

pub(crate) const SCENARIO: &str = "acp-six-step-v1";
pub(crate) const SDK: &str = "5.6.1";

const WORK: &str = "/run/goblins/work";
const CONTROLLER: &str = "/run/goblins/controller";
const SOCKET: &str = "/run/goblins/qualification.sock";
const PROBE: &str = "qualification_probe";
const CONFIRM: &str = "qualification_confirm";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct QualificationBinding {
    pub machine_id: Option<Uuid>,
    pub build_sha256: String,
    pub platform: String,
    pub registry_id: String,
    pub adapter_version: String,
    pub adapter_sha256: String,
    pub program_sha256: String,
    pub launch_sha256: String,
    pub account_alias: String,
    pub sdk_version: String,
    pub scenario: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    AdHoc,
    Installed,
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    #[default]
    NotRun,
    Passed,
    Failed,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Steps {
    pub negotiate: Outcome,
    pub stream: Outcome,
    pub permission_tool: Outcome,
    pub cancel: Outcome,
    pub continue_session: Outcome,
    pub connector: Outcome,
}

impl Steps {
    fn current(&mut self) -> Option<&mut Outcome> {
        [
            &mut self.negotiate,
            &mut self.stream,
            &mut self.permission_tool,
            &mut self.cancel,
            &mut self.continue_session,
            &mut self.connector,
        ]
        .into_iter()
        .find(|step| **step != Outcome::Passed)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Continuation {
    Load,
    SameConnection,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualificationReceipt {
    pub schema_version: u8,
    pub run_id: Uuid,
    pub source: Source,
    pub binding: QualificationBinding,
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
    pub continuation: Option<Continuation>,
    pub steps: Steps,
    pub outcome: Outcome,
}

impl QualificationReceipt {
    pub fn export(&self, root: &Path) -> Result<()> {
        let directory = root.join("qualifications");
        crate::controller::private_dir(&directory)?;
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        serde_json::to_writer(&mut file, self)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(directory.join(format!("{}.json", self.run_id)))?;
        Ok(())
    }
}

pub(crate) fn file_digest(path: &Path) -> Result<String> {
    Ok(crate::agents::sha256(
        &mut std::fs::File::open(path)?,
        &Default::default(),
    )?)
}

pub async fn diagnose(
    argv: &[String],
    root: &Path,
    timeout_seconds: u64,
) -> Result<QualificationReceipt> {
    ensure!(
        (1..=600).contains(&timeout_seconds),
        "timeout must be 1-600 seconds"
    );
    let program = Path::new(argv.first().context("missing adapter")?).canonicalize()?;
    ensure!(
        program.starts_with("/usr") && program.is_file(),
        "diagnostic executable must be under /usr"
    );
    let bwrap = Path::new("/usr/bin/bwrap").canonicalize()?;
    ensure!(
        super::only_root_can_replace(&bwrap),
        "invalid containment program"
    );
    let mut options = sandbox::base_arguments(SandboxNetwork::Disabled, true);
    sandbox::home_arguments(&mut options, Path::new(WORK));
    options.extend(["--setenv".into(), "PATH".into(), "/usr/bin:/bin".into()]);
    let mut command = argv.to_vec();
    command[0] = program.to_string_lossy().into_owned();
    let program_sha256 = file_digest(&program)?;
    let binding = QualificationBinding {
        machine_id: None,
        build_sha256: file_digest(&std::env::current_exe()?)?,
        platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        registry_id: "ad-hoc".into(),
        adapter_version: "unverified".into(),
        adapter_sha256: program_sha256.clone(),
        program_sha256,
        launch_sha256: super::digest(&command)?,
        account_alias: "unverified".into(),
        sdk_version: SDK.into(),
        scenario: SCENARIO.into(),
    };
    let launch = SandboxedCommand::contained(bwrap, options, command, false);
    let receipt = run(
        Candidate {
            launch,
            controller: std::env::current_exe()?,
            environment: Default::default(),
            model: None,
            home: None,
        },
        Source::AdHoc,
        Uuid::new_v4(),
        binding,
        Duration::from_secs(timeout_seconds),
    )
    .await?;
    receipt.export(root)?;
    Ok(receipt)
}

struct Evidence {
    steps: Steps,
    session: Option<SessionId>,
    continuation: Option<Continuation>,
    challenge: String,
    nonce: String,
    call: Option<String>,
    has_served_probe: bool,
    confirmation: Option<String>,
    is_active: bool,
    is_invalid: bool,
    text: String,
    events: usize,
    completed: Arc<Notify>,
}

impl Evidence {
    fn update(&mut self, event: SessionNotification) -> Option<()> {
        if !self.is_active {
            return Some(());
        }
        self.events += 1;
        if self.is_invalid || self.events > 4096 || self.session.as_ref()? != &event.session_id {
            return None;
        }
        let update = serde_json::to_value(event.update).ok()?;
        match update["sessionUpdate"].as_str()? {
            "agent_message_chunk" if update["content"]["type"] == "text" => {
                let chunk = update["content"]["text"].as_str()?;
                if self.text.len() + chunk.len() > 16384 {
                    return None;
                }
                self.text.push_str(chunk);
                if self.text.trim() == self.challenge {
                    if self.steps.cancel == Outcome::Passed {
                        self.steps.continue_session = Outcome::Passed;
                    } else {
                        self.steps.stream = Outcome::Passed;
                    }
                }
            }
            "tool_call_update"
                if self.steps.cancel != Outcome::Passed && update["status"] == "completed" =>
            {
                if !self.has_served_probe
                    || self.call.as_deref()? != update["toolCallId"].as_str()?
                    || self.steps.permission_tool != Outcome::NotRun
                {
                    return None;
                }
                self.steps.permission_tool = Outcome::Passed;
                self.completed.notify_one();
            }
            _ => {}
        }
        Some(())
    }

    fn allow(
        &mut self,
        request: RequestPermissionRequest,
        directory: &Path,
        run_id: Uuid,
    ) -> Option<RequestPermissionResponse> {
        if !self.is_active
            || self.is_invalid
            || self.steps.stream != Outcome::Passed
            || self.call.is_some()
            || self.session.as_ref()? != &request.session_id
        {
            return None;
        }
        let wire = serde_json::to_value(&request).ok()?;
        let tool = &wire["toolCall"];
        let id = tool["toolCallId"].as_str()?;
        if id.is_empty()
            || id.len() > 256
            || !matches!(
                tool["title"].as_str()?,
                "qualification_probe" | "mcp__goblins__qualification_probe"
            )
            || tool.get("rawInput").is_some_and(|value| {
                !value.is_null() && !value.as_object().is_some_and(|args| args.is_empty())
            })
        {
            return None;
        }
        let (_, options) = acp::permission_options(&wire, |_| PROBE.to_owned())?;
        let mut choices = options
            .iter()
            .filter(|option| option.kind == PermissionKind::AllowOnce);
        let index = choices.next()?.index;
        if choices.next().is_some() {
            return None;
        }
        let now = crate::state::now_ms();
        let record = PermissionRequest {
            id: Uuid::new_v4().to_string(),
            turn_id: run_id.to_string(),
            title: PROBE.into(),
            tool_kind: "read".into(),
            options,
            created_at_ms: now,
            expires_at_ms: now + permission::WAIT_MS,
        };
        permission::create(directory, &record).ok()?;
        permission::answer(
            directory,
            &record.turn_id,
            &record.id,
            PermissionDecision {
                option_index: Some(index),
            },
            true,
        )
        .ok()?;
        let decision = permission::decision(directory, &record.id).ok()??;
        permission::close(directory, &record.id).ok()?;
        self.call = Some(id.to_owned());
        Some(RequestPermissionResponse::new(
            RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
                request
                    .options
                    .get(decision.option_index?)?
                    .option_id
                    .clone(),
            )),
        ))
    }
}

pub use bridge::proxy;

pub(crate) struct Candidate {
    pub launch: SandboxedCommand,
    pub controller: PathBuf,
    pub environment: crate::environment::ResolvedEnvironment,
    pub model: Option<String>,
    pub home: Option<PathBuf>,
}

pub(crate) async fn run(
    mut candidate: Candidate,
    source: Source,
    run_id: Uuid,
    binding: QualificationBinding,
    timeout: Duration,
) -> Result<QualificationReceipt> {
    let launch = &mut candidate.launch;
    if let Some(home) = &candidate.home {
        super::agent_context::mount(
            launch,
            Some(home),
            &super::AcpInstructions {
                role: String::new(),
                owner_rules: None,
                skills: vec![],
            },
        )?;
    }
    ensure!(launch.is_contained, "qualification requires containment");
    let started_at_ms = crate::state::now_ms();
    let scratch = tempfile::tempdir()?;
    let work = scratch.path().join("work");
    crate::controller::private_dir(&work)?;
    let socket = scratch.path().join("connector.sock");
    let listener = UnixListener::bind(&socket)?;
    let mut options = Vec::new();
    sandbox::bind(&mut options, &work, Path::new(WORK), true);
    sandbox::bind(&mut options, &socket, Path::new(SOCKET), false);
    sandbox::bind(
        &mut options,
        &candidate.controller,
        Path::new(CONTROLLER),
        false,
    );
    options.extend(["--chdir".into(), WORK.into()]);
    let at = launch.options_end;
    launch.options_end += options.len();
    launch.args.splice(at..at, options);
    let state = Arc::new(Mutex::new(Evidence {
        steps: Steps::default(),
        session: None,
        continuation: None,
        challenge: Uuid::new_v4().simple().to_string(),
        nonce: Uuid::new_v4().simple().to_string(),
        call: None,
        has_served_probe: false,
        confirmation: None,
        is_active: false,
        is_invalid: false,
        text: String::new(),
        events: 0,
        completed: Arc::new(Notify::new()),
    }));
    let scenario = async {
        let resume = exchange(
            &candidate,
            state.clone(),
            scratch.path().to_owned(),
            run_id,
            None,
        )
        .await?;
        if let Some(id) = resume {
            exchange(
                &candidate,
                state.clone(),
                scratch.path().to_owned(),
                run_id,
                Some(id),
            )
            .await?;
        }
        Ok::<(), anyhow::Error>(())
    };
    let succeeded = tokio::select! {
        result=tokio::time::timeout(timeout,scenario)=>matches!(result,Ok(Ok(()))),
        _=bridge::serve(&listener,state.clone())=>false,
    };
    let mut proof = state
        .lock()
        .map_err(|_| anyhow::anyhow!("qualification unavailable"))?;
    let outcome = if succeeded && !proof.is_invalid && proof.steps.current().is_none() {
        Outcome::Passed
    } else {
        if let Some(step) = proof.steps.current() {
            *step = Outcome::Failed;
        } else {
            proof.steps.connector = Outcome::Failed;
        }
        Outcome::Failed
    };
    Ok(QualificationReceipt {
        schema_version: 1,
        run_id,
        source,
        binding,
        started_at_ms,
        finished_at_ms: crate::state::now_ms(),
        continuation: proof.continuation,
        steps: proof.steps.clone(),
        outcome,
    })
}

async fn exchange(
    candidate: &Candidate,
    state: Arc<Mutex<Evidence>>,
    directory: PathBuf,
    run_id: Uuid,
    resume: Option<SessionId>,
) -> Result<Option<SessionId>> {
    let mut child = tokio::process::Command::from(
        candidate
            .launch
            .launcher(&candidate.environment.variables())?,
    )
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .kill_on_drop(true)
    .spawn()?;
    let transport = ByteStreams::new(
        child.stdin.take().context("ACP input")?.compat_write(),
        child
            .stdout
            .take()
            .context("ACP output")?
            .take(MAX_JOURNAL as u64)
            .compat(),
    );
    let model = candidate.model.clone();
    let messages = state.clone();
    let permissions = state.clone();
    let result = Client
        .v1()
        .name("goblins")
        .on_receive_notification(
            async move |event: SessionNotification, _cx| {
                let mut proof = messages.lock().map_err(|_| Error::internal_error())?;
                if proof.update(event).is_none() {
                    proof.is_invalid = true;
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                let mut proof = permissions.lock().map_err(|_| Error::internal_error())?;
                let response = proof.allow(request, &directory, run_id).unwrap_or_else(|| {
                    proof.is_invalid = true;
                    RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled)
                });
                responder.respond(response)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, move |connection: ConnectionTo<Agent>| {
            converse(connection, state, resume, model)
        })
        .await;
    let _ = child.kill().await;
    result.map_err(|_| anyhow::anyhow!("qualification exchange failed"))
}

async fn converse(
    connection: ConnectionTo<Agent>,
    state: Arc<Mutex<Evidence>>,
    resume: Option<SessionId>,
    model: Option<String>,
) -> Result<Option<SessionId>, Error> {
    let init = connection
        .send_request(
            InitializeRequest::new(ProtocolVersion::V1).client_capabilities(client_capabilities()),
        )
        .block_task()
        .await?;
    if init.protocol_version != ProtocolVersion::V1 {
        return Err(Error::invalid_params());
    }
    let servers = vec![acp::bridge_server(
        Path::new(CONTROLLER),
        vec!["internal-qualification-bridge".into()],
    )];
    let can_load = init.agent_capabilities.load_session;
    let session = if let Some(id) = resume {
        if !can_load {
            return Err(Error::invalid_params());
        }
        let reply = connection
            .send_request(
                LoadSessionRequest::new(id.clone(), PathBuf::from(WORK)).mcp_servers(servers),
            )
            .block_task()
            .await?;
        acp::confirm_model(&connection, &id, reply.config_options, model.as_deref()).await?;
        id
    } else {
        let reply = connection
            .send_request(NewSessionRequest::new(PathBuf::from(WORK)).mcp_servers(servers))
            .block_task()
            .await?;
        let session = reply.session_id;
        acp::validate_session(&session)?;
        acp::confirm_model(
            &connection,
            &session,
            reply.config_options,
            model.as_deref(),
        )
        .await?;
        let (challenge, completed) = {
            let mut proof = state.lock().map_err(|_| Error::internal_error())?;
            proof.session = Some(session.clone());
            proof.continuation = Some(if can_load {
                Continuation::Load
            } else {
                Continuation::SameConnection
            });
            proof.steps.negotiate = Outcome::Passed;
            proof.is_active = true;
            (proof.challenge.clone(), proof.completed.clone())
        };
        let text = format!(
            "Remember this challenge: {challenge}\nStream just the challenge as text first. Request permission for the goblins {PROBE} tool with no arguments, call it once, then keep this prompt open until cancelled. Do nothing else."
        );
        let prompt = connection
            .send_request(PromptRequest::new(
                session.clone(),
                vec![ContentBlock::Text(TextContent::new(text))],
            ))
            .block_task();
        tokio::pin!(prompt);
        tokio::select! {
            biased;
            _=&mut prompt=>return Err(Error::invalid_params()),
            _=completed.notified()=>{}
        }
        acp::cancel(&connection, session.clone())?;
        let response = tokio::time::timeout(acp::CANCEL_GRACE, &mut prompt)
            .await
            .map_err(|_| Error::internal_error())??;
        if response.stop_reason != StopReason::Cancelled {
            return Err(Error::invalid_params());
        }
        {
            let mut proof = state.lock().map_err(|_| Error::internal_error())?;
            if proof.is_invalid {
                return Err(Error::invalid_params());
            }
            proof.is_active = false;
            proof.steps.cancel = Outcome::Passed;
        }
        if can_load {
            return Ok(Some(session));
        }
        session
    };
    let nonce = {
        let mut proof = state.lock().map_err(|_| Error::internal_error())?;
        proof.text.clear();
        proof.is_active = true;
        proof.nonce.clone()
    };
    let text = format!(
        "Stream just the remembered challenge first. Then call goblins {CONFIRM} once with nonce: {nonce}\nAppend just the returned confirmation to your answer."
    );
    let response = connection
        .send_request(PromptRequest::new(
            session,
            vec![ContentBlock::Text(TextContent::new(text))],
        ))
        .block_task()
        .await?;
    let mut proof = state.lock().map_err(|_| Error::internal_error())?;
    proof.is_active = false;
    if response.stop_reason != StopReason::EndTurn
        || proof.is_invalid
        || !proof.confirmation.as_ref().is_some_and(|confirmation| {
            proof
                .text
                .trim()
                .strip_prefix(&proof.challenge)
                .is_some_and(|tail| tail.trim() == confirmation)
        })
    {
        return Err(Error::invalid_params());
    }
    proof.steps.connector = Outcome::Passed;
    Ok(None)
}
