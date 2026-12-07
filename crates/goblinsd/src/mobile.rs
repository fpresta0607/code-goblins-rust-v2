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
use goblins_core::{mobile::Device, questions::Answer};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::Arc};

const COOKIE: &str = "__Host-goblins-mobile";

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
        .route("/api/logout", post(logout))
        .route(
            "/api/projects/{project}/questions/{id}/answer",
            post(answer),
        )
        .layer(DefaultBodyLimit::max(16 * 1024))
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
