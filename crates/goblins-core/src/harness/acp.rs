//! ACP v1 over the pinned SDK, inside the same Herdr-owned per-turn wrapper as
//! native drivers. The client opts into no filesystem or terminal callbacks.
use super::{
    Journal, LaunchDescriptor, MAX_EVENT_LINE, MAX_JOURNAL, Result, TurnReceipt, TurnState,
};
use crate::agents::{AgentFailure, FailureCategory, TurnFailureReport, from_agent_error};
use crate::harness::{
    ACTIVITY_FILE, COMPACTION_FILE, ChatActivity, ChatCompaction, ChatUsage, FAILURE_FILE,
    MAX_ACTIVITY_LABEL, PICTURE_FILE, PLAN_FILE, PlanReport, SandboxMode, USAGE_FILE,
    permission::{self, Disposition, PermissionKind, PermissionOption, PermissionRequest},
};
use agent_client_protocol::{
    Agent, ByteStreams, Client, Error, Handled, JsonRpcMessage, UntypedMessage,
    schema::ProtocolVersion,
    v1::{
        ConnectionTo,
        schema::{
            CancelNotification, ContentBlock, ImageContent, InitializeRequest, LoadSessionRequest,
            McpServer, McpServerStdio, NewSessionRequest, PromptRequest, RequestPermissionOutcome,
            RequestPermissionRequest, RequestPermissionResponse, ResourceLink, SessionConfigKind,
            SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelect,
            SessionConfigSelectOptions, SessionId, SessionNotification,
            SetSessionConfigOptionRequest, StopReason, TextContent,
        },
    },
};
use anyhow::Context;
use futures_util::{TryStreamExt, stream};
use serde_json::{Map, Value, json};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio_util::compat::TokioAsyncWriteCompatExt;

const SETUP_TIMEOUT: Duration = Duration::from_secs(15);
const CANCEL_GRACE: Duration = Duration::from_secs(3);
const NO_PICTURES: &str =
    "it does not take pictures, so nothing was sent; remove the picture and send again";
const MAX_FINAL_TEXT: usize = MAX_EVENT_LINE / 8;
const MAX_EVENT_TEXT: usize = MAX_EVENT_LINE / 8;
const MAX_LABEL: usize = 1024;
const MAX_ITEMS: usize = 64;
const MAX_COMMANDS: usize = 512;

struct AcpOutput {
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
            let stdout = child
                .stdout
                .take()
                .context("ACP stdout unavailable")?
                .take(MAX_JOURNAL as u64);
            let incoming = stream::try_unfold(BufReader::new(stdout), async |mut reader| {
                let mut bytes = Vec::new();
                if reader.read_until(b'\n', &mut bytes).await? == 0 {
                    return Ok::<_, std::io::Error>(None);
                }
                let mut line = String::from_utf8_lossy(&bytes).into_owned();
                permission::preserve_raw_input(&mut line);
                Ok(Some((line.into_bytes(), reader)))
            });
            let transport = ByteStreams::new(
                child
                    .stdin
                    .take()
                    .context("ACP stdin unavailable")?
                    .compat_write(),
                incoming.into_async_read(),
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

fn bind_session(output: &Mutex<AcpOutput>, session: &SessionId) -> std::result::Result<(), Error> {
    if session.0.is_empty() || session.0.len() > 256 || session.0.contains('\0') {
        return Err(Error::invalid_params());
    }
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
    let permission_active = Arc::new(AtomicBool::new(false));
    let prompt_active = permission_active.clone();
    let permission_waiting = Arc::new(AtomicUsize::new(0));
    let prompt_waiting = permission_waiting.clone();
    let (bridge_name, servers) = if let Some(bridge) = &descriptor.options.mcp_bridge {
        let name = format!(
            "goblins-{}",
            &uuid::Uuid::new_v4().simple().to_string()[..12]
        );
        let server = McpServerStdio::new(name.clone(), &bridge.command).args(bridge.args.clone());
        (Some(name), vec![McpServer::Stdio(server)])
    } else {
        (None, Vec::new())
    };
    let reach = Arc::new(Reach {
        folder: descriptor.cwd.clone(),
        bridge_name,
        may_change: descriptor.options.sandbox.mode != SandboxMode::ProjectReadonly
            && !descriptor.options.restricted_review,
        is_outside_sandbox: descriptor.options.sandbox.mode == SandboxMode::OutsideSandbox,
        restricted_review: descriptor.options.restricted_review,
    });
    let may_change = reach.may_change;
    let cwd = descriptor.cwd.clone();
    let resume = descriptor.resume_id.clone().map(SessionId::new);
    let prompt = descriptor.text.clone();
    let with_pictures = attachment_blocks(descriptor, true);
    let as_links = attachment_blocks(descriptor, false);
    let carries_picture = descriptor.attachments.iter().any(|file| {
        file.is_current && matches!(file.media_type.as_deref(), Some("image/png" | "image/jpeg"))
    });
    let model = descriptor.model.clone();
    let effort = descriptor.options.effort.map(|effort| effort.as_str());
    let prompt_timeout = Duration::from_secs(descriptor.options.timeout_seconds.unwrap_or(3600));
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
                    &permission_waiting,
                    &reach,
                )
                .await;
                responder.respond(response)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, |connection: ConnectionTo<Agent>| async move {
            let mut takes_pictures = false;
            let (session, mut options) = tokio::time::timeout(SETUP_TIMEOUT, async {
                let init = connection
                    .send_request(InitializeRequest::new(ProtocolVersion::V1))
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
                            capability_snapshot(&advertised, may_change),
                        )
                        .map_err(|_| Error::internal_error())?;
                }
                if !takes_pictures && carries_picture {
                    if let Ok(mut trouble) = trouble.lock() {
                        *trouble = Some(Trouble::NoPictures);
                    }
                    return Err(Error::invalid_params());
                }
                let (bound, binding) = tokio::sync::oneshot::channel();
                let bound_output = output.clone();
                let bound_trouble = trouble.clone();
                if let Some(id) = resume {
                    if !init.agent_capabilities.load_session {
                        return Err(Error::invalid_params());
                    }
                    connection
                        .send_request(LoadSessionRequest::new(id.clone(), cwd).mcp_servers(servers))
                        .on_receiving_result(async move |reply| {
                            let _ = bound.send(match reply {
                                Ok(response) => bind_session(&bound_output, &id)
                                    .map(|()| (id, response.config_options.unwrap_or_default())),
                                Err(error) => Err(heard(&bound_trouble, error)),
                            });
                            Ok(())
                        })?;
                } else {
                    connection
                        .send_request(NewSessionRequest::new(cwd).mcp_servers(servers))
                        .on_receiving_result(async move |reply| {
                            let _ = bound.send(match reply {
                                Ok(response) => bind_session(&bound_output, &response.session_id)
                                    .map(|()| {
                                        (
                                            response.session_id,
                                            response.config_options.unwrap_or_default(),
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
            if model.is_some() || effort.is_some() {
                options = tokio::time::timeout(
                    SETUP_TIMEOUT,
                    configure(
                        &connection,
                        &session,
                        options,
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
                        json!({"model": model, "effort": effort}),
                    )
                    .map_err(|_| Error::internal_error())?;
            }
            // Publish only the final provider-reported configuration returned
            // by session/new, session/load or the confirmed setup operation.
            // This is an observation, never a new configuration command.
            {
                let reported =
                    serde_json::to_value(&options).map_err(|_| Error::internal_error())?;
                if let Some(options) = reported.as_array() {
                    output
                        .lock()
                        .map_err(|_| Error::internal_error())?
                        .journal
                        .emit(
                            "acp_config_options",
                            None,
                            config_snapshot(options, "setup"),
                        )
                        .map_err(|_| Error::internal_error())?;
                }
            }
            let attached = if takes_pictures {
                with_pictures
            } else {
                as_links
            }
            .map_err(|_| Error::internal_error())?;
            prompt_attempted.store(true, Ordering::Release);
            prompt_active.store(true, Ordering::Release);
            let prompt = connection
                .send_request(PromptRequest::new(
                    session.clone(),
                    std::iter::once(ContentBlock::Text(TextContent::new(prompt)))
                        .chain(attached)
                        .collect(),
                ))
                .block_task();
            tokio::pin!(prompt);
            let mut deadline = tokio::time::Instant::now() + prompt_timeout;
            let finished = loop {
                match tokio::time::timeout_at(deadline, &mut prompt).await {
                    Ok(response) => break Some(response),
                    Err(_) if prompt_waiting.load(Ordering::Acquire) > 0 => {
                        deadline = tokio::time::Instant::now() + prompt_timeout;
                    }
                    Err(_) => break None,
                }
            };
            let response = match finished {
                Some(response) => {
                    prompt_active.store(false, Ordering::Release);
                    response.map_err(|error| heard(&trouble, error))?
                }
                None => {
                    prompt_active.store(false, Ordering::Release);
                    connection.send_notification(CancelNotification::new(session))?;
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

struct Reach {
    folder: PathBuf,
    bridge_name: Option<String>,
    may_change: bool,
    is_outside_sandbox: bool,
    restricted_review: bool,
}

// The exact offered IDs remain in memory; the durable inbox contains only
// bounded, redacted display metadata and indices for this one SDK request.
struct PreparedPermission {
    record: PermissionRequest,
    ids: Vec<(usize, String)>,
    disposition: Disposition,
}

fn open_permission(
    request: &RequestPermissionRequest,
    output: &Mutex<AcpOutput>,
    directory: &Path,
    active: &AtomicBool,
    reach: &Reach,
) -> Option<PreparedPermission> {
    let scrubber = output.lock().ok()?.journal.scrubber.clone();
    let wire = serde_json::to_value(request).ok()?;
    let tool = wire.get("toolCall")?;
    let is_bridge_text = reach.bridge_name.as_deref().is_some_and(|name| {
        let meta = &tool["_meta"]["claudeCode"];
        meta["mcpServer"]["name"] == name
            && meta["mcpServer"]["source"] == "dynamic"
            && ["goblins_task_message_send", "goblins_computer"]
                .iter()
                .any(|tool_name| meta["toolName"] == format!("mcp__{name}__{tool_name}"))
    });
    let described = permission::describe(tool, &reach.folder, &scrubber, is_bridge_text)?;
    let mut output = output.lock().ok()?;
    let journal = &mut output.journal;
    if Some(request.session_id.0.as_ref()) != journal.session_id.as_deref() {
        return None;
    }
    if !active.load(Ordering::Acquire) {
        let _ = journal.emit(
            "permission_denied",
            Some("The turn was not taking requests, so this one was declined.".into()),
            json!({}),
        );
        return None;
    }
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
            label: crate::owner_cards::card_words(
                &journal.scrubber.scrub(option.get("name")?.as_str()?),
            )
            .chars()
            .take(256)
            .collect(),
        });
    }
    if display.is_empty() {
        return None;
    }
    let offers_allow = display
        .iter()
        .any(|option| option.kind == PermissionKind::AllowOnce);
    let policy = permission::policy(directory);
    if policy.is_none() {
        let _ = journal.emit(
            "permission_notice",
            Some(permission::POLICY_UNREADABLE.into()),
            json!({}),
        );
    }
    let disposition = match policy {
        Some(policy) => match permission::disposition(&policy, reach.may_change, &described) {
            Disposition::Ask if reach.restricted_review => Disposition::Decline,
            Disposition::Allow if !offers_allow && !reach.may_change => Disposition::Decline,
            Disposition::Allow if !offers_allow => Disposition::Ask,
            disposition => disposition,
        },
        None if reach.may_change => Disposition::Ask,
        None => Disposition::Decline,
    };
    let record = PermissionRequest {
        id: uuid::Uuid::new_v4().to_string(),
        turn_id: journal.turn_id.clone(),
        title: described.title,
        tool_kind: described.tool_kind,
        command: described.command,
        raw_input: described.raw_input,
        folder: described.folder,
        paths: described.paths,
        paths_unknown: described.paths_unknown,
        changes: described.changes,
        is_whole: described.is_whole,
        has_hidden_characters: described.has_hidden_characters,
        is_outside_sandbox: reach.is_outside_sandbox,
        grant: described.grant,
        options: display,
        created_at_ms: crate::state::now_ms(),
    };
    if disposition == Disposition::Ask {
        if permission::create(directory, &record).is_err() {
            let _ = journal.emit(
                "permission_denied",
                Some("This request could not be saved, so it was declined.".into()),
                json!({}),
            );
            return None;
        }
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
    }
    Some(PreparedPermission {
        record,
        ids,
        disposition,
    })
}

struct WaitingPermission<'a>(&'a AtomicUsize);

impl Drop for WaitingPermission<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

async fn resolve_permission(
    request: &RequestPermissionRequest,
    output: &Mutex<AcpOutput>,
    directory: &Path,
    active: &AtomicBool,
    waiting: &AtomicUsize,
    reach: &Reach,
) -> RequestPermissionResponse {
    let cancelled = || RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled);
    let Some(PreparedPermission {
        record,
        ids,
        disposition,
    }) = open_permission(request, output, directory, active, reach)
    else {
        return cancelled();
    };
    let offered = |kind| {
        record
            .options
            .iter()
            .find(|option| option.kind == kind)
            .map(|option| option.index)
    };
    let selected = match disposition {
        Disposition::Allow => offered(PermissionKind::AllowOnce),
        Disposition::Decline => offered(PermissionKind::RejectOnce),
        Disposition::Ask => {
            waiting.fetch_add(1, Ordering::AcqRel);
            let _waiting = WaitingPermission(waiting);
            let selected = loop {
                if !active.load(Ordering::Acquire) {
                    break None;
                }
                match permission::decision(directory, &record.id) {
                    Ok(Some(choice)) => break choice.option_index,
                    Ok(None) => tokio::time::sleep(Duration::from_millis(200)).await,
                    Err(_) => {
                        if let Ok(mut output) = output.lock() {
                            let _ = output.journal.emit(
                                "permission_notice",
                                Some(
                                    "This permission request could not be read and was declined."
                                        .into(),
                                ),
                                json!({}),
                            );
                        }
                        break None;
                    }
                }
            };
            // Close before dispatching any selected option; a choice seen
            // after the turn stopped never answers it.
            if permission::close(directory, &record.id).is_err() {
                return cancelled();
            }
            selected.filter(|_| active.load(Ordering::Acquire))
        }
    };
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
    let option_index = if response.is_some() { selected } else { None };
    let emitted = match disposition {
        Disposition::Decline => output.journal.emit(
            "permission_denied",
            Some(format!(
                "This turn only reads, so {} was declined.",
                record.title
            )),
            json!({"id": record.id, "option_index": option_index}),
        ),
        _ => output.journal.emit(
            "permission_response",
            None,
            json!({
                "id": record.id, "option_index": option_index,
                "disposition": match (disposition, response.is_some()) {
                    (_, false) => "cancelled",
                    (Disposition::Allow, true) => "allowed_by_mode",
                    _ => "selection_prepared",
                }
            }),
        ),
    };
    if emitted.is_err() {
        return cancelled();
    }
    if active.load(Ordering::Acquire) {
        response.unwrap_or_else(cancelled)
    } else {
        cancelled()
    }
}

async fn configure(
    connection: &ConnectionTo<Agent>,
    session: &SessionId,
    mut options: Vec<SessionConfigOption>,
    model: Option<&str>,
    effort: Option<&str>,
    trouble: &Mutex<Option<Trouble>>,
) -> std::result::Result<Vec<SessionConfigOption>, Error> {
    use SessionConfigOptionCategory::{Model, ThoughtLevel};
    let wanted = [(Model, model), (ThoughtLevel, effort)];
    for (category, value) in &wanted {
        let Some(value) = value else { continue };
        let (option, current) =
            selection(&options, category, value).ok_or_else(Error::invalid_params)?;
        if current.current_value.0.as_ref() != *value {
            options = connection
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
            && selection(&options, &category, value)
                .is_none_or(|(_, selected)| selected.current_value.0.as_ref() != value)
        {
            return Err(Error::invalid_params());
        }
    }
    Ok(options)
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
        Some("current_mode_update") => (
            "current_mode",
            budget
                .labels(update, &[("currentModeId", "mode_id")])
                .into(),
        ),
        Some("config_option_update") => (
            "acp_config_options",
            config_snapshot(
                update["configOptions"]
                    .as_array()
                    .map_or(&[], Vec::as_slice),
                "update",
            ),
        ),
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
fn capability_snapshot(init: &Value, may_change: bool) -> Value {
    let supported = |path: &str| init.pointer(path).and_then(Value::as_bool) == Some(true);
    json!({
        "protocol_version": 1,
        "load_session": supported("/agentCapabilities/loadSession"),
        "prompt_image": supported("/agentCapabilities/promptCapabilities/image"),
        "prompt_audio": supported("/agentCapabilities/promptCapabilities/audio"),
        "prompt_embedded_context": supported("/agentCapabilities/promptCapabilities/embeddedContext"),
        "auth_method_count": init.get("authMethods").and_then(Value::as_array).map_or(0, Vec::len),
        "permission_policy": if may_change { "chat_mode" } else { "read_only" },
        "filesystem_callbacks": false,
        "terminal_callbacks": false,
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
            "toolCall":{"toolCallId":"tool-1","title":"Run private-test-token","kind":"execute",
                        "rawInput":r#"{"command":"cargo test"}"#},
            "options":[
                {"optionId":"always","name":"Always","kind":"allow_always"},
                {"optionId":"once","name":"Run tests","kind":"allow_once"},
                {"optionId":"deny","name":"Reject","kind":"reject_once"}
            ]
        }))
        .unwrap();
        (
            Mutex::new(AcpOutput {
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

    fn reach(directory: &Path, may_change: bool) -> Reach {
        Reach {
            folder: directory.to_owned(),
            bridge_name: None,
            may_change,
            is_outside_sandbox: false,
            restricted_review: false,
        }
    }

    fn outcome(response: RequestPermissionResponse) -> Value {
        serde_json::to_value(response).unwrap()["outcome"].clone()
    }

    async fn first_card(directory: &Path) -> PermissionRequest {
        loop {
            let cards = permission::pending(directory, "turn").unwrap();
            if let Some(card) = cards.into_iter().next() {
                break card;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn permission_response_matches_only_the_original_single_use_option() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let active = AtomicBool::new(true);
        let waiting = AtomicUsize::new(0);
        let here = reach(root.path(), true);
        let owner = async {
            let card = first_card(root.path()).await;
            assert_eq!(card.options.len(), 2);
            assert_eq!(card.command.as_deref(), Some("cargo test"));
            assert_eq!(card.folder, root.path().to_string_lossy());
            assert!(
                !serde_json::to_string(&card)
                    .unwrap()
                    .contains("private-test-token")
            );
            assert!(
                permission::answer(
                    root.path(),
                    "turn",
                    &card.id,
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
                &card.id,
                permission::PermissionDecision {
                    option_index: Some(1),
                },
                true,
            )
            .unwrap();
        };
        let (response, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(
                resolve_permission(&request, &output, root.path(), &active, &waiting, &here),
                owner
            )
        })
        .await
        .unwrap();
        assert_eq!(
            outcome(response),
            json!({"outcome":"selected","optionId":"once"})
        );
        assert!(permission::pending(root.path(), "turn").unwrap().is_empty());
    }

    #[test]
    fn a_large_wire_request_leaves_the_journal_available_and_can_only_be_declined() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let mut wire = serde_json::to_value(request).unwrap();
        wire["toolCall"]["rawInput"] = Value::Null;
        let mut line = json!({"method":"session/request_permission", "params":wire})
            .to_string()
            .replace(
                r#""rawInput":null"#,
                &format!(r#""rawInput":[{}0]"#, "0,".repeat(16 * 1024 * 1024)),
            );
        let (sender, receiver) = std::sync::mpsc::channel();
        let directory = root.path();
        let journal = &output;

        std::thread::scope(|scope| {
            scope.spawn(move || {
                permission::preserve_raw_input(&mut line);
                let mut message: Value = serde_json::from_str(&line).unwrap();
                let request = serde_json::from_value(message["params"].take()).unwrap();
                let prepared = open_permission(
                    &request,
                    journal,
                    directory,
                    &AtomicBool::new(true),
                    &reach(directory, true),
                )
                .unwrap();
                sender.send(prepared.record.is_whole).unwrap();
            });
            journal
                .lock()
                .unwrap()
                .journal
                .emit("message", Some("Still working".into()), json!({}))
                .unwrap();

            assert!(!receiver.recv_timeout(Duration::from_secs(5)).unwrap());
        });
    }

    #[test]
    fn an_unknown_read_waits_in_plan_but_never_stalls_a_restricted_review() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let mut wire = serde_json::to_value(request).unwrap();
        wire["toolCall"] = json!({"toolCallId":"read","title":"Read","kind":"read",
            "rawInput":r#"{"target":"file:///etc/shadow"}"#});
        let request = serde_json::from_value(wire).unwrap();
        permission::write_policy(root.path(), &Default::default()).unwrap();
        let mut here = reach(root.path(), false);
        let active = AtomicBool::new(true);

        let plan = open_permission(&request, &output, root.path(), &active, &here).unwrap();
        here.restricted_review = true;
        let review = open_permission(&request, &output, root.path(), &active, &here).unwrap();

        assert_eq!(plan.disposition, Disposition::Ask);
        assert!(!plan.record.is_whole);
        assert_eq!(review.disposition, Disposition::Decline);
    }

    #[test]
    fn only_the_registered_bridge_can_send_text_as_a_message() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let mut here = reach(root.path(), true);
        here.bridge_name = Some("goblins-session".into());
        let full = permission::ChatPermissions {
            mode: crate::harness::ApprovalMode::FullAccess,
            ..Default::default()
        };
        permission::write_policy(root.path(), &full).unwrap();
        let active = AtomicBool::new(true);
        let ask = |reach: &Reach, server: &str, source: &str, name: &str, input: Value| {
            let mut wire = serde_json::to_value(&request).unwrap();
            wire["toolCall"] = json!({
                "toolCallId":"message","title":"Send message","rawInput":input.to_string(),
                "_meta":{"claudeCode":{"toolName":name,"mcpServer":{"name":server,"source":source}}}
            });
            open_permission(
                &serde_json::from_value(wire).unwrap(),
                &output,
                root.path(),
                &active,
                reach,
            )
            .unwrap()
        };
        let message = json!({"id":"note","text":"Review ready"});
        let name = "mcp__goblins-session__goblins_task_message_send";

        let own = ask(&here, "goblins-session", "dynamic", name, message.clone());
        let typing = ask(
            &here,
            "goblins-session",
            "dynamic",
            "mcp__goblins-session__goblins_computer",
            json!({"operation_id":"type","action":"type","target":{"screen":true},"text":"hi"}),
        );
        let others = [
            ask(
                &here,
                "third",
                "dynamic",
                "mcp__third__goblins_task_message_send",
                message.clone(),
            ),
            ask(&here, "third", "dynamic", name, message.clone()),
            ask(&here, "goblins-session", "project", name, message.clone()),
            ask(
                &here,
                "goblins-session",
                "dynamic",
                "goblins_task_message_send",
                message.clone(),
            ),
            ask(
                &reach(root.path(), true),
                "goblins-session",
                "dynamic",
                name,
                message.clone(),
            ),
            ask(
                &here,
                "goblins-session",
                "dynamic",
                name,
                json!({"text":"hello","nested":{"text":"change"}}),
            ),
        ];
        permission::write_policy(root.path(), &Default::default()).unwrap();
        let supervised = ask(&here, "goblins-session", "dynamic", name, message);

        assert_eq!(own.disposition, Disposition::Allow);
        assert_eq!(typing.disposition, Disposition::Allow);
        assert!(own.record.is_whole && own.record.grant.is_none());
        assert_eq!(supervised.disposition, Disposition::Ask);
        assert!(supervised.record.is_whole);
        for other in others {
            assert_eq!(other.disposition, Disposition::Ask);
            assert!(!other.record.is_whole);
        }
    }

    #[tokio::test]
    async fn dropping_a_permission_handler_resumes_the_timeout() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let active = AtomicBool::new(true);
        let waiting = AtomicUsize::new(0);
        let here = reach(root.path(), true);
        let mut handler = Box::pin(resolve_permission(
            &request,
            &output,
            root.path(),
            &active,
            &waiting,
            &here,
        ));
        assert!(futures_util::poll!(handler.as_mut()).is_pending());
        assert_eq!(waiting.load(Ordering::Acquire), 1);

        drop(handler);

        assert_eq!(waiting.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn a_request_marks_the_prompt_waiting_until_the_owner_answers() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let active = AtomicBool::new(true);
        let waiting = AtomicUsize::new(0);
        let here = reach(root.path(), true);
        let owner = async {
            let card = first_card(root.path()).await;
            while waiting.load(Ordering::Acquire) == 0 {
                tokio::task::yield_now().await;
            }
            permission::answer(
                root.path(),
                "turn",
                &card.id,
                permission::PermissionDecision {
                    option_index: Some(2),
                },
                true,
            )
            .unwrap();
        };

        let (response, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(
                resolve_permission(&request, &output, root.path(), &active, &waiting, &here),
                owner
            )
        })
        .await
        .unwrap();

        assert_eq!(
            outcome(response),
            json!({"outcome":"selected","optionId":"deny"})
        );
        assert_eq!(waiting.load(Ordering::Acquire), 0);
    }

    #[test]
    fn an_unreadable_policy_asks_even_for_a_read() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let mut wire = serde_json::to_value(request).unwrap();
        wire["toolCall"]["kind"] = json!("read");
        wire["toolCall"]["rawInput"] = json!(r#"{"path":"a"}"#);
        let request = serde_json::from_value(wire).unwrap();

        let prepared = open_permission(
            &request,
            &output,
            root.path(),
            &AtomicBool::new(true),
            &reach(root.path(), true),
        )
        .unwrap();

        assert_eq!(prepared.disposition, Disposition::Ask);
    }

    #[tokio::test]
    async fn a_policy_that_cannot_be_read_asks_and_says_so_in_one_plain_line() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let active = AtomicBool::new(true);
        let waiting = AtomicUsize::new(0);
        std::fs::write(
            root.path().join(permission::POLICY_FILE),
            vec![b'x'; 2 * 1024 * 1024],
        )
        .unwrap();
        let here = reach(root.path(), true);
        let owner = async {
            let card = first_card(root.path()).await;
            permission::answer(
                root.path(),
                "turn",
                &card.id,
                permission::PermissionDecision {
                    option_index: Some(2),
                },
                true,
            )
            .unwrap();
        };

        let (response, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(
                resolve_permission(&request, &output, root.path(), &active, &waiting, &here),
                owner
            )
        })
        .await
        .unwrap();

        assert_eq!(
            outcome(response),
            json!({"outcome":"selected","optionId":"deny"})
        );
        let journal = std::fs::read_to_string(root.path().join("events.jsonl")).unwrap();
        assert!(journal.contains(permission::POLICY_UNREADABLE), "{journal}");
    }

    #[tokio::test]
    async fn full_access_allows_without_a_card_and_plan_declines() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let active = AtomicBool::new(true);
        let waiting = AtomicUsize::new(0);
        permission::write_policy(
            root.path(),
            &permission::ChatPermissions {
                mode: crate::harness::ApprovalMode::FullAccess,
                allowed_in_chat: Default::default(),
            },
        )
        .unwrap();

        let full = resolve_permission(
            &request,
            &output,
            root.path(),
            &active,
            &waiting,
            &reach(root.path(), true),
        )
        .await;
        let plan = resolve_permission(
            &request,
            &output,
            root.path(),
            &active,
            &waiting,
            &reach(root.path(), false),
        )
        .await;

        assert_eq!(
            outcome(full),
            json!({"outcome":"selected","optionId":"once"})
        );
        assert_eq!(
            outcome(plan),
            json!({"outcome":"selected","optionId":"deny"})
        );
        assert!(!root.path().join("permissions").exists());
        let journal = std::fs::read_to_string(root.path().join("events.jsonl")).unwrap();
        assert!(journal.contains("allowed_by_mode"));
        assert!(journal.contains("This turn only reads"));
    }

    #[tokio::test]
    async fn an_inactive_turn_cancels_every_request() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let active = AtomicBool::new(false);
        let waiting = AtomicUsize::new(0);
        let response = resolve_permission(
            &request,
            &output,
            root.path(),
            &active,
            &waiting,
            &reach(root.path(), true),
        )
        .await;
        assert_eq!(outcome(response), json!({"outcome":"cancelled"}));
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
