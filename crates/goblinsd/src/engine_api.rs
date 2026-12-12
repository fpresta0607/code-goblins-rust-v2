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
use std::path::Path;
use tokio::sync::Mutex;
use tokio_util::{sync::CancellationToken, task::TaskTracker};

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/ui-state", get(ui_state).put(keep_ui_state))
        .route("/v2/engine/work", get(engine_work))
        .route("/v2/engine/stop-when-quiet", post(stop_when_quiet))
}

#[derive(Clone, Default)]
pub struct EngineStop {
    attempt: std::sync::Arc<Mutex<()>>,
    pub(crate) token: CancellationToken,
    pub(crate) tasks: TaskTracker,
}

impl EngineStop {
    pub fn requested(&self) -> impl Future<Output = ()> + Send + 'static {
        self.token.clone().cancelled_owned()
    }

    pub async fn drain(&self) {
        self.tasks.close();
        self.tasks.wait().await;
    }
}

fn refusal(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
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

async fn stop_when_quiet(State(control): State<Control>) -> Response {
    let stop = &control.app.engine_stop;
    if stop.token.is_cancelled() {
        return Json(json!({ "stopped": true })).into_response();
    }
    let Ok(_attempt) = stop.attempt.try_lock() else {
        return refusal(
            StatusCode::SERVICE_UNAVAILABLE,
            "another stop is being decided",
        );
    };
    match work(&control).await {
        Ok((true, _)) => {
            stop.token.cancel();
            Json(json!({ "stopped": true })).into_response()
        }
        Ok((false, mut busy)) => {
            busy["error"] = json!("the engine keeps running while work is running or queued");
            (StatusCode::CONFLICT, Json(busy)).into_response()
        }
        Err(error) => refusal(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn work(control: &Control) -> anyhow::Result<(bool, Value)> {
    let resources = control.sessions.resources().await?;
    let (turns, messages) = control
        .app
        .chats
        .when_quiet(Path::new("/"), |turns| async move {
            let messages = control.app.chats.pending_messages().await?;
            Ok::<_, goblins_core::harness::HarnessError>((turns, messages))
        })
        .await?;
    let is_quiet = turns.is_empty()
        && messages.is_empty()
        && resources.active_jobs == 0
        && resources.queued_jobs == 0;
    Ok((
        is_quiet,
        json!({
            "turns": turns.len(),
            "queued_messages": messages.len(),
            "active_jobs": resources.active_jobs,
            "queued_jobs": resources.queued_jobs,
            "waiting_for": turns.into_iter().chain(messages).collect::<Vec<_>>(),
        }),
    ))
}

async fn engine_work(State(control): State<Control>) -> Response {
    match work(&control).await {
        Ok((_, counts)) => Json(counts).into_response(),
        Err(error) => refusal(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}
