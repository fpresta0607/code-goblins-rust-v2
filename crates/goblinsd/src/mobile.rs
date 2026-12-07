//! Optional separate loopback listener for an operator-managed HTTPS reverse
//! proxy. Never proxy the main controller. No forwarded headers are trusted.
use crate::application::Application;
use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::{
    harness::{ChatRecord, HarnessError, QueueAction, TurnRequest},
    mobile::Device,
    questions::Answer,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc};

const COOKIE: &str = "__Host-goblins-mobile";
const MAX_MOBILE_MESSAGE_BYTES: usize = 32 * 1024;

#[derive(Clone)]
pub struct Gateway {
    app: Arc<Application>,
    origin: String,
    host: String,
}

pub fn validate_config(address: SocketAddr, origin: &str) -> Result<String> {
    ensure!(
        address.ip().is_loopback(),
        "mobile gateway must bind to loopback behind an HTTPS proxy"
    );
    let url = url::Url::parse(origin).context("invalid mobile HTTPS origin")?;
    ensure!(
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none(),
        "mobile origin must be an HTTPS origin without credentials, path, query, or fragment"
    );
    Ok(url.origin().ascii_serialization())
}

pub fn router(app: Arc<Application>, origin: String) -> Result<Router> {
    let host = origin
        .strip_prefix("https://")
        .context("invalid mobile origin")?
        .to_owned();
    let state = Gateway { app, origin, host };
    Ok(Router::new()
        .route(
            "/",
            get(|| async {
                asset(
                    "text/html; charset=utf-8",
                    include_str!("mobile_assets/index.html"),
                )
            }),
        )
        .route(
            "/app.js",
            get(|| async {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("mobile_assets/app.js"),
                )
            }),
        )
        .route(
            "/app.css",
            get(|| async {
                asset(
                    "text/css; charset=utf-8",
                    include_str!("mobile_assets/app.css"),
                )
            }),
        )
        .route(
            "/sw.js",
            get(|| async {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("mobile_assets/sw.js"),
                )
            }),
        )
        .route(
            "/manifest.webmanifest",
            get(|| async {
                asset(
                    "application/manifest+json",
                    include_str!("mobile_assets/manifest.webmanifest"),
                )
            }),
        )
        .route(
            "/icon.png",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "image/png")],
                    include_bytes!("../../../apps/web/src/assets/goblin-app.png").as_slice(),
                )
                    .into_response()
            }),
        )
        .route("/api/pair", post(pair))
        .route("/api/status", get(status))
        .route("/api/ceo", get(ceo_status))
        .route("/api/ceo/turns", post(ceo_turn))
        .route("/api/ceo/queue", post(ceo_enqueue))
        .route("/api/ceo/queue/{id}", post(ceo_queue_action))
        .route("/api/ceo/turns/{id}/messages", get(ceo_messages))
        .route("/api/ceo/turns/{id}/steer", post(ceo_steer))
        .route("/api/logout", post(logout))
        .route(
            "/api/projects/{project}/questions/{id}/answer",
            post(answer),
        )
        .layer(DefaultBodyLimit::max(128 * 1024))
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state))
}

fn asset(mime: &'static str, body: &'static str) -> Response {
    ([(header::CONTENT_TYPE, mime)], body).into_response()
}
fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error":message}))).into_response()
}
fn internal() -> Response {
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "mobile request could not be completed",
    )
}
fn unauthenticated() -> Response {
    error(
        StatusCode::UNAUTHORIZED,
        "device is unpaired, expired or revoked",
    )
}

async fn guard(State(state): State<Gateway>, request: Request, next: Next) -> Response {
    let mut response = if !allowed(&state, &request) {
        error(StatusCode::FORBIDDEN, "unexpected mobile Host or Origin")
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; worker-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; form-action 'self'"));
    response
}
fn allowed(state: &Gateway, request: &Request) -> bool {
    let value = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok());
    if value("host") != Some(state.host.as_str()) || value("sec-fetch-site") == Some("cross-site") {
        return false;
    }
    let origin = value("origin");
    if origin.is_some_and(|v| v != state.origin.as_str()) {
        return false;
    }
    let read = request.method() == Method::GET || request.method() == Method::HEAD;
    read || origin == Some(state.origin.as_str())
}
fn token(headers: &HeaderMap) -> Option<String> {
    let cookies = headers.get_all(header::COOKIE);
    let mut matches = cookies
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|v| v.trim().split_once('='))
        .filter(|(name, _)| *name == COOKIE)
        .map(|(_, value)| value.to_owned());
    let result = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    Some(result)
}
async fn device(state: &Gateway, headers: &HeaderMap) -> std::result::Result<Device, Response> {
    let token = token(headers).ok_or_else(unauthenticated)?;
    state
        .app
        .mobile
        .authenticate(token)
        .await
        .map_err(|_| internal())?
        .ok_or_else(unauthenticated)
}
fn cookie(token: &str, age: u32) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{COOKIE}={token}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age={age}"
    ))
    .expect("generated cookie is ASCII")
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Redeem {
    code: String,
}
async fn pair(State(state): State<Gateway>, Json(request): Json<Redeem>) -> Response {
    match state.app.mobile.redeem(request.code).await {
        Ok(Some((device, token))) => {
            let mut response = Json(json!({"device":device})).into_response();
            response
                .headers_mut()
                .insert(header::SET_COOKIE, cookie(&token, 30 * 24 * 60 * 60));
            response
        }
        Ok(None) => error(
            StatusCode::UNAUTHORIZED,
            "pairing code invalid, expired or already used",
        ),
        Err(_) => internal(),
    }
}
async fn status(State(state): State<Gateway>, headers: HeaderMap) -> Response {
    let device = match device(&state, &headers).await {
        Ok(device) => device,
        Err(response) => return response,
    };
    // Explicit projections avoid exposing local paths, account profiles,
    // task prompts, command output, repository contents or bridge descriptors.
    let projects = match state.app.projects.list().await {
        Ok(projects) => projects
            .into_iter()
            .filter(|p| device.permits(&p.id))
            .map(|p| json!({"id":p.id,"name":p.name}))
            .collect::<Vec<_>>(),
        Err(_) => return internal(),
    };
    let active = |id: &str| projects.iter().any(|p| p["id"].as_str() == Some(id));
    let tasks = match state.app.tasks.list().await {
        Ok(tasks) => tasks.into_iter().filter(|t| active(&t.project_id)).map(|t| json!({"id":t.id,"project_id":t.project_id,"title":t.title,"state":t.state,"updated_at_ms":t.updated_at_ms})).collect::<Vec<_>>(),
        Err(_) => return internal(),
    };
    let questions = match state.app.questions.cards().await {
        Ok(cards) => cards
            .into_iter()
            .filter(|c| active(&c.question.project_id))
            .collect::<Vec<_>>(),
        Err(_) => return internal(),
    };
    Json(json!({"device":device,"projects":projects,"tasks":tasks,"questions":questions}))
        .into_response()
}
// A project grant alone cannot reveal a portfolio coordinator's conversation.
// Existing devices remain limited to the original task/decision projection.
async fn authorized_ceo(
    state: &Gateway,
    headers: &HeaderMap,
) -> std::result::Result<ChatRecord, Response> {
    let device = device(state, headers).await?;
    let forbidden = || error(StatusCode::FORBIDDEN, "explicit CEO access is required");
    if !device.portfolio_ceo {
        return Err(forbidden());
    }
    let binding = state
        .app
        .portfolio
        .ceo()
        .await
        .map_err(|_| internal())?
        .ok_or_else(forbidden)?;
    if !device.permits(&binding.project_id) {
        return Err(forbidden());
    }
    let project = state
        .app
        .projects
        .get(&binding.project_id)
        .await
        .map_err(|_| forbidden())?;
    let chat = state
        .app
        .chats
        .status(&binding.chat_id)
        .await
        .map_err(|_| internal())?;
    if chat.cwd != project.cwd {
        return Err(forbidden());
    }
    Ok(chat)
}

async fn ceo_status(State(state): State<Gateway>, headers: HeaderMap) -> Response {
    let chat = match authorized_ceo(&state, &headers).await {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let turns: Vec<_> = chat
        .turns
        .iter()
        .rev()
        .take(20)
        .map(|turn| {
            json!({
                "id":turn.id,
                "state":turn.state,
                "text":turn.text.chars().take(8192).collect::<String>(),
                "updated_at_ms":turn.updated_at_ms,
            })
        })
        .collect();
    let queue: Vec<_> = chat
        .message_queue
        .iter()
        .map(|message| {
            let editable = message.text.len() <= MAX_MOBILE_MESSAGE_BYTES
                && message.text.encode_utf16().count() <= 8192;
            json!({
                "id": message.id,
                "text": message.text.chars().take(8192).collect::<String>(),
                "editable": editable,
                "revision": message.revision,
                "priority": message.priority,
                "blocked_reason": message.blocked_reason,
            })
        })
        .collect();
    Json(json!({"chat_id":chat.id,"turns":turns,"queue":queue,"live_steering":chat.live_steering,"truncated":chat.turns.len()>20}))
        .into_response()
}

async fn ceo_messages(
    State(state): State<Gateway>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let chat = match authorized_ceo(&state, &headers).await {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    if !chat.turns.iter().rev().take(20).any(|turn| turn.id == id) {
        return error(
            StatusCode::NOT_FOUND,
            "turn is not in the recent CEO conversation",
        );
    }
    let mut text = String::new();
    let mut cursor = 0;
    let mut truncated = false;
    // Bounded replay of normalized public text; never return the raw journal.
    for page in 0..8 {
        let rows = match state.app.chats.events(&chat.id, &id, cursor, 500).await {
            Ok(rows) => rows,
            Err(_) => return internal(),
        };
        for event in &rows {
            cursor = event.seq;
            if let Some(value) = &event.text {
                if event.kind == "message" {
                    text.clear();
                    truncated = false;
                }
                if matches!(event.kind.as_str(), "message" | "text_delta") {
                    for c in value.chars() {
                        if text.len() + c.len_utf8() > 128 * 1024 {
                            truncated = true;
                            break;
                        }
                        text.push(c);
                    }
                }
            }
        }
        if rows.len() < 500 {
            break;
        }
        if page == 7 {
            truncated = true;
        }
    }
    // Recheck revocation before returning private conversation data.
    if let Err(response) = authorized_ceo(&state, &headers).await {
        return response;
    }
    Json(json!({"text":text,"truncated":truncated,"cursor":cursor})).into_response()
}

async fn ceo_turn(
    State(state): State<Gateway>,
    headers: HeaderMap,
    Json(request): Json<TurnRequest>,
) -> Response {
    let chat = match authorized_ceo(&state, &headers).await {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    if request.text.len() > MAX_MOBILE_MESSAGE_BYTES || !request.id.starts_with("mobile-") {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid mobile turn identity or message size",
        );
    }
    // ChatService owns durable idempotency, admission and conflict detection.
    // The remote device does not acquire arbitrary tool or delivery authority.
    match state.app.chats.turn(&chat.id, request).await {
        Ok(turn) => (
            StatusCode::ACCEPTED,
            Json(json!({"id":turn.id,"state":turn.state})),
        )
            .into_response(),
        Err(_) => error(
            StatusCode::CONFLICT,
            "message not accepted; reconcile the CEO conversation before retrying",
        ),
    }
}

async fn ceo_enqueue(
    State(state): State<Gateway>,
    headers: HeaderMap,
    Json(request): Json<TurnRequest>,
) -> Response {
    let chat = match authorized_ceo(&state, &headers).await {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    if request.text.len() > MAX_MOBILE_MESSAGE_BYTES || !request.id.starts_with("mobile-") {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid mobile turn identity or message size",
        );
    }
    match state.app.chats.enqueue(&chat.id, request).await {
        Ok(message) => (
            StatusCode::ACCEPTED,
            Json(json!({
                "id": message.id, "state": message.state, "revision": message.revision
            })),
        )
            .into_response(),
        Err(error) => queue_error(error),
    }
}

async fn ceo_queue_action(
    State(state): State<Gateway>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(action): Json<QueueAction>,
) -> Response {
    let chat = match authorized_ceo(&state, &headers).await {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    if matches!(&action, QueueAction::Edit { text, .. } if text.len() > MAX_MOBILE_MESSAGE_BYTES) {
        return error(
            StatusCode::BAD_REQUEST,
            "message is too large to edit on mobile",
        );
    }
    match state.app.chats.queue_action(&chat.id, &id, action).await {
        Ok(message) => Json(json!({
            "id": message.id, "state": message.state, "revision": message.revision
        }))
        .into_response(),
        Err(error) => queue_error(error),
    }
}

async fn ceo_steer(
    State(state): State<Gateway>,
    headers: HeaderMap,
    Path(turn): Path<String>,
    Json(request): Json<TurnRequest>,
) -> Response {
    let chat = match authorized_ceo(&state, &headers).await {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    if request.text.len() > MAX_MOBILE_MESSAGE_BYTES || !request.id.starts_with("mobile-") {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid mobile steering identity or message size",
        );
    }
    match state.app.chats.steer(&chat.id, &turn, request).await {
        Ok(record) => (StatusCode::ACCEPTED, Json(record)).into_response(),
        Err(HarnessError::Conflict(_)) => error(
            StatusCode::CONFLICT,
            "the agent is no longer accepting live steering for this turn",
        ),
        Err(HarnessError::Invalid(_)) => error(
            StatusCode::BAD_REQUEST,
            "live steering is unavailable for this conversation",
        ),
        Err(HarnessError::NotFound(_)) => {
            error(StatusCode::NOT_FOUND, "CEO turn is no longer available")
        }
        Err(_) => internal(),
    }
}

fn queue_error(cause: HarnessError) -> Response {
    match cause {
        HarnessError::NotFound(_) => error(
            StatusCode::NOT_FOUND,
            "queued message is no longer available",
        ),
        HarnessError::Invalid(_) => {
            error(StatusCode::BAD_REQUEST, "invalid message or queue is full")
        }
        HarnessError::Conflict(_) => error(
            StatusCode::CONFLICT,
            "queued message changed; refresh before trying again",
        ),
        _ => internal(),
    }
}

async fn answer(
    State(state): State<Gateway>,
    headers: HeaderMap,
    Path((project, id)): Path<(String, String)>,
    Json(answer): Json<Answer>,
) -> Response {
    let device = match device(&state, &headers).await {
        Ok(device) => device,
        Err(response) => return response,
    };
    if !device.permits(&project) {
        return error(
            StatusCode::FORBIDDEN,
            "project is not granted to this device",
        );
    }
    match state.app.projects.list().await {
        Ok(projects) if projects.iter().any(|p| p.id == project) => {}
        Ok(_) => return error(StatusCode::FORBIDDEN, "project is no longer active"),
        Err(_) => return internal(),
    }
    match state.app.questions.answer(project, id, answer).await {
        Ok(()) => Json(json!({"recorded":true})).into_response(),
        Err(_) => error(
            StatusCode::CONFLICT,
            "decision rejected; refresh the current card",
        ),
    }
}
async fn logout(State(state): State<Gateway>, headers: HeaderMap) -> Response {
    // A successful logout revokes the persistent server credential as well as
    // removing the cookie. A failed revocation does not claim success.
    if let Some(token) = token(&headers) {
        match state.app.mobile.authenticate(token).await {
            Ok(Some(device)) => {
                if state.app.mobile.revoke(device.id).await.is_err() {
                    return internal();
                }
            }
            Ok(None) => {}
            Err(_) => return internal(),
        }
    }
    let mut response = Json(Value::Bool(true)).into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, cookie("", 0));
    response
}
