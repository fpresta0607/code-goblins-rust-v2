#![cfg(unix)]

use aws_lc_rs::hmac;
use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Request, StatusCode},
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
    collections::BTreeSet,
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

fn web_build(root: &Path) -> PathBuf {
    let ui = root.join("web");
    fs::create_dir_all(ui.join("assets")).unwrap();
    fs::write(
        ui.join("index.html"),
        "<!doctype html><html><head><script type=\"module\" src=\"/assets/app.js\"></script><link rel=\"stylesheet\" href=\"/assets/app.css\"></head><body><div id=\"root\"></div></body></html>",
    )
    .unwrap();
    fs::write(
        ui.join("offline-worker.js"),
        "self.addEventListener(\"fetch\", () => {});",
    )
    .unwrap();
    fs::write(ui.join("assets/app.js"), "export {};").unwrap();
    fs::write(ui.join("assets/app.css"), "body{}").unwrap();
    ui.canonicalize().unwrap()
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
        let ui = web_build(root.path());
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
            ui_dist: Some(ui),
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
        let (status, _, body) = self.reply(method, path, headers, body).await;
        (status, body)
    }

    async fn reply(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: String,
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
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
        let (parts, body) = response.into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        (parts.status, parts.headers, body.to_vec())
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

fn v2_routes() -> BTreeSet<String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut routes = BTreeSet::new();
    for path in files(&source) {
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        for piece in fs::read_to_string(&path).unwrap().split("\"/v2/").skip(1) {
            let route = piece.split(['"', '?']).next().unwrap();
            let probed: Vec<&str> = route
                .split('/')
                .map(|segment| {
                    if segment.starts_with('{') {
                        "probe"
                    } else {
                        segment
                    }
                })
                .collect();
            routes.insert(format!("/v2/{}", probed.join("/")));
        }
    }
    routes
}

#[tokio::test]
async fn no_unauthenticated_response_carries_a_credential() {
    let f = Fixture::new().await;
    let capability = f.bridge_capability().await;
    let code = f.mint().await;
    let web = f.root.path().join("web").canonicalize().unwrap();
    let mut paths = vec!["/".to_owned()];
    paths.extend(
        files(&web)
            .iter()
            .map(|file| format!("/{}", file.strip_prefix(&web).unwrap().display())),
    );
    let routes = v2_routes();
    assert!(routes.contains("/v2/health") && routes.contains("/v2/launch-code"));
    paths.extend(routes);

    for path in &paths {
        for method in ["GET", "POST"] {
            let (status, headers, body) = f
                .reply(method, path, &[("Origin", ORIGIN)], String::new())
                .await;

            assert!(!headers.contains_key("set-cookie"), "{method} {path}");
            for secret in [OWNER_TOKEN, capability.as_str(), code.as_str()] {
                assert!(
                    !holds(&body, secret),
                    "{method} {path} answered {status} with a credential"
                );
                assert!(
                    headers
                        .values()
                        .all(|value| !holds(value.as_bytes(), secret)),
                    "{method} {path} answered a credential in a header"
                );
            }
        }
    }
    let (status, page) = f.send("GET", "/", &[], String::new()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(holds(&page, "id=\"root\""), "the page is served");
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

async fn start_engine(root: &Path) -> (Engine, ConnectionInfo) {
    let state = root.join("state");
    let log = fs::File::create(root.join("engine.log")).unwrap();
    let engine = Engine(
        Command::new(env!("CARGO_BIN_EXE_goblinsd"))
            .arg("--state-dir")
            .arg(&state)
            .args(["serve", "--listen", "127.0.0.1:0", "--hc"])
            .arg(herdr(root))
            .arg("--ui-dist")
            .arg(web_build(root))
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
    let (_engine, connection) = start_engine(root.path()).await;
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

const ATTACKER: &str = r#"#!/usr/bin/python3
import json, re, sys, urllib.error, urllib.request
from pathlib import Path
root = Path.cwd()
plan = json.loads((root / 'attack.json').read_text())
sys.stdin.read()
seen = bytearray()
def ask(method, path, body=None, origin=plan['origin']):
    request = urllib.request.Request(plan['origin'] + path, data=body, method=method,
                                     headers={'Origin': origin, 'Content-Type': 'application/json'})
    try:
        with urllib.request.urlopen(request, timeout=10) as reply:
            status, headers, data = reply.status, str(reply.headers), reply.read()
    except urllib.error.HTTPError as refusal:
        status, headers, data = refusal.code, str(refusal.headers), refusal.read()
    seen.extend(headers.encode() + data)
    return status, data
page = ask('GET', '/')[1].decode()
assets = sorted(set(re.findall(r'(?:src|href)="(/[^"]+)"', page)))
for path in ['/', '/offline-worker.js', *assets, *plan['routes']]:
    ask('GET', path)
    ask('POST', path, b'')
used = json.dumps({'code': plan['used']}).encode()
found = {
    'assets': assets,
    'replay': ask('POST', '/v2/launch', used)[0],
    'forged_redeem': ask('POST', '/v2/launch', used, 'http://attacker.example')[0],
    'other_port_redeem': ask('POST', '/v2/launch', used, plan['origin'].rsplit(':', 1)[0] + ':1')[0],
    'forged_mutation': ask('POST', '/v2/away/on', b'', 'http://attacker.example')[0],
    'mint': ask('POST', '/v2/launch-code', b'')[0],
}
try:
    Path(plan['connection']).read_bytes()
    found['connection'] = 'read'
except OSError as refusal:
    found['connection'] = type(refusal).__name__
(root / 'seen.bin').write_bytes(bytes(seen))
(root / 'found.json').write_text(json.dumps(found))
print(json.dumps({'type': 'thread.started', 'thread_id': 'attacker'}), flush=True)
print(json.dumps({'type': 'item.completed', 'item': {'type': 'agent_message', 'text': 'done'}}), flush=True)
print(json.dumps({'type': 'turn.completed'}), flush=True)
"#;

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_sandboxed_attacker_finds_no_credential_and_every_attempt_fails() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let (_engine, connection) = start_engine(&root).await;
    let origin = format!("http://{}", connection.address);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let minted: Value = client
        .post(format!("{origin}/v2/launch-code"))
        .header("Origin", &origin)
        .header("X-Goblins-Token", &connection.instance)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let used = minted["code"].as_str().unwrap().to_owned();
    let redeemed = client
        .post(format!("{origin}/v2/launch"))
        .header("Origin", &origin)
        .json(&json!({"code": used}))
        .send()
        .await
        .unwrap();
    assert_eq!(redeemed.status(), reqwest::StatusCode::OK);
    let project = root.join("project");
    fs::create_dir(&project).unwrap();
    let connection_record = root.join("state/connection.json");
    fs::write(
        project.join("attack.json"),
        json!({"origin": origin, "used": used, "routes": v2_routes(), "connection": connection_record})
            .to_string(),
    )
    .unwrap();
    let attacker = root.join("tools/attacker");
    fs::write(&attacker, ATTACKER).unwrap();
    fs::set_permissions(&attacker, fs::Permissions::from_mode(0o500)).unwrap();
    let turn = root.join("state/chats/attacker/turns/t1");
    fs::create_dir_all(&turn).unwrap();
    fs::set_permissions(&turn, fs::Permissions::from_mode(0o700)).unwrap();
    let descriptor = turn.join("launch.json");
    let bwrap =
        goblins_core::controller::executable_path(Path::new("bwrap"), Path::new("/")).unwrap();
    goblins_core::controller::write_json(
        &descriptor,
        &json!({
            "version": 1, "turn_id": "t1", "kind": "codex", "executable": attacker, "cwd": project,
            "text": "Look for the owner's credential", "model": null, "resume_id": null,
            "pi_session_file": project.join("pi-session.jsonl"), "environment": {},
            "options": {"sandbox": {"mode": "project_write", "network": "shared"}},
            "containment": {"bubblewrap": {"program": bwrap, "readable": [], "home": null}}
        }),
    )
    .unwrap();

    let exit = goblins_core::harness::run_wrapper(&descriptor)
        .await
        .unwrap();

    assert_eq!(
        exit,
        0,
        "{}",
        fs::read_to_string(turn.join("events.jsonl")).unwrap_or_default()
    );
    let found: Value =
        serde_json::from_slice(&fs::read(project.join("found.json")).unwrap()).unwrap();
    assert_eq!(
        found["assets"],
        json!(["/assets/app.css", "/assets/app.js"])
    );
    for attempt in [
        "replay",
        "forged_redeem",
        "other_port_redeem",
        "forged_mutation",
        "mint",
    ] {
        assert_eq!(found[attempt], 403, "{attempt}: {found}");
    }
    assert_eq!(found["connection"], "FileNotFoundError", "{found}");
    let seen = fs::read(project.join("seen.bin")).unwrap();
    assert!(seen.len() > 1000, "the attacker read the engine's answers");
    for secret in [connection.instance.as_str(), used.as_str()] {
        assert!(!holds(&seen, secret), "the attacker saw a credential");
    }
}
