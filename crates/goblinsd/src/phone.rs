use crate::{control::Control, phone_limit::UnpairedLimit};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::{phone::PhoneSettings, phone_devices::PhoneDevice, state::SystemClock};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

const MAX_PHONE_BODY_BYTES: usize = 128 * 1024;
const DEVICE_COOKIE: &str = "__Host-goblins-device";
const DEVICE_KEY_HEADER: &str = "x-goblins-device";
const DEVICE_COOKIE_MAX_AGE_SECONDS: u32 = 30 * 24 * 60 * 60;

#[derive(Clone)]
pub struct PhoneCaller(pub PhoneDevice);

#[derive(Clone)]
struct Gate {
    control: Control,
    unpaired: Arc<UnpairedLimit>,
}

pub fn router(control: Control) -> Router {
    let gate = Gate {
        control: control.clone(),
        unpaired: Arc::new(UnpairedLimit::new(Arc::new(SystemClock))),
    };
    crate::mobile::routes()
        .route("/v2/health", get(crate::control::health))
        .route("/v2/device", get(device))
        .route("/v2/device/pair", post(pair))
        .route("/v2/device/forget", post(forget))
        .fallback(not_found)
        .layer(DefaultBodyLimit::max(MAX_PHONE_BODY_BYTES))
        .layer(middleware::from_fn_with_state(gate, guard))
        .with_state(control)
}

fn refused(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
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
    match app.phone.settings() {
        Some(settings) if is_pinned(&settings, &request) => {}
        _ => return refused(StatusCode::FORBIDDEN, "unexpected phone Host or Origin"),
    }
    let cookie = device_cookie(request.headers());
    let key = request
        .headers()
        .get(DEVICE_KEY_HEADER)
        .and_then(|value| value.to_str().ok());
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
    if !is_a_paired_phone && !gate.unpaired.admits() {
        return refused(
            StatusCode::TOO_MANY_REQUESTS,
            "too many requests from unpaired phones; wait a minute",
        );
    }
    if let Some(device) = caller {
        request.extensions_mut().insert(PhoneCaller(device));
    }
    next.run(request).await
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
struct Pairing {
    code: String,
}

async fn pair(State(c): State<Control>, Json(pairing): Json<Pairing>) -> Response {
    match c.app.phone_devices.pair(pairing.code).await {
        Ok(Some(paired)) => {
            let mut response =
                Json(json!({ "device": paired.device, "key": paired.key })).into_response();
            set_device_cookie(&mut response, &paired.cookie, DEVICE_COOKIE_MAX_AGE_SECONDS);
            response
        }
        Ok(None) => refused(
            StatusCode::UNAUTHORIZED,
            "the pairing code is wrong, used or expired",
        ),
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
    match c.app.phone_devices.revoke(device.id).await {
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
