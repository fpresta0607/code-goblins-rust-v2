use crate::control::Control;
use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::{backup, uninstall};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};
use tokio::sync::Mutex;

const REMEMBERED_BACKUPS: usize = 32;
const MAX_OPERATION_ID: usize = 128;
const READ_WHILE_RUNNING: &str = "This list was read while Goblins runs. The uninstall reads it again once Goblins has quit, and it removes nothing before it has taken and checked a new backup.";

#[derive(Default)]
pub struct Backups {
    taken: Mutex<VecDeque<Taken>>,
    pub(crate) uninstall: Mutex<Option<Uninstall>>,
}

struct Taken {
    operation_id: String,
    requested: PathBuf,
    reply: Value,
}

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/storage/backup", post(take_backup))
        .route("/v2/storage/uninstall-plan", get(uninstall_plan))
        .route("/v2/storage/uninstall", post(uninstall_after_stop))
}

pub enum Refusal {
    Invalid(String),
    Conflict(String),
    Failed(String),
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Refusal::Invalid(message) => (StatusCode::BAD_REQUEST, message),
            Refusal::Conflict(message) => (StatusCode::CONFLICT, message),
            Refusal::Failed(message) => (StatusCode::INTERNAL_SERVER_ERROR, message),
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

fn failed(error: impl std::fmt::Display) -> Refusal {
    Refusal::Failed(format!("{error:#}"))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BackupRequest {
    operation_id: String,
    path: String,
}

fn is_operation_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_OPERATION_ID
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

async fn take_backup(
    State(control): State<Control>,
    Json(request): Json<BackupRequest>,
) -> Result<Json<Value>, Refusal> {
    if !is_operation_id(&request.operation_id) {
        return Err(Refusal::Invalid(
            "the operation is not an identifier".into(),
        ));
    }
    let requested = PathBuf::from(&request.path);
    let mut taken = control.app.backups.taken.lock().await;
    if let Some(done) = taken
        .iter()
        .find(|done| done.operation_id == request.operation_id)
    {
        return if done.requested == requested {
            Ok(Json(done.reply.clone()))
        } else {
            Err(Refusal::Conflict(format!(
                "the operation {} already wrote a backup to {}",
                request.operation_id,
                done.requested.display()
            )))
        };
    }
    let state_dir = control.sessions.state_dir.canonicalize().map_err(failed)?;
    let destination = destination(&requested, &state_dir)?;
    let copied_from = state_dir.clone();
    let written = tokio::task::spawn_blocking(move || backup::write(&copied_from, &destination))
        .await
        .map_err(failed)?
        .map_err(failed)?;
    let bytes: u64 = written.manifest.files.iter().map(|file| file.bytes).sum();
    let reply = json!({
        "operation_id": request.operation_id,
        "backup": written.directory,
        "state_dir": state_dir,
        "bytes": bytes,
        "files": written.manifest.files,
        "created_at_ms": written.manifest.created_at_ms,
        "format_version": written.manifest.format_version,
        "left_out": written.left_out,
        "keys": backup::KEYS,
    });
    taken.push_back(Taken {
        operation_id: request.operation_id,
        requested,
        reply: reply.clone(),
    });
    while taken.len() > REMEMBERED_BACKUPS {
        taken.pop_front();
    }
    Ok(Json(reply))
}

fn destination(requested: &Path, state_dir: &Path) -> Result<PathBuf, Refusal> {
    if !requested.is_absolute() {
        return Err(Refusal::Invalid(
            "name the backup folder by its full path, starting at /".into(),
        ));
    }
    let is_plain = requested
        .components()
        .all(|component| matches!(component, Component::RootDir | Component::Normal(_)));
    let (Some(name), Some(parent), true) = (requested.file_name(), requested.parent(), is_plain)
    else {
        return Err(Refusal::Invalid(
            "name a new folder for the backup, with no . or .. in its path".into(),
        ));
    };
    match std::fs::symlink_metadata(requested) {
        Ok(_) => {
            return Err(Refusal::Conflict(format!(
                "{} already exists; a backup is written to a new folder and never over anything",
                requested.display()
            )));
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(Refusal::Invalid(format!(
                "{} could not be checked: {error}",
                requested.display()
            )));
        }
    }
    let missing = || {
        Refusal::Invalid(format!(
            "the folder the backup goes in does not exist: {}",
            parent.display()
        ))
    };
    let parent = parent.canonicalize().map_err(|_| missing())?;
    if !parent.is_dir() {
        return Err(missing());
    }
    if parent.starts_with(state_dir) {
        return Err(Refusal::Invalid(format!(
            "a backup cannot be written inside the Goblins state it copies; choose a folder outside {}",
            state_dir.display()
        )));
    }
    Ok(parent.join(name))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanRequest {
    #[serde(default)]
    remove_data: bool,
}

async fn uninstall_plan(
    State(control): State<Control>,
    Query(request): Query<PlanRequest>,
) -> Result<Json<Value>, Refusal> {
    let state_dir = control.sessions.state_dir.canonicalize().map_err(failed)?;
    let request = uninstall::Request {
        state_dir: state_dir.clone(),
        install_dir: installed_beside_this_program(),
        remove_data: request.remove_data,
    };
    let plan =
        uninstall::plan_while_running(&request, &control.sessions.store, &control.app.projects)
            .await
            .map_err(failed)?;
    let mut notes = plan.notes.clone();
    notes.push(READ_WHILE_RUNNING.into());
    Ok(Json(json!({
        "state_dir": state_dir,
        "install_dir": plan.install_dir(),
        "remove_data": request.remove_data,
        "removes": plan.removes,
        "keeps": plan.keeps,
        "notes": notes,
    })))
}

fn installed_beside_this_program() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?.canonicalize().ok()?;
    uninstall::install_root_for(&program)
}

pub struct Uninstall {
    pub backup: PathBuf,
    pub remove_data: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirmation {
    path: PathBuf,
    remove_data: bool,
    confirm: bool,
}

async fn uninstall_after_stop(
    State(control): State<Control>,
    Json(choice): Json<Confirmation>,
) -> Result<Response, Refusal> {
    if !choice.confirm {
        return Err(Refusal::Invalid("confirm the uninstall first".into()));
    }
    let backup = destination(&choice.path, &control.sessions.state_dir)?;
    if installed_beside_this_program().is_some_and(|root| backup.starts_with(root)) {
        return Err(Refusal::Invalid(
            "choose a backup outside the installed programs".into(),
        ));
    }
    Ok(crate::engine_api::request_stop(
        &control,
        Some(Uninstall {
            backup,
            remove_data: choice.remove_data,
        }),
    )
    .await)
}
