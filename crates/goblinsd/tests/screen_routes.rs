#![cfg(target_os = "linux")]

use futures_util::{SinkExt, StreamExt};
use goblins_core::{
    bridge::BridgeScope, driving::Driver, projects::RegisterProject, resources::ResourcePolicy,
    session::SessionService, workflow::WorkflowService,
};
use goblinsd::{
    application::Application,
    control::{ConnectionInfo, Control, router},
};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    net::SocketAddr,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};
use tempfile::TempDir;
use tokio::net::TcpStream;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, client_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{
            ChangeWindowAttributesAux, ConnectionExt as _, CreateGCAux, EventMask, ImageFormat,
            KeyButMask,
        },
    },
    rust_connection::{DefaultStream, RustConnection},
    wrapper::ConnectionExt as _,
};

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const OWNER_TOKEN: &str = "screen-owner-token";
const WAIT: Duration = Duration::from_secs(30);

type Viewer = WebSocketStream<MaybeTlsStream<TcpStream>>;

fn policy() -> ResourcePolicy {
    ResourcePolicy {
        host_memory_reserve_bytes: 0,
        host_memory_reserve_percent: 0,
        memory_budget_bytes: Some(64 * 1024 * 1024),
        cpu_slot_budget: Some(1),
        max_concurrent_jobs: 1,
        disk_floor_bytes: 0,
        max_snapshot_age_ms: 60_000,
    }
}

struct Fixture {
    _root: TempDir,
    address: SocketAddr,
    application: Arc<Application>,
    client: reqwest::Client,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        fs::create_dir_all(&tools).unwrap();
        fs::write(tools.join("hc"), PEER.replace("\r\n", "\n")).unwrap();
        fs::set_permissions(tools.join("hc"), fs::Permissions::from_mode(0o700)).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let state = root.path().join("state");
        let service =
            SessionService::open(&state, &tools.join("hc"), "goblins-screen-test", policy())
                .await
                .unwrap();
        let application = Application::open(
            service.clone(),
            PathBuf::from(env!("CARGO_BIN_EXE_goblinsd")),
            format!("http://{address}"),
        )
        .await
        .unwrap();
        let app = router(Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows: WorkflowService::open(service).await.unwrap(),
            connection: ConnectionInfo {
                protocol_version: 1,
                address,
                instance: OWNER_TOKEN.into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let quest = state.join("worktrees/main/quest-1");
        fs::create_dir_all(&quest).unwrap();
        application
            .projects
            .register(RegisterProject {
                id: "quest-1".into(),
                name: "Quest".into(),
                cwd: quest.clone(),
            })
            .await
            .unwrap();
        application
            .computer
            .screens()
            .open("quest-1", &quest)
            .await
            .unwrap();
        Self {
            _root: root,
            address,
            application,
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
        }
    }

    fn display_socket(&self) -> PathBuf {
        self._root
            .path()
            .join("state")
            .canonicalize()
            .unwrap()
            .join("screens/main/quest-1/x11/X47")
    }

    fn origin(&self) -> String {
        format!("http://{}", self.address)
    }

    async fn mint(&self, credential: Option<(&str, String)>) -> (u16, Value) {
        let mut request = self
            .client
            .post(format!("{}/v2/screens/quest-1/ticket", self.origin()))
            .header("Origin", self.origin());
        if let Some((name, value)) = credential {
            request = request.header(name, value);
        }
        let reply = request.send().await.unwrap();
        let status = reply.status().as_u16();
        (status, reply.json().await.unwrap_or(Value::Null))
    }

    async fn owner_ticket(&self) -> String {
        let (status, reply) = self
            .mint(Some(("X-Goblins-Token", OWNER_TOKEN.into())))
            .await;
        assert_eq!(status, 200, "{reply}");
        reply["ticket"].as_str().unwrap().to_owned()
    }

    async fn view(&self, ticket: &str, has_origin: bool) -> Result<Viewer, String> {
        let mut request = format!("ws://{}/v2/screens/quest-1/ws", self.address)
            .into_client_request()
            .unwrap();
        let headers = request.headers_mut();
        headers.insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_str(&format!("goblins-screen, ticket.{ticket}")).unwrap(),
        );
        if has_origin {
            headers.insert("Origin", HeaderValue::from_str(&self.origin()).unwrap());
        }
        let stream = TcpStream::connect(self.address).await.unwrap();
        client_async(request, MaybeTlsStream::Plain(stream))
            .await
            .map(|(viewer, _)| viewer)
            .map_err(|error| error.to_string())
    }

    async fn goblin_looks(&self, operation_id: &str) -> Value {
        let mut arguments = Map::new();
        arguments.insert("operation_id".into(), operation_id.into());
        arguments.insert("target".into(), json!({"screen": true}));
        arguments.insert("action".into(), "screenshot".into());
        self.application
            .computer
            .act("quest-1", "chat-1", arguments)
            .await
            .unwrap()
    }
}

fn paint_noise(socket: &Path) {
    let connection = display(socket);
    let screen = &connection.setup().roots[0];
    let (root, width, height, depth) = (
        screen.root,
        screen.width_in_pixels,
        screen.height_in_pixels,
        screen.root_depth,
    );
    let pen = connection.generate_id().unwrap();
    connection
        .create_gc(pen, root, &CreateGCAux::new())
        .unwrap();
    let mut noise = fs::File::open("/dev/urandom").unwrap();
    let strip = 40;
    for top in (0..height).step_by(usize::from(strip)) {
        let mut pixels = vec![0; usize::from(width) * usize::from(strip) * 4];
        noise.read_exact(&mut pixels).unwrap();
        connection
            .put_image(
                ImageFormat::Z_PIXMAP,
                root,
                pen,
                width,
                strip,
                0,
                i16::try_from(top).unwrap(),
                0,
                depth,
                &pixels,
            )
            .unwrap();
    }
    connection.sync().unwrap();
}

fn display(socket: &Path) -> RustConnection {
    let stream = std::os::unix::net::UnixStream::connect(socket).unwrap();
    let (stream, _) = DefaultStream::from_unix_stream(stream).unwrap();
    RustConnection::connect_to_stream(stream, 0).unwrap()
}

fn report_presses(socket: &Path, presses: tokio::sync::mpsc::UnboundedSender<&'static str>) {
    let connection = display(socket);
    let root = connection.setup().roots[0].root;
    connection
        .change_window_attributes(
            root,
            &ChangeWindowAttributesAux::new()
                .event_mask(EventMask::KEY_PRESS | EventMask::BUTTON_PRESS),
        )
        .unwrap();
    connection.sync().unwrap();
    presses.send("watching").unwrap();
    while let Ok(event) = connection.wait_for_event() {
        let pressed = match event {
            Event::KeyPress(_) => "key",
            Event::ButtonPress(_) => "button",
            _ => continue,
        };
        if presses.send(pressed).is_err() {
            return;
        }
    }
}

async fn next_press(
    presses: &mut tokio::sync::mpsc::UnboundedReceiver<&'static str>,
) -> &'static str {
    tokio::time::timeout(WAIT, presses.recv())
        .await
        .expect("the display saw no press")
        .unwrap()
}

fn is_anything_held(socket: &Path) -> bool {
    let connection = display(socket);
    let root = connection.setup().roots[0].root;
    let keys = connection.query_keymap().unwrap().reply().unwrap().keys;
    let pointer = connection.query_pointer(root).unwrap().reply().unwrap();
    let buttons = KeyButMask::BUTTON1
        | KeyButMask::BUTTON2
        | KeyButMask::BUTTON3
        | KeyButMask::BUTTON4
        | KeyButMask::BUTTON5;
    keys.iter().any(|byte| *byte != 0) || u16::from(pointer.mask) & u16::from(buttons) != 0
}

async fn next_text(viewer: &mut Viewer, kind: &str) -> Value {
    loop {
        let message = tokio::time::timeout(WAIT, viewer.next())
            .await
            .expect("the screen socket fell silent")
            .expect("the screen socket closed")
            .unwrap();
        match message {
            Message::Text(text) => {
                let value: Value = serde_json::from_str(&text).unwrap();
                if value["type"] == kind {
                    return value;
                }
            }
            Message::Binary(_) => viewer
                .send(Message::text(r#"{"type":"ack"}"#))
                .await
                .unwrap(),
            _ => {}
        }
    }
}

async fn driver_until(viewer: &mut Viewer, is_wanted: impl Fn(&Value) -> bool) -> Value {
    loop {
        let driver = next_text(viewer, "driver").await;
        if is_wanted(&driver) {
            return driver;
        }
    }
}

async fn next_frame(viewer: &mut Viewer) -> Vec<u8> {
    loop {
        let message = tokio::time::timeout(WAIT, viewer.next())
            .await
            .expect("the screen socket sent no frame")
            .expect("the screen socket closed")
            .unwrap();
        if let Message::Binary(frame) = message {
            return frame.to_vec();
        }
    }
}

async fn send(viewer: &mut Viewer, message: Value) {
    viewer
        .send(Message::text(message.to_string()))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn test_screen_ticket_works_once_with_owner_token() {
    let f = Fixture::new().await;
    let (unsigned, refused) = f.mint(None).await;
    assert_eq!(unsigned, 403, "{refused}");
    assert!(refused.get("ticket").is_none());
    let ticket = f.owner_ticket().await;

    let mut viewer = f.view(&ticket, true).await.unwrap();
    let ready = next_text(&mut viewer, "ready").await;
    let frame = next_frame(&mut viewer).await;
    let again = f.view(&ticket, true).await;
    let without_origin = f.view(&f.owner_ticket().await, false).await;

    assert_eq!(ready["width"], 1280);
    assert_eq!(ready["height"], 800);
    assert_eq!(ready["media_type"], "image/png");
    assert_eq!(ready["take_control"], goblins_core::driving::TAKE_CONTROL);
    assert!(frame.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(again.is_err(), "a used ticket opened the screen again");
    assert!(
        without_origin.is_err(),
        "a ticket worked without the local Origin"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn test_goblin_refused_while_owner_drives() {
    let f = Fixture::new().await;
    let mut viewer = f.view(&f.owner_ticket().await, true).await.unwrap();
    next_text(&mut viewer, "ready").await;
    assert_eq!(f.goblin_looks("before").await["state"], "complete");

    send(&mut viewer, json!({"type": "take"})).await;
    let taken = driver_until(&mut viewer, |driver| driver["who"] == "owner").await;
    let refused = f.goblin_looks("while-owner").await;
    send(
        &mut viewer,
        json!({"type": "pointer", "action": "move", "x": 20, "y": 20}),
    )
    .await;
    send(
        &mut viewer,
        json!({"type": "key", "action": "down", "key": "a", "code": "KeyA"}),
    )
    .await;
    send(
        &mut viewer,
        json!({"type": "key", "action": "up", "key": "a", "code": "KeyA"}),
    )
    .await;
    let counted = driver_until(&mut viewer, |driver| driver["refused"] == 1).await;
    send(&mut viewer, json!({"type": "release"})).await;
    let released = driver_until(&mut viewer, |driver| driver["who"] == "goblin").await;

    assert_eq!(taken["who"], "owner", "{taken}");
    assert_eq!(refused["state"], "refused", "{refused}");
    assert_eq!(refused["refusal"], "owner_input");
    assert!(
        f.application
            .computer
            .record("quest-1", "while-owner")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(counted["refused"], 1, "{counted}");
    assert_eq!(released["who"], "goblin", "{released}");
    assert_eq!(f.goblin_looks("after").await["state"], "complete");

    send(&mut viewer, json!({"type": "take"})).await;
    driver_until(&mut viewer, |driver| driver["who"] == "owner").await;
    drop(viewer);
    let mut driver = f
        .application
        .computer
        .screens()
        .running("quest-1")
        .await
        .unwrap()
        .driving
        .watch();
    tokio::time::timeout(
        WAIT,
        driver.wait_for(|state| state.who == goblins_core::driving::Driver::Goblin),
    )
    .await
    .expect("closing the socket did not hand the screen back")
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn test_bridge_capability_mints_no_screen_ticket() {
    let f = Fixture::new().await;
    let descriptor = f
        .application
        .bridge
        .prepare(BridgeScope {
            chat_id: "chat-1".into(),
            project_id: "quest-1".into(),
            server_ids: BTreeSet::new(),
            browser_ids: BTreeSet::new(),
            read_only: false,
        })
        .await
        .unwrap();
    let descriptor: Value = serde_json::from_slice(&fs::read(descriptor).unwrap()).unwrap();
    let capability = descriptor["capability_token"].as_str().unwrap().to_owned();

    for credential in [
        ("X-Goblins-Token", capability.clone()),
        ("Authorization", format!("Bearer {capability}")),
    ] {
        let (status, reply) = f.mint(Some(credential)).await;

        assert_eq!(status, 403, "{reply}");
        assert!(reply.get("ticket").is_none(), "{reply}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_picture_that_made_room_is_gone_and_an_unknown_one_is_not_found() {
    let f = Fixture::new().await;
    let looked = f.goblin_looks("look-1").await;
    let sha256 = looked["picture"]["sha256"].as_str().unwrap().to_owned();
    let state = f._root.path().join("state");
    rusqlite::Connection::open(state.join("state.sqlite3"))
        .unwrap()
        .execute(
            "DELETE FROM tool_pictures_v1 WHERE project_id='quest-1' AND sha256=?1",
            [&sha256],
        )
        .unwrap();
    fs::remove_file(state.join("computer/quest-1").join(&sha256)).unwrap();
    let fetch = |sha256: String| {
        f.client
            .get(format!(
                "{}/v2/computer/quest-1/pictures/{sha256}",
                f.origin()
            ))
            .header("Origin", f.origin())
            .header("X-Goblins-Token", OWNER_TOKEN)
            .send()
    };

    let made_room = fetch(sha256).await.unwrap();
    let unknown = fetch("0".repeat(64)).await.unwrap();

    assert_eq!(made_room.status().as_u16(), 410);
    let said: Value = made_room.json().await.unwrap();
    assert_eq!(said["error"], goblins_core::shows::MADE_ROOM);
    assert_eq!(unknown.status().as_u16(), 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_noisy_screen_comes_out_at_half_size_and_says_so() {
    let f = Fixture::new().await;
    let socket = f.display_socket();
    let calm = f.goblin_looks("calm-look").await;
    tokio::task::spawn_blocking(move || paint_noise(&socket))
        .await
        .unwrap();

    let noisy = f.goblin_looks("noisy-look").await;

    assert_eq!(calm["picture"]["width"], 1280, "{calm}");
    assert!(calm.get("note").is_none(), "{calm}");
    assert_eq!(noisy["state"], "complete", "{noisy}");
    assert_eq!(noisy["picture"]["width"], 640, "{noisy}");
    assert_eq!(noisy["picture"]["height"], 400, "{noisy}");
    assert_eq!(noisy["note"], goblins_core::computer::HALF_SIZE);
}

#[tokio::test(flavor = "multi_thread")]
async fn test_releasing_or_closing_lets_go_of_every_held_key_and_button() {
    let f = Fixture::new().await;
    let socket = f.display_socket();
    let screen = f
        .application
        .computer
        .screens()
        .running("quest-1")
        .await
        .unwrap();
    let (reporter, mut presses) = tokio::sync::mpsc::unbounded_channel();
    let watched = socket.clone();
    std::thread::spawn(move || report_presses(&watched, reporter));
    assert_eq!(next_press(&mut presses).await, "watching");

    for action in ["release", "close", "shutdown"] {
        while presses.try_recv().is_ok() {}
        let mut viewer = f.view(&f.owner_ticket().await, true).await.unwrap();
        send(&mut viewer, json!({"type": "take"})).await;
        driver_until(&mut viewer, |driver| driver["who"] == "owner").await;
        send(
            &mut viewer,
            json!({"type": "key", "action": "down", "key": "a"}),
        )
        .await;
        send(
            &mut viewer,
            json!({"type": "pointer", "action": "down", "x": 100, "y": 100, "button": "left"}),
        )
        .await;
        let mut pressed = BTreeSet::new();
        while pressed.len() < 2 {
            pressed.insert(next_press(&mut presses).await);
        }
        let checked = socket.clone();
        let was_held = tokio::task::spawn_blocking(move || is_anything_held(&checked))
            .await
            .unwrap();

        match action {
            "shutdown" => {
                let (status, reply) = f
                    .owner(reqwest::Method::POST, "/v2/engine/stop-when-quiet", true)
                    .await;
                assert_eq!(status, 200, "{reply}");
                tokio::time::timeout(WAIT, f.application.engine_stop.drain())
                    .await
                    .unwrap();
                assert_eq!(
                    next_text(&mut viewer, "closed").await["reason"],
                    "engine_stopping"
                );
            }
            "close" => viewer.close(None).await.unwrap(),
            _ => send(&mut viewer, json!({"type": "release"})).await,
        }
        tokio::time::timeout(
            WAIT,
            screen
                .driving
                .watch()
                .wait_for(|state| state.who == Driver::Goblin),
        )
        .await
        .unwrap()
        .unwrap();
        let checked = socket.clone();
        let is_held = tokio::task::spawn_blocking(move || is_anything_held(&checked))
            .await
            .unwrap();

        assert!(was_held, "{action}");
        assert!(!is_held, "{action}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_second_take_is_refused_where_its_viewer_sees_it() {
    let f = Fixture::new().await;
    let mut first = f.view(&f.owner_ticket().await, true).await.unwrap();
    let mut second = f.view(&f.owner_ticket().await, true).await.unwrap();
    send(&mut first, json!({"type": "take"})).await;
    driver_until(&mut first, |driver| driver["who"] == "owner").await;

    send(&mut second, json!({"type": "take"})).await;
    let refused = next_text(&mut second, "refused").await;
    send(&mut first, json!({"type": "release"})).await;
    let released = driver_until(&mut first, |driver| driver["who"] == "goblin").await;

    assert_eq!(
        refused["reason"],
        goblinsd::frame_socket::ANOTHER_VIEWER_DRIVES
    );
    assert_eq!(released["who"], "goblin");
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_screen_takes_at_most_its_number_of_viewers() {
    let f = Fixture::new().await;
    let mut viewers = Vec::new();
    for _ in 0..goblinsd::frame_socket::VIEWERS_PER_TARGET {
        let mut viewer = f.view(&f.owner_ticket().await, true).await.unwrap();
        next_text(&mut viewer, "ready").await;
        viewers.push(viewer);
    }

    let mut one_more = f.view(&f.owner_ticket().await, true).await.unwrap();
    let closed = next_text(&mut one_more, "closed").await;

    assert_eq!(closed["reason"], "too_many_viewers");
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_noisy_screen_frame_arrives_at_half_size() {
    let f = Fixture::new().await;
    let socket = f.display_socket();
    tokio::task::spawn_blocking(move || paint_noise(&socket))
        .await
        .unwrap();
    let mut viewer = f.view(&f.owner_ticket().await, true).await.unwrap();

    let frame = next_frame(&mut viewer).await;

    assert!(frame.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(frame[16..20], 640_u32.to_be_bytes());
    assert_eq!(frame[20..24], 400_u32.to_be_bytes());
}

fn grab_until_the_display_ends(socket: PathBuf) -> std::sync::mpsc::Receiver<()> {
    let (grabbed, held) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let connection = display(&socket);
        connection.grab_server().unwrap();
        connection.get_input_focus().unwrap().reply().unwrap();
        grabbed.send(()).unwrap();
        while connection.wait_for_event().is_ok() {}
    });
    held
}

async fn grab(f: &Fixture) {
    let grabbed = grab_until_the_display_ends(f.display_socket());
    tokio::task::spawn_blocking(move || grabbed.recv_timeout(WAIT))
        .await
        .unwrap()
        .expect("the display was never grabbed");
}

async fn closed_within(viewer: &mut Viewer, limit: Duration) -> Option<Value> {
    tokio::time::timeout(limit, async {
        while let Some(Ok(message)) = viewer.next().await {
            if let Message::Text(text) = message {
                let said: Value = serde_json::from_str(&text).unwrap();
                if said["type"] == "closed" {
                    return Some(said);
                }
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
}

impl Fixture {
    async fn owner(&self, method: reqwest::Method, path: &str, has_token: bool) -> (u16, Value) {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.origin()))
            .header("Origin", self.origin());
        if has_token {
            request = request.header("X-Goblins-Token", OWNER_TOKEN);
        }
        let reply = request.send().await.unwrap();
        let status = reply.status().as_u16();
        (status, reply.json().await.unwrap_or(Value::Null))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_noisy_zoom_at_half_size_says_its_offset_applies() {
    let f = Fixture::new().await;
    let socket = f.display_socket();
    tokio::task::spawn_blocking(move || paint_noise(&socket))
        .await
        .unwrap();
    let mut arguments = Map::new();
    arguments.insert("operation_id".into(), "noisy-zoom".into());
    arguments.insert("target".into(), json!({"screen": true}));
    for (name, value) in [("x", 100), ("y", 100), ("width", 1180), ("height", 700)] {
        arguments.insert(name.into(), value.into());
    }
    arguments.insert("action".into(), "zoom".into());

    let zoomed = f
        .application
        .computer
        .act("quest-1", "chat-1", arguments)
        .await
        .unwrap();

    assert_eq!(zoomed["picture"]["width"], 590, "{zoomed}");
    let note = zoomed["note"].as_str().unwrap_or_default();
    assert!(note.contains("zoom"), "{zoomed}");
    assert!(note.contains("twice"), "{zoomed}");
}

#[tokio::test(flavor = "multi_thread")]
async fn test_the_owner_ends_one_quests_screen() {
    let f = Fixture::new().await;
    let screens = f.application.computer.screens();

    let (unsigned, _) = f
        .owner(reqwest::Method::DELETE, "/v2/screens/quest-1", false)
        .await;
    let survived = screens.running("quest-1").await.is_some();
    let (ended, said) = f
        .owner(reqwest::Method::DELETE, "/v2/screens/quest-1", true)
        .await;
    let (again, refused) = f
        .owner(reqwest::Method::DELETE, "/v2/screens/quest-1", true)
        .await;
    let (ticket, _) = f.mint(Some(("X-Goblins-Token", OWNER_TOKEN.into()))).await;

    assert_eq!(unsigned, 403);
    assert!(survived, "an unauthenticated request ended the screen");
    assert_eq!(ended, 200, "{said}");
    assert!(screens.running("quest-1").await.is_none());
    assert_eq!(again, 404, "{refused}");
    assert_eq!(ticket, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn test_stopping_a_screen_waits_for_its_process_after_a_dropped_failure() {
    let f = Fixture::new().await;
    let screens = f.application.computer.screens();
    let screen = screens.running("quest-1").await.unwrap();
    let process = PathBuf::from(format!("/proc/{}", screen.process_id().unwrap()));
    let was_running = process.exists();
    let failing = tokio::time::timeout(Duration::ZERO, screen.fail("the frame failed")).await;

    let has_stopped = screens.stop("quest-1").await.unwrap();

    assert!(was_running);
    assert!(
        failing.is_err(),
        "the failure finished before it was dropped"
    );
    assert!(has_stopped);
    assert!(
        !process.exists(),
        "the screen was stopped while its process still ran"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn test_the_actions_list_shows_a_record_that_made_room_as_no_longer_kept() {
    let f = Fixture::new().await;
    let mut database =
        rusqlite::Connection::open(f._root.path().join("state/state.sqlite3")).unwrap();
    let rows = database.transaction().unwrap();
    for index in 0..goblins_core::computer::ACTIONS_KEPT_PER_PROJECT {
        rows.execute(
            "INSERT INTO computer_actions_v1(project_id,operation_id,chat_id,digest,action,state,created_at_ms,updated_at_ms) VALUES('quest-1',?1,'chat-1','-','{\"action\":\"screenshot\"}','complete',?2,?2)",
            rusqlite::params![format!("filler-{index}"), 1 + index],
        )
        .unwrap();
    }
    rows.commit().unwrap();
    f.goblin_looks("trigger").await;

    let (status, listed) = f
        .owner(reqwest::Method::GET, "/v2/computer/quest-1/actions", true)
        .await;

    assert_eq!(status, 200, "{listed}");
    let gone = &listed["no_longer_kept"][0];
    assert_eq!(gone["operation_id"], "filler-0", "{listed}");
    assert_eq!(gone["kind"], "screenshot");
    assert_eq!(gone["detail"], "detail no longer kept");
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_pointer_at_the_edge_is_clamped_to_the_screen() {
    let f = Fixture::new().await;
    let mut viewer = f.view(&f.owner_ticket().await, true).await.unwrap();
    send(&mut viewer, json!({"type": "take"})).await;
    driver_until(&mut viewer, |driver| driver["who"] == "owner").await;

    send(
        &mut viewer,
        json!({"type": "pointer", "action": "move", "x": 1280, "y": 900}),
    )
    .await;
    send(&mut viewer, json!({"type": "release"})).await;
    driver_until(&mut viewer, |driver| driver["who"] == "goblin").await;

    let socket = f.display_socket();
    let pointer = tokio::task::spawn_blocking(move || {
        let connection = display(&socket);
        let root = connection.setup().roots[0].root;
        let pointer = connection.query_pointer(root).unwrap().reply().unwrap();
        (pointer.root_x, pointer.root_y)
    })
    .await
    .unwrap();
    assert_eq!(pointer, (1279, 799));
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_slow_take_does_not_hide_the_viewer_closing() {
    let f = Fixture::new().await;
    let mut viewer = f.view(&f.owner_ticket().await, true).await.unwrap();
    next_text(&mut viewer, "ready").await;
    grab(&f).await;
    let application = f.application.clone();
    tokio::spawn(async move {
        let mut arguments = Map::new();
        arguments.insert("operation_id".into(), "stalled".into());
        arguments.insert("target".into(), json!({"screen": true}));
        arguments.insert("action".into(), "screenshot".into());
        application
            .computer
            .act("quest-1", "chat-1", arguments)
            .await
    });
    driver_until(&mut viewer, |driver| driver["tool"] == "goblins_computer").await;
    send(&mut viewer, json!({"type": "take"})).await;

    viewer.close(None).await.unwrap();
    let answered = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(Ok(message)) = viewer.next().await {
            if message.is_close() {
                break;
            }
        }
    })
    .await;

    assert!(
        answered.is_ok(),
        "the socket waited on the take before it answered the close"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_failed_lift_ends_the_screen_instead_of_handing_back_held_keys() {
    let f = Fixture::new().await;
    let screen = f
        .application
        .computer
        .screens()
        .running("quest-1")
        .await
        .unwrap();
    let (reporter, mut presses) = tokio::sync::mpsc::unbounded_channel();
    let watched = f.display_socket();
    std::thread::spawn(move || report_presses(&watched, reporter));
    assert_eq!(next_press(&mut presses).await, "watching");
    let mut viewer = f.view(&f.owner_ticket().await, true).await.unwrap();
    send(&mut viewer, json!({"type": "take"})).await;
    driver_until(&mut viewer, |driver| driver["who"] == "owner").await;
    send(
        &mut viewer,
        json!({"type": "key", "action": "down", "key": "a"}),
    )
    .await;
    assert_eq!(next_press(&mut presses).await, "key");
    grab(&f).await;

    send(&mut viewer, json!({"type": "release"})).await;
    let closed = closed_within(&mut viewer, WAIT + Duration::from_secs(15)).await;

    assert!(closed.is_some(), "the viewer was not closed");
    assert!(
        screen.driving.is_owner(),
        "control went back to the goblin with a key still held"
    );
    assert!(screen.ended().borrow().is_some());
}
