use crate::control::{ApiResult, Control};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use goblins_core::sites::{SITE_PICTURE_HEIGHT, SITE_PICTURE_WIDTH, SiteList};
use serde::Deserialize;
use serde_json::json;

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/browsers/sites", get(list))
        .route("/v2/browsers/sites/pictures/{sha256}", get(picture))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    project_id: Option<String>,
}

async fn list(State(c): State<Control>, Query(wanted): Query<Wanted>) -> ApiResult<Json<SiteList>> {
    Ok(Json(c.app.sites.list(wanted.project_id.as_deref()).await?))
}

async fn picture(State(c): State<Control>, Path(sha256): Path<String>) -> Response {
    let Some(bytes) = c.app.sites.picture(&sha256) else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "this picture is not kept"})),
        )
            .into_response();
    };
    (
        [
            (header::CONTENT_TYPE.as_str(), "image/jpeg".to_owned()),
            ("x-goblins-sha256", sha256),
            ("x-goblins-image-width", SITE_PICTURE_WIDTH.to_string()),
            ("x-goblins-image-height", SITE_PICTURE_HEIGHT.to_string()),
        ],
        bytes.as_ref().clone(),
    )
        .into_response()
}
