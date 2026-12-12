use crate::{
    application::Application,
    control::{ApiResult, Control},
    frame_socket,
};
use axum::{
    Json, Router,
    extract::{
        Path, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::{SinkExt, StreamExt, stream::SplitSink};
use goblins_core::site_tabs::{GoTo, Key, Notice, Pointer, ProjectView};
use serde::Deserialize;
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tokio::sync::broadcast::error::RecvError;

pub const BROWSER_PROTOCOL: &str = "goblins-browser";
const MAX_INBOUND_BYTES: usize = 4 * 1024;
const MAX_INBOUND_PER_SECOND: u32 = 250;
const SEND_LIMIT: Duration = Duration::from_secs(5);
const PING_EVERY: Duration = Duration::from_secs(15);
const FRAME_GAP: Duration = Duration::from_millis(1000 / 15);

pub fn routes() -> Router<Control> {
    Router::new()
        .route("/v2/browsers/{project_id}/ticket", post(ticket))
        .route("/v2/browsers/{project_id}/ws", get(socket))
}

fn answer(status: StatusCode, error: &str) -> Response {
    (status, Json(json!({"error": error}))).into_response()
}

async fn ticket(State(c): State<Control>, Path(project_id): Path<String>) -> ApiResult<Response> {
    if c.app.projects.get(&project_id).await.is_err() {
        return Ok(answer(
            StatusCode::NOT_FOUND,
            "this project is not registered",
        ));
    }
    let ticket = c.app.browser_tickets.mint(project_id.clone()).await?;
    Ok(Json(json!({
        "ticket": ticket,
        "path": format!("/v2/browsers/{project_id}/ws"),
    }))
    .into_response())
}

async fn socket(
    State(c): State<Control>,
    Path(project_id): Path<String>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> ApiResult<Response> {
    let offered = headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let Some(ticket) = frame_socket::ticket_in_protocols(offered, BROWSER_PROTOCOL) else {
        return Ok(answer(
            StatusCode::FORBIDDEN,
            "a browser ticket is required",
        ));
    };
    if !c.app.browser_tickets.redeem(&ticket, &project_id).await {
        return Ok(answer(
            StatusCode::FORBIDDEN,
            "the browser ticket is unknown, used, expired or for another project",
        ));
    }
    let viewing = c.app.browser_viewers.admit(&project_id);
    let app = c.app.clone();
    let tracked = c.app.engine_stop.tasks.token();
    let shutdown = c.app.engine_stop.token.clone();
    Ok(upgrade
        .protocols([BROWSER_PROTOCOL])
        .max_message_size(MAX_INBOUND_BYTES)
        .max_frame_size(MAX_INBOUND_BYTES)
        .on_upgrade(move |socket| async move {
            let _tracked = tracked;
            if shutdown.is_cancelled() {
                return;
            }
            match viewing {
                Some(_viewing) => serve(socket, app, project_id).await,
                None => close(socket, "too_many_viewers").await,
            }
        }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TabAction {
    Show,
    New,
    Close,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Inbound {
    Ack,
    Take,
    Release,
    Open {
        address: String,
    },
    Go {
        to: GoTo,
    },
    Tab {
        action: TabAction,
        tab: Option<String>,
        address: Option<String>,
    },
    Pointer(Pointer),
    Key(Key),
}

type Sink = SplitSink<WebSocket, Message>;

async fn send(sink: &mut Sink, message: Message) -> bool {
    matches!(
        tokio::time::timeout(SEND_LIMIT, sink.send(message)).await,
        Ok(Ok(()))
    )
}

fn notice(notice: &Notice) -> Message {
    Message::Text(serde_json::to_string(notice).unwrap_or_default().into())
}

async fn close(socket: WebSocket, reason: &str) {
    let (mut sink, _) = socket.split();
    let _ = send(
        &mut sink,
        notice(&Notice::Closed {
            reason: reason.into(),
        }),
    )
    .await;
    let _ = tokio::time::timeout(SEND_LIMIT, sink.close()).await;
}

async fn act(view: &ProjectView, message: Inbound) -> Option<Notice> {
    let refused = |address: &str, reason: String| Notice::Refused {
        address: address.chars().take(4096).collect(),
        reason,
    };
    match message {
        Inbound::Ack | Inbound::Take | Inbound::Release => None,
        Inbound::Open { address } => view
            .open(&address)
            .await
            .err()
            .map(|reason| refused(&address, reason)),
        Inbound::Tab {
            action: TabAction::New,
            address,
            ..
        } => view
            .new_tab(address.as_deref())
            .await
            .err()
            .map(|reason| refused(address.as_deref().unwrap_or_default(), reason)),
        Inbound::Tab {
            action: TabAction::Show,
            tab: Some(tab),
            ..
        } => view
            .show(&tab)
            .await
            .err()
            .map(|error| refused("", format!("{error:#}"))),
        Inbound::Tab {
            action: TabAction::Close,
            tab: Some(tab),
            ..
        } => view
            .close(&tab)
            .await
            .err()
            .map(|error| refused("", format!("{error:#}"))),
        Inbound::Tab { .. } => None,
        Inbound::Go { to } => view
            .go(to)
            .await
            .err()
            .map(|error| refused("", format!("{error:#}"))),
        Inbound::Pointer(pointer) => view
            .pointer(pointer)
            .await
            .err()
            .map(|_| refused("", "the page did not take the pointer".into())),
        Inbound::Key(key) => view
            .key(key)
            .await
            .err()
            .map(|_| refused("", "the page did not take the key".into())),
    }
}

async fn serve(socket: WebSocket, app: Arc<Application>, project_id: String) {
    let (mut sink, mut inbound) = socket.split();
    let view = match app.site_tabs.view(&project_id).await {
        Ok(view) => view,
        Err(error) => {
            let _ = send(
                &mut sink,
                notice(&Notice::Closed {
                    reason: format!("{error:#}"),
                }),
            )
            .await;
            let _ = tokio::time::timeout(SEND_LIMIT, sink.close()).await;
            return;
        }
    };
    let mut notices = view.notices();
    let mut frames = view.frames();
    let mut has_frame = frames.borrow().is_some();
    let mut is_awaiting_ack = false;
    let mut pace = tokio::time::interval(FRAME_GAP);
    pace.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut counted_since = tokio::time::Instant::now();
    let mut counted = 0;
    let mut keepalive =
        tokio::time::interval_at(tokio::time::Instant::now() + PING_EVERY, PING_EVERY);
    for opening in view.opening().await {
        if !send(&mut sink, notice(&opening)).await {
            return;
        }
    }
    let reason = loop {
        tokio::select! {
            biased;
            () = app.engine_stop.requested() => break Some("engine_stopping"),
            message = inbound.next() => {
                let Some(Ok(message)) = message else { break None };
                if counted_since.elapsed() >= Duration::from_secs(1) {
                    counted_since = tokio::time::Instant::now();
                    counted = 0;
                }
                counted += 1;
                if counted > MAX_INBOUND_PER_SECOND {
                    break Some("too_many_messages");
                }
                let text = match message {
                    Message::Text(text) => text,
                    Message::Close(_) => break None,
                    Message::Binary(_) => break Some("unexpected_message"),
                    Message::Ping(_) | Message::Pong(_) => continue,
                };
                let Ok(message) = serde_json::from_str::<Inbound>(&text) else {
                    break Some("unexpected_message");
                };
                if matches!(message, Inbound::Ack) {
                    is_awaiting_ack = false;
                }
                if let Some(answer) = act(&view, message).await
                    && !send(&mut sink, notice(&answer)).await
                {
                    break None;
                }
            }
            heard = notices.recv() => match heard {
                Ok(heard) => {
                    let is_closed = matches!(heard, Notice::Closed { .. });
                    if !send(&mut sink, notice(&heard)).await || is_closed {
                        break None;
                    }
                }
                Err(RecvError::Lagged(_)) => {
                    for opening in view.opening().await {
                        if !send(&mut sink, notice(&opening)).await {
                            break;
                        }
                    }
                }
                Err(RecvError::Closed) => break Some("browser_stopped"),
            },
            changed = frames.changed(), if !has_frame => {
                if changed.is_err() {
                    break Some("browser_stopped");
                }
                has_frame = frames.borrow_and_update().is_some();
            }
            _ = pace.tick(), if has_frame && !is_awaiting_ack => {
                let frame = frames.borrow_and_update().clone();
                has_frame = false;
                if let Some(frame) = frame {
                    if !send(&mut sink, Message::Binary(frame.as_ref().clone().into())).await {
                        break None;
                    }
                    is_awaiting_ack = true;
                }
            }
            _ = keepalive.tick() => {
                if !send(&mut sink, Message::Ping(Vec::new().into())).await {
                    break None;
                }
            }
        }
    };
    if let Some(reason) = reason {
        let _ = send(
            &mut sink,
            notice(&Notice::Closed {
                reason: reason.into(),
            }),
        )
        .await;
    }
    let _ = tokio::time::timeout(SEND_LIMIT, sink.close()).await;
}
