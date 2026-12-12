use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use goblins_core::driving::{DriverState, TAKE_CONTROL};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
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
pub const VIEWERS_PER_TARGET: usize = 4;
pub const VIEWERS: usize = 16;
pub const ANOTHER_VIEWER_DRIVES: &str =
    "another viewer has control of this screen; it must release it first";
const SEND_LIMIT: Duration = Duration::from_secs(5);
const MAX_QUEUED_INPUTS: usize = 64;

#[derive(Debug, Clone, Copy)]
pub struct FrameLimits {
    pub frames_per_second: u32,
    pub max_frame_bytes: usize,
    pub max_inbound_bytes: usize,
    pub max_inbound_per_second: u32,
    pub ping_every: Duration,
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
    Refused {
        reason: String,
    },
    Closed {
        reason: String,
    },
}

pub trait FrameSource: Send + Sync {
    fn size(&self) -> (u16, u16);
    fn media_type(&self) -> &'static str;
    fn frame(&self) -> Pending<'_, Vec<u8>>;
    fn take(&self) -> Pending<'_, bool>;
    fn release(&self) -> Pending<'_, ()>;
    fn pointer(&self, input: PointerInput) -> Pending<'_, ()>;
    fn key(&self, input: KeyInput) -> Pending<'_, ()>;
    fn driver(&self) -> watch::Receiver<DriverState>;
}

pub struct Viewers<T: Ord> {
    open: Arc<std::sync::Mutex<BTreeMap<T, usize>>>,
    per_target: usize,
    total: usize,
}

pub struct Viewing<T: Ord> {
    open: Arc<std::sync::Mutex<BTreeMap<T, usize>>>,
    target: T,
}

impl<T: Ord + Clone> Viewers<T> {
    pub fn new(per_target: usize, total: usize) -> Self {
        Self {
            open: Arc::new(std::sync::Mutex::new(BTreeMap::new())),
            per_target,
            total,
        }
    }

    pub fn admit(&self, target: &T) -> Option<Viewing<T>> {
        let mut open = self.open.lock().unwrap_or_else(|held| held.into_inner());
        let here = open.get(target).copied().unwrap_or(0);
        if here >= self.per_target || open.values().sum::<usize>() >= self.total {
            return None;
        }
        open.insert(target.clone(), here + 1);
        Some(Viewing {
            open: self.open.clone(),
            target: target.clone(),
        })
    }
}

impl<T: Ord> Drop for Viewing<T> {
    fn drop(&mut self) {
        let mut open = self.open.lock().unwrap_or_else(|held| held.into_inner());
        if let Some(count) = open.get_mut(&self.target) {
            *count -= 1;
            if *count == 0 {
                open.remove(&self.target);
            }
        }
    }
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

enum Done {
    Taken(anyhow::Result<bool>),
    Released(anyhow::Result<()>),
    Passed(anyhow::Result<()>),
}

type Working<'a> = Pin<Box<dyn Future<Output = Done> + Send + 'a>>;

fn work(source: &dyn FrameSource, message: Inbound, is_driving: bool) -> Working<'_> {
    match message {
        Inbound::Take if is_driving => Box::pin(async { Done::Taken(Ok(true)) }),
        Inbound::Take => Box::pin(async move { Done::Taken(source.take().await) }),
        Inbound::Release if is_driving => {
            Box::pin(async move { Done::Released(source.release().await) })
        }
        Inbound::Pointer(input) if is_driving => {
            Box::pin(async move { Done::Passed(source.pointer(input).await) })
        }
        Inbound::Key(input) if is_driving => {
            Box::pin(async move { Done::Passed(source.key(input).await) })
        }
        Inbound::Release => Box::pin(async { Done::Released(Ok(())) }),
        Inbound::Ack | Inbound::Pointer(_) | Inbound::Key(_) => {
            Box::pin(async { Done::Passed(Ok(())) })
        }
    }
}

async fn finish<T, F: Future<Output = T> + Unpin>(running: &mut Option<F>) -> T {
    match running {
        Some(future) => future.await,
        None => std::future::pending().await,
    }
}

pub async fn refuse(socket: WebSocket, reason: &str) {
    let (mut sink, _) = socket.split();
    let _ = send(
        &mut sink,
        text(&Outbound::Closed {
            reason: reason.into(),
        }),
    )
    .await;
    let _ = tokio::time::timeout(SEND_LIMIT, sink.close()).await;
}

pub async fn serve(
    socket: WebSocket,
    source: Arc<dyn FrameSource>,
    limits: FrameLimits,
    shutdown: tokio_util::sync::CancellationToken,
) {
    let (mut sink, mut inbound) = socket.split();
    let (width, height) = source.size();
    let mut driver = source.driver();
    let mut is_driving = false;
    let mut awaiting_ack = false;
    let mut is_awaiting_pong = false;
    let mut queued = VecDeque::new();
    let mut working: Option<Working<'_>> = None;
    let mut is_taking = false;
    let mut fetching: Option<Pending<'_, Vec<u8>>> = None;
    let mut counted_since = tokio::time::Instant::now();
    let mut counted = 0;
    let mut pace = tokio::time::interval(Duration::from_millis(
        1000 / u64::from(limits.frames_per_second.max(1)),
    ));
    pace.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut keepalive = tokio::time::interval_at(
        tokio::time::Instant::now() + limits.ping_every,
        limits.ping_every,
    );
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
            if working.is_none()
                && let Some(next) = queued.pop_front()
            {
                is_taking = next == Inbound::Take && !is_driving;
                working = Some(work(&*source, next, is_driving));
            }
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break 'session "engine_stopping",
                message = inbound.next() => {
                    let Some(Ok(message)) = message else { break 'session "closed_by_viewer" };
                    if counted_since.elapsed() >= Duration::from_secs(1) {
                        counted_since = tokio::time::Instant::now();
                        counted = 0;
                    }
                    counted += 1;
                    if counted > limits.max_inbound_per_second {
                        break 'session "too_many_messages";
                    }
                    let Message::Text(message) = message else {
                        match message {
                            Message::Pong(_) => {
                                is_awaiting_pong = false;
                                continue;
                            }
                            Message::Ping(_) => continue,
                            _ => break 'session "closed_by_viewer",
                        }
                    };
                    if message.len() > limits.max_inbound_bytes {
                        break 'session "message_too_large";
                    }
                    let Ok(message) = serde_json::from_str::<Inbound>(&message) else {
                        break 'session "message_not_understood";
                    };
                    if message == Inbound::Ack {
                        awaiting_ack = false;
                    } else if message == Inbound::Release && is_taking {
                        working = None;
                        is_taking = false;
                        queued.retain(|waiting| *waiting != Inbound::Take);
                    } else if queued.len() >= MAX_QUEUED_INPUTS {
                        break 'session "too_many_messages";
                    } else {
                        queued.push_back(message);
                    }
                }
                done = finish(&mut working), if working.is_some() => {
                    working = None;
                    is_taking = false;
                    match done {
                        Done::Taken(Ok(true)) => is_driving = true,
                        Done::Taken(Ok(false)) => {
                            let refused = Outbound::Refused {
                                reason: ANOTHER_VIEWER_DRIVES.into(),
                            };
                            if !send(&mut sink, text(&refused)).await {
                                break 'session "send_failed";
                            }
                        }
                        Done::Released(Ok(())) => is_driving = false,
                        Done::Passed(Ok(())) => {}
                        Done::Taken(Err(_)) | Done::Released(Err(_)) | Done::Passed(Err(_)) => {
                            break 'session "screen_unavailable";
                        }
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
                _ = keepalive.tick() => {
                    if is_awaiting_pong {
                        break 'session "no_pong";
                    }
                    if !send(&mut sink, Message::Ping(Default::default())).await {
                        break 'session "send_failed";
                    }
                    is_awaiting_pong = true;
                }
                frame = finish(&mut fetching), if fetching.is_some() => {
                    fetching = None;
                    let Ok(frame) = frame else { break 'session "screen_ended" };
                    if frame.len() > limits.max_frame_bytes {
                        break 'session "frame_too_large";
                    }
                    if !send(&mut sink, Message::Binary(frame.into())).await {
                        break 'session "send_failed";
                    }
                    awaiting_ack = true;
                }
                _ = pace.tick(), if !awaiting_ack && fetching.is_none() => {
                    fetching = Some(source.frame());
                }
            }
        }
    };
    drop(fetching);
    if is_driving && let Some(unfinished) = working {
        is_driving = !matches!(unfinished.await, Done::Released(Ok(())));
    }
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
    use goblins_core::{
        computer::{ActionRecord, EvictedAction},
        driving::Driver,
    };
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
                "refused",
                Outbound::Refused {
                    reason: ANOTHER_VIEWER_DRIVES.into(),
                },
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
        let gone: Vec<EvictedAction> =
            serde_json::from_value(messages["actions"]["answer"]["no_longer_kept"].clone())
                .unwrap();
        assert_eq!(gone[0].detail, goblins_core::computer::NO_LONGER_KEPT);
        assert_eq!(messages["actions"]["answer"]["dropped"], 0);
    }

    struct StillSource {
        frame: Vec<u8>,
        driver: watch::Sender<DriverState>,
    }

    impl StillSource {
        fn showing(frame: Vec<u8>) -> Arc<dyn FrameSource> {
            Arc::new(Self {
                frame,
                driver: watch::Sender::new(DriverState {
                    who: Driver::Goblin,
                    chat_id: None,
                    tool: None,
                    refused: 0,
                }),
            })
        }
    }

    impl FrameSource for StillSource {
        fn size(&self) -> (u16, u16) {
            (4, 4)
        }

        fn media_type(&self) -> &'static str {
            "image/png"
        }

        fn frame(&self) -> Pending<'_, Vec<u8>> {
            Box::pin(async move { Ok(self.frame.clone()) })
        }

        fn take(&self) -> Pending<'_, bool> {
            Box::pin(async { Ok(true) })
        }

        fn release(&self) -> Pending<'_, ()> {
            Box::pin(async { Ok(()) })
        }

        fn pointer(&self, _: PointerInput) -> Pending<'_, ()> {
            Box::pin(async { Ok(()) })
        }

        fn key(&self, _: KeyInput) -> Pending<'_, ()> {
            Box::pin(async { Ok(()) })
        }

        fn driver(&self) -> watch::Receiver<DriverState> {
            self.driver.subscribe()
        }
    }

    const TEST_LIMITS: FrameLimits = FrameLimits {
        frames_per_second: 15,
        max_frame_bytes: 64,
        max_inbound_bytes: 1024,
        max_inbound_per_second: 5,
        ping_every: Duration::from_secs(30),
    };
    const WAIT: Duration = Duration::from_secs(30);

    type Viewer = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

    async fn viewer(source: Arc<dyn FrameSource>, limits: FrameLimits) -> Viewer {
        viewer_until(source, limits, Default::default()).await
    }

    async fn viewer_until(
        source: Arc<dyn FrameSource>,
        limits: FrameLimits,
        shutdown: tokio_util::sync::CancellationToken,
    ) -> Viewer {
        let app =
            axum::Router::new().route(
                "/",
                axum::routing::get(move |upgrade: axum::extract::WebSocketUpgrade| {
                    let source = source.clone();
                    let shutdown = shutdown.clone();
                    async move {
                        upgrade.on_upgrade(move |socket| serve(socket, source, limits, shutdown))
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let stream = tokio::net::TcpStream::connect(address).await.unwrap();
        tokio_tungstenite::client_async(format!("ws://{address}/"), stream)
            .await
            .unwrap()
            .0
    }

    #[tokio::test]
    async fn shutdown_closes_a_connected_viewer_without_waiting_for_input() {
        let shutdown = tokio_util::sync::CancellationToken::new();
        let mut viewer = viewer_until(
            StillSource::showing(vec![1; 8]),
            TEST_LIMITS,
            shutdown.clone(),
        )
        .await;

        shutdown.cancel();

        assert_eq!(closed_reason(&mut viewer).await, "engine_stopping");
    }

    async fn closed_reason(viewer: &mut Viewer) -> Value {
        loop {
            let message = tokio::time::timeout(WAIT, viewer.next())
                .await
                .expect("the socket fell silent")
                .expect("the socket closed without saying why")
                .unwrap();
            if let tokio_tungstenite::tungstenite::Message::Text(said) = message {
                let said: Value = serde_json::from_str(&said).unwrap();
                if said["type"] == "closed" {
                    return said["reason"].clone();
                }
            }
        }
    }

    #[tokio::test]
    async fn a_viewer_that_answers_pings_stays_and_one_that_does_not_is_closed() {
        let pinging = FrameLimits {
            ping_every: Duration::from_millis(50),
            max_inbound_per_second: 100,
            ..TEST_LIMITS
        };
        let mut answering = viewer(StillSource::showing(vec![1; 8]), pinging).await;
        let mut pings = 0;
        while pings < 4 {
            let message = tokio::time::timeout(WAIT, answering.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            pings += usize::from(message.is_ping());
            assert!(!message.is_close(), "{message:?}");
        }
        let mut silent = viewer(StillSource::showing(vec![1; 8]), pinging).await;
        let mut seen = Vec::new();

        while !seen.windows(7).any(|bytes| bytes == b"no_pong") {
            let read = tokio::time::timeout(
                WAIT,
                tokio::io::AsyncReadExt::read_buf(silent.get_mut(), &mut seen),
            )
            .await
            .expect("the silent viewer was never closed")
            .unwrap();
            assert_ne!(read, 0, "the socket ended without saying no_pong");
        }
    }

    #[tokio::test]
    async fn a_flood_of_messages_closes_the_socket_and_says_why() {
        let mut viewer = viewer(StillSource::showing(vec![1; 8]), TEST_LIMITS).await;

        for _ in 0..=TEST_LIMITS.max_inbound_per_second {
            viewer
                .send(tokio_tungstenite::tungstenite::Message::text(
                    r#"{"type":"release"}"#,
                ))
                .await
                .unwrap();
        }

        assert_eq!(closed_reason(&mut viewer).await, "too_many_messages");
    }

    #[tokio::test]
    async fn a_frame_over_the_limit_closes_the_socket_and_says_why() {
        let mut viewer = viewer(
            StillSource::showing(vec![1; TEST_LIMITS.max_frame_bytes + 1]),
            TEST_LIMITS,
        )
        .await;

        assert_eq!(closed_reason(&mut viewer).await, "frame_too_large");
    }

    struct SlowInputSource {
        held: Mutex<()>,
        started: tokio::sync::Notify,
        may_finish: tokio::sync::Notify,
        steps: std::sync::Mutex<Vec<&'static str>>,
        driver: watch::Sender<DriverState>,
    }

    impl SlowInputSource {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                held: Mutex::new(()),
                started: tokio::sync::Notify::new(),
                may_finish: tokio::sync::Notify::new(),
                steps: std::sync::Mutex::new(Vec::new()),
                driver: watch::Sender::new(DriverState {
                    who: Driver::Goblin,
                    chat_id: None,
                    tool: None,
                    refused: 0,
                }),
            })
        }

        fn step(&self, step: &'static str) {
            self.steps.lock().unwrap().push(step);
        }
    }

    impl FrameSource for SlowInputSource {
        fn size(&self) -> (u16, u16) {
            (4, 4)
        }

        fn media_type(&self) -> &'static str {
            "image/png"
        }

        fn frame(&self) -> Pending<'_, Vec<u8>> {
            Box::pin(async move {
                self.started.notified().await;
                self.step("screen ended");
                self.may_finish.notify_one();
                anyhow::bail!("the display stopped answering")
            })
        }

        fn take(&self) -> Pending<'_, bool> {
            Box::pin(async { Ok(true) })
        }

        fn release(&self) -> Pending<'_, ()> {
            Box::pin(async move {
                let _held = self.held.lock().await;
                self.step("released");
                Ok(())
            })
        }

        fn pointer(&self, _: PointerInput) -> Pending<'_, ()> {
            Box::pin(async { Ok(()) })
        }

        fn key(&self, _: KeyInput) -> Pending<'_, ()> {
            Box::pin(async move {
                let _held = self.held.lock().await;
                self.started.notify_one();
                self.may_finish.notified().await;
                self.step("key passed");
                Ok(())
            })
        }

        fn driver(&self) -> watch::Receiver<DriverState> {
            self.driver.subscribe()
        }
    }

    #[tokio::test]
    async fn a_session_that_ends_during_an_input_finishes_it_then_releases() {
        let source = SlowInputSource::new();
        let mut viewer = viewer(source.clone(), TEST_LIMITS).await;

        for message in [
            r#"{"type":"take"}"#,
            r#"{"type":"key","action":"down","key":"a"}"#,
        ] {
            viewer
                .send(tokio_tungstenite::tungstenite::Message::text(message))
                .await
                .unwrap();
        }

        assert_eq!(closed_reason(&mut viewer).await, "screen_ended");
        assert_eq!(
            *source.steps.lock().unwrap(),
            ["screen ended", "key passed", "released"]
        );
    }

    #[test]
    fn viewers_are_counted_for_each_target_and_in_all() {
        let viewers = Viewers::new(2, 3);

        let first = viewers.admit(&"quest-1").unwrap();
        let _second = viewers.admit(&"quest-1").unwrap();
        let third_on_one = viewers.admit(&"quest-1");
        let _other = viewers.admit(&"quest-2").unwrap();
        let over_all = viewers.admit(&"quest-3");
        drop(first);
        let after_one_left = viewers.admit(&"quest-3");

        assert!(third_on_one.is_none());
        assert!(over_all.is_none());
        assert!(after_one_left.is_some());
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
