use crate::control::{ApiError, ApiResult, Control};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, State},
    routing::{get, post},
};
use goblins_core::owner_cards::{Card, MAX_CARDS};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/cards", get(cards))
        .route("/v2/cards/{id}/run", post(run))
        .route("/v2/cards/{id}/decline", post(decline))
        .route("/v2/cards/{id}/done", post(done))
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
struct Press {
    digest: String,
    client: String,
    #[serde(default)]
    send_output: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decline {
    digest: String,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Done {
    digest: String,
}

/// Sign-ins and keys come first and the runs list ends with those that are
/// over, so the bound drops only the oldest of those.
async fn cards(State(c): State<Control>) -> ApiResult<Json<Value>> {
    let mut cards: Vec<Card> = c
        .app
        .agents
        .sign_in_cards()
        .await?
        .into_iter()
        .map(Card::SignIn)
        .collect();
    cards.extend(
        c.app
            .cards
            .keys()
            .cards(&c.app.environment)
            .await?
            .into_iter()
            .map(Card::Key),
    );
    cards.extend(
        c.app
            .cards
            .list()
            .await?
            .into_iter()
            .map(|card| Card::Run(Box::new(card))),
    );
    cards.truncate(MAX_CARDS);
    Ok(Json(json!({ "cards": cards })))
}

async fn run(
    State(c): State<Control>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    let press: Press = body(&bytes)?;
    c.app.away.owners_step("Running a command").await?;
    let card = c
        .app
        .cards
        .press(&id, &press.digest, &press.client, press.send_output)
        .await?;
    Ok(Json(json!({ "card": Card::Run(Box::new(card)) })))
}

async fn decline(
    State(c): State<Control>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    let decline: Decline = body(&bytes)?;
    let card = c
        .app
        .cards
        .decline(&id, &decline.digest, &decline.note)
        .await?;
    Ok(Json(json!({ "card": Card::Run(Box::new(card)) })))
}

async fn done(
    State(c): State<Control>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> ApiResult<Json<Value>> {
    let done: Done = body(&bytes)?;
    c.app.cards.done(&id, &done.digest).await?;
    Ok(Json(json!({ "done": true })))
}
