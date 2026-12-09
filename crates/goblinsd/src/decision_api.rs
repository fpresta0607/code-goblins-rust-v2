use crate::control::{ApiResult, Control};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use goblins_core::decision_model::{
    Ceiling, ChangedBy, RouteFacts, ScoreItem, ScoreLimits, SettingsChange, Use, quest_route,
};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/decision-model", get(view).post(change))
        .route("/v2/decision-model/projects", post(projects))
        .route("/v2/decision-model/address/confirm", post(confirm_address))
        .route("/v2/decision-model/ceiling", post(ceiling))
        .route("/v2/decision-model/decisions", get(decisions))
        .route("/v2/decision-model/score", post(score))
        .route("/v2/decision-model/v1-import", post(v1_import))
        .route("/v2/decision-model/cards", get(cards))
        .route("/v2/decision-model/cards/{id}/apply", post(apply_card))
        .route("/v2/decision-model/cards/{id}/decline", post(decline_card))
        .route("/v2/tasks/{id}/route", get(route))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Granting {
    revision: i64,
    project_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirming {
    revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CeilingSetting {
    ceiling: Option<Ceiling>,
    revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listing {
    #[serde(default = "twenty")]
    limit: u32,
}

fn twenty() -> u32 {
    20
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scoring {
    #[serde(rename = "use")]
    use_: Use,
    items: Vec<ScoreItem>,
    budget_micros: u64,
    worst_micros: u64,
    floor: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Importing {
    routing: Value,
    #[serde(default)]
    apply: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pressing {
    digest: String,
}

async fn reply(c: &Control) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({ "decision_model": c.app.decision_model.view().await? }),
    ))
}

async fn view(State(c): State<Control>) -> ApiResult<Json<Value>> {
    reply(&c).await
}

async fn change(
    State(c): State<Control>,
    Json(request): Json<SettingsChange>,
) -> ApiResult<Json<Value>> {
    c.app
        .decision_model
        .change(request, ChangedBy::Owner)
        .await?;
    reply(&c).await
}

async fn projects(
    State(c): State<Control>,
    Json(request): Json<Granting>,
) -> ApiResult<Json<Value>> {
    c.app
        .decision_model
        .grant(request.revision, request.project_ids, ChangedBy::Owner)
        .await?;
    reply(&c).await
}

async fn confirm_address(
    State(c): State<Control>,
    Json(request): Json<Confirming>,
) -> ApiResult<Json<Value>> {
    c.app
        .decision_model
        .confirm_address(request.revision)
        .await?;
    reply(&c).await
}

async fn ceiling(
    State(c): State<Control>,
    Json(request): Json<CeilingSetting>,
) -> ApiResult<Json<Value>> {
    c.app
        .decision_model
        .set_ceiling(request.ceiling, request.revision)
        .await?;
    reply(&c).await
}

async fn decisions(
    State(c): State<Control>,
    Query(query): Query<Listing>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({ "decisions": c.app.decision_model.decisions(query.limit).await? }),
    ))
}

async fn score(State(c): State<Control>, Json(request): Json<Scoring>) -> ApiResult<Json<Value>> {
    let limits = ScoreLimits {
        budget_micros: request.budget_micros,
        worst_micros: request.worst_micros,
        floor: request.floor,
    };
    Ok(Json(json!({
        "score": c.app.decision_model.score(request.use_, &request.items, limits).await?
    })))
}

async fn v1_import(
    State(c): State<Control>,
    Json(request): Json<Importing>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({
        "import": c.app.import_v1_routing(&request.routing, !request.apply).await?
    })))
}

async fn cards(State(c): State<Control>) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({ "cards": c.app.decision_model.cards().await? }),
    ))
}

async fn apply_card(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(request): Json<Pressing>,
) -> ApiResult<Json<Value>> {
    c.app
        .decision_model
        .settle_card(&id, &request.digest, true)
        .await?;
    reply(&c).await
}

async fn decline_card(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(request): Json<Pressing>,
) -> ApiResult<Json<Value>> {
    c.app
        .decision_model
        .settle_card(&id, &request.digest, false)
        .await?;
    reply(&c).await
}

async fn route(
    State(c): State<Control>,
    Path(id): Path<String>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let task = c.app.tasks.get(&id).await?;
    let policy = c.app.dispatch_policy()?;
    let decision = c.app.decision_model.decision(Use::Kind, &id).await?;
    let route = match (decision, task.checking.as_ref()) {
        (Some(decision), Some(checking)) => quest_route(RouteFacts {
            decision,
            routing: &task.routing,
            checking,
            policy: policy.as_ref(),
            catalog: c.app.decision_model.catalog(),
        }),
        _ => None,
    };
    Ok(match route {
        Some(route) => (StatusCode::OK, Json(json!({ "route": route }))),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "this task has no recorded route"})),
        ),
    })
}
