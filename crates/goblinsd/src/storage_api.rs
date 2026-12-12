use crate::control::Control;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::{
    archive::ArchiveError,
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
        .route("/v2/storage/archive/delete", post(delete_archive))
        .route("/v2/storage/archive/{kind}", get(archived_list))
        .route("/v2/storage/archive/{kind}/{id}", get(archived))
        .route(
            "/v2/storage/retention",
            get(retention).post(change_retention),
        )
        .merge(crate::storage_backup::routes())
}

pub(crate) enum Failure {
    Storage(StorageError),
    Retention(RetentionError),
    Housekeeping(HousekeepingError),
    Archive(ArchiveError),
}

impl From<ArchiveError> for Failure {
    fn from(error: ArchiveError) -> Self {
        Self::Archive(error)
    }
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
            Failure::Archive(ArchiveError::Invalid(_)) => (StatusCode::BAD_REQUEST, self.message()),
            Failure::Archive(ArchiveError::NotFound(_)) => (StatusCode::NOT_FOUND, self.message()),
            Failure::Archive(ArchiveError::Conflict(_)) => (StatusCode::CONFLICT, self.message()),
            Failure::Storage(_) | Failure::Housekeeping(_) | Failure::Archive(_) => {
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
            Failure::Archive(error) => error.to_string(),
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
    control.app.housekeeping.apply_limit().await?;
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

async fn archived(
    State(control): State<Control>,
    Path((kind, id)): Path<(String, String)>,
) -> Reply {
    let archived = control.app.housekeeping.archive().read(&kind, &id).await?;
    Ok(Json(json!(archived)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchivedPageRequest {
    before: Option<String>,
}

async fn archived_list(
    State(control): State<Control>,
    Path(kind): Path<String>,
    Query(request): Query<ArchivedPageRequest>,
) -> Reply {
    let page = control
        .app
        .housekeeping
        .archive()
        .list(&kind, request.before.as_deref())
        .await?;
    Ok(Json(json!(page)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteArchive {
    operation_id: String,
    through_month: String,
}

async fn delete_archive(
    State(control): State<Control>,
    Json(request): Json<DeleteArchive>,
) -> Reply {
    let deleted = control
        .app
        .housekeeping
        .archive()
        .delete(
            &request.operation_id,
            &request.through_month,
            goblins_core::state::now_ms(),
        )
        .await?;
    Ok(Json(json!(deleted)))
}

async fn retention(State(control): State<Control>) -> Reply {
    let view = retention_of(&control).view().await?;
    Ok(Json(json!(view)))
}

async fn change_retention(
    State(control): State<Control>,
    Json(change): Json<RetentionChange>,
) -> Reply {
    let is_limit_changed = change.regenerable_limit_bytes.is_some();
    let view = retention_of(&control).change(change).await?;
    if is_limit_changed {
        control.app.housekeeping.apply_limit().await?;
    }
    Ok(Json(json!(view)))
}
