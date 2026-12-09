//! Pi RPC launch, streaming and active-turn steering. One process accepts one
//! Goblins prompt; auxiliary RPC commands can never start a second turn.
use super::{
    Input, Journal, LaunchDescriptor, Parser, Result, SteerState, TurnReceipt, TurnState,
    environment, lines, provider_argv,
};
use crate::{controller::private_dir, harness::steering};
use anyhow::Context;
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::AsyncWriteExt,
    process::{ChildStdin, Command},
    sync::mpsc,
    time::Instant,
};

const ACK_TIMEOUT: Duration = Duration::from_secs(4);

pub(super) async fn execute(
    descriptor: &LaunchDescriptor,
    journal: &mut Journal,
    turn_dir: &Path,
) -> Result<TurnReceipt> {
    let mailbox = steering::mailbox(turn_dir);
    private_dir(&mailbox)?;
    let mut args = provider_argv(descriptor);
    let generated = crate::harness::mcp_config::prepare(descriptor, turn_dir, &mut args)?;
    let launch = crate::harness::sandbox::prepare(descriptor, args, &generated)?;
    let mut command = Command::new(&launch.executable);
    command
        .args(&launch.args)
        .current_dir(&descriptor.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    journal.scrubber = crate::secrets::Scrubber::new(&environment(
        &mut command,
        &descriptor.environment,
        &launch,
    )?);
    let mut child = command.spawn()?;
    let mut stdin = child.stdin.take().context("Pi RPC input unavailable")?;
    let output = child.stdout.take().context("Pi RPC output unavailable")?;
    let (send, mut receive) = mpsc::channel(16);
    let reader = tokio::spawn(lines(output, send, true));
    journal.emit("started", None, json!({"kind":"pi","protocol":"rpc"}))?;
    let mut runtime = Runtime::new(descriptor);
    let result = runtime
        .drive(descriptor, &mut stdin, &mut receive, journal, &mailbox)
        .await;
    let _ = steering::set_ready(&mailbox, false);
    drop(stdin);
    if tokio::time::timeout(Duration::from_secs(1), child.wait())
        .await
        .is_err()
    {
        let _ = child.kill().await;
    }
    reader.abort();
    let state = match result {
        Ok(state) => state,
        Err(_) if runtime.prompt_attempted => TurnState::Uncertain,
        Err(_) => TurnState::Failed,
    };
    let error = match state {
        TurnState::Completed => None,
        TurnState::Uncertain => Some("Pi RPC ended without a confirmed settled turn; inspect partial effects before continuing.".into()),
        _ => Some("Pi RPC could not complete the turn; inspect the pinned adapter and its account.".into()),
    };
    Ok(TurnReceipt {
        version: 1,
        turn_id: descriptor.turn_id.clone(),
        state,
        provider_session_id: runtime.parser.session_id,
        exit_code: None,
        error,
    })
}

struct Runtime {
    parser: Parser,
    prompt_attempted: bool,
    prompt_accepted: bool,
    running: bool,
    settled: bool,
    ready: bool,
    awaiting: Option<(String, Instant)>,
}

impl Runtime {
    fn new(descriptor: &LaunchDescriptor) -> Self {
        Self {
            parser: Parser::new(descriptor.kind, descriptor.resume_id.clone()),
            prompt_attempted: false,
            prompt_accepted: false,
            running: false,
            settled: false,
            ready: false,
            awaiting: None,
        }
    }

    async fn drive(
        &mut self,
        descriptor: &LaunchDescriptor,
        input: &mut ChildStdin,
        receive: &mut mpsc::Receiver<Input>,
        journal: &mut Journal,
        mailbox: &Path,
    ) -> Result<TurnState> {
        send(input, json!({"id":"goblins-setup","type":"get_state"})).await?;
        let deadline = tokio::time::sleep(Duration::from_secs(
            descriptor.options.timeout_seconds.unwrap_or(3600),
        ));
        tokio::pin!(deadline);
        let mut poll = tokio::time::interval(Duration::from_millis(125));
        poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            if self.settled && self.prompt_accepted && self.awaiting.is_none() {
                return Ok(if self.parser.completed {
                    TurnState::Completed
                } else {
                    TurnState::Failed
                });
            }
            tokio::select! {
                biased;
                _ = &mut deadline => return Ok(if self.prompt_attempted { TurnState::Uncertain } else { TurnState::Failed }),
                event = receive.recv() => {
                    let Some(Input::Stdout(data)) = event else {
                        return Ok(if self.prompt_attempted { TurnState::Uncertain } else { TurnState::Failed });
                    };
                    let event: Value = serde_json::from_slice(&data)?;
                    if let Some(state) = self.event(&event, descriptor, journal, input, mailbox).await? {
                        return Ok(state);
                    }
                }
                _ = poll.tick() => {
                    if let Some((id, since)) = &self.awaiting {
                        if since.elapsed() >= ACK_TIMEOUT {
                            steering::finish(mailbox, id, SteerState::Uncertain)?;
                            self.awaiting = None;
                            return Ok(TurnState::Uncertain);
                        }
                    } else if self.ready
                        && let Some(request) = steering::claim_next(mailbox)?
                    {
                        self.awaiting = Some((request.id.clone(), Instant::now()));
                        send(input, json!({"id":format!("steer:{}",request.id),"type":"steer","message":request.text})).await?;
                    }
                }
            }
        }
    }

    async fn event(
        &mut self,
        event: &Value,
        descriptor: &LaunchDescriptor,
        journal: &mut Journal,
        input: &mut ChildStdin,
        mailbox: &Path,
    ) -> Result<Option<TurnState>> {
        let event_type = event["type"].as_str();
        let id = event["id"].as_str();
        let command = event["command"].as_str();
        match (event_type, command, id) {
            (Some("response"), Some("get_state"), Some("goblins-setup"))
                if !self.prompt_attempted =>
            {
                let session = event
                    .pointer("/data/sessionId")
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty() && id.len() <= 256);
                if event["success"] != true
                    || event["data"]["isStreaming"] != false
                    || session.is_none()
                {
                    return Ok(Some(TurnState::Failed));
                }
                self.parser
                    .apply(&json!({"type":"session","id":session}), journal)?;
                self.prompt_attempted = true;
                send(
                    input,
                    json!({"id":"goblins-prompt","type":"prompt","message":descriptor.text}),
                )
                .await?;
            }
            (Some("response"), Some("prompt"), Some("goblins-prompt")) if self.prompt_attempted => {
                if event["success"] != true {
                    return Ok(Some(TurnState::Failed));
                }
                match event["data"]["disposition"].as_str() {
                    Some("started") => self.prompt_accepted = true,
                    Some("handled") => return Ok(Some(TurnState::Completed)),
                    _ => return Ok(Some(TurnState::Uncertain)),
                }
            }
            (Some("response"), Some("steer"), Some(id)) => {
                if let Some((pending, _)) = &self.awaiting
                    && id.strip_prefix("steer:") == Some(pending)
                {
                    let state = match (
                        event["success"].as_bool(),
                        event["data"]["disposition"].as_str(),
                    ) {
                        (Some(false), _) => SteerState::Rejected,
                        (Some(true), Some("queued" | "handled")) if !self.settled => {
                            SteerState::Accepted
                        }
                        _ => SteerState::Uncertain,
                    };
                    steering::finish(mailbox, pending, state)?;
                    journal.emit(
                        "steer_acknowledged",
                        None,
                        json!({"operation_id":pending,"state":state}),
                    )?;
                    self.awaiting = None;
                    if state == SteerState::Uncertain {
                        return Ok(Some(TurnState::Uncertain));
                    }
                }
            }
            _ if self.prompt_attempted => {
                self.parser.apply(event, journal)?;
                match event_type {
                    Some("agent_start") => self.running = true,
                    Some("agent_end") => self.running = false,
                    Some("agent_settled") => {
                        self.running = false;
                        self.settled = true;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        let ready = self.prompt_accepted && self.running && !self.settled;
        if ready != self.ready {
            steering::set_ready(mailbox, ready)?;
            self.ready = ready;
        }
        Ok(None)
    }
}

async fn send(stdin: &mut ChildStdin, command: Value) -> Result<()> {
    let mut line = serde_json::to_vec(&command)?;
    line.push(b'\n');
    tokio::time::timeout(ACK_TIMEOUT, stdin.write_all(&line))
        .await
        .context("Pi RPC command send timed out")??;
    Ok(())
}
