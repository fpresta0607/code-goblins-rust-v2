use crate::control::{ApiResult, Control};
use axum::{Json, Router, extract::State, routing::post};
use goblins_core::engine_stop::Stop;

pub const PATH: &str = "/v2/engine/stop-when-quiet";

pub fn routes() -> Router<Control> {
    Router::new().route("/v2/engine/stop-when-quiet", post(stop_when_quiet))
}

async fn stop_when_quiet(State(c): State<Control>) -> ApiResult<Json<Stop>> {
    let stop = c
        .app
        .stop_when_quiet
        .ask(&c.app.chats, &c.sessions.store)
        .await?;
    Ok(Json(stop))
}

pub fn tick(control: &Control) {
    let Some(claim) = control.app.stop_when_quiet.claim() else {
        return;
    };
    let tasks = &control.app.engine_stop.tasks;
    let control = control.clone();
    tasks.spawn(async move {
        let _claim = claim;
        let checked = control
            .app
            .stop_when_quiet
            .check(&control.app.chats, &control.sessions.store)
            .await;
        if let Err(error) = checked {
            eprintln!("engine: whether anything is still in flight could not be read: {error}");
        }
    });
}
