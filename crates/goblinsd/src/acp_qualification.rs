//! Explicit single-session ACP v1 qualification, not a task driver. It never
//! exposes file/terminal callbacks or approves permission requests. The local
//! adapter is executable code and must already be trusted by the operator.
use agent_client_protocol::{
    AcpAgent, Agent, Client, Error,
    schema::ProtocolVersion,
    v1::{
        ConnectionTo,
        schema::{
            ContentBlock, InitializeRequest, McpServer, McpServerStdio, NewSessionRequest,
            PermissionOptionKind, PromptRequest, RequestPermissionOutcome,
            RequestPermissionRequest, RequestPermissionResponse, SelectedPermissionOutcome,
            SessionNotification, TextContent,
        },
    },
};
use anyhow::{Context, Result, ensure};
use goblins_core::qualification_picture::{PICTURE_DIGITS, PICTURE_SERVER, PICTURE_TOOL};
use serde::Serialize;
use serde_json::Value;
use std::{
    io::Read,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const MAX_PROMPT: u64 = 256 * 1024;
const MAX_TEXT: usize = 256 * 1024;
const MAX_EVENTS: usize = 4096;
const PICTURE_PROMPT: &str = "Call the show_picture tool of the goblins-qualification server once. It returns a picture of twelve digits. Reply with only those twelve digits, or with the word unseen if you cannot see the picture.";
const MAX_PICTURE_REPLY: usize = 200;

#[derive(Default, Serialize)]
struct Projection {
    session: Option<Value>,
    assistant_text: String,
    message_chunks: usize,
    tool_calls: usize,
    tool_updates: usize,
    denied_permissions: usize,
    ignored_other_session: usize,
    truncated: bool,
}

impl Projection {
    fn receive(&mut self, value: Value) {
        if self.session.as_ref() != value.get("sessionId") || self.session.is_none() {
            self.ignored_other_session = self.ignored_other_session.saturating_add(1);
            return;
        }
        let update = &value["update"];
        if self
            .message_chunks
            .saturating_add(self.tool_calls)
            .saturating_add(self.tool_updates)
            >= MAX_EVENTS
        {
            self.truncated = true;
            return;
        }
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk") => {
                self.message_chunks += 1;
                if update["content"]["type"] == "text"
                    && let Some(text) = update["content"]["text"].as_str()
                {
                    let remaining = MAX_TEXT.saturating_sub(self.assistant_text.len());
                    if text.len() <= remaining {
                        self.assistant_text.push_str(text);
                    } else {
                        self.truncated = true;
                    }
                }
            }
            Some("tool_call") => self.tool_calls += 1,
            Some("tool_call_update") => self.tool_updates += 1,
            // Agent thoughts, raw tool arguments and arbitrary metadata are
            // deliberately excluded from this report.
            _ => {}
        }
    }
}

fn checked_directory(cwd: &Path, timeout_seconds: u64) -> Result<PathBuf> {
    ensure!(cwd.is_absolute(), "qualification cwd must be absolute");
    let cwd: PathBuf = cwd
        .canonicalize()
        .context("resolve qualification directory")?;
    ensure!(cwd.is_dir(), "qualification cwd must be a directory");
    ensure!(
        (1..=600).contains(&timeout_seconds),
        "timeout must be 1-600 seconds"
    );
    Ok(cwd)
}

pub async fn qualify(
    argv: &[String],
    cwd: &Path,
    prompt_file: &Path,
    timeout_seconds: u64,
) -> Result<Value> {
    let cwd = checked_directory(cwd, timeout_seconds)?;
    let metadata = std::fs::symlink_metadata(prompt_file).context("read prompt metadata")?;
    ensure!(
        metadata.is_file() && !metadata.file_type().is_symlink(),
        "prompt must be a regular file"
    );
    let mut prompt = String::new();
    std::fs::File::open(prompt_file)?
        .take(MAX_PROMPT + 1)
        .read_to_string(&mut prompt)?;
    ensure!(
        !prompt.trim().is_empty() && prompt.len() as u64 <= MAX_PROMPT && !prompt.contains('\0'),
        "invalid or oversized prompt"
    );
    let (stop_reason, events, _, _) =
        exchange(argv, cwd, prompt, Vec::new(), None, timeout_seconds).await?;
    Ok(serde_json::json!({
        "protocol": "acp-v1",
        "stop_reason": stop_reason,
        "events": events,
        "permission_policy": "cancel_all",
        "scope": "explicit single-session qualification; not a durable task, sandbox or provider certification"
    }))
}

pub async fn qualify_tool_pictures(argv: &[String], timeout_seconds: u64) -> Result<Value> {
    ensure!(
        (1..=600).contains(&timeout_seconds),
        "timeout must be 1-600 seconds"
    );
    let scratch = std::env::temp_dir().join(format!(
        "goblins-picture-qualification-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::DirBuilder::new().mode(0o700).create(&scratch)?;
    let qualified = qualify_in(argv, &scratch, timeout_seconds).await;
    let cleared = std::fs::remove_dir_all(&scratch);
    let report = qualified?;
    cleared.context("clear the qualification's scratch folder")?;
    Ok(report)
}

async fn qualify_in(argv: &[String], scratch: &Path, timeout_seconds: u64) -> Result<Value> {
    let work = scratch.join("work");
    std::fs::DirBuilder::new().mode(0o700).create(&work)?;
    let digits = uuid::Uuid::new_v4()
        .as_bytes()
        .iter()
        .take(PICTURE_DIGITS)
        .map(|byte| char::from(b'0' + byte % 10))
        .collect::<String>();
    let digits_file = scratch.join("digits");
    let served_file = scratch.join("served");
    goblins_core::controller::write_private(&digits_file, digits.as_bytes())?;
    let server_name = format!(
        "{PICTURE_SERVER}-{}",
        &uuid::Uuid::new_v4().simple().to_string()[..12]
    );
    let identity = format!("mcp__{server_name}__{PICTURE_TOOL}");
    let server = McpServer::Stdio(
        McpServerStdio::new(server_name, std::env::current_exe()?).args(vec![
            "internal-picture-tool".into(),
            "--digits-file".into(),
            digits_file.to_string_lossy().into_owned(),
            "--served-file".into(),
            served_file.to_string_lossy().into_owned(),
        ]),
    );
    let (stop_reason, events, assistant_text, is_granted) = exchange(
        argv,
        work.canonicalize()?,
        PICTURE_PROMPT.into(),
        vec![server],
        Some(identity),
        timeout_seconds,
    )
    .await?;
    let is_picture_served = served_file.exists();
    let reply = assistant_text.trim();
    let is_reply_short = reply.chars().count() <= MAX_PICTURE_REPLY;
    let read = reply
        .chars()
        .filter(char::is_ascii_digit)
        .collect::<String>();
    Ok(serde_json::json!({
        "protocol": "acp-v1",
        "stop_reason": stop_reason,
        "events": events,
        "tool_pictures": {
            "passes": is_granted && is_picture_served && is_reply_short && read == digits,
            "picture_served": is_picture_served,
            "permission_granted": is_granted,
            "reply_within_bound": is_reply_short,
        },
        "permission_policy": "allow_the_picture_tool_once",
        "scope": "whether this agent passes a picture a tool returned to its model; not a sandbox or provider certification"
    }))
}

async fn exchange(
    argv: &[String],
    cwd: PathBuf,
    prompt: String,
    servers: Vec<McpServer>,
    allowed_tool: Option<String>,
    timeout_seconds: u64,
) -> Result<(Value, Value, String, bool)> {
    let granted = Arc::new(AtomicBool::new(false));
    let was_granted = granted.clone();
    let agent = AcpAgent::from_args(argv)?;
    let projection = Arc::new(Mutex::new(Projection::default()));
    let messages = projection.clone();
    let permissions = projection.clone();
    let binding = projection.clone();
    let exchange = Client
        .v1()
        .name("goblins-qualification")
        .on_receive_notification(
            async move |notification: SessionNotification, _cx| {
                let value =
                    serde_json::to_value(notification).map_err(|_| Error::invalid_params())?;
                messages
                    .lock()
                    .map_err(|_| Error::invalid_params())?
                    .receive(value);
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _cx| {
                let title = serde_json::to_value(&request.tool_call)
                    .ok()
                    .and_then(|call| call["title"].as_str().map(str::to_owned));
                let is_the_picture_tool = allowed_tool
                    .as_deref()
                    .is_some_and(|tool| title.as_deref() == Some(tool));
                let allowed = request
                    .options
                    .iter()
                    .find(|option| option.kind == PermissionOptionKind::AllowOnce)
                    .filter(|_| is_the_picture_tool && !granted.swap(true, Ordering::SeqCst));
                if let Some(option) = allowed {
                    return responder.respond(RequestPermissionResponse::new(
                        RequestPermissionOutcome::Selected(SelectedPermissionOutcome::new(
                            option.option_id.clone(),
                        )),
                    ));
                }
                {
                    let mut state = permissions.lock().map_err(|_| Error::invalid_params())?;
                    state.denied_permissions = state.denied_permissions.saturating_add(1);
                }
                responder.respond(RequestPermissionResponse::new(
                    RequestPermissionOutcome::Cancelled,
                ))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(agent, |connection: ConnectionTo<Agent>| async move {
            let init = connection
                .send_request(InitializeRequest::new(ProtocolVersion::V1))
                .block_task()
                .await?;
            if init.protocol_version != ProtocolVersion::V1 {
                return Err(Error::invalid_params());
            }
            let session = connection
                .send_request(NewSessionRequest::new(cwd).mcp_servers(servers))
                .block_task()
                .await?;
            let id = session.session_id;
            {
                binding.lock().map_err(|_| Error::invalid_params())?.session =
                    Some(serde_json::to_value(&id).map_err(|_| Error::invalid_params())?);
            }
            let reply = connection
                .send_request(PromptRequest::new(
                    id,
                    vec![ContentBlock::Text(TextContent::new(prompt))],
                ))
                .block_task()
                .await?;
            // Expose only the stop reason, not arbitrary provider metadata.
            serde_json::to_value(reply.stop_reason).map_err(|_| Error::invalid_params())
        });
    let stop_reason = tokio::time::timeout(Duration::from_secs(timeout_seconds), exchange)
        .await
        .context("ACP qualification timed out; inspect any partial adapter effects; do not retry automatically")?
        .map_err(|_| anyhow::anyhow!("ACP qualification exchange failed; inspect private adapter diagnostics before any retry"))?;
    let result = projection
        .lock()
        .map_err(|_| anyhow::anyhow!("ACP projection unavailable"))?;
    Ok((
        stop_reason,
        serde_json::to_value(&*result)?,
        result.assistant_text.clone(),
        was_granted.load(Ordering::SeqCst),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn projection_ignores_other_sessions_and_private_payloads() {
        let mut p = Projection {
            session: Some(json!("s")),
            ..Projection::default()
        };
        for (session, update) in [
            (
                "other",
                json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"wrong"}}),
            ),
            (
                "s",
                json!({"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"hidden"}}),
            ),
            (
                "s",
                json!({"sessionUpdate":"tool_call","rawInput":{"secret":"hidden"}}),
            ),
            (
                "s",
                json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"hello"}}),
            ),
        ] {
            p.receive(json!({"sessionId":session,"update":update}));
        }
        assert_eq!(p.assistant_text, "hello");
        assert_eq!(p.tool_calls, 1);
        assert_eq!(p.message_chunks, 1);
        assert_eq!(p.ignored_other_session, 1);
        assert!(!serde_json::to_string(&p).unwrap().contains("hidden"));
    }

    #[test]
    fn text_and_event_limits_are_enforced() {
        let mut p = Projection {
            session: Some(json!("s")),
            ..Projection::default()
        };
        p.receive(json!({"sessionId":"s","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"x".repeat(MAX_TEXT + 1)}}}));
        assert!(p.truncated);
        assert!(p.assistant_text.is_empty());
        p.tool_calls = MAX_EVENTS;
        p.receive(json!({"sessionId":"s","update":{"sessionUpdate":"tool_call_update"}}));
        assert_eq!(p.tool_updates, 0);
    }
}
