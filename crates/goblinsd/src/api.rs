//! Project, chat, integration, gate, and viewer endpoints for Home.

use crate::{
    application::{CreateChat, TaskRequest, TerminalTicket},
    control::{ApiResult, Control},
    phone::{ArrivedOnPhone, PhoneCaller},
};
use anyhow::{Context, ensure};
use aws_lc_rs::hmac;
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, Path, Query, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode},
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
    routing::{delete, get, post, put},
};
use futures_util::{SinkExt, StreamExt};
use goblins_core::{
    bridge::AgentToolCall,
    decided_by::{self, Client, Decision},
    gates::{CommitRequest, MergeRequest, RunGate, SaveFile, ShipRequest},
    harness::{
        ApprovalMode, ChatRecord, CommandRequest, DecisionScope, HarnessError, QueueAction,
        SandboxMode, TakeoverRequest, TurnRequest,
    },
    integrations::{CatalogDocument, IntegrationError, RouteRequest, mcp_registry},
    mcp::{McpCallRecord, McpCallRequest},
    portfolio_queue::{PlanSpec, ProposalDecision, ProposalStatus, ReviseRequest},
    projects::{AddNote, ContextEntry, NoteAuthor, NoteWriter, RegisterProject, WriteContext},
    terminal::{self, TerminalInput, TerminalOutput},
    worker_ledger::{EnrollmentTicket, WorkerEnrollment},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    convert::Infallible,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const LAUNCH_BODY_LIMIT: usize = 256;
const MAX_DESKTOP_TICKETS: usize = 128;
const MAX_PHONE_TICKETS: usize = 16;
const ENGINE_PROOF_CONTEXT: &[u8] = b"goblins-engine-proof:";

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/doctor", get(doctor))
        .route(
            "/v2/projects/{id}/speech",
            get(speech_history)
                .post(recognize_speech)
                .layer(DefaultBodyLimit::max(goblins_core::speech::MAX_WAV_BYTES)),
        )
        .route(
            "/v2/projects/{id}/speech/{entry}/delete",
            post(delete_speech),
        )
        .route("/v2/acp/registry", get(acp_registry))
        .route("/v2/setup", get(setup_status))
        .route("/v2/setup/prepare", post(prepare_setup))
        .route("/v2/setup/parts", post(prepare_parts))
        .route("/v2/agents", get(agents))
        .route("/v2/agents/{id}", get(agent))
        .route("/v2/agents/{id}/models", get(agent_models))
        .route("/v2/agents/{id}/install", post(install_agent))
        .route("/v2/agents/{id}/probe", post(probe_agent))
        .route("/v2/agents/{id}/update", post(update_agent))
        .route("/v2/agents/{id}/sign-in", post(sign_in_agent))
        .route("/v2/agents/{id}/sign-in-link", get(sign_in_link))
        .route("/v2/agents/{id}/tool-pictures", post(record_tool_pictures))
        .route("/v2/tool-stores", get(tool_stores).post(add_tool_store))
        .route("/v2/tool-stores/remove", post(remove_tool_store))
        .route("/v2/acp/permissions", get(acp_permissions))
        .route(
            "/v2/chats/{id}/turns/{turn}/permissions/{request}",
            post(decide_acp_permission),
        )
        .route("/v2/playbooks", get(playbooks))
        .route("/v2/portfolio/ceo", get(ceo).post(bind_ceo))
        .route("/v2/portfolio/ceo/setup", post(setup_ceo))
        .route("/v2/portfolio/ceo/start", post(start_ceo))
        .route("/v2/portfolio/ceo/successor", post(succeed_ceo))
        .route("/v2/portfolio/proposals", get(portfolio_proposals))
        .route("/v2/portfolio/proposals/{id}", get(portfolio_proposal))
        .route(
            "/v2/portfolio/proposals/{id}/approve",
            post(approve_portfolio_proposal),
        )
        .route(
            "/v2/portfolio/proposals/{id}/decline",
            post(decline_portfolio_proposal),
        )
        .route(
            "/v2/portfolio/proposals/{id}/revise",
            post(revise_portfolio_proposal),
        )
        .route(
            "/v2/portfolio/plans",
            get(portfolio_plans).post(submit_portfolio_plan),
        )
        .route("/v2/portfolio/plans/{id}/stop", post(stop_portfolio_plan))
        .route("/v2/portfolio/overlaps/{id}/decide", post(decide_overlap))
        .route("/v2/workers/enrollments", post(issue_worker_enrollment))
        .route("/v2/workers/{id}/revoke", post(revoke_worker))
        .route("/v2/mobile/devices", get(mobile_devices))
        .route("/v2/mobile/pairing", post(mobile_pairing))
        .route("/v2/mobile/pairing/ceo", post(mobile_ceo_pairing))
        .route("/v2/mobile/devices/{id}/revoke", post(mobile_revoke))
        .route("/v2/orchestration/current", get(orchestration_current))
        .route("/v2/orchestration/history", get(orchestration_history))
        .route("/v2/orchestration/stream", get(orchestration_stream))
        .route(
            "/v2/orchestration/diagnostics",
            get(orchestration_diagnostics),
        )
        .route("/v2/questions", get(questions).post(ask_question))
        .route(
            "/v2/projects/{project}/questions/{id}/answer",
            post(answer_question),
        )
        .route("/v2/tasks", get(tasks).post(create_task))
        .route("/v2/projects/{id}/task-skills", get(task_skills))
        .route("/v2/tasks/{id}", get(task))
        .route("/v2/tasks/{id}/checks", get(task_checks))
        .route("/v2/tasks/{id}/context", get(task_context))
        .route("/v2/tasks/{id}/edits", get(task_edits))
        .route("/v2/projects/{id}/rules", get(project_rules))
        .route(
            "/v2/projects/{id}/rules/decisions",
            post(record_rule_decision),
        )
        .route("/v2/tasks/{id}/cancel", post(cancel_task))
        .route("/v2/tasks/{id}/resume", post(resume_task))
        .route("/v2/tasks/{id}/cleanup", post(cleanup_task))
        .route("/v2/tasks/{id}/land", post(land_task))
        .route("/v2/merge-train", get(merge_train))
        .route("/v2/projects/{id}/merge-train/hold", post(hold_merge_train))
        .route(
            "/v2/projects/{id}/merge-train/release",
            post(release_merge_train),
        )
        .route("/v2/merge-train/{id}", get(merge_train_entry))
        .route(
            "/v2/merge-train/{id}/remove",
            post(remove_merge_train_entry),
        )
        .route("/v2/projects", get(projects).post(register_project))
        .route(
            "/v2/projects/{id}/quick-connect/ssh",
            get(ssh_hosts).post(register_ssh),
        )
        .route(
            "/v2/projects/{id}/quick-connect/ssh/{host}/open",
            post(open_ssh),
        )
        .route(
            "/v2/projects/{id}/quick-connect/ssh/{host}/revoke",
            post(revoke_ssh),
        )
        .route("/v2/projects/{id}/quick-connect/workers", get(worker_hosts))
        .route(
            "/v2/quick-connect/workers/{id}/revoke",
            post(revoke_quick_connect_worker),
        )
        .route("/v2/projects/{id}/files", get(files))
        .route("/v2/projects/{id}/file", get(file).post(save_file))
        .route("/v2/projects/{id}/permissions", get(project_permissions))
        .route("/v2/projects/{id}/image", get(project_image))
        .route("/v2/projects/{id}/changes", get(changes))
        .route("/v2/projects/{id}/history", get(history))
        .route("/v2/projects/{id}/history/{commit}", get(commit_diff))
        .route("/v2/projects/{id}/history/{commit}/file", get(commit_file))
        .route(
            "/v2/projects/{id}/notes",
            get(project_notes).post(add_project_note),
        )
        .route(
            "/v2/projects/{id}/repository-index",
            get(search_repository_index).post(refresh_repository_index),
        )
        .route(
            "/v2/projects/{id}/repository-index/semantic",
            post(refresh_semantic_index),
        )
        .route(
            "/v2/projects/{id}/repository-index/clear",
            post(clear_repository_index),
        )
        .route(
            "/v2/projects/{id}/context",
            get(context).post(write_context),
        )
        .route("/v2/projects/{id}/context/{note}", delete(delete_context))
        .route(
            "/v2/projects/{id}/worktrees",
            get(worktrees).post(create_worktree),
        )
        .route(
            "/v2/projects/{id}/worktrees/{worktree}/remove",
            post(remove_worktree),
        )
        .route("/v2/context/search", get(search_context))
        .route("/v2/catalog", get(catalog).post(replace_catalog))
        .route(
            "/v2/mcp/import",
            post(import_mcp).layer(DefaultBodyLimit::max(4 * mcp_registry::MAX_MANIFEST_BYTES)),
        )
        .route("/v2/route", post(route))
        .route("/v2/dispatch/quotas", get(dispatch_quotas))
        .route("/v2/chats", get(chats).post(create_chat))
        .route("/v2/chats/{id}", get(chat))
        .route(
            "/v2/chats/{id}/outside-sandbox",
            post(grant_outside_sandbox),
        )
        .route("/v2/chats/{id}/permission-mode", post(set_permission_mode))
        .route("/v2/chats/{id}/commands", post(run_owner_command))
        .route(
            "/v2/chats/{id}/attachments/{key}",
            get(attachment_picture)
                .post(upload_attachment)
                .layer(DefaultBodyLimit::max(
                    goblins_core::attachments::MAX_FILE_BYTES,
                )),
        )
        .route("/v2/chats/{id}/turns", post(turn))
        .route("/v2/chats/{id}/queue", post(queue_message))
        .route("/v2/chats/{id}/queue/{message}", post(queue_action))
        .route("/v2/chats/{id}/takeover", post(takeover))
        .route("/v2/chats/{id}/takeovers", get(takeovers))
        .route(
            "/v2/chats/{id}/takeovers/{takeover}/cancel",
            post(cancel_takeover),
        )
        .route("/v2/chats/{id}/turns/{turn}/events", get(turn_events))
        .route(
            "/v2/chats/{id}/turns/{turn}/agui",
            get(crate::agui::observe),
        )
        .route("/v2/chats/{id}/turns/{turn}/steer", post(steer_turn))
        .route("/v2/agui", post(crate::agui::run))
        .route("/v2/chats/{id}/turns/{turn}/cancel", post(cancel_turn))
        .route("/v2/projects/{id}/gates", get(gates).post(run_gate))
        .route("/v2/projects/{id}/gates/{gate}", get(gate))
        .route("/v2/projects/{id}/gates/{gate}/cancel", post(cancel_gate))
        .route("/v2/projects/{id}/commit", post(commit))
        .route("/v2/projects/{id}/commit/{operation}", get(commit_status))
        .route("/v2/projects/{id}/merge", post(merge))
        .route("/v2/projects/{id}/merge/{operation}", get(merge_status))
        .route("/v2/projects/{id}/ship", post(ship))
        .route("/v2/projects/{id}/ship/{operation}", get(ship_status))
        .route("/v2/mcp/operations", get(mcp_operations))
        .route(
            "/v2/mcp/servers/{id}/operations/{operation}",
            get(mcp_operation),
        )
        .route("/v2/mcp/servers/{id}/tools", get(mcp_tools))
        .route("/v2/mcp/servers/{id}/tools/{tool}", post(mcp_call))
        .route("/v2/mcp/servers/{id}/disconnect", post(mcp_disconnect))
        .route("/v2/approvals", get(approvals))
        .route("/v2/approvals/{id}/decide", post(decide))
        .route("/v2/browser/{id}/action", post(browser))
        .route("/v2/agent/tools/call", post(agent_tool))
        .route("/v2/shows", get(shows))
        .route("/v2/shows/pictures/{sha256}", get(show_picture))
        .route("/v2/shows/quiet", put(quiet_shows))
        .route("/v2/launch-code", post(launch_code))
        .route(
            "/v2/launch",
            post(launch).layer(DefaultBodyLimit::max(LAUNCH_BODY_LIMIT)),
        )
        .route(
            "/v2/engine-proof",
            post(engine_proof).layer(DefaultBodyLimit::max(LAUNCH_BODY_LIMIT)),
        )
        .route(
            crate::engine_challenge::PATH,
            post(engine_challenge).layer(DefaultBodyLimit::max(LAUNCH_BODY_LIMIT)),
        )
        .route("/v2/sessions/{id}/terminal/ticket", post(terminal_ticket))
        .route("/v2/sessions/{id}/terminal/ws", get(terminal_ws))
}

async fn ssh_hosts(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"hosts":c.app.ssh.list(&id).await?})))
}

async fn register_ssh(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(profile): Json<goblins_core::integrations::ssh::SshProfile>,
) -> ApiResult<Json<Value>> {
    c.app.ssh.register(&id, profile).await?;
    Ok(Json(json!({"hosts":c.app.ssh.list(&id).await?})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenSsh {
    operation_id: String,
}

async fn open_ssh(
    State(c): State<Control>,
    Path((id, host)): Path<(String, String)>,
    Json(request): Json<OpenSsh>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"session":c.app.ssh.connect(&id,&host,request.operation_id).await?}),
    ))
}

async fn revoke_ssh(
    State(c): State<Control>,
    Path((id, host)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    c.app.ssh.revoke(&id, &host).await?;
    Ok(Json(
        json!({"revoked":true,"running_sessions_changed":false}),
    ))
}

async fn worker_hosts(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    c.app.projects.get(&id).await?;
    Ok(Json(
        json!({"workers":c.app.workers.inventory(id).await?,"transport_available":false}),
    ))
}

async fn revoke_quick_connect_worker(
    State(c): State<Control>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    c.app.workers.revoke(id).await?;
    Ok(Json(json!({"revoked":true,"process_stop_confirmed":false})))
}

async fn speech_history(
    State(c): State<Control>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    c.app.projects.get(&id).await?;
    Ok(Json(json!({
        "status":c.app.speech.status(),
        "entries":c.app.speech.history(id).await?
    })))
}

async fn recognize_speech(
    State(c): State<Control>,
    Path(id): Path<String>,
    headers: HeaderMap,
    wav: Bytes,
) -> ApiResult<Json<Value>> {
    c.app.projects.get(&id).await?;
    if headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        != Some("audio/wav")
    {
        return Err(anyhow::anyhow!("expected audio/wav").into());
    }
    Ok(Json(
        json!({"entry":c.app.speech.recognize(id,&wav).await?}),
    ))
}

async fn delete_speech(
    State(c): State<Control>,
    Path((id, entry)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    c.app.away.owners_step("Deleting dictation history").await?;
    c.app.projects.get(&id).await?;
    c.app.speech.delete(id, entry).await?;
    Ok(Json(json!({"deleted":true})))
}

async fn acp_registry(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    let agents = match client {
        Client::Phone { .. } => {
            crate::acp_registry::listings(c.app.agents.registry_agents().await?)
        }
        Client::Desktop => crate::acp_registry::discover().await?,
    };
    Ok(Json(json!({"agents": agents})))
}

/// Every dependency as found or missing with its version, whether a CEO is
/// assigned, and how many projects are registered.
async fn setup_status(State(c): State<Control>) -> ApiResult<Json<Value>> {
    let (dependencies, preparation) = machine_report(&c).await?;
    let ceo = c.app.portfolio.ceo().await?;
    Ok(Json(json!({
        "dependencies": dependencies,
        "preparation": preparation,
        "ceo": {
            "assigned": ceo.is_some(),
            "project_id": ceo.as_ref().map(|ceo| &ceo.project_id),
            "chat_id": ceo.as_ref().map(|ceo| &ceo.chat_id)
        },
        "projects": {"registered": c.app.projects.list().await?.len()}
    })))
}

async fn machine_report(
    c: &Control,
) -> ApiResult<(Vec<crate::setup::Dependency>, Vec<crate::setup::Step>)> {
    let (mut dependencies, preparation) = c
        .app
        .machine
        .report(
            c.sessions.runtime_version().await,
            c.app.sites.chromium().executable(),
        )
        .await;
    dependencies.push(crate::setup::keyring(goblins_core::secrets::Host::running()?).await);
    Ok((dependencies, preparation))
}

async fn prepare_parts(
    State(c): State<Control>,
    Json(request): Json<Operation>,
) -> ApiResult<Json<Value>> {
    c.app
        .away
        .owners_step("Installing Herdr Core and the browser")
        .await?;
    let (app, sessions) = (c.app.clone(), c.sessions.clone());
    let prepared = tokio::spawn(async move {
        let herdr = sessions.runtime_version().await;
        app.machine
            .press_parts(
                &request.operation_id,
                herdr,
                app.sites.chromium().executable(),
            )
            .await
    })
    .await??;
    let (dependencies, preparation) = machine_report(&c).await?;
    Ok(Json(json!({
        "prepared": prepared,
        "dependencies": dependencies,
        "preparation": preparation
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PrepareSetup {
    step: String,
}

async fn prepare_setup(
    State(c): State<Control>,
    Json(request): Json<PrepareSetup>,
) -> ApiResult<Json<Value>> {
    c.app
        .away
        .owners_step("Installing the programs Goblins needs")
        .await?;
    let prepared = c.app.machine.prepare(&request.step).await?;
    Ok(Json(json!({ "prepared": prepared })))
}

async fn agents(State(c): State<Control>) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(c.app.agents.overview().await?)?))
}

async fn agent_models(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(c.app.agents.models(&id).await?)?))
}

async fn agent(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({
        "agent": c.app.agents.status(&id).await?,
        "installs": c.app.agents.installs(&id).await?,
        "events": c.app.agents.events(&id, 50).await?
    })))
}

async fn install_agent(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(request): Json<Operation>,
) -> ApiResult<Json<Value>> {
    c.app.away.owners_step("Installing an agent").await?;
    let agents = c.app.agents.clone();
    // The install runs to its end even when the request is abandoned, so a
    // closed window cannot leave it half done.
    let status = c
        .app
        .engine_stop
        .tasks
        .spawn(async move { agents.install(&id, &request.operation_id).await })
        .await??;
    Ok(Json(json!({"agent": status})))
}

async fn update_agent(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(request): Json<Operation>,
) -> ApiResult<Json<Value>> {
    c.app.away.owners_step("Updating an agent").await?;
    let agents = c.app.agents.clone();
    let status = c
        .app
        .engine_stop
        .tasks
        .spawn(async move { agents.update(&id, &request.operation_id).await })
        .await??;
    Ok(Json(json!({"agent": status})))
}

async fn probe_agent(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let agents = c.app.agents.clone();
    let status = c
        .app
        .engine_stop
        .tasks
        .spawn(async move { agents.probe(&id).await })
        .await??;
    Ok(Json(json!({"agent": status})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignInAgent {
    operation_id: String,
    #[serde(default)]
    method_id: Option<String>,
    #[serde(default)]
    account_id: Option<String>,
}

async fn sign_in_agent(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(request): Json<SignInAgent>,
) -> ApiResult<Json<Value>> {
    c.app.away.owners_step("Signing an agent in").await?;
    let agents = c.app.agents.clone();
    let account = request
        .account_id
        .unwrap_or_else(|| goblins_core::agents::FIRST_ACCOUNT.to_owned());
    let signed = c
        .app
        .engine_stop
        .tasks
        .spawn(async move {
            agents
                .sign_in_account(
                    &id,
                    &account,
                    &request.operation_id,
                    request.method_id.as_deref(),
                )
                .await
        })
        .await??;
    let mut reply = json!({
        "agent": signed.agent,
        "sign_in": {
            "outcome": signed.outcome,
            "method_id": signed.method_id,
            "session_id": signed.session_id
        },
        "methods": signed.methods
    });
    if let Some(account) = signed.account {
        reply["account"] = json!({"id": account.id, "state": account.state});
    }
    Ok(Json(reply))
}

async fn sign_in_link(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"link": c.app.agents.sign_in_link(&id).await?})))
}

async fn acp_permissions(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    let mut permissions = c.app.chats.permissions().await?;
    if matches!(client, Client::Phone { .. }) {
        let visible = c.app.chats.sandboxed_chat_ids().await?;
        permissions
            .retain(|card| visible.contains(&card.chat_id) && !card.request.is_outside_sandbox);
    }
    Ok(Json(json!({"permissions":permissions})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PermissionAnswer {
    option_index: Option<usize>,
    #[serde(default)]
    scope: DecisionScope,
}

async fn decide_acp_permission(
    State(c): State<Control>,
    Path((id, turn, request)): Path<(String, String, String)>,
    Extension(client): Extension<Client>,
    Json(answer): Json<PermissionAnswer>,
) -> ApiResult<Json<Value>> {
    c.check_chat_access(&id, &client).await?;
    let decision = goblins_core::harness::PermissionDecision {
        option_index: answer.option_index,
    };
    let decision = c
        .app
        .chats
        .decide_permission(&id, &turn, &request, decision, answer.scope, client)
        .await?;
    let decided_by = decided_by::recorded(
        &c.sessions.store,
        Decision::Permission,
        &[&id, &turn, &request],
    )
    .await?;
    Ok(Json(json!({
        "decision":decision,
        "decided_by":decided_by,
        "provider_execution_confirmed":false
    })))
}

async fn ceo(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    if matches!(client, Client::Phone { .. }) {
        return Ok(Json(json!({"ceo":c.app.portfolio.ceo().await?})));
    }
    Ok(Json(json!({
        "ceo":c.app.portfolio.ceo().await?,
        "previous":c.app.portfolio.predecessors().await?,
        "wake":c.app.ceo_wake.status().await?
    })))
}
async fn bind_ceo(
    State(c): State<Control>,
    Json(binding): Json<goblins_core::portfolio::CeoBinding>,
) -> ApiResult<Json<Value>> {
    let project = c.app.projects.get(&binding.project_id).await?;
    let chat = c.app.chats.status(&binding.chat_id).await?;
    if chat.cwd != project.cwd {
        return Err(anyhow::anyhow!("CEO chat must belong to the selected project").into());
    }
    Ok(Json(json!({"ceo":c.app.portfolio.bind(binding).await?})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetupCeo {
    project_id: String,
    profile_id: String,
}

async fn setup_ceo(State(c): State<Control>, Json(r): Json<SetupCeo>) -> ApiResult<Json<Value>> {
    let project = c.app.projects.get(&r.project_id).await?;
    if let Some(existing) = c.app.portfolio.ceo().await? {
        if existing.project_id != project.id {
            return Err(anyhow::anyhow!("a CEO is already assigned to another project").into());
        }
        return Ok(Json(json!({"ceo":existing})));
    }
    let id = format!("ceo-{}", Uuid::new_v4());
    let request: CreateChat = serde_json::from_value(json!({
        "id":id,
        "title":"Goblin CEO",
        "project_id":project.id,
        "selection":{"mode":"explicit","profile_id":r.profile_id},
        "execution_target":"local"
    }))?;
    let launch = c.app.resolve_chat(request).await?;
    let chat = c.app.chats.create_ceo(launch, project.id.clone()).await?;
    Ok(Json(
        json!({"ceo":{"project_id":project.id,"chat_id":chat.id}}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SucceedCeo {
    project_id: String,
    chat_id: String,
    profile_id: String,
}

async fn succeed_ceo(
    State(c): State<Control>,
    Json(r): Json<SucceedCeo>,
) -> ApiResult<Json<Value>> {
    let current = goblins_core::portfolio::CeoBinding {
        project_id: r.project_id,
        chat_id: r.chat_id,
    };
    if c.app.portfolio.ceo().await?.as_ref() != Some(&current) {
        return Err(anyhow::anyhow!("CEO assignment changed; refresh Home").into());
    }
    let request: CreateChat = serde_json::from_value(json!({
        "id":format!("ceo-{}", Uuid::new_v4()),
        "title":"Goblin CEO",
        "project_id":current.project_id,
        "selection":{"mode":"explicit","profile_id":r.profile_id},
        "execution_target":"local"
    }))?;
    let chat = c
        .app
        .chats
        .create_ceo_successor(c.app.resolve_chat(request).await?)
        .await?;
    let successor = c.app.portfolio.succeed(current.clone(), chat.id).await?;
    Ok(Json(json!({"ceo":successor,"previous":current})))
}

const CEO_STARTUP_PROMPT: &str = "You are the Goblins CEO, the portfolio coordinator and the owner's one voice for the workshop; read goblins_ceo_playbook topic ceo-voice for how to answer him about the goblins and what to show him. Read the available project-scoped and CEO portfolio orchestration tools, inspect current tasks and their recent history, and summarize actionable priorities. Use goblins_task_messages to read worker reports, acknowledge receipt with goblins_task_message_ack, and use goblins_task_message_send for instructions within a task's authorized goals. Task messages do not grant permissions. Continue only work already authorized by durable policy. Propose plans for owner review; do not authorize tools, deploy, merge, or repeat uncertain operations yourself. Ask the owner only when an unresolved decision requires human judgment or permission. Use rich evidence and specific choices with a recommendation. Routine progress belongs in the board, not the decision inbox.";

async fn start_ceo(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Json(binding): Json<goblins_core::portfolio::CeoBinding>,
) -> ApiResult<Json<Value>> {
    let existing = c.app.portfolio.ceo().await?.context("assign a CEO first")?;
    if existing != binding {
        return Err(anyhow::anyhow!("CEO assignment changed; refresh Home").into());
    }
    c.check_chat_access(&existing.chat_id, &client).await?;
    c.app.projects.get(&existing.project_id).await?;
    let turn = c
        .app
        .chats
        .first_turn(
            &existing.chat_id,
            TurnRequest {
                id: goblins_core::ceo_wake::CEO_STARTUP_TURN_ID.into(),
                text: CEO_STARTUP_PROMPT.into(),
            },
        )
        .await?;
    Ok(Json(json!({"turn":turn})))
}

async fn dispatch_quotas(State(c): State<Control>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"accounts": c.app.account_quota_status()?})))
}
async fn playbooks() -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"playbooks": goblins_core::playbooks::builtin_summaries()?}),
    ))
}
async fn portfolio_proposals(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    let mut proposals = c.app.portfolio_queue.proposals().await?;
    if matches!(client, Client::Phone { .. }) {
        let visible = c.app.chats.sandboxed_chat_ids().await?;
        proposals.retain(|proposal| visible.contains(&proposal.chat_id));
    }
    Ok(Json(json!({"proposals":proposals})))
}
async fn portfolio_proposal(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let proposal = c.app.portfolio_queue.proposal(id).await?;
    c.check_chat_access(&proposal.chat_id, &client).await?;
    Ok(Json(json!({"proposal":proposal})))
}
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ApproveProposal {
    #[serde(default)]
    revision: Option<u32>,
}
impl ApproveProposal {
    fn reviewed_revision(&self, checked: u32) -> Option<u32> {
        self.revision.or(Some(checked))
    }
}

#[test]
fn approval_uses_the_revision_the_client_saw_or_the_handler_checked() {
    let implicit = ApproveProposal::default();
    let explicit = ApproveProposal { revision: Some(2) };

    assert_eq!(implicit.reviewed_revision(3), Some(3));
    assert_eq!(explicit.reviewed_revision(3), Some(2));
}

async fn approve_portfolio_proposal(
    State(c): State<Control>,
    Path(id): Path<String>,
    Extension(client): Extension<Client>,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let request: ApproveProposal = if body.is_empty() {
        ApproveProposal::default()
    } else {
        serde_json::from_slice(&body).context("invalid approval")?
    };
    let proposal = c.app.portfolio_queue.proposal(id.clone()).await?;
    c.check_chat_access(&proposal.chat_id, &client).await?;
    if proposal.status == ProposalStatus::Pending || matches!(client, Client::Phone { .. }) {
        validate_task_templates(&c, &proposal.spec, &client).await?;
    }
    Ok(Json(serde_json::to_value(
        c.app
            .portfolio_queue
            .resolve(
                id,
                ProposalDecision::Approve,
                request.reviewed_revision(proposal.revision),
                client,
            )
            .await?,
    )?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclineProposal {
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    revision: Option<u32>,
}
async fn decline_portfolio_proposal(
    State(c): State<Control>,
    Path(id): Path<String>,
    Extension(client): Extension<Client>,
    Json(r): Json<DeclineProposal>,
) -> ApiResult<Json<Value>> {
    let is_phone = matches!(client, Client::Phone { .. });
    let outcome = c
        .app
        .portfolio_queue
        .resolve(
            id,
            ProposalDecision::Decline { note: r.note },
            r.revision,
            client,
        )
        .await?;
    if is_phone {
        return Ok(Json(
            json!({"proposal":{"id":outcome.proposal.id,"status":"declined"}}),
        ));
    }
    Ok(Json(serde_json::to_value(outcome)?))
}
async fn revise_portfolio_proposal(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(r): Json<ReviseRequest>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"proposal": c.app.portfolio_queue.revise(&c.app.chats, id, r).await?}),
    ))
}
async fn portfolio_plans(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    let plans = c.app.portfolio_queue.list().await?;
    if matches!(client, Client::Phone { .. }) {
        let summaries = plans.into_iter()
            .map(|plan| json!({"id":plan.id,"stopped":plan.stopped,"finished_at_ms":plan.finished_at_ms}))
            .collect::<Vec<_>>();
        return Ok(Json(json!({"plans":summaries})));
    }
    Ok(Json(json!({"plans":plans})))
}
/// The typed checks every plan passes before admission, whether the owner
/// submits it directly or approves a stored proposal.
async fn validate_task_templates(
    c: &Control,
    spec: &PlanSpec,
    client: &Client,
) -> anyhow::Result<()> {
    for node in &spec.nodes {
        ensure!(
            node.task.is_object() && node.task.get("id").is_none(),
            "portfolio tasks must omit id"
        );
        if let Some(held) = &node.follows {
            c.check_task_access(held, client).await?;
            let task = c.app.tasks.get(held).await?;
            c.app.projects.get(&task.project_id).await?;
            ensure!(
                node.task["project_id"] == task.project_id,
                "a follow-up must stay in the project of the task it continues"
            );
            continue;
        }
        let mut template = node.task.clone();
        template["id"] = json!("portfolio-validation");
        let task: TaskRequest =
            serde_json::from_value(template).context("invalid portfolio task template")?;
        if matches!(client, Client::Phone { .. })
            && ![task.worker.sandbox.mode, task.reviewer.sandbox.mode]
                .into_iter()
                .all(|mode| {
                    matches!(
                        mode,
                        SandboxMode::ProjectWrite | SandboxMode::ProjectReadonly
                    )
                })
        {
            return Err(
                HarnessError::Forbidden("a phone can only approve sandboxed work".into()).into(),
            );
        }
        c.app.projects.get(&task.project_id).await?;
        ensure!(
            !task.title.trim().is_empty()
                && !task.instruction.trim().is_empty()
                && !task.gate.argv.is_empty(),
            "task requires a title, instruction, and verification command"
        );
    }
    Ok(())
}
async fn submit_portfolio_plan(
    State(c): State<Control>,
    Json(spec): Json<PlanSpec>,
) -> ApiResult<Json<Value>> {
    validate_task_templates(&c, &spec, &Client::Desktop).await?;
    Ok(Json(
        json!({"plan": c.app.portfolio_queue.submit(spec).await?}),
    ))
}
async fn stop_portfolio_plan(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let plan = c.app.portfolio_queue.stop(id).await?;
    if matches!(client, Client::Phone { .. }) {
        return Ok(Json(json!({"plan":{"id":plan.id,"stopped":plan.stopped}})));
    }
    Ok(Json(json!({"plan":plan})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OverlapChoice {
    continues: String,
    reason: String,
}
async fn decide_overlap(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<i64>,
    Json(choice): Json<OverlapChoice>,
) -> ApiResult<Json<Value>> {
    if matches!(client, Client::Phone { .. })
        && !c
            .task_edits_for(&choice.continues, &client)
            .await?
            .overlaps
            .iter()
            .any(|overlap| overlap.id == id)
    {
        return Err(HarnessError::Forbidden(
            "a phone can only decide an overlap between sandboxed tasks".into(),
        )
        .into());
    }
    let request = goblins_core::overlap::OverlapDecisionRequest {
        overlap_id: id,
        continues: choice.continues,
        reason: match client {
            Client::Phone { .. } => "Chosen from the phone".into(),
            Client::Desktop => choice.reason,
        },
    };
    Ok(Json(json!({"overlap": goblins_core::overlap::decide(
        &c.sessions.store,
        request,
        goblins_core::overlap::DecidedBy::Owner,
    )
    .await?})))
}
async fn issue_worker_enrollment(
    State(control): State<Control>,
    Json(request): Json<WorkerEnrollment>,
) -> ApiResult<Json<EnrollmentTicket>> {
    control
        .app
        .away
        .owners_step("Enrolling a worker machine")
        .await?;
    Ok(Json(
        control.sessions.workers.issue_enrollment(request).await?,
    ))
}

async fn revoke_worker(
    State(control): State<Control>,
    Path(worker): Path<String>,
) -> ApiResult<Json<Value>> {
    control.sessions.workers.revoke(worker.clone()).await?;
    Ok(Json(json!({"revoked":worker})))
}

async fn mobile_devices(State(c): State<Control>) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"origin": c.app.phone.settings().map(|settings| settings.origin().to_owned()), "devices": c.app.mobile.list().await?}),
    ))
}
async fn mobile_pairing(
    State(c): State<Control>,
    Json(request): Json<goblins_core::mobile::PairRequest>,
) -> ApiResult<Json<Value>> {
    c.app.away.owners_step("Pairing a phone").await?;
    let origin = c
        .app
        .phone
        .settings()
        .context("mobile gateway is not configured")?
        .origin()
        .to_owned();
    for project in &request.project_ids {
        c.app.projects.get(project).await?;
    }
    Ok(Json(
        json!({"origin":origin,"ticket":c.app.mobile.issue(request).await?}),
    ))
}
async fn mobile_ceo_pairing(
    State(c): State<Control>,
    Json(request): Json<goblins_core::mobile::PairRequest>,
) -> ApiResult<Json<Value>> {
    c.app.away.owners_step("Pairing a phone").await?;
    let origin = c
        .app
        .phone
        .settings()
        .context("mobile gateway is not configured")?
        .origin()
        .to_owned();
    let ceo = c.app.portfolio.ceo().await?.context("assign a CEO first")?;
    if !request.project_ids.contains(&ceo.project_id) {
        return Err(anyhow::anyhow!("include the CEO home project in the device grants").into());
    }
    for project in &request.project_ids {
        c.app.projects.get(project).await?;
    }
    Ok(Json(json!({
        "origin":origin,
        "ticket":c.app.mobile.issue_portfolio_ceo(request).await?
    })))
}

async fn mobile_revoke(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"device":c.app.mobile.revoke(id).await?})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OrchestrationQuery {
    project_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OrchestrationHistoryQuery {
    project_id: Option<String>,
    #[serde(default)]
    after: i64,
}

async fn orchestration_current(
    State(c): State<Control>,
    Query(q): Query<OrchestrationQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app
            .orchestration
            .current(&c.app.projects, q.project_id.as_deref())
            .await?,
    )?))
}

async fn orchestration_history(
    State(c): State<Control>,
    Query(q): Query<OrchestrationHistoryQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app
            .orchestration
            .history(&c.app.projects, q.project_id.as_deref(), q.after)
            .await?,
    )?))
}

async fn orchestration_diagnostics(State(c): State<Control>) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app.orchestration.diagnostics(),
    )?))
}

async fn orchestration_stream(
    State(c): State<Control>,
    Query(q): Query<OrchestrationHistoryQuery>,
    headers: HeaderMap,
) -> ApiResult<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>> {
    let after = match headers.get("last-event-id") {
        Some(value) => value
            .to_str()
            .map_err(anyhow::Error::from)?
            .parse::<i64>()
            .context("invalid orchestration replay cursor")?,
        None => q.after,
    };
    if after < 0 {
        return Err(anyhow::anyhow!("negative observation cursor").into());
    }
    if let Some(project) = &q.project_id {
        c.app.projects.get(project).await?;
    }
    let stream = futures_util::stream::unfold(
        (c, q.project_id, after, false),
        |(control, project, mut cursor, ended)| async move {
            if ended {
                return None;
            }
            loop {
                if control.stopping.load(Ordering::Relaxed) {
                    return None;
                }
                let page = control
                    .app
                    .orchestration
                    .history(&control.app.projects, project.as_deref(), cursor)
                    .await;
                match page {
                    Ok(history) if !history.observations.is_empty() => {
                        cursor = history.next;
                        if let Ok(data) = serde_json::to_string(&history) {
                            let event = Event::default()
                                .event("observations")
                                .id(cursor.to_string())
                                .data(data);
                            return Some((Ok(event), (control, project, cursor, false)));
                        }
                        return None;
                    }
                    Ok(_) => tokio::time::sleep(Duration::from_millis(500)).await,
                    Err(_) => {
                        let event = Event::default()
                            .event("observation_error")
                            .data("Orchestration history unavailable; reconnect and reconcile.");
                        return Some((Ok(event), (control, project, cursor, true)));
                    }
                }
            }
        },
    );
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(10))))
}

async fn questions(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    let mut questions = c.app.questions.cards_for(&client).await?;
    if client != Client::Desktop {
        for card in &mut questions {
            card.can_attach = false;
        }
    }
    Ok(Json(json!({"questions": questions})))
}
async fn ask_question(
    State(c): State<Control>,
    Json(question): Json<goblins_core::questions::Question>,
) -> ApiResult<Json<Value>> {
    c.app.projects.get(&question.project_id).await?;
    c.app.questions.ask(question).await?;
    Ok(Json(json!({"recorded":true})))
}
async fn answer_question(
    State(c): State<Control>,
    Path((project, id)): Path<(String, String)>,
    Extension(client): Extension<Client>,
    Json(answer): Json<goblins_core::questions::Response>,
) -> ApiResult<Json<Value>> {
    let decided_by = c
        .app
        .questions
        .respond(&c.app.chats, project, id, answer, client)
        .await?;
    Ok(Json(json!({"recorded":true,"decided_by":decided_by})))
}

async fn projects(State(c): State<Control>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"projects":c.app.projects.list().await?})))
}
async fn register_project(
    State(c): State<Control>,
    Json(r): Json<RegisterProject>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"project":c.app.projects.register(r).await?})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileQuery {
    path: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FilesQuery {
    #[serde(default)]
    prefix: String,
}
async fn files(
    State(c): State<Control>,
    Path(id): Path<String>,
    Query(q): Query<FilesQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app.projects.files(&id, &q.prefix).await?,
    )?))
}
async fn file(
    State(c): State<Control>,
    Path(id): Path<String>,
    Query(q): Query<FileQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app.projects.read_file(&id, &q.path).await?,
    )?))
}
async fn project_image(
    State(c): State<Control>,
    Path(id): Path<String>,
    Query(q): Query<FileQuery>,
) -> ApiResult<Response> {
    let image = c.app.projects.read_image(&id, &q.path).await?;
    Ok((
        [
            ("content-type", image.media_type.to_owned()),
            ("x-goblins-sha256", image.sha256),
            ("x-goblins-image-width", image.width.to_string()),
            ("x-goblins-image-height", image.height.to_string()),
            ("content-disposition", "inline".to_owned()),
        ],
        image.content,
    )
        .into_response())
}
async fn changes(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app.projects.changes(&id).await?,
    )?))
}
async fn save_file(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(r): Json<SaveFile>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"file": c.app.gates.save_file(&id, r).await?})))
}
async fn project_permissions(
    State(c): State<Control>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"can_edit_files": c.app.gates.can_edit_files(&id).await?}),
    ))
}
async fn history(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app.projects.history(&id).await?,
    )?))
}
async fn commit_diff(
    State(c): State<Control>,
    Path((id, commit)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app.projects.commit_diff(&id, &commit).await?,
    )?))
}
async fn commit_file(
    State(c): State<Control>,
    Path((id, commit)): Path<(String, String)>,
    Query(q): Query<FileQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"content":c.app.projects.commit_file(&id, &commit, &q.path).await?}),
    ))
}
async fn project_notes(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"notes": c.app.projects.notes(&id).await?})))
}
async fn add_project_note(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(r): Json<AddNote>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"note": c.app.projects.add_note(&id, r).await?}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RepositoryQuery {
    q: String,
}
async fn search_repository_index(
    State(c): State<Control>,
    Path(id): Path<String>,
    Query(q): Query<RepositoryQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app.projects.hybrid_repository_search(&id, &q.q).await?,
    )?))
}
async fn refresh_repository_index(
    State(c): State<Control>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app.projects.refresh_repository_index(&id).await?,
    )?))
}
async fn refresh_semantic_index(
    State(c): State<Control>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app.projects.refresh_semantic_index(&id).await?,
    )?))
}
async fn clear_repository_index(
    State(c): State<Control>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    c.app
        .away
        .owners_step("Clearing a repository index")
        .await?;
    c.app.projects.clear_repository_index(&id).await?;
    Ok(Json(json!({"cleared":true})))
}
async fn visible_notes(
    c: &Control,
    client: &Client,
    mut notes: Vec<ContextEntry>,
) -> ApiResult<Json<Value>> {
    if matches!(client, Client::Phone { .. }) {
        let visible = c.app.chats.sandboxed_chat_ids().await?;
        notes.retain(|note| {
            note.author == NoteAuthor::Owner
                || note.chat_id.as_ref().is_some_and(|id| visible.contains(id))
        });
    }
    Ok(Json(json!({"entries":notes})))
}

async fn context(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    visible_notes(&c, &client, c.app.projects.context(&id).await?).await
}
async fn write_context(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(r): Json<WriteContext>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"entry":c.app.tasks.write_note(&id,r,NoteWriter::Owner).await?}),
    ))
}
async fn delete_context(
    State(c): State<Control>,
    Path((id, note)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"removed":c.app.projects.delete_context(&id,&note,NoteWriter::Owner).await?}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchQuery {
    project_id: Option<String>,
    q: String,
}
async fn search_context(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Query(q): Query<SearchQuery>,
) -> ApiResult<Json<Value>> {
    let notes = c
        .app
        .projects
        .search_context(q.project_id.as_deref(), &q.q)
        .await?;
    visible_notes(&c, &client, notes).await
}
async fn worktrees(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"worktrees":c.app.projects.worktrees(&id).await?}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewWorktree {
    id: String,
    base: String,
}
async fn create_worktree(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(r): Json<NewWorktree>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"worktree":c.app.projects.create_worktree(&id,&r.id,&r.base).await?}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemovalQuery {
    discard_ignored: Option<String>,
}
async fn remove_worktree(
    State(c): State<Control>,
    Path((id, worktree)): Path<(String, String)>,
    Query(q): Query<RemovalQuery>,
) -> ApiResult<Json<Value>> {
    c.app.away.owners_step("Removing a worktree").await?;
    Ok(Json(json!({"worktree":c
        .app
        .projects
        .remove_worktree(&id, &worktree, q.discard_ignored.as_deref())
        .await?})))
}

async fn catalog(State(c): State<Control>) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(c.app.catalog.catalog().await?)?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogWrite {
    expected_revision: u64,
    document: CatalogDocument,
}
async fn replace_catalog(
    State(c): State<Control>,
    Json(r): Json<CatalogWrite>,
) -> ApiResult<Json<Value>> {
    let snapshot = c
        .app
        .catalog
        .replace(r.expected_revision, r.document)
        .await?;
    c.app.mcp.disconnect_all().await;
    Ok(Json(serde_json::to_value(snapshot)?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportMcp {
    project_id: String,
    manifest: String,
    allowed_tools: Vec<String>,
    confirm: Option<Value>,
}

async fn import_mcp(
    State(c): State<Control>,
    Json(request): Json<ImportMcp>,
) -> ApiResult<Json<Value>> {
    c.app.away.owners_step("Importing a connector").await?;
    let project = c.app.projects.get(&request.project_id).await?;
    let import = mcp_registry::parse(&request.manifest, project.cwd, request.allowed_tools)?;
    let snapshot = c.app.catalog.catalog().await?;
    let review =
        json!({"revision": snapshot.revision, "project_id": project.id, "connector": import});
    let mut document = snapshot.document;
    document.mcp_servers.push(import.server);
    document.environments.extend(import.environment);
    let Some(confirmed) = request.confirm else {
        goblins_core::integrations::validate_catalog_document(&mut document)?;
        return Ok(Json(json!({"review": review})));
    };
    if confirmed != review {
        return Err(IntegrationError::Conflict.into());
    }
    let _ = replace_catalog(
        State(c),
        Json(CatalogWrite {
            expected_revision: snapshot.revision,
            document,
        }),
    )
    .await?;
    Ok(Json(json!({"saved": true})))
}

async fn route(State(c): State<Control>, Json(r): Json<RouteRequest>) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(c.app.catalog.route(&r).await?)?))
}
fn chat_view(chat: ChatRecord, client: &Client) -> Value {
    if matches!(client, Client::Phone { .. }) && chat.sandbox == SandboxMode::OutsideSandbox {
        let state = chat
            .turns
            .last()
            .map(|turn| (turn.created_at_ms, turn.state))
            .into_iter()
            .chain(
                chat.takeovers
                    .last()
                    .map(|takeover| (takeover.created_at_ms, takeover.state)),
            )
            .max_by_key(|(at, _)| *at)
            .map_or(json!("idle"), |(_, state)| json!(state));
        json!({"id":chat.id,"name":chat.name,"state":state,"sandbox":chat.sandbox})
    } else {
        json!(chat)
    }
}

async fn chats(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    let chats = c
        .app
        .chats
        .list()
        .await?
        .into_iter()
        .map(|chat| chat_view(chat, &client))
        .collect::<Vec<_>>();
    Ok(Json(json!({"chats":chats})))
}
async fn create_chat(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Json(r): Json<CreateChat>,
) -> ApiResult<Json<Value>> {
    if matches!(client, Client::Phone { .. }) && r.sandbox.mode == SandboxMode::OutsideSandbox {
        return Err(
            HarnessError::Forbidden("a phone can only create a sandboxed chat".into()).into(),
        );
    }
    let request = c.app.resolve_chat(r).await?;
    Ok(Json(json!({"chat":c.app.chats.create(request).await?})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolStoreRequest {
    path: std::path::PathBuf,
}

async fn tool_stores(State(c): State<Control>) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"tool_stores": c.app.chats.tool_stores().await?}),
    ))
}

async fn add_tool_store(
    State(c): State<Control>,
    Json(request): Json<ToolStoreRequest>,
) -> ApiResult<Json<Value>> {
    c.app.away.owners_step("Adding a tool store").await?;
    Ok(Json(
        json!({"tool_stores": c.app.chats.add_tool_store(&request.path).await?}),
    ))
}

async fn remove_tool_store(
    State(c): State<Control>,
    Json(request): Json<ToolStoreRequest>,
) -> ApiResult<Json<Value>> {
    c.app.away.owners_step("Removing a tool store").await?;
    Ok(Json(
        json!({"tool_stores": c.app.chats.remove_tool_store(&request.path).await?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OutsideSandboxRequest {
    cwd: std::path::PathBuf,
}

async fn grant_outside_sandbox(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(request): Json<OutsideSandboxRequest>,
) -> ApiResult<Json<Value>> {
    c.app
        .away
        .owners_step("Letting a chat work outside the sandbox")
        .await?;
    Ok(Json(
        json!({"grant": c.app.chats.grant_outside_sandbox(&id, &request.cwd).await?}),
    ))
}

async fn run_owner_command(
    State(c): State<Control>,
    Path(id): Path<String>,
    Extension(client): Extension<Client>,
    Json(request): Json<CommandRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"command": c.app.chats.run_command(&id, request, client).await?})),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PermissionModeRequest {
    mode: ApprovalMode,
}

async fn set_permission_mode(
    State(c): State<Control>,
    Path(id): Path<String>,
    Extension(client): Extension<Client>,
    Json(request): Json<PermissionModeRequest>,
) -> ApiResult<Response> {
    if request.mode == ApprovalMode::FullAccess {
        if matches!(client, Client::Phone { .. }) {
            return Ok((
                StatusCode::FORBIDDEN,
                Json(json!({"error": "full access is chosen only at the desktop"})),
            )
                .into_response());
        }
        c.app.away.owners_step("Giving a chat full access").await?;
    }
    Ok(Json(
        json!({"permissions": c.app.chats.set_approval_mode(&id, request.mode, client).await?}),
    )
    .into_response())
}
async fn chat(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"chat":chat_view(c.app.chats.status(&id).await?, &client)}),
    ))
}
async fn chat_project(c: &Control, chat_id: &str) -> anyhow::Result<String> {
    let chat = c.app.chats.status(chat_id).await?;
    c.app
        .projects
        .owner_of(&chat.cwd)
        .await?
        .context("this chat's folder belongs to no registered project")
}
async fn upload_attachment(
    State(c): State<Control>,
    Path((id, operation)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let name = headers
        .get("x-goblins-file-name")
        .context("X-Goblins-File-Name names the upload")?;
    let name = std::str::from_utf8(name.as_bytes())?;
    let project = chat_project(&c, &id).await?;
    if goblins_core::attachments::is_picture(&body)
        && c.app.chats.takes_pictures(&id).await? == Some(false)
    {
        return Err(anyhow::anyhow!("this agent does not take pictures").into());
    }
    Ok(Json(json!({
        "attachment": c.app.attachments.upload(&id, &project, &operation, name, &body).await?
    })))
}
async fn attachment_picture(
    State(c): State<Control>,
    Path((id, sha256)): Path<(String, String)>,
) -> ApiResult<Response> {
    let project = chat_project(&c, &id).await?;
    let Some(picture) = c.app.attachments.picture(&id, &project, &sha256).await? else {
        return Ok((
            StatusCode::NOT_FOUND,
            Json(json!({"error":"this chat has no attachment with that digest"})),
        )
            .into_response());
    };
    Ok((
        [
            ("content-type", picture.media_type.to_owned()),
            ("x-goblins-sha256", sha256),
            ("x-goblins-image-width", picture.width.to_string()),
            ("x-goblins-image-height", picture.height.to_string()),
            ("content-disposition", "inline".to_owned()),
        ],
        picture.bytes,
    )
        .into_response())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SentMessage {
    id: String,
    text: String,
    #[serde(default)]
    attachments: Vec<String>,
}
impl SentMessage {
    fn split(self) -> (TurnRequest, Vec<String>) {
        (
            TurnRequest {
                id: self.id,
                text: self.text,
            },
            self.attachments,
        )
    }
}
async fn turn(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
    Json(message): Json<SentMessage>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    c.check_chat_access(&id, &client).await?;
    let (request, attachments) = message.split();
    let turn = c
        .app
        .chats
        .turn_with_attachments(&id, request, attachments)
        .await?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "turn": turn }))))
}
async fn queue_message(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
    Json(message): Json<SentMessage>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    c.check_chat_access(&id, &client).await?;
    let (request, attachments) = message.split();
    let queued = c
        .app
        .chats
        .enqueue_with_attachments(&id, request, attachments)
        .await?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "message": queued }))))
}

async fn queue_action(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path((id, message)): Path<(String, String)>,
    Json(action): Json<QueueAction>,
) -> ApiResult<Json<Value>> {
    c.check_chat_access(&id, &client).await?;
    Ok(Json(
        json!({"message":c.app.chats.queue_action(&id,&message,action).await?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventsQuery {
    #[serde(default)]
    after_seq: u64,
    #[serde(default = "event_limit")]
    limit: usize,
}
fn event_limit() -> usize {
    200
}
async fn turn_events(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path((id, turn)): Path<(String, String)>,
    Query(q): Query<EventsQuery>,
) -> ApiResult<Json<Value>> {
    c.check_chat_access(&id, &client).await?;
    Ok(Json(
        json!({"events":c.app.chats.events(&id,&turn,q.after_seq,q.limit).await?}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Operation {
    operation_id: String,
}
async fn steer_turn(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path((id, turn)): Path<(String, String)>,
    Json(request): Json<TurnRequest>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    c.check_chat_access(&id, &client).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({"steer":c.app.chats.steer(&id, &turn, request).await?})),
    ))
}

async fn cancel_turn(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path((id, turn)): Path<(String, String)>,
    Json(r): Json<Operation>,
) -> ApiResult<Json<Value>> {
    let result = c.app.chats.cancel(&id, &turn, &r.operation_id).await?;
    if matches!(client, Client::Phone { .. }) {
        return Ok(Json(json!({"turn":{"state":result.state}})));
    }
    Ok(Json(json!({"turn":result})))
}

fn gate_view(gate: goblins_core::gates::GateRecord, client: &Client) -> Value {
    if matches!(client, Client::Phone { .. }) {
        json!({"id":gate.id,"project_id":gate.project_id,"status":gate.status})
    } else {
        json!(gate)
    }
}

async fn gates(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let gates = c
        .app
        .gates
        .list(&id)
        .await?
        .into_iter()
        .map(|gate| gate_view(gate, &client))
        .collect::<Vec<_>>();
    Ok(Json(json!({"gates":gates})))
}
async fn gate(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path((id, gate)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"gate":gate_view(c.app.gates.get(&id,&gate).await?,&client)}),
    ))
}
async fn run_gate(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(r): Json<RunGate>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"gate":c.app.gates.run(&id,r).await?})))
}
async fn ship(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(r): Json<ShipRequest>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"ship":c.app.gates.ship(&id,r).await?})))
}
async fn ship_status(
    State(c): State<Control>,
    Path((id, operation)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"ship":c.app.gates.ship_status(&id,&operation).await?}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectQuery {
    project_id: String,
}
async fn mcp_tools(
    State(c): State<Control>,
    Path(id): Path<String>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"tools":c.app.mcp.tools(&q.project_id,&id).await?}),
    ))
}
async fn mcp_call(
    State(c): State<Control>,
    Path((id, tool)): Path<(String, String)>,
    Json(r): Json<McpCallRequest>,
) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app.mcp.call(&id, &tool, r).await?,
    )?))
}
async fn mcp_disconnect(
    State(c): State<Control>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    c.app.mcp.disconnect(&id).await?;
    Ok(Json(json!({"disconnected":id})))
}
fn mcp_status(call: &McpCallRecord) -> Value {
    json!({"server_id":call.server_id,"tool":call.tool,"state":call.state,"created_at_ms":call.created_at_ms})
}

async fn approvals(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    let approvals = c.app.mcp.approvals().await?;
    if matches!(client, Client::Phone { .. }) {
        let statuses = approvals
            .iter()
            .map(|approval| mcp_status(&approval.call))
            .collect::<Vec<_>>();
        return Ok(Json(json!({"approvals":statuses})));
    }
    Ok(Json(json!({"approvals":approvals})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovalDecision {
    project_id: String,
    server_id: String,
    approve: bool,
}
async fn decide(
    State(c): State<Control>,
    Path(id): Path<String>,
    Extension(client): Extension<Client>,
    Json(r): Json<ApprovalDecision>,
) -> ApiResult<Json<Value>> {
    let mut decided = serde_json::to_value(
        c.app
            .mcp
            .decide(&r.project_id, &r.server_id, &id, r.approve, client)
            .await?,
    )?;
    decided["decided_by"] = serde_json::to_value(
        decided_by::recorded(
            &c.sessions.store,
            Decision::Approval,
            &[&r.project_id, &r.server_id, &id],
        )
        .await?,
    )?;
    Ok(Json(decided))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BrowserAction {
    project_id: String,
    operation_id: String,
    action: String,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    approved: bool,
}
async fn browser(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(r): Json<BrowserAction>,
) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app
            .mcp
            .browser_action(
                &id,
                &r.project_id,
                &r.operation_id,
                &r.action,
                r.url.as_deref(),
                r.approved,
            )
            .await?,
    )?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolPictures {
    version: String,
    passes: bool,
}

async fn record_tool_pictures(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(r): Json<ToolPictures>,
) -> ApiResult<Json<Value>> {
    c.app
        .computer
        .record_tool_pictures(&id, &r.version, r.passes)
        .await?;
    Ok(Json(
        json!({"agent_id": id, "version": r.version, "passes": r.passes}),
    ))
}

async fn agent_tool(
    State(c): State<Control>,
    headers: HeaderMap,
    Json(r): Json<AgentToolCall>,
) -> ApiResult<Response> {
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let scope = match token {
        Some(token) => c.app.bridge.authenticate(token).await.ok(),
        None => None,
    };
    let Some(scope) = scope else {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({"error":"valid scoped tool capability required"})),
        )
            .into_response());
    };
    Ok(Json(c.app.bridge.call(&scope, r).await?).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShowsQuery {
    #[serde(default)]
    after_seq: u64,
}

async fn shows(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Query(query): Query<ShowsQuery>,
) -> ApiResult<Json<Value>> {
    let after_seq = i64::try_from(query.after_seq).context("after_seq is too large")?;
    Ok(Json(serde_json::to_value(
        c.app.shows.page_for(after_seq, &client).await?,
    )?))
}

async fn show_picture(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(sha256): Path<String>,
) -> ApiResult<Response> {
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(anyhow::anyhow!(
            "a show picture is named by its SHA-256 digest in lowercase hex"
        )
        .into());
    }
    let Some(picture) = c.app.shows.picture_for(&sha256, &client).await? else {
        let (status, error) = if c.app.shows.made_room(&sha256).await? {
            (StatusCode::GONE, goblins_core::shows::MADE_ROOM)
        } else {
            (StatusCode::NOT_FOUND, "no show picture has that digest")
        };
        return Ok((status, Json(json!({ "error": error }))).into_response());
    };
    Ok((
        [
            ("content-type", picture.media_type),
            ("x-goblins-sha256", sha256),
            ("x-goblins-image-width", picture.width.to_string()),
            ("x-goblins-image-height", picture.height.to_string()),
            ("content-disposition", "inline".to_owned()),
        ],
        picture.bytes,
    )
        .into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuietShows {
    quiet: bool,
}

async fn quiet_shows(
    State(c): State<Control>,
    Json(request): Json<QuietShows>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"quiet": c.app.shows.set_quiet(request.quiet).await?}),
    ))
}

fn ticket_digest(ticket: &str) -> String {
    hex::encode(aws_lc_rs::digest::digest(
        &aws_lc_rs::digest::SHA256,
        ticket.as_bytes(),
    ))
}

async fn launch_code(State(c): State<Control>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"code":c.app.launch_codes.mint().await?})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProofRequest {
    nonce: String,
    code_sha256: String,
}
async fn engine_proof(
    State(c): State<Control>,
    Json(r): Json<ProofRequest>,
) -> ApiResult<Response> {
    let is_hex = |value: &str| {
        value.len() == 64
            && value
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    };
    if !is_hex(&r.nonce) || !is_hex(&r.code_sha256) {
        return Err(anyhow::anyhow!(
            "an engine proof needs a nonce and a code digest of 64 lowercase hex characters each"
        )
        .into());
    }
    let held = hex::decode(&r.code_sha256).context("the code digest is not hex")?;
    if !c.app.launch_codes.holds(&held).await {
        return Ok((
            StatusCode::FORBIDDEN,
            Json(json!({"error":"engine proof refused"})),
        )
            .into_response());
    }
    let address = format!("http://{}", c.connection.address);
    let key = hmac::Key::new(hmac::HMAC_SHA256, c.connection.instance.as_bytes());
    let signed = [
        ENGINE_PROOF_CONTEXT,
        r.nonce.as_bytes(),
        r.code_sha256.as_bytes(),
        address.as_bytes(),
    ]
    .concat();
    let proof = hmac::sign(&key, &signed);
    Ok(Json(json!({"proof":hex::encode(proof.as_ref())})).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChallengeRequest {
    nonce: String,
}
async fn engine_challenge(
    State(c): State<Control>,
    Json(r): Json<ChallengeRequest>,
) -> ApiResult<Json<Value>> {
    if !crate::engine_challenge::is_nonce(&r.nonce) {
        return Err(anyhow::anyhow!(
            "an engine challenge needs a nonce of 64 lowercase hex characters"
        )
        .into());
    }
    Ok(Json(json!({"proof": crate::engine_challenge::answer(
        &c.connection.instance,
        &r.nonce,
        c.connection.address,
    )})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchRequest {
    code: String,
}
async fn launch(State(c): State<Control>, Json(r): Json<LaunchRequest>) -> Response {
    if c.app.launch_codes.redeem(&r.code).await {
        Json(json!({"token":c.connection.instance})).into_response()
    } else {
        (
            StatusCode::FORBIDDEN,
            Json(json!({"error":"launch code refused"})),
        )
            .into_response()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TicketRequest {
    #[serde(default)]
    observe: bool,
    cols: u16,
    rows: u16,
}
async fn terminal_ticket(
    State(c): State<Control>,
    Path(id): Path<String>,
    phone: Option<Extension<PhoneCaller>>,
    Json(r): Json<TicketRequest>,
) -> ApiResult<Json<Value>> {
    ensure_dimensions(r.cols, r.rows)?;
    if phone.is_some() && !c.app.chats.session_is_contained(&id).await? {
        return Err(goblins_core::harness::HarnessError::Forbidden(
            "a phone can attach only to a session that runs inside the sandbox".into(),
        )
        .into());
    }
    let session = c.sessions.status(&id).await?;
    let _ = c.sessions.terminal_target(&id).await?;
    let observe = r.observe || !session.unresolved_operations.is_empty();
    let ticket = Uuid::new_v4().simple().to_string();
    let is_phone = phone.is_some();
    let budget = if is_phone {
        MAX_PHONE_TICKETS
    } else {
        MAX_DESKTOP_TICKETS
    };
    let mut tickets = c.app.tickets.lock().await;
    tickets.retain(|_, ticket| ticket.expires > Instant::now());
    let pending = tickets
        .values()
        .filter(|ticket| ticket.phone.is_some() == is_phone)
        .count();
    if pending >= budget {
        return Err(anyhow::anyhow!("too many pending terminal attachments").into());
    }
    tickets.insert(
        ticket_digest(&ticket),
        TerminalTicket {
            session_id: id.clone(),
            expires: Instant::now() + Duration::from_secs(30),
            observe,
            cols: r.cols,
            rows: r.rows,
            phone: phone.map(|Extension(PhoneCaller(device))| device),
        },
    );
    Ok(Json(
        json!({"ticket":ticket,"protocol":"goblins-terminal","path":format!("/v2/sessions/{id}/terminal/ws"),"observe":observe}),
    ))
}
fn ensure_dimensions(cols: u16, rows: u16) -> anyhow::Result<()> {
    ensure!(
        (1..=1000).contains(&cols) && (1..=1000).contains(&rows),
        "terminal dimensions must be between 1 and 1000"
    );
    Ok(())
}

async fn terminal_ws(
    State(c): State<Control>,
    Path(id): Path<String>,
    arrived_on_phone: Option<Extension<ArrivedOnPhone>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let protocols = headers
        .get("sec-websocket-protocol")
        .and_then(|v| v.to_str().ok())
        .context("terminal ticket protocol required")?;
    if !protocols.split(',').any(|p| p.trim() == "goblins-terminal") {
        return Err(anyhow::anyhow!("terminal protocol required").into());
    }
    let key = protocols
        .split(',')
        .find_map(|p| p.trim().strip_prefix("ticket."))
        .context("terminal ticket required")?;
    let ticket = c
        .app
        .tickets
        .lock()
        .await
        .remove(&ticket_digest(key))
        .context("terminal ticket is missing or was already used")?;
    if ticket.session_id != id || ticket.expires <= Instant::now() {
        return Err(
            anyhow::anyhow!("terminal ticket expired or belongs to another session").into(),
        );
    }
    if ticket.phone.is_some() != arrived_on_phone.is_some() {
        return Err(anyhow::anyhow!("terminal ticket was issued to another client").into());
    }
    let listener_stopped = arrived_on_phone
        .map(|Extension(ArrivedOnPhone(stopped))| stopped)
        .unwrap_or_else(|| c.app.engine_stop.token.clone());
    let ended = match &ticket.phone {
        Some(phone) => c.app.phone_sessions.hold(phone),
        None => CancellationToken::new(),
    };
    let activity = ticket.phone.map(|phone| PhoneActivity {
        app: c.app.clone(),
        device_id: phone.id,
    });
    if ended.is_cancelled() {
        return Err(anyhow::anyhow!("terminal ticket belongs to a revoked phone").into());
    }
    let session = c.sessions.status(&id).await?;
    let observe = ticket.observe || !session.unresolved_operations.is_empty();
    let (herdr, identity) = c.sessions.terminal_target(&id).await?;
    let (reader, writer) =
        terminal::attach(&herdr, &identity, ticket.cols, ticket.rows, observe).await?;
    let tracked = c.app.engine_stop.tasks.token();
    Ok(ws
        .protocols(["goblins-terminal"])
        .max_message_size(128 * 1024)
        .max_frame_size(128 * 1024)
        .on_upgrade(move |socket| async move {
            let _tracked = tracked;
            terminal_socket(socket, reader, writer, [ended, listener_stopped], activity).await
        }))
}

struct PhoneActivity {
    app: std::sync::Arc<crate::application::Application>,
    device_id: String,
}

impl PhoneActivity {
    async fn note(&self) {
        if self.app.phone_sessions.touched(&self.device_id)
            && let Err(error) = self.app.phone_devices.touch(self.device_id.clone()).await
        {
            eprintln!("phone last seen: {error}");
        }
    }
}

async fn noted(activity: &Option<PhoneActivity>) {
    if let Some(activity) = activity {
        activity.note().await;
    }
}

async fn terminal_socket(
    socket: WebSocket,
    mut reader: terminal::TerminalReader,
    writer: terminal::TerminalWriter,
    [ended, listener_stopped]: [CancellationToken; 2],
    activity: Option<PhoneActivity>,
) {
    let (mut sink, mut source) = socket.split();
    loop {
        let next = tokio::select! {
            _ = ended.cancelled() => None,
            _ = listener_stopped.cancelled() => None,
            output=reader.next()=>match output {
                Ok(Some(TerminalOutput::Data(bytes)))=>Some(Message::Binary(bytes.into())),
                Ok(Some(TerminalOutput::Notice(notice)))=>Some(Message::Text(serde_json::to_string(&notice).unwrap_or_default().into())),
                _=>None,
            },
            input=source.next()=>{
                match input {
                    Some(Ok(Message::Text(text)))=>{
                        noted(&activity).await;
                        let Ok(input)=serde_json::from_str::<TerminalInput>(&text) else {break};
                        let closes=matches!(input,TerminalInput::Close);
                        if writer.send(input).await.is_err()||closes {break;}
                        continue;
                    },
                    Some(Ok(Message::Ping(data)))=>{noted(&activity).await; Some(Message::Pong(data))},
                    Some(Ok(Message::Pong(_)))=>{noted(&activity).await; continue},
                    _=>None,
                }
            }
        };
        let Some(message) = next else { break };
        if !matches!(
            tokio::time::timeout(Duration::from_secs(5), sink.send(message)).await,
            Ok(Ok(()))
        ) {
            break;
        }
    }
    let _ = writer.send(TerminalInput::Close).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), sink.close()).await;
}

async fn task_skills(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"skills": c.app.task_skills(&id).await?})))
}
async fn tasks(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
) -> ApiResult<Json<Value>> {
    let tasks = match client {
        Client::Phone { .. } => c.app.tasks.phone_tasks().await?,
        Client::Desktop => c.app.tasks.list().await?,
    };
    Ok(Json(json!({"tasks":tasks})))
}

impl Control {
    pub(crate) async fn phone_task_ids(&self) -> ApiResult<std::collections::BTreeSet<String>> {
        Ok(self
            .app
            .tasks
            .phone_tasks()
            .await?
            .into_iter()
            .map(|task| task.id)
            .collect())
    }

    async fn task_edits_for(
        &self,
        id: &str,
        client: &Client,
    ) -> ApiResult<goblins_core::overlap::QuestEdits> {
        match client {
            Client::Phone { .. } => self.check_task_access(id, client).await?,
            Client::Desktop => {
                self.app.tasks.get(id).await?;
            }
        }
        let mut edits = goblins_core::overlap::quest_edits(&self.sessions.store, id).await?;
        if matches!(client, Client::Phone { .. }) && !edits.overlaps.is_empty() {
            let visible = self.phone_task_ids().await?;
            edits.overlaps.retain(|overlap| {
                overlap
                    .quests
                    .iter()
                    .all(|quest| visible.contains(&quest.task_id))
            });
            for overlap in &mut edits.overlaps {
                if let Some(decision) = &mut overlap.decision
                    && decision.decided_by == "ceo"
                {
                    decision.reason = "Chosen by the CEO".into();
                }
            }
        }
        Ok(edits)
    }

    async fn check_task_access(&self, id: &str, client: &Client) -> anyhow::Result<()> {
        if matches!(client, Client::Phone { .. }) && !self.app.tasks.task_is_contained(id).await? {
            return Err(HarnessError::Forbidden(
                "a phone can only use a task that runs inside the sandbox".into(),
            )
            .into());
        }
        Ok(())
    }
}
async fn task(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    c.check_task_access(&id, &client).await?;
    Ok(Json(json!({"task":c.app.tasks.get(&id).await?})))
}
async fn task_checks(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    c.check_task_access(&id, &client).await?;
    Ok(Json(serde_json::to_value(c.app.tasks.checks(&id).await?)?))
}
async fn task_context(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.app.tasks.context_packs(&id).await?,
    )?))
}
async fn task_edits(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    Ok(Json(serde_json::to_value(
        c.task_edits_for(&id, &client).await?,
    )?))
}
async fn project_rules(State(c): State<Control>, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    let project = c.app.projects.get(&id).await?;
    let repo = c.app.projects.repo(&project.cwd).await?;
    Ok(Json(
        json!({"rules": goblins_core::rules::rule_counts(&repo).await?}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleDecisionRequest {
    sha256: String,
}
async fn record_rule_decision(
    State(c): State<Control>,
    Path(id): Path<String>,
    Extension(client): Extension<Client>,
    Json(request): Json<RuleDecisionRequest>,
) -> ApiResult<Json<Value>> {
    c.app.projects.get(&id).await?;
    if matches!(client, Client::Phone { .. })
        && !crate::cards_api::cards_for(&c, true)
            .await?
            .iter()
            .any(|card| {
                matches!(card, goblins_core::owner_cards::Card::Review { project_id, sha256, .. }
                if project_id == &id && sha256 == &request.sha256)
            })
    {
        return Err(HarnessError::Forbidden(
            "a phone can only approve a current review for a sandboxed task in this project".into(),
        )
        .into());
    }
    Ok(Json(json!({
        "decision": c.app.tasks.rule_decisions().record(&id, &request.sha256).await?
    })))
}
async fn create_task(
    State(c): State<Control>,
    Json(r): Json<TaskRequest>,
) -> ApiResult<Json<Value>> {
    if r.id.starts_with("portfolio-") {
        return Err(
            anyhow::anyhow!("portfolio task identifiers are reserved for the scheduler").into(),
        );
    }
    Ok(Json(json!({"task":c.app.create_task(r).await?})))
}
async fn cancel_task(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let result = c.app.tasks.cancel(&id).await?;
    if matches!(client, Client::Phone { .. }) {
        return Ok(Json(json!({"task":{"state":result.state}})));
    }
    Ok(Json(json!({"task":result})))
}
async fn cleanup_task(
    State(c): State<Control>,
    Path(id): Path<String>,
    Query(q): Query<RemovalQuery>,
) -> ApiResult<Json<Value>> {
    c.app
        .away
        .owners_step("Cleaning up a task's worktree")
        .await?;
    Ok(Json(
        json!({"task":c.app.tasks.cleanup(&id, q.discard_ignored.as_deref()).await?}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnerLanding {
    id: String,
}
async fn land_task(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
    Json(request): Json<OwnerLanding>,
) -> ApiResult<Json<Value>> {
    c.check_task_access(&id, &client).await?;
    c.app.away.owners_step("Landing a task").await?;
    let request = goblins_core::tasks::LandRequest {
        id: request.id,
        evidence: None,
    };
    Ok(Json(json!({
        "entry": c.app.tasks.land(&id, request, goblins_core::tasks::Lander::Owner).await?
    })))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TrainQuery {
    project: String,
}
async fn merge_train(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Query(q): Query<TrainQuery>,
) -> ApiResult<Json<Value>> {
    let mut train = c.app.tasks.train(&q.project).await?;
    if matches!(client, Client::Phone { .. }) {
        let visible = c.phone_task_ids().await?;
        train
            .entries
            .retain(|entry| visible.contains(&entry.task_id));
    }
    Ok(Json(serde_json::to_value(train)?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HoldRequest {
    reason: String,
}
async fn hold_merge_train(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(request): Json<HoldRequest>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"hold": c.app.tasks.hold_train(&id, &request.reason).await?}),
    ))
}
async fn release_merge_train(
    State(c): State<Control>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    c.app.tasks.release_train(&id).await?;
    Ok(Json(json!({"hold": null})))
}
async fn merge_train_entry(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    let entry = c.app.tasks.landing(&id).await?;
    c.check_task_access(&entry.task_id, &client).await?;
    Ok(Json(json!({"entry":entry})))
}
async fn remove_merge_train_entry(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    if matches!(client, Client::Phone { .. }) {
        let entry = c.app.tasks.landing(&id).await?;
        c.check_task_access(&entry.task_id, &client).await?;
    }
    c.app
        .away
        .owners_step("Removing a merge train entry")
        .await?;
    Ok(Json(
        json!({"entry": c.app.tasks.remove_landing(&id).await?}),
    ))
}
async fn cancel_gate(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path((id, gate)): Path<(String, String)>,
    Json(r): Json<Operation>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"gate":gate_view(c.app.gates.cancel(&id,&gate,&r.operation_id).await?,&client)}),
    ))
}
async fn mcp_operations(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    let operations = c.app.mcp.operations(&q.project_id).await?;
    if matches!(client, Client::Phone { .. }) {
        let statuses = operations.iter().map(mcp_status).collect::<Vec<_>>();
        return Ok(Json(json!({"operations":statuses})));
    }
    Ok(Json(json!({"operations":operations})))
}
async fn mcp_operation(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path((id, operation)): Path<(String, String)>,
    Query(q): Query<ProjectQuery>,
) -> ApiResult<Json<Value>> {
    let operation = c.app.mcp.operation(&q.project_id, &id, &operation).await?;
    if matches!(client, Client::Phone { .. }) {
        return Ok(Json(
            json!({"operation":operation.as_ref().map(mcp_status)}),
        ));
    }
    Ok(Json(json!({"operation":operation})))
}
async fn doctor(State(c): State<Control>) -> ApiResult<Json<Value>> {
    let snapshot = c.app.catalog.catalog().await?;
    let mut harnesses = Vec::new();
    for project in c.app.projects.list().await? {
        let acp_profiles =
            goblins_core::integrations::diagnose_acp_profiles(&snapshot, project.cwd.clone());
        let decision = c
            .app
            .catalog
            .route(&RouteRequest {
                project_dir: project.cwd,
                selection: Default::default(),
                execution_target: Default::default(),
                required_capabilities: std::collections::BTreeSet::from([
                    goblins_core::integrations::Capability::StructuredChat,
                ]),
                required_mcp_server_ids: vec![],
                browser_profile_id: None,
            })
            .await;
        harnesses.push(json!({
            "project_id":project.id,
            "routing":decision.as_ref().ok(),
            "error":decision.err().map(|e|e.to_string()),
            "acp_profiles":acp_profiles.as_ref().ok(),
            "acp_error":acp_profiles.err().map(|e|e.to_string()),
            "acp_catalog_revision":snapshot.revision,
            "acp_qualification":"configuration_only"
        }));
    }
    Ok(Json(
        json!({"version":env!("CARGO_PKG_VERSION"),"platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,
        "runtime":{"name":"herdr-core","required_version":goblins_core::herdr::PINNED_VERSION,"protocol_generation":goblins_core::herdr::PROTOCOL_GENERATION},
        "resources":c.sessions.resources().await?,"catalog_revision":snapshot.revision,"harnesses":harnesses,"dictation":c.app.speech.status(),
        "features":{"native_chat":["claude_code","codex","pi"],"terminal_attach":true,"mcp_transports":["stdio","http"],"browser_control":"mcp","autonomous_tasks":true,"remote_execution_nodes":false,"acp_driver":true}}),
    ))
}

async fn commit(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(r): Json<CommitRequest>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"commit":c.app.gates.commit(&id,r).await?})))
}
async fn commit_status(
    State(c): State<Control>,
    Path((id, operation)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"commit":c.app.gates.commit_status(&id,&operation).await?}),
    ))
}
async fn merge(
    State(c): State<Control>,
    Path(id): Path<String>,
    Json(r): Json<MergeRequest>,
) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"merge":c.app.gates.merge(&id,r).await?})))
}
async fn merge_status(
    State(c): State<Control>,
    Path((id, operation)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"merge":c.app.gates.merge_status(&id,&operation).await?}),
    ))
}

async fn resume_task(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
    Json(r): Json<goblins_core::tasks::ResumeTask>,
) -> ApiResult<Json<Value>> {
    c.check_task_access(&id, &client).await?;
    Ok(Json(json!({"task":c.app.tasks.resume(&id,r).await?})))
}

async fn takeover(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
    Json(r): Json<TakeoverRequest>,
) -> ApiResult<Json<Value>> {
    c.check_chat_access(&id, &client).await?;
    Ok(Json(json!({"takeover":c.app.chats.takeover(&id,r).await?})))
}
async fn takeovers(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    c.check_chat_access(&id, &client).await?;
    Ok(Json(json!({"takeovers":c.app.chats.takeovers(&id).await?})))
}
async fn cancel_takeover(
    State(c): State<Control>,
    Extension(client): Extension<Client>,
    Path((id, takeover)): Path<(String, String)>,
    Json(r): Json<Operation>,
) -> ApiResult<Json<Value>> {
    let result = c
        .app
        .chats
        .cancel_takeover(&id, &takeover, &r.operation_id)
        .await?;
    if matches!(client, Client::Phone { .. }) {
        return Ok(Json(json!({"takeover":{"state":result.state}})));
    }
    Ok(Json(json!({"takeover":result})))
}
