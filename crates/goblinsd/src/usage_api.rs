use crate::control::{ApiError, ApiResult, Control};
use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    routing::{get, post},
};
use goblins_core::{
    retention::{RetentionChange, RetentionView},
    storage::{DiskReport, StorageReport},
};
use serde::{Deserialize, de::DeserializeOwned};

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/storage", get(storage))
        .route(
            "/v2/storage/retention",
            get(retention).post(change_retention),
        )
        .route("/v2/storage/clear", post(clear))
}

fn body<T: DeserializeOwned>(bytes: &Bytes) -> ApiResult<T> {
    serde_json::from_slice(bytes).map_err(|_| {
        ApiError(anyhow::anyhow!(
            "the request body does not match what this request takes"
        ))
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Clear {
    operation_id: String,
}

async fn report(control: &Control) -> ApiResult<Json<StorageReport>> {
    let resources = control.sessions.resources().await?;
    let disk = DiskReport::new(
        resources.snapshot.disk_available_bytes,
        resources.policy.disk_floor_bytes,
    );
    Ok(Json(control.app.storage.report(disk).await?))
}

async fn storage(State(control): State<Control>) -> ApiResult<Json<StorageReport>> {
    report(&control).await
}

async fn retention(State(control): State<Control>) -> ApiResult<Json<RetentionView>> {
    Ok(Json(control.app.retention.view().await?))
}

async fn change_retention(
    State(control): State<Control>,
    bytes: Bytes,
) -> ApiResult<Json<RetentionView>> {
    let change: RetentionChange = body(&bytes)?;
    Ok(Json(control.app.retention.change(change).await?))
}

async fn clear(State(control): State<Control>, bytes: Bytes) -> ApiResult<Json<StorageReport>> {
    let request: Clear = body(&bytes)?;
    control
        .app
        .housekeeping
        .clear(&request.operation_id, goblins_core::state::now_ms())
        .await?;
    report(&control).await
}
