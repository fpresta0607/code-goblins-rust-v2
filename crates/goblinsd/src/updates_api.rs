use crate::control::{ApiResult, Control};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::{
    herdr::{HerdrError, PINNED_VERSION},
    state::now_ms,
    updates::{self, Kind, Sources, TerminalService, UpdatesReport},
};
use serde::Deserialize;
use serde_json::json;

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/updates", get(report))
        .route("/v2/updates/apply", post(apply_all))
        .route("/v2/updates/{kind}/{id}/apply", post(apply))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Operation {
    operation_id: String,
}

async fn check(control: &Control) -> ApiResult<UpdatesReport> {
    let overview = control.app.agents.overview().await?;
    let terminal_service = match control.sessions.runtime_version().await {
        Ok(_) => TerminalService::Pinned,
        Err(HerdrError::Incompatible { reason, .. }) => TerminalService::OtherVersion(reason),
        Err(error) => TerminalService::Silent(error.to_string()),
    };
    Ok(updates::check(Sources {
        app_version: env!("CARGO_PKG_VERSION"),
        agents: &overview.agents,
        registry_source: overview.registry.source,
        terminal_service,
        checked_at_ms: now_ms(),
    }))
}

async fn report(State(c): State<Control>) -> ApiResult<Json<UpdatesReport>> {
    Ok(Json(check(&c).await?))
}

async fn apply_all(
    State(c): State<Control>,
    Json(request): Json<Operation>,
) -> ApiResult<Json<UpdatesReport>> {
    c.app.away.owners_step("Updating agents").await?;
    let agents = c.app.agents.clone();
    let refused =
        tokio::spawn(async move { updates::apply_all(&agents, &request.operation_id).await })
            .await??;
    let mut report = check(&c).await?;
    updates::note_refusals(&mut report, refused);
    Ok(Json(report))
}

fn refused(status: StatusCode, message: String) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

async fn apply(
    State(c): State<Control>,
    Path((kind, id)): Path<(String, String)>,
    Json(request): Json<Operation>,
) -> ApiResult<Response> {
    let Some(kind) = Kind::parse(&kind) else {
        return Ok(refused(
            StatusCode::BAD_REQUEST,
            format!("{kind} is not a kind of part Goblins updates"),
        ));
    };
    match kind {
        Kind::Agent => {}
        Kind::App => {
            return Ok(refused(
                StatusCode::CONFLICT,
                "the app's signed update is applied by the desktop updater, which this build does not run yet".into(),
            ));
        }
        Kind::TerminalService => {
            return Ok(refused(
                StatusCode::CONFLICT,
                format!(
                    "Herdr Core is installed with Goblins, and this engine needs version {PINNED_VERSION}; install the Goblins release that carries it"
                ),
            ));
        }
        Kind::Connector | Kind::Browser => {
            return Ok(refused(
                StatusCode::NOT_FOUND,
                format!("Goblins has installed no part named {id} of this kind"),
            ));
        }
    }
    c.app.away.owners_step("Updating an agent").await?;
    let agents = c.app.agents.clone();
    let applied =
        tokio::spawn(
            async move { updates::apply_agent(&agents, &id, &request.operation_id).await },
        )
        .await??;
    Ok(Json(applied).into_response())
}
