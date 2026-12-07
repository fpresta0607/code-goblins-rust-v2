//! A bounded Herdr framed-stream adapter. Herdr remains the terminal owner;
//! dropping this connection only detaches a viewer.

use crate::herdr::{Herdr, PINNED_VERSION, PROTOCOL_GENERATION, TerminalIdentity};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout},
    sync::{Mutex, Notify},
};

const MAX_FRAME: usize = 16 * 1024 * 1024;
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum TerminalInput {
    Input {
        data: String,
    },
    /// Bytes tagged at their source as terminal-generated answers. A legacy
    /// path receives DATA instead, as specified by the pinned protocol.
    AutomaticInput {
        data: String,
    },
    Resize {
        cols: u16,
        rows: u16,
    },
    Focus {
        focused: bool,
    },
    Credit {
        bytes: u32,
    },
    Close,
}
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TerminalNotice {
    Ready { cols: u16, rows: u16, observe: bool },
    Size { cols: u16, rows: u16, leader: bool },
    Closed { reason: Value },
}
pub enum TerminalOutput {
    Data(Vec<u8>),
    Notice(TerminalNotice),
}
pub struct TerminalReader {
    output: BufReader<ChildStdout>,
    buffer: Vec<u8>,
    channel: u32,
    size_control: bool,
    resize_notifications: bool,
    initial: Option<TerminalNotice>,
    outstanding: Arc<AtomicUsize>,
    state: Arc<StreamState>,
    _child: Child,
    ended: bool,
}
#[derive(Clone)]
pub struct TerminalWriter {
    input: Arc<Mutex<ChildStdin>>,
    channel: u32,
    observe: bool,
    automatic_input: bool,
    outstanding: Arc<AtomicUsize>,
    state: Arc<StreamState>,
}

struct StreamState {
    closed: AtomicBool,
    poisoned: AtomicBool,
    changed: Notify,
}
impl StreamState {
    fn poison(&self) {
        self.poisoned.store(true, Ordering::SeqCst);
        self.changed.notify_waiters();
    }
}

pub async fn attach(
    herdr: &Herdr,
    identity: &TerminalIdentity,
    cols: u16,
    rows: u16,
    observe: bool,
) -> Result<(TerminalReader, TerminalWriter)> {
    ensure!(
        (2..=1000).contains(&cols) && (1..=1000).contains(&rows),
        "terminal dimensions are out of range"
    );
    let mut child = herdr.transport_command().stderr(Stdio::null()).spawn()?;
    let mut input = child.stdin.take().context("terminal input pipe")?;
    let mut output = BufReader::new(child.stdout.take().context("terminal output pipe")?);
    let handshake = async {
        let hello = json!({"jsonrpc":"2.0","id":1,"method":"hello","params":{"generation":PROTOCOL_GENERATION,"framed":true,"features":["size_control","resize_notifications","automatic_input"]}});
        input.write_all(format!("{hello}\n").as_bytes()).await?;
        input.flush().await?;
        let mut line = Vec::new();
        (&mut output)
            .take(64 * 1024)
            .read_until(b'\n', &mut line)
            .await?;
        ensure!(
            line.ends_with(b"\n") && line.len() < 64 * 1024,
            "invalid Herdr hello framing"
        );
        let response: Value = serde_json::from_slice(&line)?;
        let hello = &response["result"];
        ensure!(
            response["jsonrpc"] == "2.0"
                && response["id"] == 1
                && response.get("error").is_none()
                && hello["generation"] == PROTOCOL_GENERATION
                && hello["version"] == PINNED_VERSION
                && hello["framed"] == true
                && hello["core"]["id"].as_str() == Some(identity.core_id.as_str()),
            "terminal core identity or protocol changed"
        );
        ensure!(
            hello["methods"]
                .as_array()
                .is_some_and(|m| m.iter().any(|v| v == "terminal.attach")),
            "Herdr does not advertise terminal attachment"
        );
        let size_control = hello["features"]
            .as_array()
            .is_some_and(|features| features.iter().any(|v| v == "size_control"));
        let resize_notifications = observe
            && !size_control
            && hello["features"]
                .as_array()
                .is_some_and(|features| features.iter().any(|v| v == "resize_notifications"));
        let automatic_input = hello["features"]
            .as_array()
            .is_some_and(|features| features.iter().any(|v| v == "automatic_input"));
        let request = json!({"jsonrpc":"2.0","id":2,"method":"terminal.attach","params":{"terminal":identity.address,"observe":observe,"size_control":size_control,"resize_notifications":resize_notifications,"cols":cols,"rows":rows,"history":200,"resumed":false}});
        write_frame(&mut input, 0, 0, &serde_json::to_vec(&request)?).await?;
        let mut bytes = Vec::new();
        loop {
            let (channel, kind, payload) = read_frame(&mut output, &mut bytes)
                .await?
                .context("Herdr closed before attachment")?;
            ensure!(
                channel == 0 && kind == 0,
                "unexpected stream before attach response"
            );
            let reply: Value = serde_json::from_slice(&payload)?;
            ensure!(
                reply["jsonrpc"] == "2.0",
                "invalid attachment JSON-RPC envelope"
            );
            if reply.get("id").is_none() {
                continue;
            }
            ensure!(
                reply["id"] == 2 && reply.get("error").is_none(),
                "Herdr refused terminal attachment"
            );
            ensure!(
                reply["result"]["terminal"]["address"].as_str() == Some(identity.address.as_str()),
                "attached terminal identity changed"
            );
            let channel = reply["result"]["channel"]
                .as_u64()
                .filter(|n| *n > 0 && *n <= u32::MAX as u64)
                .context("invalid attach channel")? as u32;
            // Feature advertisements alone do not establish relay support.
            let size_control = size_control && reply["result"]["size_control"] == true;
            let resize_notifications =
                resize_notifications && reply["result"]["resize_notifications"] == true;
            let automatic_input = automatic_input && reply["result"]["automatic_input"] == true;
            let initial = if !size_control && !resize_notifications {
                let cols = reply["result"]["terminal"]["cols"]
                    .as_u64()
                    .and_then(|n| u16::try_from(n).ok())
                    .unwrap_or(cols);
                let rows = reply["result"]["terminal"]["rows"]
                    .as_u64()
                    .and_then(|n| u16::try_from(n).ok())
                    .unwrap_or(rows);
                Some(TerminalNotice::Size {
                    cols,
                    rows,
                    leader: false,
                })
            } else {
                None
            };
            return Ok::<_, anyhow::Error>((
                channel,
                bytes,
                size_control,
                resize_notifications,
                automatic_input,
                initial,
            ));
        }
    };
    let (channel, buffer, size_control, resize_notifications, automatic_input, initial) =
        tokio::time::timeout(Duration::from_secs(15), handshake)
            .await
            .context("terminal attachment timed out")??;
    let outstanding = Arc::new(AtomicUsize::new(0));
    let state = Arc::new(StreamState {
        closed: AtomicBool::new(false),
        poisoned: AtomicBool::new(false),
        changed: Notify::new(),
    });
    let writer = TerminalWriter {
        input: Arc::new(Mutex::new(input)),
        channel,
        observe,
        automatic_input,
        outstanding: outstanding.clone(),
        state: state.clone(),
    };
    let reader = TerminalReader {
        output,
        buffer,
        channel,
        size_control,
        resize_notifications,
        initial,
        outstanding,
        state,
        _child: child,
        ended: false,
    };
    Ok((reader, writer))
}

impl TerminalReader {
    /// Uses a retained buffer and cancellation-safe read_buf. A browser input
    /// event cannot discard a half-read Herdr frame in a select! loop.
    pub async fn next(&mut self) -> Result<Option<TerminalOutput>> {
        let result = self.next_inner().await;
        if result.is_err() {
            self.ended = true;
            self.state.poison();
        }
        result
    }

    async fn next_inner(&mut self) -> Result<Option<TerminalOutput>> {
        if self.ended {
            return Ok(None);
        }
        ensure!(
            !self.state.poisoned.load(Ordering::SeqCst),
            "terminal input outcome is uncertain; detach instead of reusing the stream"
        );
        if let Some(notice) = self.initial.take() {
            return Ok(Some(TerminalOutput::Notice(notice)));
        }
        loop {
            let changed = self.state.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            ensure!(
                !self.state.poisoned.load(Ordering::SeqCst),
                "terminal input outcome is uncertain; detach instead of reusing the stream"
            );
            let frame = tokio::select! {
                value = read_frame(&mut self.output, &mut self.buffer) => value?,
                _ = &mut changed => { ensure!(!self.state.poisoned.load(Ordering::SeqCst), "terminal input outcome is uncertain; detach instead of reusing the stream"); continue; }
            };
            let Some((channel, kind, payload)) = frame else {
                self.ended = true;
                self.state.closed.store(true, Ordering::SeqCst);
                return Ok(None);
            };
            if channel == 0 {
                ensure!(kind == 0, "unexpected control-channel frame");
                let message: Value = serde_json::from_slice(&payload)?;
                ensure!(
                    message["jsonrpc"] == "2.0",
                    "invalid control-channel JSON-RPC envelope"
                );
                continue;
            }
            ensure!(
                channel == self.channel,
                "Herdr returned an unexpected stream channel"
            );
            match kind {
                0 => {
                    if payload.is_empty() {
                        continue;
                    }
                    ensure!(
                        self.outstanding
                            .try_update(Ordering::SeqCst, Ordering::SeqCst, |old| old
                                .checked_add(payload.len())
                                .filter(|n| *n <= 4 * 1024 * 1024))
                            .is_ok(),
                        "terminal viewer is not consuming output"
                    );
                    return Ok(Some(TerminalOutput::Data(payload)));
                }
                2 => {
                    self.ended = true;
                    self.state.closed.store(true, Ordering::SeqCst);
                    let reason = if payload.is_empty() {
                        json!({"reason":"detached"})
                    } else {
                        serde_json::from_slice(&payload)?
                    };
                    return Ok(Some(TerminalOutput::Notice(TerminalNotice::Closed {
                        reason,
                    })));
                }
                7 => {
                    ensure!(
                        self.size_control && payload.len() == 5 && payload[4] & !1 == 0,
                        "invalid or unnegotiated size-control frame"
                    );
                    return Ok(Some(TerminalOutput::Notice(TerminalNotice::Size {
                        cols: u16::from_le_bytes([payload[0], payload[1]]),
                        rows: u16::from_le_bytes([payload[2], payload[3]]),
                        leader: payload[4] & 1 != 0,
                    })));
                }
                3 => {
                    ensure!(
                        self.resize_notifications && payload.len() == 4,
                        "invalid or unnegotiated resize frame"
                    );
                    return Ok(Some(TerminalOutput::Notice(TerminalNotice::Size {
                        cols: u16::from_le_bytes([payload[0], payload[1]]),
                        rows: u16::from_le_bytes([payload[2], payload[3]]),
                        leader: false,
                    })));
                }
                1 => ensure!(payload.len() == 4, "invalid credit frame"),
                _ => bail!("unsupported terminal stream control frame"),
            }
        }
    }
}
/// Cancellation after a frame begins can leave a partial header or payload.
/// Never allow a subsequent write to reuse that uncertain framing stream.
struct WriteGuard {
    state: Arc<StreamState>,
    complete: bool,
}
impl Drop for WriteGuard {
    fn drop(&mut self) {
        if !self.complete {
            self.state.poison();
        }
    }
}

impl TerminalWriter {
    pub async fn send(&self, message: TerminalInput) -> Result<()> {
        ensure!(
            !self.state.closed.load(Ordering::SeqCst)
                && !self.state.poisoned.load(Ordering::SeqCst),
            "terminal viewer is closed or has uncertain input"
        );
        let mut credit = None;
        let (kind, payload) = match message {
            TerminalInput::Input { data } => {
                ensure!(!self.observe, "observer terminals cannot send input");
                ensure!(data.len() <= 64 * 1024, "terminal input is too large");
                (0, data.into_bytes())
            }
            TerminalInput::AutomaticInput { data } => {
                ensure!(!self.observe, "observer terminals cannot send input");
                ensure!(data.len() <= 64 * 1024, "terminal input is too large");
                (if self.automatic_input { 6 } else { 0 }, data.into_bytes())
            }
            TerminalInput::Resize { cols, rows } => {
                ensure!(!self.observe, "observer terminals cannot resize");
                ensure!(
                    (2..=1000).contains(&cols) && (1..=1000).contains(&rows),
                    "terminal dimensions are out of range"
                );
                (3, [cols.to_le_bytes(), rows.to_le_bytes()].concat())
            }
            TerminalInput::Focus { focused } => {
                ensure!(!self.observe, "observer terminals cannot take focus");
                (4, vec![u8::from(focused)])
            }
            TerminalInput::Credit { bytes } => {
                ensure!(bytes > 0, "terminal credit must be positive");
                credit = Some(bytes);
                (1, bytes.to_le_bytes().to_vec())
            }
            TerminalInput::Close => (2, Vec::new()),
        };
        let mut input = self.input.lock().await;
        ensure!(
            !self.state.closed.load(Ordering::SeqCst)
                && !self.state.poisoned.load(Ordering::SeqCst),
            "terminal viewer is closed or has uncertain input"
        );
        if let Some(bytes) = credit {
            ensure!(
                self.outstanding
                    .try_update(Ordering::SeqCst, Ordering::SeqCst, |old| old
                        .checked_sub(bytes as usize))
                    .is_ok(),
                "invalid terminal credit"
            );
        }
        let mut guard = WriteGuard {
            state: self.state.clone(),
            complete: false,
        };
        tokio::time::timeout(
            Duration::from_secs(5),
            write_frame(&mut input, self.channel, kind, &payload),
        )
        .await
        .context("terminal input timed out; input must not be replayed automatically")??;
        guard.complete = true;
        if kind == 2 {
            self.state.closed.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
}
async fn write_frame(input: &mut ChildStdin, channel: u32, kind: u8, payload: &[u8]) -> Result<()> {
    ensure!(payload.len() <= MAX_FRAME, "terminal frame is too large");
    let mut header = [0_u8; 9];
    header[..4].copy_from_slice(&channel.to_le_bytes());
    header[4] = kind;
    header[5..].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    input.write_all(&header).await?;
    input.write_all(payload).await?;
    input.flush().await?;
    Ok(())
}
async fn read_frame(
    reader: &mut BufReader<ChildStdout>,
    buffer: &mut Vec<u8>,
) -> Result<Option<(u32, u8, Vec<u8>)>> {
    loop {
        if buffer.len() >= 9 {
            let length =
                u32::from_le_bytes(buffer[5..9].try_into().expect("four length bytes")) as usize;
            ensure!(length <= MAX_FRAME, "Herdr frame exceeds protocol limit");
            if buffer.len() >= 9 + length {
                let channel =
                    u32::from_le_bytes(buffer[..4].try_into().expect("four channel bytes"));
                let kind = buffer[4];
                let payload = buffer[9..9 + length].to_vec();
                buffer.drain(..9 + length);
                return Ok(Some((channel, kind, payload)));
            }
        }
        let remaining = (MAX_FRAME + 9)
            .checked_sub(buffer.len())
            .context("terminal framing buffer exceeds its bound")?;
        ensure!(
            remaining > 0,
            "terminal framing buffer has no complete frame"
        );
        let count = (&mut *reader)
            .take(remaining as u64)
            .read_buf(buffer)
            .await?;
        if count == 0 {
            ensure!(buffer.is_empty(), "Herdr ended a partial terminal frame");
            return Ok(None);
        }
    }
}
