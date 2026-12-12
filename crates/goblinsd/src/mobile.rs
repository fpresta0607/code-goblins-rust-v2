use crate::{application::Application, control::Control};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::{
    harness::{ChatRecord, HarnessError, QueueAction, SandboxMode, TurnRequest},
    mobile::Device,
    questions::Response as QuestionResponse,
    session::SessionError,
};
use serde::Deserialize;
use serde_json::{Value, json};

const COOKIE: &str = "__Host-goblins-mobile";
const MAX_MOBILE_MESSAGE_BYTES: usize = 32 * 1024;

pub fn routes() -> Router<Control> {
    Router::new()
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
async fn device(app: &Application, headers: &HeaderMap) -> std::result::Result<Device, Response> {
    let token = token(headers).ok_or_else(unauthenticated)?;
    app.mobile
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
async fn pair(State(c): State<Control>, Json(request): Json<Redeem>) -> Response {
    match c.app.mobile.redeem(request.code).await {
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
async fn status(State(c): State<Control>, headers: HeaderMap) -> Response {
    let device = match device(&c.app, &headers).await {
        Ok(device) => device,
        Err(response) => return response,
    };
    // Explicit projections avoid exposing local paths, account profiles,
    // task prompts, command output, repository contents or bridge descriptors.
    let projects = match c.app.projects.list().await {
        Ok(projects) => projects
            .into_iter()
            .filter(|p| device.permits(&p.id))
            .map(|p| json!({"id":p.id,"name":p.name}))
            .collect::<Vec<_>>(),
        Err(_) => return internal(),
    };
    let active = |id: &str| projects.iter().any(|p| p["id"].as_str() == Some(id));
    let tasks = match c.app.tasks.phone_tasks().await {
        Ok(tasks) => tasks.into_iter().filter(|t| active(&t.project_id)).map(|t| json!({"id":t.id,"project_id":t.project_id,"title":t.title,"state":t.state,"updated_at_ms":t.updated_at_ms})).collect::<Vec<_>>(),
        Err(_) => return internal(),
    };
    let client = goblins_core::decided_by::Client::Phone {
        device_id: device.id.clone(),
    };
    let questions = match c.app.questions.cards_for(&client).await {
        Ok(cards) => cards
            .into_iter()
            .filter(|c| active(&c.question.project_id))
            .map(|mut card| {
                card.chat_id = None;
                card.can_attach = false;
                card
            })
            .collect::<Vec<_>>(),
        Err(_) => return internal(),
    };
    Json(json!({"device":device,"projects":projects,"tasks":tasks,"questions":questions}))
        .into_response()
}
// A project grant alone cannot reveal a portfolio coordinator's conversation.
// Existing devices remain limited to the original task/decision projection.
async fn authorized_ceo(
    app: &Application,
    headers: &HeaderMap,
) -> std::result::Result<ChatRecord, Response> {
    let device = device(app, headers).await?;
    let forbidden = || error(StatusCode::FORBIDDEN, "explicit CEO access is required");
    if !device.portfolio_ceo {
        return Err(forbidden());
    }
    let binding = app
        .portfolio
        .ceo()
        .await
        .map_err(|_| internal())?
        .ok_or_else(forbidden)?;
    if !device.permits(&binding.project_id) {
        return Err(forbidden());
    }
    let project = app
        .projects
        .get(&binding.project_id)
        .await
        .map_err(|_| forbidden())?;
    let chat = app
        .chats
        .status(&binding.chat_id)
        .await
        .map_err(|_| internal())?;
    if chat.sandbox == SandboxMode::OutsideSandbox || chat.cwd != project.cwd {
        return Err(forbidden());
    }
    Ok(chat)
}

async fn ceo_status(State(c): State<Control>, headers: HeaderMap) -> Response {
    let chat = match authorized_ceo(&c.app, &headers).await {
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
    State(c): State<Control>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let chat = match authorized_ceo(&c.app, &headers).await {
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
        let rows = match c.app.chats.events(&chat.id, &id, cursor, 500).await {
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
    if let Err(response) = authorized_ceo(&c.app, &headers).await {
        return response;
    }
    Json(json!({"text":text,"truncated":truncated,"cursor":cursor})).into_response()
}

async fn ceo_turn(
    State(c): State<Control>,
    headers: HeaderMap,
    Json(request): Json<TurnRequest>,
) -> Response {
    let chat = match authorized_ceo(&c.app, &headers).await {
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
    match c.app.chats.turn(&chat.id, request).await {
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
    State(c): State<Control>,
    headers: HeaderMap,
    Json(request): Json<TurnRequest>,
) -> Response {
    let chat = match authorized_ceo(&c.app, &headers).await {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    if request.text.len() > MAX_MOBILE_MESSAGE_BYTES || !request.id.starts_with("mobile-") {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid mobile turn identity or message size",
        );
    }
    match c.app.chats.enqueue(&chat.id, request).await {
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
    State(c): State<Control>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(action): Json<QueueAction>,
) -> Response {
    let chat = match authorized_ceo(&c.app, &headers).await {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    if matches!(&action, QueueAction::Edit { text, .. } if text.len() > MAX_MOBILE_MESSAGE_BYTES) {
        return error(
            StatusCode::BAD_REQUEST,
            "message is too large to edit on mobile",
        );
    }
    match c.app.chats.queue_action(&chat.id, &id, action).await {
        Ok(message) => Json(json!({
            "id": message.id, "state": message.state, "revision": message.revision
        }))
        .into_response(),
        Err(error) => queue_error(error),
    }
}

async fn ceo_steer(
    State(c): State<Control>,
    headers: HeaderMap,
    Path(turn): Path<String>,
    Json(request): Json<TurnRequest>,
) -> Response {
    let chat = match authorized_ceo(&c.app, &headers).await {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    if request.text.len() > MAX_MOBILE_MESSAGE_BYTES || !request.id.starts_with("mobile-") {
        return error(
            StatusCode::BAD_REQUEST,
            "invalid mobile steering identity or message size",
        );
    }
    match c.app.chats.steer(&chat.id, &turn, request).await {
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
        HarnessError::Session(SessionError::Stopping) => {
            error(StatusCode::CONFLICT, "engine is stopping")
        }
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
    State(c): State<Control>,
    headers: HeaderMap,
    Path((project, id)): Path<(String, String)>,
    Json(answer): Json<QuestionResponse>,
) -> Response {
    let device = match device(&c.app, &headers).await {
        Ok(device) => device,
        Err(response) => return response,
    };
    if !device.permits(&project) {
        return error(
            StatusCode::FORBIDDEN,
            "project is not granted to this device",
        );
    }
    match c.app.projects.list().await {
        Ok(projects) if projects.iter().any(|p| p.id == project) => {}
        Ok(_) => return error(StatusCode::FORBIDDEN, "project is no longer active"),
        Err(_) => return internal(),
    }
    let client = goblins_core::decided_by::Client::Phone {
        device_id: device.id.clone(),
    };
    let QuestionResponse::Plain(answer) = answer else {
        return error(
            StatusCode::FORBIDDEN,
            "this device can only answer a question",
        );
    };
    match c.app.questions.answer(project, id, answer, client).await {
        Ok(_) => Json(json!({"recorded":true})).into_response(),
        Err(goblins_core::state::StateError::Forbidden(message)) => {
            error(StatusCode::FORBIDDEN, &message)
        }
        Err(_) => error(
            StatusCode::CONFLICT,
            "decision rejected; refresh the current card",
        ),
    }
}
async fn logout(State(c): State<Control>, headers: HeaderMap) -> Response {
    // A successful logout revokes the persistent server credential as well as
    // removing the cookie. A failed revocation does not claim success.
    if let Some(token) = token(&headers) {
        match c.app.mobile.authenticate(token).await {
            Ok(Some(device)) => {
                if c.app.mobile.revoke(device.id).await.is_err() {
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
