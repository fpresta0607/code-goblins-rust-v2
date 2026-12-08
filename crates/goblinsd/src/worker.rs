//! A separate loopback listener for worker protocol traffic behind an operator's HTTPS proxy.
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::Response,
    routing::{get, post},
};
use goblins_core::{
    state::{StateError, now_ms},
    worker_ledger::{WorkerLedger, WorkerMessage},
};
use serde::Deserialize;

pub fn router(ledger: WorkerLedger) -> Router {
    Router::new()
        .route("/v1/clock", get(|| async { Json(now_ms()) }))
        .route("/v1/pair", post(pair))
        .route("/v1/update", post(update))
        .layer(DefaultBodyLimit::max(4096))
        .layer(middleware::from_fn(guard))
        .with_state(ledger)
}

async fn guard(request: Request, next: Next) -> Response {
    use axum::response::IntoResponse;

    let mut response = if request.headers().contains_key(header::ORIGIN) {
        StatusCode::FORBIDDEN.into_response()
    } else {
        next.run(request).await
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PairProof {
    enrollment_id: String,
    code: String,
    signature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignedUpdate {
    message: WorkerMessage,
    signature: String,
}

async fn pair(State(ledger): State<WorkerLedger>, Json(proof): Json<PairProof>) -> StatusCode {
    response(
        ledger
            .redeem_enrollment(proof.enrollment_id, proof.code, proof.signature)
            .await,
    )
}

async fn update(State(ledger): State<WorkerLedger>, Json(proof): Json<SignedUpdate>) -> StatusCode {
    response(
        ledger
            .apply_signed_update(proof.message, proof.signature)
            .await,
    )
}

fn response(result: Result<(), StateError>) -> StatusCode {
    match result {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(StateError::WorkerAuthentication) => StatusCode::UNAUTHORIZED,
        Err(StateError::InvalidInput(_)) => StatusCode::CONFLICT,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}
