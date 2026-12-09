use crate::control::Control;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use goblins_core::phone::PhoneSettings;
use serde_json::json;

const MAX_PHONE_BODY_BYTES: usize = 128 * 1024;

pub fn router(control: Control) -> Router {
    crate::mobile::routes()
        .route("/v2/health", get(crate::control::health))
        .fallback(not_found)
        .layer(DefaultBodyLimit::max(MAX_PHONE_BODY_BYTES))
        .layer(middleware::from_fn_with_state(control.clone(), guard))
        .with_state(control)
}

fn refused(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

async fn not_found() -> Response {
    refused(StatusCode::NOT_FOUND, "nothing here is open to a phone")
}

async fn guard(State(control): State<Control>, request: Request, next: Next) -> Response {
    let mut response = match control.app.phone.settings() {
        Some(settings) if is_pinned(&settings, &request) => next.run(request).await,
        _ => refused(StatusCode::FORBIDDEN, "unexpected phone Host or Origin"),
    };
    secure(response.headers_mut());
    response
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
    is_read || origin == Some(settings.origin())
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
