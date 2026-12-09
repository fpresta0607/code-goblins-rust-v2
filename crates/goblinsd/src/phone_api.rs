use crate::{control::Control, phone_listener::SetUpError};
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/phone", get(phone))
        .route("/v2/phone/setup", post(set_up))
}

fn refused(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

async fn phone(State(c): State<Control>) -> Response {
    Json(json!({
        "listener": c.app.phone.report().await,
        "devices": [],
        "push": { "enabled": false },
    }))
    .into_response()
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
