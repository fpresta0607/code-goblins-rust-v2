#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, HeaderName, HeaderValue, Request, StatusCode},
};
use goblins_core::{
    phone::{DEFAULT_PORT, PhoneSettings},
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
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{Arc, OnceLock, atomic::AtomicBool},
};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

const OWNER_ADDRESS: &str = "127.0.0.1:32131";
const OWNER_ORIGIN: &str = "http://127.0.0.1:32131";
const PHONE_HOST: &str = "box.example.ts.net";
const PHONE_ORIGIN: &str = "https://box.example.ts.net";

const PEER: &str = r#"#!/usr/bin/python3
import json, os, struct, sys
from pathlib import Path
root = Path(os.environ['XDG_STATE_HOME']).parent.parent
methods = ['hello', 'server.status', 'terminal.run', 'terminal.get', 'terminal.list', 'terminal.read', 'terminal.send',
           'terminal.keys', 'terminal.interrupt', 'terminal.kill', 'events.subscribe', 'terminal.attach']
out = sys.stdout.buffer
def send(value):
    out.write((json.dumps(value) + '\n').encode()); out.flush()
def exact(size):
    data = b''
    while len(data) < size:
        chunk = sys.stdin.buffer.read(size - len(data))
        if not chunk:
            return None
        data += chunk
    return data
def frame(channel, kind, payload):
    out.write(struct.pack('<IBI', channel, kind, len(payload)) + payload); out.flush()
def attach():
    header = exact(9)
    if header is None:
        return
    _, _, size = struct.unpack('<IBI', header)
    request = json.loads(exact(size))
    address = request['params']['terminal']
    frame(0, 0, json.dumps({'jsonrpc': '2.0', 'id': request['id'], 'result': {
        'channel': 7, 'terminal': {'address': address, 'cols': 80, 'rows': 24},
        'size_control': False, 'automatic_input': False, 'resize_notifications': False}}).encode())
    frame(7, 0, b'fixture$ ')
    while True:
        header = exact(9)
        if header is None:
            return
        _, kind, size = struct.unpack('<IBI', header)
        exact(size)
        if kind == 2:
            frame(7, 2, b'')
            return
def answer(request):
    params, method = request.get('params', {}), request['method']
    runtime = root / 'runtime.json'
    state = json.loads(runtime.read_text())
    error = None
    if method == 'hello':
        result = {'generation': 1, 'version': '0.1.23', 'core': {'id': 'phone-core', 'name': 'fixture'},
                  'framed': False, 'methods': methods, 'features': []}
    elif method == 'terminal.run':
        result = {'address': 't' + str(len(state['terminals']) + 1), 'name': params['name'], 'state': 'live',
                  'argv': params['argv'], 'cwd': params['cwd'], 'labels': params['labels'], 'pid': 1000,
                  'exit_code': None, 'reason': None, 'status': {'state': 'idle'}, 'turn': 0, 'reported': True}
        state['terminals'].append(result)
    elif method == 'terminal.list':
        wanted = params.get('labels', {})
        result = {'terminals': [t for t in state['terminals'] if (params.get('all') or t['state'] == 'live')
                                and all(t['labels'].get(k) == v for k, v in wanted.items())],
                  'hidden_finished': 0, 'machines': []}
    elif method in ('terminal.get', 'terminal.kill'):
        result = next((t for t in state['terminals'] if t['address'] == params['terminal']), None)
        if result is None:
            error = {'code': -32000, 'message': 'no terminal', 'data': {'kind': 'not_found'}}
        elif method == 'terminal.kill':
            result.update(state='finished', pid=None, reason='killed', exit_code=None, status=None)
    elif method == 'terminal.read':
        result = {'text': 'fixture output', 'complete': True, 'how': 'history'}
    else:
        result = None
        error = {'code': -32601, 'message': 'fixture method unavailable', 'data': {'kind': 'not_found'}}
    temporary = root / 'runtime.tmp'
    temporary.write_text(json.dumps(state))
    os.replace(temporary, runtime)
    response = {'jsonrpc': '2.0', 'id': request['id']}
    response['error' if error else 'result'] = error or result
    send(response)
first = sys.stdin.buffer.readline()
if not first:
    sys.exit(0)
hello = json.loads(first)
if hello.get('params', {}).get('framed'):
    send({'jsonrpc': '2.0', 'id': hello['id'], 'result': {'generation': 1, 'version': '0.1.23',
          'core': {'id': 'phone-core', 'name': 'fixture'}, 'framed': True, 'methods': methods, 'features': []}})
    attach()
    sys.exit(0)
answer(hello)
for line in sys.stdin.buffer:
    answer(json.loads(line))
"#;

fn peer_executable() -> PathBuf {
    static PEER_DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = PEER_DIRECTORY.get_or_init(|| {
        let directory = tempfile::Builder::new()
            .prefix("goblins-phone-peer-")
            .tempdir()
            .unwrap();
        let executable = directory.path().join("hc-fixture");
        fs::write(&executable, PEER).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();
        directory
    });
    directory.path().join("hc-fixture")
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn owner_token() -> String {
    format!("owner-{}", uuid::Uuid::new_v4().simple())
}

struct Fixture {
    root: TempDir,
    service: Arc<SessionService>,
    application: Arc<Application>,
    control: Control,
    owner: Router,
    token: String,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("runtime.json"), br#"{"terminals":[]}"#).unwrap();
        fs::create_dir(root.path().join("project")).unwrap();
        Self::open(root).await
    }

    async fn open(root: TempDir) -> Self {
        let service = SessionService::open(
            &root.path().join("state"),
            &peer_executable(),
            "goblins-phone-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(64 * 1024 * 1024),
                cpu_slot_budget: Some(4),
                max_concurrent_jobs: 4,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
        )
        .await
        .unwrap();
        let application = Application::open(
            service.clone(),
            std::env::current_exe().unwrap(),
            OWNER_ORIGIN.into(),
        )
        .await
        .unwrap();
        let token = owner_token();
        let control = Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows: WorkflowService::open(service.clone()).await.unwrap(),
            connection: ConnectionInfo {
                protocol_version: 1,
                address: OWNER_ADDRESS.parse().unwrap(),
                instance: token.clone(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        };
        application.phone.start(&control, None).await.unwrap();
        Self {
            root,
            service,
            application,
            owner: router(control.clone()),
            control,
            token,
        }
    }

    async fn restart(self) -> Self {
        let Self {
            root,
            service,
            application,
            control,
            owner,
            ..
        } = self;
        application.phone.stop().await;
        drop((owner, control, application, service));
        Self::open(root).await
    }

    async fn owner(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", OWNER_ADDRESS)
            .header("Origin", OWNER_ORIGIN)
            .header("X-Goblins-Token", &self.token)
            .header("Content-Type", "application/json")
            .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
            .unwrap();
        let response = self.owner.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({})),
        )
    }

    async fn set_up_phone(&self) -> u16 {
        let port = free_port();
        let (status, reply) = self
            .owner(
                "POST",
                "/v2/phone/setup",
                Some(json!({"origin": PHONE_ORIGIN, "port": port})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        port
    }

    async fn phone(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", PHONE_HOST)
            .header("Content-Type", "application/json")
            .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
            .unwrap();
        if method != "GET" && method != "HEAD" {
            request
                .headers_mut()
                .insert("origin", HeaderValue::from_static(PHONE_ORIGIN));
        }
        for (name, value) in headers {
            request.headers_mut().insert(
                HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        let response = goblinsd::phone::router(self.control.clone())
            .oneshot(request)
            .await
            .unwrap();
        let (parts, body) = response.into_parts();
        let body = body.collect().await.unwrap().to_bytes().to_vec();
        (parts.status, parts.headers, body)
    }
}

async fn over_tcp(port: u16, host: &str, path: &str) -> String {
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    stream
        .write_all(
            format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await.unwrap();
    reply
}

fn status_line(reply: &str) -> &str {
    reply.lines().next().unwrap_or_default()
}

fn is_refusal(status: StatusCode, body: &[u8]) -> bool {
    let reply: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    matches!(
        status,
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
    ) && reply.as_object().is_some_and(|fields| {
        fields.len() == 1 && fields.get("error").is_some_and(Value::is_string)
    })
}

#[tokio::test]
async fn the_phone_listener_starts_from_saved_settings_after_a_restart() {
    let f = Fixture::new().await;
    let (_, before) = f.owner("GET", "/v2/phone", None).await;
    let port = f.set_up_phone().await;
    let (_, set_up) = f.owner("GET", "/v2/phone", None).await;
    let served = over_tcp(port, PHONE_HOST, "/v2/health").await;

    let f = f.restart().await;
    let (_, after) = f.owner("GET", "/v2/phone", None).await;
    let served_again = over_tcp(port, PHONE_HOST, "/v2/health").await;
    let wrong_host = over_tcp(port, &format!("127.0.0.1:{port}"), "/v2/health").await;

    assert_eq!(
        before["listener"],
        json!({"port": DEFAULT_PORT, "origin": null, "running": false})
    );
    let listening = json!({"port": port, "origin": PHONE_ORIGIN, "running": true});
    assert_eq!(set_up["listener"], listening);
    assert_eq!(after["listener"], listening);
    assert_eq!(status_line(&served), "HTTP/1.1 200 OK", "{served}");
    assert_eq!(
        status_line(&served_again),
        "HTTP/1.1 200 OK",
        "{served_again}"
    );
    assert_eq!(status_line(&wrong_host), "HTTP/1.1 403 Forbidden");
    f.application.phone.stop().await;
}

#[tokio::test]
async fn setup_refuses_a_non_https_origin_or_a_non_loopback_address() {
    let f = Fixture::new().await;
    let port = free_port();
    let refused_origins = [
        "http://box.example.ts.net",
        "https://box.example.ts.net/phone",
        "https://owner@box.example.ts.net",
        "https://box.example.ts.net/?pair",
        "https://box.example.ts.net/#pair",
        "box.example.ts.net",
        "",
    ];
    let mut refusals = Vec::new();
    for origin in refused_origins {
        refusals.push(
            f.owner(
                "POST",
                "/v2/phone/setup",
                Some(json!({"origin": origin, "port": port})),
            )
            .await,
        );
    }
    for port in [0, 80, 1023] {
        refusals.push(
            f.owner(
                "POST",
                "/v2/phone/setup",
                Some(json!({"origin": PHONE_ORIGIN, "port": port})),
            )
            .await,
        );
    }
    let (_, untouched) = f.owner("GET", "/v2/phone", None).await;
    let non_loopback = ["0.0.0.0:47100", "192.0.2.7:47100", "[::]:47100"]
        .map(|address| PhoneSettings::at(address.parse().unwrap(), PHONE_ORIGIN).is_err());
    let loopback = ["127.0.0.1:47100", "[::1]:47100"]
        .map(|address| PhoneSettings::at(address.parse().unwrap(), PHONE_ORIGIN).is_ok());
    let flagged = PhoneSettings::at(
        format!("127.0.0.1:{}", free_port()).parse().unwrap(),
        PHONE_ORIGIN,
    )
    .unwrap();
    f.application
        .phone
        .start(&f.control, Some(flagged.clone()))
        .await
        .unwrap();
    let (over_flags, flags_reply) = f
        .owner(
            "POST",
            "/v2/phone/setup",
            Some(json!({"origin": PHONE_ORIGIN, "port": port})),
        )
        .await;
    let (_, flagged_report) = f.owner("GET", "/v2/phone", None).await;

    for (status, reply) in &refusals {
        assert_eq!(*status, StatusCode::BAD_REQUEST, "{reply}");
        assert!(reply["error"].is_string(), "{reply}");
    }
    assert_eq!(
        untouched["listener"],
        json!({"port": DEFAULT_PORT, "origin": null, "running": false})
    );
    assert_eq!(non_loopback, [true; 3]);
    assert_eq!(loopback, [true; 2]);
    assert_eq!(over_flags, StatusCode::CONFLICT, "{flags_reply}");
    assert_eq!(
        flagged_report["listener"],
        json!({"port": flagged.address().port(), "origin": PHONE_ORIGIN, "running": true})
    );
    f.application.phone.stop().await;
}

#[tokio::test]
async fn an_unpaired_phone_reaches_only_health_pairing_and_assets() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let unknown_code = format!("{}", uuid::Uuid::new_v4().simple()).repeat(2);

    let (health, _, health_body) = f.phone("GET", "/v2/health", &[], None).await;
    let mut assets = Vec::new();
    for path in [
        "/",
        "/app.js",
        "/app.css",
        "/sw.js",
        "/manifest.webmanifest",
        "/icon.png",
    ] {
        assets.push((path, f.phone("GET", path, &[], None).await.0));
    }
    let (pairing, _, pairing_body) = f
        .phone(
            "POST",
            "/api/pair",
            &[],
            Some(json!({"code": unknown_code})),
        )
        .await;
    let mut elsewhere = Vec::new();
    for (method, path) in [
        ("GET", "/api/status"),
        ("GET", "/api/ceo"),
        ("GET", "/v2/questions"),
        ("GET", "/v2/projects"),
        ("GET", "/v2/catalog"),
        ("GET", "/v2/keys"),
        ("GET", "/v2/phone"),
        ("POST", "/v2/launch"),
        ("POST", "/v2/launch-code"),
        ("POST", "/v2/sessions"),
    ] {
        let (status, _, body) = f.phone(method, path, &[], Some(json!({}))).await;
        elsewhere.push((method, path, status, body));
    }
    let (wrong_host, _, _) = f
        .phone("GET", "/v2/health", &[("Host", "127.0.0.1")], None)
        .await;

    assert_eq!(health, StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<Value>(&health_body).unwrap()["status"],
        "ready"
    );
    for (path, status) in assets {
        assert_eq!(status, StatusCode::OK, "{path}");
    }
    assert_eq!(pairing, StatusCode::UNAUTHORIZED);
    assert!(is_refusal(pairing, &pairing_body));
    for (method, path, status, body) in elsewhere {
        assert!(
            is_refusal(status, &body),
            "{method} {path}: {status} {}",
            String::from_utf8_lossy(&body)
        );
    }
    assert_eq!(wrong_host, StatusCode::FORBIDDEN);
    f.application.phone.stop().await;
}
