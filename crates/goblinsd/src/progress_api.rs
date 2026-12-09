use crate::control::{ApiResult, Control};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/usage/progress", get(progress))
        .route("/v2/root-issues", get(root_issues))
        .route("/v2/root-issues/{id}/file", post(file_again))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectQuery {
    #[serde(default)]
    project_id: Option<String>,
}

async fn progress(
    State(c): State<Control>,
    Query(query): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({
        "progress": goblins_core::progress::read(&c.sessions.store, query.project_id).await?
    })))
}

async fn root_issues(
    State(c): State<Control>,
    Query(query): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({
        "root_issues": c.app.root_issues.list(query.project_id).await?,
        "most_listed": goblins_core::root_issues::MAX_LISTED,
    })))
}

async fn file_again(State(c): State<Control>, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({ "root_issue": c.app.root_issues.file_again(id).await? }),
    ))
}
