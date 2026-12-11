//! Pinned Herdr Core terminal infrastructure over `hc connect` JSON-RPC.
//!
//! Contract source: herdr-core 0.1.23, commit
//! 23bae62a2c6e7d8f8580b56f5f8cbe0b882e5c46, api/types.rs and schema/README.md.
//! Herdr owns the terminal programs. This module owns only short-lived `hc`
//! transport processes. Dropping a connection never kills a terminal or core.
//! On Linux `hc connect` starts the explicitly selected core when absent.
//! Mutations are never automatically retried: a lost reply requires caller
//! reconciliation using durable intent, core identity and terminal labels.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
use thiserror::Error;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    task::JoinHandle,
};

pub const PINNED_VERSION: &str = "0.1.23";
pub const PINNED_COMMIT: &str = "23bae62a2c6e7d8f8580b56f5f8cbe0b882e5c46";
pub const PROTOCOL_GENERATION: u32 = 1;
const MAX_LINE: usize = 16 * 1024 * 1024;
const MAX_REQUEST: usize = 1024 * 1024;
const MAX_DIAGNOSTIC: usize = 64 * 1024;
const REQUIRED_METHODS: &[&str] = &[
    "hello",
    "server.status",
    "terminal.run",
    "terminal.get",
    "terminal.list",
    "terminal.read",
    "terminal.send",
    "terminal.keys",
    "terminal.interrupt",
    "terminal.kill",
    "events.subscribe",
];

pub type Result<T> = std::result::Result<T, HerdrError>;

#[derive(Debug, Error)]
pub enum HerdrError {
    #[error("invalid Herdr request: {0}")]
    InvalidInput(String),
    #[error("Herdr transport I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("incompatible Herdr Core: {reason}")]
    Incompatible { reason: String, version: String },
    #[error(
        "Herdr core changed: expected {expected}, connected to {actual}; reconcile before acting"
    )]
    CoreChanged { expected: String, actual: String },
    #[error("Herdr {method} timed out; reconcile an uncertain mutation before retrying")]
    Timeout { method: &'static str },
    #[error("Herdr connection closed before its response (exit {exit_code:?})")]
    Disconnected {
        exit_code: Option<i32>,
        stderr: String,
    },
    #[error("invalid Herdr protocol: {reason}")]
    Protocol { reason: String, raw: Option<String> },
    #[error("Herdr {method} refused ({kind}): {message}")]
    Rpc {
        method: &'static str,
        code: i64,
        kind: String,
        message: String,
        hint: Option<String>,
        raw: Box<Value>,
    },
    #[error("Herdr message exceeds the supported {limit} byte limit")]
    OutputLimit { limit: usize },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CoreIdentity {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hello {
    pub generation: u32,
    pub version: String,
    pub core: CoreIdentity,
    pub framed: bool,
    pub methods: Vec<String>,
    pub features: Vec<String>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ServerStatus {
    pub core: CoreIdentity,
    pub version: String,
    pub pid: u32,
    pub uptime_ms: u64,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TerminalIdentity {
    /// A permanent core ID, reset when that core's saved state is replaced.
    pub core_id: String,
    /// A durable local address (t7), never a reusable display name.
    pub address: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProgramStatus {
    /// The program's own OSC 7501 word, not a verified task outcome.
    pub state: String,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Terminal {
    pub address: String,
    pub state: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    #[serde(default)]
    pub argv: Vec<String>,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub status: Option<ProgramStatus>,
    #[serde(default)]
    pub turn: u64,
    #[serde(default)]
    pub reported: bool,
    /// All unmodeled facts survive decoding, including holder, keep, signal and timestamps.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerminalSnapshot {
    pub identity: TerminalIdentity,
    pub terminal: Terminal,
}

/// Goblins must persist this launch intent before calling run. Names are unique
/// only among live terminals, so an ambiguous run must be reconciled by labels
/// across list(all=true), not retried merely because its name is available.
#[derive(Clone, Serialize, Deserialize)]
pub struct RunRequest {
    pub expected_core_id: String,
    /// Prefer an absolute program path to avoid Herdr template-name expansion.
    pub argv: Vec<String>,
    pub cwd: PathBuf,
    pub name: String,
    pub labels: BTreeMap<String, String>,
    pub env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ListRequest {
    pub all: bool,
    pub labels: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerminalList {
    pub core_id: String,
    pub terminals: Vec<Terminal>,
    pub hidden_finished: usize,
    pub machines: Vec<Value>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum InputState {
    Idle,
    Working,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SendRequest {
    pub text: String,
    #[serde(default)]
    pub force: bool,
    #[serde(default)]
    pub only_if: Option<InputState>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SendResult {
    pub status: Option<String>,
    pub turn: u64,
    pub started: Option<bool>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KeysResult {
    pub status: Option<String>,
    pub turn: u64,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReadResult {
    pub text: String,
    pub complete: bool,
    pub how: String,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InterruptResult {
    pub outcome: String,
    pub key: String,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SubscribeRequest {
    pub terminal: Option<String>,
    pub labels: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SubscriptionSnapshot {
    pub seq: u64,
    pub terminals: Vec<Terminal>,
    #[serde(default)]
    pub channel: Option<u32>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HerdrEvent {
    /// event, heartbeat, missed, or a preserved future notification.
    pub method: String,
    pub seq: u64,
    pub raw: Value,
}

#[derive(Clone, Debug)]
pub struct Herdr {
    executable: PathBuf,
    session: String,
    state_home: Option<PathBuf>,
    socket: Option<PathBuf>,
    timeout: Duration,
}

impl Herdr {
    pub fn new(executable: impl AsRef<Path>, session: impl Into<String>) -> Result<Self> {
        let executable = executable.as_ref().canonicalize()?;
        if !executable.is_file() {
            return Err(HerdrError::InvalidInput(
                "hc executable must be a file".into(),
            ));
        }
        let session = session.into();
        if session.is_empty()
            || session.len() > 64
            || session == "."
            || session == ".."
            || !session
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        {
            return Err(HerdrError::InvalidInput(
                "session must be 1-64 letters, digits, -, _ or .".into(),
            ));
        }
        Ok(Self {
            executable,
            session,
            state_home: None,
            socket: None,
            timeout: Duration::from_secs(120),
        })
    }

    pub fn with_state_home(mut self, path: impl AsRef<Path>) -> Result<Self> {
        if !path.as_ref().is_absolute() {
            return Err(HerdrError::InvalidInput(
                "state home must be absolute".into(),
            ));
        }
        self.state_home = Some(path.as_ref().to_owned());
        Ok(self)
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Result<Self> {
        if timeout.is_zero() {
            return Err(HerdrError::InvalidInput(
                "RPC timeout must be positive".into(),
            ));
        }
        self.timeout = timeout;
        Ok(self)
    }

    /// Pin the actual transport endpoint. XDG_STATE_HOME alone does not do this:
    /// upstream otherwise consults its shared config and user runtime directory.
    pub fn with_socket(mut self, path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if !path.is_absolute() || path.to_str().is_none() {
            return Err(HerdrError::InvalidInput(
                "socket must be an absolute UTF-8 path".into(),
            ));
        }
        // Herdr also derives <stem>.holder.sock.<8-character holder id>.
        // 103 is the smaller supported Unix path capacity (macOS).
        if path.with_extension("holder.sock").as_os_str().len() + 9 > 103 {
            return Err(HerdrError::InvalidInput(
                "socket path is too long for Herdr's holder endpoint".into(),
            ));
        }
        self.socket = Some(path.to_owned());
        Ok(self)
    }

    /// Establishing the configured session can start its core; this is not a
    /// passive OS process probe. The actual daemon's version and methods are checked.
    pub async fn hello(&self) -> Result<Hello> {
        Ok(self.connect().await?.hello.clone())
    }

    pub async fn server_status(&self) -> Result<ServerStatus> {
        let mut connection = self.connect().await?;
        let status: ServerStatus = connection.rpc("server.status", json!({})).await?;
        check_core(&connection.hello.core.id, &status.core.id)?;
        Ok(status)
    }

    pub async fn run(&self, request: &RunRequest) -> Result<TerminalSnapshot> {
        validate_run(request)?;
        let mut connection = self.connect().await?;
        check_core(&request.expected_core_id, &connection.hello.core.id)?;
        let terminal: Terminal = connection
            .rpc(
                "terminal.run",
                json!({
                    "argv": request.argv, "cwd": request.cwd, "name": request.name,
                    "labels": request.labels, "env": request.env,
                    "no_parent": true, "no_notify": true, "outlive_parent": true,
                    "keep": false, "rm": false, "wait": false,
                }),
            )
            .await?;
        validate_address(&terminal.address)?;
        if terminal.name.as_deref() != Some(&request.name)
            || !request
                .labels
                .iter()
                .all(|(key, value)| terminal.labels.get(key) == Some(value))
        {
            return Err(protocol(
                "run response does not match the requested name/labels",
                None,
            ));
        }
        Ok(snapshot(&connection.hello, terminal))
    }

    pub async fn get(&self, identity: &TerminalIdentity) -> Result<TerminalSnapshot> {
        self.terminal_call(identity, "terminal.get").await
    }

    pub async fn kill(&self, identity: &TerminalIdentity) -> Result<TerminalSnapshot> {
        self.terminal_call(identity, "terminal.kill").await
    }

    pub async fn list(&self, request: &ListRequest) -> Result<TerminalList> {
        validate_labels(&request.labels)?;
        let mut connection = self.connect().await?;
        #[derive(Deserialize)]
        struct Listing {
            terminals: Vec<Terminal>,
            hidden_finished: usize,
            machines: Vec<Value>,
        }
        let result: Listing = connection
            .rpc(
                "terminal.list",
                json!({
                    "all": request.all, "labels": request.labels,
                }),
            )
            .await?;
        Ok(TerminalList {
            core_id: connection.hello.core.id.clone(),
            terminals: result.terminals,
            hidden_finished: result.hidden_finished,
            machines: result.machines,
        })
    }

    pub async fn read(&self, identity: &TerminalIdentity, lines: usize) -> Result<ReadResult> {
        let mut connection = self.connect_identity(identity).await?;
        connection
            .rpc(
                "terminal.read",
                json!({"terminal":identity.address,"lines":lines}),
            )
            .await
    }

    pub async fn send(
        &self,
        identity: &TerminalIdentity,
        request: &SendRequest,
    ) -> Result<SendResult> {
        if request.text.contains('\0') || request.text.len() > MAX_REQUEST / 2 {
            return Err(HerdrError::InvalidInput(
                "text contains NUL or exceeds the input bound".into(),
            ));
        }
        let mut connection = self.connect_identity(identity).await?;
        connection
            .rpc(
                "terminal.send",
                json!({
                    "terminal":identity.address,"text":request.text,"force":request.force,
                    "if":request.only_if,"wait":false,
                }),
            )
            .await
    }

    pub async fn keys(&self, identity: &TerminalIdentity, keys: &[String]) -> Result<KeysResult> {
        if keys.is_empty()
            || keys.len() > 256
            || keys.iter().any(|key| key.is_empty() || key.contains('\0'))
        {
            return Err(HerdrError::InvalidInput(
                "keys must contain 1-256 nonempty key names".into(),
            ));
        }
        let mut connection = self.connect_identity(identity).await?;
        connection
            .rpc(
                "terminal.keys",
                json!({"terminal":identity.address,"keys":keys}),
            )
            .await
    }

    pub async fn interrupt(&self, identity: &TerminalIdentity) -> Result<InterruptResult> {
        let mut connection = self.connect_identity(identity).await?;
        connection
            .rpc(
                "terminal.interrupt",
                json!({"terminal":identity.address,"timeout":10.0}),
            )
            .await
    }

    /// Herdr has no replay-from-seq request. Every subscription/reconnect starts
    /// with a new snapshot; seq values must never be reused across connections.
    pub async fn events(&self, request: &SubscribeRequest) -> Result<EventSubscription> {
        validate_labels(&request.labels)?;
        if let Some(terminal) = &request.terminal {
            validate_address(terminal)?;
        }
        let mut connection = self.connect().await?;
        let snapshot: SubscriptionSnapshot = connection
            .rpc(
                "events.subscribe",
                json!({
                    "terminal":request.terminal,"labels":request.labels,
                }),
            )
            .await?;
        if snapshot.channel.is_some() {
            return Err(protocol(
                "plain subscription unexpectedly negotiated a framed channel",
                None,
            ));
        }
        Ok(EventSubscription {
            hello: connection.hello.clone(),
            last_seq: snapshot.seq,
            snapshot,
            connection,
            ended: false,
        })
    }

    async fn terminal_call(
        &self,
        identity: &TerminalIdentity,
        method: &'static str,
    ) -> Result<TerminalSnapshot> {
        let mut connection = self.connect_identity(identity).await?;
        let terminal: Terminal = connection
            .rpc(method, json!({"terminal":identity.address}))
            .await?;
        if terminal.address != identity.address {
            return Err(protocol(
                "response terminal address differs from the selected identity",
                None,
            ));
        }
        Ok(snapshot(&connection.hello, terminal))
    }

    async fn connect_identity(&self, identity: &TerminalIdentity) -> Result<Connection> {
        validate_address(&identity.address)?;
        if identity.core_id.is_empty() {
            return Err(HerdrError::InvalidInput("core ID is required".into()));
        }
        let connection = self.connect().await?;
        check_core(&identity.core_id, &connection.hello.core.id)?;
        Ok(connection)
    }

    pub(crate) fn transport_command(&self) -> Command {
        let mut command = Command::new(&self.executable);
        command
            .arg("connect")
            .arg("--session")
            .arg(&self.session)
            .env("HC_SESSION", &self.session)
            .env_remove("HC_SOCKET")
            .env_remove("HC_TERMINAL_ID")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(path) = &self.state_home {
            command.env("XDG_STATE_HOME", path);
        }
        if let Some(path) = &self.socket {
            command.env("HC_SOCKET", path);
        }
        command
    }

    async fn connect(&self) -> Result<Connection> {
        let mut command = self.transport_command();
        let mut child = command.spawn()?;
        let input = child.stdin.take().expect("piped stdin");
        let output = BufReader::new(child.stdout.take().expect("piped stdout"));
        let mut stderr = child.stderr.take().expect("piped stderr");
        let diagnostics = Arc::new(Mutex::new(Vec::new()));
        let saved = diagnostics.clone();
        let stderr_task = tokio::spawn(async move {
            let mut chunk = [0_u8; 8192];
            while let Ok(size @ 1..) = stderr.read(&mut chunk).await {
                let mut saved = saved.lock().expect("diagnostic mutex");
                let keep = size.min(MAX_DIAGNOSTIC.saturating_sub(saved.len()));
                saved.extend_from_slice(&chunk[..keep]);
            }
        });
        // The temporary value is never exposed; hello replaces it before connect returns.
        let mut connection = Connection {
            child,
            input,
            output,
            line: Vec::new(),
            next_id: 1,
            timeout: self.timeout,
            diagnostics,
            stderr_task,
            hello: Hello {
                generation: 0,
                version: String::new(),
                core: CoreIdentity {
                    id: String::new(),
                    name: String::new(),
                },
                framed: false,
                methods: Vec::new(),
                features: Vec::new(),
                extra: Default::default(),
            },
        };
        let hello: Hello = connection
            .rpc(
                "hello",
                json!({"generation":PROTOCOL_GENERATION,"framed":false}),
            )
            .await?;
        if hello.generation != PROTOCOL_GENERATION
            || hello.version != PINNED_VERSION
            || hello.framed
            || hello.core.id.is_empty()
        {
            return Err(HerdrError::Incompatible {
                reason: format!(
                    "expected generation {PROTOCOL_GENERATION}, version {PINNED_VERSION}, plain mode and a core identity; got generation {}, version {}, framed {}",
                    hello.generation, hello.version, hello.framed
                ),
                version: hello.version,
            });
        }
        for required in REQUIRED_METHODS {
            if !hello.methods.iter().any(|method| method == required) {
                return Err(HerdrError::Incompatible {
                    reason: format!("missing method {required}"),
                    version: hello.version,
                });
            }
        }
        connection.hello = hello;
        Ok(connection)
    }
}

pub struct EventSubscription {
    pub hello: Hello,
    pub snapshot: SubscriptionSnapshot,
    connection: Connection,
    last_seq: u64,
    ended: bool,
}

impl EventSubscription {
    /// Sequence is a boundary inside this connection, not a durable replay cursor.
    pub fn last_seq(&self) -> u64 {
        self.last_seq
    }

    pub async fn next(&mut self) -> Result<Option<HerdrEvent>> {
        if self.ended {
            return Ok(None);
        }
        let result = self.next_notification().await;
        // A malformed event invalidates the projection. Do not let a caller
        // skip it and continue as though the subscription were trustworthy.
        if result.is_err() {
            self.ended = true;
        }
        result
    }

    async fn next_notification(&mut self) -> Result<Option<HerdrEvent>> {
        loop {
            let raw = self.connection.read_message().await?;
            if raw.get("jsonrpc").and_then(Value::as_str) != Some("2.0") || raw.get("id").is_some()
            {
                return Err(protocol(
                    "invalid event notification envelope",
                    Some(raw.to_string()),
                ));
            }
            let method = raw
                .get("method")
                .and_then(Value::as_str)
                .ok_or_else(|| protocol("notification has no method", Some(raw.to_string())))?
                .to_owned();
            let seq = raw
                .pointer("/params/seq")
                .and_then(Value::as_u64)
                .ok_or_else(|| protocol("notification has no sequence", Some(raw.to_string())))?;
            match method.as_str() {
                "event" => {
                    if raw
                        .pointer("/params/type")
                        .and_then(Value::as_str)
                        .is_none()
                        || raw.pointer("/params/data").is_none()
                    {
                        return Err(protocol("event has no type/data", Some(raw.to_string())));
                    }
                    if seq <= self.last_seq {
                        continue;
                    }
                    self.last_seq = seq;
                }
                "missed" => {
                    let fresh: SubscriptionSnapshot = decode(raw["params"].clone())?;
                    if fresh.seq < self.last_seq {
                        return Err(protocol(
                            "sequence reset on a live subscription; reconnect for a fresh snapshot",
                            Some(raw.to_string()),
                        ));
                    }
                    self.last_seq = fresh.seq;
                    self.snapshot = fresh;
                }
                // A heartbeat reports the core's current sequence, including events
                // excluded by this filter; it does not advance the applied boundary.
                "heartbeat" => {}
                _ => {}
            }
            return Ok(Some(HerdrEvent { method, seq, raw }));
        }
    }
}

struct Connection {
    hello: Hello,
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    // Kept in the object so cancellation while awaiting next() loses no partial record.
    line: Vec<u8>,
    next_id: u64,
    timeout: Duration,
    diagnostics: Arc<Mutex<Vec<u8>>>,
    stderr_task: JoinHandle<()>,
}

impl Connection {
    async fn rpc<T: DeserializeOwned>(&mut self, method: &'static str, params: Value) -> Result<T> {
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| protocol("request ID exhausted", None))?;
        let mut bytes =
            serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}))
                .map_err(|error| protocol(&error.to_string(), None))?;
        if bytes.len() > MAX_REQUEST {
            return Err(HerdrError::OutputLimit { limit: MAX_REQUEST });
        }
        bytes.push(b'\n');
        let timeout = self.timeout;
        let operation = async {
            self.input.write_all(&bytes).await?;
            self.input.flush().await?;
            let raw = self.read_message().await?;
            if raw.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
                || raw.get("id").and_then(Value::as_u64) != Some(id)
            {
                return Err(protocol(
                    "response JSON-RPC version or request ID mismatch",
                    Some(raw.to_string()),
                ));
            }
            match (raw.get("result"), raw.get("error")) {
                (Some(result), None) => decode(result.clone()),
                (None, Some(error)) => {
                    let code = error.get("code").and_then(Value::as_i64).ok_or_else(|| {
                        protocol("RPC error has no numeric code", Some(raw.to_string()))
                    })?;
                    let message = error
                        .get("message")
                        .and_then(Value::as_str)
                        .ok_or_else(|| protocol("RPC error has no message", Some(raw.to_string())))?
                        .to_owned();
                    Err(HerdrError::Rpc {
                        method,
                        code,
                        message,
                        kind: error
                            .pointer("/data/kind")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown")
                            .into(),
                        hint: error
                            .pointer("/data/hint")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        raw: Box::new(error.clone()),
                    })
                }
                _ => Err(protocol(
                    "RPC response must have exactly one result or error",
                    Some(raw.to_string()),
                )),
            }
        };
        tokio::time::timeout(timeout, operation)
            .await
            .map_err(|_| HerdrError::Timeout { method })?
    }

    async fn read_message(&mut self) -> Result<Value> {
        loop {
            let available = self.output.fill_buf().await?;
            if available.is_empty() {
                if !self.line.is_empty() {
                    return Err(protocol(
                        "truncated JSON-RPC record",
                        Some(String::from_utf8_lossy(&self.line).into_owned()),
                    ));
                }
                let exit_code = self.child.try_wait()?.and_then(|status| status.code());
                return Err(HerdrError::Disconnected {
                    exit_code,
                    stderr: String::from_utf8_lossy(
                        &self.diagnostics.lock().expect("diagnostic mutex"),
                    )
                    .into_owned(),
                });
            }
            let count = available
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(available.len(), |index| index + 1);
            if self.line.len() + count > MAX_LINE {
                return Err(HerdrError::OutputLimit { limit: MAX_LINE });
            }
            let complete = available[count - 1] == b'\n';
            self.line.extend_from_slice(&available[..count]);
            self.output.consume(count);
            if !complete {
                continue;
            }
            let bytes = std::mem::take(&mut self.line);
            if bytes.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            return serde_json::from_slice(&bytes).map_err(|error| {
                protocol(
                    &format!("invalid JSON: {error}"),
                    Some(String::from_utf8_lossy(&bytes).into_owned()),
                )
            });
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // Only the hc pipe bridge is ours. Never kill its process group, core or holders.
        let _ = self.child.start_kill();
        self.stderr_task.abort();
    }
}

fn snapshot(hello: &Hello, terminal: Terminal) -> TerminalSnapshot {
    TerminalSnapshot {
        identity: TerminalIdentity {
            core_id: hello.core.id.clone(),
            address: terminal.address.clone(),
        },
        terminal,
    }
}

fn check_core(expected: &str, actual: &str) -> Result<()> {
    if expected != actual {
        return Err(HerdrError::CoreChanged {
            expected: expected.into(),
            actual: actual.into(),
        });
    }
    Ok(())
}

fn validate_address(address: &str) -> Result<()> {
    let tail = address.strip_prefix('t').unwrap_or("");
    if tail.is_empty()
        || !tail.starts_with(|ch: char| matches!(ch, '1'..='9'))
        || tail.len() > 16
        || !tail
            .bytes()
            .all(|byte| b"0123456789bcdfghjkmnpqrstvwxyz".contains(&byte))
    {
        return Err(HerdrError::InvalidInput(
            "expected a durable local terminal address such as t7".into(),
        ));
    }
    Ok(())
}

fn validate_labels(labels: &BTreeMap<String, String>) -> Result<()> {
    if labels.len() > 128
        || labels
            .iter()
            .any(|(key, value)| key.is_empty() || key.contains(['=', '\0']) || value.contains('\0'))
    {
        return Err(HerdrError::InvalidInput("invalid terminal labels".into()));
    }
    Ok(())
}

fn validate_run(request: &RunRequest) -> Result<()> {
    if request.expected_core_id.is_empty()
        || request.argv.is_empty()
        || request.argv[0].is_empty()
        || request.argv.iter().any(|argument| argument.contains('\0'))
    {
        return Err(HerdrError::InvalidInput(
            "run requires a core identity and NUL-free argv".into(),
        ));
    }
    if !request.cwd.is_absolute() || request.cwd.to_str().is_none() {
        return Err(HerdrError::InvalidInput(
            "run cwd must be an absolute UTF-8 path".into(),
        ));
    }
    if request.name.is_empty()
        || request.name.len() > 32
        || !request.name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_.".contains(&byte)
        })
    {
        return Err(HerdrError::InvalidInput(
            "terminal name must be 1-32 lowercase letters, digits, -, _ or .".into(),
        ));
    }
    validate_labels(&request.labels)?;
    if request
        .env
        .iter()
        .any(|(key, value)| key.is_empty() || key.contains(['=', '\0']) || value.contains('\0'))
    {
        return Err(HerdrError::InvalidInput(
            "invalid environment override".into(),
        ));
    }
    Ok(())
}

fn decode<T: DeserializeOwned>(raw: Value) -> Result<T> {
    serde_json::from_value(raw.clone())
        .map_err(|error| protocol(&error.to_string(), Some(raw.to_string())))
}

fn protocol(reason: &str, raw: Option<String>) -> HerdrError {
    HerdrError::Protocol {
        reason: reason.into(),
        raw,
    }
}
