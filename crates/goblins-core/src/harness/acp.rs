//! ACP v1 over the pinned SDK, inside the same Herdr-owned per-turn wrapper as
//! native drivers. The client opts into no filesystem or terminal callbacks.
use super::{
    Journal, LaunchDescriptor, MAX_EVENT_LINE, MAX_JOURNAL, Result, TurnReceipt, TurnState,
};
use crate::harness::{
    SandboxMode,
    permission::{self, PermissionKind, PermissionOption, PermissionRequest},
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
                directory,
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
    directory: &Path,
    transport: impl agent_client_protocol::ConnectTo<Client>,
    output: Arc<Mutex<AcpOutput>>,
    prompt_attempted: Arc<AtomicBool>,
) -> std::result::Result<StopReason, Error> {
    let messages = output.clone();
    let permissions = output.clone();
    let permission_directory = directory.to_owned();
    let permission_active = Arc::new(AtomicBool::new(false));
    let prompt_active = permission_active.clone();
    let allow_owner = descriptor.options.sandbox.mode == SandboxMode::ProjectWrite
        && !descriptor.options.restricted_review;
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
                let response = resolve_permission(
                    &request,
                    &permissions,
                    &permission_directory,
                    &permission_active,
                    allow_owner,
                )
                .await;
                responder.respond(response)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(transport, |connection: ConnectionTo<Agent>| async move {
            let (session, mut options) = tokio::time::timeout(SETUP_TIMEOUT, async {
                let init = connection
                    .send_request(InitializeRequest::new(ProtocolVersion::V1))
                    .block_task()
                    .await?;
                if init.protocol_version != ProtocolVersion::V1 {
                    return Err(Error::invalid_params());
                }
                {
                    let mut output = output.lock().map_err(|_| Error::internal_error())?;
                    let advertised =
                        serde_json::to_value(&init).map_err(|_| Error::invalid_params())?;
                    output
                        .journal
                        .emit(
                            "acp_capabilities",
                            None,
                            capability_snapshot(&advertised, allow_owner),
                        )
                        .map_err(|_| Error::internal_error())?;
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
                options = tokio::time::timeout(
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
            prompt_attempted.store(true, Ordering::Release);
            prompt_active.store(true, Ordering::Release);
            let prompt = connection
                .send_request(PromptRequest::new(
                    session.clone(),
                    vec![ContentBlock::Text(TextContent::new(prompt))],
                ))
                .block_task();
            tokio::pin!(prompt);
            let response = match tokio::time::timeout(prompt_timeout, &mut prompt).await {
                Ok(response) => {
                    prompt_active.store(false, Ordering::Release);
                    response?
                }
                Err(_) => {
                    prompt_active.store(false, Ordering::Release);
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

// The exact offered IDs remain in memory; the durable inbox contains only
// bounded, redacted display metadata and indices for this one SDK request.
struct PreparedPermission {
    record: PermissionRequest,
    ids: Vec<(usize, String)>,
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
    if !allow_owner || !active.load(Ordering::Acquire) {
        let _ = journal.emit(
            "permission_denied",
            Some("Permission requests require a live, contained writable ACP turn.".into()),
            json!({}),
        );
        return None;
    }
    let wire = serde_json::to_value(request).ok()?;
    let safe_text = |value: &str| -> String {
        let mut value = value.to_owned();
        for secret in &journal.secrets {
            value = value.replace(secret, "[redacted]");
        }
        value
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
    allow_owner: bool,
) -> RequestPermissionResponse {
    let cancelled = || RequestPermissionResponse::new(RequestPermissionOutcome::Cancelled);
    let Some(PreparedPermission { record, ids }) =
        open_permission(request, output, directory, active, allow_owner)
    else {
        return cancelled();
    };
    let until = tokio::time::Instant::now() + Duration::from_millis(permission::WAIT_MS as u64);
    let selected = loop {
        if !active.load(Ordering::Acquire)
            || tokio::time::Instant::now() >= until
            || crate::state::now_ms() >= record.expires_at_ms
        {
            break None;
        }
        match permission::decision(directory, &record.id) {
            Ok(Some(choice)) => break choice.option_index,
            Ok(None) => tokio::time::sleep(Duration::from_millis(200)).await,
            Err(_) => break None,
        }
    };
    // Recheck after observing a durable choice; a cancelled/expired request
    // never authorizes a new turn. Close before dispatching any selected option.
    let selected = selected.filter(|_| {
        active.load(Ordering::Acquire)
            && tokio::time::Instant::now() < until
            && crate::state::now_ms() < record.expires_at_ms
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
        Some("plan") => {
            if let Some(entries) = update.get("entries").and_then(Value::as_array) {
                output
                    .journal
                    .emit("agent_plan", None, plan_snapshot(entries))?;
            }
        }
        Some("config_option_update") => {
            if let Some(options) = update.get("configOptions").and_then(Value::as_array) {
                output.journal.emit(
                    "acp_config_options",
                    None,
                    config_snapshot(options, "update"),
                )?;
            }
        }
        Some("usage_update") => {
            if let Some(usage) = context_usage(update) {
                output.journal.emit("context_usage", None, usage)?;
            }
        }
        _ => {}
    }
    Ok(())
}

// Only report bounded, known, read-only model/mode/effort selections.
// Arbitrary option categories, descriptions, auth data, booleans and metadata
// are not part of the public projection. The journal redacts known secrets.
fn config_text(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|text| !text.is_empty() && text.len() <= 128 && !text.chars().any(char::is_control))
}

fn config_snapshot(options: &[Value], source: &str) -> Value {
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
fn capability_snapshot(init: &Value, allow_owner: bool) -> Value {
    let supported = |path: &str| init.pointer(path).and_then(Value::as_bool) == Some(true);
    json!({
        "protocol_version": 1,
        "load_session": supported("/agentCapabilities/loadSession"),
        "prompt_image": supported("/agentCapabilities/promptCapabilities/image"),
        "prompt_audio": supported("/agentCapabilities/promptCapabilities/audio"),
        "prompt_embedded_context": supported("/agentCapabilities/promptCapabilities/embeddedContext"),
        "auth_method_count": init.get("authMethods").and_then(Value::as_array).map_or(0, Vec::len),
        "permission_policy": if allow_owner { "owner_once" } else { "cancel_all" },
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
            Some(json!({"content":content,"status":status}))
        })
        .collect();
    json!({"entries":items,"truncated":entries.len() > 32})
}

// ACP context consumption is distinct from billing or subscription quota.
// Do not forward raw cost metadata or guess a missing value.
fn context_usage(update: &Value) -> Option<Value> {
    let used = update.get("used")?.as_u64()?;
    let size = update.get("size")?.as_u64()?;
    if size == 0 {
        return None;
    }
    Some(json!({"used":used,"size":size}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn permission_fixture(directory: &Path) -> (Mutex<AcpOutput>, RequestPermissionRequest) {
        let mut journal = Journal::new(directory, "turn").unwrap();
        journal.session_id = Some("session".into());
        journal.secrets = vec!["private-test-token".into()];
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
                journal,
                final_text: None,
            }),
            request,
        )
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
        let (response, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(
                resolve_permission(&request, &output, root.path(), &active, true),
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
    async fn permissions_cancel_inactive_or_uncontained_turns() {
        let root = tempfile::tempdir().unwrap();
        let (output, request) = permission_fixture(root.path());
        let active = AtomicBool::new(true);
        let response = resolve_permission(&request, &output, root.path(), &active, false).await;
        assert_eq!(
            serde_json::to_value(response).unwrap()["outcome"],
            json!({"outcome":"cancelled"})
        );
        active.store(false, Ordering::Release);
        let response = resolve_permission(&request, &output, root.path(), &active, true).await;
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
    }
}
