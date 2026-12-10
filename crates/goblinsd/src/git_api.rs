//! The Git tile's reads of GitHub. Every route only reads; refreshing is the
//! desktop's alone because it spends the owner's GitHub rate limit.

use crate::control::{ApiResult, Control};
use axum::{
    Json, Router,
    extract::{Path, State},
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

async fn refresh(State(c): State<Control>) -> Json<Listing> {
    Json(c.app.github.refresh().await)
}
