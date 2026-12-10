//! The projects folder on the first run: find it, browse to another, and start
//! a project in it. The owner's alone; a phone is refused all of it.

use crate::control::{ApiResult, Control};
use anyhow::Result;
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::{get, post},
};
use goblins_core::project_folders::Machine;
use serde::Deserialize;
use serde_json::{Value, json};

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/project-folders", get(places))
        .route("/v2/project-folders/contents", get(contents))
        .route("/v2/project-folders/default", post(create_default))
        .route("/v2/project-folders/start", post(start_project))
}

/// Runs one look at the disk off the request threads: a Windows drive answers
/// slowly from Linux.
async fn on_disk<Output: Send + 'static>(
    control: &Control,
    read: impl FnOnce(&Machine) -> Result<Output> + Send + 'static,
) -> Result<Output> {
    let projects = control.app.projects.clone();
    tokio::task::spawn_blocking(move || read(projects.machine())).await?
}

async fn places(State(c): State<Control>) -> ApiResult<Json<Value>> {
    let places = on_disk(&c, |machine| Ok(machine.places())).await?;
    Ok(Json(serde_json::to_value(places)?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ContentsQuery {
    path: String,
}

async fn contents(
    State(c): State<Control>,
    Query(query): Query<ContentsQuery>,
) -> ApiResult<Json<Value>> {
    let contents = on_disk(&c, move |machine| machine.contents(&query.path)).await?;
    Ok(Json(serde_json::to_value(contents)?))
}

async fn create_default(State(c): State<Control>) -> ApiResult<Json<Value>> {
    let folder = on_disk(&c, Machine::create_default).await?;
    Ok(Json(json!({"folder": folder})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartProject {
    folder: String,
    name: String,
}

async fn start_project(
    State(c): State<Control>,
    Json(request): Json<StartProject>,
) -> ApiResult<Json<Value>> {
    let folder = on_disk(&c, move |machine| {
        machine.start_project(&request.folder, &request.name)
    })
    .await?;
    Ok(Json(json!({"folder": folder})))
}
