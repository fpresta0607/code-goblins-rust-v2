use super::{
    MAX_DESCRIPTOR, MAX_EVENT_LINE, MAX_JOURNAL, MAX_PROMPT, sandbox::SandboxedCommand, types::*,
};
use crate::{
    child_process, controller,
    environment::ResolvedEnvironment,
    secrets::{HeldText, Scrubber, SecretValue},
    state::now_ms,
};
use anyhow::Context;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{File, OpenOptions},
    io::{IsTerminal, Read, Seek, SeekFrom, Write},
    path::Path,
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::mpsc,
};

#[path = "acp.rs"]
pub(super) mod acp;
#[path = "pi_rpc.rs"]
mod pi_rpc;

/// Called only by the hidden goblinsd internal-harness-run command, which is
/// itself launched and tracked by Herdr. Does not start a daemon or a PTY.
/// A durable exclusive claim prevents a duplicate wrapper from repeating work.
pub async fn run_wrapper(descriptor_path: &Path) -> Result<i32> {
    let descriptor: LaunchDescriptor = read_private(descriptor_path, MAX_DESCRIPTOR)?;
    validate_descriptor(&descriptor)?;
    if descriptor.interactive {
        return Err(HarnessError::Invalid(
            "interactive descriptor requires the interactive wrapper".into(),
        ));
    }
    let directory = descriptor_path
        .parent()
        .context("descriptor needs a parent")?;
    claim(directory)?;
    let mut journal = Journal::new(directory, &descriptor.turn_id)?;
    journal.session_id = descriptor.resume_id.clone();
    journal.emit("user", Some(descriptor.text.clone()), json!({}))?;
    if descriptor.kind == HarnessKind::Acp {
        return acp::run(&descriptor, directory, journal).await;
    }
    let outcome = if descriptor.options.pi_rpc {
        pi_rpc::execute(&descriptor, &mut journal, directory).await
    } else {
        execute(&descriptor, &mut journal, directory).await
    };
    let receipt = match outcome {
        Ok(receipt) => receipt,
        Err(_) => TurnReceipt {
            version: 1, turn_id: descriptor.turn_id.clone(), state: TurnState::Failed,
            provider_session_id: journal.session_id.clone(), exit_code: None,
            // Process/environment errors can include secret values. Keep the
            // public error categorical; raw diagnostics never go to the PTY.
            error: Some("provider launch or structured transport failed; check executable, login, and private environment configuration".into()),
        },
    };
    // Reserve journal space for final metadata even at the output boundary.
    journal.finish(&receipt)?;
    controller::write_json(&directory.join("result.json"), &receipt)?;
    Ok(if receipt.state == TurnState::Completed {
        0
    } else {
        1
    })
}

/// Inherit the Herdr PTY unchanged. This wrapper owns no PTY or protocol parser;
/// it starts one native interactive resume and records its observed exit.
pub async fn run_interactive(descriptor_path: &Path) -> Result<i32> {
    let descriptor: LaunchDescriptor = read_private(descriptor_path, MAX_DESCRIPTOR)?;
    validate_descriptor(&descriptor)?;
    if !descriptor.interactive {
        return Err(HarnessError::Invalid(
            "structured descriptor cannot enter interactive mode".into(),
        ));
    }
    let directory = descriptor_path
        .parent()
        .context("descriptor needs a parent")?;
    claim(directory)?;
    let outcome = execute_interactive(&descriptor, directory).await;
    let receipt=match outcome {
        Ok(receipt)=>receipt,
        Err(_)=>TurnReceipt {version:1,turn_id:descriptor.turn_id.clone(),state:TurnState::Failed,
            provider_session_id:descriptor.resume_id.clone(),exit_code:None,
            error:Some("interactive resume failed before an observed exit; check the PTY, provider version, and frozen environment/sandbox configuration".into())},
    };
    controller::write_json(&directory.join("result.json"), &receipt)?;
    Ok(if receipt.state == TurnState::Completed {
        0
    } else {
        1
    })
}

fn claim(directory: &Path) -> Result<()> {
    controller::private_dir(directory)?;
    let file = open_new(&directory.join("claimed")).map_err(|_| {
        HarnessError::Conflict(
            "this immutable invocation was already claimed; inspect its receipt".into(),
        )
    })?;
    file.sync_all()?;
    File::open(directory)?.sync_all()?;
    Ok(())
}

async fn execute_interactive(d: &LaunchDescriptor, directory: &Path) -> Result<TurnReceipt> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err(HarnessError::Invalid(
            "interactive takeover requires the inherited Herdr terminal".into(),
        ));
    }
    let mut args = provider_argv(d);
    let generated = super::mcp_config::prepare(d, directory, &mut args)?;
    let launch = super::sandbox::prepare(d, args, &generated)?;
    // Herdr's Ctrl+C reaches this wrapper, Bubblewrap and the application in
    // one foreground group; only the application may act on it.
    let _interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
    let (mut command, _secrets) = provider_command(&launch, &d.environment)?;
    command
        .current_dir(&d.cwd)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .kill_on_drop(true);
    let mut child = command.spawn()?;
    let (code, error) = match tokio::time::timeout(
        Duration::from_secs(d.options.timeout_seconds.unwrap_or(3600)),
        child.wait(),
    )
    .await
    {
        Ok(status) => (status?.code(), None),
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            (
                None,
                Some("interactive takeover exceeded its frozen time budget".to_owned()),
            )
        }
    };
    let state = if error.is_some() {
        TurnState::Failed
    } else {
        match code {
            Some(0) => TurnState::Completed,
            Some(_) => TurnState::Failed,
            None => TurnState::Uncertain,
        }
    };
    Ok(TurnReceipt {
        version: 1,
        turn_id: d.turn_id.clone(),
        state,
        provider_session_id: d.resume_id.clone(),
        exit_code: code,
        error: error.or_else(|| {
            (state != TurnState::Completed).then(|| {
                "interactive provider ended without a successful exit; inspect partial work".into()
            })
        }),
    })
}

pub(super) fn validate_descriptor(value: &LaunchDescriptor) -> Result<()> {
    super::validate_id(&value.turn_id)?;
    if value.version != 1
        || !value.executable.is_absolute()
        || !value.cwd.is_absolute()
        || !value.pi_session_file.is_absolute()
        || value.text.trim().is_empty()
        || value.text.len() > MAX_PROMPT
        || value.text.contains('\0')
    {
        return Err(HarnessError::Invalid(
            "invalid private launch descriptor".into(),
        ));
    }
    if value
        .model
        .as_ref()
        .is_some_and(|s| s.is_empty() || s.len() > 256 || s.contains('\0'))
        || value
            .resume_id
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 256 || s.contains('\0'))
        || value
            .options
            .pi_provider
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 128 || s.contains('\0'))
        || value
            .options
            .timeout_seconds
            .is_some_and(|n| n == 0 || n > 86_400)
    {
        return Err(HarnessError::Invalid(
            "invalid model, session, provider, or timeout".into(),
        ));
    }
    if value.options.pi_rpc && (value.kind != HarnessKind::Pi || value.options.restricted_review) {
        return Err(HarnessError::Invalid(
            "Pi RPC is available only for regular Pi conversations".into(),
        ));
    }
    if value.kind == HarnessKind::Acp {
        if value.interactive
            || value.options.claude_permission_mode != ClaudePermissionMode::Default
            || value.options.codex_sandbox != CodexSandbox::WorkspaceWrite
        {
            return Err(HarnessError::Invalid(
                "ACP chat uses the explicit adapter profile and does not support native permission mode or takeover controls".into(),
            ));
        }
        if value.options.restricted_review
            && value.options.sandbox.mode != SandboxMode::ProjectReadonly
        {
            return Err(HarnessError::Invalid(
                "restricted ACP planning and review require a read-only worktree sandbox".into(),
            ));
        }
        if value.options.acp_arguments.len() > 256
            || value
                .options
                .acp_arguments
                .iter()
                .any(|arg| arg.len() > 4096 || arg.contains('\0'))
        {
            return Err(HarnessError::Invalid(
                "invalid ACP adapter arguments".into(),
            ));
        }
    } else if !value.options.acp_arguments.is_empty() {
        return Err(HarnessError::Invalid(
            "ACP arguments require the ACP driver".into(),
        ));
    }
    if value.options.effort.is_some() && (value.kind == HarnessKind::Pi || value.model.is_none()) {
        return Err(HarnessError::Invalid(
            "explicit effort requires a model and a supported ACP, Codex, or Claude driver".into(),
        ));
    }
    if value
        .options
        .claude_mcp_config
        .as_ref()
        .is_some_and(|p| !p.is_absolute())
    {
        return Err(HarnessError::Invalid(
            "MCP configuration must be an absolute file path".into(),
        ));
    }
    if let Some(bridge) = &value.options.mcp_bridge {
        super::mcp_config::validate(bridge)?;
        if value.options.claude_mcp_config.is_some() {
            return Err(HarnessError::Invalid(
                "managed MCP bridge and an explicit Claude MCP config cannot be combined".into(),
            ));
        }
    }
    if value.options.restricted_review
        && value.kind == HarnessKind::Pi
        && value.options.mcp_bridge.is_some()
    {
        return Err(HarnessError::Invalid(
            "restricted Pi review does not load MCP; provide its review context in the prompt"
                .into(),
        ));
    }
    if value.interactive && (value.resume_id.is_none() || value.options.restricted_review) {
        return Err(HarnessError::Invalid("interactive takeover requires an explicit saved session and cannot weaken restricted-review options".into()));
    }
    super::sandbox::validate(&value.options.sandbox, &value.cwd)?;
    validate_environment(&value.environment)
}

pub(super) fn validate_environment(value: &ChildEnvironment) -> Result<()> {
    let valid_key = |key: &str| {
        !key.is_empty()
            && key.len() <= 256
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            && !key.as_bytes()[0].is_ascii_digit()
    };
    if value.inherit.len()
        + value.unset.len()
        + value.set.len()
        + value.secret_files.len()
        + value.secret_environment.len()
        > 256
        || value
            .inherit
            .iter()
            .chain(&value.unset)
            .chain(value.set.keys())
            .chain(value.secret_files.keys())
            .chain(value.secret_environment.keys())
            .chain(value.secret_environment.values())
            .any(|k| !valid_key(k))
        || value
            .set
            .values()
            .any(|v| v.len() > 32 * 1024 || v.contains('\0'))
        || value.secret_files.values().any(|p| !p.is_absolute())
        || value.secret_files.keys().any(|k| value.set.contains_key(k))
        || value
            .secret_environment
            .keys()
            .any(|k| value.set.contains_key(k) || value.secret_files.contains_key(k))
        || value
            .inherit
            .iter()
            .chain(value.set.keys())
            .chain(value.secret_files.keys())
            .chain(value.secret_environment.keys())
            .any(|k| child_process::steers_the_loader(k))
        || value.set.contains_key("PATH")
    {
        return Err(HarnessError::Invalid(
            "invalid child environment or conflicting secret references".into(),
        ));
    }
    if serde_json::to_vec(value)?.len() > 256 * 1024 {
        return Err(HarnessError::Invalid(
            "child environment exceeds 256 KiB".into(),
        ));
    }
    Ok(())
}

fn provider_argv(d: &LaunchDescriptor) -> Vec<String> {
    let mut args: Vec<String> = match d.kind {
        HarnessKind::ClaudeCode if d.interactive => Vec::new(),
        HarnessKind::ClaudeCode => [
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
        ]
        .map(str::to_owned)
        .into(),
        HarnessKind::Codex => {
            let sandbox = match if d.options.restricted_review {
                CodexSandbox::ReadOnly
            } else {
                d.options.codex_sandbox
            } {
                CodexSandbox::ReadOnly => "read-only",
                CodexSandbox::WorkspaceWrite => "workspace-write",
            };
            if d.interactive {
                vec!["resume".into(), "--sandbox".into(), sandbox.into()]
            } else {
                vec![
                    "exec".into(),
                    "--json".into(),
                    "--sandbox".into(),
                    sandbox.into(),
                ]
            }
        }
        HarnessKind::Acp => unreachable!("ACP uses its negotiated transport"),
        HarnessKind::Pi if d.interactive => vec!["--session".into()],
        HarnessKind::Pi if d.options.pi_rpc => {
            ["--mode", "rpc", "--session"].map(str::to_owned).into()
        }
        HarnessKind::Pi => ["--print", "--mode", "json", "--session"]
            .map(str::to_owned)
            .into(),
    };
    if d.kind == HarnessKind::Pi {
        args.push(d.pi_session_file.to_string_lossy().into_owned());
    }
    if let Some(model) = &d.model {
        args.extend(["--model".into(), model.clone()]);
    }
    if let Some(effort) = d.options.effort {
        match d.kind {
            HarnessKind::ClaudeCode => args.extend(["--effort".into(), effort.as_str().into()]),
            HarnessKind::Codex => args.extend([
                "-c".into(),
                format!("model_reasoning_effort={}", effort.as_str()),
            ]),
            HarnessKind::Pi | HarnessKind::Acp => unreachable!("effort validated before launch"),
        }
    }
    if d.kind == HarnessKind::ClaudeCode {
        let mode = match if d.options.restricted_review {
            ClaudePermissionMode::Plan
        } else {
            d.options.claude_permission_mode
        } {
            ClaudePermissionMode::Default => "default",
            ClaudePermissionMode::AcceptEdits => "acceptEdits",
            ClaudePermissionMode::Plan => "plan",
        };
        args.extend(["--permission-mode".into(), mode.into()]);
        if let Some(path) = &d.options.claude_mcp_config {
            args.extend(["--mcp-config".into(), path.to_string_lossy().into_owned()]);
        }
        if d.options.claude_strict_mcp || d.options.restricted_review {
            args.push("--strict-mcp-config".into());
        }
    }
    if d.options.restricted_review {
        match d.kind {
            HarnessKind::Acp => unreachable!("ACP uses its negotiated transport"),
            HarnessKind::ClaudeCode => args.extend([
                "--restricted".into(),
                "--tools".into(),
                "Read,Glob,Grep".into(),
            ]),
            HarnessKind::Codex => {
                args.extend(["--ignore-user-config".into(), "--ignore-rules".into()])
            }
            HarnessKind::Pi => args.extend([
                "--no-extensions".into(),
                "--no-mcp".into(),
                "--no-skills".into(),
                "--no-prompt-templates".into(),
                "--no-approve".into(),
                "--tools".into(),
                "read,grep,find,ls".into(),
            ]),
        }
    }
    if d.kind == HarnessKind::Pi
        && let Some(provider) = &d.options.pi_provider
    {
        args.extend(["--provider".into(), provider.clone()]);
    }
    if let Some(id) = &d.resume_id {
        match d.kind {
            HarnessKind::ClaudeCode => args.extend(["--resume".into(), id.clone()]),
            HarnessKind::Codex if d.interactive => args.push(id.clone()),
            HarnessKind::Codex => args.extend(["resume".into(), id.clone()]),
            HarnessKind::Acp => unreachable!("ACP uses its negotiated transport"),
            HarnessKind::Pi => {} // The explicit session file is stable across all turns.
        }
    }
    if d.kind == HarnessKind::Codex && !d.interactive {
        args.push("-".into());
    }
    args
}

fn plan_secrets(plan: &ChildEnvironment) -> Result<Vec<(String, SecretValue)>> {
    let mut secrets = Vec::new();
    for (key, path) in &plan.secret_files {
        let bytes = read_private_bytes(path, 32 * 1024)?;
        let value = String::from_utf8(bytes)
            .map_err(|_| HarnessError::Invalid("secret file must be UTF-8".into()))?;
        let value = SecretValue::new(value.trim_end_matches(['\r', '\n']).to_owned())
            .map_err(|_| HarnessError::Invalid("secret file is empty or contains NUL".into()))?;
        secrets.push((key.clone(), value));
    }
    for (key, source) in &plan.secret_environment {
        let value = std::env::var(source).map_err(|_| {
            HarnessError::Invalid(
                "selected secret variable is unavailable in the execution environment".into(),
            )
        })?;
        let value = SecretValue::new(value).map_err(|_| {
            HarnessError::Invalid("selected secret variable is empty or exceeds its bound".into())
        })?;
        secrets.push((key.clone(), value));
    }
    Ok(secrets)
}

pub(super) fn launch_command(
    launch: &SandboxedCommand,
    plan: &ChildEnvironment,
    owner: Option<&ResolvedEnvironment>,
    uncontained: impl FnOnce() -> Command,
) -> Result<(Command, Vec<SecretValue>)> {
    let secrets = plan_secrets(plan)?;
    let values = secrets.iter().map(|(_, value)| value.clone()).collect();
    if launch.is_contained {
        let mut variables: Vec<(&str, &str)> = secrets
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_child_value()))
            .collect();
        variables.extend(
            owner
                .map(ResolvedEnvironment::variables)
                .unwrap_or_default(),
        );
        return Ok((Command::from(launch.launcher(&variables)?), values));
    }
    let mut command = uncontained();
    for key in &plan.unset {
        command.env_remove(key);
    }
    command.envs(&launch.environment);
    for (name, value) in &secrets {
        value.set_in_environment(command.as_std_mut(), name);
    }
    if let Some(owner) = owner {
        owner.apply(command.as_std_mut());
    }
    // The provider is not the Herdr terminal. It must not act on the parent's
    // hc identity via ambient hooks. Its stdout protocol is the status source.
    command
        .env_remove("HC_TERMINAL_ID")
        .env_remove("HC_SOCKET")
        .env_remove("HC_SESSION")
        .env_remove("GOBLINS_TOKEN");
    Ok((command, values))
}

fn provider_command(
    launch: &SandboxedCommand,
    plan: &ChildEnvironment,
) -> Result<(Command, Vec<SecretValue>)> {
    launch_command(launch, plan, None, || {
        let mut command = Command::new(&launch.executable);
        command.args(&launch.args);
        if plan.mode == EnvironmentMode::Allowlist {
            command.env_clear();
            child_process::inherit(command.as_std_mut(), &plan.inherit);
        }
        command
    })
}

enum Input {
    Stdout(Vec<u8>),
    Stderr,
    Broken,
}

async fn lines<R: AsyncRead + Unpin>(reader: R, sender: mpsc::Sender<Input>, stdout: bool) {
    let mut reader = BufReader::new(reader);
    let mut total = 0_usize;
    loop {
        let mut bytes = Vec::new();
        let read = (&mut reader)
            .take((MAX_EVENT_LINE + 1) as u64)
            .read_until(b'\n', &mut bytes)
            .await;
        match read {
            Ok(0) => break,
            Ok(size) if size <= MAX_EVENT_LINE && total.saturating_add(size) <= MAX_JOURNAL => {
                total += size;
                if bytes.last() != Some(&b'\n') && stdout {
                    let _ = sender.send(Input::Broken).await;
                    break;
                }
                let item = if stdout {
                    Input::Stdout(bytes)
                } else {
                    Input::Stderr
                };
                if sender.send(item).await.is_err() {
                    break;
                }
            }
            _ => {
                let _ = sender.send(Input::Broken).await;
                break;
            }
        }
    }
}

async fn execute(
    d: &LaunchDescriptor,
    journal: &mut Journal,
    directory: &Path,
) -> Result<TurnReceipt> {
    let mut args = provider_argv(d);
    let generated = super::mcp_config::prepare(d, directory, &mut args)?;
    let launch = super::sandbox::prepare(d, args, &generated)?;
    let (mut command, secrets) = provider_command(&launch, &d.environment)?;
    command
        .current_dir(&d.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    journal.scrubber = Scrubber::new(&secrets);
    let mut child = command.spawn()?;
    let mut stdin = child.stdin.take().context("provider stdin unavailable")?;
    let prompt = d.text_with_attachments();
    let mut input_task = tokio::spawn(async move {
        stdin.write_all(prompt.as_bytes()).await?;
        stdin.shutdown().await
    });
    let (sender, mut receive) = mpsc::channel(8);
    let out_task = tokio::spawn(lines(
        child.stdout.take().context("provider stdout unavailable")?,
        sender.clone(),
        true,
    ));
    let err_task = tokio::spawn(lines(
        child.stderr.take().context("provider stderr unavailable")?,
        sender,
        false,
    ));
    journal.emit("started", None, json!({"kind":d.kind}))?;
    let mut parser = Parser::new(d.kind, d.resume_id.clone());
    let mut failure = None;
    let deadline = tokio::time::sleep(Duration::from_secs(
        d.options.timeout_seconds.unwrap_or(3600),
    ));
    tokio::pin!(deadline);
    let mut diagnostics = false;
    loop {
        tokio::select! {
            _ = &mut deadline => { failure = Some("provider turn exceeded its configured time budget"); break; }
            item = receive.recv() => match item {
                None => break,
                Some(Input::Broken) => { failure = Some("provider output was malformed, truncated, or exceeded its bounded stream budget"); break; }
                Some(Input::Stderr) => { diagnostics = true; }
                Some(Input::Stdout(bytes)) => {
                    let event: Value = match serde_json::from_slice(&bytes) {
                        Ok(Value::Object(value)) => Value::Object(value),
                        _ => { failure = Some("provider did not return valid JSONL protocol records"); break; }
                    };
                    if parser.apply(&event, journal).is_err() { failure = Some("provider protocol identity or event journal validation failed"); break; }
                }
            }
        }
    }
    if failure.is_some() {
        let _ = child.kill().await;
    }
    // EOF does not prove exit. A provider may close stdout and keep working.
    let status = tokio::select! {
        result = child.wait() => result?,
        _ = &mut deadline => {
            failure = Some("provider did not exit within its configured time budget");
            let _ = child.kill().await;
            child.wait().await?
        }
    };
    match tokio::time::timeout(Duration::from_secs(1), &mut input_task).await {
        Ok(Ok(Ok(()))) => {}
        _ => {
            input_task.abort();
            failure = Some("provider did not consume the complete private prompt");
        }
    }
    out_task.abort();
    err_task.abort();
    if diagnostics {
        let _ = journal.emit("diagnostic", Some("Provider wrote diagnostic output; raw stderr is not published because it can contain credentials.".into()), json!({}));
    }
    let state = if failure.is_some() || !status.success() || parser.failed {
        TurnState::Failed
    } else if parser.completed {
        TurnState::Completed
    } else {
        TurnState::Uncertain
    };
    let error = failure.map(str::to_owned).or_else(|| match state {
        TurnState::Completed => None,
        TurnState::Failed => Some("provider reported failure; review the structured events and your local login/configuration".into()),
        _ => Some("provider exited without an authoritative completed-turn event; work may have occurred and was not repeated".into()),
    });
    Ok(TurnReceipt {
        version: 1,
        turn_id: d.turn_id.clone(),
        state,
        provider_session_id: parser.session_id,
        exit_code: status.code(),
        error,
    })
}

struct Parser {
    kind: HarnessKind,
    session_id: Option<String>,
    completed: bool,
    failed: bool,
    assistant_seen: bool,
}
impl Parser {
    fn new(kind: HarnessKind, session_id: Option<String>) -> Self {
        Self {
            kind,
            session_id,
            completed: false,
            failed: false,
            assistant_seen: false,
        }
    }
    fn apply(&mut self, v: &Value, j: &mut Journal) -> Result<()> {
        let event = v.get("type").and_then(Value::as_str).unwrap_or("");
        let id = match self.kind {
            HarnessKind::ClaudeCode => v.get("session_id"),
            HarnessKind::Codex if event == "thread.started" => v.get("thread_id"),
            HarnessKind::Pi if event == "session" => v.get("id"),
            _ => None,
        }
        .and_then(Value::as_str);
        if let Some(id) = id.filter(|id| !id.is_empty() && id.len() <= 256) {
            if self
                .session_id
                .as_ref()
                .is_some_and(|existing| existing != id)
            {
                return Err(HarnessError::Conflict(
                    "provider changed the selected session identity".into(),
                ));
            }
            if self.session_id.as_deref() != Some(id) {
                j.emit("session", None, json!({"id":id}))?;
            }
            self.session_id = Some(id.into());
            j.session_id = self.session_id.clone();
        }
        match self.kind {
            HarnessKind::Acp => unreachable!("ACP writes directly to the journal"),
            HarnessKind::ClaudeCode => match event {
                "stream_event" if v.pointer("/event/delta/type").and_then(Value::as_str) == Some("text_delta") => { self.completed = false; j.text("text_delta", v.pointer("/event/delta/text"))?; },
                "assistant" => { self.completed = false; self.assistant_seen = true; j.message(v.pointer("/message/content"))?; },
                "user" => {
                    if let Some(blocks) = v.pointer("/message/content").and_then(Value::as_array) {
                        for block in blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_result")) {
                            j.emit("tool_end", None, json!({"id":block.get("tool_use_id"),"is_error":block.get("is_error")}))?;
                        }
                    }
                },
                "result" => {
                    self.failed = v.get("is_error").and_then(Value::as_bool).unwrap_or(true) || v.get("subtype").and_then(Value::as_str) != Some("success");
                    self.completed = !self.failed;
                    // A successful result repeats the final assistant message already journaled.
                    if self.failed || v.get("result").and_then(Value::as_str) != j.last_message.as_deref() {
                        j.text(if self.failed {"error"} else {"message"}, v.get("result"))?;
                    }
                    j.usage(v.get("usage"))?;
                    if let Some(denials) = v.get("permission_denials").and_then(Value::as_array) && !denials.is_empty() { j.emit("permission_denied", Some("The provider declined one or more tool permissions.".into()), json!({"count":denials.len()}))?; }
                },
                "system" if v.get("subtype").and_then(Value::as_str) == Some("permission_denied") => j.emit("permission_denied", Some("The provider requires permission for this action.".into()), json!({}))?,
                _ => {},
            },
            HarnessKind::Codex => match event {
                "turn.started" => { self.completed = false; },
                "turn.completed" => { self.completed = true; self.failed = false; j.usage(v.get("usage"))?; },
                "turn.failed" => { self.failed = true; self.completed = false; j.text("error", v.pointer("/error/message"))?; },
                "item.completed" if v.pointer("/item/type").and_then(Value::as_str) == Some("agent_message") => { self.assistant_seen = true; j.text("message", v.pointer("/item/text"))?; },
                "item.started" | "item.completed" => {
                    if let Some(kind) = v.pointer("/item/type").and_then(Value::as_str) && ["command_execution","file_change","mcp_tool_call","web_search"].contains(&kind) {
                        j.emit(if event == "item.started" {"tool_start"} else {"tool_end"}, None, json!({"id":v.pointer("/item/id"),"name":kind,"status":v.pointer("/item/status")}))?;
                    }
                },
                "error" => j.text("error", v.get("message"))?,
                _ => {},
            },
            HarnessKind::Pi => match event {
                "message_update" if v.pointer("/assistantMessageEvent/type").and_then(Value::as_str) == Some("text_delta") => j.text("text_delta", v.pointer("/assistantMessageEvent/delta"))?,
                "message_end" if v.pointer("/message/role").and_then(Value::as_str) == Some("assistant") => {
                    self.completed = false;
                    self.assistant_seen = true; j.message(v.pointer("/message/content"))?; j.usage(v.pointer("/message/usage"))?;
                    self.failed = matches!(v.pointer("/message/stopReason").and_then(Value::as_str), Some("error" | "aborted"));
                },
                "agent_end" => self.completed = self.assistant_seen && !self.failed && !v.get("willRetry").and_then(Value::as_bool).unwrap_or(false),
                "agent_start" => self.completed = false,
                "agent_settled" => { self.failed |= v.get("aborted").and_then(Value::as_bool).unwrap_or(false); self.completed = self.assistant_seen && !self.failed; },
                "tool_execution_start" | "tool_execution_end" => j.emit(if event == "tool_execution_start" {"tool_start"} else {"tool_end"}, None, json!({"id":v.get("toolCallId"),"name":v.get("toolName"),"is_error":v.get("isError")}))?,
                _ => {},
            },
        }
        Ok(())
    }
}

const MAX_STREAMS: usize = 256;
const STREAM_TEXT_FIELDS: &[&str] = &[
    "name",
    "text",
    "old_text",
    "new_text",
    "content",
    "title",
    "description",
    "summary",
    "error",
];

struct Stream {
    kind: String,
    data: Value,
    held: HeldText,
}

struct Snapshot {
    restore: String,
    data: Map<String, Value>,
    ends: BTreeMap<String, HeldText>,
    withheld: BTreeSet<String>,
}

fn continue_fields(
    scrubber: &Scrubber,
    ends: &mut BTreeMap<String, HeldText>,
    path: &mut String,
    key: &str,
    whole: &mut Value,
    should_withhold: bool,
) -> (Value, bool) {
    match whole {
        Value::String(text) if STREAM_TEXT_FIELDS.contains(&key) => {
            let (continued, pending) =
                scrubber.continue_text(ends.entry(path.clone()).or_default(), text);
            *text = continued;
            let kept = if should_withhold {
                text.len() - pending
            } else {
                text.len()
            };
            (Value::from(&text[..kept]), kept < text.len())
        }
        Value::Array(items) => {
            let mut written = Vec::new();
            let mut is_withheld = false;
            for (index, item) in items.iter_mut().enumerate() {
                let length = path.len();
                path.push_str(&format!("/{index}"));
                let (kept, withheld) =
                    continue_fields(scrubber, ends, path, key, item, should_withhold);
                path.truncate(length);
                written.push(kept);
                is_withheld |= withheld;
            }
            (Value::Array(written), is_withheld)
        }
        Value::Object(fields) => {
            let mut written = Map::new();
            let mut is_withheld = false;
            for (name, item) in fields.iter_mut() {
                let length = path.len();
                path.push_str(&format!("/{name}"));
                let (kept, withheld) =
                    continue_fields(scrubber, ends, path, name, item, should_withhold);
                path.truncate(length);
                written.insert(name.clone(), kept);
                is_withheld |= withheld;
            }
            (Value::Object(written), is_withheld)
        }
        other => (other.clone(), false),
    }
}

struct Journal {
    file: File,
    turn_id: String,
    seq: u64,
    bytes: usize,
    scrubber: Scrubber,
    streams: BTreeMap<String, Stream>,
    snapshots: BTreeMap<String, Snapshot>,
    session_id: Option<String>,
    last_message: Option<String>,
    stop_reason: Option<Value>,
}
impl Journal {
    fn new(directory: &Path, turn_id: &str) -> Result<Self> {
        Ok(Self {
            file: open_new(&directory.join("events.jsonl"))?,
            turn_id: turn_id.into(),
            seq: 0,
            bytes: 0,
            scrubber: Scrubber::default(),
            streams: BTreeMap::new(),
            snapshots: BTreeMap::new(),
            session_id: None,
            last_message: None,
            stop_reason: None,
        })
    }
    fn text(&mut self, kind: &str, value: Option<&Value>) -> Result<()> {
        if let Some(value) = value.and_then(Value::as_str).filter(|v| !v.is_empty()) {
            self.emit(kind, Some(value.to_owned()), json!({}))?;
        }
        Ok(())
    }
    fn message(&mut self, content: Option<&Value>) -> Result<()> {
        if let Some(blocks) = content.and_then(Value::as_array) {
            let text = blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n");
            if !text.is_empty() {
                self.last_message = Some(text.clone());
                self.emit("message", Some(text), json!({}))?;
            }
            for b in blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
            {
                self.emit(
                    "tool_start",
                    None,
                    json!({"id":b.get("id"),"name":b.get("name")}),
                )?;
            }
        }
        Ok(())
    }
    fn usage(&mut self, value: Option<&Value>) -> Result<()> {
        if let Some(value) = value.and_then(Value::as_object) {
            let fields: serde_json::Map<String, Value> = value
                .iter()
                .filter(|(key, v)| {
                    v.is_number()
                        && [
                            "input_tokens",
                            "output_tokens",
                            "cached_input_tokens",
                            "cache_read_input_tokens",
                            "cache_creation_input_tokens",
                            "input",
                            "output",
                            "cacheRead",
                            "cacheWrite",
                            "totalTokens",
                        ]
                        .contains(&key.as_str())
                })
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if !fields.is_empty() {
                self.emit("usage", None, Value::Object(fields))?;
            }
        }
        Ok(())
    }
    fn emit(&mut self, kind: &str, text: Option<String>, data: Value) -> Result<()> {
        let text = text.map(|text| self.scrubber.scrub(&text));
        self.record(kind, text, data)
    }
    fn emit_stream(
        &mut self,
        kind: &str,
        stream: String,
        restore: &str,
        is_final: bool,
        data: Value,
    ) -> Result<()> {
        let Value::Object(fields) = data else {
            return self.emit(kind, None, data);
        };
        if self.snapshots.len() >= MAX_STREAMS && !self.snapshots.contains_key(&stream) {
            self.flush_streams()?;
        }
        let snapshot = self
            .snapshots
            .entry(stream.clone())
            .or_insert_with(|| Snapshot {
                restore: restore.to_owned(),
                data: Map::new(),
                ends: BTreeMap::new(),
                withheld: BTreeSet::new(),
            });
        let mut written = Map::new();
        for (name, mut whole) in fields {
            let mut path = format!("/{name}");
            let (kept, is_withheld) = continue_fields(
                &self.scrubber,
                &mut snapshot.ends,
                &mut path,
                &name,
                &mut whole,
                !is_final,
            );
            if is_withheld {
                snapshot.withheld.insert(name.clone());
            } else {
                snapshot.withheld.remove(&name);
            }
            written.insert(name.clone(), kept);
            snapshot.data.insert(name, whole);
        }
        if is_final
            && let Some(snapshot) = self.snapshots.remove(&stream)
            && !snapshot.withheld.is_empty()
        {
            self.record(&snapshot.restore, None, Value::Object(snapshot.data))?;
        }
        self.record(kind, None, Value::Object(written))
    }
    fn emit_delta(&mut self, kind: &str, data: Value, text: &str) -> Result<()> {
        let key = format!("{kind}\u{0}{data}");
        if self.streams.len() >= MAX_STREAMS && !self.streams.contains_key(&key) {
            self.flush_streams()?;
        }
        let stream = self.streams.entry(key).or_insert_with(|| Stream {
            kind: kind.to_owned(),
            data: data.clone(),
            held: HeldText::default(),
        });
        let written = self.scrubber.push(&mut stream.held, text);
        if written.is_empty() {
            return Ok(());
        }
        self.record(kind, Some(written), data)
    }
    fn flush_streams(&mut self) -> Result<()> {
        for (_, mut stream) in std::mem::take(&mut self.streams) {
            let written = self.scrubber.flush(&mut stream.held);
            if !written.is_empty() {
                self.record(&stream.kind, Some(written), stream.data)?;
            }
        }
        for (_, snapshot) in std::mem::take(&mut self.snapshots) {
            if !snapshot.withheld.is_empty() {
                self.record(&snapshot.restore, None, Value::Object(snapshot.data))?;
            }
        }
        Ok(())
    }
    fn record(&mut self, kind: &str, text: Option<String>, mut data: Value) -> Result<()> {
        self.scrubber.scrub_json(&mut data);
        let event = ChatEvent {
            seq: self.seq + 1,
            turn_id: self.turn_id.clone(),
            kind: kind.into(),
            text,
            data,
            created_at_ms: now_ms(),
        };
        let mut bytes = serde_json::to_vec(&event)?;
        bytes.push(b'\n');
        if bytes.len() > MAX_EVENT_LINE
            || self.bytes.saturating_add(bytes.len()) > MAX_JOURNAL - 8192
        {
            return Err(HarnessError::Invalid(
                "event journal output limit reached".into(),
            ));
        }
        self.file.write_all(&bytes)?;
        self.file.flush()?;
        self.bytes += bytes.len();
        self.seq += 1;
        Ok(())
    }
    fn finish(&mut self, receipt: &TurnReceipt) -> Result<()> {
        self.flush_streams()?;
        let mut data =
            json!({"state":receipt.state,"exit_code":receipt.exit_code,"error":receipt.error});
        if let Some(reason) = self.stop_reason.take() {
            data["stop_reason"] = reason;
        }
        self.scrubber.scrub_json(&mut data);
        let event = ChatEvent {
            seq: self.seq + 1,
            turn_id: self.turn_id.clone(),
            kind: "completed".into(),
            text: None,
            data,
            created_at_ms: now_ms(),
        };
        serde_json::to_writer(&mut self.file, &event)?;
        self.file.write_all(b"\n")?;
        self.file.sync_all()?;
        Ok(())
    }
}

pub(super) fn read_private<T: DeserializeOwned>(path: &Path, limit: usize) -> Result<T> {
    Ok(serde_json::from_slice(&read_private_bytes(path, limit)?)?)
}
pub(crate) fn read_private_bytes(path: &Path, limit: usize) -> Result<Vec<u8>> {
    read_private_from(path, limit, 0)
}

pub(super) fn read_private_from(path: &Path, limit: usize, offset: u64) -> Result<Vec<u8>> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    let mut file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > limit as u64 {
        return Err(HarnessError::Invalid(
            "private input exceeds its file limit".into(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        // SAFETY: geteuid has no arguments or memory preconditions.
        if metadata.uid() != unsafe { libc::geteuid() }
            || metadata.permissions().mode() & 0o077 != 0
        {
            return Err(HarnessError::Invalid(
                "private input must be owned by this account and mode 0600".into(),
            ));
        }
    }
    if offset > metadata.len() {
        return Err(HarnessError::Conflict(
            "the event journal was truncated".into(),
        ));
    }
    file.seek(SeekFrom::Start(offset))?;
    let left = limit as u64 - offset;
    let mut bytes = Vec::new();
    file.take(left + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > left {
        return Err(HarnessError::Invalid(
            "private input changed beyond its file limit".into(),
        ));
    }
    Ok(bytes)
}
fn open_new(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }
    Ok(options.open(path)?)
}
