#![cfg(target_os = "linux")]

mod support;

#[allow(dead_code)]
#[path = "../../goblins-core/tests/fixtures/chromium.rs"]
mod chromium;

use chromium::FixtureArchive;
use futures_util::StreamExt;
use goblins_core::{
    agents::AgentConfig,
    browser::{Chromium, InstallStatus},
    projects::RegisterProject,
    resources::ResourcePolicy,
    secrets::StoreChoice,
    session::SessionService,
    workflow::WorkflowService,
};
use goblinsd::{
    application::Application,
    control::{ConnectionInfo, Control, router},
    setup::Machine,
};
use serde_json::{Value, json};
use std::{
    fs,
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};
use tempfile::TempDir;
use tokio::net::TcpStream;
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, client_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const OWNER_TOKEN: &str = "browser-owner-token";

type Viewer = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Fixture {
    _root: TempDir,
    address: SocketAddr,
    application: Arc<Application>,
    client: reqwest::Client,
}

impl Fixture {
    async fn new() -> Self {
        Self::with_browser(false).await
    }

    async fn with_browser(is_installed: bool) -> Self {
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        fs::create_dir_all(&tools).unwrap();
        support::write_executable(&tools.join("hc"), PEER, "700");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let service = SessionService::open(
            &root.path().join("state"),
            &tools.join("hc"),
            "goblins-browser-test",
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
        let chromium = if is_installed {
            let archive = FixtureArchive::stand_in();
            let chromium = chromium::chromium(&service.state_dir, archive.release, archive);
            assert_eq!(chromium.install().await, InstallStatus::Ready);
            chromium
        } else {
            Chromium::new(&service.state_dir)
        };
        let application = Application::open_with_browser(
            service.clone(),
            PathBuf::from(env!("CARGO_BIN_EXE_goblinsd")),
            format!("http://{address}"),
            AgentConfig::default(),
            StoreChoice::File {
                directory: root.path().join("secrets"),
            },
            Machine::running().unwrap(),
            chromium,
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
        let folder = root.path().join("atlas");
        fs::create_dir_all(&folder).unwrap();
        application
            .projects
            .register(RegisterProject {
                id: "atlas".into(),
                name: "Atlas".into(),
                cwd: folder,
            })
            .await
            .unwrap();
        Self {
            _root: root,
            address,
            application,
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
        }
    }

    fn origin(&self) -> String {
        format!("http://{}", self.address)
    }

    async fn get(&self, path: &str) -> reqwest::Response {
        self.client
            .get(format!("{}{path}", self.origin()))
            .header("X-Goblins-Token", OWNER_TOKEN)
            .send()
            .await
            .unwrap()
    }

    async fn ticket(&self, project_id: &str, has_origin: bool) -> (u16, Value) {
        let mut request = self
            .client
            .post(format!("{}/v2/browsers/{project_id}/ticket", self.origin()))
            .header("X-Goblins-Token", OWNER_TOKEN)
            .json(&json!({}));
        if has_origin {
            request = request.header("Origin", self.origin());
        }
        let reply = request.send().await.unwrap();
        let status = reply.status().as_u16();
        (status, reply.json().await.unwrap_or(Value::Null))
    }

    async fn view(&self, ticket: &str, has_origin: bool) -> Result<Viewer, String> {
        let mut request = format!("ws://{}/v2/browsers/atlas/ws", self.address)
            .into_client_request()
            .unwrap();
        let headers = request.headers_mut();
        headers.insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_str(&format!("goblins-browser, ticket.{ticket}")).unwrap(),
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
}

fn picture() -> Vec<u8> {
    let mut bytes = vec![0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08];
    bytes.extend(400u16.to_be_bytes());
    bytes.extend(640u16.to_be_bytes());
    bytes.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xff, 0xd9]);
    bytes
}

#[tokio::test]
async fn the_site_list_answers_in_the_shape_the_tile_reads() {
    let fixture = Fixture::new().await;

    let reply = fixture.get("/v2/browsers/sites?project_id=atlas").await;

    assert_eq!(reply.status(), 200);
    let list: Value = reply.json().await.unwrap();
    assert_eq!(list["truncated"], false);
    assert_eq!(list["sites"], json!([]));
    assert!(list["scanned_at_ms"].as_i64().unwrap() > 0);
}

#[tokio::test]
async fn the_site_list_refuses_an_unknown_question_and_a_stranger() {
    let fixture = Fixture::new().await;

    let unknown = fixture.get("/v2/browsers/sites?port=5173").await;
    let stranger = fixture
        .client
        .get(format!("{}/v2/browsers/sites", fixture.origin()))
        .send()
        .await
        .unwrap();

    assert_eq!(unknown.status(), 400);
    assert_eq!(stranger.status(), 403);
}

#[tokio::test]
async fn project_images_return_the_original_bytes_and_headers_by_signature() {
    let fixture = Fixture::new().await;
    let project = fixture.application.projects.get("atlas").await.unwrap();
    let gif =
        b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
    let webp = b"RIFF\x1a\0\0\0WEBPVP8L\r\0\0\0/\0\0\0\x10\x07\x10\x11\x11\x88\x88\xfe\x07\0";
    for (name, bytes, media_type) in [
        ("preview.gif", gif.as_slice(), "image/gif"),
        ("preview.webp", webp.as_slice(), "image/webp"),
        ("other.bin", webp.as_slice(), "image/webp"),
    ] {
        fs::write(project.cwd.join(name), bytes).unwrap();
        let digest = hex::encode(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, bytes));

        let reply = fixture
            .get(&format!("/v2/projects/atlas/image?path={name}"))
            .await;

        assert_eq!(reply.status(), 200, "{name}");
        let headers = reply.headers();
        assert_eq!(headers["content-type"], media_type);
        assert_eq!(headers["content-disposition"], "inline");
        assert_eq!(headers["x-goblins-image-width"], "1");
        assert_eq!(headers["x-goblins-image-height"], "1");
        assert_eq!(headers["x-goblins-sha256"], digest);
        assert_eq!(reply.bytes().await.unwrap().as_ref(), bytes);
    }
}

#[tokio::test]
async fn project_images_refuse_disguised_and_oversized_files() {
    let fixture = Fixture::new().await;
    let project = fixture.application.projects.get("atlas").await.unwrap();
    let mut oversized = b"GIF87a\x01\0\x01\0\0\0\0".to_vec();
    oversized.resize(8 * 1024 * 1024 + 1, 0);
    for (name, bytes, reason) in [
        ("fake.gif", b"<svg/>".as_slice(), "raster previews"),
        ("large.gif", oversized.as_slice(), "preview size limit"),
        (
            "wide.gif",
            b"GIF89a\x01\x20\x01\0\0\0\0",
            "image dimensions",
        ),
    ] {
        fs::write(project.cwd.join(name), bytes).unwrap();

        let reply = fixture
            .get(&format!("/v2/projects/atlas/image?path={name}"))
            .await;

        assert_eq!(reply.status(), 400, "{name}");
        assert!(!reply.headers().contains_key("x-goblins-sha256"));
        assert!(reply.text().await.unwrap().contains(reason), "{name}");
    }
}

#[tokio::test]
async fn a_kept_picture_is_served_with_its_digest_and_size() {
    let fixture = Fixture::new().await;
    let sha256 = fixture
        .application
        .sites
        .pictures()
        .keep(picture())
        .unwrap();

    let reply = fixture
        .get(&format!("/v2/browsers/sites/pictures/{sha256}"))
        .await;

    assert_eq!(reply.status(), 200);
    let headers = reply.headers();
    assert_eq!(headers["content-type"], "image/jpeg");
    assert_eq!(headers["x-goblins-sha256"], sha256.as_str());
    assert_eq!(headers["x-goblins-image-width"], "640");
    assert_eq!(headers["x-goblins-image-height"], "400");
    assert_eq!(reply.bytes().await.unwrap().as_ref(), picture());
}

#[tokio::test]
async fn a_picture_that_is_not_kept_is_not_found() {
    let fixture = Fixture::new().await;

    let reply = fixture
        .get(&format!("/v2/browsers/sites/pictures/{}", "0".repeat(64)))
        .await;

    assert_eq!(reply.status(), 404);
}

#[tokio::test]
async fn a_ticket_names_the_project_socket() {
    let fixture = Fixture::new().await;

    let (status, reply) = fixture.ticket("atlas", true).await;

    assert_eq!(status, 200, "{reply}");
    assert_eq!(reply["path"], "/v2/browsers/atlas/ws");
    assert!(
        reply["ticket"]
            .as_str()
            .unwrap()
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    );
}

#[tokio::test]
async fn a_ticket_needs_a_registered_project_and_the_local_origin() {
    let fixture = Fixture::new().await;

    let (unknown, _) = fixture.ticket("nowhere", true).await;
    let (without_origin, _) = fixture.ticket("atlas", false).await;

    assert_eq!(unknown, 404);
    assert_eq!(without_origin, 403);
}

#[tokio::test]
async fn the_socket_opens_once_per_ticket_and_says_when_no_browser_is_set_up() {
    let fixture = Fixture::new().await;
    let (_, reply) = fixture.ticket("atlas", true).await;
    let ticket = reply["ticket"].as_str().unwrap();

    let mut viewer = fixture.view(ticket, true).await.unwrap();
    let again = fixture.view(ticket, true).await;

    let Some(Ok(Message::Text(first))) = viewer.next().await else {
        panic!("the socket said nothing");
    };
    let first: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(first["type"], "closed");
    assert!(
        first["reason"]
            .as_str()
            .unwrap()
            .contains("Install the pinned browser in Setup")
    );
    assert!(again.unwrap_err().contains("403"), "a ticket works once");
}

#[tokio::test]
async fn the_socket_refuses_no_ticket_and_another_origin() {
    let fixture = Fixture::new().await;
    let (_, reply) = fixture.ticket("atlas", true).await;
    let ticket = reply["ticket"].as_str().unwrap();

    let without_ticket = fixture.view("", true).await;
    let without_origin = fixture.view(ticket, false).await;

    assert!(without_ticket.unwrap_err().contains("403"));
    assert!(without_origin.unwrap_err().contains("403"));
}

#[tokio::test]
async fn the_owner_socket_reaches_the_sandboxed_browser_and_drains_on_quiet_stop() {
    let fixture = Fixture::with_browser(true).await;
    let (_, reply) = fixture.ticket("atlas", true).await;
    let mut viewer = fixture
        .view(reply["ticket"].as_str().unwrap(), true)
        .await
        .unwrap();

    let message = tokio::time::timeout(std::time::Duration::from_secs(25), viewer.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let Message::Text(first) = message else {
        panic!("the browser socket sent {message:?}");
    };
    let first: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(first["type"], "ready", "{first}");
    let (cdp, _lease) = fixture
        .application
        .sites
        .chromium()
        .lease("atlas")
        .await
        .unwrap();

    let response = fixture
        .client
        .post(format!("{}/v2/engine/stop-if-quiet", fixture.origin()))
        .header("X-Goblins-Token", OWNER_TOKEN)
        .header("Origin", fixture.origin())
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    let closed = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        fixture.application.engine_stop.drain().await;
        while let Some(Ok(message)) = viewer.next().await {
            if let Message::Text(text) = message {
                let notice: Value = serde_json::from_str(&text).unwrap();
                if notice["type"] == "closed" {
                    return notice;
                }
            }
        }
        panic!("the browser socket ended without a close notice");
    })
    .await
    .unwrap();

    assert_eq!(closed["reason"], "engine_stopping");
    assert!(cdp.is_closed());
}

#[tokio::test]
async fn the_internal_relay_rejects_a_standalone_launch_even_with_an_environment_program() {
    for launch in ["", r#"{"program":"/usr/bin/true","arguments":[]}"#] {
        let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_goblinsd"));
        command
            .arg("internal-browser-relay")
            .env_clear()
            .kill_on_drop(true);
        if !launch.is_empty() {
            command.env("GOBLINS_BROWSER_RELAY", launch);
        }

        let output = tokio::time::timeout(std::time::Duration::from_secs(10), command.output())
            .await
            .unwrap()
            .unwrap();

        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap().trim(),
            "Error: the browser relay requires its sandbox"
        );
    }
}
