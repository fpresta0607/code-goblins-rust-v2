use crate::{control::Control, storage_backup::Confirmation};
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::ui_state::{Change, UiState, UiStateError};
use serde_json::{Value, json};
use std::path::Path;
use tokio::sync::{Mutex, OwnedRwLockReadGuard, RwLock};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/ui-state", get(ui_state).put(keep_ui_state))
        .route("/v2/engine/work", get(engine_work))
        .route("/v2/engine/stop-if-quiet", post(stop_if_quiet))
}

#[derive(Clone, Default)]
pub struct EngineStop {
    pub(crate) scheduler: std::sync::Arc<Mutex<()>>,
    pub(crate) id: uuid::Uuid,
    attempt: std::sync::Arc<Mutex<()>>,
    maintenance: std::sync::Arc<RwLock<()>>,
    pub(crate) token: CancellationToken,
    pub(crate) tasks: TaskTracker,
}

impl Control {
    pub(crate) async fn admit_maintenance(&self) -> anyhow::Result<OwnedRwLockReadGuard<()>> {
        let guard = self.app.engine_stop.maintenance.clone().read_owned().await;
        self.sessions.ensure_accepting()?;
        Ok(guard)
    }
}

impl EngineStop {
    pub(crate) fn new(store: &goblins_core::state::StateStore) -> Self {
        Self {
            id: uuid::Uuid::new_v4(),
            tasks: store.tasks.clone(),
            token: store.shutdown.clone(),
            ..Self::default()
        }
    }

    pub fn requested(&self) -> impl Future<Output = ()> + Send + 'static {
        self.token.clone().cancelled_owned()
    }

    pub async fn stop_after_tick(&self) {
        let _paused = self.scheduler.lock().await;
        self.token.cancel();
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
        UiStateError::Conflict => StatusCode::CONFLICT,
        UiStateError::Invalid(_) => StatusCode::BAD_REQUEST,
        UiStateError::State(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (status, Json(json!({ "error": error.to_string() }))).into_response()
}

fn kept(control: &Control) -> UiState {
    UiState::new(control.sessions.store.clone())
}

async fn ui_state(State(control): State<Control>) -> Response {
    match kept(&control).snapshot().await {
        Ok(entries) => Json(entries).into_response(),
        Err(error) => ui_failure(error),
    }
}

async fn keep_ui_state(State(control): State<Control>, Json(entry): Json<Change>) -> Response {
    match kept(&control).put(entry).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => ui_failure(error),
    }
}

async fn stop_if_quiet(State(control): State<Control>) -> Response {
    request_stop(&control, None).await
}

pub(crate) async fn request_stop(control: &Control, uninstall: Option<Confirmation>) -> Response {
    let stop = &control.app.engine_stop;
    let Ok(_attempt) = stop.attempt.try_lock() else {
        return refusal(
            StatusCode::SERVICE_UNAVAILABLE,
            "another stop is being decided",
        );
    };
    let _paused = stop.scheduler.lock().await;
    if stop.token.is_cancelled() {
        if uninstall.is_some() {
            return refusal(StatusCode::CONFLICT, "the engine is already stopping");
        }
        return Json(json!({ "stopping": stop.id })).into_response();
    }
    match work(control, true, uninstall.as_ref()).await {
        Ok((true, _)) => match uninstall {
            Some(choice) => (StatusCode::ACCEPTED, Json(json!({
                "backup":choice.path, "remove_data":choice.remove_data, "receipt":choice.receipt()
            }))).into_response(),
            None => Json(json!({ "stopping": stop.id })).into_response(),
        },
        Ok((false, mut busy)) => {
            busy["error"] = json!("the engine keeps running while work is running or queued");
            (StatusCode::CONFLICT, Json(busy)).into_response()
        }
        Err(error) => refusal(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}

async fn work(
    control: &Control,
    should_stop: bool,
    uninstall: Option<&Confirmation>,
) -> anyhow::Result<(bool, Value)> {
    control
        .app
        .chats
        .when_quiet(Path::new("/"), |turns| async move {
            let _admission = control.sessions.hold_admission().await;
            let maintenance = control.app.engine_stop.maintenance.try_write();
            let mut pending = goblins_core::engine_stop::in_flight(&control.sessions.store).await?;
            pending.retain(|entry| !turns.contains(entry));
            if maintenance.is_err() {
                pending.push("machine preparation, a landing or an agent operation is under way".into());
            }
            let messages = control.app.chats.pending_messages().await?;
            let resources = control.sessions.resources().await?;
            let is_quiet = pending.is_empty() && turns.is_empty()
                && messages.is_empty()
                && resources.active_jobs == 0
                && resources.queued_jobs == 0;
            if should_stop && is_quiet {
                if let Some(choice) = uninstall {
                    let mut planned = control.app.backups.uninstall.lock().await;
                    *planned = Some(choice.begin()?);
                }
                control.app.engine_stop.token.cancel();
            }
            Ok((
                is_quiet,
                json!({
                    "turns": turns.len(),
                    "queued_messages": messages.len(),
                    "active_jobs": resources.active_jobs,
                    "queued_jobs": resources.queued_jobs,
                    "waiting_for": turns.into_iter().chain(messages).chain(pending).collect::<Vec<_>>(),
                }),
            ))
        })
        .await
}

async fn engine_work(State(control): State<Control>) -> Response {
    match work(&control, false, None).await {
        Ok((_, counts)) => Json(counts).into_response(),
        Err(error) => refusal(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }
}
