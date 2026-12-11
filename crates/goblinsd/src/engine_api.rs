use crate::control::Control;
use axum::{
    Json, Router,
    body::Body,
    extract::{Request, State},
    http::{Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::ui_state::{UiState, UiStateError};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tokio::sync::{
    Mutex as AsyncMutex, OwnedMutexGuard, OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock,
};
use tokio_util::sync::CancellationToken;

pub const STOP_PATH: &str = "/v2/engine/stop-when-quiet";
const DRAIN_LIMIT: Duration = Duration::from_secs(10);
const BODY_DEADLINE: Duration = Duration::from_secs(15);

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/ui-state", get(ui_state).put(keep_ui_state))
        .route("/v2/engine/work", get(engine_work))
        .route("/v2/engine/stop-when-quiet", post(stop_when_quiet))
}

#[derive(Default)]
pub struct EngineStop {
    gate: Arc<RwLock<()>>,
    attempt: Arc<AsyncMutex<()>>,
    sealed: Mutex<Option<OwnedRwLockWriteGuard<()>>>,
    token: CancellationToken,
}

impl EngineStop {
    pub fn admit(&self) -> Option<OwnedRwLockReadGuard<()>> {
        self.gate.clone().try_read_owned().ok()
    }

    pub fn requested(&self) -> impl Future<Output = ()> + Send + 'static {
        self.token.clone().cancelled_owned()
    }

    fn is_sealed(&self) -> bool {
        self.sealed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    fn seal(&self, drained: OwnedRwLockWriteGuard<()>) {
        *self.sealed.lock().unwrap_or_else(PoisonError::into_inner) = Some(drained);
        self.token.cancel();
    }
}

pub fn is_mutation(request: &Request) -> bool {
    request.method() != Method::GET && request.method() != Method::HEAD
}

fn body_cap(path: &str) -> usize {
    if path.ends_with("/speech") {
        goblins_core::speech::MAX_WAV_BYTES + 4096
    } else if path.contains("/attachments/") {
        goblins_core::attachments::MAX_FILE_BYTES + 4096
    } else {
        crate::control::MAX_BODY_BYTES
    }
}

pub async fn admitted(
    stop: &EngineStop,
    request: Request,
    is_credentialed: bool,
) -> Result<(Request, Option<OwnedRwLockReadGuard<()>>), Response> {
    if !is_mutation(&request) || request.uri().path() == STOP_PATH {
        return Ok((request, None));
    }
    if !is_credentialed {
        return match stop.admit() {
            Some(_) => Ok((request, None)),
            None => Err(stopping()),
        };
    }
    let (parts, body) = request.into_parts();
    let cap = body_cap(parts.uri.path());
    let bytes = match tokio::time::timeout(BODY_DEADLINE, axum::body::to_bytes(body, cap)).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => {
            return Err(refusal(
                StatusCode::PAYLOAD_TOO_LARGE,
                "the request body could not be read within its limit",
            ));
        }
        Err(_) => {
            return Err(refusal(
                StatusCode::REQUEST_TIMEOUT,
                "the request body did not arrive in time",
            ));
        }
    };
    let Some(admitted) = stop.admit() else {
        return Err(stopping());
    };
    Ok((
        Request::from_parts(parts, Body::from(bytes)),
        Some(admitted),
    ))
}

pub fn stopping() -> Response {
    refusal(
        StatusCode::SERVICE_UNAVAILABLE,
        "the engine is stopping and takes no new work",
    )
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
    if stop.is_sealed() {
        return Json(json!({ "stopped": true })).into_response();
    }
    let Ok(_attempt): Result<OwnedMutexGuard<()>, _> = stop.attempt.clone().try_lock_owned() else {
        return refusal(
            StatusCode::SERVICE_UNAVAILABLE,
            "another stop is being decided",
        );
    };
    let Ok(drained) = tokio::time::timeout(DRAIN_LIMIT, stop.gate.clone().write_owned()).await
    else {
        return refusal(
            StatusCode::SERVICE_UNAVAILABLE,
            "requests the engine admitted are still running",
        );
    };
    match work(&control).await {
        Ok((true, _)) => {
            stop.seal(drained);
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
    let turns = control
        .app
        .chats
        .when_quiet(Path::new("/"), |turns| async move {
            Ok::<_, goblins_core::harness::HarnessError>(turns)
        })
        .await?;
    let messages = control.app.chats.pending_messages().await?;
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
