use crate::{
    control::{ApiResult, Control},
    phone_listener::SetUpError,
};
use anyhow::Context;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::{
    decided_by::{self, Client},
    phone_devices::PhoneDevice,
};
use qrcode::{QrCode, render::svg};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

const QR_SIDE_PIXELS: u32 = 256;

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/phone", get(phone))
        .route("/v2/phone/setup", post(set_up))
        .route(
            "/v2/phone/pairing",
            post(pairing).layer(DefaultBodyLimit::max(
                crate::control::MAX_PAIRING_BODY_BYTES,
            )),
        )
        .route("/v2/phone/devices/{id}/revoke", post(revoke))
}

fn refused(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

async fn phone(State(c): State<Control>) -> ApiResult<Response> {
    let live = live_sessions(&c).await?;
    let mut devices = Vec::new();
    for device in c.app.phone_devices.list().await? {
        devices.push(entry(&c, &live, device).await?);
    }
    Ok(Json(json!({
        "listener": c.app.phone.report().await,
        "devices": devices,
        "push": { "enabled": false },
    }))
    .into_response())
}

async fn live_sessions(c: &Control) -> ApiResult<BTreeSet<String>> {
    Ok(c.sessions
        .list()
        .await?
        .into_iter()
        .filter(|session| !matches!(session.launch_state.as_str(), "finished" | "cancelled"))
        .map(|session| session.id)
        .collect())
}

async fn entry(c: &Control, live: &BTreeSet<String>, device: PhoneDevice) -> ApiResult<Value> {
    let mut sessions = decided_by::sessions_started_by(
        &c.sessions.store,
        &Client::Phone {
            device_id: device.id.clone(),
        },
    )
    .await?;
    sessions.retain(|session| live.contains(session));
    let mut entry = serde_json::to_value(device)?;
    entry["sessions"] = json!(sessions);
    Ok(entry)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetUp {
    origin: String,
    port: u16,
}

async fn set_up(State(c): State<Control>, Json(request): Json<SetUp>) -> Response {
    match c.app.phone.set_up(&c, &request.origin, request.port).await {
        Ok(_) => Json(json!({ "listener": c.app.phone.report().await })).into_response(),
        Err(error @ SetUpError::Invalid(_)) => refused(StatusCode::BAD_REQUEST, &error.to_string()),
        Err(error @ (SetUpError::SetByFlags | SetUpError::PortUnavailable(_))) => {
            refused(StatusCode::CONFLICT, &error.to_string())
        }
        Err(error @ SetUpError::State(_)) => {
            refused(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string())
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pairing {
    label: String,
}

fn qr_svg(text: &str) -> anyhow::Result<String> {
    let code = QrCode::new(text.as_bytes()).map_err(|error| {
        anyhow::anyhow!("the phone address does not fit a QR picture: {error:?}")
    })?;
    Ok(code
        .render::<svg::Color<'_>>()
        .min_dimensions(QR_SIDE_PIXELS, QR_SIDE_PIXELS)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

async fn pairing(State(c): State<Control>, Json(request): Json<Pairing>) -> ApiResult<Response> {
    c.app.away.owners_step("Pairing a phone").await?;
    let settings = c.app.phone.settings();
    let (Some(settings), true) = (settings, c.app.phone.is_running().await) else {
        return Ok(refused(
            StatusCode::CONFLICT,
            "the phone listener is not running",
        ));
    };
    let issued = c.app.phone_devices.issue(request.label).await?;
    let address = format!("{}/", settings.origin());
    let qr_svg =
        qr_svg(&format!("{address}#pair={}", issued.code)).context("draw the pairing picture")?;
    Ok(Json(json!({
        "pairing": {
            "id": issued.device.id,
            "code": issued.code,
            "expires_at_ms": issued.device.expires_at_ms,
            "address": address,
            "qr_svg": qr_svg,
        }
    }))
    .into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Revoke {}

async fn revoke(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(_): Json<Revoke>,
) -> ApiResult<Response> {
    Ok(match c.app.revoke_phone(id).await? {
        Some(device) => {
            let live = live_sessions(&c).await?;
            Json(json!({ "device": entry(&c, &live, device).await? })).into_response()
        }
        None => refused(StatusCode::NOT_FOUND, "no phone has that id"),
    })
}
