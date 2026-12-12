use crate::control::{ApiResult, Control};
use anyhow::anyhow;
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use goblins_core::mcp::{ConnectorOrigins, SignInOutcome};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) const CALLBACK: &str = "/v2/mcp/oauth/callback";

pub(crate) fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/mcp/servers/{id}/oauth", get(accounts))
        .route("/v2/mcp/servers/{id}/oauth/start", post(start))
        .route("/v2/mcp/servers/{id}/oauth/sign-out", post(sign_out))
        .route("/v2/mcp/oauth/callback", get(callback))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    project_id: String,
    #[serde(default)]
    approve_encrypted_store: bool,
    confirm: Option<ConnectorOrigins>,
}

#[derive(Deserialize)]
struct Reply {
    state: String,
    iss: Option<String>,
    code: Option<String>,
    error: Option<String>,
}

fn redirect(control: &Control) -> String {
    format!("http://{}{CALLBACK}", control.connection.address)
}

async fn accounts(
    State(control): State<Control>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"accounts": control.app.mcp.connector_accounts(&id).await?}),
    ))
}

async fn start(
    State(control): State<Control>,
    Path(id): Path<String>,
    Json(action): Json<Action>,
) -> ApiResult<Json<Value>> {
    control
        .app
        .away
        .owners_step("Signing in to a connector")
        .await?;
    if !control.connection.address.ip().is_loopback() {
        return Err(anyhow!("Connector sign-in requires a loopback callback").into());
    }
    let sign_in = control
        .app
        .mcp
        .start_connector_sign_in(
            &action.project_id,
            &id,
            redirect(&control),
            action.approve_encrypted_store,
            action.confirm.as_ref(),
        )
        .await?;
    Ok(Json(json!(sign_in)))
}

async fn sign_out(
    State(control): State<Control>,
    Path(id): Path<String>,
    Json(action): Json<Action>,
) -> ApiResult<Json<Value>> {
    control
        .app
        .away
        .owners_step("Signing out of a connector")
        .await?;
    control
        .app
        .mcp
        .connector_sign_out(&action.project_id, &id)
        .await?;
    Ok(Json(json!({"signed_in": false})))
}

async fn callback(
    State(control): State<Control>,
    reply: Result<Query<Reply>, axum::extract::rejection::QueryRejection>,
) -> (StatusCode, &'static str) {
    let refused = (
        StatusCode::BAD_REQUEST,
        "Sign-in failed. Start again in Connections.",
    );
    let Ok(Query(reply)) = reply else {
        return refused;
    };
    let code = reply.code.as_deref().filter(|_| reply.error.is_none());
    match control
        .app
        .mcp
        .finish_connector_sign_in(
            &redirect(&control),
            &reply.state,
            reply.iss.as_deref(),
            code,
        )
        .await
    {
        Ok(SignInOutcome::SignedIn) => (StatusCode::OK, "Signed in. Return to Connections."),
        Ok(SignInOutcome::PreviousGrantNotRevoked) => (
            StatusCode::OK,
            "Signed in. The previous sign-in could not be revoked. Revoke its access in the provider's account settings.",
        ),
        Err(_) => refused,
    }
}
