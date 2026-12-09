#![cfg(target_os = "linux")]

use goblins_core::{
    computer::{MouseButton, ScreenAction},
    harness::{Sandbox, SandboxStatus},
    screens::{DisplayName, SCREEN_HEIGHT, SCREEN_WIDTH, ScreenService},
    state::StateStore,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::Duration,
};
use tempfile::TempDir;
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{ConnectionExt as _, CreateWindowAux, EventMask, KeyButMask, WindowClass},
    },
    rust_connection::{DefaultStream, RustConnection},
};

const WAIT: Duration = Duration::from_secs(30);
const TEST_DISPLAY: u16 = 4502;

struct Fixture {
    root: TempDir,
    store: StateStore,
    screens: Arc<ScreenService>,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        for quest in ["quest-1", "quest-2"] {
            fs::create_dir_all(state.join("worktrees/main").join(quest)).unwrap();
        }
        let store = StateStore::open(root.path().join("state.sqlite3")).unwrap();
        let sandbox = Sandbox::start(Path::new("bwrap"), root.path().join("home")).await;
        assert_eq!(sandbox.status(), &SandboxStatus::Ready);
        let screens = ScreenService::new(
            store.clone(),
            &state,
            sandbox,
            vec![env!("CARGO_BIN_EXE_goblinsd").into(), "screen".into()],
            DisplayName::hold(TEST_DISPLAY),
        )
        .unwrap();
        Self {
            root,
            store,
            screens,
        }
    }

    fn quest(&self, name: &str) -> PathBuf {
        self.root.path().join("state/worktrees/main").join(name)
    }

    fn socket(&self, name: &str) -> PathBuf {
        self.root
            .path()
            .join("state")
            .canonicalize()
            .unwrap()
            .join("screens/main")
            .join(name)
            .join(format!("x11/X{TEST_DISPLAY}"))
    }

    fn set_quest_state(&self, name: &str, state: &str) {
        let database = rusqlite::Connection::open(self.root.path().join("state.sqlite3")).unwrap();
        let stored = serde_json::json!({"record": {"worktree_project_id": name, "project_id": "main", "state": state, "updated_at_ms": 1}});
        database
            .execute(
                "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET stored=excluded.stored",
                rusqlite::params![format!("task-{name}"), stored.to_string()],
            )
            .unwrap();
    }
}

fn link(path: &str) -> Option<PathBuf> {
    fs::read_link(path).ok()
}

fn children(parent: u32) -> Vec<u32> {
    fs::read_dir("/proc")
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            fs::read_to_string(format!("/proc/{pid}/stat"))
                .ok()
                .and_then(|stat| {
                    let after = stat
                        .rsplit_once(')')?
                        .1
                        .split_whitespace()
                        .nth(1)?
                        .to_owned();
                    after.parse::<u32>().ok()
                })
                == Some(parent)
        })
        .collect()
}

fn descendants(parent: u32) -> Vec<u32> {
    let mut found = children(parent);
    let mut next = 0;
    while let Some(&pid) = found.get(next) {
        found.extend(children(pid));
        next += 1;
    }
    found
}

fn is_png(picture: &[u8], width: u16, height: u16) -> bool {
    picture.starts_with(b"\x89PNG\r\n\x1a\n")
        && picture[16..20] == u32::from(width).to_be_bytes()
        && picture[20..24] == u32::from(height).to_be_bytes()
}

#[tokio::test(flavor = "multi_thread")]
async fn test_screen_server_clicks_and_types_into_a_test_window() {
    let f = Fixture::new().await;
    let screen = f
        .screens
        .open("quest-1", &f.quest("quest-1"))
        .await
        .unwrap();
    let socket = f.socket("quest-1");
    let (ready, mapped) = mpsc::channel();
    let (seen, events) = mpsc::channel();
    std::thread::spawn(move || {
        let stream = std::os::unix::net::UnixStream::connect(socket).unwrap();
        let (stream, _) = DefaultStream::from_unix_stream(stream).unwrap();
        let connection = RustConnection::connect_to_stream(stream, 0).unwrap();
        let root = connection.setup().roots[0].root;
        let window = connection.generate_id().unwrap();
        connection
            .create_window(
                0,
                window,
                root,
                100,
                100,
                300,
                200,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &CreateWindowAux::new()
                    .background_pixel(0x00ff_ffff)
                    .event_mask(
                        EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::KEY_PRESS,
                    ),
            )
            .unwrap();
        connection.map_window(window).unwrap();
        connection.flush().unwrap();
        let setup = connection.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let mapping = connection
            .get_keyboard_mapping(first, last - first + 1)
            .unwrap()
            .reply()
            .unwrap();
        let per_code = usize::from(mapping.keysyms_per_keycode);
        let mut announced = false;
        loop {
            match connection.wait_for_event().unwrap() {
                Event::Expose(_) if !announced => {
                    announced = true;
                    ready.send(()).unwrap();
                }
                Event::ButtonPress(press) => {
                    seen.send(format!(
                        "click {} {} {}",
                        press.detail, press.event_x, press.event_y
                    ))
                    .unwrap();
                }
                Event::KeyPress(press) => {
                    let shifted = usize::from(press.state.contains(KeyButMask::SHIFT));
                    let symbol =
                        mapping.keysyms[usize::from(press.detail - first) * per_code + shifted];
                    if symbol >= 0xff00 {
                        continue;
                    }
                    seen.send(format!("key {}", char::from_u32(symbol).unwrap_or('?')))
                        .unwrap();
                }
                _ => {}
            }
        }
    });
    tokio::task::spawn_blocking(move || mapped.recv_timeout(WAIT))
        .await
        .unwrap()
        .expect("the test window never showed");

    let clicked = screen
        .act(&ScreenAction::Click {
            x: 150,
            y: 160,
            button: MouseButton::Left,
            clicks: 1,
        })
        .await
        .unwrap();
    let typed = screen
        .act(&ScreenAction::Type { text: "Hi".into() })
        .await
        .unwrap();

    let received = tokio::task::spawn_blocking(move || {
        (0..3)
            .map(|_| {
                events
                    .recv_timeout(WAIT)
                    .expect("the test window missed an action")
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap();
    assert_eq!(received, ["click 1 50 60", "key H", "key i"]);
    assert!(is_png(&clicked, SCREEN_WIDTH, SCREEN_HEIGHT));
    assert!(is_png(&typed, SCREEN_WIDTH, SCREEN_HEIGHT));
    let zoomed = screen
        .act(&ScreenAction::Zoom {
            x: 100,
            y: 100,
            width: 300,
            height: 200,
        })
        .await
        .unwrap();
    assert!(is_png(&zoomed, 300, 200));
}

#[tokio::test(flavor = "multi_thread")]
async fn test_screen_has_no_network() {
    let f = Fixture::new().await;
    let screen = f
        .screens
        .open("quest-1", &f.quest("quest-1"))
        .await
        .unwrap();
    let sandbox = screen.process_id().expect("the screen has no process");

    let inside = children(sandbox);

    assert_eq!(inside.len(), 1, "{inside:?}");
    let inner = inside[0];
    let engine_network = link("/proc/self/ns/net").unwrap();
    let screen_network = link(&format!("/proc/{inner}/ns/net")).unwrap();
    assert_ne!(engine_network, screen_network);
    let interfaces = fs::read_to_string(format!("/proc/{inner}/net/dev")).unwrap();
    let names = interfaces
        .lines()
        .skip(2)
        .filter_map(|line| line.split(':').next())
        .map(str::trim)
        .collect::<Vec<_>>();
    assert_eq!(names, ["lo"]);
    let unix = fs::read_to_string(format!("/proc/{inner}/net/unix")).unwrap();
    assert!(!unix.contains("@/tmp/.X11-unix"), "{unix}");
    let engine_unix = fs::read_to_string("/proc/self/net/unix").unwrap();
    let held = engine_unix
        .lines()
        .filter(|line| line.ends_with(&format!(" @/tmp/.X11-unix/X{TEST_DISPLAY}")))
        .collect::<Vec<_>>();
    assert_eq!(held.len(), 1, "{engine_unix}");
    assert_eq!(
        held[0].split_whitespace().nth(3),
        Some("00000000"),
        "the held name listens: {}",
        held[0]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn test_screen_ends_with_its_quest() {
    let f = Fixture::new().await;
    f.set_quest_state("quest-1", "implementing");
    f.set_quest_state("quest-2", "reviewing");
    let first = f
        .screens
        .open("quest-1", &f.quest("quest-1"))
        .await
        .unwrap();
    let second = f
        .screens
        .open("quest-2", &f.quest("quest-2"))
        .await
        .unwrap();
    let first_process = first.process_id().unwrap();
    drop(first);
    drop(second);

    assert_eq!(f.screens.end_finished().await.unwrap(), 0);
    f.set_quest_state("quest-1", "cancelled");
    let ended = f.screens.end_finished().await.unwrap();

    assert_eq!(ended, 1);
    assert!(f.screens.running("quest-1").await.is_none());
    assert!(f.screens.running("quest-2").await.is_some());
    assert!(!f.socket("quest-1").exists());
    assert!(f.socket("quest-2").exists());
    assert!(
        !Path::new(&format!("/proc/{first_process}")).exists(),
        "the ended screen's sandbox still runs"
    );
    let _ = &f.store;
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_screen_whose_display_dies_reads_as_ended_with_a_reason() {
    let f = Fixture::new().await;
    let screen = f
        .screens
        .open("quest-1", &f.quest("quest-1"))
        .await
        .unwrap();
    let display = descendants(screen.process_id().unwrap())
        .into_iter()
        .find(|pid| {
            fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|name| name.trim() == "Xvfb")
        })
        .expect("the screen runs no Xvfb");

    assert_eq!(
        unsafe { libc::kill(i32::try_from(display).unwrap(), libc::SIGKILL) },
        0
    );
    let reason = tokio::time::timeout(WAIT, screen.ended().wait_for(Option::is_some))
        .await
        .expect("the screen never read as ended")
        .unwrap()
        .clone()
        .unwrap();

    assert!(reason.contains("virtual display"), "{reason}");
    assert!(!screen.is_running());
    assert!(f.screens.running("quest-1").await.is_none());
    assert_eq!(
        f.screens.ended("quest-1").await.as_deref(),
        Some(reason.as_str())
    );
    let again = f
        .screens
        .open("quest-1", &f.quest("quest-1"))
        .await
        .unwrap();
    assert!(again.is_running());
}

fn display_server(screen_process: u32) -> u32 {
    descendants(screen_process)
        .into_iter()
        .find(|pid| {
            fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|name| name.trim() == "Xvfb")
        })
        .expect("the screen runs no Xvfb")
}

fn is_alive(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(')')
            .and_then(|(_, after)| after.split_whitespace().next())
            .is_some_and(|state| state != "Z")
    })
}

fn grab_until_the_display_ends(socket: PathBuf) -> mpsc::Receiver<()> {
    let (grabbed, held) = mpsc::channel();
    std::thread::spawn(move || {
        let stream = std::os::unix::net::UnixStream::connect(socket).unwrap();
        let (stream, _) = DefaultStream::from_unix_stream(stream).unwrap();
        let connection = RustConnection::connect_to_stream(stream, 0).unwrap();
        connection.grab_server().unwrap();
        connection.get_input_focus().unwrap().reply().unwrap();
        grabbed.send(()).unwrap();
        while connection.wait_for_event().is_ok() {}
    });
    held
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_screen_whose_display_connection_closes_reads_as_ended() {
    let f = Fixture::new().await;
    let screen = f
        .screens
        .open("quest-1", &f.quest("quest-1"))
        .await
        .unwrap();
    let display = display_server(screen.process_id().unwrap());

    assert_eq!(
        unsafe { libc::kill(i32::try_from(display).unwrap(), libc::SIGHUP) },
        0
    );
    let reason = tokio::time::timeout(WAIT, screen.ended().wait_for(Option::is_some))
        .await
        .expect("the screen never read as ended")
        .unwrap()
        .clone()
        .unwrap();

    assert!(reason.contains("connection"), "{reason}");
    assert!(f.screens.running("quest-1").await.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_screen_that_stops_answering_is_ended_and_the_next_one_is_fresh() {
    let f = Fixture::new().await;
    let screen = f
        .screens
        .open("quest-1", &f.quest("quest-1"))
        .await
        .unwrap();
    let process = screen.process_id().unwrap();
    let grabbed = grab_until_the_display_ends(f.socket("quest-1"));
    tokio::task::spawn_blocking(move || grabbed.recv_timeout(WAIT))
        .await
        .unwrap()
        .expect("the display was never grabbed");

    let looked = screen.act(&ScreenAction::Screenshot).await;

    let said = looked.unwrap_err().to_string();
    assert!(said.contains("stopped answering"), "{said}");
    assert_eq!(
        screen.ended().borrow().as_deref(),
        Some("the display stopped answering")
    );
    assert!(
        !is_alive(process),
        "the stalled screen's sandbox still runs"
    );
    assert!(f.screens.running("quest-1").await.is_none());
    let fresh = f
        .screens
        .open("quest-1", &f.quest("quest-1"))
        .await
        .unwrap();
    assert!(fresh.act(&ScreenAction::Screenshot).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_stalled_screen_refuses_calls_past_its_bound_at_once() {
    let f = Fixture::new().await;
    let screen = f
        .screens
        .open("quest-1", &f.quest("quest-1"))
        .await
        .unwrap();
    let grabbed = grab_until_the_display_ends(f.socket("quest-1"));
    tokio::task::spawn_blocking(move || grabbed.recv_timeout(WAIT))
        .await
        .unwrap()
        .expect("the display was never grabbed");

    let answered = futures_util::future::join_all((0..8).map(|_| screen.frame())).await;

    let busy = answered
        .iter()
        .filter(|answer| {
            answer
                .as_ref()
                .is_err_and(|error| error.to_string().contains("busy"))
        })
        .count();
    assert_eq!(busy, 4, "{answered:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_restarted_screen_keeps_its_folder_for_sandboxes_bound_to_it() {
    use std::os::unix::fs::MetadataExt;
    let f = Fixture::new().await;
    f.screens
        .open("quest-1", &f.quest("quest-1"))
        .await
        .unwrap();
    let sockets = f.socket("quest-1").parent().unwrap().to_owned();
    let folder = fs::metadata(&sockets).unwrap().ino();

    assert!(f.screens.stop("quest-1").await.unwrap());
    let kept = fs::metadata(&sockets).map(|found| found.ino()).ok();
    f.screens
        .open("quest-1", &f.quest("quest-1"))
        .await
        .unwrap();

    assert_eq!(kept, Some(folder), "the ended screen's folder was removed");
    assert_eq!(fs::metadata(&sockets).unwrap().ino(), folder);
    assert!(f.socket("quest-1").exists());
}
