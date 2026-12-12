#![cfg(target_os = "linux")]

use goblins_core::{
    browser::Chromium,
    projects::{ProjectService, RegisterProject},
    resources::{ResourcePolicy, ResourceRequest},
    session::{SessionService, SessionStartRequest},
    site_tabs::{
        Notice, ONLY_LOCAL_SITES, OWNER_QUIET_MS, Pointer, PointerAction, PointerButton, SiteTabs,
        Viewing,
    },
    sites::{
        Root, SiteService, StartedBy, StarterKind, goblins_of,
        kernel::{Kernel, MAX_PROCESSES, Proc},
    },
    state::Clock,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, BufReader},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicI64, AtomicU32, Ordering},
    },
    time::Duration,
};
use tempfile::TempDir;

const HERDR: &str = include_str!("fixtures/fake_herdr.py");
const START_MS: i64 = 1_800_000_000_000;
const STAND_IN: &str = r#"#!/usr/bin/python3
import base64, json, os, sys
from pathlib import Path
log = Path(__file__).with_name('calls.jsonl')
Path(__file__).with_name('arguments.json').write_text(json.dumps(sys.argv[1:]))
incoming = os.fdopen(3, 'rb', buffering=0)
outgoing = os.fdopen(4, 'wb', buffering=0)
picture = bytes([0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08]) + (400).to_bytes(2, 'big') + (640).to_bytes(2, 'big') + bytes([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xff, 0xd9])
frame = base64.b64encode(picture).decode()
history = {}
fetching = set()
paused = {}
count = 0
def send(message):
    outgoing.write(json.dumps(message).encode() + b'\0')
def event(session, method, params):
    send({'method': method, 'params': params, 'sessionId': session})
def arrive(session, url):
    history.setdefault(session, []).append(url)
    if url.endswith('/live'):
        event(session, 'Network.webSocketCreated', {'requestId': 'w1', 'url': 'ws' + url[4:]})
    event(session, 'Page.frameNavigated', {'frame': {'id': 'f', 'url': url}})
    event(session, 'Page.loadEventFired', {})
    if url.endswith('/wander'):
        request(session, 'http://127.0.0.1:9/')
    if url.endswith('/flood'):
        moved = url[:-len('flood')] + 'moved'
        history[session].append(moved)
        event(session, 'Page.frameNavigated', {'frame': {'id': 'f', 'url': moved}})
        for _ in range(2000):
            event(session, 'Network.dataReceived', {})
def request(session, url):
    if session not in fetching:
        arrive(session, url)
        return
    paused['r%d' % count] = (session, url)
    event(session, 'Fetch.requestPaused', {'requestId': 'r%d' % count, 'request': {'url': url}, 'resourceType': 'Document', 'frameId': 'f'})
def read():
    data = b''
    while True:
        byte = incoming.read(1)
        if not byte:
            sys.exit(0)
        if byte == b'\0':
            return json.loads(data)
        data += byte
while True:
    call = read()
    method, params, session = call['method'], call.get('params', {}), call.get('sessionId')
    with log.open('a') as calls:
        calls.write(json.dumps({'method': method, 'params': params, 'session': session}) + '\n')
    count += 1
    result = {}
    if method == 'Browser.getVersion':
        result = {'product': 'Stand-in/1'}
    elif method == 'Target.createBrowserContext':
        result = {'browserContextId': 'c%d' % count}
    elif method == 'Target.createTarget':
        result = {'targetId': 'T%d' % count}
    elif method == 'Target.attachToTarget':
        result = {'sessionId': 'S' + params['targetId'][1:]}
    elif method == 'Page.navigate':
        request(session, params['url'])
        result = {'frameId': 'f'}
    elif method == 'Fetch.enable':
        fetching.add(session)
    elif method == 'Fetch.continueRequest':
        arrive(*paused.pop(params['requestId']))
    elif method == 'Fetch.failRequest':
        paused.pop(params['requestId'])
    elif method == 'Page.getNavigationHistory':
        entries = history.get(session, [])
        result = {'currentIndex': len(entries) - 1, 'entries': [{'id': i, 'url': u} for i, u in enumerate(entries)]}
    elif method == 'Page.startScreencast' and params.get('everyNthFrame', 1) == 1:
        event(session, 'Page.screencastFrame', {'data': frame, 'sessionId': 1, 'metadata': {}})
    elif method == 'Page.captureScreenshot':
        result = {'data': frame}
    elif method == 'Runtime.evaluate':
        result = {'result': {'type': 'string', 'value': 'Maple Lane'}}
    send({'id': call['id'], 'result': result})
"#;

struct TestClock(AtomicI64);

impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(folder: &Path, count: usize) -> (Server, Vec<u16>) {
    let one = r#"python3 -u -m http.server 0 --bind 127.0.0.1 | { IFS= read -r line; echo "$line"; cat >/dev/null; } &"#;
    let script = format!("{} wait", one.repeat(count));
    let mut child = Command::new("sh")
        .args(["-c", &script])
        .current_dir(folder)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let ports = (0..count)
        .map(|_| {
            let line = lines.next().unwrap().unwrap();
            line.split(" port ")
                .nth(1)
                .and_then(|rest| rest.split_whitespace().next())
                .unwrap()
                .parse()
                .unwrap()
        })
        .collect();
    (Server(child), ports)
}

struct Fixture {
    root: TempDir,
    clock: Arc<TestClock>,
    sessions: Arc<SessionService>,
    projects: Arc<ProjectService>,
    sites: Arc<SiteService>,
    tabs: SiteTabs,
    stand_in: PathBuf,
}

const CROWD_FROM_PID: u32 = 5_000_000;

#[derive(Default)]
struct Crowded {
    under: AtomicU32,
}

impl Kernel for Crowded {
    fn read(&self, path: &Path) -> io::Result<String> {
        let under = self.under.load(Ordering::SeqCst);
        let crowd = path
            .strip_prefix("/proc")
            .ok()
            .and_then(|rest| rest.components().next())
            .and_then(|pid| pid.as_os_str().to_str()?.parse::<u32>().ok())
            .filter(|pid| under != 0 && *pid >= CROWD_FROM_PID);
        match crowd {
            Some(pid) => Ok(format!("{pid} (node) S {under} 1 1 0 -1")),
            None => Proc.read(path),
        }
    }
    fn entries(&self, path: &Path) -> io::Result<Vec<String>> {
        let mut names = Proc.entries(path)?;
        if self.under.load(Ordering::SeqCst) != 0 && path == Path::new("/proc") {
            names.extend(
                (CROWD_FROM_PID..CROWD_FROM_PID + MAX_PROCESSES as u32).map(|pid| pid.to_string()),
            );
        }
        Ok(names)
    }
    fn link(&self, path: &Path) -> io::Result<PathBuf> {
        Proc.link(path)
    }
}

impl Fixture {
    async fn new() -> Self {
        Self::with_kernel(Arc::new(Proc)).await
    }

    async fn with_kernel(kernel: Arc<dyn Kernel>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let peer = root.path().join("hc-fixture");
        fs::write(&peer, HERDR).unwrap();
        fs::set_permissions(&peer, fs::Permissions::from_mode(0o500)).unwrap();
        let stand_in = root.path().join("browser").join("chromium");
        fs::create_dir(stand_in.parent().unwrap()).unwrap();
        fs::write(&stand_in, STAND_IN).unwrap();
        fs::set_permissions(&stand_in, fs::Permissions::from_mode(0o500)).unwrap();
        let clock = Arc::new(TestClock(AtomicI64::new(START_MS)));
        let sessions = SessionService::open_with_clock(
            &root.path().join("state"),
            &peer,
            "goblins-sites-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(64 * 1024 * 1024),
                cpu_slot_budget: Some(8),
                max_concurrent_jobs: 8,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
            clock.clone(),
        )
        .await
        .unwrap();
        let projects = ProjectService::open(sessions.store.clone(), sessions.state_dir.clone())
            .await
            .unwrap();
        let sites = SiteService::with_kernel(
            sessions.store.clone(),
            sessions.clone(),
            projects.clone(),
            Chromium::new(Some(stand_in.clone())),
            kernel,
        );
        Self {
            tabs: SiteTabs::new(sites.clone()),
            root,
            clock,
            sessions,
            projects,
            sites,
            stand_in,
        }
    }

    async fn project(&self, id: &str) -> PathBuf {
        let folder = self.root.path().join(id);
        fs::create_dir(&folder).unwrap();
        fs::write(
            folder.join("index.html"),
            "<title>Maple Lane</title>first\n",
        )
        .unwrap();
        for arguments in [
            vec!["init", "-q"],
            vec!["add", "."],
            vec![
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "first",
            ],
        ] {
            assert!(
                Command::new("git")
                    .args(arguments)
                    .current_dir(&folder)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        self.projects
            .register(RegisterProject {
                id: id.into(),
                name: id.into(),
                cwd: folder.clone(),
            })
            .await
            .unwrap()
            .cwd
    }

    async fn session(&self, id: &str, folder: &Path, server: &Server) {
        self.sessions
            .start(SessionStartRequest {
                id: id.into(),
                cwd: folder.into(),
                argv: vec!["sh".into()],
                resources: ResourceRequest {
                    memory_bytes: 1024 * 1024,
                    ..ResourceRequest::default()
                },
                priority: 0,
            })
            .await
            .unwrap();
        self.sessions.tick().await.unwrap();
        let path = self.root.path().join("runtime.json");
        assert!(
            path.exists(),
            "the session did not launch: {:?}",
            self.sessions.status(id).await.unwrap()
        );
        let mut runtime: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for terminal in runtime["terminals"].as_array_mut().unwrap() {
            if terminal["cwd"] == folder.to_str().unwrap() {
                terminal["pid"] = json!(server.0.id());
            }
        }
        fs::write(&path, runtime.to_string()).unwrap();
        self.sessions.tick().await.unwrap();
    }

    fn later(&self, milliseconds: i64) {
        self.clock.0.fetch_add(milliseconds, Ordering::SeqCst);
    }

    fn database(&self) -> Connection {
        Connection::open(self.sessions.state_dir.join("state.sqlite3")).unwrap()
    }

    fn calls(&self, method: &str) -> Vec<Value> {
        fs::read_to_string(self.stand_in.with_file_name("calls.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|call| call["method"] == method)
            .collect()
    }

    fn land(&self, project_id: &str) {
        self.database()
            .execute(
                "INSERT INTO merge_train_ends_v1(entry_id,task_id,project_id,state,reason) VALUES('entry','quest',?1,'landed',NULL)",
                [project_id],
            )
            .unwrap();
    }
}

async fn page_shown(notices: &mut tokio::sync::broadcast::Receiver<Notice>, address: &str) {
    loop {
        if let Notice::Page { address: shown, .. } = notices.recv().await.unwrap()
            && shown == address
        {
            break;
        }
    }
}

#[tokio::test]
async fn a_running_site_is_listed_with_its_project_and_who_started_it() {
    let fixture = Fixture::new().await;
    let folder = fixture.project("atlas").await;
    let (server, ports) = serve(&folder, 1);
    fixture.session("dev-server", &folder, &server).await;

    let list = fixture.sites.list(None).await.unwrap();

    assert_eq!(list.sites.len(), 1);
    let site = &list.sites[0];
    assert_eq!(site.project_id, "atlas");
    assert_eq!(site.address, format!("http://127.0.0.1:{}/", ports[0]));
    assert_eq!(
        site.started_by,
        StartedBy {
            kind: StarterKind::Terminal,
            id: "dev-server".into()
        }
    );
    assert_eq!(site.quest_id, None);
    assert!(!list.truncated);
    let shape = serde_json::to_value(&list).unwrap();
    let mut keys: Vec<&str> = shape["sites"][0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "address",
            "answers",
            "checked_at_ms",
            "goblins",
            "id",
            "name",
            "name_from",
            "picture",
            "project_id",
            "quest_id",
            "started_by"
        ],
        "exactly the fields the tile reads"
    );
}

#[tokio::test]
async fn a_project_with_two_sites_lists_both() {
    let fixture = Fixture::new().await;
    let folder = fixture.project("atlas").await;
    let (server, mut ports) = serve(&folder, 2);
    fixture.session("dev-servers", &folder, &server).await;

    let list = fixture.sites.list(Some("atlas")).await.unwrap();

    let mut listed: Vec<String> = list.sites.iter().map(|site| site.address.clone()).collect();
    listed.sort();
    ports.sort();
    assert_eq!(
        listed,
        ports
            .iter()
            .map(|port| format!("http://127.0.0.1:{port}/"))
            .collect::<Vec<_>>()
    );
    assert!(list.sites.iter().all(|site| site.project_id == "atlas"));
    assert!(
        fixture
            .sites
            .list(Some("studio"))
            .await
            .unwrap()
            .sites
            .is_empty(),
        "another project's list is empty"
    );
}

#[tokio::test]
async fn a_site_that_stops_leaves_the_list_at_the_next_reading() {
    let fixture = Fixture::new().await;
    let folder = fixture.project("atlas").await;
    let (server, _) = serve(&folder, 1);
    fixture.session("dev-server", &folder, &server).await;
    assert_eq!(fixture.sites.list(None).await.unwrap().sites.len(), 1);
    drop(server);

    let within_five_seconds = fixture.sites.list(None).await.unwrap();
    fixture.later(5_000);
    let after = fixture.sites.list(None).await.unwrap();

    assert_eq!(
        within_five_seconds.sites.len(),
        1,
        "the kernel is read at most every five seconds"
    );
    assert!(after.sites.is_empty());
}

#[tokio::test]
async fn a_listener_outside_every_session_is_not_a_site() {
    let fixture = Fixture::new().await;
    let folder = fixture.project("atlas").await;
    let (_stray, _) = serve(&folder, 1);

    let list = fixture.sites.list(None).await.unwrap();

    assert!(list.sites.is_empty());
}

#[tokio::test]
async fn a_goblin_is_shown_only_on_the_project_it_works_on() {
    let fixture = Fixture::new().await;
    fixture.project("atlas").await;
    fixture.project("studio").await;
    let database = fixture.database();
    for (quest, project, chat, state) in [
        ("quest-a", "atlas", "pip", "implementing"),
        ("quest-b", "studio", "bramble", "implementing"),
        ("quest-c", "atlas", "moss", "ready"),
    ] {
        database
            .execute(
                "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2)",
                params![
                    quest,
                    json!({"record": {"project_id": project, "state": state, "updated_at_ms": 1}})
                        .to_string()
                ],
            )
            .unwrap();
        database
            .execute(
                "INSERT INTO task_sessions_v1(chat_id,task_id,project_id,started_at_ms) VALUES(?1,?2,?3,1)",
                params![chat, quest, project],
            )
            .unwrap();
    }
    for (chat, folder) in [
        ("fern", "/work/atlas"),
        ("ceo", "/work/atlas"),
        ("reed", "/work/studio"),
    ] {
        database
            .execute(
                "INSERT INTO harness_chats(id,stored) VALUES(?1,?2)",
                params![
                    chat,
                    json!({"spec": {"cwd": folder}, "created_at_ms": 2}).to_string()
                ],
            )
            .unwrap();
    }
    database
        .execute(
            "INSERT INTO portfolio_ceo_v1(singleton,project_id,chat_id) VALUES(1,'atlas','ceo')",
            [],
        )
        .unwrap();
    let root = |project: &str| Root {
        pid: 1,
        folder: PathBuf::from(format!("/work/{project}")),
        project_id: project.into(),
        quest_id: None,
        started_by: StartedBy {
            kind: StarterKind::Terminal,
            id: "terminal".into(),
        },
    };

    let atlas = goblins_of(&fixture.sessions.store, &root("atlas"))
        .await
        .unwrap();
    let studio = goblins_of(&fixture.sessions.store, &root("studio"))
        .await
        .unwrap();

    assert_eq!(
        atlas,
        ["pip", "fern"],
        "moss's quest is no longer being worked on and the CEO is not a goblin"
    );
    assert_eq!(studio, ["bramble", "reed"]);
}

#[tokio::test]
async fn a_site_gets_a_picture_of_its_first_screen_and_its_title() {
    let fixture = Fixture::new().await;
    let folder = fixture.project("atlas").await;
    let (server, _) = serve(&folder, 1);
    fixture.session("dev-server", &folder, &server).await;

    let first = fixture.sites.list(None).await.unwrap();
    fixture.sites.pictures_settled().await;
    let second = fixture.sites.list(None).await.unwrap();

    assert_eq!(first.sites[0].picture, None);
    let site = &second.sites[0];
    let picture = site.picture.as_ref().unwrap();
    assert_eq!((picture.width, picture.height), (640, 400));
    assert!(fixture.sites.picture(&picture.sha256).is_some());
    assert_eq!(site.name.as_deref(), Some("Maple Lane"));
    assert_eq!(site.answers, Some(true));
    let navigated = fixture.calls("Page.navigate");
    assert_eq!(navigated.len(), 1);
    assert_eq!(navigated[0]["params"]["url"], site.address);
    assert_eq!(
        fixture.calls("Target.disposeBrowserContext").len(),
        1,
        "the picture's context is thrown away"
    );
}

async fn open_site(fixture: &Fixture) -> (Server, Viewing, String) {
    let folder = fixture.project("atlas").await;
    let (server, _) = serve(&folder, 1);
    fixture.session("dev-server", &folder, &server).await;
    let address = fixture.sites.list(None).await.unwrap().sites[0]
        .address
        .clone();
    fixture.sites.pictures_settled().await;
    let view = fixture.tabs.view("atlas").await.unwrap();
    let mut notices = view.notices();
    view.new_tab(Some(&address)).await.unwrap();
    page_shown(&mut notices, &address).await;
    view.follow_edits().await.unwrap();
    (server, view, address)
}

#[tokio::test]
async fn the_tab_reloads_after_a_landed_edit() {
    let fixture = Fixture::new().await;
    let (_server, view, _) = open_site(&fixture).await;
    let folder = fixture.root.path().join("atlas");
    view.follow_edits().await.unwrap();
    assert!(
        fixture.calls("Page.reload").is_empty(),
        "nothing landed yet"
    );

    fs::write(
        folder.join("index.html"),
        "<title>Maple Lane</title>second\n",
    )
    .unwrap();
    fixture.land("atlas");
    view.follow_edits().await.unwrap();

    assert_eq!(fixture.calls("Page.reload").len(), 1);
}

#[tokio::test]
async fn a_landing_that_changed_nothing_does_not_reload() {
    let fixture = Fixture::new().await;
    let (_server, view, _) = open_site(&fixture).await;

    fixture.land("atlas");
    view.follow_edits().await.unwrap();

    assert!(fixture.calls("Page.reload").is_empty());
}

#[tokio::test]
async fn no_reload_within_30s_of_owner_input() {
    let fixture = Fixture::new().await;
    let (_server, view, _) = open_site(&fixture).await;
    let folder = fixture.root.path().join("atlas");
    view.pointer(Pointer {
        action: PointerAction::Down,
        x: 10,
        y: 10,
        button: PointerButton::Left,
        clicks: 1,
        delta_x: 0,
        delta_y: 0,
        modifiers: 0,
    })
    .await
    .unwrap();

    fs::write(
        folder.join("index.html"),
        "<title>Maple Lane</title>second\n",
    )
    .unwrap();
    fixture.land("atlas");
    view.follow_edits().await.unwrap();
    let while_the_owner_acts = fixture.calls("Page.reload").len();
    fixture.later(OWNER_QUIET_MS);
    view.follow_edits().await.unwrap();

    assert_eq!(while_the_owner_acts, 0);
    assert_eq!(fixture.calls("Page.reload").len(), 1);
}

#[tokio::test]
async fn page_with_own_origin_socket_is_never_reloaded() {
    let fixture = Fixture::new().await;
    let (_server, view, address) = open_site(&fixture).await;
    let folder = fixture.root.path().join("atlas");
    let live = format!("{address}live");
    let mut notices = view.notices();
    view.open(&live).await.unwrap();
    page_shown(&mut notices, &live).await;
    fixture.later(OWNER_QUIET_MS);
    view.follow_edits().await.unwrap();

    fs::write(
        folder.join("index.html"),
        "<title>Maple Lane</title>second\n",
    )
    .unwrap();
    fixture.land("atlas");
    view.follow_edits().await.unwrap();

    assert!(fixture.calls("Page.reload").is_empty());
}

#[tokio::test]
async fn only_a_running_site_of_the_project_opens_in_a_tab() {
    let fixture = Fixture::new().await;
    let (_server, view, _) = open_site(&fixture).await;

    for address in [
        "http://192.168.1.20:3000/",
        "file:///etc/passwd",
        "http://127.0.0.1:9/",
    ] {
        let refused = view.open(address).await.unwrap_err();

        assert_eq!(refused, ONLY_LOCAL_SITES, "{address}");
    }
    assert_eq!(
        fixture.calls("Page.navigate").len(),
        2,
        "the picture and the tab only"
    );
}

#[tokio::test]
async fn shutdown_releases_the_last_view_without_waiting_for_reconnection() {
    let fixture = Fixture::new().await;
    let (_server, view, _) = open_site(&fixture).await;
    let store = &fixture.sessions.store;
    let disposed = fixture.calls("Target.disposeBrowserContext").len();
    assert!(!store.tasks.is_empty());

    drop(view);
    store.shutdown.cancel();
    store.tasks.close();
    tokio::time::timeout(std::time::Duration::from_secs(5), store.tasks.wait())
        .await
        .unwrap();

    assert_eq!(
        fixture.calls("Target.disposeBrowserContext").len(),
        disposed + 1
    );
}

#[tokio::test]
async fn the_owner_tabs_outlive_a_viewer_that_reconnects() {
    let fixture = Fixture::new().await;
    let (server, view, address) = open_site(&fixture).await;
    drop(view);

    let again = fixture.tabs.view("atlas").await.unwrap();

    let opening = again.opening().await;
    let Some(Notice::Tabs { tabs, shown }) = opening.get(1) else {
        panic!("no tabs notice: {opening:?}");
    };
    assert_eq!(tabs.len(), 1, "the tab is still open");
    assert_eq!(tabs[0].address, address);
    assert_eq!(shown.as_deref(), Some(tabs[0].id.as_str()));
    drop(server);
}

#[tokio::test]
async fn owner_tabs_keep_request_bodies_out_of_browser_events() {
    let fixture = Fixture::new().await;

    let (_server, _view, _) = open_site(&fixture).await;

    let enabled = fixture.calls("Network.enable");
    assert_eq!(enabled.len(), 1);
    assert_eq!(enabled[0]["params"]["maxPostDataSize"], 0);
}

#[tokio::test]
async fn a_page_cannot_take_the_owner_tab_off_the_project_sites() {
    let fixture = Fixture::new().await;
    let (_server, view, address) = open_site(&fixture).await;
    let mut notices = view.notices();
    let wander = format!("{address}wander");

    view.open(&wander).await.unwrap();

    loop {
        match notices.recv().await.unwrap() {
            Notice::Refused { address, reason } if address == "http://127.0.0.1:9/" => {
                assert_eq!(reason, ONLY_LOCAL_SITES);
                break;
            }
            Notice::Page { address, .. } => {
                assert_ne!(
                    address, "http://127.0.0.1:9/",
                    "the tab followed the page away"
                );
            }
            _ => {}
        }
    }
    assert_eq!(fixture.calls("Fetch.failRequest").len(), 1);
    let opening = view.opening().await;
    let Some(Notice::Tabs { tabs, .. }) = opening.get(1) else {
        panic!("no tabs notice: {opening:?}");
    };
    assert_eq!(tabs[0].address, wander);
}

#[tokio::test]
async fn the_tabs_read_their_pages_again_after_missing_browser_events() {
    let fixture = Fixture::new().await;
    let (_server, view, address) = open_site(&fixture).await;
    let mut notices = view.notices();
    let moved = format!("{address}moved");

    view.open(&format!("{address}flood")).await.unwrap();

    tokio::time::timeout(Duration::from_secs(10), page_shown(&mut notices, &moved))
        .await
        .expect("the tab never learned where its page went while events were missed");
}

#[tokio::test]
async fn the_browser_sends_link_local_addresses_through_the_unreachable_proxy() {
    let fixture = Fixture::new().await;

    let (_server, _view, _) = open_site(&fixture).await;

    let arguments: Vec<String> = serde_json::from_slice(
        &fs::read(fixture.stand_in.with_file_name("arguments.json")).unwrap(),
    )
    .unwrap();
    for wanted in [
        "--proxy-server=http://127.0.0.1:9",
        "--proxy-bypass-list=<-loopback>;127.0.0.1;[::1]",
    ] {
        assert!(
            arguments.iter().any(|argument| argument == wanted),
            "{wanted}"
        );
    }
}

#[tokio::test]
async fn a_scan_over_its_cap_lists_nothing() {
    let kernel = Arc::new(Crowded::default());
    let fixture = Fixture::with_kernel(kernel.clone()).await;
    let folder = fixture.project("atlas").await;
    let (server, _) = serve(&folder, 1);
    fixture.session("dev-server", &folder, &server).await;
    assert_eq!(fixture.sites.list(None).await.unwrap().sites.len(), 1);

    kernel.under.store(server.0.id(), Ordering::SeqCst);
    fixture.later(5_000);
    let crowded = fixture.sites.list(None).await.unwrap();

    assert!(
        crowded.sites.is_empty(),
        "a scan that could not finish lists nothing"
    );
}

#[tokio::test]
async fn two_tabs_opened_at_once_never_pass_four() {
    let fixture = Fixture::new().await;
    let (_server, view, _) = open_site(&fixture).await;
    view.new_tab(None).await.unwrap();
    view.new_tab(None).await.unwrap();

    let (first, second) = tokio::join!(view.new_tab(None), view.new_tab(None));

    assert_eq!(
        [first.is_ok(), second.is_ok()]
            .iter()
            .filter(|opened| **opened)
            .count(),
        1
    );
    let opening = view.opening().await;
    let Some(Notice::Tabs { tabs, .. }) = opening.get(1) else {
        panic!("no tabs notice: {opening:?}");
    };
    assert_eq!(tabs.len(), 4);
}

#[tokio::test]
async fn a_still_page_sends_its_first_frame() {
    let fixture = Fixture::new().await;

    let (_server, view, _) = open_site(&fixture).await;

    let frame = view.frames().borrow().clone();
    assert!(frame.is_some(), "a page that draws once is shown once");
    assert_eq!(fixture.calls("Page.screencastFrameAck").len(), 1);
}
