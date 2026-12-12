use crate::control::{ApiResult, Control};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use goblins_core::github_reads::{Listing, PageRead};
use serde_json::{Value, json};

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/git/pull-requests", get(pull_requests))
        .route(
            "/v2/git/pull-requests/{project}/{number}",
            get(pull_request),
        )
        .route(
            "/v2/git/pull-requests/{project}/{number}/file",
            get(pull_request_file),
        )
        .route("/v2/git/issues", get(issues))
        .route("/v2/git/refresh", post(refresh))
}

async fn pull_requests(State(c): State<Control>) -> Json<Value> {
    let listing = c.app.github.listing().await;
    Json(
        json!({"pull_requests": listing.pull_requests, "fetched_at_ms": listing.fetched_at_ms, "error": listing.error}),
    )
}

async fn issues(State(c): State<Control>) -> Json<Value> {
    let listing = c.app.github.listing().await;
    Json(
        json!({"issues": listing.issues, "fetched_at_ms": listing.fetched_at_ms, "error": listing.error}),
    )
}

async fn pull_request(
    State(c): State<Control>,
    Path((project, number)): Path<(String, u64)>,
) -> ApiResult<Json<PageRead>> {
    Ok(Json(c.app.github.pull_request(&project, number).await?))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewFile {
    path: String,
    head: String,
}

async fn pull_request_file(
    State(c): State<Control>,
    Path((project, number)): Path<(String, u64)>,
    Query(file): Query<ReviewFile>,
) -> ApiResult<Json<Value>> {
    let content = c
        .app
        .github
        .pull_request_file(&project, number, &file.head, &file.path)
        .await?;
    Ok(Json(json!({"content":content})))
}

async fn refresh(State(c): State<Control>) -> Json<Listing> {
    Json(c.app.github.refresh().await)
}
