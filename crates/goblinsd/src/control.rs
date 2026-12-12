//! Authenticated local API and standalone Home delivery.
//! Herdr owns execution; this server observes it and admits durable sessions.

use anyhow::{Context, Result, ensure};
use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, OriginalUri, Path, Query, Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    middleware::{self, Next},
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
    routing::{get, post},
};
use goblins_core::{
    controller::write_json,
    decided_by::Client,
    environment::EnvironmentError,
    harness::{HarnessError, SandboxMode},
    secrets::{KeyringState, SecretError},
    session::{
        SessionActionRequest, SessionError, SessionSendRequest, SessionService, SessionStartRequest,
    },
    workflow::{WorkflowError, WorkflowService, WorkflowSpec},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    convert::Infallible,
    net::SocketAddr,
    path::{Component, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::io::AsyncReadExt;
use uuid::Uuid;

const MAX_WEB_ASSET_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionInfo {
    pub protocol_version: u32,
    pub address: SocketAddr,
    pub instance: String,
    pub pid: u32,
}

#[derive(Clone)]
pub struct Control {
    pub app: Arc<crate::application::Application>,
    pub sessions: Arc<SessionService>,
    pub workflows: Arc<WorkflowService>,
    pub connection: ConnectionInfo,
    pub stopping: Arc<AtomicBool>,
    /// Canonical trusted build directory, never a project checkout.
    pub ui_dist: Option<PathBuf>,
}

pub(crate) const MAX_BODY_BYTES: usize = 2 * 1024 * 1024 + 4096;
pub(crate) const MAX_PAIRING_BODY_BYTES: usize = 1024;

pub fn router(control: Control) -> Router {
    owner_routes()
        .fallback(static_file)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(middleware::from_fn_with_state(control.clone(), guard))
        .with_state(control)
}

pub(crate) fn owner_routes() -> Router<Control> {
    Router::new()
        .route("/v2/health", get(health))
        .route("/v2/resources", get(resources))
        .route("/v2/workflows", get(workflows).post(submit_workflow))
        .route("/v2/workflows/{id}", get(workflow))
        .route("/v2/workflows/{id}/cancel", post(cancel_workflow))
        .route(
            "/v2/workflows/{id}/nodes/{node}/approve",
            post(approve_workflow),
        )
        .route("/v2/sessions", get(sessions).post(start_session))
        .route("/v2/sessions/{id}", get(session))
        .route("/v2/sessions/{id}/read", get(read_session))
        .route("/v2/sessions/{id}/send", post(send_session))
        .route("/v2/sessions/{id}/interrupt", post(interrupt_session))
        .route("/v2/sessions/{id}/kill", post(kill_session))
        .route(
            "/v2/sessions/{id}/operations/{operation}/acknowledge",
            post(acknowledge_operation),
        )
        .route("/v2/sessions/{id}/events/stream", get(session_stream))
        .merge(crate::api::routes())
        .merge(crate::away_api::routes())
        .merge(crate::update_preference_api::routes())
        .merge(crate::decision_api::routes())
        .merge(crate::environment_api::routes())
        .merge(crate::cards_api::routes())
        .merge(crate::folders_api::routes())
        .merge(crate::git_api::routes())
        .merge(crate::phone_api::routes())
        .merge(crate::screens_api::routes())
        .merge(crate::sites_api::routes())
        .merge(crate::browser_api::routes())
        .merge(crate::usage_api::routes())
        .merge(crate::storage_api::routes())
        .merge(crate::engine_api::routes())
        .merge(crate::updates_api::routes())
        .merge(crate::engine_stop_api::routes())
}

async fn guard(State(control): State<Control>, mut request: Request, next: Next) -> Response {
    let mut response = if let Some(response) = authorize(&control, &request) {
        response
    } else {
        request
            .extensions_mut()
            .insert(goblins_core::decided_by::Client::Desktop);
        next.run(request).await
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    response
        .headers_mut()
        .insert(header::REFERRER_POLICY, "no-referrer".parse().unwrap());
    response
        .headers_mut()
        .insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    let mut frames = String::from("frame-src 'none'; ");
    if let Ok(snapshot) = control.app.catalog.catalog().await {
        let origins = snapshot
            .document
            .browsers
            .iter()
            .filter(|b| b.enabled && b.kind == goblins_core::integrations::BrowserKind::Preview)
            .filter_map(|b| url::Url::parse(&b.url).ok())
            .map(|url| url.origin().ascii_serialization())
            .filter(|origin| origin != &format!("http://{}", control.connection.address))
            .collect::<std::collections::BTreeSet<_>>();
        if !origins.is_empty() {
            frames = format!(
                "frame-src {}; ",
                origins.into_iter().collect::<Vec<_>>().join(" ")
            );
        }
    }
    response.headers_mut().insert(header::CONTENT_SECURITY_POLICY,
        format!("{frames}default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'self'").parse().unwrap());
    response
}

fn authorize(control: &Control, request: &Request) -> Option<Response> {
    let expected_host = control.connection.address.to_string();
    let expected_origin = format!("http://{expected_host}");
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok());
    if header("host") != Some(expected_host.as_str()) {
        return Some(refused("unexpected Host header"));
    }
    if header("sec-fetch-site") == Some("cross-site") {
        return Some(refused("cross-site requests are not allowed"));
    }
    let origin = header("origin");
    if origin.is_some_and(|origin| origin != expected_origin) {
        return Some(refused("unexpected Origin header"));
    }
    let mutation = request.method() != Method::GET && request.method() != Method::HEAD;
    if mutation && origin != Some(expected_origin.as_str()) {
        return Some(refused("mutations require the local Origin"));
    }
    let path = request.uri().path();
    let terminal_upgrade = path.starts_with("/v2/sessions/") && path.ends_with("/terminal/ws");
    if terminal_upgrade && origin != Some(expected_origin.as_str()) {
        return Some(refused("terminal attachment requires the local Origin"));
    }
    let screen_upgrade = path.starts_with("/v2/screens/") && path.ends_with("/ws");
    if screen_upgrade && origin != Some(expected_origin.as_str()) {
        return Some(refused("a screen opens only from the local Origin"));
    }
    let browser_upgrade = path.starts_with("/v2/browsers/") && path.ends_with("/ws");
    if browser_upgrade && origin != Some(expected_origin.as_str()) {
        return Some(refused("a browser opens only from the local Origin"));
    }
    // These handlers take a scoped bridge token, a single-use terminal ticket or
    // launch code, or a nonce the engine signs. None accepts the UI token.
    let capability_route = path == "/v2/agent/tools/call"
        || path == "/v2/launch"
        || path == "/v2/engine-proof"
        || path == crate::engine_challenge::PATH
        || terminal_upgrade
        || screen_upgrade
        || browser_upgrade;
    let protected = path.starts_with("/v2/") && path != "/v2/health" && !capability_route;
    let presented = header("x-goblins-token").unwrap_or_default();
    let is_instance = aws_lc_rs::constant_time::verify_slices_are_equal(
        presented.as_bytes(),
        control.connection.instance.as_bytes(),
    )
    .is_ok();
    if protected && !is_instance {
        return Some(refused("missing or stale instance token"));
    }
    None
}

fn refused(message: &str) -> Response {
    (StatusCode::FORBIDDEN, Json(json!({"error":message}))).into_response()
}

pub(crate) async fn health() -> Json<Value> {
    Json(json!({"protocol_version":1,"status":"ready","runtime":"herdr","api":"goblins_v2"}))
}

async fn resources(State(control): State<Control>) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        control.sessions.resources().await?,
    )?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkflowSubmit {
    id: String,
    spec: WorkflowSpec,
}

/// Every workflow reply says that the controller no longer advances stored
/// graphs, so a recorded state is not mistaken for progress.
const WORKFLOW_SCHEDULER: &str = "stopped";

async fn workflows(
    State(control): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    if matches!(client, Client::Phone { .. }) {
        let workflows = control
            .workflows
            .list()
            .await?
            .into_iter()
            .map(|workflow| json!({"id":workflow.id,"state":workflow.state}))
            .collect::<Vec<_>>();
        return Ok(Json(
            json!({"workflows":workflows,"scheduler":WORKFLOW_SCHEDULER}),
        ));
    }
    Ok(Json(
        json!({"workflows":control.workflows.list().await?,"scheduler":WORKFLOW_SCHEDULER}),
    ))
}

async fn workflow(
    State(control): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    if matches!(client, Client::Phone { .. }) {
        let workflow = control.workflows.status(&id).await?;
        return Ok(Json(
            json!({"workflow":{"id":workflow.id,"state":workflow.state},"scheduler":WORKFLOW_SCHEDULER}),
        ));
    }
    Ok(Json(
        json!({"workflow":control.workflows.status(&id).await?,"scheduler":WORKFLOW_SCHEDULER}),
    ))
}

async fn submit_workflow(
    State(control): State<Control>,
    Json(request): Json<WorkflowSubmit>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((
        StatusCode::ACCEPTED,
        Json(
            json!({"workflow":control.workflows.submit(&request.id,request.spec).await?,"scheduler":WORKFLOW_SCHEDULER}),
        ),
    ))
}

async fn cancel_workflow(
    State(control): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let result = control.workflows.cancel(&id).await?;
    if matches!(client, Client::Phone { .. }) {
        return Ok(Json(json!({"workflow":{"state":result.state}})));
    }
    Ok(Json(
        json!({"workflow":result,"scheduler":WORKFLOW_SCHEDULER}),
    ))
}

async fn approve_workflow(
    State(control): State<Control>,
    Path((id, node)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"workflow":control.workflows.approve(&id,&node).await?,"scheduler":WORKFLOW_SCHEDULER}),
    ))
}

async fn sessions(
    State(control): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    if matches!(client, Client::Phone { .. }) {
        let sessions = control
            .sessions
            .list()
            .await?
            .into_iter()
            .map(|session| json!({"id":session.id,"launch_state":session.launch_state}))
            .collect::<Vec<_>>();
        return Ok(Json(json!({"sessions":sessions})));
    }
    Ok(Json(json!({"sessions":control.sessions.list().await?})))
}

async fn session(
    State(control): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    control.check_session_access(&id, &client).await?;
    Ok(Json(json!({"session":control.sessions.status(&id).await?})))
}

async fn start_session(
    State(control): State<Control>,
    Extension(client): Extension<goblins_core::decided_by::Client>,
    Json(request): Json<SessionStartRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"session":control.sessions.start_by(request, client).await?})),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadQuery {
    #[serde(default = "default_lines")]
    lines: usize,
}
fn default_lines() -> usize {
    100
}

impl Control {
    pub(crate) async fn check_chat_access(&self, id: &str, client: &Client) -> ApiResult<()> {
        if matches!(client, Client::Phone { .. })
            && self.app.chats.status(id).await?.sandbox == SandboxMode::OutsideSandbox
        {
            return Err(HarnessError::Forbidden(
                "a phone can only use a chat that runs inside the sandbox".into(),
            )
            .into());
        }
        Ok(())
    }

    async fn check_session_access(&self, id: &str, client: &Client) -> ApiResult<()> {
        if matches!(client, Client::Phone { .. })
            && !self.app.chats.session_is_contained(id).await?
        {
            return Err(HarnessError::Forbidden(
                "a phone can only use a session that runs inside the sandbox".into(),
            )
            .into());
        }
        Ok(())
    }
}

async fn read_session(
    State(control): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
    Query(query): Query<ReadQuery>,
) -> ApiResult<Json<Value>> {
    control.check_session_access(&id, &client).await?;
    if query.lines > 10_000 {
        return Err(ApiError(anyhow::anyhow!(
            "read lines must be at most 10000"
        )));
    }
    Ok(Json(serde_json::to_value(
        control.sessions.read(&id, query.lines).await?,
    )?))
}

async fn send_session(
    State(control): State<Control>,
    Path(id): Path<String>,
    Extension(client): Extension<Client>,
    Json(request): Json<SessionSendRequest>,
) -> ApiResult<Json<Value>> {
    control.check_session_access(&id, &client).await?;
    Ok(Json(control.sessions.send(&id, request).await?))
}

async fn interrupt_session(
    State(control): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
    Json(request): Json<SessionActionRequest>,
) -> ApiResult<Json<Value>> {
    control.check_session_access(&id, &client).await?;
    Ok(Json(control.sessions.interrupt(&id, request).await?))
}

async fn kill_session(
    State(control): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
    Json(request): Json<SessionActionRequest>,
) -> ApiResult<Json<Value>> {
    control.check_session_access(&id, &client).await?;
    Ok(Json(
        json!({"session":control.sessions.kill(&id, request).await?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OperationAcknowledgment {
    note: String,
}

async fn acknowledge_operation(
    State(control): State<Control>,
    Extension(client): Extension<Client>,
    Path((id, operation)): Path<(String, String)>,
    Json(request): Json<OperationAcknowledgment>,
) -> ApiResult<Json<Value>> {
    control.check_session_access(&id, &client).await?;
    Ok(Json(
        json!({"session":control.sessions.acknowledge_operation(&id,&operation,request.note).await?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FreshEvents {}

async fn session_stream(
    State(control): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
    Query(_): Query<FreshEvents>,
    headers: HeaderMap,
) -> ApiResult<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>> {
    control.check_session_access(&id, &client).await?;
    if headers.contains_key("last-event-id") {
        return Err(ApiError(anyhow::anyhow!(
            "Herdr events begin with a fresh snapshot; Last-Event-ID replay is not supported"
        )));
    }
    let events = control.sessions.events(&id).await?;
    let first = Event::default().event("snapshot").data(
        json!({
            "session_id":id,
            "core":events.hello.core,
            "snapshot":events.snapshot,
            "replay":"fresh_snapshot"
        })
        .to_string(),
    );
    let stream = futures_util::stream::unfold(
        (events, control.stopping, Some(first), false),
        |(mut events, stopping, first, ended)| async move {
            if ended || stopping.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(first) = first {
                return Some((Ok(first), (events, stopping, None, false)));
            }
            let result = {
                let next = events.next();
                tokio::pin!(next);
                loop {
                    tokio::select! {
                        result = &mut next => break result,
                        _ = tokio::time::sleep(Duration::from_millis(250)) => {
                            if stopping.load(Ordering::Relaxed) { return None; }
                        }
                    }
                }
            };
            match result {
                Ok(Some(record)) => {
                    // Herdr sequence numbers reset across a core restart. Do not
                    // advertise them as durable SSE IDs or accept replay cursors.
                    let event = Event::default().event("herdr").data(record.raw.to_string());
                    Some((Ok(event), (events, stopping, None, false)))
                }
                Ok(None) => None,
                Err(error) => Some((
                    Ok(Event::default().event("observation_error").data(
                        json!({"error":error.to_string(),"scope":"observation"}).to_string(),
                    )),
                    (events, stopping, None, true),
                )),
            }
        },
    );
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(10))))
}

async fn static_file(
    State(control): State<Control>,
    OriginalUri(uri): OriginalUri,
    method: Method,
) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    if uri.path().starts_with("/v2/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(root) = &control.ui_dist else {
        return (
            StatusCode::NOT_FOUND,
            "Home assets are not configured. Build apps/web and pass --ui-dist PATH.",
        )
            .into_response();
    };
    let relative = if uri.path() == "/" {
        "index.html"
    } else {
        uri.path().trim_start_matches('/')
    };
    if !matches!(relative, "index.html" | "offline-worker.js") && !relative.starts_with("assets/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    if relative.contains(['%', '\\', '\0'])
        || std::path::Path::new(relative).components().any(
            |c| !matches!(c, Component::Normal(name) if !name.to_string_lossy().starts_with('.')),
        )
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(path) = root.join(relative).canonicalize() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !path.starts_with(root) || !path.is_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(file) = tokio::fs::File::open(&path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(metadata) = file.metadata().await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !metadata.is_file() || metadata.len() > MAX_WEB_ASSET_BYTES {
        return StatusCode::NOT_FOUND.into_response();
    }
    // Limit the reader too: a file growing after metadata cannot allocate an
    // unbounded response. The build directory is the only allowed file root.
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    if file
        .take(MAX_WEB_ASSET_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .is_err()
        || bytes.len() as u64 > MAX_WEB_ASSET_BYTES
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mime = match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        _ => "application/octet-stream",
    };
    let mut response = Response::new(if method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(bytes)
    });
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, mime.parse().unwrap());
    response
}

/// One pass of the controller's periodic work. A failing step is reported and
/// the later steps still run. Workflow graphs are not advanced here: tasks and
/// portfolio plans are the single orchestration path.
pub async fn tick(control: &Control) {
    let stop = &control.app.engine_stop;
    let _tick = stop.scheduler.lock().await;
    if stop.token.is_cancelled() {
        return;
    }
    if let Err(error) = control.sessions.tick().await {
        eprintln!("admission: {error:#}");
    }
    if let Err(error) = control.app.tick().await {
        eprintln!("application: {error:#}");
    }
    if let Err(error) = control.app.agents.tick().await {
        eprintln!("agents: {error:#}");
    }
    crate::updates_api::tick(control);
    crate::engine_stop_api::tick(control);
}

pub async fn serve(
    sessions: Arc<SessionService>,
    address: SocketAddr,
    ui_dist: Option<PathBuf>,
    phone: Option<(SocketAddr, String)>,
    worker_address: Option<SocketAddr>,
) -> Result<()> {
    let phone = phone
        .map(|(address, origin)| goblins_core::phone::PhoneSettings::at(address, &origin))
        .transpose()?;
    let worker_listener = if let Some(address) = worker_address {
        ensure!(
            address.ip().is_loopback() && address.port() != 0,
            "worker gateway requires a fixed loopback port behind an HTTPS proxy"
        );
        Some(tokio::net::TcpListener::bind(address).await?)
    } else {
        None
    };
    ensure!(
        address.ip().is_loopback(),
        "Goblins must bind to a loopback address"
    );
    let ui_dist = ui_dist
        .map(|path| path.canonicalize().context("locate built Home assets"))
        .transpose()?;
    if let Some(path) = &ui_dist {
        ensure!(
            path.join("index.html").is_file(),
            "UI directory must contain index.html"
        );
    }
    let workflows = WorkflowService::open(sessions.clone()).await?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    let connection = ConnectionInfo {
        protocol_version: 1,
        address: listener.local_addr()?,
        instance: Uuid::new_v4().to_string(),
        pid: std::process::id(),
    };
    let stopping = Arc::new(AtomicBool::new(false));
    let app = crate::application::Application::open(
        sessions.clone(),
        std::env::current_exe()?,
        format!("http://{}", connection.address),
    )
    .await?;
    write_json(&sessions.state_dir.join("connection.json"), &connection)?;
    println!(
        "{}",
        json!({"address":connection.address,"home":format!("http://{}/",connection.address),"state_dir":sessions.state_dir,"runtime":"herdr"})
    );
    let control = Control {
        app,
        sessions: sessions.clone(),
        workflows,
        connection,
        stopping: stopping.clone(),
        ui_dist,
    };
    control.app.phone.start(&control, phone).await?;
    let stop = &control.app.engine_stop;
    let desktop = axum::serve(listener, router(control.clone()))
        .with_graceful_shutdown(stop.requested())
        .into_future();
    let worker = async {
        if let Some(listener) = worker_listener {
            let router = crate::worker::router(sessions.workers.clone());
            if let Err(error) = axum::serve(listener, router)
                .with_graceful_shutdown(stop.requested())
                .await
            {
                eprintln!("worker gateway: {error}");
            }
        }
    };
    let servers = async { tokio::join!(desktop, worker).0 };
    tokio::pin!(servers);
    let scheduled = control.clone();
    stop.tasks.spawn(async move {
        let stop = &scheduled.app.engine_stop;
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                () = stop.requested() => break,
                _ = interval.tick() => {}
            }
            tick(&scheduled).await;
        }
    });
    let quiet = &control.app.stop_when_quiet;
    let shutdown = async {
        #[cfg(unix)]
        {
            let mut term =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("register SIGTERM");
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {},
                _ = term.recv() => {},
                () = stop.requested() => {},
                () = quiet.stopped() => eprintln!("engine: stopping, as asked, now that nothing is in flight"),
            }
        }
        #[cfg(not(unix))]
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            () = stop.requested() => {},
            () = quiet.stopped() => eprintln!("engine: stopping, as asked, now that nothing is in flight"),
        }
    };
    let served = tokio::select! {
        biased;
        () = shutdown => None,
        result = &mut servers => Some(result),
    };
    stopping.store(true, Ordering::Relaxed);
    let mut stage = "scheduler";
    let drained = tokio::time::timeout(Duration::from_secs(10), async {
        let finish = async {
            match served {
                Some(result) => result,
                None => servers.await,
            }
        };
        let result = finish_listeners(stop, finish, control.app.phone.stop(), &mut stage).await;
        stage = "background tasks";
        stop.drain().await;
        stage = "screen connectors";
        control.app.computer.screens().stop_all().await?;
        result.context("serve Goblins")
    })
    .await;
    // Viewer/controller shutdown leaves Herdr-owned terminals intact.
    let _ = std::fs::remove_file(sessions.state_dir.join("connection.json"));
    match drained {
        Ok(result) => {
            result?;
            write_json(&sessions.state_dir.join("stopped.json"), &stop.id)
        }
        Err(_) => {
            sessions.store.drain_expired.cancel();
            anyhow::bail!(
                "incomplete stop after ten seconds waiting for {stage} ({} tracked tasks)",
                stop.tasks.len()
            )
        }
    }
}

async fn finish_listeners(
    stop: &crate::engine_api::EngineStop,
    servers: impl Future<Output = std::io::Result<()>>,
    phone: impl Future<Output = ()>,
    stage: &mut &'static str,
) -> std::io::Result<()> {
    let shutdown = async {
        stop.stop_after_tick().await;
        *stage = "listeners";
        phone.await;
    };
    tokio::join!(servers, shutdown).0
}

#[tokio::test]
async fn a_signal_stop_keeps_serving_requests_until_the_running_tick_finishes() {
    let stop = crate::engine_api::EngineStop::default();
    let tick = stop.scheduler.lock().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = Router::new().route("/", get(|| async { "ready" }));
    let server = axum::serve(listener, router).with_graceful_shutdown(stop.requested());
    let mut stage = "scheduler";
    let mut finishing = Box::pin(finish_listeners(
        &stop,
        async { server.await },
        async {},
        &mut stage,
    ));
    assert!(futures_util::poll!(&mut finishing).is_pending());

    let request = async {
        let reply = reqwest::get(format!("http://{address}/"))
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        drop(tick);
        reply
    };
    let (served, reply) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(finishing, request)
    })
    .await
    .expect("listener stalled while the scheduler was busy");

    served.unwrap();
    assert_eq!(reply, "ready");
    assert_eq!(stage, "listeners");
}

pub struct ApiError(pub(crate) anyhow::Error);
pub(crate) type ApiResult<T> = std::result::Result<T, ApiError>;
impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(error: E) -> Self {
        Self(error.into())
    }
}

fn environment_error(error: &anyhow::Error) -> Option<&EnvironmentError> {
    use goblins_core::{agents::AgentError, harness::HarnessError};
    match (
        error.downcast_ref::<EnvironmentError>(),
        error.downcast_ref::<AgentError>(),
        error.downcast_ref::<HarnessError>(),
    ) {
        (Some(error), _, _)
        | (_, Some(AgentError::Environment(error)), _)
        | (_, _, Some(HarnessError::Environment(error))) => Some(error),
        _ => None,
    }
}

fn is_state_conflict(error: &anyhow::Error) -> bool {
    use goblins_core::{away::AwayError, harness::HarnessError, state::StateError};
    matches!(
        error.downcast_ref::<StateError>(),
        Some(StateError::Conflict(_))
    ) || matches!(
        error.downcast_ref::<HarnessError>(),
        Some(HarnessError::State(StateError::Conflict(_)))
    ) || matches!(
        error.downcast_ref::<AwayError>(),
        Some(AwayError::State(StateError::Conflict(_)))
    )
}

fn environment_status(error: &EnvironmentError) -> StatusCode {
    match error {
        EnvironmentError::Invalid(_) | EnvironmentError::Secrets(SecretError::Invalid(_)) => {
            StatusCode::BAD_REQUEST
        }
        EnvironmentError::NotFound(_) => StatusCode::NOT_FOUND,
        EnvironmentError::Secrets(SecretError::Locked) => StatusCode::LOCKED,
        EnvironmentError::Secrets(SecretError::KeyringNotUsedOnWindows) => StatusCode::CONFLICT,
        EnvironmentError::Secrets(SecretError::Missing(_)) => StatusCode::CONFLICT,
        EnvironmentError::Secrets(SecretError::Unreachable(_)) => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if let Some(error) = environment_error(&self.0) {
            let mut body = json!({"error": error.to_string()});
            if matches!(error, EnvironmentError::Secrets(SecretError::Locked)) {
                body["keyring"] = json!(KeyringState::Locked);
            }
            return (environment_status(error), Json(body)).into_response();
        }
        let status = if self.0.is::<goblins_core::gates::OperationNotFound>() {
            StatusCode::NOT_FOUND
        } else if self.0.is::<goblins_core::attachments::AttachmentTooLarge>() {
            StatusCode::PAYLOAD_TOO_LARGE
        } else if matches!(
            self.0.downcast_ref::<goblins_core::state::StateError>(),
            Some(goblins_core::state::StateError::Forbidden(_))
        ) {
            StatusCode::FORBIDDEN
        } else if is_state_conflict(&self.0)
            || self.0.is::<goblins_core::gates::CriticalMergeRefused>()
            || self.0.is::<goblins_core::tasks::LandingRefused>()
            || self.0.is::<goblins_core::projects::IgnoredFilesKept>()
            || self.0.is::<goblins_core::gates::MergeHeld>()
        {
            StatusCode::CONFLICT
        } else if let Some(error) = self.0.downcast_ref::<goblins_core::away::AwayError>() {
            use goblins_core::{away::AwayError, state::StateError};
            match error {
                AwayError::Refused(_) => StatusCode::CONFLICT,
                AwayError::Invalid(_) | AwayError::State(StateError::InvalidInput(_)) => {
                    StatusCode::BAD_REQUEST
                }
                AwayError::NotFound(_) => StatusCode::NOT_FOUND,
                AwayError::State(_) => StatusCode::INTERNAL_SERVER_ERROR,
            }
        } else if let Some(error) = self.0.downcast_ref::<WorkflowError>() {
            match error {
                WorkflowError::Invalid(_) => StatusCode::BAD_REQUEST,
                WorkflowError::Conflict(_) => StatusCode::CONFLICT,
                WorkflowError::NotFound(_) => StatusCode::NOT_FOUND,
                WorkflowError::Session(error) => session_error_status(error),
                WorkflowError::State(_) => StatusCode::INTERNAL_SERVER_ERROR,
            }
        } else if let Some(error) = self
            .0
            .downcast_ref::<goblins_core::integrations::IntegrationError>()
        {
            use goblins_core::integrations::IntegrationError;
            match error {
                IntegrationError::Conflict => StatusCode::CONFLICT,
                IntegrationError::NotFound(_) => StatusCode::NOT_FOUND,
                IntegrationError::NoEligibleHarness => StatusCode::UNPROCESSABLE_ENTITY,
                IntegrationError::Invalid(_) | IntegrationError::Json(_) => StatusCode::BAD_REQUEST,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            }
        } else if let Some(error) = self.0.downcast_ref::<goblins_core::agents::AgentError>() {
            use goblins_core::agents::AgentError;
            match error {
                AgentError::Invalid(_) => StatusCode::BAD_REQUEST,
                AgentError::NotFound(_) => StatusCode::NOT_FOUND,
                AgentError::Conflict(_) => StatusCode::CONFLICT,
                AgentError::Unsupported(_) => StatusCode::UNPROCESSABLE_ENTITY,
                AgentError::Install(_) => StatusCode::BAD_GATEWAY,
                AgentError::Session(error) => session_error_status(error),
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            }
        } else if let Some(error) = self
            .0
            .downcast_ref::<goblins_core::owner_cards::CardError>()
        {
            use goblins_core::owner_cards::CardError;
            match error {
                CardError::Invalid(_) => StatusCode::BAD_REQUEST,
                CardError::NotFound(_) => StatusCode::NOT_FOUND,
                CardError::Conflict(_) => StatusCode::CONFLICT,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            }
        } else if let Some(error) = self.0.downcast_ref::<goblins_core::harness::HarnessError>() {
            use goblins_core::{harness::HarnessError, state::StateError};
            match error {
                HarnessError::Invalid(_) | HarnessError::State(StateError::InvalidInput(_)) => {
                    StatusCode::BAD_REQUEST
                }
                HarnessError::Conflict(_) | HarnessError::AccountsHeld(_) => StatusCode::CONFLICT,
                HarnessError::Forbidden(_) => StatusCode::FORBIDDEN,
                HarnessError::NotFound(_) => StatusCode::NOT_FOUND,
                HarnessError::Session(error) => session_error_status(error),
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            }
        } else {
            self.0
                .downcast_ref::<SessionError>()
                .map(session_error_status)
                .unwrap_or(StatusCode::BAD_REQUEST)
        };
        (status, Json(json!({"error":self.0.to_string()}))).into_response()
    }
}

fn session_error_status(error: &SessionError) -> StatusCode {
    match error {
        SessionError::Invalid(_) => StatusCode::BAD_REQUEST,
        SessionError::NotFound(_) => StatusCode::NOT_FOUND,
        SessionError::Stopping | SessionError::Conflict(_) | SessionError::Uncertain(_) => {
            StatusCode::CONFLICT
        }
        SessionError::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}
