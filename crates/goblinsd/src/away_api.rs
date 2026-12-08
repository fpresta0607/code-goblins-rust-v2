use crate::control::{ApiResult, Control};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use goblins_core::away::{OwnerSurface, Requester};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/away", get(status))
        .route("/v2/away/on", post(turn_on))
        .route("/v2/away/off", post(turn_off))
        .route("/v2/away/report", get(report))
        .route("/v2/away/decisions/{seq}/change", post(change))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Switching {
    from: OwnerSurface,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReportQuery {
    #[serde(default)]
    stretch_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Changing {
    text: String,
}

async fn status(State(c): State<Control>) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(c.app.away.status().await?)?))
}

async fn turn_on(
    State(c): State<Control>,
    Json(request): Json<Switching>,
) -> ApiResult<Json<Value>> {
    let away = c
        .app
        .away
        .turn_on(Requester::Owner { from: request.from })
        .await?;
    Ok(Json(json!({ "away": away })))
}

async fn turn_off(
    State(c): State<Control>,
    Json(request): Json<Switching>,
) -> ApiResult<Json<Value>> {
    let away = c
        .app
        .away
        .turn_off(Requester::Owner { from: request.from })
        .await?;
    Ok(Json(json!({ "away": away })))
}

async fn report(
    State(c): State<Control>,
    Query(query): Query<ReportQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({ "report": c.app.away.report(query.stretch_id).await? }),
    ))
}

async fn change(
    State(c): State<Control>,
    Path(seq): Path<i64>,
    Json(request): Json<Changing>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({ "change": c.app.away.change(seq, request.text).await? }),
    ))
}
