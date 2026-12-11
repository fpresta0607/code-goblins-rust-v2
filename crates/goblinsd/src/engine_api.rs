//! The engine's own life cycle as the desktop shell drives it, and what Home
//! keeps between visits.
use crate::control::Control;
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::ui_state::{UiState, UiStateError};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use tokio_util::sync::CancellationToken;

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/ui-state", get(ui_state).put(keep_ui_state))
        .route("/v2/engine/stop-when-quiet", post(stop_when_quiet))
}

/// A stop the engine asked of itself. While it is fenced, the engine takes no
/// new work, so a quiet engine stays quiet until it has stopped.
#[derive(Default)]
pub struct EngineStop {
    is_fenced: AtomicBool,
    token: CancellationToken,
}

impl EngineStop {
    pub fn is_fenced(&self) -> bool {
        self.is_fenced.load(Ordering::Acquire)
    }

    pub fn requested(&self) -> impl Future<Output = ()> + Send + 'static {
        self.token.clone().cancelled_owned()
    }
}

fn ui_failure(error: UiStateError) -> Response {
    let status = match error {
        UiStateError::Invalid(_) => StatusCode::BAD_REQUEST,
        UiStateError::State(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(json!({ "error": error.to_string() }))).into_response()
}

fn kept(control: &Control) -> UiState {
    UiState::new(control.sessions.store.clone())
}

async fn ui_state(State(control): State<Control>) -> Response {
    match kept(&control).entries().await {
        Ok(entries) => Json(json!({ "entries": entries })).into_response(),
        Err(error) => ui_failure(error),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeepEntry {
    key: String,
    value: String,
}

async fn keep_ui_state(State(control): State<Control>, Json(entry): Json<KeepEntry>) -> Response {
    match kept(&control).put(&entry.key, &entry.value).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => ui_failure(error),
    }
}

/// Stops the engine only when no turn and no job is running or queued, and
/// otherwise says what it waits for. Herdr-owned terminals are never touched.
async fn stop_when_quiet(State(control): State<Control>) -> Response {
    let stop = &control.app.engine_stop;
    stop.is_fenced.store(true, Ordering::Release);
    let answer = quiet_answer(&control).await;
    match answer {
        Ok(None) => {
            stop.token.cancel();
            Json(json!({ "stopped": true })).into_response()
        }
        Ok(Some(busy)) => {
            stop.is_fenced.store(false, Ordering::Release);
            (StatusCode::CONFLICT, Json(busy)).into_response()
        }
        Err(error) => {
            stop.is_fenced.store(false, Ordering::Release);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": error.to_string() })),
            )
                .into_response()
        }
    }
}

async fn quiet_answer(control: &Control) -> anyhow::Result<Option<Value>> {
    let resources = control.sessions.resources().await?;
    let turns = control
        .app
        .chats
        .when_quiet(Path::new("/"), |turns| async move {
            Ok::<_, goblins_core::harness::HarnessError>(turns)
        })
        .await?;
    if turns.is_empty() && resources.active_jobs == 0 && resources.queued_jobs == 0 {
        return Ok(None);
    }
    Ok(Some(json!({
        "error": "the engine keeps running while work is running or queued",
        "turns": turns.len(),
        "active_jobs": resources.active_jobs,
        "queued_jobs": resources.queued_jobs,
        "waiting_for": turns,
    })))
}
