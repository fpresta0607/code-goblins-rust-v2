use crate::control::{ApiResult, Control};
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use goblins_core::scheduled_asks::{ScheduleSpec, Timing};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/schedules", get(list).post(create))
        .route("/v2/schedules/{id}/edit", post(edit))
        .route("/v2/schedules/{id}/pause", post(pause))
        .route("/v2/schedules/{id}/resume", post(resume))
        .route("/v2/schedules/{id}/delete", post(remove))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Creating {
    id: String,
    project_id: String,
    title: String,
    ask: String,
    timing: Timing,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Editing {
    expected_revision: i64,
    project_id: String,
    title: String,
    ask: String,
    timing: Timing,
}

async fn list(State(c): State<Control>) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({ "schedules": c.app.scheduled_asks.list().await? }),
    ))
}

async fn create(State(c): State<Control>, Json(request): Json<Creating>) -> ApiResult<Json<Value>> {
    let spec = ScheduleSpec {
        project_id: request.project_id,
        title: request.title,
        ask: request.ask,
        timing: request.timing,
    };
    Ok(Json(
        json!({ "schedule": c.app.scheduled_asks.create(request.id, spec).await? }),
    ))
}

async fn edit(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(request): Json<Editing>,
) -> ApiResult<Json<Value>> {
    let spec = ScheduleSpec {
        project_id: request.project_id,
        title: request.title,
        ask: request.ask,
        timing: request.timing,
    };
    Ok(Json(json!({
        "schedule": c.app.scheduled_asks.edit(&id, request.expected_revision, spec).await?
    })))
}

async fn pause(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({ "schedule": c.app.scheduled_asks.pause(&id).await? }),
    ))
}

async fn resume(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({ "schedule": c.app.scheduled_asks.resume(&id).await? }),
    ))
}

async fn remove(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({ "deleted": c.app.scheduled_asks.delete(&id).await? }),
    ))
}
