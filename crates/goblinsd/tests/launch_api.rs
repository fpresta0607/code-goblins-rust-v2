#![cfg(unix)]

use aws_lc_rs::hmac;
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    bridge::BridgeScope, resources::ResourcePolicy, session::SessionService,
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
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tower::ServiceExt;

const PEER: &str = include_str!("../../goblins-core/tests/fixtures/fake_herdr.py");
const ADDRESS: &str = "127.0.0.1:32127";
const ORIGIN: &str = "http://127.0.0.1:32127";
const OWNER_TOKEN: &str = "launch-owner-token";

fn herdr(root: &Path) -> PathBuf {
    let tools = root.join("tools");
    fs::create_dir_all(&tools).unwrap();
    let hc = tools.join("hc");
    fs::write(&hc, PEER.replace("\r\n", "\n")).unwrap();
    fs::set_permissions(&hc, fs::Permissions::from_mode(0o700)).unwrap();
    hc
}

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

fn json_of(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap_or(Value::Null)
}

fn is_launch_code(code: &str) -> bool {
    code.len() == 64 && code.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes
        .windows(text.len())
        .any(|window| window == text.as_bytes())
}

fn owner_routes() -> [(&'static str, String); 5] {
    [
        ("/v2/launch-code", String::new()),
        ("/v2/away/on", String::new()),
        (
            "/v2/projects/project/rules/decisions",
            json!({"sha256": "0".repeat(64)}).to_string(),
        ),
        (
            "/v2/chats/chat/turns/turn/permissions/request",
            json!({"option_id": "allow"}).to_string(),
        ),
        (
            "/v2/projects/project/questions/question/answer",
            json!({"kind": "choice", "index": 0}).to_string(),
        ),
    ]
}

struct Fixture {
    root: TempDir,
    application: Arc<Application>,
    app: Router,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let hc = herdr(root.path());
        fs::create_dir(root.path().join("project")).unwrap();
        let service = SessionService::open(
            &root.path().join("state"),
            &hc,
            "goblins-launch-test",
            policy(),
        )
        .await
        .unwrap();
        let application = Application::open(
            service.clone(),
            std::env::current_exe().unwrap(),
            ORIGIN.into(),
        )
        .await
        .unwrap();
        let app = router(Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows: WorkflowService::open(service).await.unwrap(),
            connection: ConnectionInfo {
                protocol_version: 1,
                address: ADDRESS.parse().unwrap(),
                instance: OWNER_TOKEN.into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        Self {
            root,
            application,
            app,
        }
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: String,
    ) -> (StatusCode, Vec<u8>) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", ADDRESS)
            .header("Content-Type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let response = self
            .app
            .clone()
            .oneshot(request.body(Body::from(body)).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, body.to_vec())
    }

    async fn owner(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, reply) = self
            .send(
                method,
                path,
                &[("Origin", ORIGIN), ("X-Goblins-Token", OWNER_TOKEN)],
                body.to_string(),
            )
            .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "{method} {path}: {}",
            json_of(&reply)
        );
        json_of(&reply)
    }

    async fn mint(&self) -> String {
        let minted = self.owner("POST", "/v2/launch-code", Value::Null).await;
        minted["code"].as_str().unwrap().to_owned()
    }

    async fn redeem(&self, code: &str) -> (StatusCode, Vec<u8>) {
        self.send(
            "POST",
            "/v2/launch",
            &[("Origin", ORIGIN)],
            json!({"code": code}).to_string(),
        )
        .await
    }

    async fn bridge_capability(&self) -> String {
        let cwd = self.root.path().join("project");
        self.owner(
            "POST",
            "/v2/projects",
            json!({"id": "project", "name": "Project", "cwd": cwd}),
        )
        .await;
        let descriptor = self
            .application
            .bridge
            .prepare(BridgeScope {
                chat_id: "chat".into(),
                project_id: "project".into(),
                server_ids: Default::default(),
                browser_ids: Default::default(),
                read_only: false,
            })
            .await
            .unwrap();
        let descriptor: Value = serde_json::from_slice(&fs::read(descriptor).unwrap()).unwrap();
        descriptor["capability_token"].as_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn a_launch_code_opens_home_once_and_is_then_refused() {
    let f = Fixture::new().await;
    let code = f.mint().await;

    let (first, opened) = f.redeem(&code).await;
    let (second, refused) = f.redeem(&code).await;

    assert!(is_launch_code(&code), "{code}");
    assert_eq!(first, StatusCode::OK);
    assert_eq!(json_of(&opened), json!({"token": OWNER_TOKEN}));
    assert_eq!(second, StatusCode::FORBIDDEN);
    assert!(!holds(&refused, OWNER_TOKEN));
}

#[tokio::test]
async fn minting_a_launch_code_needs_the_owner_token() {
    let f = Fixture::new().await;
    for token in [None, Some(""), Some("stale-owner-token")] {
        let mut headers = vec![("Origin", ORIGIN)];
        headers.extend(token.map(|token| ("X-Goblins-Token", token)));

        let (status, reply) = f
            .send("POST", "/v2/launch-code", &headers, String::new())
            .await;

        assert_eq!(status, StatusCode::FORBIDDEN, "{token:?}");
        assert_eq!(json_of(&reply).get("code"), None, "{token:?}");
    }
}

#[tokio::test]
async fn a_bridge_capability_reaches_no_owner_route() {
    let f = Fixture::new().await;
    let capability = f.bridge_capability().await;
    let bearer = format!("Bearer {capability}");

    for (path, body) in owner_routes() {
        for credential in [
            ("X-Goblins-Token", capability.as_str()),
            ("Authorization", bearer.as_str()),
        ] {
            let (status, reply) = f
                .send(
                    "POST",
                    path,
                    &[("Origin", ORIGIN), credential],
                    body.clone(),
                )
                .await;

            assert_eq!(
                status,
                StatusCode::FORBIDDEN,
                "{path} with {}",
                credential.0
            );
            assert_eq!(json_of(&reply).get("code"), None, "{path}");
        }
    }
    let away = f.owner("GET", "/v2/away", Value::Null).await;
    assert_eq!(away["switch"], json!({"state": "off"}));
}

#[tokio::test]
async fn a_forged_or_other_port_origin_can_neither_redeem_nor_mutate() {
    let f = Fixture::new().await;
    f.bridge_capability().await;
    let code = f.mint().await;
    let body = json!({"code": code}).to_string();
    let other_port = "http://127.0.0.1:32128";

    for origin in [
        Some("http://attacker.example"),
        Some(other_port),
        Some("http://localhost:32127"),
        Some("https://127.0.0.1:32127"),
        Some("null"),
        None,
    ] {
        let forged: Vec<_> = origin
            .map(|origin| ("Origin", origin))
            .into_iter()
            .collect();
        let (redeemed, reply) = f.send("POST", "/v2/launch", &forged, body.clone()).await;
        assert_eq!(redeemed, StatusCode::FORBIDDEN, "{origin:?}");
        assert!(!holds(&reply, OWNER_TOKEN), "{origin:?}");
        for (path, owner_body) in owner_routes() {
            let mut headers = forged.clone();
            headers.push(("X-Goblins-Token", OWNER_TOKEN));

            let (status, _) = f.send("POST", path, &headers, owner_body).await;

            assert_eq!(status, StatusCode::FORBIDDEN, "{origin:?} {path}");
        }
    }
    let away = f.owner("GET", "/v2/away", Value::Null).await;
    assert_eq!(away["switch"], json!({"state": "off"}));
    let (status, opened) = f.redeem(&code).await;
    assert_eq!(status, StatusCode::OK, "a refused attempt spent the code");
    assert_eq!(json_of(&opened)["token"], OWNER_TOKEN);
}

#[tokio::test]
async fn refusals_for_wrong_and_used_codes_are_identical() {
    let f = Fixture::new().await;
    let used = f.mint().await;
    assert_eq!(f.redeem(&used).await.0, StatusCode::OK);
    let unknown = "0123456789abcdef".repeat(4);

    let refusals = [
        f.redeem(&used).await,
        f.redeem(&unknown).await,
        f.redeem(&used.to_uppercase()).await,
        f.redeem("").await,
    ];

    assert_eq!(refusals[0].0, StatusCode::FORBIDDEN);
    for refusal in &refusals {
        assert_eq!(refusal, &refusals[0]);
    }
}

#[tokio::test]
async fn an_oversized_launch_request_is_refused_and_spends_nothing() {
    let f = Fixture::new().await;
    let code = f.mint().await;
    let padded = format!("{{\"code\":\"{code}\"{}}}", " ".repeat(4096));

    let (status, _) = f
        .send("POST", "/v2/launch", &[("Origin", ORIGIN)], padded)
        .await;

    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(f.redeem(&code).await.0, StatusCode::OK);
}

#[tokio::test]
async fn the_engine_signs_a_well_formed_nonce_with_its_token() {
    let f = Fixture::new().await;
    let nonce = "0123456789abcdef".repeat(4);
    let key = hmac::Key::new(hmac::HMAC_SHA256, OWNER_TOKEN.as_bytes());
    let expected = hex::encode(hmac::sign(
        &key,
        format!("goblins-engine-proof:{nonce}").as_bytes(),
    ));

    let (status, proof) = f
        .send(
            "POST",
            "/v2/engine-proof",
            &[("Origin", ORIGIN)],
            json!({"nonce": nonce}).to_string(),
        )
        .await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(json_of(&proof), json!({"proof": expected}));
    assert!(!holds(&proof, OWNER_TOKEN));
    for refused in [
        String::new(),
        nonce[1..].to_owned(),
        format!("{nonce}0"),
        nonce.to_uppercase(),
        nonce.replace('a', "g"),
    ] {
        let (status, _) = f
            .send(
                "POST",
                "/v2/engine-proof",
                &[("Origin", ORIGIN)],
                json!({"nonce": refused}).to_string(),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    }
    let (status, _) = f
        .send(
            "POST",
            "/v2/engine-proof",
            &[("Origin", "http://127.0.0.1:32128")],
            json!({"nonce": nonce}).to_string(),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

struct Engine(Child);

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn start_engine(state: &Path, hc: &Path, log: &Path) -> (Engine, ConnectionInfo) {
    let log = fs::File::create(log).unwrap();
    let engine = Engine(
        Command::new(env!("CARGO_BIN_EXE_goblinsd"))
            .arg("--state-dir")
            .arg(state)
            .args(["serve", "--listen", "127.0.0.1:0", "--hc"])
            .arg(hc)
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap(),
    );
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if let Ok(bytes) = fs::read(state.join("connection.json"))
            && let Ok(connection) = serde_json::from_slice::<ConnectionInfo>(&bytes)
            && connection.pid == engine.0.id()
            && client
                .get(format!("http://{}/v2/health", connection.address))
                .send()
                .await
                .is_ok_and(|reply| reply.status().is_success())
        {
            return (engine, connection);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the engine did not start");
}

fn files(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .unwrap()
        .flat_map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files(&path)
            } else if path.is_file() {
                vec![path]
            } else {
                vec![]
            }
        })
        .collect()
}

#[tokio::test]
async fn open_hands_codes_out_only_in_the_address_fragment_and_nothing_logs_them() {
    let root = tempfile::tempdir().unwrap();
    let state = root.path().join("state");
    let log = root.path().join("engine.log");
    let (_engine, connection) = start_engine(&state, &herdr(root.path()), &log).await;
    let openers = root.path().join("openers");
    fs::create_dir(&openers).unwrap();
    let opened = root.path().join("opened.txt");
    for name in ["xdg-open", "open"] {
        let opener = openers.join(name);
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\n",
            opened.display()
        );
        fs::write(&opener, script).unwrap();
        fs::set_permissions(&opener, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let cli = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_goblinsd"));
        command.arg("--state-dir").arg(&state).arg("open");
        command
    };
    let home = format!("http://{}/#launch=", connection.address);

    let printed = cli().arg("--print").output().unwrap();
    let handed = cli().env("PATH", &openers).output().unwrap();

    for output in [&printed, &handed] {
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
    }
    assert!(handed.stdout.is_empty());
    let printed = String::from_utf8(printed.stdout).unwrap();
    let opened = fs::read_to_string(&opened).unwrap();
    let codes: Vec<&str> = [printed.as_str(), opened.as_str()]
        .into_iter()
        .map(|line| {
            line.strip_prefix(home.as_str())
                .and_then(|rest| rest.strip_suffix('\n'))
                .unwrap_or_else(|| panic!("{line:?} is not {home}<code>"))
        })
        .collect();
    assert!(codes.iter().all(|code| is_launch_code(code)), "{codes:?}");
    assert_ne!(codes[0], codes[1]);
    let origin = format!("http://{}", connection.address);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for code in &codes {
        let reply = client
            .post(format!("{origin}/v2/launch"))
            .header("Origin", &origin)
            .json(&json!({"code": code}))
            .send()
            .await
            .unwrap();
        assert_eq!(reply.status(), reqwest::StatusCode::OK);
        let reply: Value = reply.json().await.unwrap();
        assert_eq!(reply["token"], connection.instance.as_str());
    }
    for path in files(&state).into_iter().chain([log]) {
        let bytes = fs::read(&path).unwrap();
        for code in &codes {
            assert!(
                !holds(&bytes, code),
                "{} holds a launch code",
                path.display()
            );
        }
    }
}
