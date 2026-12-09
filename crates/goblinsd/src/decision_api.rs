use crate::control::{ApiError, Control};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::{
    decision_model::{
        Ceiling, ChangedBy, EngineFault, RouteFacts, ScoreItem, ScoreLimits, SettingsChange, Use,
        quest_route,
    },
    state::StateError,
};
use serde::Deserialize;
use serde_json::{Value, json};

const STORE_FAULT: &str = "the engine could not read or write its state; the detail is in its log";
const POLICY_FAULT: &str = "the dispatch policy cannot be read; the detail is in the engine's log";

struct DecisionError(anyhow::Error);

type DecisionResult<T> = Result<T, DecisionError>;

impl<E: Into<anyhow::Error>> From<E> for DecisionError {
    fn from(error: E) -> Self {
        Self(error.into())
    }
}

impl IntoResponse for DecisionError {
    fn into_response(self) -> Response {
        let words = if let Some(fault) = self.0.downcast_ref::<EngineFault>() {
            fault.to_string()
        } else if let Some(StateError::InvalidInput(_)) | None = self.0.downcast_ref::<StateError>()
        {
            return ApiError(self.0).into_response();
        } else {
            STORE_FAULT.to_owned()
        };
        eprintln!("decision model: {:#}", self.0);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": words })),
        )
            .into_response()
    }
}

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
    floor: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Importing {
    routing: Value,
    #[serde(default)]
    apply: bool,
    #[serde(default)]
    allow_unbounded_model: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pressing {
    digest: String,
}

async fn reply(c: &Control) -> DecisionResult<Json<Value>> {
    Ok(Json(
        json!({ "decision_model": c.app.decision_model.view().await? }),
    ))
}

async fn view(State(c): State<Control>) -> DecisionResult<Json<Value>> {
    reply(&c).await
}

async fn change(
    State(c): State<Control>,
    Json(request): Json<SettingsChange>,
) -> DecisionResult<Json<Value>> {
    c.app
        .decision_model
        .change(request, ChangedBy::Owner)
        .await?;
    reply(&c).await
}

async fn projects(
    State(c): State<Control>,
    Json(request): Json<Granting>,
) -> DecisionResult<Json<Value>> {
    c.app
        .decision_model
        .grant(request.revision, request.project_ids, ChangedBy::Owner)
        .await?;
    reply(&c).await
}

async fn confirm_address(
    State(c): State<Control>,
    Json(request): Json<Confirming>,
) -> DecisionResult<Json<Value>> {
    c.app
        .decision_model
        .confirm_address(request.revision)
        .await?;
    reply(&c).await
}

async fn ceiling(
    State(c): State<Control>,
    Json(request): Json<CeilingSetting>,
) -> DecisionResult<Json<Value>> {
    c.app
        .decision_model
        .set_ceiling(request.ceiling, request.revision)
        .await?;
    reply(&c).await
}

async fn decisions(
    State(c): State<Control>,
    Query(query): Query<Listing>,
) -> DecisionResult<Json<Value>> {
    Ok(Json(
        json!({ "decisions": c.app.decision_model.decisions(query.limit).await? }),
    ))
}

async fn score(
    State(c): State<Control>,
    Json(request): Json<Scoring>,
) -> DecisionResult<Json<Value>> {
    let limits = ScoreLimits {
        budget_micros: request.budget_micros,
        floor: request.floor,
    };
    Ok(Json(json!({
        "score": c.app.decision_model.score(request.use_, &request.items, limits).await?
    })))
}

async fn v1_import(
    State(c): State<Control>,
    Json(request): Json<Importing>,
) -> DecisionResult<Json<Value>> {
    Ok(Json(json!({
        "import": c.app.import_v1_routing(&request.routing, !request.apply, request.allow_unbounded_model).await?
    })))
}

async fn cards(State(c): State<Control>) -> DecisionResult<Json<Value>> {
    Ok(Json(
        json!({ "cards": c.app.decision_model.cards().await? }),
    ))
}

async fn apply_card(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(request): Json<Pressing>,
) -> DecisionResult<Json<Value>> {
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
) -> DecisionResult<Json<Value>> {
    c.app
        .decision_model
        .settle_card(&id, &request.digest, false)
        .await?;
    reply(&c).await
}

async fn route(
    State(c): State<Control>,
    Path(id): Path<String>,
) -> DecisionResult<(StatusCode, Json<Value>)> {
    let task = c.app.tasks.get(&id).await?;
    let policy = c
        .app
        .dispatch_policy()
        .map_err(|error| error.context(EngineFault(POLICY_FAULT.into())))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_store_failure_is_a_server_error_and_a_refusal_a_bad_request() {
        let broken_json = serde_json::from_str::<Value>("{").unwrap_err();
        for (error, status) in [
            (
                anyhow::Error::from(StateError::Closed),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
            (
                anyhow::Error::from(StateError::Json(broken_json)),
                StatusCode::INTERNAL_SERVER_ERROR,
            ),
            (
                anyhow::Error::from(StateError::InvalidInput("stale".into())),
                StatusCode::BAD_REQUEST,
            ),
            (
                anyhow::anyhow!("autonomous task does not exist"),
                StatusCode::BAD_REQUEST,
            ),
        ] {
            assert_eq!(DecisionError(error).into_response().status(), status);
        }
    }

    #[tokio::test]
    async fn a_store_failure_answers_fixed_words_and_keeps_its_detail_for_the_log() {
        let response = DecisionError(anyhow::Error::from(StateError::InvalidInput("kept".into())))
            .into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let response = DecisionError(anyhow::Error::from(StateError::Database(
            rusqlite::Error::InvalidQuery,
        )))
        .into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();

        assert_eq!(
            body,
            json!({"error": "the engine could not read or write its state; the detail is in its log"})
        );
    }
}
