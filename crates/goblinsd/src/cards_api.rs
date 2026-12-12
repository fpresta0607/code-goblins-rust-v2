use crate::{
    control::{ApiError, ApiResult, Control},
    phone::PhoneCaller,
};
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{Path, State},
    routing::{get, post},
};
use goblins_core::{
    agents::ElicitationAnswer,
    owner_cards::{self, Card, MAX_CARDS, budget_cards},
    secrets::SecretValue,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/cards", get(cards))
        .route("/v2/cards/{id}/allow", post(allow))
        .route("/v2/cards/{id}/withdraw", post(withdraw))
        .route("/v2/cards/{id}/decline", post(decline))
        .route("/v2/cards/{id}/answer", post(answer))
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
struct Nothing {}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum Answer {
    Accept {
        #[serde(default)]
        value: Option<SecretValue>,
    },
    Decline,
    Cancel,
}

async fn answer(
    State(c): State<Control>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    let answer = match body(&bytes)? {
        Answer::Accept { value } => ElicitationAnswer::Accept(value),
        Answer::Decline => ElicitationAnswer::Decline,
        Answer::Cancel => ElicitationAnswer::Cancel,
    };
    c.app.away.owners_step("Answering an agent").await?;
    c.app.agents.answer_elicitation(&id, answer)?;
    Ok(Json(json!({ "answered": true })))
}

async fn cards(
    State(c): State<Control>,
    phone: Option<Extension<PhoneCaller>>,
) -> ApiResult<Json<Value>> {
    let is_phone = phone.is_some();
    let mut cards: Vec<Card> = c
        .app
        .agents
        .elicitation_cards()
        .into_iter()
        .map(|card| if is_phone { card.for_phone() } else { card })
        .map(Card::Elicitation)
        .collect();
    cards.extend(
        c.app
            .key_requests
            .cards(&c.app.environment)
            .await?
            .into_iter()
            .map(Card::Key),
    );
    if !is_phone {
        cards.extend(
            budget_cards(&c.app.tasks.list().await?)
                .into_iter()
                .map(Card::BudgetSpent),
        );
    }
    cards.extend(
        c.app
            .agents
            .spend_cards()
            .await?
            .into_iter()
            .map(Card::Spend),
    );
    cards.extend(
        c.app
            .agents
            .sign_in_cards()
            .await?
            .into_iter()
            .map(Card::SignIn),
    );
    cards.extend(owner_cards::decisions(&c.sessions.store).await?);
    cards.truncate(MAX_CARDS);
    let mut reply = json!({ "cards": cards });
    if !is_phone {
        let approvals = c.app.agents.spend_approvals().await?;
        if !approvals.is_empty() {
            reply["spend_approvals"] =
                json!(approvals.into_iter().map(Card::Spend).collect::<Vec<_>>());
        }
    }
    Ok(Json(reply))
}

async fn decline(
    State(c): State<Control>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    body::<Nothing>(&bytes)?;
    if id.starts_with("spend-") {
        c.app.agents.decide_spend(&id, false).await?;
    } else if id.starts_with("notice-") {
        owner_cards::dismiss(&c.sessions.store, id).await?;
    } else {
        c.app.away.owners_step("Declining a key request").await?;
        c.app.key_requests.decline(&id).await?;
    }
    Ok(Json(json!({ "declined": true })))
}

async fn allow(
    State(c): State<Control>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    body::<Nothing>(&bytes)?;
    c.app.agents.decide_spend(&id, true).await?;
    Ok(Json(json!({ "allowed": true })))
}

async fn withdraw(
    State(c): State<Control>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    body::<Nothing>(&bytes)?;
    c.app.agents.withdraw_spend(&id).await?;
    Ok(Json(json!({ "withdrawn": true })))
}
