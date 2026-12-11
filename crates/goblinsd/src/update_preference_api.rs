use crate::control::{ApiResult, Control};
use axum::{Json, Router, extract::State, routing::get};
use goblins_core::auto_update::{UpdatePreference, UpdatePreferences};

pub fn routes() -> Router<Control> {
    Router::new().route(
        "/v2/updates/preference",
        get(preference).post(set_preference),
    )
}

fn preferences(control: &Control) -> UpdatePreferences {
    UpdatePreferences::new(control.sessions.store.clone())
}

async fn preference(State(control): State<Control>) -> ApiResult<Json<UpdatePreference>> {
    Ok(Json(preferences(&control).get().await?))
}

async fn set_preference(
    State(control): State<Control>,
    Json(request): Json<UpdatePreference>,
) -> ApiResult<Json<UpdatePreference>> {
    Ok(Json(preferences(&control).set(request.is_automatic).await?))
}
