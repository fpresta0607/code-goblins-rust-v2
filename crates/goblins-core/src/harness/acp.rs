//! ACP v1 over the pinned SDK, inside the same Herdr-owned per-turn wrapper as
//! native drivers. The client opts into no filesystem or terminal callbacks.
use super::{
    Journal, LaunchDescriptor, MAX_EVENT_LINE, MAX_JOURNAL, Result, TurnReceipt, TurnState,
};
use crate::agents::{AgentFailure, FailureCategory, TurnFailureReport, from_agent_error};
use crate::harness::{
    ACTIVITY_FILE, COMPACTION_FILE, ChatActivity, ChatCompaction, ChatUsage, FAILURE_FILE,
    MAX_ACTIVITY_LABEL, PICTURE_FILE, PLAN_FILE, PlanReport, SandboxMode, USAGE_FILE,
    permission::{self, PermissionKind, PermissionOption, PermissionRequest},
};
use agent_client_protocol::{
    Agent, ByteStreams, Client, Error, Handled, JsonRpcMessage, UntypedMessage,
    schema::ProtocolVersion,
    v1::{
        ConnectionTo,
        schema::{
            CancelNotification, ClientCapabilities, ClientSessionCapabilities,
            CompactionCapabilities, ContentBlock, ImageContent, InitializeRequest,
            LoadSessionRequest, McpServer, McpServerStdio, NewSessionRequest, NoticeCapabilities,
            PlanCapabilities, PromptRequest, RequestPermissionOutcome, RequestPermissionRequest,
            RequestPermissionResponse, ResourceLink, SessionConfigKind, SessionConfigOption,
            SessionConfigOptionCategory, SessionConfigSelect, SessionConfigSelectOptions,
            SessionId, SessionModeState, SessionNotification, SetSessionConfigOptionRequest,
            SetSessionModeRequest, StopReason, SystemPrompt, SystemPromptMode, TextContent,
        },
    },
};
use anyhow::Context;
use serde_json::{Map, Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::io::AsyncReadExt;
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

const SETUP_TIMEOUT: Duration = Duration::from_secs(15);
pub(in crate::harness) const CANCEL_GRACE: Duration = Duration::from_secs(3);
const CANCEL_REQUEST: &str = "cancel-request.json";
const CANCEL_ADDRESS: &str = "cancel-address.json";

pub(in crate::harness) fn request_cancel(directory: &Path, turn_id: &str) -> Result<bool> {
    let request = directory.join(CANCEL_REQUEST);
    let now = crate::state::now_ms();
    let requested_at = if request.try_exists()? {
        super::read_private::<i64>(&request, 64)?
    } else {
        crate::controller::write_json(&request, &now)?;
        now
    };
    if !(0..7000).contains(&now.saturating_sub(requested_at)) {
        return Ok(false);
    }
    for pending in permission::pending(directory, turn_id)? {
        permission::close(directory, &pending.id)?;
    }
    let address = directory.join(CANCEL_ADDRESS);
    if address.try_exists()? && !directory.join("result.json").try_exists()? {
        let path: PathBuf = super::read_private(&address, 4096)?;
        let signal = std::os::unix::net::UnixDatagram::unbound()?;
        signal.set_nonblocking(true)?;
        if let Err(error) = signal.send_to(b"cancel", path)
            && !matches!(
                error.kind(),
                std::io::ErrorKind::NotFound
                    | std::io::ErrorKind::ConnectionRefused
                    | std::io::ErrorKind::WouldBlock
            )
        {
            return Err(error.into());
        }
    }
    Ok(true)
}
const NO_PICTURES: &str =
    "it does not take pictures, so nothing was sent; remove the picture and send again";
const MAX_FINAL_TEXT: usize = MAX_EVENT_LINE / 8;
const MAX_EVENT_TEXT: usize = MAX_EVENT_LINE / 8;
const MAX_LABEL: usize = 1024;
const MAX_ITEMS: usize = 64;
const MAX_COMMANDS: usize = 512;

pub(crate) fn client_capabilities() -> ClientCapabilities {
    ClientCapabilities::new()
        .session(
            ClientSessionCapabilities::new()
                .compaction(CompactionCapabilities::new())
                .notices(NoticeCapabilities::new()),
        )
        .plan(PlanCapabilities::new())
}

struct AcpOutput {
    has_instructions: bool,
    config: Option<Value>,
    journal: Journal,
    final_text: Option<String>,
    /// The agent said or did something after the prompt was sent.
    answered: bool,
    directory: PathBuf,
    pictures: usize,
    has_plan: bool,
    edits: crate::overlap::ReportedEdits,
}

pub(super) async fn run(
    descriptor: &LaunchDescriptor,
    directory: &Path,
    mut journal: Journal,
) -> Result<i32> {
    let launch = crate::harness::sandbox::prepare(
        descriptor,
        descriptor.options.acp_arguments.clone(),
        &[],
    )?;
    let owner = descriptor.delivered.resolve().await?;
    let (mut command, mut secrets) =
        super::launch_command(&launch, &descriptor.environment, Some(&owner), || {
            let mut command = crate::agents::async_agent_process(&launch.executable);
            command.args(&launch.args);
            crate::child_process::inherit(command.as_std_mut(), &descriptor.environment.inherit);
            command
        })?;
    command
        .current_dir(&descriptor.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    secrets.extend(owner.into_secret_values());
    journal.scrubber = crate::secrets::Scrubber::new(&secrets);
    journal.emit("started", None, json!({"kind": descriptor.kind}))?;
    journal.session_id = None;
    let output = Arc::new(Mutex::new(AcpOutput {
        has_instructions: descriptor.instructions.is_some(),
        config: None,
        journal,
        final_text: Some(String::new()),
        answered: false,
        directory: directory.to_owned(),
        pictures: 0,
        has_plan: false,
        edits: crate::overlap::ReportedEdits::new(
            descriptor.cwd.clone(),
            descriptor.turn_id.clone(),
        ),
    }));
    let prompt_attempted = Arc::new(AtomicBool::new(false));
    let trouble = Arc::new(Mutex::new(None));
    let mut unstarted = None;
    let mut exit = None;
    let result = match command.spawn() {
        Ok(mut child) => {
            let transport = ByteStreams::new(
                child
                    .stdin
                    .take()
                    .context("ACP stdin unavailable")?
                    .compat_write(),
                child
                    .stdout
                    .take()
                    .context("ACP stdout unavailable")?
                    .take(MAX_JOURNAL as u64)
                    .compat(),
            );
            let result = exchange(
                descriptor,
                directory,
                transport,
                output.clone(),
                prompt_attempted.clone(),
                trouble.clone(),
            )
            .await;
            // The prompt reply is authoritative. A conforming adapter exits
            // when stdin closes. Bound the wait if an adapter ignores EOF.
            match tokio::time::timeout(CANCEL_GRACE, child.wait()).await {
                Ok(status) => exit = status.ok(),
                Err(_) => {
                    let _ = child.kill().await;
                }
            }
            result
        }
        Err(error) => {
            unstarted = Some(error.kind());
            Err(Error::internal_error())
        }
    };
    let mut output = output
        .lock()
        .map_err(|_| anyhow::anyhow!("ACP event journal unavailable"))?;
    output.journal.flush_streams()?;
    let scrubber = output.journal.scrubber.clone();
    let trouble = trouble.lock().ok().and_then(|mut trouble| trouble.take());
    // Why the turn stopped, when the agent, its provider or the wait for it
    // says so, and whether the agent itself answered with that reason.
    let explained = match (&result, unstarted, trouble) {
        (Ok(_), _, _) => None,
        (Err(_), Some(std::io::ErrorKind::NotFound), _) => Some((
            AgentFailure::new(
                FailureCategory::NotInstalled,
                "the agent's program was not found where it was installed",
            ),
            true,
        )),
        (Err(_), Some(kind), _) => Some((
            AgentFailure::new(
                FailureCategory::Crashed,
                &format!("the agent could not be started: {kind}"),
            ),
            true,
        )),
        (Err(_), None, Some(Trouble::NoPictures)) => Some((
            AgentFailure::new(FailureCategory::Unsupported, NO_PICTURES),
            false,
        )),
        (Err(_), None, Some(Trouble::TimedOut)) => Some((
            AgentFailure::new(
                FailureCategory::TimedOut,
                "the agent did not answer within the time it was given",
            ),
            false,
        )),
        (Err(_), None, Some(Trouble::Agent(error))) if connection_ended(&error) => Some((
            AgentFailure::new(
                FailureCategory::Crashed,
                &match exit.and_then(|status| status.code()) {
                    Some(code) => format!("the agent exited with status {code}"),
                    None => "the agent's connection ended".into(),
                },
            ),
            false,
        )),
        (Err(_), None, Some(Trouble::Agent(error))) => {
            let mut data = error.data.clone();
            if let Some(data) = &mut data {
                scrubber.scrub_json(data);
            }
            Some((
                from_agent_error(
                    i32::from(error.code),
                    &scrubber.scrub(&error.message),
                    data.as_ref(),
                ),
                true,
            ))
        }
        (Err(_), None, None) => None,
    }
    .map(|(mut failure, answered)| {
        failure.message = scrubber.scrub(&failure.message);
        (failure, answered)
    });
    let answered = explained.as_ref().is_some_and(|(_, answered)| *answered);
    let (state, error) = match result {
        Ok(StopReason::EndTurn) => (TurnState::Completed, None),
        Ok(StopReason::Cancelled) if !prompt_attempted.load(Ordering::Acquire) => (
            TurnState::Cancelled, Some("Cancelled before the ACP prompt was sent.".to_owned())
        ),
        Ok(StopReason::Cancelled) => (
            TurnState::Cancelled,
            Some("ACP adapter confirmed cancellation.".to_owned()),
        ),
        Ok(StopReason::Refusal) => (
            TurnState::Failed,
            Some("ACP adapter refused to complete the turn.".to_owned()),
        ),
        Ok(_) => (
            TurnState::Failed,
            Some("ACP adapter ended the turn before completing it.".to_owned()),
        ),
        // An error the agent gave in reply to the prompt is an outcome. A
        // reply that never came is not, and the turn stays uncertain.
        Err(_) if prompt_attempted.load(Ordering::Acquire) && !answered => (
            TurnState::Uncertain,
            Some(
                "ACP transport ended without an authoritative prompt reply. Inspect partial work before continuing."
                    .to_owned(),
            ),
        ),
        Err(_) => (
            TurnState::Failed,
            Some(match &explained {
                Some((failure, _)) => failure.sentence(),
                None => "Could not initialize, load, or configure the ACP session. Check the adapter, account, and supported session options.".to_owned(),
            }),
        ),
    };
    if state == TurnState::Completed
        && let Some(text) = output
            .final_text
            .take()
            .filter(|text| !text.trim().is_empty())
    {
        output.journal.emit("message", Some(text), json!({}))?;
    }
    // The agent's completion signal stands. A turn in which it said and
    // did nothing is still shown as one that brought no answer.
    let explained = explained.map(|(failure, _)| failure).or_else(|| {
        (state == TurnState::Completed && !output.answered).then(|| {
            AgentFailure::new(
                FailureCategory::NoAnswer,
                "the agent sent no answer and reported no reason; if its provider refused the request, the agent did not say so",
            )
        })
    });
    let journal = &mut output.journal;
    if let Some(failure) = explained {
        // One typed event, and the same record beside the journal for the
        // controller to put on the turn.
        journal.emit(
            "agent_failure",
            None,
            json!({
                "category": failure.category,
                "message": failure.message,
                "retry_at_ms": failure.retry_at_ms
            }),
        )?;
        crate::controller::write_json(
            &directory.join(FAILURE_FILE),
            &TurnFailureReport {
                turn_id: descriptor.turn_id.clone(),
                failure,
            },
        )?;
    }
    let receipt = TurnReceipt {
        version: 1,
        turn_id: descriptor.turn_id.clone(),
        state,
        provider_session_id: journal
            .session_id
            .clone()
            .or_else(|| descriptor.resume_id.clone()),
        exit_code: None,
        error,
    };
    journal.finish(&receipt)?;
    crate::controller::write_json(&directory.join("result.json"), &receipt)?;
    Ok(if state == TurnState::Completed { 0 } else { 1 })
}

/// What stopped an exchange, as far as the agent or the wait for it explains.
enum Trouble {
    /// The error a request to the agent ended with.
    Agent(Error),
    TimedOut,
    NoPictures,
}

fn heard(trouble: &Mutex<Option<Trouble>>, error: Error) -> Error {
    if let Ok(mut trouble) = trouble.lock() {
        *trouble = Some(Trouble::Agent(error.clone()));
    }
    error
}

fn waited(trouble: &Mutex<Option<Trouble>>) -> Error {
    if let Ok(mut trouble) = trouble.lock() {
        *trouble = Some(Trouble::TimedOut);
    }
    Error::internal_error()
}

pub(in crate::harness) fn validate_session(session: &SessionId) -> std::result::Result<(), Error> {
    if session.0.is_empty() || session.0.len() > 256 || session.0.contains('\0') {
        return Err(Error::invalid_params());
    }
    Ok(())
}

fn bind_session(output: &Mutex<AcpOutput>, session: &SessionId) -> std::result::Result<(), Error> {
    validate_session(session)?;
    let mut output = output.lock().map_err(|_| Error::internal_error())?;
    let journal = &mut output.journal;
    let id = session.0.to_string();
    journal
        .emit("session", None, json!({"id": id}))
        .map_err(|_| Error::internal_error())?;
    journal.session_id = Some(id);
    journal.file.sync_all().map_err(|_| Error::internal_error())
}

/// The SDK made this error itself because the agent's connection ended; the
/// agent did not send it. The pinned SDK marks those, and words the rest.
fn connection_ended(error: &Error) -> bool {
    agent_client_protocol::is_connection_terminated(error)
        || agent_client_protocol::is_incoming_transport_closed(error)
        || (i32::from(error.code) == -32603
            && error
                .data
                .as_ref()
                .and_then(Value::as_str)
                .is_some_and(|data| {
                    data.contains("never received")
                        || data.contains("failed to send outgoing request")
                }))
}

pub(in crate::harness) fn cancel(
    connection: &ConnectionTo<Agent>,
    session: SessionId,
) -> std::result::Result<(), Error> {
    connection.send_notification(CancelNotification::new(session))?;
    Ok(())
}

pub(in crate::harness) fn bridge_server(command: &Path, args: Vec<String>) -> McpServer {
    McpServer::Stdio(McpServerStdio::new("goblins", command).args(args))
}

async fn exchange(
    descriptor: &LaunchDescriptor,
    directory: &Path,
    transport: impl agent_client_protocol::ConnectTo<Client>,
    output: Arc<Mutex<AcpOutput>>,
    prompt_attempted: Arc<AtomicBool>,
    trouble: Arc<Mutex<Option<Trouble>>>,
) -> std::result::Result<StopReason, Error> {
    let messages = output.clone();
    let permissions = output.clone();
    let permission_directory = directory.to_owned();
    let cancelled = directory.join(CANCEL_REQUEST);
    let control = tempfile::tempdir_in("/tmp").map_err(|_| Error::internal_error())?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(control.path(), std::fs::Permissions::from_mode(0o700))
        .map_err(|_| Error::internal_error())?;
    let path = control.path().join("stop");
    let signal = tokio::net::UnixDatagram::bind(&path).map_err(|_| Error::internal_error())?;
    crate::controller::write_json(&directory.join(CANCEL_ADDRESS), &path)
        .map_err(|_| Error::internal_error())?;
    let permission_active = Arc::new(AtomicBool::new(false));
    let prompt_active = permission_active.clone();
    let permission_held = Arc::new(AtomicBool::new(false));
    let prompt_held = permission_held.clone();
    let allow_owner = descriptor.options.sandbox.mode == SandboxMode::ProjectWrite
        && !descriptor.options.restricted_review;
    let cwd = descriptor.cwd.clone();
    let resume = descriptor.resume_id.clone().map(SessionId::new);
    let instructions = descriptor.instructions.clone();
    let prompt = descriptor.text.clone();
    let with_pictures = attachment_blocks(descriptor, true);
    let as_links = attachment_blocks(descriptor, false);
    let carries_picture = descriptor.attachments.iter().any(|file| {
        file.is_current && matches!(file.media_type.as_deref(), Some("image/png" | "image/jpeg"))
    });
    let mode = descriptor.options.acp_mode.clone();
    let model = descriptor.model.clone();
    let effort = descriptor.options.effort.map(|effort| effort.as_str());
    let prompt_timeout = Duration::from_secs(descriptor.options.timeout_seconds.unwrap_or(3600));
    let servers = descriptor
        .options
        .mcp_bridge
        .as_ref()
        .map(|bridge| bridge_server(&bridge.command, bridge.args.clone()))
        .into_iter()
        .collect::<Vec<_>>();
    Client
        .v1()
        .name("goblins")
        .on_receive_notification(
            // Received untyped: the SDK discards a typed notification it
            // cannot parse, and no session update may vanish unrecorded.
            async move |notification: UntypedMessage, cx| {
                if !SessionNotification::matches_method(notification.method()) {
                    return Ok(Handled::No {
                        message: (notification, cx),
                        retry: false,
                    });
                }
                let mut output = messages.lock().map_err(|_| Error::internal_error())?;
                record_update(&mut output, &notification).map_err(|_| Error::internal_error())?;
                Ok(Handled::Yes)
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                let response = resolve_permission(
                    &request,
                    &permissions,
                    &permission_directory,
                    &permission_active,
                    &permission_held,
                    allow_owner,
                )
                .await;
                responder.respond(response)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, |connection: ConnectionTo<Agent>| async move {
            let mut takes_pictures = false;
            let mut first_block = None;
            let (session, mut settings) = tokio::time::timeout(SETUP_TIMEOUT, async {
                let client = client_capabilities();
                let init = connection
                    .send_request(
                        InitializeRequest::new(ProtocolVersion::V1)
                            .client_capabilities(client.clone()),
                    )
                    .block_task()
                    .await
                    .map_err(|error| heard(&trouble, error))?;
                if init.protocol_version != ProtocolVersion::V1 {
                    return Err(Error::invalid_params());
                }
                takes_pictures = init.agent_capabilities.prompt_capabilities.image;
                {
                    let mut output = output.lock().map_err(|_| Error::internal_error())?;
                    let advertised =
                        serde_json::to_value(&init).map_err(|_| Error::invalid_params())?;
                    output
                        .journal
                        .emit(
                            "acp_capabilities",
                            None,
                            capability_snapshot(&advertised, &client, allow_owner),
                        )
                        .map_err(|_| Error::internal_error())?;
                }
                if !takes_pictures && carries_picture {
                    if let Ok(mut trouble) = trouble.lock() {
                        *trouble = Some(Trouble::NoPictures);
                    }
                    return Err(Error::invalid_params());
                }
                let mut system_prompt = None;
                if let Some(instructions) = instructions {
                    let parts = std::iter::once(instructions.role)
                        .chain(instructions.owner_rules)
                        .collect::<Vec<_>>();
                    if init
                        .agent_capabilities
                        .session_capabilities
                        .system_prompt
                        .is_some()
                    {
                        let blocks = parts
                            .into_iter()
                            .map(|part| ContentBlock::Text(TextContent::new(part)))
                            .collect();
                        system_prompt =
                            Some(SystemPrompt::new(blocks).mode(SystemPromptMode::Append));
                    } else if resume.is_none() {
                        first_block =
                            Some(ContentBlock::Text(TextContent::new(parts.join("\n\n"))));
                    }
                }
                let (bound, binding) = tokio::sync::oneshot::channel();
                let bound_output = output.clone();
                let bound_trouble = trouble.clone();
                if let Some(id) = resume {
                    if !init.agent_capabilities.load_session {
                        return Err(Error::invalid_params());
                    }
                    connection
                        .send_request(
                            LoadSessionRequest::new(id.clone(), cwd)
                                .mcp_servers(servers)
                                .system_prompt(system_prompt),
                        )
                        .on_receiving_result(async move |reply| {
                            let _ = bound.send(match reply {
                                Ok(response) => bind_session(&bound_output, &id).map(|()| {
                                    (
                                        id,
                                        SessionSettings {
                                            options: response.config_options.unwrap_or_default(),
                                            modes: response.modes,
                                        },
                                    )
                                }),
                                Err(error) => Err(heard(&bound_trouble, error)),
                            });
                            Ok(())
                        })?;
                } else {
                    connection
                        .send_request(
                            NewSessionRequest::new(cwd)
                                .mcp_servers(servers)
                                .system_prompt(system_prompt),
                        )
                        .on_receiving_result(async move |reply| {
                            let _ = bound.send(match reply {
                                Ok(response) => bind_session(&bound_output, &response.session_id)
                                    .map(|()| {
                                        (
                                            response.session_id,
                                            SessionSettings {
                                                options: response
                                                    .config_options
                                                    .unwrap_or_default(),
                                                modes: response.modes,
                                            },
                                        )
                                    }),
                                Err(error) => Err(heard(&bound_trouble, error)),
                            });
                            Ok(())
                        })?;
                }
                binding.await.map_err(|_| Error::internal_error())?
            })
            .await
            .map_err(|_| waited(&trouble))??;
            if model.is_some() || effort.is_some() || mode.is_some() {
                tokio::time::timeout(
                    SETUP_TIMEOUT,
                    configure(
                        &connection,
                        &session,
                        &mut settings,
                        mode.as_deref(),
                        model.as_deref(),
                        effort,
                        &trouble,
                    ),
                )
                .await
                .map_err(|_| waited(&trouble))??;
                output
                    .lock()
                    .map_err(|_| Error::internal_error())?
                    .journal
                    .emit(
                        "configuration",
                        None,
                        json!({"model": model, "effort": effort, "mode": mode}),
                    )
                    .map_err(|_| Error::internal_error())?;
            }
            // Publish only the final provider-reported configuration returned
            // by session/new, session/load or the confirmed setup operation.
            // This is an observation, never a new configuration command.
            {
                let mut output = output.lock().map_err(|_| Error::internal_error())?;
                let snapshot = settings
                    .snapshot("setup")
                    .map_err(|_| Error::internal_error())?;
                output
                    .journal
                    .emit("acp_config_options", None, snapshot.clone())
                    .map_err(|_| Error::internal_error())?;
                output.config = Some(snapshot);
            }
            let attached = if takes_pictures {
                with_pictures
            } else {
                as_links
            }
            .map_err(|_| Error::internal_error())?;
            if cancelled
                .try_exists()
                .map_err(|_| Error::internal_error())?
            {
                return Ok(StopReason::Cancelled);
            }
            prompt_attempted.store(true, Ordering::Release);
            prompt_active.store(true, Ordering::Release);
            let prompt = connection
                .send_request(PromptRequest::new(
                    session.clone(),
                    first_block
                        .into_iter()
                        .chain([ContentBlock::Text(TextContent::new(prompt))])
                        .chain(attached)
                        .collect(),
                ))
                .block_task();
            tokio::pin!(prompt);
            let mut deadline = tokio::time::Instant::now() + prompt_timeout;
            let finished = loop {
                let mut message = [0_u8; 6];
                tokio::select! {
                    biased;
                    response=tokio::time::timeout_at(deadline,&mut prompt)=>match response {
                        Ok(response) => break Some(response),
                        Err(_) if prompt_held.load(Ordering::Acquire) => {
                            deadline = tokio::time::Instant::now()
                                + Duration::from_millis(permission::WAIT_MS as u64);
                        }
                        Err(_) => break None,
                    },
                    received=signal.recv(&mut message)=>{
                        received.map_err(|_|Error::internal_error())?;
                        if cancelled.try_exists().map_err(|_|Error::internal_error())? {
                            break None;
                        }
                    }
                }
            };
            let response = match finished {
                Some(response) => {
                    prompt_active.store(false, Ordering::Release);
                    response.map_err(|error| heard(&trouble, error))?
                }
                None => {
                    prompt_active.store(false, Ordering::Release);
                    cancel(&connection, session)?;
                    tokio::time::timeout(CANCEL_GRACE, &mut prompt)
                        .await
                        .map_err(|_| waited(&trouble))?
                        .map_err(|error| heard(&trouble, error))?
                }
            };
            Ok(response.stop_reason)
        })
        .await
}

// The exact offered IDs remain in memory; the durable inbox contains only
// bounded, redacted display metadata and indices for this one SDK request.
type PermissionIds = Vec<(usize, String)>;

struct PreparedPermission {
    record: PermissionRequest,
    ids: PermissionIds,
}

pub(in crate::harness) fn permission_options(
    wire: &Value,
    safe_text: impl Fn(&str) -> String,
) -> Option<(PermissionIds, Vec<PermissionOption>)> {
    let options = wire.get("options")?.as_array()?;
    if options.len() > 16 {
        return None;
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut ids = Vec::new();
    let mut display = Vec::new();
    for (index, option) in options.iter().enumerate() {
        let id = option.get("optionId")?.as_str()?;
        if id.is_empty() || id.len() > 256 || id.chars().any(char::is_control) || !seen.insert(id) {
            return None;
        }
        let kind = match option.get("kind")?.as_str()? {
            "allow_once" => PermissionKind::AllowOnce,
            "reject_once" => PermissionKind::RejectOnce,
            _ => continue,
        };
        ids.push((index, id.to_owned()));
        display.push(PermissionOption {
            index,
            kind,
            label: safe_text(option.get("name")?.as_str()?),
        });
    }
    if display.is_empty() {
        return None;
    }
    Some((ids, display))
}

fn open_permission(
    request: &RequestPermissionRequest,
    output: &Mutex<AcpOutput>,
    directory: &Path,
    active: &AtomicBool,
    allow_owner: bool,
) -> Option<PreparedPermission> {
    let mut output = output.lock().ok()?;
    let journal = &mut output.journal;
    if Some(request.session_id.0.as_ref()) != journal.session_id.as_deref() {
        return None;
    }
    if !allow_owner || !active.load(Ordering::Acquire) || directory.join(CANCEL_REQUEST).exists() {
        let _ = journal.emit(
            "permission_denied",
            Some("Permission requests require a live, contained writable ACP turn.".into()),
            json!({}),
        );
        return None;
    }
    let wire = serde_json::to_value(request).ok()?;
    let safe_text = |value: &str| -> String {
        journal
            .scrubber
            .scrub(value)
            .chars()
            .filter(|c| !c.is_control())
            .take(256)
            .collect()
    };
    let tool = wire.get("toolCall")?;
    let title = safe_text(tool.get("title")?.as_str()?);
    if title.trim().is_empty() {
        return None;
    }
    let kind = tool
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let (ids, display) = permission_options(&wire, safe_text)?;
    let now = crate::state::now_ms();
    let record = PermissionRequest {
        id: uuid::Uuid::new_v4().to_string(),
        turn_id: journal.turn_id.clone(),
        title,
        tool_kind: safe_text(kind),
        options: display,
        created_at_ms: now,
        expires_at_ms: now + permission::WAIT_MS,
    };
    permission::create(directory, &record).ok()?;
    if journal
        .emit(
            "permission_requested",
            None,
            json!({"id":record.id,"title":record.title}),
        )
        .is_err()
    {
        let _ = permission::close(directory, &record.id);
        return None;
    }
    Some(PreparedPermission { record, ids })
}

async fn resolve_permission(
    request: &RequestPermissionRequest,
    output: &Mutex<AcpOutput>,
    directory: &Path,
    active: &AtomicBool,
    held: &AtomicBool,
    allow_owner: bool,
) -> RequestPermissionResponse {
    let cancelled = || RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled);
    let Some(PreparedPermission { record, ids }) =
        open_permission(request, output, directory, active, allow_owner)
    else {
        return cancelled();
    };
    let selected = loop {
        if !active.load(Ordering::Acquire) || directory.join(CANCEL_REQUEST).exists() {
            break None;
        }
        match permission::deadline(directory, &record) {
            Ok(Some(deadline)) if crate::state::now_ms() >= deadline => break None,
            Ok(deadline) => held.store(deadline.is_none(), Ordering::Release),
            Err(_) => break None,
        }
        match permission::decision(directory, &record.id) {
            Ok(Some(choice)) => break choice.option_index,
            Ok(None) => tokio::time::sleep(Duration::from_millis(200)).await,
            Err(_) => break None,
        }
    };
    held.store(false, Ordering::Release);
    // Recheck after observing a durable choice; a cancelled/expired request
    // never authorizes a new turn. Close before dispatching any selected option.
    let selected = selected.filter(|_| {
        active.load(Ordering::Acquire)
            && permission::is_open(directory, &record).is_ok_and(|is_open| is_open)
    });
    if permission::close(directory, &record.id).is_err() {
        return cancelled();
    }
    let response = selected
        .and_then(|index| ids.iter().find(|(i, _)| *i == index))
        .and_then(|(_, id)| {
            // The SDK deserializes the stable v1 typed response; do not
            // construct or send a second independent JSON-RPC message.
            serde_json::from_value::<RequestPermissionResponse>(json!({
                "outcome": {"outcome": "selected", "optionId": id}
            }))
            .ok()
        });
    let Ok(mut output) = output.lock() else {
        return cancelled();
    };
    if output
        .journal
        .emit(
            "permission_response",
            None,
            json!({
                "id": record.id, "option_index": if response.is_some() { selected } else { None },
                "disposition": if response.is_some() { "selection_prepared" } else { "cancelled" }
            }),
        )
        .is_err()
    {
        return cancelled();
    }
    if active.load(Ordering::Acquire) && !directory.join(CANCEL_REQUEST).exists() {
        response.unwrap_or_else(cancelled)
    } else {
        cancelled()
    }
}

#[cfg(all(test, target_os = "linux"))]
async fn create_terminal(
    authority: &crate::harness::terminal::Authority,
    request: agent_client_protocol::v1::schema::CreateTerminalRequest,
    output: &Mutex<AcpOutput>,
    directory: &Path,
    active: &AtomicBool,
    held: &AtomicBool,
) -> anyhow::Result<tokio::process::Child> {
    let (command, permission) = {
        let state = output
            .lock()
            .map_err(|_| anyhow::anyhow!("terminal session unavailable"))?;
        anyhow::ensure!(
            active.load(Ordering::Acquire)
                && state.journal.session_id.as_deref() == Some(request.session_id.0.as_ref()),
            "inactive terminal session"
        );
        authority.prepare(request, &state.journal.scrubber)?
    };
    let response = resolve_permission(&permission, output, directory, active, held, true).await;
    anyhow::ensure!(
        active.load(Ordering::Acquire) && !directory.join(CANCEL_REQUEST).try_exists()?,
        "terminal cancelled"
    );
    command.spawn(response)
}

pub(crate) struct SessionSettings {
    pub options: Vec<SessionConfigOption>,
    pub modes: Option<SessionModeState>,
}

impl SessionSettings {
    fn has_mode_option(&self) -> bool {
        self.options
            .iter()
            .any(|option| option.category == Some(SessionConfigOptionCategory::Mode))
    }

    pub(crate) fn snapshot(&self, source: &str) -> serde_json::Result<Value> {
        let mut options = self
            .options
            .iter()
            .map(serde_json::to_value)
            .collect::<serde_json::Result<Vec<_>>>()?;
        if !self.has_mode_option()
            && let Some(modes) = &self.modes
        {
            let choices = modes
                .available_modes
                .iter()
                .map(|mode| json!({"value": mode.id, "name": mode.name}))
                .collect::<Vec<_>>();
            options.push(json!({"type":"select", "category":"mode", "currentValue":modes.current_mode_id, "options":choices}));
        }
        Ok(config_snapshot(&options, source))
    }
}

pub(crate) fn current_mode(snapshot: &mut Value, id: &str) -> bool {
    if id.is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
        return false;
    }
    if let Some(mode) = snapshot["options"].as_array_mut().and_then(|options| {
        options
            .iter_mut()
            .find(|option| option["category"] == "mode")
    }) {
        let name = mode["choices"]
            .as_array()
            .and_then(|choices| choices.iter().find(|choice| choice["value"] == id))
            .map(|choice| choice["name"].clone())
            .unwrap_or_else(|| json!(id));
        mode["selected"] = json!(id);
        mode["selected_name"] = name;
        return true;
    }
    false
}

pub(in crate::harness) async fn confirm_model(
    connection: &ConnectionTo<Agent>,
    session: &SessionId,
    options: Option<Vec<SessionConfigOption>>,
    model: Option<&str>,
) -> std::result::Result<(), Error> {
    if model.is_some() {
        let mut settings = SessionSettings {
            options: options.unwrap_or_default(),
            modes: None,
        };
        configure(
            connection,
            session,
            &mut settings,
            None,
            model,
            None,
            &Mutex::new(None),
        )
        .await?;
    }
    Ok(())
}

async fn configure(
    connection: &ConnectionTo<Agent>,
    session: &SessionId,
    settings: &mut SessionSettings,
    mut mode: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
    trouble: &Mutex<Option<Trouble>>,
) -> std::result::Result<(), Error> {
    use SessionConfigOptionCategory::{Mode, Model, ThoughtLevel};
    if let Some(id) = mode
        && !settings.has_mode_option()
    {
        let modes = settings.modes.as_mut().ok_or_else(Error::invalid_params)?;
        let offered = modes
            .available_modes
            .iter()
            .find(|entry| entry.id.0.as_ref() == id)
            .ok_or_else(Error::invalid_params)?;
        if modes.current_mode_id != offered.id {
            connection
                .send_request(SetSessionModeRequest::new(
                    session.clone(),
                    offered.id.clone(),
                ))
                .block_task()
                .await
                .map_err(|error| heard(trouble, error))?;
            modes.current_mode_id = offered.id.clone();
        }
        mode = None;
    }
    let wanted = [(Mode, mode), (Model, model), (ThoughtLevel, effort)];
    let options = &mut settings.options;
    for (category, value) in &wanted {
        let Some(value) = value else { continue };
        let (option, current) =
            selection(options, category, value).ok_or_else(Error::invalid_params)?;
        if current.current_value.0.as_ref() != *value {
            *options = connection
                .send_request(SetSessionConfigOptionRequest::new(
                    session.clone(),
                    option.id.clone(),
                    *value,
                ))
                .block_task()
                .await
                .map_err(|error| heard(trouble, error))?
                .config_options;
        }
    }
    // Selectors can change one another. Trust the last confirmed full state
    // before sending a prompt, including when the final setting changes model.
    for (category, value) in wanted {
        if let Some(value) = value
            && selection(options, &category, value)
                .is_none_or(|(_, selected)| selected.current_value.0.as_ref() != value)
        {
            return Err(Error::invalid_params());
        }
    }
    Ok(())
}

fn selection<'a>(
    options: &'a [SessionConfigOption],
    category: &SessionConfigOptionCategory,
    value: &str,
) -> Option<(&'a SessionConfigOption, &'a SessionConfigSelect)> {
    options.iter().find_map(|option| {
        if option.category.as_ref() != Some(category) {
            return None;
        }
        let SessionConfigKind::Select(select) = &option.kind else {
            return None;
        };
        let has_value = |choice: &agent_client_protocol::v1::schema::SessionConfigSelectOption| {
            choice.value.0.as_ref() == value
        };
        let supported = match &select.options {
            SessionConfigSelectOptions::Ungrouped(choices) => choices.iter().any(has_value),
            SessionConfigSelectOptions::Grouped(groups) => groups
                .iter()
                .flat_map(|group| &group.options)
                .any(has_value),
            _ => false,
        };
        supported.then_some((option, select))
    })
}

/// One journal event's allowance for agent-supplied strings. JSON escaping can
/// grow a string sixfold, so this keeps every line under MAX_EVENT_LINE.
struct Budget {
    left: usize,
    clipped: bool,
}

impl Budget {
    fn new() -> Self {
        Self {
            left: MAX_EVENT_TEXT,
            clipped: false,
        }
    }

    fn take(&mut self, text: &str, limit: usize) -> String {
        let mut end = text.len().min(limit).min(self.left);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.clipped |= end < text.len();
        self.left -= end;
        text[..end].to_owned()
    }

    fn text(&mut self, value: &Value) -> Value {
        value
            .as_str()
            .map_or(Value::Null, |text| self.take(text, usize::MAX).into())
    }

    /// Copies the named wire strings under their journal names. An explicit
    /// null is kept because ACP uses it to clear a value.
    fn labels(&mut self, source: &Value, fields: &[(&str, &str)]) -> Map<String, Value> {
        let mut data = Map::new();
        for (wire, name) in fields {
            match source.get(*wire) {
                Some(Value::Null) => {
                    data.insert((*name).to_owned(), Value::Null);
                }
                Some(Value::String(text)) => {
                    data.insert((*name).to_owned(), self.take(text, MAX_LABEL).into());
                }
                _ => {}
            }
        }
        data
    }

    fn list<'a>(&mut self, value: &'a Value, limit: usize) -> &'a [Value] {
        let items = value.as_array().map_or(&[][..], Vec::as_slice);
        self.clipped |= items.len() > limit;
        &items[..items.len().min(limit)]
    }
}

// Every update for the bound session reaches the journal. One the pinned SDK
// cannot parse is recorded by kind only, because its fields are unvalidated.
fn record_update(output: &mut AcpOutput, notification: &UntypedMessage) -> Result<()> {
    let params = notification.params();
    let session = params.get("sessionId").and_then(Value::as_str);
    if session.is_none() || session != output.journal.session_id.as_deref() {
        return Ok(());
    }
    match SessionNotification::parse_message(notification.method(), params) {
        Ok(parsed) => {
            let mut update = serde_json::to_value(parsed.update)?;
            output.journal.scrubber.scrub_json(&mut update);
            report_for_shows(output, &update)?;
            if output.edits.observe(&update) {
                crate::controller::write_json(
                    &output.directory.join(crate::overlap::EDITS_FILE),
                    output.edits.report(),
                )?;
            }
            project_update(output, &update)
        }
        Err(_) => unhandled(&mut output.journal, &params["update"], false),
    }
}

fn attachment_blocks(
    descriptor: &LaunchDescriptor,
    takes_pictures: bool,
) -> anyhow::Result<Vec<ContentBlock>> {
    use base64::Engine;
    descriptor
        .attachments
        .iter()
        .filter(|file| file.is_current)
        .map(|file| match file.media_type.as_deref() {
            Some(media_type @ ("image/png" | "image/jpeg")) if takes_pictures => {
                let bytes = file.picture_bytes()?;
                let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                Ok(ContentBlock::Image(ImageContent::new(data, media_type)))
            }
            _ => {
                let uri = url::Url::from_file_path(descriptor.attached_path(file))
                    .map_err(|()| anyhow::anyhow!("an attached file needs an absolute path"))?;
                Ok(ContentBlock::ResourceLink(ResourceLink::new(
                    file.name.clone(),
                    uri.as_str(),
                )))
            }
        })
        .collect()
}

fn plain_line(text: &str, max: usize) -> Option<String> {
    let line = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .map(|word| {
            word.chars()
                .filter(|c| !crate::shows::is_hidden(*c))
                .collect::<String>()
        })
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut used = 0;
    let end = line
        .char_indices()
        .find_map(|(at, character)| {
            used += character.len_utf16();
            (used > max).then_some(at)
        })
        .unwrap_or(line.len());
    (end > 0).then(|| line[..end].to_owned())
}

fn keep_picture(output: &mut AcpOutput, block: &Value) -> Result<()> {
    use base64::Engine;
    let policy = &crate::shows::POLICY;
    let data = block["data"]
        .as_str()
        .filter(|data| data.len() <= policy.picture_bytes.div_ceil(3) * 4);
    let is_picture = block["type"] == "image"
        && matches!(block["mimeType"].as_str(), Some("image/png" | "image/jpeg"));
    let (Some(data), true) = (data, is_picture && output.pictures < policy.turn_pictures) else {
        return Ok(());
    };
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else {
        return Ok(());
    };
    output.pictures += 1;
    crate::controller::write_private(
        &output
            .directory
            .join(format!("{PICTURE_FILE}{}", output.pictures)),
        &bytes,
    )?;
    Ok(())
}

fn report_for_shows(output: &mut AcpOutput, update: &Value) -> Result<()> {
    match update["sessionUpdate"].as_str() {
        Some("agent_message_chunk") => keep_picture(output, &update["content"]),
        Some(tag @ ("tool_call" | "tool_call_update")) => {
            if tag == "tool_call"
                && let Some(label) = update["title"]
                    .as_str()
                    .and_then(|title| plain_line(title, MAX_ACTIVITY_LABEL))
            {
                crate::controller::write_json(
                    &output.directory.join(ACTIVITY_FILE),
                    &ChatActivity {
                        turn_id: output.journal.turn_id.clone(),
                        label,
                        reported_at_ms: crate::state::now_ms(),
                    },
                )?;
            }
            for item in update["content"]
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .take(MAX_ITEMS)
                .filter(|item| item["type"] == "content")
            {
                keep_picture(output, &item["content"])?;
            }
            Ok(())
        }
        Some("plan") if !output.has_plan => {
            let entries = update["entries"].as_array().map_or(&[][..], Vec::as_slice);
            if entries.is_empty() {
                return Ok(());
            }
            crate::controller::write_json(
                &output.directory.join(PLAN_FILE),
                &PlanReport {
                    turn_id: output.journal.turn_id.clone(),
                    entries: entries.len(),
                    done: entries
                        .iter()
                        .filter(|entry| entry["status"] == "completed")
                        .count(),
                    next: entries
                        .iter()
                        .find(|entry| entry["status"] != "completed")
                        .and_then(|entry| entry["content"].as_str())
                        .and_then(|text| plain_line(text, crate::shows::MAX_CAPTION)),
                },
            )?;
            output.has_plan = true;
            Ok(())
        }
        _ => Ok(()),
    }
}

fn unhandled(journal: &mut Journal, update: &Value, parsed: bool) -> Result<()> {
    let kind = update["sessionUpdate"].as_str().map(|kind| {
        kind.chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect::<String>()
    });
    journal.emit(
        "unhandled_update",
        None,
        json!({"kind": kind, "parsed": parsed}),
    )
}

fn project_update(output: &mut AcpOutput, update: &Value) -> Result<()> {
    const MESSAGE: &[(&str, &str)] = &[("messageId", "message_id")];
    let journal = &mut output.journal;
    let mut budget = Budget::new();
    let (kind, mut data): (&str, Value) = match update["sessionUpdate"].as_str() {
        Some("agent_message_chunk") => {
            if update["content"]["type"] == "text"
                && let Some(final_text) = &mut output.final_text
            {
                let chunk = update["content"]["text"].as_str().unwrap_or_default();
                output.answered |= !chunk.trim().is_empty();
                if final_text.len() + chunk.len() <= MAX_FINAL_TEXT {
                    final_text.push_str(chunk);
                } else {
                    output.final_text = None;
                }
            }
            return chunk(journal, update, "text_delta", "message_content", MESSAGE);
        }
        Some("agent_thought_chunk") => {
            return chunk(journal, update, "thought_delta", "thought_content", MESSAGE);
        }
        Some("user_message_chunk") if output.has_instructions => {
            return journal.emit("user_delta", None, json!({"withheld":true}));
        }
        Some("user_message_chunk") => {
            return chunk(journal, update, "user_delta", "user_content", MESSAGE);
        }
        Some("compaction_summary_chunk") => {
            return chunk(
                journal,
                update,
                "compaction_summary_delta",
                "compaction_summary_content",
                &[("compactionId", "id")],
            );
        }
        Some("session_message_chunk") => {
            return chunk(
                journal,
                update,
                "session_message_delta",
                "session_message_content",
                MESSAGE,
            );
        }
        Some(tag @ ("tool_call" | "tool_call_update")) => {
            let kind = if tag == "tool_call" {
                // Text before tool work is live commentary. Review consumes
                // only the response after the final tool boundary.
                output.final_text = Some(String::new());
                output.answered = true;
                "tool_start"
            } else if matches!(update["status"].as_str(), Some("completed" | "failed")) {
                "tool_end"
            } else {
                "tool_update"
            };
            let mut data = budget.labels(
                update,
                &[
                    ("toolCallId", "id"),
                    ("title", "name"),
                    ("status", "status"),
                    ("kind", "kind"),
                    ("name", "tool"),
                ],
            );
            for name in ["id", "name", "status"] {
                data.entry(name).or_insert(Value::Null);
            }
            if update.get("content").is_some() {
                let content = budget
                    .list(&update["content"], MAX_ITEMS)
                    .iter()
                    .map(|item| tool_content(item, &mut budget))
                    .collect::<Vec<_>>();
                data.insert("content".into(), content.into());
            }
            if update.get("locations").is_some() {
                let locations = budget
                    .list(&update["locations"], MAX_ITEMS)
                    .iter()
                    .map(|location| {
                        let mut data = budget.labels(location, &[("path", "path")]);
                        if let Some(line) = location["line"].as_u64() {
                            data.insert("line".into(), line.into());
                        }
                        Value::Object(data)
                    })
                    .collect::<Vec<_>>();
                data.insert("locations".into(), locations.into());
            }
            (kind, data.into())
        }
        Some("plan") => (
            "agent_plan",
            plan_snapshot(update["entries"].as_array().map_or(&[], Vec::as_slice)),
        ),
        Some("plan_update") => {
            let plan = &update["plan"];
            let mut data = budget.labels(
                plan,
                &[("planId", "plan_id"), ("type", "format"), ("path", "path")],
            );
            match plan["type"].as_str() {
                Some("items") => {
                    let entries = plan["entries"].as_array().map_or(&[][..], Vec::as_slice);
                    if let Value::Object(snapshot) = plan_snapshot(entries) {
                        data.extend(snapshot);
                    }
                }
                Some("markdown") => {
                    data.insert("content".into(), budget.text(&plan["content"]));
                }
                _ => return unhandled(journal, update, true),
            }
            ("agent_plan_update", data.into())
        }
        Some("plan_removed") => (
            "agent_plan_removed",
            budget.labels(update, &[("planId", "plan_id")]).into(),
        ),
        Some("available_commands_update") => {
            let commands = budget
                .list(&update["availableCommands"], MAX_COMMANDS)
                .iter()
                .map(|command| {
                    let mut data =
                        budget.labels(command, &[("name", "name"), ("description", "description")]);
                    data.extend(budget.labels(&command["input"], &[("hint", "input_hint")]));
                    Value::Object(data)
                })
                .collect::<Vec<_>>();
            ("available_commands", json!({"commands": commands}))
        }
        Some("current_mode_update") => {
            if let Some(id) = config_text(&update["currentModeId"])
                && let Some(snapshot) = &mut output.config
                && current_mode(snapshot, id)
            {
                snapshot["source"] = json!("update");
                journal.emit("acp_config_options", None, snapshot.clone())?;
            }
            (
                "current_mode",
                budget
                    .labels(update, &[("currentModeId", "mode_id")])
                    .into(),
            )
        }
        Some("config_option_update") => {
            let snapshot = config_snapshot(
                update["configOptions"]
                    .as_array()
                    .map_or(&[], Vec::as_slice),
                "update",
            );
            output.config = Some(snapshot.clone());
            ("acp_config_options", snapshot)
        }
        Some("session_info_update") => (
            "session_info",
            budget
                .labels(update, &[("title", "title"), ("updatedAt", "updated_at")])
                .into(),
        ),
        Some("usage_update") => match context_usage(update) {
            Some(usage) => {
                // The controller copies this small file into the chat record,
                // so a context meter never needs a journal replay.
                let mut report = usage.clone();
                report["turn_id"] = journal.turn_id.clone().into();
                report["reported_at_ms"] = crate::state::now_ms().into();
                let report: ChatUsage = serde_json::from_value(report)?;
                crate::controller::write_json(&output.directory.join(USAGE_FILE), &report)?;
                ("context_usage", usage)
            }
            None => return unhandled(journal, update, true),
        },
        Some("notice") => (
            "notice",
            budget
                .labels(
                    update,
                    &[
                        ("severity", "severity"),
                        ("title", "title"),
                        ("description", "description"),
                    ],
                )
                .into(),
        ),
        Some("compaction_update") => {
            if update["status"].as_str() == Some("completed") {
                let report = ChatCompaction {
                    turn_id: journal.turn_id.clone(),
                    compacted_at_ms: crate::state::now_ms(),
                };
                crate::controller::write_json(&output.directory.join(COMPACTION_FILE), &report)?;
            }
            let mut data = budget.labels(
                update,
                &[
                    ("compactionId", "id"),
                    ("status", "status"),
                    ("error", "error"),
                ],
            );
            if let Some(summary) = update.get("summary") {
                data.insert("summary".into(), blocks(summary, &mut budget));
            }
            ("compaction", data.into())
        }
        Some("subagent_update") => {
            let mut data = budget.labels(
                update,
                &[
                    ("sessionId", "session_id"),
                    ("title", "title"),
                    ("description", "description"),
                    ("cwd", "cwd"),
                ],
            );
            data.extend(budget.labels(
                &update["state"],
                &[("state", "state"), ("stopReason", "stop_reason")],
            ));
            ("subagent", data.into())
        }
        Some("session_message") => {
            let mut data = budget.labels(
                update,
                &[
                    ("messageId", "message_id"),
                    ("senderSessionId", "sender_session_id"),
                    ("recipientSessionId", "recipient_session_id"),
                    ("senderMessageId", "sender_message_id"),
                    ("recipientMessageId", "recipient_message_id"),
                ],
            );
            if let Some(content) = update.get("content") {
                data.insert("content".into(), blocks(content, &mut budget));
            }
            ("session_message", data.into())
        }
        _ => return unhandled(journal, update, true),
    };
    if budget.clipped
        && let Some(data) = data.as_object_mut()
    {
        data.insert("truncated".into(), true.into());
    }
    let (stream, restore) = match kind {
        "tool_start" | "tool_update" | "tool_end" => ("tool", "tool_update"),
        "agent_plan" | "agent_plan_update" | "agent_plan_removed" => ("plan", "agent_plan_update"),
        "compaction" | "subagent" | "session_message" | "session_info" | "notice" => (kind, kind),
        _ => return journal.emit(kind, None, data),
    };
    let id = ["id", "plan_id", "session_id", "message_id"]
        .iter()
        .find_map(|name| data[*name].as_str())
        .unwrap_or_default()
        .to_owned();
    let is_final = matches!(kind, "tool_end" | "agent_plan_removed");
    journal.emit_stream(kind, format!("{stream}\u{0}{id}"), restore, is_final, data)
}

// A streamed text chunk is journaled whole in `text`, like message text. Any
// other block is described without its binary payload.
fn chunk(
    journal: &mut Journal,
    update: &Value,
    delta: &str,
    other: &str,
    ids: &[(&str, &str)],
) -> Result<()> {
    let mut budget = Budget::new();
    let mut data = budget.labels(update, ids);
    let content = &update["content"];
    if content["type"] == "text" {
        return match content["text"].as_str().filter(|text| !text.is_empty()) {
            Some(text) => journal.emit_delta(delta, data.into(), text),
            None => Ok(()),
        };
    }
    data.insert("block".into(), content_block(content, &mut budget));
    if budget.clipped {
        data.insert("truncated".into(), true.into());
    }
    journal.emit(other, None, data.into())
}

fn blocks(value: &Value, budget: &mut Budget) -> Value {
    if value.is_null() {
        return Value::Null;
    }
    budget
        .list(value, MAX_ITEMS)
        .iter()
        .map(|block| content_block(block, budget))
        .collect::<Vec<_>>()
        .into()
}

// Text is kept within the event budget. Images, audio and blobs are reported
// by their encoded size; the journal is not a binary store.
fn content_block(block: &Value, budget: &mut Budget) -> Value {
    let encoded = |data: &Value| Value::from(data.as_str().map_or(0, str::len));
    let (kind, mut data) = match block["type"].as_str() {
        Some("text") => {
            let mut data = Map::new();
            data.insert("text".into(), budget.text(&block["text"]));
            ("text", data)
        }
        Some(kind @ ("image" | "audio")) => {
            let mut data = budget.labels(block, &[("mimeType", "mime_type"), ("uri", "uri")]);
            data.insert("encoded_bytes".into(), encoded(&block["data"]));
            (kind, data)
        }
        Some("resource_link") => {
            let mut data = budget.labels(
                block,
                &[
                    ("uri", "uri"),
                    ("name", "name"),
                    ("title", "title"),
                    ("description", "description"),
                    ("mimeType", "mime_type"),
                ],
            );
            if let Some(size) = block["size"].as_i64() {
                data.insert("size".into(), size.into());
            }
            ("resource_link", data)
        }
        Some("resource") => {
            let resource = &block["resource"];
            let mut data = budget.labels(resource, &[("uri", "uri"), ("mimeType", "mime_type")]);
            match resource.get("text") {
                Some(text) => data.insert("text".into(), budget.text(text)),
                None => data.insert("encoded_bytes".into(), encoded(&resource["blob"])),
            };
            ("resource", data)
        }
        _ => ("unhandled", budget.labels(block, &[("type", "kind")])),
    };
    data.insert("type".into(), kind.into());
    data.into()
}

fn tool_content(item: &Value, budget: &mut Budget) -> Value {
    let (kind, mut data) = match item["type"].as_str() {
        Some("content") => return content_block(&item["content"], budget),
        Some("diff") => {
            let mut data = budget.labels(item, &[("path", "path")]);
            data.insert("old_text".into(), budget.text(&item["oldText"]));
            data.insert("new_text".into(), budget.text(&item["newText"]));
            ("diff", data)
        }
        // ACP v1 embeds a terminal by reference. Its output is read through
        // the terminal callbacks this client does not advertise.
        Some("terminal") => (
            "terminal",
            budget.labels(item, &[("terminalId", "terminal_id")]),
        ),
        Some("session") => (
            "session",
            budget.labels(item, &[("sessionId", "session_id")]),
        ),
        _ => ("unhandled", budget.labels(item, &[("type", "kind")])),
    };
    data.insert("type".into(), kind.into());
    data.into()
}

// Only report bounded, known, read-only model/mode/effort selections.
// Arbitrary option categories, descriptions, auth data, booleans and metadata
// are not part of the public projection. The journal redacts known secrets.
fn config_text(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|text| !text.is_empty() && text.len() <= 128 && !text.chars().any(char::is_control))
}

pub(crate) fn config_snapshot(options: &[Value], source: &str) -> Value {
    const MAX_CHOICES: usize = 24;
    let mut projected = Vec::new();
    for category in ["model", "mode", "thought_level"] {
        let mut matches = options
            .iter()
            .filter(|option| option["category"] == category && option["type"] == "select");
        let Some(option) = matches.next() else {
            continue;
        };
        if matches.next().is_some() {
            // An ambiguous category is not a known effective setting.
            continue;
        }
        let Some(selected) = config_text(&option["currentValue"]) else {
            continue;
        };
        let mut choices = Vec::new();
        let mut selected_name = selected;
        let mut truncated = false;
        if let Some(entries) = option.get("options").and_then(Value::as_array) {
            truncated |= entries.len() > 64;
            for entry in entries.iter().take(64) {
                let group = entry.get("options").and_then(Value::as_array);
                let rows = group.map_or(std::slice::from_ref(entry), |rows| rows.as_slice());
                truncated |= rows.len() > 64;
                for row in rows.iter().take(64) {
                    let Some(value) = config_text(&row["value"]) else {
                        truncated = true;
                        continue;
                    };
                    let name = config_text(&row["name"]).unwrap_or(value);
                    if value == selected {
                        selected_name = name;
                    }
                    if choices.len() >= MAX_CHOICES {
                        truncated = true;
                        continue;
                    }
                    if !choices
                        .iter()
                        .any(|choice: &Value| choice["value"] == value)
                    {
                        choices.push(json!({"value": value, "name": name}));
                    }
                }
            }
        }
        projected.push(json!({
            "category": category,
            "selected": selected,
            "selected_name": selected_name,
            "choices": choices,
            "truncated": truncated,
        }));
    }
    json!({"version": 1, "source": source, "options": projected})
}

// Only publish the known capability fields needed to explain the current
// connection. Never copy raw authentication methods or arbitrary metadata.
fn capability_snapshot(init: &Value, client: &ClientCapabilities, allow_owner: bool) -> Value {
    let supported = |path: &str| init.pointer(path).and_then(Value::as_bool) == Some(true);
    json!({
        "protocol_version": 1,
        "load_session": supported("/agentCapabilities/loadSession"),
        "prompt_image": supported("/agentCapabilities/promptCapabilities/image"),
        "prompt_audio": supported("/agentCapabilities/promptCapabilities/audio"),
        "prompt_embedded_context": supported("/agentCapabilities/promptCapabilities/embeddedContext"),
        "auth_method_count": init.get("authMethods").and_then(Value::as_array).map_or(0, Vec::len),
        "permission_policy": if allow_owner { "owner_once" } else { "cancel_all" },
        "filesystem_callbacks": client.fs.read_text_file || client.fs.write_text_file,
        "terminal_callbacks": client.terminal,
        "plan": client.plan.is_some(),
        "compaction": client.session.as_ref().is_some_and(|session| session.compaction.is_some()),
        "notices": client.session.as_ref().is_some_and(|session| session.notices.is_some()),
    })
}

// A plan is the latest reported snapshot, not an authoritative task graph.
// Bound content before adding it to the existing redacted event journal.
fn plan_snapshot(entries: &[Value]) -> Value {
    let items: Vec<_> = entries
        .iter()
        .take(32)
        .filter_map(|entry| {
            let content: String = entry.get("content")?.as_str()?.chars().take(256).collect();
            let status = match entry.get("status")?.as_str()? {
                "pending" => "pending",
                "in_progress" => "in_progress",
                "completed" => "completed",
                _ => return None,
            };
            let mut item = json!({"content":content,"status":status});
            if let Some(priority @ ("high" | "medium" | "low")) = entry["priority"].as_str() {
                item["priority"] = priority.into();
            }
            Some(item)
        })
        .collect();
    json!({"entries":items,"truncated":entries.len() > 32})
}

// ACP context consumption and cost are what the agent reported, distinct from
// billing or subscription quota. Do not forward raw cost metadata or guess a
// missing value.
fn context_usage(update: &Value) -> Option<Value> {
    let used = update.get("used")?.as_u64()?;
    let size = update.get("size")?.as_u64()?;
    if size == 0 {
        return None;
    }
    let mut usage = json!({"used":used,"size":size});
    let cost = &update["cost"];
    let amount = cost["amount"]
        .as_f64()
        .filter(|amount| amount.is_finite() && *amount >= 0.0);
    let currency = cost["currency"].as_str().filter(|currency| {
        (1..=8).contains(&currency.len()) && currency.chars().all(|c| c.is_ascii_alphanumeric())
    });
    if let (Some(amount), Some(currency)) = (amount, currency) {
        usage["cost"] = json!({"amount":amount,"currency":currency});
    }
    Some(usage)
}

#[cfg(test)]
mod tests {
    use super::super::MAX_STREAMS;
    use super::*;
    use std::collections::BTreeMap;

    fn permission_fixture(directory: &Path) -> (Mutex<AcpOutput>, RequestPermissionRequest) {
        let mut journal = Journal::new(directory, "turn").unwrap();
        journal.session_id = Some("session".into());
        journal.scrubber = crate::secrets::Scrubber::new(&[crate::secrets::SecretValue::new(
            "private-test-token".into(),
        )
        .unwrap()]);
        let request = serde_json::from_value(json!({
            "sessionId":"session",
            "toolCall":{"toolCallId":"tool-1","title":"Run private-test-token","kind":"execute"},
            "options":[
                {"optionId":"always","name":"Always","kind":"allow_always"},
                {"optionId":"once","name":"Run tests","kind":"allow_once"},
                {"optionId":"deny","name":"Reject","kind":"reject_once"}
            ]
        }))
        .unwrap();
        (
            Mutex::new(AcpOutput {
                has_instructions: false,
                config: None,
                journal,
                final_text: None,
                answered: false,
                directory: directory.to_owned(),
                pictures: 0,
                has_plan: false,
                edits: crate::overlap::ReportedEdits::new(directory.to_owned(), "turn".into()),
            }),
            request,
        )
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn terminal_requires_its_own_live_durable_decision() {
        use crate::harness::terminal::{Authority, tests::descriptor};
        use agent_client_protocol::v1::schema::CreateTerminalRequest;

        let folder = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let authority = Authority::new(&descriptor(folder.path())).unwrap();
        let (output, _) = permission_fixture(root.path());
        let active = AtomicBool::new(true);
        let held = AtomicBool::new(false);
        let create = |session: &str| {
            create_terminal(
                &authority,
                CreateTerminalRequest::new(session.to_owned(), "pwd"),
                &output,
                root.path(),
                &active,
                &held,
            )
        };
        assert!(create("foreign").await.is_err());
        let owner = async {
            let request = loop {
                if let Some(request) = permission::pending(root.path(), "turn").unwrap().pop() {
                    break request;
                }
                tokio::task::yield_now().await;
            };
            assert!(request.title.contains("/usr/bin/pwd"));
            permission::answer(
                root.path(),
                "turn",
                &request.id,
                permission::PermissionDecision {
                    option_index: Some(0),
                },
                true,
            )
            .unwrap();
        };
        let (child, ()) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(create("session"), owner)
        })
        .await
        .unwrap();
        let result = child.unwrap().wait_with_output().await.unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(
            String::from_utf8(result.stdout).unwrap().trim(),
            folder.path().to_str().unwrap()
        );
        assert!(permission::pending(root.path(), "turn").unwrap().is_empty());
        active.store(false, Ordering::Release);
        assert!(create("session").await.is_err());
    }

    #[tokio::test]
    async fn permission_response_matches_only_the_original_single_use_option() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let active = AtomicBool::new(true);
        let owner = async {
            let cards = loop {
                let cards = permission::pending(root.path(), "turn").unwrap();
                if !cards.is_empty() {
                    break cards;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            };
            assert_eq!(cards[0].options.len(), 2);
            assert!(
                !serde_json::to_string(&cards)
                    .unwrap()
                    .contains("private-test-token")
            );
            assert!(
                permission::answer(
                    root.path(),
                    "turn",
                    &cards[0].id,
                    permission::PermissionDecision {
                        option_index: Some(0),
                    },
                    true,
                )
                .is_err()
            );
            permission::answer(
                root.path(),
                "turn",
                &cards[0].id,
                permission::PermissionDecision {
                    option_index: Some(1),
                },
                true,
            )
            .unwrap();
        };
        let held = AtomicBool::new(false);
        let (response, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(
                resolve_permission(&request, &output, root.path(), &active, &held, true),
                owner
            )
        })
        .await
        .unwrap();
        assert_eq!(
            serde_json::to_value(response).unwrap()["outcome"],
            json!({"outcome":"selected","optionId":"once"})
        );
        assert!(permission::pending(root.path(), "turn").unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_held_permission_marks_the_prompt_held_until_it_is_answered() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let active = AtomicBool::new(true);
        let held = AtomicBool::new(false);
        let owner = async {
            let cards = loop {
                let cards = permission::pending(root.path(), "turn").unwrap();
                if !cards.is_empty() {
                    break cards;
                }
                tokio::task::yield_now().await;
            };
            permission::hold(root.path(), &cards[0].id).unwrap();
            while !held.load(Ordering::Acquire) {
                tokio::task::yield_now().await;
            }
            permission::answer(
                root.path(),
                "turn",
                &cards[0].id,
                permission::PermissionDecision {
                    option_index: Some(1),
                },
                true,
            )
            .unwrap();
        };

        let (response, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(
                resolve_permission(&request, &output, root.path(), &active, &held, true),
                owner
            )
        })
        .await
        .unwrap();

        assert_eq!(
            serde_json::to_value(response).unwrap()["outcome"],
            json!({"outcome":"selected","optionId":"once"})
        );
        assert!(!held.load(Ordering::Acquire));
    }

    #[tokio::test]
    async fn cancelling_a_held_permission_closes_its_only_decision() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let active = AtomicBool::new(true);
        let held = AtomicBool::new(false);
        let owner = async {
            let request = loop {
                if let Some(request) = permission::pending(root.path(), "turn").unwrap().pop() {
                    break request;
                }
                tokio::task::yield_now().await;
            };
            permission::hold(root.path(), &request.id).unwrap();
            assert!(request_cancel(root.path(), "turn").unwrap());
            assert!(permission::pending(root.path(), "turn").unwrap().is_empty());
            assert!(
                permission::answer(
                    root.path(),
                    "turn",
                    &request.id,
                    permission::PermissionDecision {
                        option_index: Some(1)
                    },
                    true
                )
                .is_err()
            );
        };
        let (response, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(
                resolve_permission(&request, &output, root.path(), &active, &held, true),
                owner
            )
        })
        .await
        .unwrap();
        assert_eq!(
            serde_json::to_value(response).unwrap()["outcome"],
            json!({"outcome":"cancelled"})
        );
        assert!(!held.load(Ordering::Acquire));
    }

    #[tokio::test]
    async fn permissions_cancel_inactive_or_uncontained_turns() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let active = AtomicBool::new(true);
        let held = AtomicBool::new(false);
        let response =
            resolve_permission(&request, &output, root.path(), &active, &held, false).await;
        assert_eq!(
            serde_json::to_value(response).unwrap()["outcome"],
            json!({"outcome":"cancelled"})
        );
        active.store(false, Ordering::Release);
        let response =
            resolve_permission(&request, &output, root.path(), &active, &held, true).await;
        assert_eq!(
            serde_json::to_value(response).unwrap()["outcome"],
            json!({"outcome":"cancelled"})
        );
        assert!(permission::pending(root.path(), "turn").unwrap().is_empty());
    }

    #[test]
    fn capabilities_do_not_publish_auth_secrets_or_unknown_fields() {
        let snapshot = capability_snapshot(
            &json!({
                "agentCapabilities": {
                    "loadSession": true,
                    "promptCapabilities": {"image": true},
                    "extra": "private"
                },
                "authMethods": [{"id":"private","url":"private"}]
            }),
            &client_capabilities(),
            false,
        );
        assert_eq!(snapshot["load_session"], true);
        assert_eq!(snapshot["prompt_image"], true);
        assert_eq!(snapshot["prompt_audio"], false);
        assert_eq!(snapshot["auth_method_count"], 1);
        assert!(!snapshot.to_string().contains("private"));
    }

    #[test]
    fn plan_is_bounded_and_ignores_raw_metadata() {
        let entry = json!({
            "content": "x".repeat(300),
            "status": "in_progress",
            "_meta": "private"
        });
        let snapshot = plan_snapshot(&vec![entry; 40]);
        assert_eq!(snapshot["entries"].as_array().unwrap().len(), 32);
        assert_eq!(
            snapshot["entries"][0]["content"].as_str().unwrap().len(),
            256
        );
        assert_eq!(snapshot["truncated"], true);
        assert!(!snapshot.to_string().contains("private"));
        assert_eq!(
            plan_snapshot(&[json!({"content":"x","status":"unknown"})])["entries"],
            json!([])
        );
    }

    #[test]
    fn provider_config_projection_is_bounded_and_read_only() {
        let options = json!([
            {"id":"models","category":"model","type":"select","currentValue":"m2",
             "options":[{"group":"models","options":[{"value":"m1","name":"First"},{"value":"m2","name":"Second","_meta":"private"}]}],
             "description":"private"},
            {"category":"mode","type":"select","currentValue":"ask",
             "options":[{"value":"ask","name":"Ask"}]},
            {"category":"auth","type":"select","currentValue":"private"},
            {"category":"thought_level","type":"boolean","currentValue":true}
        ]);
        let snapshot = config_snapshot(options.as_array().unwrap(), "setup");
        assert_eq!(snapshot["version"], 1);
        assert_eq!(snapshot["options"].as_array().unwrap().len(), 2);
        assert_eq!(snapshot["options"][0]["selected"], "m2");
        assert_eq!(snapshot["options"][0]["selected_name"], "Second");
        assert_eq!(
            snapshot["options"][0]["choices"].as_array().unwrap().len(),
            2
        );
        assert!(!snapshot.to_string().contains("private"));
        let many = (0..40)
            .map(|i| json!({"value": i.to_string(), "name": format!("Model {i}")}))
            .collect::<Vec<_>>();
        let snapshot = config_snapshot(
            &[json!({"category":"model","type":"select","currentValue":"39","options":many})],
            "update",
        );
        assert_eq!(
            snapshot["options"][0]["choices"].as_array().unwrap().len(),
            24
        );
        assert_eq!(snapshot["options"][0]["selected_name"], "Model 39");
        assert_eq!(snapshot["options"][0]["truncated"], true);
    }

    #[test]
    fn usage_is_optional_and_never_a_quota_estimate() {
        assert_eq!(
            context_usage(&json!({"used":12,"size":100,"cost":{"amount":1}})),
            Some(json!({"used":12,"size":100}))
        );
        assert!(context_usage(&json!({"used":12,"size":0})).is_none());
        assert!(context_usage(&json!({"size":100})).is_none());
        assert_eq!(
            context_usage(&json!({
                "used":12,"size":100,"cost":{"amount":0.5,"currency":"USD","_meta":"private"}
            })),
            Some(json!({"used":12,"size":100,"cost":{"amount":0.5,"currency":"USD"}}))
        );
        for cost in [
            json!({"amount":-1,"currency":"USD"}),
            json!({"amount":1,"currency":"not a currency"}),
        ] {
            assert_eq!(
                context_usage(&json!({"used":12,"size":100,"cost":cost})),
                Some(json!({"used":12,"size":100}))
            );
        }
    }

    fn update_fixture(directory: &Path) -> AcpOutput {
        let mut journal = Journal::new(directory, "turn").unwrap();
        journal.session_id = Some("session".into());
        journal.scrubber = crate::secrets::Scrubber::new(&[crate::secrets::SecretValue::new(
            "private-test-token".into(),
        )
        .unwrap()]);
        AcpOutput {
            has_instructions: false,
            config: None,
            journal,
            final_text: None,
            answered: false,
            directory: directory.to_owned(),
            pictures: 0,
            has_plan: false,
            edits: crate::overlap::ReportedEdits::new(directory.to_owned(), "turn".into()),
        }
    }

    fn update(session: &str, update: Value) -> UntypedMessage {
        UntypedMessage::new(
            "session/update",
            json!({"sessionId": session, "update": update}),
        )
        .unwrap()
    }

    fn journal_rows(directory: &Path) -> Vec<Value> {
        std::fs::read_to_string(directory.join("events.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn an_update_this_client_cannot_project_is_journaled_by_kind() {
        let root = tempfile::tempdir().unwrap();
        let mut output = update_fixture(root.path());
        for wire in [
            json!({"sessionUpdate":"not_in_the_schema","secret":"private-test-token"}),
            json!({"sessionUpdate":"tool_call","title":"no identifier"}),
            json!({"sessionUpdate":format!("long\n{}", "x".repeat(100))}),
            json!({"payload":"no kind"}),
        ] {
            record_update(&mut output, &update("session", wire)).unwrap();
        }
        // A kind the SDK parses after an upgrade, before this client learns it.
        project_update(&mut output, &json!({"sessionUpdate":"added_later"})).unwrap();
        project_update(
            &mut output,
            &json!({"sessionUpdate":"usage_update","used":1,"size":0}),
        )
        .unwrap();
        record_update(
            &mut output,
            &update("other", json!({"sessionUpdate":"plan","entries":[]})),
        )
        .unwrap();
        output.journal.session_id = None;
        record_update(
            &mut output,
            &update("session", json!({"sessionUpdate":"plan","entries":[]})),
        )
        .unwrap();

        let rows = journal_rows(root.path());
        assert!(rows.iter().all(|row| row["kind"] == "unhandled_update"));
        let data: Vec<_> = rows.iter().map(|row| row["data"].clone()).collect();
        assert_eq!(
            data,
            [
                json!({"kind":"not_in_the_schema","parsed":false}),
                json!({"kind":"tool_call","parsed":false}),
                json!({"kind":format!("long{}", "x".repeat(60)),"parsed":false}),
                json!({"kind":null,"parsed":false}),
                json!({"kind":"added_later","parsed":true}),
                json!({"kind":"usage_update","parsed":true}),
            ]
        );
    }

    #[test]
    fn tool_content_is_bounded_redacted_and_keeps_no_binary_payload() {
        let root = tempfile::tempdir().unwrap();
        let mut output = update_fixture(root.path());
        let wire = json!({
            "sessionUpdate":"tool_call","toolCallId":"tool-1","title":"Write file",
            "name":"write","kind":"edit","status":"in_progress",
            "rawInput":{"command":"raw-marker"},"rawOutput":"raw-marker","_meta":{"note":"raw-marker"},
            "content":[
                {"type":"content","content":{"type":"text","text":"token private-test-token"}},
                {"type":"content","content":{"type":"image","mimeType":"image/png","data":"QUJD"}},
                {"type":"content","content":{"type":"resource","resource":{"uri":"file:///a","text":"body"}}},
                {"type":"content","content":{"type":"resource","resource":{"uri":"file:///b","blob":"QUJDRA=="}}},
                {"type":"session","sessionId":"child"},
                {"type":"diff","path":"/project/new.txt","newText":"é".repeat(MAX_EVENT_TEXT)},
                {"type":"diff","path":"/project/late.txt","oldText":"dropped","newText":"dropped"}
            ]
        });
        record_update(&mut output, &update("session", wire)).unwrap();

        let line = std::fs::read_to_string(root.path().join("events.jsonl")).unwrap();
        assert!(line.len() < MAX_EVENT_LINE);
        assert!(!line.contains("private-test-token"));
        assert!(!line.contains("raw-marker"));
        assert!(!line.contains("QUJD"));
        let data = &journal_rows(root.path())[0]["data"];
        assert_eq!(data["tool"], "write");
        assert_eq!(data["truncated"], true);
        let content = data["content"].as_array().unwrap();
        assert_eq!(content[0], json!({"type":"text","text":"token [redacted]"}));
        assert_eq!(
            content[1],
            json!({"type":"image","mime_type":"image/png","encoded_bytes":4})
        );
        assert_eq!(
            content[2],
            json!({"type":"resource","uri":"file:///a","text":"body"})
        );
        assert_eq!(
            content[3],
            json!({"type":"resource","uri":"file:///b","encoded_bytes":8})
        );
        assert_eq!(content[4], json!({"type":"session","session_id":"child"}));
        assert_eq!(content[5]["old_text"], Value::Null);
        let kept = content[5]["new_text"].as_str().unwrap();
        assert!(!kept.is_empty() && kept.len() < MAX_EVENT_TEXT);
        assert!(kept.chars().all(|c| c == 'é'));
        assert_eq!(
            content[6],
            json!({"type":"diff","path":"","old_text":"","new_text":""})
        );
    }

    fn tool_output(status: &str, text: &str) -> Value {
        json!({
            "sessionUpdate":"tool_call_update","toolCallId":"tool-1","status":status,
            "content":[{"type":"content","content":{"type":"text","text":text}}]
        })
    }

    fn tool_texts(rows: &[Value]) -> Vec<(String, Value)> {
        rows.iter()
            .map(|row| {
                (
                    row["kind"].as_str().unwrap().to_owned(),
                    row["data"]["content"][0]["text"].clone(),
                )
            })
            .collect()
    }

    #[test]
    fn a_value_cut_across_two_tool_updates_never_reaches_the_journal() {
        const KEY: &str = "private-test-token";
        for split in 1..KEY.len() {
            let root = tempfile::tempdir().unwrap();
            let mut output = update_fixture(root.path());
            let updates = [
                json!({"sessionUpdate":"tool_call","toolCallId":"tool-1","title":"Run"}),
                tool_output("in_progress", &format!("output: {}", &KEY[..split])),
                tool_output("completed", &format!("{} done", &KEY[split..])),
            ];

            for wire in updates {
                record_update(&mut output, &update("session", wire)).unwrap();
            }
            output.journal.flush_streams().unwrap();

            let journal = std::fs::read_to_string(root.path().join("events.jsonl")).unwrap();
            for fragment in [&KEY[..split], &KEY[split..]] {
                assert!(
                    fragment.len() < 4 || !journal.contains(fragment),
                    "split at {split}: {journal}"
                );
            }
            assert_eq!(
                tool_texts(&journal_rows(root.path())),
                [
                    ("tool_start".to_owned(), Value::Null),
                    ("tool_update".to_owned(), "output: ".into()),
                    ("tool_end".to_owned(), "[redacted] done".into()),
                ],
                "split at {split}"
            );
        }
    }

    #[test]
    fn text_held_back_from_a_tool_update_is_restored_when_the_tool_ends() {
        let root = tempfile::tempdir().unwrap();
        let mut output = update_fixture(root.path());

        for wire in [
            tool_output("in_progress", "read the priv"),
            json!({"sessionUpdate":"tool_call_update","toolCallId":"tool-1","status":"completed"}),
            json!({"sessionUpdate":"plan","entries":[{"content":"check the priv","status":"pending","priority":"medium"}]}),
        ] {
            record_update(&mut output, &update("session", wire)).unwrap();
        }
        output.journal.flush_streams().unwrap();

        let rows = journal_rows(root.path());
        assert_eq!(
            tool_texts(&rows[..3]),
            [
                ("tool_update".to_owned(), "read the ".into()),
                ("tool_update".to_owned(), "read the priv".into()),
                ("tool_end".to_owned(), Value::Null),
            ]
        );
        assert_eq!(rows[2]["data"]["id"], "tool-1");
        assert_eq!(rows[3]["data"]["entries"][0]["content"], "check the ");
        assert_eq!(rows[4]["kind"], "agent_plan_update");
        assert_eq!(rows[4]["data"]["entries"][0]["content"], "check the priv");
        assert_eq!(rows.len(), 5);
    }

    #[test]
    fn a_turn_with_many_streams_keeps_a_bounded_number_open() {
        let root = tempfile::tempdir().unwrap();
        let mut output = update_fixture(root.path());
        let text = |text: &str| json!({"type":"text","text":text});

        for index in 0..MAX_STREAMS + 8 {
            for wire in [
                json!({"sessionUpdate":"agent_thought_chunk","content":text("note priv"),"messageId":format!("m{index}")}),
                json!({"sessionUpdate":"tool_call","toolCallId":format!("t{index}"),"title":"Run priv"}),
            ] {
                record_update(&mut output, &update("session", wire)).unwrap();
            }
            assert!(output.journal.streams.len() <= MAX_STREAMS);
            assert!(output.journal.snapshots.len() <= MAX_STREAMS);
        }
        output.journal.flush_streams().unwrap();

        let mut thoughts: BTreeMap<String, String> = BTreeMap::new();
        let mut titles: BTreeMap<String, String> = BTreeMap::new();
        for row in journal_rows(root.path()) {
            match row["kind"].as_str().unwrap() {
                "thought_delta" => thoughts
                    .entry(row["data"]["message_id"].as_str().unwrap().to_owned())
                    .or_default()
                    .push_str(row["text"].as_str().unwrap()),
                "tool_start" | "tool_update" => {
                    titles.insert(
                        row["data"]["id"].as_str().unwrap().to_owned(),
                        row["data"]["name"].as_str().unwrap().to_owned(),
                    );
                }
                _ => {}
            }
        }
        assert_eq!(thoughts.len(), MAX_STREAMS + 8);
        assert!(thoughts.values().all(|thought| thought == "note priv"));
        assert_eq!(titles.len(), MAX_STREAMS + 8);
        assert!(titles.values().all(|title| title == "Run priv"));
    }

    #[test]
    fn only_agent_message_text_feeds_the_final_reply() {
        let root = tempfile::tempdir().unwrap();
        let mut output = update_fixture(root.path());
        output.final_text = Some(String::new());
        let text = |text: &str| json!({"type":"text","text":text});
        for wire in [
            json!({"sessionUpdate":"agent_message_chunk","content":text("draft")}),
            json!({"sessionUpdate":"tool_call","toolCallId":"t","title":"Run"}),
            json!({"sessionUpdate":"agent_thought_chunk","content":text("thinking"),"messageId":"m1"}),
            json!({"sessionUpdate":"user_message_chunk","content":text("echo"),"messageId":"m2"}),
            json!({"sessionUpdate":"agent_message_chunk","content":text("final"),"messageId":"m3"}),
        ] {
            record_update(&mut output, &update("session", wire)).unwrap();
        }
        assert_eq!(output.final_text.as_deref(), Some("final"));
        let rows = journal_rows(root.path());
        assert_eq!(rows[0]["data"], json!({}));
        // A reported message identity lets a reader tell one message from the next.
        for (row, id) in [(2, "m1"), (3, "m2"), (4, "m3")] {
            assert_eq!(rows[row]["data"], json!({"message_id": id}));
        }
        let kinds: Vec<_> = rows
            .iter()
            .map(|row| row["kind"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            kinds,
            [
                "text_delta",
                "tool_start",
                "thought_delta",
                "user_delta",
                "text_delta"
            ]
        );
    }

    #[test]
    fn a_reported_step_keeps_no_hidden_character() {
        for (title, label) in [
            ("Run\u{202e} tests", "Run tests"),
            ("Read\u{2028}notes\u{2029}twice", "Read notes twice"),
            (
                "\u{200b}Draw\u{2066} the page\u{2069}\u{feff}",
                "Draw the page",
            ),
            ("Check\u{85}it", "Check it"),
        ] {
            assert_eq!(plain_line(title, 120).as_deref(), Some(label), "{title:?}");
        }
        assert_eq!(plain_line("\u{202e}\u{200b}", 120), None);
    }
}
