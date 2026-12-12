//! Universal MCP connections use the official Rust SDK. Tool effects require
//! explicit per-server allowlists and durable operation identities.

mod oauth;
use crate::{
    controller::ensure_private_dir,
    integrations::{
        ArgumentTemplate, AuthKind, AuthReadiness, BrowserControlProtocol, BrowserKind,
        CatalogDocument, EnvironmentMode, EnvironmentValue, IntegrationService,
        McpServerDefinition, McpTransport, SecretReference,
    },
    projects::{ProjectService, bounded_text, validate_id},
    public_network::{PublicResolver, public_host},
    state::{Schema, StateError, StateStore, now_ms},
};
use anyhow::{Context, Result, bail, ensure};

pub(crate) const SCHEMA: Schema = Schema {
    module: "mcp",
    migrations: &[
        "CREATE TABLE IF NOT EXISTS mcp_operations_v1(project_id TEXT NOT NULL,server_id TEXT NOT NULL,operation_id TEXT NOT NULL,data TEXT NOT NULL CHECK(json_valid(data)),PRIMARY KEY(project_id,server_id,operation_id));",
        "CREATE TABLE mcp_oauth_v1(project_id TEXT NOT NULL, server_id TEXT NOT NULL, signed_in INTEGER NOT NULL, PRIMARY KEY(project_id,server_id));",
    ],
};
use rmcp::{
    ServiceExt,
    model::{CallToolRequestParams, Tool},
    service::{RoleClient, RunningService},
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{process::Command, sync::Mutex};
use tokio_util::sync::CancellationToken;

const MAX_RESULT: usize = 4 * 1024 * 1024;
const LAUNCH_PREFIX: &str = "mcp-stdio-";
const LAUNCH_RANDOM_CHARS: usize = 16;
type Peer = RunningService<RoleClient, ()>;
struct Connection {
    peer: Peer,
    revoked: CancellationToken,
    secrets: Vec<String>,
    _launch_dir: Option<tempfile::TempDir>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpCallRequest {
    pub project_id: String,
    pub operation_id: String,
    #[serde(default)]
    pub arguments: Map<String, Value>,
    #[serde(default)]
    pub approved: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpCallRecord {
    pub operation_id: String,
    pub project_id: String,
    pub server_id: String,
    pub tool: String,
    pub state: String,
    pub result: Option<Value>,
    pub error: Option<String>,
    pub created_at_ms: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRecord {
    #[serde(flatten)]
    pub call: McpCallRecord,
    pub arguments: Map<String, Value>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredCall {
    record: McpCallRecord,
    digest: String,
    configuration: String,
    arguments: Map<String, Value>,
}

pub struct McpService {
    store: StateStore,
    catalog: Arc<IntegrationService>,
    projects: Arc<ProjectService>,
    connections: Mutex<BTreeMap<String, Arc<Connection>>>,
    operations: Mutex<()>,
    oauth: oauth::OAuth,
}
impl McpService {
    pub async fn open(
        store: StateStore,
        catalog: Arc<IntegrationService>,
        projects: Arc<ProjectService>,
    ) -> Result<Arc<Self>> {
        Self::open_with_secrets(store, catalog, projects, None).await
    }

    pub async fn open_with_secrets(
        store: StateStore,
        catalog: Arc<IntegrationService>,
        projects: Arc<ProjectService>,
        secrets: Option<Arc<crate::secrets::SecretStore>>,
    ) -> Result<Arc<Self>> {
        let state_dir = projects.state_dir().to_owned();
        tokio::task::spawn_blocking(move || -> Result<()> {
            ensure_private_dir(&state_dir)?;
            for entry in std::fs::read_dir(state_dir)? {
                let entry = entry?;
                let name = entry.file_name();
                let Some(suffix) = name
                    .to_str()
                    .and_then(|name| name.strip_prefix(LAUNCH_PREFIX))
                else {
                    continue;
                };
                if suffix.len() == LAUNCH_RANDOM_CHARS
                    && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
                    && ensure_private_dir(&entry.path()).is_ok()
                {
                    std::fs::remove_dir_all(entry.path())?;
                }
            }
            Ok(())
        })
        .await??;
        store.call(|db,_| {
            let mut statement=db.prepare("SELECT data FROM mcp_operations_v1")?;
            let saved=statement.query_map([],|r|r.get::<_,String>(0))?.collect::<std::result::Result<Vec<_>,_>>()?;
            drop(statement);
            for text in saved {
                let mut call:StoredCall=serde_json::from_str(&text)?;
                if call.record.state=="pending" {
                    call.record.state="uncertain".into();
                    call.record.error=Some("controller restarted before a tool response was recorded; inspect before taking another action".into());
                    db.execute("UPDATE mcp_operations_v1 SET data=?1 WHERE project_id=?2 AND server_id=?3 AND operation_id=?4",params![serde_json::to_string(&call)?,call.record.project_id,call.record.server_id,call.record.operation_id])?;
                }
            }
            Ok(())
        }).await?;
        Ok(Arc::new(Self {
            store,
            catalog,
            projects,
            connections: Mutex::new(BTreeMap::new()),
            operations: Mutex::new(()),
            oauth: oauth::OAuth::new(secrets),
        }))
    }
    pub async fn tools(&self, project_id: &str, server_id: &str) -> Result<Vec<Tool>> {
        let (document, server, cwd, revision) = self.configuration(project_id, server_id).await?;
        let connection = self
            .connect(project_id, &document, &server, &cwd, revision)
            .await?;
        let result =
            tokio::time::timeout(Duration::from_secs(15), connection.peer.list_all_tools()).await;
        self.check_revocation(project_id, server_id, &connection)
            .await?;
        let tools = result
            .context("MCP tool discovery timed out")?
            .map_err(|_| {
                anyhow::anyhow!(
                    "MCP tool discovery failed; inspect the server configuration and login"
                )
            })?;
        ensure!(
            tools.len() <= 1024 && serde_json::to_vec(&tools)?.len() <= MAX_RESULT,
            "MCP tool catalog exceeds its limit"
        );
        if !connection.secrets.is_empty() {
            let mut value = serde_json::to_value(tools)?;
            redact_value(&mut value, &connection.secrets);
            return serde_json::from_value(value).context("Invalid tool catalog");
        }
        Ok(tools)
    }
    pub async fn call(
        &self,
        server_id: &str,
        tool: &str,
        request: McpCallRequest,
    ) -> Result<McpCallRecord> {
        self.run(server_id, tool, request, None).await
    }
    async fn run(
        &self,
        server_id: &str,
        tool: &str,
        request: McpCallRequest,
        decider: Option<crate::decided_by::Client>,
    ) -> Result<McpCallRecord> {
        validate_id(&request.operation_id)?;
        bounded_text(tool, 256, false)?;
        ensure!(
            serde_json::to_vec(&request.arguments)?.len() <= 512 * 1024,
            "MCP tool arguments exceed their limit"
        );
        let (document, server, cwd, revision) =
            self.configuration(&request.project_id, server_id).await?;
        ensure!(
            server.allowed_tools.iter().any(|name| name == tool),
            "tool is not in this server's explicit allowlist"
        );
        let configuration = configuration_digest(&document, &server)?;
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(&(
            tool,
            &request.arguments,
        ))?));
        let _guard = self.operations.lock().await;
        let previous = self
            .stored(&request.project_id, server_id, &request.operation_id)
            .await?;
        if let Some(previous) = &previous {
            ensure!(
                previous.digest == digest,
                "operation id is already bound to different tool arguments"
            );
            if previous.record.state != "awaiting_approval" || !request.approved {
                return Ok(previous.record.clone());
            }
            ensure!(
                previous.configuration == configuration,
                "connection changed after approval was requested; create a new operation"
            );
        }
        let mut stored = previous.unwrap_or_else(|| StoredCall {
            record: McpCallRecord {
                operation_id: request.operation_id.clone(),
                project_id: request.project_id.clone(),
                server_id: server_id.into(),
                tool: tool.into(),
                state: "awaiting_approval".into(),
                result: None,
                error: None,
                created_at_ms: now_ms(),
            },
            digest,
            configuration,
            arguments: request.arguments.clone(),
        });
        if server.approval_required && !request.approved {
            self.save(&stored, None).await?;
            return Ok(stored.record);
        }
        // Connection/handshake failures have no tool effect, so happen before
        // the mutation intent. Once tools/call begins, failure stays uncertain.
        let connection = self
            .connect(&request.project_id, &document, &server, &cwd, revision)
            .await?;
        stored.record.state = "pending".into();
        self.save(&stored, decider).await?;
        drop(_guard);
        let result = tokio::time::timeout(
            Duration::from_secs(120),
            connection.peer.call_tool(
                CallToolRequestParams::new(tool.to_owned()).with_arguments(request.arguments),
            ),
        )
        .await;
        match result {
            Ok(Ok(result)) => {
                let mut value = serde_json::to_value(result)?;
                redact_value(&mut value, &connection.secrets);
                crate::pictures::PictureStore::new(self.store.clone(), self.projects.state_dir())
                    .lift(&stored.record.project_id, &mut value)
                    .await;
                if serde_json::to_vec(&value)?.len() > MAX_RESULT {
                    stored.record.state = "uncertain".into();
                    stored.record.error=Some("tool responded, but its result exceeded the configured limit; do not replay automatically".into());
                } else {
                    stored.record.state = "complete".into();
                    stored.record.result = Some(value);
                    stored.arguments.clear();
                }
            }
            _ => {
                stored.record.state = "uncertain".into();
                stored.record.error=Some("MCP response was lost or timed out; the operation will not be repeated automatically".into());
            }
        }
        self.save(&stored, None).await?;
        self.check_revocation(&request.project_id, server_id, &connection)
            .await?;
        Ok(stored.record)
    }
    pub async fn approvals(&self) -> Result<Vec<ApprovalRecord>> {
        Ok(self
            .store
            .call(|db, _| {
                let silenced_since = crate::away::silenced_since(db)?;
                let mut s = db.prepare(
                    "SELECT data FROM mcp_operations_v1 ORDER BY project_id,server_id,operation_id",
                )?;
                let values = s
                    .query_map([], |r| r.get::<_, String>(0))?
                    .map(|row| Ok(serde_json::from_str::<StoredCall>(&row?)?))
                    .collect::<std::result::Result<Vec<_>, StateError>>()?;
                Ok(values
                    .into_iter()
                    .filter(|s| {
                        s.record.state == "awaiting_approval"
                            && silenced_since.is_none_or(|since| s.record.created_at_ms < since)
                    })
                    .map(|s| ApprovalRecord {
                        call: s.record,
                        arguments: redact_argument_names(s.arguments),
                    })
                    .collect())
            })
            .await?)
    }
    pub async fn decide(
        &self,
        project_id: &str,
        server_id: &str,
        operation_id: &str,
        approve: bool,
        client: crate::decided_by::Client,
    ) -> Result<McpCallRecord> {
        self.store
            .call(|db, _| crate::away::require_readable(db))
            .await?;
        let mut stored = self
            .stored(project_id, server_id, operation_id)
            .await?
            .context("approval request not found")?;
        ensure!(
            stored.record.state == "awaiting_approval",
            "approval is already resolved or operation is uncertain"
        );
        let act = crate::away::Act::DecidedConnectorCall {
            project_id: project_id.into(),
            server_id: server_id.into(),
            operation_id: operation_id.into(),
            approved: approve,
        };
        self.store
            .call(move |db, clock| crate::away::record_act(db, &act, clock.now_ms()))
            .await?;
        if !approve {
            let _guard = self.operations.lock().await;
            stored = self
                .stored(project_id, server_id, operation_id)
                .await?
                .context("approval request not found")?;
            ensure!(
                stored.record.state == "awaiting_approval",
                "approval is already resolved"
            );
            stored.record.state = "denied".into();
            stored.arguments.clear();
            self.save(&stored, Some(client)).await?;
            return Ok(stored.record);
        }
        self.run(
            server_id,
            &stored.record.tool,
            McpCallRequest {
                project_id: project_id.into(),
                operation_id: operation_id.into(),
                arguments: stored.arguments,
                approved: true,
            },
            Some(client),
        )
        .await
    }
    pub async fn has_unresolved_effects(&self, project_id: &str) -> Result<bool> {
        let project = project_id.to_owned();
        Ok(self.store.call(move|db,_|Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM mcp_operations_v1 WHERE project_id=?1 AND json_extract(data,'$.record.state') IN ('pending','uncertain'))",[project],|r|r.get(0))?)).await?)
    }
    pub async fn operations(&self, project_id: &str) -> Result<Vec<McpCallRecord>> {
        self.projects.get(project_id).await?;
        let project = project_id.to_owned();
        Ok(self.store.call(move|db,_| {
            let mut statement=db.prepare("SELECT data FROM mcp_operations_v1 WHERE project_id=?1 ORDER BY rowid DESC LIMIT 200")?;
            statement.query_map([project],|r|r.get::<_,String>(0))?
                .map(|r|Ok(serde_json::from_str::<StoredCall>(&r?)?.record)).collect::<std::result::Result<Vec<_>,StateError>>()
        }).await?)
    }
    pub async fn operation(
        &self,
        project_id: &str,
        server_id: &str,
        operation_id: &str,
    ) -> Result<Option<McpCallRecord>> {
        self.projects.get(project_id).await?;
        Ok(self
            .stored(project_id, server_id, operation_id)
            .await?
            .map(|s| s.record))
    }
    pub async fn disconnect_all(&self) {
        let mut connections = self.connections.lock().await;
        for (_, connection) in std::mem::take(&mut *connections) {
            connection.peer.cancellation_token().cancel();
        }
    }
    pub async fn disconnect(&self, server_id: &str) -> Result<()> {
        let mut connections = self.connections.lock().await;
        let keys = connections
            .keys()
            .filter(|key| key.split(':').nth(1) == Some(server_id))
            .cloned()
            .collect::<Vec<_>>();
        for key in keys {
            if let Some(connection) = connections.remove(&key) {
                connection.peer.cancellation_token().cancel();
            }
        }
        Ok(())
    }
    pub async fn browser_action(
        &self,
        profile_id: &str,
        project_id: &str,
        operation_id: &str,
        action: &str,
        url: Option<&str>,
        approved: bool,
    ) -> Result<McpCallRecord> {
        let document = self.catalog.catalog().await?.document;
        let profile = document
            .browsers
            .iter()
            .find(|p| p.id == profile_id && p.enabled)
            .context("browser profile is not enabled")?;
        ensure!(
            profile.kind == BrowserKind::Controlled
                && profile.control_protocol == Some(BrowserControlProtocol::Mcp),
            "browser profile is not controlled through MCP"
        );
        ensure!(
            profile.auth_profile_id.is_none(),
            "browser authentication must be configured on its MCP server"
        );
        let roots = self.projects.authorization_roots(project_id).await?;
        check_scope(&roots, &profile.project_roots)?;
        let server = profile
            .mcp_server_id
            .as_deref()
            .context("controlled browser has no MCP server")?;
        let mut arguments = Map::new();
        let tool = match action {
            "navigate" => {
                let destination = url.unwrap_or(&profile.url);
                let location = url::Url::parse(destination)?;
                ensure!(
                    matches!(location.scheme(), "http" | "https")
                        && location.host_str().is_some()
                        && location.username().is_empty()
                        && location.password().is_none()
                        && destination.len() <= 4096
                        && !destination.chars().any(char::is_control),
                    "browser destination must be a bounded HTTP(S) URL without embedded credentials"
                );
                arguments.insert("url".into(), Value::String(destination.into()));
                "browser_navigate"
            }
            "snapshot" => "browser_snapshot",
            "screenshot" => {
                arguments.insert("type".into(), Value::String("png".into()));
                "browser_take_screenshot"
            }
            _ => bail!("unsupported browser action"),
        };
        self.call(
            server,
            tool,
            McpCallRequest {
                project_id: project_id.into(),
                operation_id: operation_id.into(),
                arguments,
                approved,
            },
        )
        .await
    }
    async fn configuration(
        &self,
        project_id: &str,
        server_id: &str,
    ) -> Result<(CatalogDocument, McpServerDefinition, PathBuf, u64)> {
        let project = self.projects.get(project_id).await?;
        let roots = self.projects.authorization_roots(project_id).await?;
        let snapshot = self.catalog.catalog().await?;
        let server = snapshot
            .document
            .mcp_servers
            .iter()
            .find(|s| s.id == server_id && s.enabled)
            .context("MCP server is not enabled")?
            .clone();
        check_scope(&roots, &server.project_roots)?;
        if let Some(id) = &server.auth_profile_id {
            let auth = snapshot
                .document
                .auth_profiles
                .iter()
                .find(|a| a.id == *id && a.enabled)
                .context("MCP authentication profile is unavailable")?;
            check_scope(&roots, &auth.project_roots)?;
            ensure!(
                auth.readiness == AuthReadiness::DeclaredReady,
                "MCP authentication must be prepared before connecting"
            );
        }
        if let Some(id) = &server.environment_id {
            let env = snapshot
                .document
                .environments
                .iter()
                .find(|e| e.id == *id && e.enabled)
                .context("MCP environment profile is unavailable")?;
            check_scope(&roots, &env.project_roots)?;
            ensure!(
                env.backend == crate::integrations::EnvironmentBackend::LocalHerdr,
                "MCP stdio execution requires a local environment"
            );
        }
        Ok((snapshot.document, server, project.cwd, snapshot.revision))
    }
    async fn connect(
        &self,
        project: &str,
        document: &CatalogDocument,
        server: &McpServerDefinition,
        cwd: &Path,
        revision: u64,
    ) -> Result<Arc<Connection>> {
        let key = format!(
            "{project}:{}:{revision}:{}",
            server.id,
            hex::encode(Sha256::digest(cwd.as_os_str().as_encoded_bytes()))
        );
        let mut connections = self.connections.lock().await;
        let access = if let McpTransport::Http { url } = &server.transport
            && server.auth_profile_id.is_none()
        {
            match self.connector_access(project, &server.id, url).await {
                Ok(access) => access,
                Err(error) => {
                    oauth::evict(&mut connections, project, &server.id);
                    return Err(error);
                }
            }
        } else {
            None
        };
        if let Some(connection) = connections.get(&key) {
            if connection.revoked.is_cancelled() {
                oauth::evict(&mut connections, project, &server.id);
                self.revoke(project, &server.id).await?;
                bail!("Sign in to this connector in Connections");
            }
            if access
                .as_ref()
                .is_none_or(|token| connection.secrets.first() == Some(token))
            {
                return Ok(connection.clone());
            }
            oauth::evict(&mut connections, project, &server.id);
        }
        let revoked = CancellationToken::new();
        ensure!(
            connections.len() < 8,
            "eight MCP connections are open; disconnect an unused server first"
        );
        let mut secrets = Vec::new();
        let auth = server
            .auth_profile_id
            .as_ref()
            .and_then(|id| document.auth_profiles.iter().find(|a| a.id == *id));
        let environment = server
            .environment_id
            .as_ref()
            .and_then(|id| document.environments.iter().find(|e| e.id == *id));
        let mut launch_dir = None;
        let peer = match &server.transport {
            McpTransport::Stdio {
                executable,
                arguments,
            } => {
                let program = crate::controller::executable_path(executable, cwd)?;
                let mut builder = tempfile::Builder::new();
                builder
                    .prefix(LAUNCH_PREFIX)
                    .rand_bytes(LAUNCH_RANDOM_CHARS);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    builder.permissions(std::fs::Permissions::from_mode(0o700));
                }
                let directory = builder.tempdir_in(self.projects.state_dir())?;
                ensure!(
                    !directory.path().starts_with(cwd),
                    "MCP launcher directory cannot be in the project"
                );
                tokio::fs::write(directory.path().join("package.json"), b"{}").await?;
                let mut command = Command::new(program);
                command.current_dir(directory.path());
                for (name, _) in std::env::vars_os() {
                    let key = name.to_string_lossy();
                    if key.starts_with("GOBLINS_")
                        || key.starts_with("HC_")
                        || key.starts_with("HERDR_")
                    {
                        command.env_remove(name);
                    }
                }
                for arg in arguments {
                    match arg {
                        ArgumentTemplate::Literal { value } => {
                            command.arg(value);
                        }
                        ArgumentTemplate::ProjectDir => {
                            command.arg(cwd);
                        }
                    }
                }
                if let Some(env) = environment {
                    if env.mode == EnvironmentMode::Allowlist {
                        command.env_clear();
                        for name in &env.inherit {
                            if let Some(value) = std::env::var_os(name) {
                                command.env(name, value);
                            }
                        }
                    }
                    for (name, value) in &env.set {
                        match value {
                            EnvironmentValue::Literal { value } => {
                                command.env(name, value);
                            }
                            EnvironmentValue::Secret { reference } => {
                                let value = resolve_secret(reference).await?;
                                command.env(name, &value);
                                secrets.push(value);
                            }
                        }
                    }
                    for name in &env.unset {
                        command.env_remove(name);
                    }
                }
                if let Some(auth) = auth {
                    if auth.kind == AuthKind::Environment {
                        let value = resolve_secret(
                            auth.credential
                                .as_ref()
                                .context("credential reference missing")?,
                        )
                        .await?;
                        command.env(
                            auth.environment_variable
                                .as_ref()
                                .context("auth environment key missing")?,
                            &value,
                        );
                        secrets.push(value);
                    } else {
                        ensure!(
                            auth.kind == AuthKind::ExternalLogin,
                            "stdio MCP uses environment or external login authentication"
                        );
                    }
                }
                // Server diagnostics can contain credentials; they never share
                // the controller's terminal or public event stream.
                let (transport, _) = TokioChildProcess::builder(command)
                    .stderr(Stdio::null())
                    .spawn()?;
                let working_dir = directory.path().display();
                let peer = tokio::time::timeout(Duration::from_secs(15), ().serve(transport))
                    .await
                    .with_context(|| format!("MCP stdio handshake timed out in working directory {working_dir}"))?
                    .map_err(|_| anyhow::anyhow!("MCP stdio handshake failed in working directory {working_dir}. Use an absolute path for script arguments."))?;
                launch_dir = Some(directory);
                peer
            }
            McpTransport::Http { url } => {
                ensure!(
                    environment.is_none(),
                    "HTTP MCP does not apply process environment profiles"
                );
                if server.is_registry_import || access.is_some() {
                    let endpoint = url::Url::parse(url)?;
                    ensure!(
                        endpoint.scheme() == "https" && public_host(&endpoint),
                        "Imported MCP servers require a public endpoint over HTTPS"
                    );
                }
                let mut config = StreamableHttpClientTransportConfig::with_uri(
                    self.oauth.network.destination(url),
                )
                .max_concurrent_requests(1);
                config.reinit_on_expired_session = false;
                config.max_json_response_size = MAX_RESULT;
                config.max_sse_event_size = MAX_RESULT;
                config.max_error_response_size = 0;
                if let Some(auth) = auth {
                    ensure!(
                        auth.kind == AuthKind::BearerToken,
                        "HTTP MCP requires a bearer-token credential profile"
                    );
                    let token = resolve_secret(
                        auth.credential
                            .as_ref()
                            .context("bearer credential reference missing")?,
                    )
                    .await?;
                    config = config.auth_header(&token);
                    secrets.push(token);
                }
                let client = if let Some(token) = access {
                    config = config.auth_header(&token);
                    secrets.push(token);
                    let unauthorized = revoked.clone();
                    let policy = reqwest_mcp::retry::for_host(
                        url::Url::parse(url)?
                            .host_str()
                            .context("Missing host")?
                            .to_owned(),
                    )
                    .classify_fn(move |response| {
                        if response.status() == Some(reqwest_mcp::StatusCode::UNAUTHORIZED) {
                            unauthorized.cancel();
                        }
                        response.success()
                    });
                    http_builder(true).retry(policy).build()?
                } else {
                    http_builder(server.is_registry_import).build()?
                };
                let transport = StreamableHttpClientTransport::with_client(client, config);
                let handshake = tokio::time::timeout(
                    Duration::from_secs(15),
                    ().serve_with_ct(transport, revoked.child_token()),
                )
                .await;
                if revoked.is_cancelled() {
                    self.revoke(project, &server.id).await?;
                    bail!("Sign in to this connector in Connections");
                }
                handshake.context("MCP handshake timed out")?.map_err(|_| {
                    anyhow::anyhow!("MCP HTTP handshake failed; check its URL and authentication")
                })?
            }
        };
        let connection = Arc::new(Connection {
            peer,
            revoked,
            secrets,
            _launch_dir: launch_dir,
        });
        connections.insert(key, connection.clone());
        Ok(connection)
    }
    async fn stored(
        &self,
        project_id: &str,
        server_id: &str,
        operation_id: &str,
    ) -> Result<Option<StoredCall>> {
        let p = project_id.to_owned();
        let s = server_id.to_owned();
        let o = operation_id.to_owned();
        Ok(self.store.call(move|db,_|{let value=db.query_row("SELECT data FROM mcp_operations_v1 WHERE project_id=?1 AND server_id=?2 AND operation_id=?3",params![p,s,o],|r|r.get::<_,String>(0)).optional()?;value.map(|v|serde_json::from_str(&v).map_err(StateError::from)).transpose()}).await?)
    }
    async fn save(
        &self,
        call: &StoredCall,
        decider: Option<crate::decided_by::Client>,
    ) -> Result<()> {
        let call = call.clone();
        self.store
            .call(move |db, clock| {
                let tx = db.transaction()?;
                let record = &call.record;
                tx.execute("INSERT INTO mcp_operations_v1 VALUES(?1,?2,?3,?4) ON CONFLICT(project_id,server_id,operation_id) DO UPDATE SET data=excluded.data",params![record.project_id,record.server_id,record.operation_id,serde_json::to_string(&call)?])?;
                if let Some(client) = &decider {
                    crate::decided_by::record(
                        &tx,
                        crate::decided_by::Decision::Approval,
                        &[&record.project_id, &record.server_id, &record.operation_id],
                        client,
                        clock.now_ms(),
                    )?;
                }
                tx.commit()?;
                Ok(())
            })
            .await?;
        Ok(())
    }
}

fn http_builder(is_registry_import: bool) -> reqwest_mcp::ClientBuilder {
    let mut builder = reqwest_mcp::Client::builder()
        .redirect(reqwest_mcp::redirect::Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(130));
    if is_registry_import {
        builder = builder.dns_resolver(Arc::new(PublicResolver));
    }
    builder
}

fn configuration_digest(
    document: &CatalogDocument,
    server: &McpServerDefinition,
) -> Result<String> {
    let auth = server
        .auth_profile_id
        .as_ref()
        .and_then(|id| document.auth_profiles.iter().find(|a| a.id == *id));
    let env = server
        .environment_id
        .as_ref()
        .and_then(|id| document.environments.iter().find(|e| e.id == *id));
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&(
        server, auth, env,
    ))?)))
}
fn check_scope(candidates: &[PathBuf], roots: &[PathBuf]) -> Result<()> {
    ensure!(
        roots.is_empty()
            || candidates
                .iter()
                .any(|cwd| roots.iter().any(|r| cwd.starts_with(r))),
        "integration is outside the selected project scope"
    );
    Ok(())
}
async fn resolve_secret(reference: &SecretReference) -> Result<String> {
    let value = match reference {
        SecretReference::Environment { name } => std::env::var(name)
            .context("referenced credential is not in the controller environment")?,
        SecretReference::File { path } => {
            let path = path.clone();
            tokio::task::spawn_blocking(move || {
                use std::io::Read;
                let meta = std::fs::symlink_metadata(&path)?;
                ensure!(
                    meta.is_file() && !meta.file_type().is_symlink() && meta.len() <= 64 * 1024,
                    "credential file is invalid"
                );
                #[cfg(unix)]
                {
                    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
                    ensure!(
                        meta.mode() & 0o077 == 0 && meta.uid() == unsafe { libc::geteuid() },
                        "credential file must be owner-only"
                    );
                    let mut options = std::fs::OpenOptions::new();
                    options.read(true).custom_flags(libc::O_NOFOLLOW);
                    let file = options.open(&path)?;
                    let mut value = String::new();
                    file.take(64 * 1024 + 1).read_to_string(&mut value)?;
                    Ok::<_, anyhow::Error>(value)
                }
                #[cfg(not(unix))]
                {
                    bail!("owner-only credential files require Linux, macOS or WSL2")
                }
            })
            .await??
        }
    };
    let value = value.trim_end_matches(['\n', '\r']).to_owned();
    ensure!(
        !value.is_empty() && value.len() <= 64 * 1024 && !value.contains('\0'),
        "credential is empty or invalid"
    );
    Ok(value)
}
fn redact_value(value: &mut Value, secrets: &[String]) {
    match value {
        Value::String(text) => {
            for secret in secrets {
                if !secret.is_empty() {
                    *text = text.replace(secret, "[redacted]");
                }
            }
        }
        Value::Array(values) => {
            for value in values {
                redact_value(value, secrets)
            }
        }
        Value::Object(values) => {
            for (mut key, mut value) in std::mem::take(values) {
                for secret in secrets {
                    if !secret.is_empty() {
                        key = key.replace(secret, "[redacted]");
                    }
                }
                redact_value(&mut value, secrets);
                values.insert(key, value);
            }
        }
        _ => {}
    }
}
fn redact_argument_names(mut arguments: Map<String, Value>) -> Map<String, Value> {
    for (key, value) in &mut arguments {
        if ["password", "token", "secret", "authorization", "api_key"]
            .iter()
            .any(|name| key.to_ascii_lowercase().contains(name))
        {
            *value = Value::String("[private value]".into());
        }
    }
    arguments
}

#[cfg(test)]
mod tests {
    use super::http_builder;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    #[tokio::test]
    async fn mcp_dns_rejects_a_hostname_resolving_to_loopback() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = http_builder(true).build().unwrap();
        let url = format!(
            "http://localhost:{}/mcp",
            listener.local_addr().unwrap().port()
        );
        tokio::select! {
            result = client.get(url).send() => assert!(result.unwrap_err().is_connect()),
            _ = listener.accept() => panic!("MCP connected to a private DNS result"),
        }
    }

    #[tokio::test]
    async fn mcp_http_client_does_not_follow_a_redirect_to_another_host() {
        let origin = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let target = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", origin.local_addr().unwrap());
        let port = target.local_addr().unwrap().port();
        let redirect = tokio::spawn(async move {
            let (mut socket, _) = origin.accept().await.unwrap();
            let mut lines = BufReader::new(&mut socket).lines();
            assert!(
                lines
                    .next_line()
                    .await
                    .unwrap()
                    .unwrap()
                    .starts_with("POST /mcp")
            );
            while !lines.next_line().await.unwrap().unwrap().is_empty() {}
            socket.write_all(format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://localhost:{port}/mcp\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
        });
        let client = http_builder(true).build().unwrap();
        tokio::select! {
            result = client.post(url).send() => assert_eq!(result.unwrap().status(), 307),
            _ = target.accept() => panic!("MCP followed a redirect"),
        }
        redirect.await.unwrap();
    }
}
