use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use goblins_core::driving::{DriverState, TAKE_CONTROL};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, watch};
use uuid::Uuid;

pub type Pending<'a, T> = Pin<Box<dyn Future<Output = anyhow::Result<T>> + Send + 'a>>;

pub const TICKET_LIFETIME: Duration = Duration::from_secs(30);
pub const OUTSTANDING_TICKETS: usize = 32;
const SEND_LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy)]
pub struct FrameLimits {
    pub frames_per_second: u32,
    pub max_frame_bytes: usize,
    pub max_inbound_bytes: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    #[default]
    Left,
    Middle,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerAction {
    Move,
    Down,
    Up,
    Wheel,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointerInput {
    pub action: PointerAction,
    pub x: u16,
    pub y: u16,
    #[serde(default)]
    pub button: Button,
    #[serde(default)]
    pub clicks: u8,
    #[serde(default)]
    pub delta_x: i16,
    #[serde(default)]
    pub delta_y: i16,
    #[serde(default)]
    pub modifiers: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyAction {
    Down,
    Up,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyInput {
    pub action: KeyAction,
    pub key: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub modifiers: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Inbound {
    Ack,
    Take,
    Release,
    Pointer(PointerInput),
    Key(KeyInput),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Outbound {
    Ready {
        width: u16,
        height: u16,
        media_type: String,
        take_control: String,
    },
    Driver(DriverState),
    Closed {
        reason: String,
    },
}

pub trait FrameSource: Send + Sync {
    fn size(&self) -> (u16, u16);
    fn media_type(&self) -> &'static str;
    fn frame(&self) -> Pending<'_, Vec<u8>>;
    fn take(&self) -> Pending<'_, ()>;
    fn release(&self) -> Pending<'_, ()>;
    fn pointer(&self, input: PointerInput) -> Pending<'_, ()>;
    fn key(&self, input: KeyInput) -> Pending<'_, ()>;
    fn driver(&self) -> watch::Receiver<DriverState>;
}

pub struct Tickets<T> {
    issued: Mutex<BTreeMap<String, (T, Instant)>>,
}

impl<T: Clone + PartialEq> Default for Tickets<T> {
    fn default() -> Self {
        Self {
            issued: Mutex::new(BTreeMap::new()),
        }
    }
}

impl<T: Clone + PartialEq> Tickets<T> {
    pub async fn mint(&self, target: T) -> anyhow::Result<String> {
        let ticket = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let mut issued = self.issued.lock().await;
        issued.retain(|_, (_, expires)| *expires > Instant::now());
        anyhow::ensure!(
            issued.len() < OUTSTANDING_TICKETS,
            "too many unused tickets are outstanding"
        );
        issued.insert(digest(&ticket), (target, Instant::now() + TICKET_LIFETIME));
        Ok(ticket)
    }

    pub async fn redeem(&self, ticket: &str, target: &T) -> bool {
        match self.issued.lock().await.remove(&digest(ticket)) {
            Some((issued_for, expires)) => issued_for == *target && expires > Instant::now(),
            None => false,
        }
    }
}

fn digest(ticket: &str) -> String {
    hex::encode(aws_lc_rs::digest::digest(
        &aws_lc_rs::digest::SHA256,
        ticket.as_bytes(),
    ))
}

pub fn ticket_in_protocols(protocols: &str, protocol: &str) -> Option<String> {
    let offered = protocols.split(',').map(str::trim).collect::<Vec<_>>();
    if !offered.contains(&protocol) {
        return None;
    }
    offered
        .iter()
        .find_map(|offer| offer.strip_prefix("ticket."))
        .map(str::to_owned)
}

async fn send(
    sink: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    message: Message,
) -> bool {
    matches!(
        tokio::time::timeout(SEND_LIMIT, sink.send(message)).await,
        Ok(Ok(()))
    )
}

fn text(message: &Outbound) -> Message {
    Message::Text(serde_json::to_string(message).unwrap_or_default().into())
}

pub async fn serve(socket: WebSocket, source: Arc<dyn FrameSource>, limits: FrameLimits) {
    let (mut sink, mut inbound) = socket.split();
    let (width, height) = source.size();
    let mut driver = source.driver();
    let mut is_driving = false;
    let mut awaiting_ack = false;
    let mut pace = tokio::time::interval(Duration::from_millis(
        1000 / u64::from(limits.frames_per_second.max(1)),
    ));
    pace.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let ready = Outbound::Ready {
        width,
        height,
        media_type: source.media_type().into(),
        take_control: TAKE_CONTROL.into(),
    };
    let first_driver = text(&Outbound::Driver(driver.borrow_and_update().clone()));
    let reason = 'session: {
        if !send(&mut sink, text(&ready)).await || !send(&mut sink, first_driver).await {
            break 'session "send_failed";
        }
        loop {
            tokio::select! {
                message = inbound.next() => {
                    let Some(Ok(message)) = message else { break 'session "closed_by_viewer" };
                    let Message::Text(message) = message else {
                        match message {
                            Message::Ping(_) | Message::Pong(_) => continue,
                            _ => break 'session "closed_by_viewer",
                        }
                    };
                    if message.len() > limits.max_inbound_bytes {
                        break 'session "message_too_large";
                    }
                    let Ok(message) = serde_json::from_str::<Inbound>(&message) else {
                        break 'session "message_not_understood";
                    };
                    let done = match message {
                        Inbound::Ack => {
                            awaiting_ack = false;
                            Ok(())
                        }
                        Inbound::Take => {
                            let taken = source.take().await;
                            is_driving = taken.is_ok();
                            taken
                        }
                        Inbound::Release if is_driving => {
                            is_driving = false;
                            source.release().await
                        }
                        Inbound::Release => Ok(()),
                        Inbound::Pointer(input) if is_driving => source.pointer(input).await,
                        Inbound::Key(input) if is_driving => source.key(input).await,
                        Inbound::Pointer(_) | Inbound::Key(_) => Ok(()),
                    };
                    if done.is_err() {
                        break 'session "screen_unavailable";
                    }
                }
                changed = driver.changed() => {
                    if changed.is_err() {
                        break 'session "screen_ended";
                    }
                    let state = driver.borrow_and_update().clone();
                    if !send(&mut sink, text(&Outbound::Driver(state))).await {
                        break 'session "send_failed";
                    }
                }
                _ = pace.tick(), if !awaiting_ack => {
                    let Ok(frame) = source.frame().await else { break 'session "screen_ended" };
                    if frame.len() > limits.max_frame_bytes {
                        continue;
                    }
                    if !send(&mut sink, Message::Binary(frame.into())).await {
                        break 'session "send_failed";
                    }
                    awaiting_ack = true;
                }
            }
        }
    };
    if is_driving {
        let _ = source.release().await;
    }
    let _ = send(
        &mut sink,
        text(&Outbound::Closed {
            reason: reason.into(),
        }),
    )
    .await;
    let _ = tokio::time::timeout(SEND_LIMIT, sink.close()).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use goblins_core::{computer::ActionRecord, driving::Driver};
    use serde_json::Value;

    const MESSAGES: &str = include_str!("../../../apps/web/src/gallery/screen-messages.json");

    #[test]
    fn the_screen_message_fixtures_match_the_socket_shapes() {
        let messages: Value = serde_json::from_str(MESSAGES).unwrap();
        let outbound = [
            (
                "ready",
                Outbound::Ready {
                    width: 1280,
                    height: 800,
                    media_type: "image/png".into(),
                    take_control: TAKE_CONTROL.into(),
                },
            ),
            (
                "driver_goblin",
                Outbound::Driver(DriverState {
                    who: Driver::Goblin,
                    chat_id: Some("chat-1".into()),
                    tool: Some("goblins_computer".into()),
                    refused: 0,
                }),
            ),
            (
                "driver_owner",
                Outbound::Driver(DriverState {
                    who: Driver::Owner,
                    chat_id: None,
                    tool: None,
                    refused: 1,
                }),
            ),
            (
                "closed",
                Outbound::Closed {
                    reason: "closed_by_viewer".into(),
                },
            ),
        ];

        assert_eq!(
            messages["outbound"].as_object().unwrap().len(),
            outbound.len()
        );
        for (name, message) in outbound {
            assert_eq!(
                serde_json::to_value(message).unwrap(),
                messages["outbound"][name],
                "{name}"
            );
        }
        let inbound = messages["inbound"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, message)| {
                (
                    name.as_str(),
                    serde_json::from_value::<Inbound>(message.clone())
                        .unwrap_or_else(|error| panic!("{name}: {error}")),
                )
            })
            .collect::<BTreeMap<_, _>>();
        assert_eq!(inbound["ack"], Inbound::Ack);
        assert_eq!(inbound["take"], Inbound::Take);
        assert_eq!(inbound["release"], Inbound::Release);
        assert_eq!(
            inbound["pointer"],
            Inbound::Pointer(PointerInput {
                action: PointerAction::Down,
                x: 640,
                y: 400,
                button: Button::Left,
                clicks: 1,
                delta_x: 0,
                delta_y: 0,
                modifiers: 0,
            })
        );
        assert!(matches!(
            &inbound["wheel"],
            Inbound::Pointer(PointerInput {
                action: PointerAction::Wheel,
                delta_y: 120,
                ..
            })
        ));
        assert!(matches!(
            &inbound["key"],
            Inbound::Key(KeyInput { action: KeyAction::Down, key, .. }) if key == "a"
        ));
        let ticket = &messages["ticket"];
        assert_eq!(
            ticket["answer"]["protocol"],
            crate::screens_api::SCREEN_PROTOCOL
        );
        let offered = ticket["socket_protocols"]
            .as_array()
            .unwrap()
            .iter()
            .map(|protocol| protocol.as_str().unwrap())
            .collect::<Vec<_>>()
            .join(", ");
        assert_eq!(
            ticket_in_protocols(&offered, crate::screens_api::SCREEN_PROTOCOL).as_deref(),
            ticket["answer"]["ticket"].as_str()
        );
        let actions: Vec<ActionRecord> =
            serde_json::from_value(messages["actions"]["answer"]["actions"].clone()).unwrap();
        assert_eq!(actions.len(), 1);
    }

    #[test]
    fn unknown_inbound_messages_and_fields_are_refused() {
        for refused in [
            r#"{"type":"open","address":"http://example.com"}"#,
            r#"{"type":"pointer","action":"move","x":1,"y":1,"extra":true}"#,
            r#"{"type":"key","action":"press","key":"a"}"#,
            r#"{"kind":"ack"}"#,
        ] {
            assert!(
                serde_json::from_str::<Inbound>(refused).is_err(),
                "{refused}"
            );
        }
    }
}
