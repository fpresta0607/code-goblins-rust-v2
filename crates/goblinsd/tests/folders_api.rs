#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    controller::write_json,
    project_folders::{Drive, Machine},
    resources::ResourcePolicy,
    session::SessionService,
    workflow::WorkflowService,
};
use goblinsd::{
    application::Application,
    control::{ConnectionInfo, Control, router},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const OWNER_TOKEN: &str = "folders-owner-token";

fn write_executable(path: &Path, contents: &str) {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", "cat > \"$0\" && chmod 700 \"$0\""])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writer
        .stdin
        .take()
        .unwrap()
        .write_all(contents.as_bytes())
        .unwrap();
    assert!(writer.wait().unwrap().success());
}

struct Fixture {
    root: TempDir,
    app: Router,
    address: SocketAddr,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        for folder in ["tools", "home", "mnt/c/dev/atlas/.git"] {
            fs::create_dir_all(root.path().join(folder)).unwrap();
        }
        fs::write(root.path().join("mnt/c/dev/atlas/notes.txt"), "contents").unwrap();
        write_executable(&tools.join("hc"), &PEER.replace("\r\n", "\n"));
        let service = SessionService::open(
            &root.path().join("state"),
            &tools.join("hc"),
            "goblins-folders-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(64 * 1024 * 1024),
                cpu_slot_budget: Some(1),
                max_concurrent_jobs: 1,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
        )
        .await
        .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let application = Application::open(
            service.clone(),
            std::env::current_exe().unwrap(),
            format!("http://{address}"),
        )
        .await
        .unwrap();
        let place = root.path().canonicalize().unwrap();
        application.projects.set_machine(Machine {
            home: place.join("home"),
            windows_home: None,
            drives: vec![Drive {
                letter: 'C',
                mount: place.join("mnt/c"),
            }],
        });
        let connection = ConnectionInfo {
            protocol_version: 1,
            address,
            instance: OWNER_TOKEN.into(),
            pid: std::process::id(),
        };
        write_json(&root.path().join("state/connection.json"), &connection).unwrap();
        let app = router(Control {
            app: application,
            sessions: service.clone(),
            workflows: WorkflowService::open(service.clone()).await.unwrap(),
            connection,
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        Self { root, app, address }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.path().canonicalize().unwrap().join(relative)
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        headers: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Content-Type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request
            .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({})),
        )
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let host = self.address.to_string();
        let origin = format!("http://{host}");
        self.send(
            method,
            path,
            body,
            &[
                ("Host", &host),
                ("Origin", &origin),
                ("X-Goblins-Token", OWNER_TOKEN),
            ],
        )
        .await
    }
}

const ATLAS: &str = "/v2/project-folders/contents?path=C%3A%5Cdev";

#[tokio::test]
async fn the_projects_folder_is_found_and_named_the_windows_way() {
    let f = Fixture::new().await;

    let (status, places) = f.call("GET", "/v2/project-folders", None).await;

    assert_eq!(status, StatusCode::OK, "{places}");
    assert_eq!(places["suggested"]["shown"], "C:\\dev");
    assert_eq!(places["suggested"]["path"], json!(f.path("mnt/c/dev")));
    assert_eq!(places["shortcuts"][0]["name"], "Home");
    assert_eq!(places["shortcuts"][1]["shown"], "C:\\");
}

#[tokio::test]
async fn a_folder_lists_its_folders_and_never_a_file() {
    let f = Fixture::new().await;

    let (status, contents) = f
        .call(
            "GET",
            "/v2/project-folders/contents?path=C%3A%5Cdev%5Catlas",
            None,
        )
        .await;
    let (_, parent) = f.call("GET", ATLAS, None).await;

    assert_eq!(status, StatusCode::OK, "{contents}");
    assert_eq!(contents["folders"], json!([]));
    assert!(!contents.to_string().contains("notes.txt"));
    assert_eq!(parent["folders"][0]["name"], "atlas");
    assert!(parent["folders"][0]["changed_at_ms"].is_u64());
}

#[tokio::test]
async fn the_default_folder_is_created_once() {
    let f = Fixture::new().await;

    let (status, made) = f
        .call("POST", "/v2/project-folders/default", Some(json!({})))
        .await;
    let (again, refused) = f
        .call("POST", "/v2/project-folders/default", Some(json!({})))
        .await;

    assert_eq!(status, StatusCode::OK, "{made}");
    assert_eq!(made["folder"]["path"], json!(f.path("home/Projects")));
    assert!(f.path("home/Projects").is_dir());
    assert_eq!(again, StatusCode::BAD_REQUEST, "{refused}");
    assert!(refused["error"].is_string());
}

#[tokio::test]
async fn a_started_project_has_a_repository_and_registers_from_its_windows_path() {
    let f = Fixture::new().await;

    let (status, started) = f
        .call(
            "POST",
            "/v2/project-folders/start",
            Some(json!({"folder": "C:\\dev", "name": "shop"})),
        )
        .await;
    let (registered, reply) = f
        .call(
            "POST",
            "/v2/projects",
            Some(json!({"id": "shop", "name": "shop", "cwd": "C:\\dev\\shop"})),
        )
        .await;
    let (separated, _) = f
        .call(
            "POST",
            "/v2/project-folders/start",
            Some(json!({"folder": "C:\\dev", "name": "a/b"})),
        )
        .await;

    assert_eq!(status, StatusCode::OK, "{started}");
    assert!(f.path("mnt/c/dev/shop/.git/HEAD").is_file());
    assert_eq!(registered, StatusCode::OK, "{reply}");
    assert_eq!(reply["project"]["cwd"], json!(f.path("mnt/c/dev/shop")));
    assert_eq!(separated, StatusCode::BAD_REQUEST);
    assert!(!f.path("mnt/c/dev/a").exists());
}

#[tokio::test]
async fn a_folder_that_is_not_there_is_refused() {
    let f = Fixture::new().await;

    for path in [
        "/v2/project-folders/contents?path=C%3A%5Cgone",
        "/v2/project-folders/contents?path=projects",
        "/v2/project-folders/contents",
    ] {
        let (status, _) = f.call("GET", path, None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
    }
}

#[tokio::test]
async fn only_the_owner_at_this_computer_reaches_project_folders() {
    let f = Fixture::new().await;
    let host = f.address.to_string();
    let origin = format!("http://{host}");
    let routes = [
        ("GET", "/v2/project-folders"),
        ("GET", ATLAS),
        ("POST", "/v2/project-folders/default"),
        ("POST", "/v2/project-folders/start"),
    ];

    for (method, path) in routes {
        let body = Some(json!({"folder": "C:\\dev", "name": "shop"}));
        for headers in [
            vec![("Host", host.as_str()), ("Origin", origin.as_str())],
            vec![
                ("Host", host.as_str()),
                ("Origin", origin.as_str()),
                ("X-Goblins-Token", "an-agents-guess"),
            ],
            vec![
                ("Host", "other.invalid"),
                ("Origin", origin.as_str()),
                ("X-Goblins-Token", OWNER_TOKEN),
            ],
            vec![
                ("Host", host.as_str()),
                ("Origin", "http://other.invalid"),
                ("X-Goblins-Token", OWNER_TOKEN),
            ],
        ] {
            let (status, _) = f.send(method, path, body.clone(), &headers).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path} {headers:?}");
        }
    }
    assert!(!f.path("mnt/c/dev/shop").exists());
    assert!(!f.path("home/Projects").exists());
}
