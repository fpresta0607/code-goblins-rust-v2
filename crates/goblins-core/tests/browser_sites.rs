#![cfg(target_os = "linux")]

mod support;

#[allow(dead_code)]
#[path = "fixtures/chromium.rs"]
mod chromium;

use chromium::FixtureArchive;
use goblins_core::{
    agents::{Fetch, FetchFuture},
    browser::InstallStatus,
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
        support::write_executable(&peer, HERDR, "500");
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
        let archive = FixtureArchive::stand_in();
        let chromium = chromium::chromium(&sessions.state_dir, archive.release, archive);
        assert_eq!(chromium.install().await, InstallStatus::Ready);
        let sites = SiteService::with_kernel(
            sessions.store.clone(),
            sessions.clone(),
            projects.clone(),
            chromium,
            kernel,
        );
        Self {
            tabs: SiteTabs::new(sites.clone()),
            root,
            clock,
            sessions,
            projects,
            sites,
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

    async fn probe(&self, method: &str, parameters: Value) -> Value {
        chromium::probe(self.sites.chromium(), method, parameters).await
    }

    async fn calls(&self, method: &str) -> Vec<Value> {
        self.probe("Probe.calls", json!({})).await["calls"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|call| call["method"] == method)
            .cloned()
            .collect()
    }

    async fn contexts(&self) -> Vec<(String, Value)> {
        self.probe("Probe.contexts", json!({})).await["contexts"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(id, parameters)| (id.clone(), parameters.clone()))
            .collect()
    }

    async fn through(&self, context: &str, address: &str) -> (i64, String) {
        let (host, port) = address
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .rsplit_once(':')
            .unwrap();
        let reached = self
            .probe(
                "Probe.through",
                json!({"context": context, "host": host, "port": port.parse::<u16>().unwrap()}),
            )
            .await;
        (
            reached["reply"].as_i64().unwrap(),
            reached["response"].as_str().unwrap().to_owned(),
        )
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

    let (_cdp, _lease) = fixture.sites.chromium().lease("atlas").await.unwrap();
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
    let navigated = fixture.calls("Page.navigate").await;
    assert_eq!(navigated.len(), 1);
    assert_eq!(navigated[0]["params"]["url"], site.address);
    assert_eq!(
        fixture.calls("Target.disposeBrowserContext").await.len(),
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
    let (_server, view, address) = open_site(&fixture).await;
    let mut notices = view.notices();
    let folder = fixture.root.path().join("atlas");
    let marker = "Maple Lane, now open";
    let navigations = fixture.calls("Page.navigate").await;

    fs::write(
        folder.join("index.html"),
        format!("<title>{marker}</title>second\n"),
    )
    .unwrap();
    view.follow_edits().await.unwrap();
    assert!(fixture.calls("Page.reload").await.is_empty());
    fixture.land("atlas");
    view.follow_edits().await.unwrap();
    let (tabs, shown) = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Notice::Tabs { tabs, shown } = notices.recv().await.unwrap()
                && tabs.iter().any(|tab| tab.title == marker)
            {
                break (tabs, shown);
            }
        }
    })
    .await
    .unwrap();

    assert_eq!(tabs.len(), 1);
    assert_eq!(shown.as_deref(), Some("t1"));
    assert_eq!(tabs[0].id, "t1");
    assert_eq!(tabs[0].address, address);
    assert_eq!(fixture.calls("Page.navigate").await, navigations);
    assert_eq!(fixture.calls("Page.reload").await.len(), 1);
}

#[tokio::test]
async fn a_landing_that_changed_nothing_does_not_reload() {
    let fixture = Fixture::new().await;
    let (_server, view, _) = open_site(&fixture).await;
    let folder = fixture.root.path().join("atlas");

    for args in [
        ["branch", "upstream", "HEAD"],
        ["branch", "--set-upstream-to", "upstream"],
    ] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&folder)
                .status()
                .unwrap()
                .success()
        );
    }
    fixture.land("atlas");
    view.follow_edits().await.unwrap();

    assert!(fixture.calls("Page.reload").await.is_empty());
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
    let while_the_owner_acts = fixture.calls("Page.reload").await.len();
    fixture.later(OWNER_QUIET_MS);
    view.follow_edits().await.unwrap();

    assert_eq!(while_the_owner_acts, 0);
    assert_eq!(fixture.calls("Page.reload").await.len(), 1);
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

    assert!(fixture.calls("Page.reload").await.is_empty());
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
        fixture.calls("Page.navigate").await.len(),
        1,
        "only the open tab"
    );
}

#[tokio::test]
async fn shutdown_interrupts_a_site_picture_waiting_for_the_browser() {
    let fixture = Fixture::new().await;
    let folder = fixture.project("atlas").await;
    let (server, _) = serve(&folder, 1);
    fixture.session("dev-server", &folder, &server).await;
    let (cdp, _lease) = fixture.sites.chromium().lease("atlas").await.unwrap();
    let mut events = cdp.events();
    fixture.probe("Probe.holdPicture", json!({})).await;
    let store = &fixture.sessions.store;
    let deadline = Duration::from_secs(5);
    fixture.sites.list(None).await.unwrap();
    tokio::time::timeout(deadline, async {
        while events.recv().await.unwrap().method != "Probe.capturing" {}
    })
    .await
    .unwrap();

    store.shutdown.cancel();
    store.tasks.close();
    tokio::time::timeout(deadline, store.tasks.wait())
        .await
        .unwrap();

    assert!(cdp.is_closed());
    assert!(futures_util::poll!(std::pin::pin!(fixture.sites.pictures_settled())).is_ready());
}

#[tokio::test]
async fn shutdown_releases_the_last_view_without_waiting_for_reconnection() {
    let fixture = Fixture::new().await;
    let (_server, view, _) = open_site(&fixture).await;
    let store = &fixture.sessions.store;
    let frames = view.frames();
    assert!(!store.tasks.is_empty());

    drop(view);
    store.shutdown.cancel();
    store.tasks.close();
    tokio::time::timeout(std::time::Duration::from_secs(5), store.tasks.wait())
        .await
        .unwrap();

    assert!(frames.has_changed().is_err());
}

#[tokio::test]
async fn shutdown_reaps_a_browser_with_a_held_lease_and_an_open_proxy_stream() {
    let fixture = Fixture::new().await;
    let (_server, _view, address) = open_site(&fixture).await;
    let chromium = fixture.sites.chromium();
    let (cdp, _lease) = chromium.lease("atlas").await.unwrap();
    let port = url::Url::parse(&address).unwrap().port().unwrap();
    assert_eq!(
        fixture.probe("Probe.hold", json!({"port":port})).await["connected"],
        true
    );
    fixture.probe("Probe.lock", json!({})).await;
    let lock = fs::File::open(fixture.sessions.state_dir.join("browser/fixture/dash")).unwrap();
    assert!(lock.try_lock().is_err());
    let store = &fixture.sessions.store;

    store.shutdown.cancel();
    store.tasks.close();
    tokio::time::timeout(Duration::from_secs(5), store.tasks.wait())
        .await
        .unwrap();

    assert!(cdp.is_closed());
    lock.try_lock().unwrap();
    assert!(chromium.lease("other").await.is_err());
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

    let enabled = fixture.calls("Network.enable").await;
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
    assert_eq!(fixture.calls("Fetch.failRequest").await.len(), 1);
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
async fn the_browser_routes_every_request_through_the_loopback_proxy() {
    let fixture = Fixture::new().await;

    let (_server, _view, _) = open_site(&fixture).await;

    let reported = fixture.probe("Probe.arguments", json!({})).await;
    let arguments: Vec<&str> = reported["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|argument| argument.as_str().unwrap())
        .collect();
    assert!(arguments.contains(&"--proxy-bypass-list=<-loopback>"));
    assert!(arguments.contains(&"--proxy-server=socks5://127.0.0.254:1080"));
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
    assert_eq!(fixture.calls("Page.screencastFrameAck").await.len(), 1);
}

#[tokio::test]
async fn an_archive_with_the_wrong_digest_never_installs_or_runs() {
    let root = tempfile::tempdir().unwrap();
    let archive = FixtureArchive::new("#!/chromium/dash\nexit 0\n", "../escape");
    let chromium = chromium::chromium(
        root.path(),
        goblins_core::browser::ChromiumRelease {
            archive_sha256: "wrong digest",
            ..archive.release
        },
        archive,
    );

    assert_eq!(chromium.install().await, InstallStatus::DigestMismatch);
    assert_eq!(chromium.status().await, InstallStatus::DigestMismatch);
    let Err(error) = chromium.lease("atlas").await else {
        panic!("the browser used a download that failed verification");
    };
    assert_eq!(error.to_string(), InstallStatus::DigestMismatch.detail());
    assert!(!root.path().join("browser/fixture").exists());
}

#[tokio::test]
async fn a_verified_archive_cannot_unpack_a_path_outside_the_install() {
    let root = tempfile::tempdir().unwrap();
    let archive = FixtureArchive::new("#!/chromium/dash\nexit 0\n", "../escape");
    let chromium = chromium::chromium(root.path(), archive.release, archive);

    let InstallStatus::Failed(reason) = chromium.install().await else {
        panic!("the browser unpacked a path outside the install");
    };
    assert_eq!(reason, "The browser archive could not be unpacked");
    assert!(!root.path().join("browser/fixture").exists());
    let left: Vec<_> = fs::read_dir(root.path().join("browser"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, [".lock"]);
}

struct PausedDownload {
    archive: Arc<FixtureArchive>,
    requested: tokio::sync::Notify,
    finish: tokio::sync::Notify,
}

impl Fetch for PausedDownload {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, limit: u64) -> FetchFuture<'a> {
        Box::pin(async move {
            self.requested.notify_one();
            self.finish.notified().await;
            self.archive.fetch(url, destination, limit).await
        })
    }
}

#[tokio::test]
async fn setup_reports_installing_and_cannot_start_until_the_files_are_ready() {
    let root = tempfile::tempdir().unwrap();
    let archive = FixtureArchive::stand_in();
    let release = archive.release;
    let fetch = Arc::new(PausedDownload {
        archive,
        requested: tokio::sync::Notify::new(),
        finish: tokio::sync::Notify::new(),
    });
    let chromium = Arc::new(chromium::chromium(root.path(), release, fetch.clone()));
    assert_eq!(chromium.status().await, InstallStatus::Missing);
    let installation = {
        let chromium = chromium.clone();
        tokio::spawn(async move { chromium.install().await })
    };
    tokio::time::timeout(Duration::from_secs(15), fetch.requested.notified())
        .await
        .unwrap();

    assert_eq!(chromium.status().await, InstallStatus::Installing);
    let mut second = std::pin::pin!(chromium.install());
    assert!(futures_util::poll!(&mut second).is_pending());
    let Err(error) = chromium.lease("atlas").await else {
        panic!("the browser started during an incomplete install");
    };
    assert_eq!(error.to_string(), InstallStatus::Installing.detail());
    fetch.finish.notify_one();
    let (first, second) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(installation, second)
    })
    .await
    .unwrap();
    assert_eq!(first.unwrap(), InstallStatus::Ready);
    assert_eq!(second, InstallStatus::Ready);
}

#[tokio::test]
async fn files_changed_after_installation_refuse_the_next_start() {
    let root = tempfile::tempdir().unwrap();
    let archive = FixtureArchive::stand_in();
    let chromium = chromium::chromium(root.path(), archive.release, archive);
    assert_eq!(chromium.install().await, InstallStatus::Ready);
    fs::write(root.path().join("browser/fixture/changed"), "tampered").unwrap();

    assert_eq!(chromium.status().await, InstallStatus::DigestMismatch);
    let Err(error) = chromium.lease("atlas").await else {
        panic!("the browser started from a tampered install");
    };
    assert_eq!(error.to_string(), InstallStatus::DigestMismatch.detail());
}

const SOCKS_ALLOWED: i64 = 0;
const SOCKS_NOT_ALLOWED: i64 = 2;
const SOCKS_CLOSED: i64 = -1;

async fn open_site_of(fixture: &Fixture, project: &str) -> (Server, Viewing, String) {
    let folder = fixture.project(project).await;
    let (server, _) = serve(&folder, 1);
    fixture
        .session(&format!("{project}-dev-server"), &folder, &server)
        .await;
    fixture.later(5_000);
    let address = fixture.sites.list(Some(project)).await.unwrap().sites[0]
        .address
        .clone();
    fixture.sites.pictures_settled().await;
    let view = fixture.tabs.view(project).await.unwrap();
    let mut notices = view.notices();
    view.new_tab(Some(&address)).await.unwrap();
    page_shown(&mut notices, &address).await;
    (server, view, address)
}

#[tokio::test]
async fn a_pages_own_site_loads_through_its_views_proxy_and_the_browser_default_reaches_nothing() {
    let fixture = Fixture::new().await;
    let (_server, _view, address) = open_site(&fixture).await;
    let (context, parameters) = fixture.contexts().await.pop().unwrap();
    let default = fixture
        .probe(
            "Probe.through",
            json!({"proxy": "socks5://127.0.0.254:1080", "host": "127.0.0.1", "port": 9}),
        )
        .await;

    let (own_reply, own_page) = fixture.through(&context, &address).await;
    let (other_reply, _) = fixture.through(&context, "http://127.0.0.1:9/").await;

    assert_eq!((own_reply, other_reply), (SOCKS_ALLOWED, SOCKS_NOT_ALLOWED));
    assert!(own_page.contains("Maple Lane"), "{own_page}");
    assert_eq!(default["reply"], SOCKS_CLOSED);
    assert_eq!(parameters["proxyBypassList"], "<-loopback>");
    assert!(
        parameters["proxyServer"]
            .as_str()
            .unwrap()
            .starts_with("socks5://127.0.0.")
    );
}

#[tokio::test]
async fn a_sandbox_cannot_use_another_projects_socket_or_relay() {
    let fixture = Fixture::new().await;
    let (_first, _first_view, _) = open_site_of(&fixture, "atlas").await;
    let (_second, _second_view, studio) = open_site_of(&fixture, "studio").await;
    let port = url::Url::parse(&studio).unwrap().port().unwrap();

    let sockets = fixture.probe("Probe.sockets", json!({})).await;
    let forged = fixture
        .probe(
            "Probe.through",
            json!({"proxy":"socks5://127.0.0.2:1080","host":"127.0.0.1","port":port}),
        )
        .await;
    let direct = fixture
        .probe("Probe.connect", json!({"host":"127.0.0.1","port":port}))
        .await;

    assert_eq!(forged["reply"], SOCKS_CLOSED);
    assert_eq!(sockets["other"], libc::ENOENT);
    assert_eq!(sockets["sockets"], json!(["proxy.sock"]));
    assert_eq!(direct["result"], "Connection refused");
}

#[tokio::test]
async fn a_broken_cdp_pipe_stops_the_browser_even_with_a_live_lease() {
    let fixture = Fixture::new().await;
    let view = fixture.tabs.view("atlas").await.unwrap();
    let mut notices = view.notices();
    let chromium = fixture.sites.chromium();
    let (cdp, _held) = chromium.lease("atlas").await.unwrap();
    let mut others = Vec::new();
    for project in ["second", "third", "fourth"] {
        others.push(chromium.lease(project).await.unwrap());
    }
    assert!(chromium.lease("fifth").await.is_err());
    let lock = fixture.sessions.state_dir.join("browser/fixture/dash");

    let failed = tokio::time::timeout(
        Duration::from_secs(5),
        cdp.call("Probe.garbage", json!({}), None),
    )
    .await
    .unwrap();
    let exited = tokio::process::Command::new("/usr/bin/flock")
        .args(["-w", "5"])
        .arg(lock)
        .arg("/usr/bin/true")
        .status()
        .await
        .unwrap();

    assert!(failed.is_err() && cdp.is_closed());
    assert!(
        exited.success(),
        "the sandboxed browser still holds its lock"
    );
    expect_browser_stop(&mut notices).await;
    let _fifth = chromium.lease("fifth").await.unwrap();
    assert!(chromium.lease("sixth").await.is_err());
    assert!(others.iter().all(|(cdp, _)| !cdp.is_closed()));
}

#[tokio::test]
async fn the_project_browser_limit_is_released_when_the_last_tab_closes() {
    let fixture = Fixture::new().await;
    let (_server, view, _) = open_site(&fixture).await;
    let mut views = Vec::new();
    for project in ["second", "third", "fourth"] {
        views.push(fixture.tabs.view(project).await.unwrap());
    }

    let Err(error) = fixture.tabs.view("fifth").await else {
        panic!("unbounded project browsers")
    };
    view.close("t1").await.unwrap();

    assert_eq!(
        error.to_string(),
        "Close a project browser first. Four are open."
    );
    assert!(fixture.tabs.view("fifth").await.is_ok());
}

#[tokio::test]
async fn a_page_of_one_project_cannot_reach_another_projects_site() {
    let fixture = Fixture::new().await;
    let (_atlas_server, _atlas_view, atlas) = open_site_of(&fixture, "atlas").await;
    let (_studio_server, _studio_view, studio) = open_site_of(&fixture, "studio").await;
    let (atlas_context, _) = fixture.contexts().await.pop().unwrap();
    let (studio_browser, _studio_lease) = fixture.sites.chromium().lease("studio").await.unwrap();
    let contexts = studio_browser
        .call("Probe.contexts", json!({}), None)
        .await
        .unwrap();
    let studio_context = contexts["contexts"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap();
    let from_studio = |address: &str| {
        let port = url::Url::parse(address).unwrap().port().unwrap();
        studio_browser.call(
            "Probe.through",
            json!({"context":studio_context, "host":"127.0.0.1", "port":port}),
            None,
        )
    };

    let atlas_to_atlas = fixture.through(&atlas_context, &atlas).await.0;
    let atlas_to_studio = fixture.through(&atlas_context, &studio).await.0;
    let studio_to_studio = from_studio(&studio).await.unwrap()["reply"]
        .as_i64()
        .unwrap();
    let studio_to_atlas = from_studio(&atlas).await.unwrap()["reply"]
        .as_i64()
        .unwrap();

    assert_eq!(
        [
            atlas_to_atlas,
            atlas_to_studio,
            studio_to_studio,
            studio_to_atlas
        ],
        [
            SOCKS_ALLOWED,
            SOCKS_NOT_ALLOWED,
            SOCKS_ALLOWED,
            SOCKS_NOT_ALLOWED
        ]
    );
}

async fn expect_browser_stop(notices: &mut tokio::sync::broadcast::Receiver<Notice>) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !matches!(notices.recv().await.unwrap(), Notice::Closed { .. }) {}
    })
    .await
    .expect("the project browser stayed open");
}

#[tokio::test]
async fn closing_one_tab_ends_its_open_stream_while_another_tab_stays_open() {
    let fixture = Fixture::new().await;
    let (_server, view, address) = open_site(&fixture).await;
    view.new_tab(None).await.unwrap();
    let port = url::Url::parse(&address).unwrap().port().unwrap();
    let held = fixture.probe("Probe.hold", json!({"port":port})).await;
    assert_eq!(held["connected"], true);

    view.close("t1").await.unwrap();

    assert_eq!(
        fixture.probe("Probe.closed", json!({})).await["closed"],
        true
    );
    assert_eq!(fixture.contexts().await.len(), 1);
}

#[tokio::test]
async fn closing_a_tab_releases_the_sites_it_was_shown() {
    let fixture = Fixture::new().await;
    let (_server, view, address) = open_site(&fixture).await;
    let (context, _) = fixture.contexts().await.pop().unwrap();
    let opening = view.opening().await;
    let Some(Notice::Tabs { tabs, .. }) = opening.get(1) else {
        panic!("no tabs notice: {opening:?}");
    };
    assert_eq!(fixture.through(&context, &address).await.0, SOCKS_ALLOWED);

    let mut notices = view.notices();
    view.close(&tabs[0].id).await.unwrap();
    expect_browser_stop(&mut notices).await;

    assert!(fixture.contexts().await.is_empty());
}

#[tokio::test]
async fn a_site_that_stops_is_released_even_while_something_still_answers_on_its_port() {
    let fixture = Fixture::new().await;
    let folder = fixture.project("atlas").await;
    let (mut server, _) = serve(&folder, 1);
    fixture.session("dev-server", &folder, &server).await;
    let address = fixture.sites.list(None).await.unwrap().sites[0]
        .address
        .clone();
    fixture.sites.pictures_settled().await;
    let view = fixture.tabs.view("atlas").await.unwrap();
    let mut notices = view.notices();
    view.new_tab(Some(&address)).await.unwrap();
    page_shown(&mut notices, &address).await;
    let (context, _) = fixture.contexts().await.pop().unwrap();
    assert_eq!(fixture.through(&context, &address).await.0, SOCKS_ALLOWED);
    server.0.kill().unwrap();
    server.0.wait().unwrap();
    let mut stopped = view.notices();
    fixture.later(5_000);

    view.follow_edits().await.unwrap();
    expect_browser_stop(&mut stopped).await;

    assert!(fixture.contexts().await.is_empty());
}

#[tokio::test]
async fn a_changed_site_permit_fails_the_paused_request() {
    use std::{io::Write, os::fd::OwnedFd};
    use tokio::io::AsyncBufReadExt;
    let fixture = Fixture::new().await;
    let folder = fixture.project("atlas").await;
    let mut server = Server(
        Command::new("/usr/bin/python3")
            .args([
                "-u",
                "-c",
                r#"
import socket
port = 0
for _ in range(2):
    with socket.create_server(('127.0.0.1', port)) as listener:
        port = listener.getsockname()[1]
        print(port)
        input()
"#,
            ])
            .current_dir(&folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let output = tokio::net::unix::pipe::Receiver::from_owned_fd(OwnedFd::from(
        server.0.stdout.take().unwrap(),
    ))
    .unwrap();
    let mut lines = tokio::io::BufReader::new(output).lines();
    let mut next_port = async || {
        tokio::time::timeout(Duration::from_secs(5), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
    };
    let port = next_port().await;
    fixture.session("dev-server", &folder, &server).await;
    let address = format!("http://127.0.0.1:{port}/");
    let view = fixture.tabs.view("atlas").await.unwrap();
    let mut notices = view.notices();
    view.new_tab(Some(&address)).await.unwrap();
    page_shown(&mut notices, &address).await;
    view.new_tab(None).await.unwrap();
    let session = fixture.calls("Fetch.enable").await.pop().unwrap()["session"].clone();
    server.0.stdin.as_mut().unwrap().write_all(b"\n").unwrap();
    assert_eq!(next_port().await, port);
    fixture.later(5_000);

    let paused = fixture
        .probe(
            "Probe.pause",
            json!({"session":session,"url":address,"type":"Script"}),
        )
        .await;
    fixture
        .probe(
            "Probe.pause",
            json!({"session":session,"url":"http://127.0.0.1:9/last","type":"Other"}),
        )
        .await;
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Notice::Refused { address, .. } = notices.recv().await.unwrap()
                && address.ends_with("/last")
            {
                break;
            }
        }
    })
    .await
    .unwrap();

    assert!(
        fixture
            .calls("Fetch.failRequest")
            .await
            .iter()
            .any(|call| call["params"]["requestId"] == paused["requestId"])
    );
}

#[tokio::test]
async fn every_kind_of_request_a_page_makes_is_held_for_the_site_check() {
    let fixture = Fixture::new().await;
    let (_server, view, address) = open_site(&fixture).await;
    let enabled = fixture.calls("Fetch.enable").await;
    let patterns = &enabled[0]["params"]["patterns"];
    assert_eq!(patterns.as_array().unwrap().len(), 1);
    assert!(patterns[0].get("resourceType").is_none(), "{patterns}");
    let session = enabled[0]["session"].as_str().unwrap().to_owned();
    let before = fixture.calls("Fetch.continueRequest").await.len();
    let mut notices = view.notices();
    let kinds = [
        "Script",
        "Image",
        "XHR",
        "Fetch",
        "Stylesheet",
        "Font",
        "Media",
        "Ping",
    ];
    for (index, kind) in kinds.iter().enumerate() {
        let url = format!("http://127.0.0.1:9/{index}");
        fixture
            .probe(
                "Probe.pause",
                json!({"session": session, "url": url, "type": kind}),
            )
            .await;
    }
    for (url, kind) in [
        (format!("{address}app.js"), "Script"),
        ("data:image/png;base64,AAAA".to_owned(), "Image"),
        ("blob:http://127.0.0.1:9/8".to_owned(), "Image"),
        ("http://127.0.0.1:9/last".to_owned(), "Other"),
    ] {
        fixture
            .probe(
                "Probe.pause",
                json!({"session": session, "url": url, "type": kind}),
            )
            .await;
    }

    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Notice::Refused { address, .. } = notices.recv().await.unwrap()
                && address == "http://127.0.0.1:9/last"
            {
                break;
            }
        }
    })
    .await
    .expect("the last request was never answered");

    assert_eq!(
        fixture.calls("Fetch.failRequest").await.len(),
        kinds.len() + 1
    );
    assert_eq!(
        fixture.calls("Fetch.continueRequest").await.len() - before,
        3
    );
}

#[tokio::test]
async fn an_install_folder_others_can_open_refuses_the_next_start_with_one_plain_line() {
    let root = tempfile::tempdir().unwrap();
    let archive = FixtureArchive::stand_in();
    let chromium = chromium::chromium(root.path(), archive.release, archive);
    assert_eq!(chromium.install().await, InstallStatus::Ready);
    fs::set_permissions(
        root.path().join("browser"),
        fs::Permissions::from_mode(0o775),
    )
    .unwrap();
    let refusal =
        InstallStatus::Failed("The browser folder must be private to your account".into());

    assert_eq!(chromium.status().await, refusal);
    let Err(error) = chromium.lease("atlas").await else {
        panic!("the browser started from a folder others can open");
    };
    assert_eq!(error.to_string(), refusal.detail());
    fs::set_permissions(
        root.path().join("browser"),
        fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    assert_eq!(chromium.status().await, InstallStatus::Ready);
}

#[tokio::test]
async fn a_second_engine_installing_makes_this_one_report_installing_and_download_nothing() {
    let root = tempfile::tempdir().unwrap();
    let archive = FixtureArchive::stand_in();
    let chromium = chromium::chromium(root.path(), archive.release, archive);
    let browser = root.path().join("browser");
    fs::create_dir(&browser).unwrap();
    fs::set_permissions(&browser, fs::Permissions::from_mode(0o700)).unwrap();
    let other_engine = fs::File::create(browser.join(".lock")).unwrap();
    other_engine.lock().unwrap();

    let while_locked = chromium.install().await;
    let folder_while_locked = browser.join("fixture").exists();
    drop(other_engine);
    let after_release = chromium.install().await;

    assert_eq!(while_locked, InstallStatus::Installing);
    assert!(!folder_while_locked);
    assert_eq!(after_release, InstallStatus::Ready);
}

struct BrokenDownload(String);

impl Fetch for BrokenDownload {
    fn fetch<'a>(&'a self, _: &'a str, _: &'a Path, _: u64) -> FetchFuture<'a> {
        let message = self.0.clone();
        Box::pin(async move { Err(anyhow::anyhow!(message)) })
    }
}

#[tokio::test]
async fn a_failed_install_names_no_engine_path_or_address() {
    let root = tempfile::tempdir().unwrap();
    let archive = FixtureArchive::stand_in();
    let secret_path = root
        .path()
        .join("private-state")
        .to_string_lossy()
        .into_owned();
    let chromium = chromium::chromium(
        root.path(),
        archive.release,
        Arc::new(BrokenDownload(format!(
            "connect to https://example.invalid failed at {secret_path}"
        ))),
    );

    let status = chromium.install().await;

    assert_eq!(
        status,
        InstallStatus::Failed("The browser download failed".into())
    );
}
