use crate::control::{ApiError, ApiResult, Control};
use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use goblins_core::{agents::Billing, state::now_ms};
use serde::Deserialize;
use serde_json::{Value, json};

const DAY_MS: i64 = 86_400_000;

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/accounts", get(accounts))
        .route("/v2/usage", get(usage))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UsageQuery {
    month: String,
}

pub fn utc_month(at_ms: i64) -> String {
    let days = at_ms.div_euclid(DAY_MS) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_based = (5 * day_of_year + 2) / 153;
    let month = if march_based < 10 {
        march_based + 3
    } else {
        march_based - 9
    };
    let year = era * 400 + year_of_era + i64::from(month <= 2);
    format!("{year:04}-{month:02}")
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

async fn usage(
    State(c): State<Control>,
    Query(query): Query<UsageQuery>,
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
    Ok(Json(
        json!({"month": query.month, "plans": plans, "keys": keys}),
    ))
}
