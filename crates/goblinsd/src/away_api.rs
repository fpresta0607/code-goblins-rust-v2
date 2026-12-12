use crate::control::{ApiResult, Control};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use goblins_core::{
    away::{Requester, Switch},
    decided_by::Client,
};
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
struct ReportQuery {
    #[serde(default)]
    stretch_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Changing {
    text: String,
}

fn switch_view(switch: Switch, client: &Client) -> Value {
    if matches!(client, Client::Desktop) {
        return json!(switch);
    }
    match switch {
        Switch::On { stretch } => {
            json!({"state":"on","stretch":{"id":stretch.id,"since_ms":stretch.since_ms}})
        }
        Switch::TurningOff { .. } => json!({"state":"turning_off"}),
        Switch::Off => json!({"state":"off"}),
        Switch::Unreadable { .. } => json!({"state":"unreadable"}),
    }
}

async fn status(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    if matches!(client, Client::Phone { .. }) {
        return Ok(Json(
            json!({"switch":switch_view(c.app.away.switch().await?,&client)}),
        ));
    }
    Ok(Json(serde_json::to_value(c.app.away.status().await?)?))
}

async fn turn_on(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"away":switch_view(c.app.away.turn_on(Requester::OwnerApi).await?,&client)}),
    ))
}

async fn turn_off(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"away":switch_view(c.app.away.turn_off(Requester::OwnerApi).await?,&client)}),
    ))
}

async fn report(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Query(query): Query<ReportQuery>,
) -> ApiResult<Json<Value>> {
    let report = c.app.away.report(query.stretch_id).await?;
    if matches!(client, Client::Phone { .. }) {
        let decisions = report
            .decided_for_owner
            .iter()
            .chain(&report.decided_for_goblins)
            .map(|line| json!({"seq":line.decision.seq,"change":line.change}))
            .collect::<Vec<_>>();
        return Ok(Json(
            json!({"report":{"stretch_id":report.stretch.id,"decisions":decisions,"saved_at_ms":report.saved_at_ms}}),
        ));
    }
    Ok(Json(json!({"report":report})))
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
