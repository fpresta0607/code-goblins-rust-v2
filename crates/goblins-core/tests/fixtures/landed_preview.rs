use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use goblins_core::{
    agents::{Fetch, FetchFuture},
    browser::{InstallStatus, PINNED_CHROMIUM},
    session::SessionStartRequest,
    site_tabs::{SiteTabs, Viewing},
    sites::SiteService,
};
use std::{io::BufRead, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Child,
    sync::mpsc,
    time::timeout,
};

struct LocalArchive(PathBuf);

impl Fetch for LocalArchive {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, limit: u64) -> FetchFuture<'a> {
        Box::pin(async move {
            assert_eq!(url, PINNED_CHROMIUM.url);
            anyhow::ensure!(self.0.metadata()?.len() <= limit);
            tokio::fs::copy(&self.0, destination).await?;
            Ok(())
        })
    }
}

fn send(value: Value) {
    println!("preview {value}");
}

async fn serve(
    fixture: &Fixture,
    sessions: &SessionService,
    project: &str,
    title: &str,
    color: &str,
    chat: &str,
) -> Child {
    let folder = fixture.add_project(project).await;
    fixture
        .chats
        .create(fixture.profile_in(chat, &folder))
        .await
        .unwrap();
    let program = fixture.root.join("site");
    let mut server = tokio::process::Command::new(&program)
        .current_dir(&folder)
        .args([title, color])
        .arg(fixture.root.join(format!("{project}.loads")))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(server.stdout.take().unwrap()).lines();
    let port = timeout(Duration::from_secs(10), lines.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(port.parse::<u16>().is_ok());
    sessions
        .start(SessionStartRequest {
            id: project.into(),
            cwd: folder.clone(),
            argv: vec![program.to_str().unwrap().into()],
            resources: resources(),
            priority: 0,
        })
        .await
        .unwrap();
    sessions.tick().await.unwrap();
    let runtime = fixture.root.join("runtime.json");
    let mut state: Value = serde_json::from_slice(&fs::read(&runtime).unwrap()).unwrap();
    let terminal = state["terminals"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|terminal| terminal["cwd"] == json!(folder))
        .unwrap();
    terminal["pid"] = json!(server.id().unwrap());
    write_json(&runtime, &state).unwrap();
    sessions.tick().await.unwrap();
    server
}

async fn land(fixture: &Fixture, project: &str, marker: &str, task: &str) {
    let folder = fixture.root.join(project);
    git(&folder, &["pull", "--quiet", "--ff-only", "origin", "main"]);
    let before = git(&folder, &["rev-parse", "HEAD"]);
    let file = if marker == "unchanged" {
        "other.txt"
    } else {
        "notes.txt"
    };
    fixture
        .ready_writing(task, project, &folder, PLANNED, &[(file, marker)])
        .await;
    fixture.configure(|state| {
        state["preview_checkout"] = if marker == "unchanged" {
            Value::Null
        } else {
            json!(folder)
        }
    });
    let entry = format!("land-{task}");
    fixture.land(task, &entry).await;
    assert_eq!(fixture.settle(&entry).await, EntryState::Landed);
    if marker == "unchanged" {
        assert_eq!(git(&folder, &["rev-parse", "HEAD"]), before);
        assert!(git(&folder, &["status", "--porcelain"]).is_empty());
    } else {
        assert_eq!(
            fs::read_to_string(folder.join("notes.txt")).unwrap(),
            marker
        );
    }
}

fn loads(fixture: &Fixture, project: &str) -> usize {
    fs::read_to_string(fixture.root.join(format!("{project}.loads")))
        .unwrap()
        .lines()
        .count()
}

pub(super) async fn projects(fixture: Fixture) {
    let root = &fixture.root;
    for (name, source) in [
        ("peer", include_str!("fake_herdr.py")),
        ("site", include_str!("preview_site.py")),
    ] {
        support::write_executable(&root.join(name), source, "500");
    }
    let sessions = SessionService::open(
        &root.join("preview"),
        &root.join("peer"),
        "preview-test",
        ResourcePolicy {
            host_memory_reserve_bytes: 0,
            host_memory_reserve_percent: 0,
            memory_budget_bytes: Some(64 * 1024 * 1024),
            cpu_slot_budget: Some(8),
            max_concurrent_jobs: 8,
            disk_floor_bytes: 0,
            max_snapshot_age_ms: 60_000,
        },
    )
    .await
    .unwrap();
    let mut atlas = serve(
        &fixture,
        &sessions,
        "atlas",
        "Maple Lane",
        "red",
        "pip-chat",
    )
    .await;
    let mut studio = serve(
        &fixture,
        &sessions,
        "studio",
        "Harbor House",
        "blue",
        "moss-chat",
    )
    .await;
    let archive = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../target/chrome-headless-shell-{}.zip",
        PINNED_CHROMIUM.version
    ));
    let chromium = chromium::chromium(root, PINNED_CHROMIUM, Arc::new(LocalArchive(archive)));
    let store = &fixture.sessions.store;
    let sites = SiteService::new(store.clone(), sessions, fixture.projects.clone(), chromium);
    let discovered = sites.list(None).await.unwrap();
    assert_eq!(discovered.sites.len(), 2);
    for (project, chat) in [("atlas", "pip-chat"), ("studio", "moss-chat")] {
        let site = discovered
            .sites
            .iter()
            .find(|site| site.project_id == project)
            .unwrap();
        assert_eq!(site.goblins, [chat]);
    }
    if std::env::var_os("GOBLINS_LANDED_PREVIEW").is_some() {
        controller(&fixture, sites, &mut studio).await;
    }
    store.shutdown.cancel();
    store.tasks.close();
    timeout(Duration::from_secs(5), store.tasks.wait())
        .await
        .unwrap();
    atlas.kill().await.unwrap();
    studio.kill().await.unwrap();
}

async fn controller(fixture: &Fixture, sites: Arc<SiteService>, studio: &mut Child) {
    assert_eq!(sites.chromium().install().await, InstallStatus::Ready);
    let tabs = SiteTabs::new(sites.clone());
    let (cdp, _lease) = sites.chromium().lease("atlas").await.unwrap();
    let product = cdp
        .call("Browser.getVersion", json!({}), None)
        .await
        .unwrap()["product"]
        .clone();
    assert_eq!(
        product.as_str().unwrap().split('/').next_back(),
        Some(PINNED_CHROMIUM.version)
    );
    sites.list(None).await.unwrap();
    sites.pictures_settled().await;
    let list = sites.list(None).await.unwrap();
    assert_eq!(list.sites.len(), 2, "{list:?}");
    let pictures: Vec<_> = list
        .sites
        .iter()
        .map(|site| {
            let picture = site.picture.as_ref().unwrap();
            STANDARD.encode(sites.picture(&picture.sha256).unwrap().as_slice())
        })
        .collect();
    send(json!({"product":product,"list":list,"pictures":pictures}));
    let (input, mut commands) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            if input
                .send(serde_json::from_str::<Value>(&line.unwrap()).unwrap())
                .is_err()
            {
                break;
            }
        }
    });
    let mut view: Option<Viewing> = None;
    let mut stream: Option<tokio::task::JoinHandle<()>> = None;
    while let Some(command) = timeout(Duration::from_secs(120), commands.recv())
        .await
        .unwrap()
    {
        let project = command["project"].as_str().unwrap();
        let mut result = Value::Null;
        match command["action"].as_str().unwrap() {
            "attach" => {
                let opened = tabs.view(project).await.unwrap();
                let mut notices = opened.notices();
                let mut frames = opened.frames();
                for notice in opened.opening().await {
                    send(json!({"notice":notice}));
                }
                frames.mark_changed();
                stream = Some(tokio::spawn(async move {
                    loop {
                        tokio::select! {
                            notice = notices.recv() => match notice {
                                Ok(notice) => send(json!({"notice":notice})),
                                Err(_) => break,
                            },
                            changed = frames.changed() => {
                                if changed.is_err() { break; }
                                if let Some(frame) = frames.borrow_and_update().as_ref() {
                                    send(json!({"frame":STANDARD.encode(frame.as_slice())}));
                                }
                            }
                        }
                    }
                }));
                view = Some(opened);
            }
            "detach" => {
                let listener = stream.take().unwrap();
                listener.abort();
                let _ = listener.await;
                drop(view.take());
            }
            "new" => view
                .as_ref()
                .unwrap()
                .new_tab(Some(command["address"].as_str().unwrap()))
                .await
                .unwrap(),
            "pointer" => view
                .as_ref()
                .unwrap()
                .pointer(serde_json::from_value(command["pointer"].clone()).unwrap())
                .await
                .unwrap(),
            "check" => {
                view.as_ref().unwrap().follow_edits().await.unwrap();
                result = json!(loads(fixture, project));
            }
            "foreign" => {
                result = json!(
                    view.as_ref()
                        .unwrap()
                        .open(command["address"].as_str().unwrap())
                        .await
                        .unwrap_err()
                );
            }
            "land" => {
                let marker = command["marker"].as_str().unwrap();
                let mut events = cdp.events();
                Box::pin(land(
                    fixture,
                    project,
                    marker,
                    command["task"].as_str().unwrap(),
                ))
                .await;
                if view.is_none() {
                    assert_eq!(project, "atlas");
                    timeout(Duration::from_secs(15), async {
                        while events.recv().await.unwrap().method != "Page.loadEventFired" {}
                    })
                    .await
                    .unwrap();
                }
                if project == "studio" {
                    studio
                        .stdin
                        .as_mut()
                        .unwrap()
                        .write_all(b"landed\n")
                        .await
                        .unwrap();
                }
                result = json!(loads(fixture, project));
            }
            "stop" => break,
            _ => panic!("unexpected preview command"),
        }
        send(json!({"id":command["id"], "result":result}));
    }
}
