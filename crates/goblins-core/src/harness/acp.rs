//! ACP v1 over the pinned SDK, inside the same Herdr-owned per-turn wrapper as
//! native drivers. The client opts into no filesystem or terminal callbacks.
use super::{
    Journal, LaunchDescriptor, MAX_EVENT_LINE, MAX_JOURNAL, Result, TurnReceipt, TurnState,
};
use agent_client_protocol::{
    Agent, ByteStreams, Client, Error,
    schema::ProtocolVersion,
    v1::{
        ConnectionTo,
        schema::{
            CancelNotification, ContentBlock, InitializeRequest, LoadSessionRequest, McpServer,
            McpServerStdio, NewSessionRequest, PromptRequest, RequestPermissionOutcome,
            RequestPermissionRequest, RequestPermissionResponse, SessionConfigKind,
            SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelect,
            SessionConfigSelectOptions, SessionId, SessionNotification,
            SetSessionConfigOptionRequest, StopReason, TextContent,
        },
    },
};
use anyhow::Context;
use serde_json::{Value, json};
use std::{
    path::Path,
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{io::AsyncReadExt, process::Command};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

const SETUP_TIMEOUT: Duration = Duration::from_secs(15);
const CANCEL_GRACE: Duration = Duration::from_secs(3);
const MAX_FINAL_TEXT: usize = MAX_EVENT_LINE / 8;

struct AcpOutput {
    journal: Journal,
    final_text: Option<String>,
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
        directory,
    )?;
    let mut command = Command::new(&launch.executable);
    command
        .args(launch.args)
        .current_dir(&descriptor.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    journal.secrets = super::environment(&mut command, &descriptor.environment)?;
    journal.emit("started", None, json!({"kind": descriptor.kind}))?;
    journal.session_id = None;
    let output = Arc::new(Mutex::new(AcpOutput {
        journal,
        final_text: Some(String::new()),
    }));
    let prompt_attempted = Arc::new(AtomicBool::new(false));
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
                transport,
                output.clone(),
                prompt_attempted.clone(),
            )
            .await;
            // The prompt reply is authoritative. A conforming adapter exits
            // when stdin closes. Bound the wait if an adapter ignores EOF.
            if tokio::time::timeout(CANCEL_GRACE, child.wait())
                .await
                .is_err()
            {
                let _ = child.kill().await;
            }
            result
        }
        Err(_) => Err(Error::internal_error()),
    };
    let (state, error) = match result {
        Ok(StopReason::EndTurn) => (TurnState::Completed, None),
        Ok(StopReason::Cancelled) => (
            TurnState::Cancelled,
            Some("ACP adapter confirmed cancellation."),
        ),
        Ok(StopReason::Refusal) => (
            TurnState::Failed,
            Some("ACP adapter refused to complete the turn."),
        ),
        Ok(_) => (
            TurnState::Failed,
            Some("ACP adapter ended the turn before completing it."),
        ),
        Err(_) if prompt_attempted.load(Ordering::Acquire) => (
            TurnState::Uncertain,
            Some(
                "ACP transport ended without an authoritative prompt reply. Inspect partial work before continuing.",
            ),
        ),
        Err(_) => (
            TurnState::Failed,
            Some(
                "Could not initialize, load, or configure the ACP session. Check the adapter, account, and supported session options.",
            ),
        ),
    };
    let mut output = output
        .lock()
        .map_err(|_| anyhow::anyhow!("ACP event journal unavailable"))?;
    if state == TurnState::Completed
        && let Some(text) = output
            .final_text
            .take()
            .filter(|text| !text.trim().is_empty())
    {
        output.journal.emit("message", Some(text), json!({}))?;
    }
    let journal = &mut output.journal;
    let receipt = TurnReceipt {
        version: 1,
        turn_id: descriptor.turn_id.clone(),
        state,
        provider_session_id: journal
            .session_id
            .clone()
            .or_else(|| descriptor.resume_id.clone()),
        exit_code: None,
        error: error.map(str::to_owned),
    };
    journal.finish(&receipt)?;
    crate::controller::write_json(&directory.join("result.json"), &receipt)?;
    Ok(if state == TurnState::Completed { 0 } else { 1 })
}

async fn exchange(
    descriptor: &LaunchDescriptor,
    transport: impl agent_client_protocol::ConnectTo<Client>,
    output: Arc<Mutex<AcpOutput>>,
    prompt_attempted: Arc<AtomicBool>,
) -> std::result::Result<StopReason, Error> {
    let messages = output.clone();
    let permissions = output.clone();
    let cwd = descriptor.cwd.clone();
    let resume = descriptor.resume_id.clone().map(SessionId::new);
    let prompt = descriptor.text.clone();
    let model = descriptor.model.clone();
    let effort = descriptor.options.effort.map(|effort| effort.as_str());
    let prompt_timeout = Duration::from_secs(descriptor.options.timeout_seconds.unwrap_or(3600));
    let servers = descriptor
        .options
        .mcp_bridge
        .as_ref()
        .map(|bridge| {
            McpServer::Stdio(
                McpServerStdio::new("goblins", &bridge.command).args(bridge.args.clone()),
            )
        })
        .into_iter()
        .collect::<Vec<_>>();
    Client
        .v1()
        .name("goblins")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                let mut output = messages.lock().map_err(|_| Error::internal_error())?;
                if !notification.session_id.0.as_ref().eq(output
                    .journal
                    .session_id
                    .as_deref()
                    .unwrap_or(""))
                {
                    return Ok(());
                }
                let update = serde_json::to_value(notification.update)
                    .map_err(|_| Error::invalid_params())?;
                project_update(&mut output, &update).map_err(|_| Error::internal_error())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                {
                    let mut output = permissions.lock().map_err(|_| Error::internal_error())?;
                    let journal = &mut output.journal;
                    if Some(request.session_id.0.as_ref()) == journal.session_id.as_deref() {
                        journal
                            .emit(
                                "permission_denied",
                                Some(
                                    "This ACP connection does not grant agent permission requests."
                                        .into(),
                                ),
                                json!({}),
                            )
                            .map_err(|_| Error::internal_error())?;
                    }
                }
                responder.respond(RequestPermissionResponse::new(
                    RequestPermissionOutcome::Cancelled,
                ))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, |connection: ConnectionTo<Agent>| async move {
            let (session, options) = tokio::time::timeout(SETUP_TIMEOUT, async {
                let init = connection
                    .send_request(InitializeRequest::new(ProtocolVersion::V1))
                    .block_task()
                    .await?;
                if init.protocol_version != ProtocolVersion::V1 {
                    return Err(Error::invalid_params());
                }
                if let Some(id) = resume {
                    if !init.agent_capabilities.load_session {
                        return Err(Error::invalid_params());
                    }
                    let response = connection
                        .send_request(LoadSessionRequest::new(id.clone(), cwd).mcp_servers(servers))
                        .block_task()
                        .await?;
                    Ok((id, response.config_options.unwrap_or_default()))
                } else {
                    let response = connection
                        .send_request(NewSessionRequest::new(cwd).mcp_servers(servers))
                        .block_task()
                        .await?;
                    Ok((
                        response.session_id,
                        response.config_options.unwrap_or_default(),
                    ))
                }
            })
            .await
            .map_err(|_| Error::internal_error())??;
            if session.0.is_empty() || session.0.len() > 256 || session.0.contains('\0') {
                return Err(Error::invalid_params());
            }
            {
                let mut output = output.lock().map_err(|_| Error::internal_error())?;
                let journal = &mut output.journal;
                let id = session.0.to_string();
                // Replay emitted by session/load happened before the binding in
                // this invocation and will not be attributed to the new turn.
                journal
                    .emit("session", None, json!({"id": id}))
                    .map_err(|_| Error::internal_error())?;
                journal.session_id = Some(id);
                journal
                    .file
                    .sync_all()
                    .map_err(|_| Error::internal_error())?;
            }
            if model.is_some() || effort.is_some() {
                tokio::time::timeout(
                    SETUP_TIMEOUT,
                    configure(&connection, &session, options, model.as_deref(), effort),
                )
                .await
                .map_err(|_| Error::internal_error())??;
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
            prompt_attempted.store(true, Ordering::Release);
            let prompt = connection
                .send_request(PromptRequest::new(
                    session.clone(),
                    vec![ContentBlock::Text(TextContent::new(prompt))],
                ))
                .block_task();
            tokio::pin!(prompt);
            let response = match tokio::time::timeout(prompt_timeout, &mut prompt).await {
                Ok(response) => response?,
                Err(_) => {
                    connection.send_notification(CancelNotification::new(session))?;
                    tokio::time::timeout(CANCEL_GRACE, &mut prompt)
                        .await
                        .map_err(|_| Error::internal_error())??
                }
            };
            Ok(response.stop_reason)
        })
        .await
}

async fn configure(
    connection: &ConnectionTo<Agent>,
    session: &SessionId,
    mut options: Vec<SessionConfigOption>,
    model: Option<&str>,
    effort: Option<&str>,
) -> std::result::Result<(), Error> {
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
                .await?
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

fn project_update(output: &mut AcpOutput, update: &Value) -> Result<()> {
    match update["sessionUpdate"].as_str() {
        Some("agent_message_chunk") if update["content"]["type"] == "text" => {
            let text = update.pointer("/content/text");
            let chunk = text.and_then(Value::as_str).unwrap_or_default();
            if let Some(final_text) = &mut output.final_text {
                if final_text.len() + chunk.len() <= MAX_FINAL_TEXT {
                    final_text.push_str(chunk);
                } else {
                    output.final_text = None;
                }
            }
            output.journal.text("text_delta", text)?;
        }
        Some("tool_call") | Some("tool_call_update") => {
            let start = update["sessionUpdate"] == "tool_call";
            if start {
                // Text before tool work is live commentary. Review consumes
                // only the response after the final tool boundary.
                output.final_text = Some(String::new());
            }
            let status = update["status"].as_str();
            let kind = if start {
                "tool_start"
            } else if matches!(status, Some("completed" | "failed")) {
                "tool_end"
            } else {
                "tool_update"
            };
            output.journal.emit(kind, None, json!({"id": update.get("toolCallId"), "name": update.get("title"), "status": status}))?;
        }
        _ => {}
    }
    Ok(())
}
