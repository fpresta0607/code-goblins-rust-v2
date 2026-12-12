use crate::control::{ApiError, ApiResult, Control};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use goblins_core::{
    agents::{AgentDefaults, Billing, utc_time},
    state::now_ms,
};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/accounts", get(accounts))
        .route(
            "/v2/agents/{id}/accounts/{account}/models",
            get(account_models),
        )
        .route("/v2/usage", get(usage))
        .route("/v2/agents/{id}/defaults", post(set_defaults))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UsageQuery {
    month: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DefaultsRequest {
    model: Option<String>,
    effort: Option<String>,
}

pub fn utc_month(at_ms: i64) -> String {
    utc_time(at_ms)[..7].to_owned()
}

fn is_month(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 7
        && bytes[4] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || byte.is_ascii_digit())
        && matches!(text[5..].parse::<u8>(), Ok(1..=12))
}

async fn accounts(State(c): State<Control>) -> ApiResult<Json<Value>> {
    Ok(Json(json!({"accounts": c.app.agents.accounts().await?})))
}

async fn account_models(
    State(c): State<Control>,
    Path((agent, account)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let catalog = c.app.decision_model.catalog();
    let models = c
        .app
        .agents
        .account_models(&agent, &account, catalog)
        .await?;
    Ok(Json(serde_json::to_value(models)?))
}

async fn usage(
    State(c): State<Control>,
    Query(query): Query<UsageQuery>,
    phone: Option<Extension<crate::phone::PhoneCaller>>,
) -> ApiResult<Json<Value>> {
    if !is_month(&query.month) {
        return Err(ApiError(anyhow::anyhow!("the month is written as YYYY-MM")));
    }
    let now = now_ms();
    let is_this_month = query.month == utc_month(now);
    let plans: Vec<Value> = c
        .app
        .agents
        .accounts()
        .await?
        .into_iter()
        .filter(|account| account.billing == Billing::Plan)
        .map(|account| {
            let mut plan = json!({"account_id": account.id, "provider": account.provider});
            let in_force = account.limit.filter(|limit| {
                is_this_month && limit.retry_at_ms.is_none_or(|resets| resets > now)
            });
            if let Some(limit) = in_force {
                plan["limit"] = json!({"message": limit.message, "reached_at_ms": limit.at_ms});
                if let Some(resets) = limit.retry_at_ms {
                    plan["resets_at_ms"] = json!(resets);
                }
            }
            plan
        })
        .collect();
    let keys: Vec<Value> = c
        .app
        .environment
        .keys()
        .await?
        .into_iter()
        .filter(|key| key.is_set)
        .map(|key| json!({"provider": key.provider.id}))
        .collect();
    let mut report = json!({"month": query.month, "plans": plans, "keys": keys});
    let actions = c
        .app
        .agents
        .actions_usage(&query.month, is_this_month && phone.is_none())
        .await?;
    if let Some(usage) = actions.usage {
        report["actions"] = serde_json::to_value(usage)?;
    }
    if let Some(failure) = actions.failure {
        report["actions_failure"] = json!(failure);
    }
    Ok(Json(report))
}

async fn set_defaults(
    State(c): State<Control>,
    Path(agent): Path<String>,
    Json(request): Json<DefaultsRequest>,
) -> ApiResult<Json<Value>> {
    let chosen = AgentDefaults {
        model: request.model,
        effort: request.effort,
    };
    Ok(Json(
        json!({"defaults": c.app.agents.set_defaults(&agent, chosen).await?}),
    ))
}
