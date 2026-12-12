use crate::{
    control::{ApiResult, Control},
    setup::{self, Prepared},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use goblins_core::{
    auto_update::UpdatePreferences,
    browser::InstallStatus,
    herdr::PINNED_VERSION,
    integrations::mcp_registry::pinned_package_version,
    owner_cards::record_updates,
    state::StateError,
    state::now_ms,
    updates::{
        self, AppReport, AppReportRefused, AutomaticPass, CurrentPart, Kind, Part, PendingUpdate,
        Sources, TerminalService, Unchecked, UpdateState, UpdatesReport,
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
    available_version: Option<String>,
}

async fn check(control: &Control) -> ApiResult<UpdatesReport> {
    let overview = control.app.agents.overview().await?;
    let programs = control.app.agents.read_programs(&overview.agents).await;
    let parts = &control.app.machine.parts;
    let core = parts
        .inspect(setup::herdr_core(control.sessions.runtime_version().await))
        .await;
    let chromium = control.app.sites.chromium();
    let status = chromium.status().await;
    let mut report = updates::check(Sources {
        app_version: env!("CARGO_PKG_VERSION"),
        agents: &overview.agents,
        programs: &programs,
        registry_source: overview.registry.source,
        terminal_service: match (&core.detail, core.is_current) {
            (Some(detail), None) if core.found => TerminalService::Silent(detail.clone()),
            (Some(detail), Some(false)) if parts.herdr_core.is_none() => {
                TerminalService::OtherVersion(detail.clone())
            }
            _ => TerminalService::Pinned,
        },
        checked_at_ms: now_ms(),
    });
    if core.is_current == Some(true) {
        report.current.push(CurrentPart {
            kind: Kind::TerminalService,
            id: core.id.into(),
            name: core.name.into(),
            part: Part::Program,
            version: PINNED_VERSION.into(),
        });
    } else if !core.found || core.is_current == Some(false) && parts.herdr_core.is_some() {
        let installed = core.version.as_deref();
        let is_staged = core.installed.as_deref() == Some(PINNED_VERSION);
        if parts.herdr_core.is_some() && core.is_current == Some(false) {
            report.updates.push(PendingUpdate {
                kind: Kind::TerminalService,
                id: core.id.into(),
                name: core.name.into(),
                part: Part::Program,
                installed_version: installed.unwrap_or("unknown").into(),
                available_version: PINNED_VERSION.into(),
                summary: "Open Code Goblins again to use the new version".into(),
                state: if is_staged {
                    UpdateState::Waiting
                } else {
                    UpdateState::Ready
                },
                reason: None,
                is_restart_required: true,
            });
        } else {
            report.unchecked.push(Unchecked {
                kind: Kind::TerminalService,
                id: core.id.into(),
                name: core.name.into(),
                part: Part::Program,
                installed_version: core.version,
                reason: core
                    .detail
                    .unwrap_or_else(|| format!("Requires {PINNED_VERSION}")),
            });
        }
    }
    if matches!(
        status,
        InstallStatus::DigestMismatch | InstallStatus::Failed(_)
    ) {
        report.updates.push(PendingUpdate {
            kind: Kind::Browser,
            id: "browser".into(),
            name: "Chromium".into(),
            part: Part::Program,
            installed_version: "unverified".into(),
            available_version: chromium.version().into(),
            summary: status.detail().into(),
            state: UpdateState::Ready,
            reason: None,
            is_restart_required: false,
        });
    } else if status == InstallStatus::Ready {
        report.current.push(CurrentPart {
            kind: Kind::Browser,
            id: "browser".into(),
            name: "Chromium".into(),
            part: Part::Program,
            version: chromium.version().into(),
        });
    } else {
        report.unchecked.push(Unchecked {
            kind: Kind::Browser,
            id: "browser".into(),
            name: "Chromium".into(),
            part: Part::Program,
            installed_version: None,
            reason: format!("{} (requires {})", status.detail(), chromium.version()),
        });
    }
    let catalog = control.app.catalog.catalog().await?;
    for server in catalog.document.mcp_servers {
        let version = pinned_package_version(&server).map(str::to_owned);
        report.unchecked.push(Unchecked {
            kind: Kind::Connector,
            id: server.id,
            name: server.label,
            part: Part::Program,
            installed_version: version,
            reason: "No update source was supplied with this connector".into(),
        });
    }
    Ok(report)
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

async fn install_part(
    control: &Control,
    update: &PendingUpdate,
    operation_id: &str,
) -> anyhow::Result<()> {
    let herdr = setup::herdr_core(control.sessions.runtime_version().await);
    let result = control
        .app
        .machine
        .parts
        .press_selected(
            operation_id,
            herdr,
            control.app.sites.chromium(),
            Some(update.kind),
        )
        .await?;
    match result {
        Prepared::Installed => Ok(()),
        Prepared::Failed { reason } | Prepared::Refused { reason } => {
            Err(StateError::Conflict(reason).into())
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    operation_id: String,
    offers: Option<Vec<Offer>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    kind: Kind,
    id: String,
    available_version: String,
}

async fn apply_all(
    State(c): State<Control>,
    Json(request): Json<Selection>,
) -> ApiResult<Json<UpdatesReport>> {
    c.app.away.owners_step("Updating agents").await?;
    let mut before = check(&c).await?;
    before.updates.retain(|row| row.state == UpdateState::Ready);
    if let Some(offers) = request.offers {
        let matches = |offer: &Offer, row: &PendingUpdate| {
            offer.kind == row.kind
                && offer.id == row.id
                && offer.available_version == row.available_version
        };
        if offers.len() > 1024
            || offers
                .iter()
                .any(|offer| !before.updates.iter().any(|row| matches(offer, row)))
        {
            return Err(
                StateError::Conflict("An offer changed. Check for updates again.".into()).into(),
            );
        }
        before
            .updates
            .retain(|row| offers.iter().any(|offer| matches(offer, row)));
    }
    let control = c.clone();
    let (refused, failures) = c
        .app
        .engine_stop
        .tasks
        .spawn(async move {
            let refused =
                updates::apply_all(&control.app.agents, &request.operation_id, &before.updates)
                    .await?;
            let mut failures = Vec::new();
            for update in before.updates {
                if matches!(update.kind, Kind::TerminalService | Kind::Browser)
                    && update.state == UpdateState::Ready
                    && let Err(error) = install_part(&control, &update, &request.operation_id).await
                {
                    failures.push(PendingUpdate {
                        state: UpdateState::Failed,
                        reason: Some(error.to_string()),
                        ..update
                    });
                }
            }
            Ok::<_, anyhow::Error>((refused, failures))
        })
        .await??;
    let mut report = check(&c).await?;
    updates::note_refusals(&mut report, refused);
    for failure in failures {
        report.updates.retain(|row| row.kind != failure.kind);
        report.unchecked.retain(|row| row.kind != failure.kind);
        report.updates.push(failure);
    }
    c.app.last_app_update.note(&mut report);
    record_updates(&c.sessions.store, &report).await?;
    Ok(Json(report))
}

fn refused(status: StatusCode, message: String) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

async fn apply(
    State(c): State<Control>,
    Path((kind, id)): Path<(String, String)>,
    Json(request): Json<Operation>,
) -> ApiResult<Response> {
    let Some(kind) = Kind::parse(&kind) else {
        return Ok(refused(
            StatusCode::BAD_REQUEST,
            format!("{kind} is not a kind of part Goblins updates"),
        ));
    };
    match kind {
        Kind::Agent => {}
        Kind::App => {
            return Ok(refused(
                StatusCode::CONFLICT,
                "the app's signed update is applied from the desktop app's Update Code Goblins menu item".into(),
            ));
        }
        Kind::Browser | Kind::TerminalService if request.available_version.is_some() => {
            c.app.away.owners_step("Updating a dependency").await?;
            let offered = check(&c).await?.updates.into_iter().find(|row| {
                row.kind == kind
                    && row.id == id
                    && row.state == UpdateState::Ready
                    && Some(&row.available_version) == request.available_version.as_ref()
            });
            let Some(mut update) = offered else {
                return Ok(refused(
                    StatusCode::CONFLICT,
                    "This offer changed. Check for updates again.".into(),
                ));
            };
            let control = c.clone();
            let installed = c
                .app
                .engine_stop
                .tasks
                .spawn(async move {
                    install_part(&control, &update, &request.operation_id).await?;
                    update
                        .installed_version
                        .clone_from(&update.available_version);
                    Ok::<_, anyhow::Error>(update)
                })
                .await??;
            return Ok(Json(json!({ "update": installed })).into_response());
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
        .spawn(async move {
            updates::apply_agent(
                &agents,
                &id,
                &request.operation_id,
                request.available_version.as_deref(),
            )
            .await
        })
        .await??;
    if let Err(error) = report(State(c)).await {
        eprintln!(
            "updates: could not refresh cards after applying the update: {:#}",
            error.0
        );
    }
    Ok(Json(applied).into_response())
}
