use crate::{
    control::Control,
    phone_limit::{PAIRING_REQUESTS_PER_MINUTE, RequestBudget, UNPAIRED_REQUESTS_PER_MINUTE},
};
use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, MatchedPath, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::StreamExt;
use goblins_core::{
    decided_by::Client,
    phone::PhoneSettings,
    phone_devices::{Pairing, PhoneDevice, is_secret},
    state::SystemClock,
};
use serde::Deserialize;
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

const DEVICE_COOKIE: &str = "__Host-goblins-device";
const DEVICE_KEY_HEADER: &str = "x-goblins-device";
const DEVICE_COOKIE_MAX_AGE_SECONDS: u32 = 30 * 24 * 60 * 60;
const EVENT_STREAM: &str = "text/event-stream";
const FUNNEL_MARKER: &str = "tailscale-funnel-request";
const PAIRING_PATH: &str = "/v2/device/pair";

#[derive(Clone)]
pub struct PhoneCaller(pub PhoneDevice);

#[derive(Clone)]
pub struct ArrivedOnPhone(pub CancellationToken);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Open,
    Ticket,
    Phone,
    Denied,
}

pub const OWNER_ROUTES: &[(&str, &str, Reach)] = &[
    ("GET", "/v2/health", Reach::Open),
    ("GET", "/v2/resources", Reach::Phone),
    ("GET", "/v2/workflows", Reach::Phone),
    ("POST", "/v2/workflows", Reach::Phone),
    ("GET", "/v2/workflows/{id}", Reach::Phone),
    ("POST", "/v2/workflows/{id}/cancel", Reach::Phone),
    (
        "POST",
        "/v2/workflows/{id}/nodes/{node}/approve",
        Reach::Phone,
    ),
    ("GET", "/v2/sessions", Reach::Phone),
    ("POST", "/v2/sessions", Reach::Phone),
    ("GET", "/v2/sessions/{id}", Reach::Phone),
    ("GET", "/v2/sessions/{id}/read", Reach::Phone),
    ("POST", "/v2/sessions/{id}/send", Reach::Phone),
    ("POST", "/v2/sessions/{id}/interrupt", Reach::Phone),
    ("POST", "/v2/sessions/{id}/kill", Reach::Phone),
    (
        "POST",
        "/v2/sessions/{id}/operations/{operation}/acknowledge",
        Reach::Phone,
    ),
    ("GET", "/v2/sessions/{id}/events/stream", Reach::Phone),
    ("POST", "/v2/sessions/{id}/terminal/ticket", Reach::Phone),
    ("GET", "/v2/sessions/{id}/terminal/ws", Reach::Ticket),
    ("GET", "/v2/doctor", Reach::Phone),
    ("GET", "/v2/projects/{id}/speech", Reach::Phone),
    ("POST", "/v2/projects/{id}/speech", Reach::Phone),
    (
        "POST",
        "/v2/projects/{id}/speech/{entry}/delete",
        Reach::Phone,
    ),
    ("GET", "/v2/acp/registry", Reach::Phone),
    ("GET", "/v2/setup", Reach::Denied),
    ("POST", "/v2/setup/prepare", Reach::Denied),
    ("POST", "/v2/setup/parts", Reach::Denied),
    ("GET", "/v2/agents", Reach::Phone),
    ("GET", "/v2/agents/{id}", Reach::Phone),
    ("GET", "/v2/agents/{id}/models", Reach::Phone),
    ("POST", "/v2/agents/{id}/tool-pictures", Reach::Denied),
    ("POST", "/v2/agents/{id}/install", Reach::Denied),
    ("POST", "/v2/agents/{id}/probe", Reach::Denied),
    ("POST", "/v2/agents/{id}/update", Reach::Denied),
    ("POST", "/v2/agents/{id}/sign-in", Reach::Denied),
    ("GET", "/v2/agents/{id}/sign-in-link", Reach::Denied),
    ("GET", "/v2/updates", Reach::Phone),
    ("POST", "/v2/updates/apply", Reach::Denied),
    ("POST", "/v2/updates/{kind}/{id}/apply", Reach::Denied),
    ("POST", "/v2/updates/app/report", Reach::Denied),
    ("POST", "/v2/engine/stop-if-quiet", Reach::Denied),
    ("GET", "/v2/accounts", Reach::Denied),
    (
        "GET",
        "/v2/agents/{id}/accounts/{account}/models",
        Reach::Denied,
    ),
    ("GET", "/v2/usage", Reach::Phone),
    ("POST", "/v2/agents/{id}/defaults", Reach::Denied),
    ("GET", "/v2/tool-stores", Reach::Denied),
    ("POST", "/v2/tool-stores", Reach::Denied),
    ("POST", "/v2/tool-stores/remove", Reach::Denied),
    ("GET", "/v2/acp/permissions", Reach::Phone),
    (
        "POST",
        "/v2/chats/{id}/turns/{turn}/permissions/{request}",
        Reach::Phone,
    ),
    ("GET", "/v2/playbooks", Reach::Phone),
    ("GET", "/v2/portfolio/ceo", Reach::Phone),
    ("POST", "/v2/portfolio/ceo", Reach::Denied),
    ("POST", "/v2/portfolio/ceo/setup", Reach::Denied),
    ("POST", "/v2/portfolio/ceo/start", Reach::Phone),
    ("POST", "/v2/portfolio/ceo/successor", Reach::Denied),
    ("GET", "/v2/portfolio/proposals", Reach::Phone),
    ("GET", "/v2/portfolio/proposals/{id}", Reach::Phone),
    ("POST", "/v2/portfolio/proposals/{id}/approve", Reach::Phone),
    ("POST", "/v2/portfolio/proposals/{id}/decline", Reach::Phone),
    ("POST", "/v2/portfolio/proposals/{id}/revise", Reach::Denied),
    ("GET", "/v2/portfolio/plans", Reach::Phone),
    ("POST", "/v2/portfolio/plans", Reach::Phone),
    ("POST", "/v2/portfolio/plans/{id}/stop", Reach::Phone),
    ("POST", "/v2/portfolio/overlaps/{id}/decide", Reach::Phone),
    ("GET", "/v2/decision-model", Reach::Denied),
    ("POST", "/v2/decision-model", Reach::Denied),
    ("POST", "/v2/decision-model/address/confirm", Reach::Denied),
    ("GET", "/v2/decision-model/cards", Reach::Denied),
    ("POST", "/v2/decision-model/cards/{id}/apply", Reach::Denied),
    (
        "POST",
        "/v2/decision-model/cards/{id}/decline",
        Reach::Denied,
    ),
    ("POST", "/v2/decision-model/ceiling", Reach::Denied),
    ("GET", "/v2/decision-model/decisions", Reach::Denied),
    ("POST", "/v2/decision-model/projects", Reach::Denied),
    ("POST", "/v2/decision-model/score", Reach::Denied),
    ("POST", "/v2/decision-model/v1-import", Reach::Denied),
    ("POST", "/v2/workers/enrollments", Reach::Denied),
    ("POST", "/v2/workers/{id}/revoke", Reach::Denied),
    ("GET", "/v2/mobile/devices", Reach::Denied),
    ("POST", "/v2/mobile/pairing", Reach::Denied),
    ("POST", "/v2/mobile/pairing/ceo", Reach::Denied),
    ("POST", "/v2/mobile/devices/{id}/revoke", Reach::Denied),
    ("GET", "/v2/orchestration/current", Reach::Phone),
    ("GET", "/v2/orchestration/history", Reach::Phone),
    ("GET", "/v2/orchestration/stream", Reach::Phone),
    ("GET", "/v2/orchestration/diagnostics", Reach::Phone),
    ("GET", "/v2/questions", Reach::Phone),
    ("POST", "/v2/questions", Reach::Phone),
    (
        "POST",
        "/v2/projects/{project}/questions/{id}/answer",
        Reach::Phone,
    ),
    ("GET", "/v2/tasks", Reach::Phone),
    ("POST", "/v2/tasks", Reach::Phone),
    ("GET", "/v2/projects/{id}/task-skills", Reach::Phone),
    ("GET", "/v2/tasks/{id}", Reach::Phone),
    ("GET", "/v2/tasks/{id}/checks", Reach::Phone),
    ("GET", "/v2/tasks/{id}/edits", Reach::Phone),
    ("GET", "/v2/tasks/{id}/context", Reach::Denied),
    ("GET", "/v2/tasks/{id}/route", Reach::Denied),
    ("GET", "/v2/projects/{id}/rules", Reach::Phone),
    ("POST", "/v2/projects/{id}/rules/decisions", Reach::Phone),
    ("POST", "/v2/tasks/{id}/cancel", Reach::Phone),
    ("POST", "/v2/tasks/{id}/resume", Reach::Phone),
    ("POST", "/v2/tasks/{id}/cleanup", Reach::Denied),
    ("POST", "/v2/tasks/{id}/land", Reach::Phone),
    ("GET", "/v2/git/pull-requests", Reach::Phone),
    (
        "GET",
        "/v2/git/pull-requests/{project}/{number}",
        Reach::Phone,
    ),
    ("GET", "/v2/git/issues", Reach::Phone),
    ("POST", "/v2/git/refresh", Reach::Denied),
    ("GET", "/v2/merge-train", Reach::Phone),
    ("GET", "/v2/merge-train/{id}", Reach::Phone),
    ("POST", "/v2/merge-train/{id}/remove", Reach::Phone),
    ("POST", "/v2/projects/{id}/merge-train/hold", Reach::Denied),
    (
        "POST",
        "/v2/projects/{id}/merge-train/release",
        Reach::Denied,
    ),
    ("GET", "/v2/projects", Reach::Phone),
    ("POST", "/v2/projects", Reach::Denied),
    ("GET", "/v2/project-folders", Reach::Denied),
    ("GET", "/v2/project-folders/contents", Reach::Denied),
    ("POST", "/v2/project-folders/default", Reach::Denied),
    ("POST", "/v2/project-folders/start", Reach::Denied),
    ("GET", "/v2/projects/{id}/quick-connect/ssh", Reach::Phone),
    ("POST", "/v2/projects/{id}/quick-connect/ssh", Reach::Denied),
    (
        "POST",
        "/v2/projects/{id}/quick-connect/ssh/{host}/open",
        Reach::Phone,
    ),
    (
        "POST",
        "/v2/projects/{id}/quick-connect/ssh/{host}/revoke",
        Reach::Denied,
    ),
    (
        "GET",
        "/v2/projects/{id}/quick-connect/workers",
        Reach::Phone,
    ),
    (
        "POST",
        "/v2/quick-connect/workers/{id}/revoke",
        Reach::Denied,
    ),
    ("GET", "/v2/projects/{id}/files", Reach::Phone),
    ("GET", "/v2/projects/{id}/file", Reach::Phone),
    ("POST", "/v2/projects/{id}/file", Reach::Denied),
    ("GET", "/v2/projects/{id}/history", Reach::Denied),
    ("GET", "/v2/projects/{id}/history/{commit}", Reach::Denied),
    (
        "GET",
        "/v2/projects/{id}/history/{commit}/file",
        Reach::Denied,
    ),
    (
        "GET",
        "/v2/git/pull-requests/{project}/{number}/file",
        Reach::Phone,
    ),
    ("GET", "/v2/projects/{id}/notes", Reach::Denied),
    ("POST", "/v2/projects/{id}/notes", Reach::Denied),
    ("GET", "/v2/projects/{id}/permissions", Reach::Denied),
    ("GET", "/v2/projects/{id}/image", Reach::Phone),
    ("GET", "/v2/projects/{id}/changes", Reach::Phone),
    ("GET", "/v2/projects/{id}/repository-index", Reach::Phone),
    ("POST", "/v2/projects/{id}/repository-index", Reach::Phone),
    (
        "POST",
        "/v2/projects/{id}/repository-index/semantic",
        Reach::Phone,
    ),
    (
        "POST",
        "/v2/projects/{id}/repository-index/clear",
        Reach::Denied,
    ),
    ("GET", "/v2/projects/{id}/context", Reach::Phone),
    ("POST", "/v2/projects/{id}/context", Reach::Phone),
    ("DELETE", "/v2/projects/{id}/context/{note}", Reach::Denied),
    ("GET", "/v2/projects/{id}/worktrees", Reach::Phone),
    ("POST", "/v2/projects/{id}/worktrees", Reach::Phone),
    (
        "POST",
        "/v2/projects/{id}/worktrees/{worktree}/remove",
        Reach::Denied,
    ),
    ("GET", "/v2/context/search", Reach::Phone),
    ("GET", "/v2/catalog", Reach::Phone),
    ("POST", "/v2/catalog", Reach::Denied),
    ("POST", "/v2/mcp/import", Reach::Denied),
    ("GET", "/v2/mcp/servers/{id}/oauth", Reach::Denied),
    ("POST", "/v2/mcp/servers/{id}/oauth/start", Reach::Denied),
    ("POST", "/v2/mcp/servers/{id}/oauth/sign-out", Reach::Denied),
    ("GET", "/v2/mcp/oauth/callback", Reach::Denied),
    ("POST", "/v2/route", Reach::Phone),
    ("GET", "/v2/dispatch/quotas", Reach::Phone),
    ("GET", "/v2/chats", Reach::Phone),
    ("POST", "/v2/chats", Reach::Phone),
    ("GET", "/v2/chats/{id}", Reach::Phone),
    ("POST", "/v2/chats/{id}/full-access", Reach::Denied),
    ("GET", "/v2/chats/{id}/attachments/{key}", Reach::Denied),
    ("POST", "/v2/chats/{id}/attachments/{key}", Reach::Denied),
    ("POST", "/v2/chats/{id}/turns", Reach::Phone),
    ("POST", "/v2/chats/{id}/queue", Reach::Phone),
    ("POST", "/v2/chats/{id}/queue/{message}", Reach::Phone),
    ("POST", "/v2/chats/{id}/takeover", Reach::Phone),
    ("GET", "/v2/chats/{id}/takeovers", Reach::Phone),
    (
        "POST",
        "/v2/chats/{id}/takeovers/{takeover}/cancel",
        Reach::Phone,
    ),
    ("GET", "/v2/chats/{id}/turns/{turn}/events", Reach::Phone),
    ("GET", "/v2/chats/{id}/turns/{turn}/agui", Reach::Phone),
    ("POST", "/v2/chats/{id}/turns/{turn}/steer", Reach::Phone),
    ("POST", "/v2/agui", Reach::Phone),
    ("POST", "/v2/chats/{id}/turns/{turn}/cancel", Reach::Phone),
    ("GET", "/v2/projects/{id}/gates", Reach::Phone),
    ("POST", "/v2/projects/{id}/gates", Reach::Phone),
    ("GET", "/v2/projects/{id}/gates/{gate}", Reach::Phone),
    (
        "POST",
        "/v2/projects/{id}/gates/{gate}/cancel",
        Reach::Phone,
    ),
    ("POST", "/v2/projects/{id}/commit", Reach::Phone),
    ("GET", "/v2/projects/{id}/commit/{operation}", Reach::Phone),
    ("POST", "/v2/projects/{id}/merge", Reach::Phone),
    ("GET", "/v2/projects/{id}/merge/{operation}", Reach::Phone),
    ("POST", "/v2/projects/{id}/ship", Reach::Phone),
    ("GET", "/v2/projects/{id}/ship/{operation}", Reach::Phone),
    ("GET", "/v2/mcp/operations", Reach::Phone),
    (
        "GET",
        "/v2/mcp/servers/{id}/operations/{operation}",
        Reach::Phone,
    ),
    ("GET", "/v2/mcp/servers/{id}/tools", Reach::Phone),
    ("POST", "/v2/mcp/servers/{id}/tools/{tool}", Reach::Phone),
    ("POST", "/v2/mcp/servers/{id}/disconnect", Reach::Phone),
    ("GET", "/v2/approvals", Reach::Phone),
    ("POST", "/v2/approvals/{id}/decide", Reach::Phone),
    ("POST", "/v2/browser/{id}/action", Reach::Phone),
    ("POST", "/v2/agent/tools/call", Reach::Denied),
    ("GET", "/v2/shows", Reach::Phone),
    ("GET", "/v2/shows/pictures/{sha256}", Reach::Phone),
    ("PUT", "/v2/shows/quiet", Reach::Phone),
    ("POST", "/v2/launch-code", Reach::Denied),
    ("POST", "/v2/launch", Reach::Denied),
    ("POST", "/v2/engine-proof", Reach::Denied),
    ("GET", "/v2/away", Reach::Phone),
    ("POST", "/v2/away/on", Reach::Phone),
    ("POST", "/v2/away/off", Reach::Phone),
    ("GET", "/v2/away/report", Reach::Phone),
    ("POST", "/v2/away/decisions/{seq}/change", Reach::Phone),
    ("GET", "/v2/cards", Reach::Phone),
    ("POST", "/v2/cards/{id}/allow", Reach::Denied),
    ("POST", "/v2/cards/{id}/withdraw", Reach::Denied),
    ("POST", "/v2/cards/{id}/decline", Reach::Denied),
    ("POST", "/v2/cards/{id}/answer", Reach::Denied),
    ("GET", "/v2/keys", Reach::Denied),
    ("POST", "/v2/keys/{provider}", Reach::Denied),
    ("POST", "/v2/keys/{provider}/remove", Reach::Denied),
    (
        "POST",
        "/v2/keys/{provider}/agents/{agent}/remove",
        Reach::Denied,
    ),
    ("POST", "/v2/secret-store", Reach::Denied),
    ("GET", "/v2/environment", Reach::Phone),
    ("POST", "/v2/environment/{name}", Reach::Denied),
    ("POST", "/v2/environment/{name}/remove", Reach::Denied),
    ("GET", "/v2/projects/{id}/environment", Reach::Phone),
    (
        "POST",
        "/v2/projects/{id}/environment/{name}",
        Reach::Denied,
    ),
    (
        "POST",
        "/v2/projects/{id}/environment/{name}/remove",
        Reach::Denied,
    ),
    ("GET", "/v2/browsers/sites", Reach::Phone),
    ("GET", "/v2/browsers/sites/pictures/{sha256}", Reach::Phone),
    ("POST", "/v2/browsers/{project_id}/ticket", Reach::Denied),
    ("GET", "/v2/browsers/{project_id}/ws", Reach::Denied),
    ("DELETE", "/v2/screens/{project_id}", Reach::Denied),
    ("POST", "/v2/screens/{project_id}/ticket", Reach::Denied),
    ("GET", "/v2/screens/{project_id}/ws", Reach::Denied),
    ("GET", "/v2/computer/{project_id}/actions", Reach::Denied),
    (
        "GET",
        "/v2/computer/{project_id}/pictures/{sha256}",
        Reach::Denied,
    ),
    ("GET", "/v2/storage", Reach::Denied),
    ("POST", "/v2/storage/limit", Reach::Denied),
    ("POST", "/v2/storage/clear", Reach::Denied),
    ("POST", "/v2/storage/archive/delete", Reach::Denied),
    ("GET", "/v2/storage/archive/{kind}", Reach::Denied),
    ("GET", "/v2/storage/archive/{kind}/{id}", Reach::Denied),
    ("GET", "/v2/storage/retention", Reach::Denied),
    ("POST", "/v2/storage/retention", Reach::Denied),
    ("GET", "/v2/ui-state", Reach::Denied),
    ("PUT", "/v2/ui-state", Reach::Denied),
    ("GET", "/v2/engine/work", Reach::Denied),
    ("POST", "/v2/engine/stop-when-quiet", Reach::Denied),
    ("POST", "/v2/storage/backup", Reach::Denied),
    ("GET", "/v2/storage/uninstall-plan", Reach::Denied),
    ("GET", "/v2/updates/preference", Reach::Phone),
    ("POST", "/v2/updates/preference", Reach::Denied),
    ("GET", "/v2/phone", Reach::Denied),
    ("POST", "/v2/phone/setup", Reach::Denied),
    ("POST", "/v2/phone/pairing", Reach::Denied),
    ("POST", "/v2/phone/devices/{id}/revoke", Reach::Denied),
];

pub fn reach(method: &str, path: &str) -> Reach {
    let method = if method == "HEAD" { "GET" } else { method };
    OWNER_ROUTES
        .iter()
        .find(|(listed_method, listed_path, _)| *listed_method == method && *listed_path == path)
        .map_or(Reach::Denied, |(_, _, reach)| *reach)
}

#[derive(Clone)]
struct Gate {
    control: Control,
    stop: CancellationToken,
    unpaired: Arc<RequestBudget>,
    pairing: Arc<RequestBudget>,
}

pub fn router(control: Control, stop: CancellationToken) -> Router {
    let gate = Gate {
        control: control.clone(),
        stop,
        unpaired: Arc::new(RequestBudget::new(
            Arc::new(SystemClock),
            UNPAIRED_REQUESTS_PER_MINUTE,
        )),
        pairing: Arc::new(RequestBudget::new(
            Arc::new(SystemClock),
            PAIRING_REQUESTS_PER_MINUTE,
        )),
    };
    crate::control::owner_routes()
        .route_layer(middleware::from_fn(classify))
        .merge(crate::mobile::routes())
        .route("/v2/device", get(device))
        .route(
            PAIRING_PATH,
            post(pair).layer(DefaultBodyLimit::max(
                crate::control::MAX_PAIRING_BODY_BYTES,
            )),
        )
        .route("/v2/device/forget", post(forget))
        .fallback(not_found)
        .layer(DefaultBodyLimit::max(crate::control::MAX_BODY_BYTES))
        .layer(middleware::from_fn_with_state(gate, guard))
        .with_state(control)
}

async fn classify(matched: MatchedPath, request: Request, next: Next) -> Response {
    match reach(request.method().as_str(), matched.as_str()) {
        Reach::Open | Reach::Ticket => next.run(request).await,
        Reach::Phone if request.extensions().get::<PhoneCaller>().is_some() => {
            next.run(request).await
        }
        Reach::Phone => unpaired(),
        Reach::Denied => refused(
            StatusCode::FORBIDDEN,
            "this is the desktop's alone; a phone cannot reach it",
        ),
    }
}

fn refused(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn slowed(wait: Duration) -> Response {
    let seconds = u64::try_from(wait.as_millis().div_ceil(1000))
        .unwrap_or(u64::MAX)
        .max(1);
    let mut response = (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({
            "error": format!("too many attempts; try again in {seconds} seconds"),
            "retry_after_seconds": seconds,
        })),
    )
        .into_response();
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
    response
}

fn unpaired() -> Response {
    refused(
        StatusCode::UNAUTHORIZED,
        "this phone is not paired, or its pairing was revoked or expired",
    )
}

async fn not_found() -> Response {
    refused(StatusCode::NOT_FOUND, "nothing here is open to a phone")
}

async fn guard(State(gate): State<Gate>, request: Request, next: Next) -> Response {
    let mut response = admit(&gate, request, next).await;
    secure(response.headers_mut());
    response
}

async fn admit(gate: &Gate, mut request: Request, next: Next) -> Response {
    let app = &gate.control.app;
    if request.headers().contains_key(FUNNEL_MARKER) {
        return refused(
            StatusCode::FORBIDDEN,
            "the phone listener answers only inside the tailnet; requests through Tailscale Funnel are refused",
        );
    }
    match app.phone.settings() {
        Some(settings) if is_pinned(&settings, &request) => {}
        _ => return refused(StatusCode::FORBIDDEN, "unexpected phone Host or Origin"),
    }
    let is_pairing = request.uri().path() == PAIRING_PATH;
    let cookie = device_cookie(request.headers()).filter(|cookie| is_secret(cookie));
    let key = request
        .headers()
        .get(DEVICE_KEY_HEADER)
        .and_then(|value| value.to_str().ok())
        .filter(|key| is_secret(key));
    let early = if is_pairing {
        Some(&gate.pairing)
    } else if cookie.is_none() {
        Some(&gate.unpaired)
    } else {
        None
    };
    if let Some(Err(wait)) = early.map(|budget| budget.admit()) {
        return slowed(wait);
    }
    let cookie = cookie.filter(|_| !is_pairing);
    let caller = match (&cookie, key) {
        (Some(cookie), Some(key)) => match app.phone_devices.authenticate(cookie, key).await {
            Ok(caller) => caller,
            Err(_) => {
                return refused(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "the phone could not be checked",
                );
            }
        },
        _ => None,
    };
    let is_a_paired_phone = match (&caller, &cookie) {
        (Some(_), _) => true,
        (None, Some(cookie)) => match app.phone_devices.recognizes(cookie).await {
            Ok(is_recognized) => is_recognized,
            Err(_) => {
                return refused(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "the phone could not be checked",
                );
            }
        },
        (None, None) => false,
    };
    if cookie.is_some()
        && !is_a_paired_phone
        && let Err(wait) = gate.unpaired.admit()
    {
        return slowed(wait);
    }
    request
        .extensions_mut()
        .insert(ArrivedOnPhone(gate.stop.clone()));
    let Some(device) = caller else {
        return next.run(request).await;
    };
    app.phone_sessions.seen(&device);
    let held = device.clone();
    request.extensions_mut().insert(Client::Phone {
        device_id: device.id.clone(),
    });
    request.extensions_mut().insert(PhoneCaller(device));
    let response = next.run(request).await;
    let is_stream = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with(EVENT_STREAM));
    if !is_stream {
        return response;
    }
    let ended = app.phone_sessions.hold(&held);
    let (parts, body) = response.into_parts();
    Response::from_parts(
        parts,
        Body::from_stream(
            body.into_data_stream()
                .take_until(ended.cancelled_owned())
                .take_until(gate.stop.clone().cancelled_owned()),
        ),
    )
}

fn is_pinned(settings: &PhoneSettings, request: &Request) -> bool {
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok());
    if header("host") != Some(settings.host()) || header("sec-fetch-site") == Some("cross-site") {
        return false;
    }
    let origin = header("origin");
    if origin.is_some_and(|origin| origin != settings.origin()) {
        return false;
    }
    let is_read = request.method() == Method::GET || request.method() == Method::HEAD;
    let is_upgrade = request.headers().contains_key(header::UPGRADE);
    (is_read && !is_upgrade) || origin == Some(settings.origin())
}

fn device_cookie(headers: &HeaderMap) -> Option<String> {
    let mut values = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(|(name, _)| *name == DEVICE_COOKIE)
        .map(|(_, value)| value.to_owned());
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

fn set_device_cookie(response: &mut Response, value: &str, max_age_seconds: u32) {
    match HeaderValue::from_str(&format!(
        "{DEVICE_COOKIE}={value}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age={max_age_seconds}"
    )) {
        Ok(cookie) => {
            response.headers_mut().insert(header::SET_COOKIE, cookie);
        }
        Err(_) => {
            *response = refused(
                StatusCode::INTERNAL_SERVER_ERROR,
                "the phone cookie could not be written",
            );
        }
    }
}

fn secure(headers: &mut HeaderMap) {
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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PairingRequest {
    code: String,
}

async fn pair(State(c): State<Control>, Json(pairing): Json<PairingRequest>) -> Response {
    match c.app.phone_devices.pair(pairing.code).await {
        Ok(Pairing::Paired(paired)) => {
            let mut response =
                Json(json!({ "device": paired.device, "key": paired.key })).into_response();
            set_device_cookie(&mut response, &paired.cookie, DEVICE_COOKIE_MAX_AGE_SECONDS);
            response
        }
        Ok(Pairing::Refused) => refused(
            StatusCode::UNAUTHORIZED,
            "the pairing code is wrong, used or expired",
        ),
        Ok(Pairing::Slowed { retry_after_ms }) => slowed(Duration::from_millis(
            u64::try_from(retry_after_ms).unwrap_or(1),
        )),
        Err(_) => refused(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the pairing could not be recorded",
        ),
    }
}

async fn device(caller: Option<Extension<PhoneCaller>>) -> Response {
    match caller {
        Some(Extension(PhoneCaller(device))) => Json(json!({ "device": device })).into_response(),
        None => unpaired(),
    }
}

async fn forget(State(c): State<Control>, caller: Option<Extension<PhoneCaller>>) -> Response {
    let Some(Extension(PhoneCaller(device))) = caller else {
        return unpaired();
    };
    match c.app.revoke_phone(device.id).await {
        Ok(Some(device)) => {
            let mut response = Json(json!({ "device": device })).into_response();
            set_device_cookie(&mut response, "", 0);
            response
        }
        Ok(None) => unpaired(),
        Err(_) => refused(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the phone could not be forgotten",
        ),
    }
}
