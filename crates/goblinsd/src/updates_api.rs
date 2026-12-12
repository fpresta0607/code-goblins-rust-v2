use crate::control::{ApiResult, Control};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::{
    auto_update::UpdatePreferences,
    herdr::{HerdrError, PINNED_VERSION},
    owner_cards::record_updates,
    state::now_ms,
    updates::{
        self, AppReport, AppReportRefused, AutomaticPass, Kind, Sources, TerminalService,
        UpdatesReport,
    },
};
use serde::Deserialize;
use serde_json::json;

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/updates", get(report))
        .route("/v2/updates/apply", post(apply_all))
        .route("/v2/updates/{kind}/{id}/apply", post(apply))
        .route("/v2/updates/app/report", post(app_report))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Operation {
    operation_id: String,
}

async fn check(control: &Control) -> ApiResult<UpdatesReport> {
    let overview = control.app.agents.overview().await?;
    let programs = control.app.agents.read_programs(&overview.agents).await;
    let terminal_service = match control.sessions.runtime_version().await {
        Ok(_) => TerminalService::Pinned,
        Err(HerdrError::Incompatible { reason, .. }) => TerminalService::OtherVersion(reason),
        Err(error) => TerminalService::Silent(error.to_string()),
    };
    Ok(updates::check(Sources {
        app_version: env!("CARGO_PKG_VERSION"),
        agents: &overview.agents,
        programs: &programs,
        registry_source: overview.registry.source,
        terminal_service,
        checked_at_ms: now_ms(),
    }))
}

pub fn tick(control: &Control) {
    let Some(claim) = control.app.update_checks.claim(now_ms()) else {
        return;
    };
    let pass = control.clone();
    control.app.engine_stop.tasks.spawn(async move {
        let _claim = claim;
        match check_and_apply(&pass).await {
            Ok(pass) => {
                for applied in pass.applied {
                    eprintln!(
                        "updates: {} {} was applied by itself",
                        applied.update.id, applied.update.available_version
                    );
                }
                for refused in pass.refused {
                    eprintln!(
                        "updates: {} was not updated by itself: {}",
                        refused.update.id, refused.error
                    );
                }
                if let Some(reason) = pass.stopped {
                    eprintln!("updates: the automatic pass stopped: {reason}");
                }
            }
            Err(error) => eprintln!("updates: {error:#}"),
        }
    });
}

const AUTOMATIC_OFF: &str = "automatic updates were turned off";
const AUTOMATIC_STEP: &str = "Updating agents by themselves";

pub async fn may_update_by_itself(control: &Control) -> Result<(), String> {
    let preference = UpdatePreferences::new(control.sessions.store.clone())
        .get()
        .await
        .map_err(|error| error.to_string())?;
    if !preference.is_automatic {
        return Err(AUTOMATIC_OFF.to_owned());
    }
    control
        .app
        .away
        .owners_step(AUTOMATIC_STEP)
        .await
        .map_err(|error| error.to_string())
}

pub async fn check_and_apply(control: &Control) -> anyhow::Result<AutomaticPass> {
    let mut report = check(control).await.map_err(|error| error.0)?;
    let preference = UpdatePreferences::new(control.sessions.store.clone())
        .get()
        .await?;
    if !preference.is_automatic {
        record_updates(&control.sessions.store, &report).await?;
        let pass = AutomaticPass::default();
        control.app.automatic_refusals.record(&pass);
        return Ok(pass);
    }
    control.app.away.owners_step(AUTOMATIC_STEP).await?;
    let pass = updates::apply_automatically(&control.app.agents, &report, preference, || {
        may_update_by_itself(control)
    })
    .await;
    control.app.automatic_refusals.record(&pass);
    report.updates.retain(|update| {
        !pass.applied.iter().any(|applied| {
            applied.update.kind == update.kind
                && applied.update.id == update.id
                && applied.update.part == update.part
        })
    });
    control.app.automatic_refusals.note(&mut report);
    record_updates(&control.sessions.store, &report).await?;
    Ok(pass)
}

async fn report(State(c): State<Control>) -> ApiResult<Json<UpdatesReport>> {
    let mut report = check(&c).await?;
    c.app.automatic_refusals.note(&mut report);
    c.app.last_app_update.note(&mut report);
    record_updates(&c.sessions.store, &report).await?;
    Ok(Json(report))
}

async fn app_report(State(c): State<Control>, Json(record): Json<AppReport>) -> Response {
    match record.check(env!("CARGO_PKG_VERSION")) {
        Ok(()) => {
            c.app.last_app_update.record(record.clone());
            Json(json!({ "recorded": record })).into_response()
        }
        Err(refusal @ AppReportRefused::Invalid(_)) => {
            refused(StatusCode::UNPROCESSABLE_ENTITY, refusal.to_string())
        }
        Err(refusal @ AppReportRefused::OtherEngine(_)) => {
            refused(StatusCode::CONFLICT, refusal.to_string())
        }
    }
}

async fn apply_all(
    State(c): State<Control>,
    Json(request): Json<Operation>,
) -> ApiResult<Json<UpdatesReport>> {
    c.app.away.owners_step("Updating agents").await?;
    let agents = c.app.agents.clone();
    let refused = c
        .app
        .engine_stop
        .tasks
        .spawn(async move { updates::apply_all(&agents, &request.operation_id).await })
        .await??;
    let mut report = check(&c).await?;
    updates::note_refusals(&mut report, refused);
    record_updates(&c.sessions.store, &report).await?;
    Ok(Json(report))
}

fn refused(status: StatusCode, message: String) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Apply {
    operation_id: String,
    program_version: Option<String>,
}

async fn apply(
    State(c): State<Control>,
    Path((kind, id)): Path<(String, String)>,
    Json(request): Json<Apply>,
) -> ApiResult<Response> {
    let Some(kind) = Kind::parse(&kind) else {
        return Ok(refused(
            StatusCode::BAD_REQUEST,
            format!("{kind} is not a kind of part Goblins updates"),
        ));
    };
    if let Some(version) = request.program_version {
        if kind != Kind::Agent {
            return Ok(refused(
                StatusCode::BAD_REQUEST,
                "Only an agent has a program update".into(),
            ));
        }
        c.app.away.owners_step("Updating an agent program").await?;
        let agents = c.app.agents.clone();
        let installed = c
            .app
            .engine_stop
            .tasks
            .spawn(async move {
                agents
                    .update_owner_program(&id, &request.operation_id, &version)
                    .await?;
                Ok::<_, goblins_core::agents::AgentError>(version)
            })
            .await??;
        let _ = report(State(c)).await?;
        return Ok(Json(json!({"installed_version": installed})).into_response());
    }
    match kind {
        Kind::Agent => {}
        Kind::App => {
            return Ok(refused(
                StatusCode::CONFLICT,
                "the app's signed update is applied from the desktop app's Update Code Goblins menu item".into(),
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
    let applied = c
        .app
        .engine_stop
        .tasks
        .spawn(async move { updates::apply_agent(&agents, &id, &request.operation_id).await })
        .await??;
    if let Err(error) = report(State(c)).await {
        eprintln!(
            "updates: could not refresh cards after applying the update: {:#}",
            error.0
        );
    }
    Ok(Json(applied).into_response())
}
