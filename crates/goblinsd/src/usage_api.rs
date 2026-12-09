use crate::control::Control;
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::{
    housekeeping::HousekeepingError,
    retention::{Retention, RetentionChange, RetentionError},
    storage::StorageError,
};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/storage", get(storage))
        .route("/v2/storage/limit", post(set_limit))
        .route("/v2/storage/clear", post(clear))
        .route(
            "/v2/storage/retention",
            get(retention).post(change_retention),
        )
}

pub(crate) enum Failure {
    Storage(StorageError),
    Retention(RetentionError),
    Housekeeping(HousekeepingError),
}

impl From<HousekeepingError> for Failure {
    fn from(error: HousekeepingError) -> Self {
        Self::Housekeeping(error)
    }
}

impl From<StorageError> for Failure {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}

impl From<RetentionError> for Failure {
    fn from(error: RetentionError) -> Self {
        Self::Retention(error)
    }
}

fn retention_status(error: &RetentionError) -> StatusCode {
    match error {
        RetentionError::Invalid(_) => StatusCode::BAD_REQUEST,
        RetentionError::Conflict(_) => StatusCode::CONFLICT,
        RetentionError::State(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let (status, message) = match &self {
            Failure::Storage(StorageError::NotMeasured) => {
                (StatusCode::SERVICE_UNAVAILABLE, self.message())
            }
            Failure::Storage(StorageError::Retention(error)) | Failure::Retention(error) => {
                (retention_status(error), self.message())
            }
            Failure::Housekeeping(HousekeepingError::Invalid(_)) => {
                (StatusCode::BAD_REQUEST, self.message())
            }
            Failure::Storage(_) | Failure::Housekeeping(_) => {
                (StatusCode::INTERNAL_SERVER_ERROR, self.message())
            }
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

impl Failure {
    fn message(&self) -> String {
        match self {
            Failure::Storage(error) => error.to_string(),
            Failure::Retention(error) => error.to_string(),
            Failure::Housekeeping(error) => error.to_string(),
        }
    }
}

pub(crate) type Reply = Result<Json<Value>, Failure>;

fn retention_of(control: &Control) -> Retention {
    Retention::new(control.sessions.store.clone())
}

pub(crate) async fn report(control: &Control) -> Reply {
    let report = control.app.storage.report().await?;
    Ok(Json(serde_json::to_value(report).map_err(|error| {
        Failure::Storage(StorageError::State(error.into()))
    })?))
}

async fn storage(State(control): State<Control>) -> Reply {
    report(&control).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Limit {
    regenerable_limit_bytes: u64,
}

async fn set_limit(State(control): State<Control>, Json(limit): Json<Limit>) -> Reply {
    retention_of(&control)
        .set_limit(limit.regenerable_limit_bytes)
        .await?;
    report(&control).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clear {
    operation_id: String,
}

async fn clear(State(control): State<Control>, Json(clear): Json<Clear>) -> Reply {
    control.app.housekeeping.clear(&clear.operation_id).await?;
    control.app.storage.measure_soon();
    report(&control).await
}

async fn retention(State(control): State<Control>) -> Reply {
    let view = retention_of(&control).view().await?;
    Ok(Json(json!(view)))
}

async fn change_retention(
    State(control): State<Control>,
    Json(change): Json<RetentionChange>,
) -> Reply {
    let view = retention_of(&control).change(change).await?;
    Ok(Json(json!(view)))
}
