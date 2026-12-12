use crate::control::{ApiError, ApiResult, Control};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State},
    routing::{get, post},
};
use goblins_core::{
    environment::{KeyStatus, Scope, VariableWrite},
    secrets::{SecretValue, StoreKind},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

pub const SIGNS_IN: &str = "signs in ";
const KEYS_LEFT_IN_THE_KEYRING: &str = "Keys saved in the Linux keyring by an earlier version of Goblins are not used on Windows; enter each one again.";

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/keys", get(keys))
        .route("/v2/keys/{provider}", post(save_key))
        .route("/v2/keys/{provider}/remove", post(remove_key))
        .route(
            "/v2/keys/{provider}/agents/{agent}/remove",
            post(take_key_away),
        )
        .route("/v2/secret-store", post(switch_store))
        .route("/v2/environment", get(all_projects_environment))
        .route("/v2/environment/{name}", post(set_all_projects_variable))
        .route(
            "/v2/environment/{name}/remove",
            post(remove_all_projects_variable),
        )
        .route("/v2/projects/{id}/environment", get(project_environment))
        .route(
            "/v2/projects/{id}/environment/{name}",
            post(set_project_variable),
        )
        .route(
            "/v2/projects/{id}/environment/{name}/remove",
            post(remove_project_variable),
        )
}

fn body<T: DeserializeOwned>(bytes: &Bytes) -> ApiResult<T> {
    serde_json::from_slice(bytes).map_err(|_| {
        ApiError(anyhow::anyhow!(
            "the request body does not match what this request takes"
        ))
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveKey {
    secret: SecretValue,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nothing {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SwitchStore {
    store: StoreKind,
}

async fn key_row(control: &Control, key: KeyStatus) -> ApiResult<Value> {
    let mut used_for: Vec<String> = key
        .provider
        .variables
        .iter()
        .map(|name| format!("sets {name}"))
        .collect();
    for id in &key.agent_ids {
        let name = match control.app.agents.status(id).await {
            Ok(status) => status.name,
            Err(goblins_core::agents::AgentError::NotFound(_)) => id.clone(),
            Err(error) => return Err(error.into()),
        };
        used_for.push(format!("{SIGNS_IN}{name}"));
    }
    let mut row = json!({
        "provider": key.provider.id,
        "provider_name": key.provider.name,
        "is_set": key.is_set,
        "used_for": used_for,
    });
    if !key.is_ready {
        row["failure"] = json!("Key not ready. The keychain did not finish saving the change.");
    }
    if let Some(updated_at_ms) = key.updated_at_ms {
        row["updated_at_ms"] = json!(updated_at_ms);
    }
    Ok(row)
}

async fn keys(State(c): State<Control>) -> ApiResult<Json<Value>> {
    let mut rows = Vec::new();
    for key in c.app.environment.keys().await? {
        rows.push(key_row(&c, key).await?);
    }
    let mut listed = json!({
        "keys": rows,
        "keyring": c.app.environment.keyring_state().await?,
        "store": c.app.environment.store_kind().await?
    });
    if c.app.environment.keyring_left_behind()? {
        listed["notice"] = json!(KEYS_LEFT_IN_THE_KEYRING);
    }
    Ok(Json(listed))
}

async fn save_key(
    State(c): State<Control>,
    Path(provider): Path<String>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    let request: SaveKey = body(&bytes)?;
    c.app.away.owners_step("Storing a provider key").await?;
    c.app
        .environment
        .save_key(&provider, &request.secret)
        .await?;
    let agents = c.app.agents.clone();
    let signing = provider.clone();
    c.app
        .engine_stop
        .tasks
        .spawn(async move { agents.sign_in_with_key(&signing).await })
        .await??;
    let key = c.app.environment.key(&provider).await?;
    Ok(Json(json!({"key": key_row(&c, key).await?})))
}

async fn remove_key(
    State(c): State<Control>,
    Path(provider): Path<String>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    body::<Nothing>(&bytes)?;
    c.app.away.owners_step("Removing a provider key").await?;
    let signed_out = c.app.environment.remove_key(&provider).await?;
    let agents = c.app.agents.clone();
    c.app
        .engine_stop
        .tasks
        .spawn(async move { agents.probe_agents(&signed_out).await })
        .await??;
    let key = c.app.environment.key(&provider).await?;
    Ok(Json(json!({"key": key_row(&c, key).await?})))
}

async fn environment(c: &Control, scope: Scope) -> ApiResult<Json<Value>> {
    Ok(Json(json!({
        "variables": c.app.environment.variables(&scope).await?,
        "requests": [],
        "keyring": c.app.environment.keyring_state().await?
    })))
}

async fn set_variable(
    c: &Control,
    scope: Scope,
    name: &str,
    bytes: &Bytes,
) -> ApiResult<Json<Value>> {
    let write: VariableWrite = body(bytes)?;
    c.app
        .away
        .owners_step("Setting an environment variable")
        .await?;
    let variable = c.app.environment.set_variable(&scope, name, write).await?;
    Ok(Json(json!({"variable": variable})))
}

async fn remove_variable(
    c: &Control,
    scope: Scope,
    name: &str,
    bytes: &Bytes,
) -> ApiResult<Json<Value>> {
    body::<Nothing>(bytes)?;
    c.app
        .away
        .owners_step("Removing an environment variable")
        .await?;
    c.app.environment.remove_variable(&scope, name).await?;
    Ok(Json(json!({"removed": true})))
}

async fn all_projects_environment(State(c): State<Control>) -> ApiResult<Json<Value>> {
    environment(&c, Scope::AllProjects).await
}

async fn project_environment(
    State(c): State<Control>,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    environment(&c, Scope::Project(id)).await
}

async fn set_all_projects_variable(
    State(c): State<Control>,
    Path(name): Path<String>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    set_variable(&c, Scope::AllProjects, &name, &bytes).await
}

async fn set_project_variable(
    State(c): State<Control>,
    Path((id, name)): Path<(String, String)>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    set_variable(&c, Scope::Project(id), &name, &bytes).await
}

async fn remove_all_projects_variable(
    State(c): State<Control>,
    Path(name): Path<String>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    remove_variable(&c, Scope::AllProjects, &name, &bytes).await
}

async fn remove_project_variable(
    State(c): State<Control>,
    Path((id, name)): Path<(String, String)>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    remove_variable(&c, Scope::Project(id), &name, &bytes).await
}

async fn take_key_away(
    State(c): State<Control>,
    Path((provider, agent)): Path<(String, String)>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    body::<Nothing>(&bytes)?;
    c.app
        .away
        .owners_step("Taking a provider key from an agent")
        .await?;
    let agents = c.app.agents.clone();
    let taken = provider.clone();
    c.app
        .engine_stop
        .tasks
        .spawn(async move { agents.take_key_away(&taken, &agent).await })
        .await??;
    let key = c.app.environment.key(&provider).await?;
    Ok(Json(json!({"key": key_row(&c, key).await?})))
}

async fn switch_store(State(c): State<Control>, bytes: Bytes) -> ApiResult<Json<Value>> {
    let request: SwitchStore = body(&bytes)?;
    c.app
        .away
        .owners_step("Moving secrets to another store")
        .await?;
    let switched = c.app.environment.move_secrets(request.store).await?;
    Ok(Json(json!({
        "keyring": c.app.environment.keyring_state().await?,
        "store": c.app.environment.store_kind().await?,
        "moved": switched.moved,
        "left_in_previous_store": switched.left_in_previous_store
    })))
}
