#![cfg(unix)]

mod support;

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, HeaderName, HeaderValue, Request, StatusCode},
};
use goblins_core::{
    agents::{AgentConfig, Fetch, FetchFuture},
    decision_model::{GhFuture, GhReader},
    phone::{DEFAULT_PORT, PhoneSettings},
    resources::ResourcePolicy,
    secrets::StoreChoice,
    session::SessionService,
    workflow::WorkflowService,
};
use goblinsd::{
    application::Application,
    control::{ConnectionInfo, Control, router},
    phone::{OWNER_ROUTES, Reach},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, OnceLock, atomic::AtomicBool},
};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;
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
    elif method == 'events.subscribe':
        result = {'seq': 1, 'terminals': [t for t in state['terminals'] if t['address'] == params['terminal']], 'channel': None}
    elif method == 'terminal.interrupt':
        result = {'outcome': 'stopped', 'key': 'esc'}
    elif method == 'terminal.send' and params['text'] == 'lose reply':
        sys.exit(9)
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
        support::write_executable(&executable, PEER, "500");
        directory
    });
    directory.path().join("hc-fixture")
}

fn reserved_port() -> (u16, tokio::net::TcpSocket) {
    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.set_reuseaddr(true).unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    (socket.local_addr().unwrap().port(), socket)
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
    ports: std::sync::Mutex<Vec<tokio::net::TcpSocket>>,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("runtime.json"), br#"{"terminals":[]}"#).unwrap();
        fs::create_dir(root.path().join("project")).unwrap();
        Self::open(root, Vec::new(), None).await
    }

    async fn open(
        root: TempDir,
        ports: Vec<tokio::net::TcpSocket>,
        agents: Option<AgentConfig>,
    ) -> Self {
        let service = SessionService::open(
            &root.path().join("state"),
            &peer_executable(),
            "goblins-phone-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(8 * 1024 * 1024 * 1024),
                cpu_slot_budget: Some(4),
                max_concurrent_jobs: 4,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
        )
        .await
        .unwrap();
        let application = match agents {
            None => Application::open(
                service.clone(),
                std::env::current_exe().unwrap(),
                OWNER_ORIGIN.into(),
            )
            .await
            .unwrap(),
            Some(config) => Application::open_with_agents(
                service.clone(),
                PathBuf::from(env!("CARGO_BIN_EXE_goblinsd")),
                OWNER_ORIGIN.into(),
                config,
                StoreChoice::File {
                    directory: root.path().join("secrets"),
                },
            )
            .await
            .unwrap(),
        };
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
            ports: std::sync::Mutex::new(ports),
        }
    }

    fn free_port(&self) -> u16 {
        let (port, socket) = reserved_port();
        self.ports.lock().unwrap().push(socket);
        port
    }

    async fn restart(self) -> Self {
        let Self {
            root,
            service,
            application,
            control,
            owner,
            ports,
            ..
        } = self;
        application.phone.stop().await;
        drop((owner, control, application, service));
        Self::open(root, ports.into_inner().unwrap(), None).await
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
        let port = self.free_port();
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
        through(
            &goblinsd::phone::router(self.control.clone(), CancellationToken::new()),
            method,
            path,
            headers,
            body,
        )
        .await
    }

    async fn pair_phone(&self, label: &str) -> Paired {
        let (status, issued) = self
            .owner("POST", "/v2/phone/pairing", Some(json!({"label": label})))
            .await;
        assert_eq!(status, StatusCode::OK, "{issued}");
        let code = issued["pairing"]["code"].as_str().unwrap().to_owned();
        let (status, headers, body) = self
            .phone("POST", "/v2/device/pair", &[], Some(json!({"code": code})))
            .await;
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        let set_cookie = headers["set-cookie"].to_str().unwrap().to_owned();
        let reply: Value = serde_json::from_slice(&body).unwrap();
        Paired {
            id: reply["device"]["id"].as_str().unwrap().to_owned(),
            cookie: set_cookie.split(';').next().unwrap().to_owned(),
            key: reply["key"].as_str().unwrap().to_owned(),
            set_cookie,
        }
    }
}

struct Paired {
    id: String,
    cookie: String,
    key: String,
    set_cookie: String,
}

impl Paired {
    fn credential(&self) -> [(&str, &str); 2] {
        [
            ("Cookie", self.cookie.as_str()),
            ("X-Goblins-Device", self.key.as_str()),
        ]
    }
}

async fn through(
    router: &Router,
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
    if path == "/v2/projects/project/speech"
        && method == "POST"
        && request.headers()["content-type"] == "audio/wav"
    {
        *request.body_mut()=Body::from(&b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\x02\0\0\0\0\0"[..]);
    }
    let response = router.clone().oneshot(request).await.unwrap();
    let (parts, mut body) = response.into_parts();
    let is_stream = parts
        .headers
        .get("content-type")
        .is_some_and(|value| value.as_bytes().starts_with(b"text/event-stream"));
    let body = if is_stream && path == "/v2/orchestration/stream?after=0" {
        tokio::time::timeout(std::time::Duration::from_secs(5), body.frame())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .into_data()
            .unwrap()
            .to_vec()
    } else if is_stream {
        Vec::new()
    } else {
        body.collect().await.unwrap().to_bytes().to_vec()
    };
    (parts.status, parts.headers, body)
}

fn probe(pattern: &str) -> String {
    pattern
        .split('/')
        .map(|segment| {
            if segment.starts_with('{') {
                "probe"
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn json_of(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap_or(Value::Null)
}

fn is_crockford_code(code: &str) -> bool {
    code.len() == 12
        && code
            .bytes()
            .all(|b| b.is_ascii_digit() || (b.is_ascii_uppercase() && !b"ILOU".contains(&b)))
}

fn is_secret(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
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
        json!({"port": DEFAULT_PORT, "origin": null, "running": false, "problem": null})
    );
    let listening = json!({"port": port, "origin": PHONE_ORIGIN, "running": true, "problem": null});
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
    let port = f.free_port();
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
        format!("127.0.0.1:{}", f.free_port()).parse().unwrap(),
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
        json!({"port": DEFAULT_PORT, "origin": null, "running": false, "problem": null})
    );
    assert_eq!(non_loopback, [true; 3]);
    assert_eq!(loopback, [true; 2]);
    assert_eq!(over_flags, StatusCode::CONFLICT, "{flags_reply}");
    assert_eq!(
        flagged_report["listener"],
        json!({"port": flagged.address().port(), "origin": PHONE_ORIGIN, "running": true, "problem": null})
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
    let (device_pairing, _, device_pairing_body) = f
        .phone(
            "POST",
            "/v2/device/pair",
            &[],
            Some(json!({"code": unknown_code[..12].to_uppercase()})),
        )
        .await;
    let mut elsewhere = Vec::new();
    let owner_routes = OWNER_ROUTES
        .iter()
        .filter(|(_, _, reach)| matches!(reach, Reach::Phone | Reach::Denied))
        .map(|(method, path, _)| (*method, probe(path)));
    let phone_routes = [
        ("GET", "/api/status"),
        ("GET", "/api/ceo"),
        ("GET", "/v2/device"),
        ("POST", "/v2/device/forget"),
        ("GET", "/v2/unknown"),
    ]
    .map(|(method, path)| (method, path.to_owned()));
    for (method, path) in owner_routes.chain(phone_routes) {
        let (status, _, body) = f.phone(method, &path, &[], Some(json!({}))).await;
        elsewhere.push((method, path, status, body));
    }
    let mut tickets = Vec::new();
    for (method, path, _) in OWNER_ROUTES
        .iter()
        .filter(|(_, _, reach)| *reach == Reach::Ticket)
    {
        tickets.push((*method, f.phone(method, &probe(path), &[], None).await.0));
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
    assert_eq!(device_pairing, StatusCode::UNAUTHORIZED);
    assert!(is_refusal(device_pairing, &device_pairing_body));
    assert!(elsewhere.len() > 100);
    for (method, path, status, body) in elsewhere {
        assert!(
            is_refusal(status, &body),
            "{method} {path}: {status} {}",
            String::from_utf8_lossy(&body)
        );
    }
    for (method, status) in tickets {
        assert!(status.is_client_error(), "{method}: {status}");
    }
    assert_eq!(wrong_host, StatusCode::FORBIDDEN);
    f.application.phone.stop().await;
}

#[tokio::test]
async fn the_owner_routes_answer_in_the_shapes_the_phone_tile_reads() {
    let f = Fixture::new().await;
    let (refused_while_stopped, stopped_reply) = f
        .owner("POST", "/v2/phone/pairing", Some(json!({"label": "Pixel"})))
        .await;
    let port = f.set_up_phone().await;

    let (status, issued) = f
        .owner("POST", "/v2/phone/pairing", Some(json!({"label": "Pixel"})))
        .await;
    let (_, waiting) = f.owner("GET", "/v2/phone", None).await;
    let pairing = &issued["pairing"];
    let code = pairing["code"].as_str().unwrap().to_owned();
    let (paired_status, headers, paired_body) = f
        .phone(
            "POST",
            "/v2/device/pair",
            &[],
            Some(json!({"code": code.clone()})),
        )
        .await;
    let (_, seen) = f.owner("GET", "/v2/phone", None).await;
    let id = pairing["id"].as_str().unwrap();
    let (revoked_status, revoked) = f
        .owner(
            "POST",
            &format!("/v2/phone/devices/{id}/revoke"),
            Some(json!({})),
        )
        .await;
    let (missing, _) = f
        .owner("POST", "/v2/phone/devices/unknown/revoke", Some(json!({})))
        .await;

    assert_eq!(refused_while_stopped, StatusCode::CONFLICT);
    assert_eq!(stopped_reply["error"], "the phone listener is not running");
    assert_eq!(status, StatusCode::OK, "{issued}");
    let mut fields: Vec<&str> = pairing
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    fields.sort_unstable();
    assert_eq!(fields, ["address", "code", "expires_at_ms", "id", "qr_svg"]);
    assert!(is_crockford_code(&code), "{code}");
    assert_eq!(pairing["address"], format!("{PHONE_ORIGIN}/"));
    let svg = pairing["qr_svg"].as_str().unwrap();
    assert!(svg.starts_with("<?xml"), "{svg}");
    assert!(
        svg.contains("<svg xmlns=\"http://www.w3.org/2000/svg\""),
        "{svg}"
    );
    assert!(svg.trim_end().ends_with("</svg>"));
    assert!(!svg.contains(&code), "the picture is drawn, not written");
    assert_eq!(
        waiting["listener"],
        json!({"port": port, "origin": PHONE_ORIGIN, "running": true, "problem": null})
    );
    assert_eq!(waiting["push"], json!({"enabled": false}));
    let pending = &waiting["devices"][0];
    assert_eq!(pending["id"], *id);
    assert_eq!(pending["kind"], "owner_phone");
    assert_eq!(pending["status"], "pending");
    assert_eq!(pending["label"], "Pixel");
    assert_eq!(pending["expires_at_ms"], pairing["expires_at_ms"]);
    assert_eq!(pending["idle_expires_at_ms"], Value::Null);
    assert_eq!(pending["last_seen_at_ms"], Value::Null);
    assert_eq!(pending["push"], false);
    assert_eq!(paired_status, StatusCode::OK);
    let set_cookie = headers["set-cookie"].to_str().unwrap();
    assert!(
        set_cookie.starts_with("__Host-goblins-device="),
        "{set_cookie}"
    );
    for attribute in [
        "Path=/",
        "Secure",
        "HttpOnly",
        "SameSite=Strict",
        "Max-Age=2592000",
    ] {
        assert!(set_cookie.contains(attribute), "{set_cookie}");
    }
    let paired = json_of(&paired_body);
    assert!(is_secret(paired["key"].as_str().unwrap()));
    assert_eq!(paired["device"]["status"], "paired");
    let device = &seen["devices"][0];
    assert_eq!(device["status"], "paired");
    assert!(device["last_seen_at_ms"].is_i64());
    assert!(device["idle_expires_at_ms"].is_i64());
    assert_eq!(revoked_status, StatusCode::OK);
    assert_eq!(revoked["device"]["id"], *id);
    assert_eq!(revoked["device"]["status"], "revoked");
    assert_eq!(missing, StatusCode::NOT_FOUND);
    f.application.phone.stop().await;
}

#[tokio::test]
async fn the_cookie_alone_or_the_key_alone_is_refused() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    let other = f.pair_phone("Tablet").await;
    let cookie_value = phone.cookie.split_once('=').unwrap().1.to_owned();
    let key_as_cookie = format!("__Host-goblins-device={}", phone.key);
    let attempts: [(&str, Vec<(&str, &str)>); 6] = [
        ("cookie alone", vec![("Cookie", phone.cookie.as_str())]),
        ("key alone", vec![("X-Goblins-Device", phone.key.as_str())]),
        (
            "cookie with another phone's key",
            vec![
                ("Cookie", phone.cookie.as_str()),
                ("X-Goblins-Device", other.key.as_str()),
            ],
        ),
        (
            "cookie value as the key",
            vec![("X-Goblins-Device", cookie_value.as_str())],
        ),
        (
            "key sent as the cookie",
            vec![
                ("Cookie", key_as_cookie.as_str()),
                ("X-Goblins-Device", phone.key.as_str()),
            ],
        ),
        ("nothing", vec![]),
    ];

    let (both, _, body) = f
        .phone("GET", "/v2/device", &phone.credential(), None)
        .await;
    let mut refusals = Vec::new();
    for (name, headers) in &attempts {
        let (status, _, body) = f.phone("GET", "/v2/device", headers, None).await;
        refusals.push((name, status, body));
    }

    assert!(phone.set_cookie.contains("HttpOnly"));
    assert_eq!(both, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(json_of(&body)["device"]["id"], phone.id);
    for (name, status, body) in refusals {
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{name}");
        assert!(is_refusal(status, &body), "{name}");
    }
    f.application.phone.stop().await;
}

#[tokio::test]
async fn a_paired_device_never_counts_against_the_unpaired_limit() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    let listener = goblinsd::phone::router(f.control.clone(), CancellationToken::new());
    let cookie_only = [("Cookie", phone.cookie.as_str())];

    let mut unpaired = Vec::new();
    for _ in 0..59 {
        unpaired.push(through(&listener, "GET", "/v2/health", &[], None).await.0);
    }
    let mut paired = Vec::new();
    for _ in 0..100 {
        paired.push(
            through(&listener, "GET", "/v2/device", &phone.credential(), None)
                .await
                .0,
        );
        paired.push(through(&listener, "GET", "/", &cookie_only, None).await.0);
    }
    let sixtieth = through(&listener, "GET", "/v2/health", &[], None).await.0;
    let sixty_first = through(&listener, "GET", "/v2/health", &[], None).await;
    let pairing_refused = through(
        &listener,
        "POST",
        "/v2/device/pair",
        &[],
        Some(json!({"code": "0".repeat(12)})),
    )
    .await
    .0;
    let paired_after = through(&listener, "GET", "/v2/device", &phone.credential(), None)
        .await
        .0;
    let (issuing, issued) = f
        .owner(
            "POST",
            "/v2/phone/pairing",
            Some(json!({"label": "Tablet"})),
        )
        .await;

    assert!(unpaired.iter().all(|status| *status == StatusCode::OK));
    assert!(paired.iter().all(|status| *status == StatusCode::OK));
    assert_eq!(sixtieth, StatusCode::OK);
    assert_eq!(sixty_first.0, StatusCode::TOO_MANY_REQUESTS);
    assert!(json_of(&sixty_first.2)["error"].is_string());
    assert_eq!(pairing_refused, StatusCode::UNAUTHORIZED);
    assert_eq!(paired_after, StatusCode::OK);
    assert_eq!(issuing, StatusCode::OK, "{issued}");
    f.application.phone.stop().await;
}

#[tokio::test]
async fn five_wrong_codes_through_the_listener_void_the_code() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let (_, issued) = f
        .owner("POST", "/v2/phone/pairing", Some(json!({"label": "Pixel"})))
        .await;
    let code = issued["pairing"]["code"].as_str().unwrap().to_owned();
    let wrong = format!(
        "{}{}",
        &code[..code.len() - 1],
        if code.ends_with('Z') { 'Y' } else { 'Z' }
    );

    let mut refusals = Vec::new();
    for _ in 0..5 {
        refusals.push(
            f.phone(
                "POST",
                "/v2/device/pair",
                &[],
                Some(json!({"code": wrong.clone()})),
            )
            .await
            .0,
        );
    }
    let (voided, _, _) = f
        .phone("POST", "/v2/device/pair", &[], Some(json!({"code": code})))
        .await;
    let (_, listed) = f.owner("GET", "/v2/phone", None).await;
    let fresh = f.pair_phone("Pixel").await;

    assert!(
        refusals
            .iter()
            .all(|status| *status == StatusCode::UNAUTHORIZED)
    );
    assert_eq!(voided, StatusCode::UNAUTHORIZED);
    assert_eq!(listed["devices"][0]["status"], "expired");
    assert!(is_secret(&fresh.key));
    f.application.phone.stop().await;
}

fn route_call_end(text: &str) -> usize {
    let mut depth = 1;
    let mut in_text = false;
    let mut escaped = false;
    for (at, c) in text.char_indices() {
        match (in_text, escaped, c) {
            (true, true, _) => escaped = false,
            (true, false, '\\') => escaped = true,
            (true, false, '"') => in_text = false,
            (true, false, _) => {}
            (false, _, '"') => in_text = true,
            (false, _, '(') => depth += 1,
            (false, _, ')') => {
                depth -= 1;
                if depth == 0 {
                    return at;
                }
            }
            (false, _, _) => {}
        }
    }
    panic!("a .route( call is not closed")
}

fn declared_routes(prefix: &str) -> BTreeSet<(String, String)> {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut routes = BTreeSet::new();
    for entry in fs::read_dir(&source).unwrap() {
        let path = entry.unwrap().path();
        let is_rust = path.extension().is_some_and(|extension| extension == "rs");
        if !is_rust || path.file_name().is_some_and(|name| name == "phone.rs") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let mut rest = text.as_str();
        while let Some(at) = rest.find(".route(") {
            let call = &rest[at + ".route(".len()..];
            let end = route_call_end(call);
            let arguments = &call[..end];
            let registered = arguments.trim_start().strip_prefix('"');
            if let Some((route, handlers)) = registered.and_then(|literal| literal.split_once('"'))
                && route.starts_with(prefix)
            {
                let bytes = handlers.as_bytes();
                for verb in ["get", "post", "put", "delete", "patch"] {
                    let needle = format!("{verb}(");
                    for (found, _) in handlers.match_indices(&needle) {
                        let before = found.checked_sub(1).map(|index| bytes[index]);
                        if before.is_none_or(|b| !(b.is_ascii_alphanumeric() || b == b'_')) {
                            routes.insert((verb.to_uppercase(), route.to_owned()));
                        }
                    }
                }
            }
            rest = &call[end..];
        }
    }
    routes
}

#[tokio::test]
async fn every_owner_route_is_classified_for_the_phone() {
    let declared = declared_routes("/v2/");
    let classified: BTreeSet<(String, String)> = OWNER_ROUTES
        .iter()
        .map(|(method, path, _)| ((*method).to_owned(), (*path).to_owned()))
        .collect();

    let unclassified: Vec<_> = declared.difference(&classified).collect();
    let stale: Vec<_> = classified.difference(&declared).collect();

    assert!(declared.len() > 150, "{}", declared.len());
    assert_eq!(
        classified.len(),
        OWNER_ROUTES.len(),
        "a route is listed twice"
    );
    assert!(
        unclassified.is_empty(),
        "add each new owner route to OWNER_ROUTES in crates/goblinsd/src/phone.rs as reachable by a phone or denied: {unclassified:?}"
    );
    assert!(stale.is_empty(), "these entries name no route: {stale:?}");
    assert_eq!(
        goblinsd::phone::reach("DELETE", "/v2/tasks/{id}"),
        Reach::Denied
    );
    assert_eq!(
        goblinsd::phone::reach("GET", "/v2/not-a-route"),
        Reach::Denied
    );
}

#[tokio::test]
async fn the_phone_cannot_reach_keys_environment_secret_store_agents_setup_workers_or_pairing() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    let named = [
        ("GET", "/v2/mcp/servers/{id}/tools"),
        ("POST", "/v2/mcp/servers/{id}/tools/{tool}"),
        ("POST", "/v2/browser/{id}/action"),
        ("POST", "/v2/approvals/{id}/decide"),
        ("POST", "/v2/projects/{id}/context"),
        ("POST", "/v2/projects/{id}/gates"),
        ("POST", "/v2/tasks"),
        ("POST", "/v2/portfolio/plans"),
        ("POST", "/v2/workflows"),
        ("POST", "/v2/workflows/{id}/nodes/{node}/approve"),
        ("POST", "/v2/questions"),
        ("POST", "/v2/cards/{id}/decline"),
        ("POST", "/v2/cards/{id}/answer"),
        ("GET", "/v2/keys"),
        ("POST", "/v2/keys/{provider}"),
        ("POST", "/v2/keys/{provider}/remove"),
        ("POST", "/v2/keys/{provider}/agents/{agent}/remove"),
        ("POST", "/v2/environment/{name}"),
        ("POST", "/v2/environment/{name}/remove"),
        ("POST", "/v2/projects/{id}/environment/{name}"),
        ("POST", "/v2/projects/{id}/environment/{name}/remove"),
        ("POST", "/v2/secret-store"),
        ("GET", "/v2/tool-stores"),
        ("POST", "/v2/catalog"),
        ("POST", "/v2/mcp/import"),
        ("POST", "/v2/tool-stores"),
        ("POST", "/v2/tool-stores/remove"),
        ("POST", "/v2/agents/{id}/install"),
        ("POST", "/v2/agents/{id}/update"),
        ("POST", "/v2/agents/{id}/sign-in"),
        ("GET", "/v2/agents/{id}/sign-in-link"),
        ("GET", "/v2/setup"),
        ("POST", "/v2/setup/prepare"),
        ("POST", "/v2/setup/parts"),
        ("POST", "/v2/portfolio/ceo/setup"),
        ("POST", "/v2/launch-code"),
        ("POST", "/v2/launch"),
        ("POST", "/v2/phone/pairing"),
        ("POST", "/v2/phone/setup"),
        ("GET", "/v2/phone"),
        ("POST", "/v2/phone/devices/{id}/revoke"),
        ("POST", "/v2/mobile/pairing"),
        ("POST", "/v2/workers/enrollments"),
        ("POST", "/v2/workers/{id}/revoke"),
        ("POST", "/v2/tasks/{id}/cleanup"),
        ("POST", "/v2/projects/{id}/worktrees/{worktree}/remove"),
        ("POST", "/v2/projects/{id}/repository-index/clear"),
    ];
    let denied: Vec<(&str, &str)> = OWNER_ROUTES
        .iter()
        .filter(|(_, _, reach)| *reach == Reach::Denied)
        .map(|(method, path, _)| (*method, *path))
        .collect();
    let with_owner_token = [
        ("Cookie", phone.cookie.as_str()),
        ("X-Goblins-Device", phone.key.as_str()),
        ("X-Goblins-Token", f.token.as_str()),
    ];

    let mut attempts = Vec::new();
    for (method, path) in &denied {
        let (status, _, body) = f
            .phone(method, &probe(path), &phone.credential(), Some(json!({})))
            .await;
        let (with_token, _, _) = f
            .phone(method, &probe(path), &with_owner_token, Some(json!({})))
            .await;
        attempts.push((method, path, status, body, with_token));
    }
    let (allowed, _, _) = f
        .phone("GET", "/v2/questions", &phone.credential(), None)
        .await;
    let (sees_cards, _, cards) = f.phone("GET", "/v2/cards", &phone.credential(), None).await;
    let (_, listed) = f.owner("GET", "/v2/phone", None).await;

    for (method, path) in named {
        assert!(
            denied.contains(&(method, path)),
            "{method} {path} is not denied"
        );
    }
    for (method, path, status, body, with_token) in attempts {
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
        assert!(is_refusal(status, &body), "{method} {path}");
        assert_eq!(with_token, StatusCode::FORBIDDEN, "{method} {path}");
    }
    assert_eq!(allowed, StatusCode::OK);
    assert_eq!(sees_cards, StatusCode::OK);
    assert_eq!(json_of(&cards), json!({"cards": []}));
    assert_eq!(listed["devices"].as_array().unwrap().len(), 1);
    f.application.phone.stop().await;
}

#[tokio::test]
async fn a_phone_reads_the_git_tile_but_only_the_desktop_refreshes_it() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;

    let (pulls, _, pulls_body) = f
        .phone("GET", "/v2/git/pull-requests", &phone.credential(), None)
        .await;
    let (issues, _, _) = f
        .phone("GET", "/v2/git/issues", &phone.credential(), None)
        .await;
    let (refresh, _, refresh_body) = f
        .phone(
            "POST",
            "/v2/git/refresh",
            &phone.credential(),
            Some(json!({})),
        )
        .await;
    let (owner_refresh, listing) = f.owner("POST", "/v2/git/refresh", Some(json!({}))).await;

    assert_eq!(pulls, StatusCode::OK);
    assert_eq!(json_of(&pulls_body)["pull_requests"], json!([]));
    assert_eq!(issues, StatusCode::OK);
    assert_eq!(refresh, StatusCode::FORBIDDEN);
    assert!(is_refusal(refresh, &refresh_body));
    assert_eq!(owner_refresh, StatusCode::OK, "{listing}");
    assert_eq!(listing["error"], Value::Null);
    f.application.phone.stop().await;
}

async fn read_head(stream: &mut tokio::net::TcpStream) -> String {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        assert_eq!(
            stream.read(&mut byte).await.unwrap(),
            1,
            "{:?}",
            String::from_utf8_lossy(&head)
        );
        head.push(byte[0]);
    }
    String::from_utf8(head).unwrap()
}

async fn read_until_closed(mut stream: tokio::net::TcpStream) -> std::time::Instant {
    let mut buffer = [0_u8; 4096];
    while stream.read(&mut buffer).await.unwrap_or(0) > 0 {}
    std::time::Instant::now()
}

#[tokio::test]
async fn revoking_a_device_closes_its_terminal_and_stream_within_a_second() {
    let f = Fixture::new().await;
    let port = f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    assert_eq!(f.contained_session("shell").await, StatusCode::ACCEPTED);
    let (status, _, ticket) = f
        .phone(
            "POST",
            "/v2/sessions/shell/terminal/ticket",
            &phone.credential(),
            Some(json!({"cols": 80, "rows": 24})),
        )
        .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&ticket)
    );
    let ticket = json_of(&ticket)["ticket"].as_str().unwrap().to_owned();
    let nonce = format!("{}==", &uuid::Uuid::new_v4().simple().to_string()[..22]);
    let protocols = format!("goblins-terminal, ticket.{ticket}");
    let (without_origin, _, _) = f
        .phone(
            "GET",
            "/v2/sessions/shell/terminal/ws",
            &[
                ("Connection", "Upgrade"),
                ("Upgrade", "websocket"),
                ("Sec-WebSocket-Version", "13"),
                ("Sec-WebSocket-Key", nonce.as_str()),
                ("Sec-WebSocket-Protocol", protocols.as_str()),
            ],
            None,
        )
        .await;
    assert_eq!(without_origin, StatusCode::FORBIDDEN);
    let mut terminal = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    terminal
        .write_all(
            format!(
                "GET /v2/sessions/shell/terminal/ws HTTP/1.1\r\nHost: {PHONE_HOST}\r\nOrigin: {PHONE_ORIGIN}\r\n\
                 Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
                 Sec-WebSocket-Key: {nonce}\r\nSec-WebSocket-Protocol: goblins-terminal, ticket.{ticket}\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let upgraded = read_head(&mut terminal).await;
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    stream
        .write_all(
            format!(
                "GET /v2/orchestration/stream HTTP/1.1\r\nHost: {PHONE_HOST}\r\nCookie: {}\r\n\
                 X-Goblins-Device: {}\r\nConnection: close\r\n\r\n",
                phone.cookie, phone.key
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let streaming = read_head(&mut stream).await;
    let terminal_closed = tokio::spawn(read_until_closed(terminal));
    let stream_closed = tokio::spawn(read_until_closed(stream));

    let revoked_at = std::time::Instant::now();
    let (revoked, _) = f
        .owner(
            "POST",
            &format!("/v2/phone/devices/{}/revoke", phone.id),
            Some(json!({})),
        )
        .await;
    let terminal_closed_at =
        tokio::time::timeout(std::time::Duration::from_secs(1), terminal_closed).await;
    let stream_closed_at =
        tokio::time::timeout(std::time::Duration::from_secs(1), stream_closed).await;
    let (after, _, _) = f
        .phone(
            "POST",
            "/v2/sessions/shell/terminal/ticket",
            &phone.credential(),
            Some(json!({"cols": 80, "rows": 24})),
        )
        .await;

    assert!(upgraded.starts_with("HTTP/1.1 101"), "{upgraded}");
    assert!(streaming.starts_with("HTTP/1.1 200"), "{streaming}");
    assert!(streaming.contains("text/event-stream"), "{streaming}");
    assert_eq!(revoked, StatusCode::OK);
    let terminal_closed_at = terminal_closed_at
        .expect("the terminal stayed open a second after the revoke")
        .unwrap();
    let stream_closed_at = stream_closed_at
        .expect("the stream stayed open a second after the revoke")
        .unwrap();
    assert!(terminal_closed_at.duration_since(revoked_at) < std::time::Duration::from_secs(1));
    assert!(stream_closed_at.duration_since(revoked_at) < std::time::Duration::from_secs(1));
    assert_eq!(after, StatusCode::UNAUTHORIZED);
    f.application.phone.stop().await;
}

#[tokio::test]
async fn no_phone_response_carries_the_owner_token() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    let (_, minted) = f.owner("POST", "/v2/launch-code", None).await;
    let launch_code = minted["code"].as_str().unwrap().to_owned();
    let credentials: [Vec<(&str, &str)>; 4] = [
        vec![],
        phone.credential().to_vec(),
        vec![("X-Goblins-Token", f.token.as_str())],
        vec![
            ("Cookie", phone.cookie.as_str()),
            ("X-Goblins-Device", phone.key.as_str()),
            ("X-Goblins-Token", f.token.as_str()),
        ],
    ];
    let mut paths: Vec<(&str, String)> = OWNER_ROUTES
        .iter()
        .map(|(method, path, _)| (*method, probe(path)))
        .collect();
    for (method, path) in [
        ("GET", "/"),
        ("GET", "/app.js"),
        ("GET", "/sw.js"),
        ("GET", "/manifest.webmanifest"),
        ("GET", "/api/status"),
        ("GET", "/api/ceo"),
        ("GET", "/v2/device"),
        ("GET", "/v2/unknown"),
    ] {
        paths.push((method, path.to_owned()));
    }

    let mut seen = Vec::new();
    for credential in &credentials {
        for (method, path) in &paths {
            let (_, headers, body) = f
                .phone(method, path, credential, Some(json!({"code": launch_code})))
                .await;
            for (name, value) in &headers {
                seen.extend_from_slice(name.as_str().as_bytes());
                seen.extend_from_slice(value.as_bytes());
            }
            seen.extend(body);
        }
    }
    let (launched, _, _) = f
        .phone(
            "POST",
            "/v2/launch",
            &phone.credential(),
            Some(json!({"code": launch_code})),
        )
        .await;
    let (forgotten, _, forget_body) = f
        .phone(
            "POST",
            "/v2/device/forget",
            &phone.credential(),
            Some(json!({})),
        )
        .await;
    seen.extend(forget_body);

    assert!(seen.len() > 10_000);
    assert!(
        !seen
            .windows(f.token.len())
            .any(|window| window == f.token.as_bytes())
    );
    assert_eq!(launched, StatusCode::FORBIDDEN);
    assert_eq!(forgotten, StatusCode::OK);
    f.application.phone.stop().await;
}

impl Fixture {
    async fn pair_mobile(&self, route: &str) -> String {
        let (issued, ticket) = self
            .owner(
                "POST",
                route,
                Some(json!({"label":"Owner phone","project_ids":["project"]})),
            )
            .await;
        assert!(issued.is_success());
        let (paired, headers, _) = self
            .phone(
                "POST",
                "/api/pair",
                &[],
                Some(json!({"code":ticket["ticket"]["code"]})),
            )
            .await;
        assert!(paired.is_success());
        headers["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned()
    }

    async fn register_project(&self) {
        let (status, reply) = self
            .owner(
                "POST",
                "/v2/projects",
                Some(
                    json!({"id":"project","name":"Project","cwd":self.root.path().join("project")}),
                ),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{reply}");
    }

    async fn goblin_chat(&self, id: &str, sandbox: Value) {
        let (_, catalog) = self.owner("GET", "/v2/catalog", None).await;
        let profile = json!({"id":"goblin","label":"Goblin","enabled":true,"vendor":"codex","protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat","streaming","resume","coding","mcp_tools"]});
        let (status, reply) = self
            .owner(
                "POST",
                "/v2/catalog",
                Some(json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}})),
            )
            .await;
        assert!(status.is_success(), "{status} {reply}");
        let (status, reply) = self
            .owner(
                "POST",
                "/v2/chats",
                Some(json!({"id":id,"project_id":"project","selection":{"mode":"explicit","profile_id":"goblin"},"sandbox":sandbox})),
            )
            .await;
        assert!(status.is_success(), "{status} {reply}");
    }

    async fn outside_chat(&self) {
        let project = self.root.path().join("project").canonicalize().unwrap();
        let (granted, reply) = self
            .owner(
                "POST",
                "/v2/chats/outside/outside-sandbox",
                Some(json!({"cwd": project})),
            )
            .await;
        assert_eq!(granted, StatusCode::OK, "{reply}");
        self.goblin_chat("outside", json!({"mode": "outside_sandbox"}))
            .await;
    }

    async fn phone_command(&self, phone: &Paired, chat: &str, id: &str) -> StatusCode {
        let status = self
            .phone(
                "POST",
                &format!("/v2/chats/{chat}/commands"),
                &phone.credential(),
                Some(json!({"id": id, "command": "echo hi"})),
            )
            .await
            .0;
        self.service.tick().await.unwrap();
        status
    }

    async fn assign_ceo(&self) {
        let (_, catalog) = self.owner("GET", "/v2/catalog", None).await;
        let profile = json!({"id":"ceo","label":"CEO","enabled":true,"vendor":"codex","protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat","streaming","resume","coding","mcp_tools"]});
        for (path, body) in [
            (
                "/v2/catalog",
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}}),
            ),
            (
                "/v2/chats",
                json!({"id":"ceo","project_id":"project","selection":{"mode":"explicit","profile_id":"ceo"}}),
            ),
            (
                "/v2/portfolio/ceo",
                json!({"project_id":"project","chat_id":"ceo"}),
            ),
            (
                "/v2/chats/ceo/turns",
                json!({"id":"owner-hello","text":"Watch the board."}),
            ),
        ] {
            let (status, reply) = self.owner("POST", path, Some(body)).await;
            assert!(status.is_success(), "{path}: {status} {reply}");
        }
    }

    async fn ceo_asks(&self, request: &str) -> (StatusCode, Value) {
        let descriptor: Value = serde_json::from_slice(
            &fs::read(self.root.path().join("state/bridges/ceo/bridge.json")).unwrap(),
        )
        .unwrap();
        let capability = descriptor["capability_token"].as_str().unwrap();
        let body = json!({"name":"goblins_ask_owner","arguments":{"id":request,"prompt":"Ship the release?","choices":["Yes","No"],"recommended":0}});
        let response = self
            .owner
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v2/agent/tools/call")
                    .header("Host", OWNER_ADDRESS)
                    .header("Origin", OWNER_ORIGIN)
                    .header("Authorization", format!("Bearer {capability}"))
                    .header("Content-Type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, json_of(&bytes))
    }

    async fn wakes_naming(&self, text: &str) -> usize {
        let chat = self.application.chats.status("ceo").await.unwrap();
        let turns = chat.turns.into_iter().map(|turn| (turn.id, turn.text));
        let queued = chat
            .message_queue
            .into_iter()
            .map(|message| (message.id, message.text));
        turns
            .chain(queued)
            .filter(|(id, wake)| {
                id.starts_with(goblins_core::ceo_wake::WAKE_ID_PREFIX) && wake.contains(text)
            })
            .count()
    }
}

#[tokio::test]
async fn a_phone_cannot_start_a_process_of_its_own_choosing_and_stays_inside_the_sandbox() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    f.goblin_chat("contained", json!({"mode": "project_write"}))
        .await;
    f.outside_chat().await;

    let mut modes = Vec::new();
    for mode in ["auto_accept_edits", "full_access", "supervised"] {
        modes.push(
            f.phone(
                "POST",
                "/v2/chats/outside/permission-mode",
                &phone.credential(),
                Some(json!({"mode":mode})),
            )
            .await
            .0,
        );
    }
    let raw_from_phone = f.start_raw("raw", Some(&phone)).await;
    let raw_from_desktop = f.start_raw("raw-desk", None).await;
    let contained_from_phone = f.phone_command(&phone, "contained", "inside").await;
    let outside_from_phone = f.phone_command(&phone, "outside", "outside-phone").await;
    let (outside_from_desktop, again) = f
        .owner(
            "POST",
            "/v2/chats/outside/commands",
            Some(json!({"id": "outside-desk", "command": "echo hi"})),
        )
        .await;

    assert_eq!(modes, [StatusCode::FORBIDDEN; 3]);
    assert_eq!(raw_from_phone, StatusCode::FORBIDDEN);
    assert_eq!(raw_from_desktop, StatusCode::ACCEPTED);
    assert_eq!(contained_from_phone, StatusCode::ACCEPTED);
    assert_eq!(outside_from_phone, StatusCode::FORBIDDEN);
    assert_eq!(outside_from_desktop, StatusCode::ACCEPTED, "{again}");
    f.application.phone.stop().await;
}

#[tokio::test]
async fn only_the_desktop_can_start_or_reach_an_unconfined_ceo() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    f.outside_chat().await;
    let binding = json!({"project_id":"project","chat_id":"outside"});
    let (assigned, _) = f
        .owner("POST", "/v2/portfolio/ceo", Some(binding.clone()))
        .await;
    assert!(assigned.is_success());
    let cookie = f.pair_mobile("/v2/mobile/pairing/ceo").await;
    let start = "/v2/portfolio/ceo/start";

    let (mobile, _, _) = f
        .phone("POST", start, &phone.credential(), Some(binding.clone()))
        .await;
    let (desktop, _) = f.owner("POST", start, Some(binding)).await;
    let mut statuses = vec![mobile];
    for (method, route, body) in [
        ("GET", "/api/ceo", None),
        ("GET", "/api/ceo/turns/mobile-turn/messages", None),
        (
            "POST",
            "/api/ceo/turns",
            Some(json!({"id":"mobile-turn","text":"hello"})),
        ),
        (
            "POST",
            "/api/ceo/queue",
            Some(json!({"id":"mobile-note","text":"next"})),
        ),
        (
            "POST",
            "/api/ceo/queue/mobile-note",
            Some(json!({"action":"edit","expected_revision":1,"text":"changed"})),
        ),
        (
            "POST",
            "/api/ceo/turns/mobile-turn/steer",
            Some(json!({"id":"mobile-steer","text":"change"})),
        ),
    ] {
        statuses.push(f.phone(method, route, &[("cookie", &cookie)], body).await.0);
    }

    assert_eq!(statuses, [StatusCode::FORBIDDEN; 7]);
    assert_eq!(desktop, StatusCode::OK);
    f.application.phone.stop().await;
}

#[tokio::test]
async fn a_phone_cannot_drive_or_read_an_unconfined_chat() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    f.outside_chat().await;
    let message = json!({"id":"message","text":"hello"});
    let mut statuses = Vec::new();
    for (route, body) in [
        ("turns", message.clone()),
        ("queue", message.clone()),
        (
            "queue/message",
            json!({"action":"edit","expected_revision":1,"text":"changed"}),
        ),
        ("turns/message/steer", message.clone()),
    ] {
        let url = format!("/v2/chats/outside/{route}");
        statuses.push(
            f.phone("POST", &url, &phone.credential(), Some(body))
                .await
                .0,
        );
    }
    let desktop = f
        .owner("POST", "/v2/chats/outside/turns", Some(message))
        .await
        .0;
    for route in ["events", "agui"] {
        let url = format!("/v2/chats/outside/turns/message/{route}");
        statuses.push(f.phone("GET", &url, &phone.credential(), None).await.0);
    }
    let run = json!({"threadId":"outside","runId":"another","messages":[{"role":"user","id":"question","content":"hello"}]});
    statuses.push(
        f.phone("POST", "/v2/agui", &phone.credential(), Some(run))
            .await
            .0,
    );
    statuses.push(
        f.phone(
            "POST",
            "/v2/chats/outside/takeover",
            &phone.credential(),
            Some(json!({"operation_id":"take"})),
        )
        .await
        .0,
    );
    f.application.phone.stop().await;

    assert_eq!(statuses, [StatusCode::FORBIDDEN; 8]);
    assert_eq!(desktop, StatusCode::ACCEPTED);
}

#[tokio::test]
async fn a_phone_only_controls_terminals_inside_the_sandbox() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    assert_eq!(f.contained_session("inside").await, StatusCode::ACCEPTED);
    assert_eq!(f.start_raw("raw-session", None).await, StatusCode::ACCEPTED);
    for session in ["raw-session", "inside"] {
        let path = format!("/v2/sessions/{session}/send");
        let send = json!({"operation_id":"lost","text":"lose reply"});
        assert_eq!(
            f.owner("POST", &path, Some(send)).await.0,
            StatusCode::CONFLICT
        );
    }

    let mut outside = Vec::new();
    let mut inside = Vec::new();
    let mut desktop = Vec::new();
    for (action, body) in [
        (
            "operations/lost/acknowledge",
            json!({"note":"Checked the outcome"}),
        ),
        ("interrupt", json!({"operation_id":"stop"})),
        ("kill", json!({"operation_id":"end"})),
    ] {
        let raw = format!("/v2/sessions/raw-session/{action}");
        let contained = format!("/v2/sessions/inside/{action}");
        outside.push(
            f.phone("POST", &raw, &phone.credential(), Some(body.clone()))
                .await
                .0,
        );
        inside.push(
            f.phone("POST", &contained, &phone.credential(), Some(body.clone()))
                .await
                .0,
        );
        desktop.push(f.owner("POST", &raw, Some(body)).await.0);
    }
    f.application.phone.stop().await;

    assert_eq!(outside, [StatusCode::FORBIDDEN; 3]);
    assert_eq!(inside, [StatusCode::OK; 3]);
    assert_eq!(desktop, [StatusCode::OK; 3]);
}

#[tokio::test]
async fn a_phone_can_still_cancel_work_and_open_an_approved_ssh_host() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    f.outside_chat().await;
    assert_eq!(
        f.owner(
            "POST",
            "/v2/chats/outside/turns",
            Some(json!({"id":"first","text":"Work"}))
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
    let ssh = "/v2/projects/project/quick-connect/ssh";
    let profile = json!({"id":"test-host","label":"Test host","hostname":"host.example","username":"worker","port":22});
    assert_eq!(
        f.owner("POST", ssh, Some(profile.clone())).await.0,
        StatusCode::OK
    );

    let cancel = json!({"operation_id":"stop"});
    let turn = f
        .phone(
            "POST",
            "/v2/chats/outside/turns/first/cancel",
            &phone.credential(),
            Some(cancel.clone()),
        )
        .await
        .0;
    let takeover = f
        .phone(
            "POST",
            "/v2/chats/outside/takeovers/missing/cancel",
            &phone.credential(),
            Some(cancel),
        )
        .await
        .0;
    let configure = f
        .phone("POST", ssh, &phone.credential(), Some(profile))
        .await
        .0;
    let connect = f
        .phone(
            "POST",
            &format!("{ssh}/test-host/open"),
            &phone.credential(),
            Some(json!({"operation_id":format!("ssh-{}",uuid::Uuid::new_v4())})),
        )
        .await
        .0;
    f.application.phone.stop().await;

    assert_eq!(turn, StatusCode::OK);
    assert_eq!(takeover, StatusCode::NOT_FOUND);
    assert_eq!(configure, StatusCode::FORBIDDEN);
    assert_eq!(connect, StatusCode::OK);
}

#[tokio::test]
async fn a_phone_reads_and_streams_only_contained_output() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    assert_eq!(f.contained_session("inside").await, StatusCode::ACCEPTED);
    assert_eq!(f.start_raw("raw-session", None).await, StatusCode::ACCEPTED);
    f.service.tick().await.unwrap();
    let mut statuses = Vec::new();

    for session in ["raw-session", "inside"] {
        for route in ["read", "events/stream"] {
            let url = format!("/v2/sessions/{session}/{route}");
            statuses.push(f.phone("GET", &url, &phone.credential(), None).await.0);
        }
    }
    let desktop = f
        .owner("GET", "/v2/sessions/raw-session/read", None)
        .await
        .0;
    f.application.phone.stop().await;

    assert_eq!(statuses[..2], [StatusCode::FORBIDDEN; 2]);
    assert_eq!(statuses[2..], [StatusCode::OK; 2]);
    assert_eq!(desktop, StatusCode::OK);
}

#[tokio::test]
async fn a_phone_types_into_and_attaches_to_only_sessions_that_run_inside_the_sandbox() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    f.outside_chat().await;
    assert_eq!(f.contained_session("inside").await, StatusCode::ACCEPTED);
    let (outside_started, _) = f
        .owner(
            "POST",
            "/v2/chats/outside/commands",
            Some(json!({"id": "outside-session", "command": "echo hi"})),
        )
        .await;
    assert_eq!(outside_started, StatusCode::ACCEPTED);
    assert_eq!(f.start_raw("raw-session", None).await, StatusCode::ACCEPTED);
    f.service.tick().await.unwrap();
    let send = |session: &'static str| {
        let (f, credential) = (&f, phone.credential());
        async move {
            f.phone(
                "POST",
                &format!("/v2/sessions/{session}/send"),
                &credential,
                Some(json!({"operation_id": "typed", "text": "ls"})),
            )
            .await
            .0
        }
    };

    let conflict = f.phone_command(&phone, "contained", "raw-session").await;
    assert!(!conflict.is_success());
    let ticket_inside = f.phone_ticket("inside", &phone).await.0;
    let ticket_outside = f.phone_ticket("outside-session", &phone).await.0;
    let ticket_raw = f.phone_ticket("raw-session", &phone).await.0;
    let send_outside = send("outside-session").await;
    let send_raw = send("raw-session").await;
    let send_inside = send("inside").await;
    let (_, desktop_ticket) = f
        .owner(
            "POST",
            "/v2/sessions/outside-session/terminal/ticket",
            Some(json!({"cols": 80, "rows": 24})),
        )
        .await;

    assert_eq!(ticket_inside, StatusCode::OK);
    assert_eq!(ticket_outside, StatusCode::FORBIDDEN);
    assert_eq!(ticket_raw, StatusCode::FORBIDDEN);
    assert_eq!(send_outside, StatusCode::FORBIDDEN);
    assert_eq!(send_raw, StatusCode::FORBIDDEN);
    assert_ne!(send_inside, StatusCode::FORBIDDEN);
    assert!(desktop_ticket["ticket"].is_string(), "{desktop_ticket}");
    f.application.phone.stop().await;
}

#[tokio::test]
async fn a_phone_can_change_a_chats_mode_but_never_to_full_access() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    let mode = "/v2/chats/nobody/permission-mode";

    let (reached, _, _) = f
        .phone(
            "POST",
            mode,
            &phone.credential(),
            Some(json!({"mode": "supervised"})),
        )
        .await;
    let (full, _, reply) = f
        .phone(
            "POST",
            mode,
            &phone.credential(),
            Some(json!({"mode": "full_access"})),
        )
        .await;
    let (outside, _, _) = f
        .phone(
            "POST",
            "/v2/chats/nobody/outside-sandbox",
            &phone.credential(),
            Some(json!({"cwd": "/tmp"})),
        )
        .await;

    assert_eq!(reached, StatusCode::NOT_FOUND);
    assert_eq!(
        full,
        StatusCode::FORBIDDEN,
        "{}",
        String::from_utf8_lossy(&reply)
    );
    assert_eq!(outside, StatusCode::FORBIDDEN);
    f.application.phone.stop().await;
}

impl Fixture {
    async fn repository(&self) {
        let project = self.root.path().join("project");
        for args in [
            &["init", "-q", "-b", "main"][..],
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "initial",
            ],
        ] {
            assert!(
                Command::new("git")
                    .current_dir(&project)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        self.register_project().await;
    }

    async fn seed_project_notes(&self) {
        use goblins_core::projects::NoteWriter;
        let (status, _) = self.owner("POST","/v2/chats",Some(json!({
            "id":"writer","project_id":"project","selection":{"mode":"explicit","profile_id":"goblin"},"sandbox":{"mode":"project_readonly"}
        }))).await;
        assert_eq!(status, StatusCode::OK);
        for (id, body) in [
            ("owner", "public"),
            ("writer", "sandboxed"),
            ("outside", "private-outside-note"),
        ] {
            let writer = if id == "owner" {
                NoteWriter::Owner
            } else {
                NoteWriter::Agent {
                    task_id: None,
                    chat_id: id.into(),
                    goblin: None,
                }
            };
            let note =
                serde_json::from_value(json!({"id":id,"title":"Report","body":body})).unwrap();
            self.application
                .projects
                .put_context("project", note, writer)
                .await
                .unwrap();
        }
    }

    async fn held_step(&self, chat: &str) -> (String, i64) {
        let binding = json!({"project_id":"project","chat_id":chat});
        assert_eq!(
            self.owner("POST", "/v2/portfolio/ceo", Some(binding))
                .await
                .0,
            StatusCode::OK
        );
        assert_eq!(
            self.owner("POST", "/v2/away/on", None).await.0,
            StatusCode::OK
        );
        let held = self.application.away.hold(serde_json::from_value(json!({
            "id":"release","what":"private-outside-step","why":"sign_in","evidence":"Waiting on sign-in",
            "options":["Sign in","Skip"], "recommended":"Skip"
        })).unwrap()).await.unwrap();
        let decision = self.application.away.decide(serde_json::from_value(json!({"id":"choice","question":"Which version?","options":["v1","v2"],"decided":"v2",
            "evidence":"private-outside-decision","deletes_data":false,"subject":{"kind":"choice"}})).unwrap()).await.unwrap();
        assert_eq!(
            self.owner("POST", "/v2/away/off", None).await.0,
            StatusCode::OK
        );
        let question = serde_json::to_value(held).unwrap()["record"]["card"]["question_id"]
            .as_str()
            .unwrap()
            .to_owned();
        (question, decision.seq)
    }
}

#[tokio::test]
async fn a_phone_cannot_start_a_project_gate() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.repository().await;
    let path = "/v2/projects/project/gates";
    let gate = json!({"id":"verify","argv":["/bin/true"]});

    let paired = f
        .phone("POST", path, &phone.credential(), Some(gate.clone()))
        .await
        .0;
    let created = f.application.gates.list("project").await.unwrap();
    let desktop = f.owner("POST", path, Some(gate)).await.0;
    f.application.phone.stop().await;

    assert_eq!(paired, StatusCode::FORBIDDEN);
    assert!(created.is_empty());
    assert_eq!(desktop, StatusCode::OK);
}

#[tokio::test]
async fn a_held_away_step_keeps_the_sandbox_of_the_ceo_that_asked() {
    for outside in [false, true] {
        let f = Fixture::new().await;
        f.set_up_phone().await;
        let phone = f.pair_phone("Pixel").await;
        f.register_project().await;
        let cookie = f.pair_mobile("/v2/mobile/pairing").await;
        let chat = if outside {
            f.outside_chat().await;
            "outside"
        } else {
            f.goblin_chat("inside", json!({"mode":"project_write"}))
                .await;
            "inside"
        };
        let (id, _) = f.held_step(chat).await;
        let path = format!("/projects/project/questions/{id}/answer");
        let answer = json!({"kind":"custom","text":"Wait for me"});

        let (_, _, status) = f
            .phone("GET", "/api/status", &[("cookie", &cookie)], None)
            .await;
        let paired = f
            .phone(
                "POST",
                &format!("/v2{path}"),
                &phone.credential(),
                Some(answer.clone()),
            )
            .await
            .0;
        let mobile = f
            .phone(
                "POST",
                &format!("/api{path}"),
                &[("cookie", &cookie)],
                Some(answer.clone()),
            )
            .await
            .0;
        let before = f
            .application
            .questions
            .decision("project".into(), id)
            .await
            .unwrap();
        let desktop = f.owner("POST", &format!("/v2{path}"), Some(answer)).await.0;
        f.application.phone.stop().await;

        let expected = if outside {
            StatusCode::FORBIDDEN
        } else {
            StatusCode::OK
        };
        assert_eq!([paired, mobile], [expected; 2]);
        assert_eq!(before.is_none(), outside);
        assert_eq!(
            json_of(&status)["questions"].as_array().unwrap().is_empty(),
            outside
        );
        assert_eq!(desktop, StatusCode::OK);
    }
}

#[tokio::test]
async fn phone_chat_views_omit_outside_turns_queue_and_live_permissions() {
    use goblins_core::{
        controller::{private_dir, write_json},
        harness::{
            ChatCreateRequest, HarnessKind, HarnessOptions, SandboxMode, SandboxPolicy, TurnRequest,
        },
    };
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    let project = f.root.path().join("project").canonicalize().unwrap();
    let chats = &f.application.chats;
    for (id, mode) in [
        ("outside", SandboxMode::OutsideSandbox),
        ("inside", SandboxMode::ProjectWrite),
    ] {
        if mode == SandboxMode::OutsideSandbox {
            assert_eq!(
                f.owner(
                    "POST",
                    "/v2/chats/outside/outside-sandbox",
                    Some(json!({"cwd":project}))
                )
                .await
                .0,
                StatusCode::OK
            );
        }
        chats
            .create(ChatCreateRequest {
                id: id.into(),
                title: Some(format!("{id} title")),
                kind: HarnessKind::Acp,
                executable: "/bin/true".into(),
                cwd: project.clone(),
                model: None,
                resources: Default::default(),
                priority: 0,
                environment: Default::default(),
                options: HarnessOptions {
                    sandbox: SandboxPolicy {
                        mode,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            })
            .await
            .unwrap();
        chats
            .turn(
                id,
                TurnRequest {
                    id: "first".into(),
                    text: format!("{id} prompt"),
                },
            )
            .await
            .unwrap();
        chats.tick().await.unwrap();
        f.service.tick().await.unwrap();
        chats.tick().await.unwrap();
        let db = rusqlite::Connection::open(f.service.state_dir.join("state.sqlite3")).unwrap();
        let directory:String=db.query_row("SELECT json_extract(stored,'$.directory') FROM harness_turns WHERE chat_id=?1 AND id='first' AND json_extract(stored,'$.record.state')='running'",[id],|row|row.get(0)).unwrap();
        let permissions = PathBuf::from(directory).join("permissions");
        private_dir(&permissions).unwrap();
        let request = uuid::Uuid::new_v4().to_string();
        write_json(&permissions.join(format!("{request}.request.json")),&json!({
            "id":request,"turn_id":"first","title":format!("{id} edit"),"tool_kind":"edit",
            "command":null,"folder":"/work","paths":[],"paths_unknown":true,"changes":[],
            "is_whole":false,"has_hidden_characters":false,"is_outside_sandbox":false,"grant":null,
            "options":[{"index":0,"kind":"reject_once","label":"Decline"}],"raw_input":null,"created_at_ms":goblins_core::state::now_ms()
        })).unwrap();
    }
    assert!(
        f.owner(
            "POST",
            "/v2/chats/outside/queue",
            Some(json!({"id":"later","text":"outside queue"}))
        )
        .await
        .0
        .is_success()
    );

    let mut replies = Vec::new();
    for path in ["/v2/chats", "/v2/chats/outside", "/v2/acp/permissions"] {
        let (status, _, body) = f.phone("GET", path, &phone.credential(), None).await;
        assert_eq!(status, StatusCode::OK);
        replies.push(json_of(&body));
    }
    let desktop = f.owner("GET", "/v2/chats/outside", None).await.1;
    let all = f.owner("GET", "/v2/acp/permissions", None).await.1;
    f.application.phone.stop().await;

    assert_eq!(replies[2]["permissions"].as_array().unwrap().len(), 1);
    let summary = &replies[1]["chat"];
    assert_eq!(summary.as_object().unwrap().len(), 4);
    assert_eq!(
        summary,
        &json!({"id":"outside","name":desktop["chat"]["name"],"sandbox":"outside_sandbox","state":"running"})
    );
    let list = replies[0]["chats"].as_array().unwrap();
    assert!(list.contains(summary));
    assert!(
        list.iter()
            .any(|chat| chat["turns"][0]["text"] == "inside prompt")
    );
    assert_eq!(replies[2]["permissions"][0]["chat_id"], "inside");
    assert_eq!(all["permissions"].as_array().unwrap().len(), 2);
    assert_eq!(desktop["chat"]["turns"][0]["text"], "outside prompt");
    assert_eq!(desktop["chat"]["message_queue"][0]["text"], "outside queue");
}

#[tokio::test]
async fn phone_approval_checks_typed_sandboxes_for_both_task_roles() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.repository().await;
    f.assign_ceo().await;
    let mut results = Vec::new();
    let resources = goblins_core::resources::ResourceRequest::default();
    let encodings = [
        json!({"sandbox":{"mode":{"outside_sandbox":null}}}),
        json!({"sandbox":["outside_sandbox","shared"]}),
        json!([{"mode":"auto"},"auto",null,null,resources,0,[],null,{"mode":"outside_sandbox"},null]),
        json!({"sandbox":{"mode":"project_readonly"}}),
    ];
    for role in ["worker", "reviewer"] {
        for (index, agent) in encodings.iter().enumerate() {
            let id = format!("{role}-{index}");
            let mut task = json!({"project_id":"project","title":"test","instruction":"read","worker":{},"reviewer":{},"gate":{"argv":["true"]}});
            task[role] = agent.clone();
            let plan = json!({"id":id,"title":"Review","max_active":1,"nodes":[{"id":"work","task":task}]});
            f.application
                .portfolio_queue
                .propose(
                    id.clone(),
                    "ceo".into(),
                    serde_json::from_value(plan).unwrap(),
                )
                .await
                .unwrap();
            let path = format!("/v2/portfolio/proposals/{id}/approve");
            let status = f
                .phone(
                    "POST",
                    &path,
                    &phone.credential(),
                    Some(json!({"revision":1})),
                )
                .await
                .0;
            results.push(status);
            let (desktop, reply) = f.owner("POST", &path, Some(json!({"revision":1}))).await;
            assert_eq!(desktop, StatusCode::OK, "{id} {reply}");
        }
    }
    f.application.phone.stop().await;
    use StatusCode as S;
    assert_eq!(
        results,
        [S::FORBIDDEN, S::FORBIDDEN, S::FORBIDDEN, S::OK].repeat(2)
    );
}

#[tokio::test]
async fn a_phone_decline_is_labelled_in_the_bridge_reply() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    f.outside_chat().await;
    assert_eq!(
        f.owner(
            "POST",
            "/v2/portfolio/ceo",
            Some(json!({"project_id":"project","chat_id":"outside"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let scope = goblins_core::bridge::BridgeScope {
        chat_id: "outside".into(),
        project_id: "project".into(),
        server_ids: Default::default(),
        browser_ids: Default::default(),
        read_only: false,
    };
    let call = || {
        serde_json::from_value(json!({"name":"goblins_propose_graph","arguments":{"id":"request","plan":{
        "id":"proposal","title":"Proposal","max_active":1,"nodes":[{"id":"work","task":{"project_id":"project","title":"work","instruction":"test","worker":{},"reviewer":{},"gate":{"argv":["true"]}}}]
    }}})).unwrap()
    };
    let first = f.application.bridge.call(&scope, call()).await.unwrap();
    let id = first["proposal_id"].as_str().unwrap();

    let declined = f
        .phone(
            "POST",
            &format!("/v2/portfolio/proposals/{id}/decline"),
            &phone.credential(),
            Some(json!({"revision":1,"note":"Review later"})),
        )
        .await
        .0;
    let reread = f.application.bridge.call(&scope, call()).await.unwrap();
    f.application.phone.stop().await;

    assert_eq!(declined, StatusCode::OK);
    assert_eq!(reread["phone_note"], "Review later");
    assert!(reread.get("owner_note").is_none());
}

struct ProjectGithub;

impl GhReader for ProjectGithub {
    fn read<'a>(&'a self, _cwd: &'a Path, args: Vec<String>) -> GhFuture<'a> {
        Box::pin(async move {
            if args[0] == "pr" {
                return Ok(b"diff --git a/notes.txt b/notes.txt\n".to_vec());
            }
            let pull = json!({
                "number":1,"title":"Report","body":"Report","state":"OPEN","isDraft":false,
                "url":"https://github.com/acme/atlas/pull/1","updatedAt":"2026-12-09T10:00:00Z",
                "additions":1,"deletions":0,"headRefName":"report","headRefOid":"a".repeat(40),
                "author":{"login":"owner"},"repository":{"nameWithOwner":"acme/atlas"},
                "commits":{"nodes":[{"commit":{"oid":"a".repeat(40),
                    "file":{"object":{"isBinary":false,"isTruncated":false,"text":"report"}}}}]},
                "comments":{"nodes":[]}
            });
            Ok(serde_json::to_vec(
                &json!({"data":{"viewer":{"login":"owner"},
                "pr0":{"nodes":[pull]},"issue0":{"nodes":[]},"repository":{"pullRequest":pull}}}),
            )?)
        })
    }
}

#[tokio::test]
async fn every_phone_reachable_owner_route_keeps_outside_work_private() {
    let f = Fixture::with_asking_agent(json!({})).await;
    let project = f.root.path().join("project");
    fs::create_dir(&project).unwrap();
    fs::write(project.join("notes.txt"), "report").unwrap();
    let picture = vec![
        0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, 1, 144, 2, 128, 3, 1, 34, 0, 2, 17, 1, 3, 17, 1, 0xff,
        0xd9,
    ];
    fs::write(project.join("picture.jpg"), &picture).unwrap();
    let digest = f
        .application
        .sites
        .pictures()
        .keep(picture.clone())
        .unwrap();
    assert_eq!(
        f.owner(
            "POST",
            "/v2/agents/fixture-agent/install",
            Some(json!({"operation_id":"install"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let port = f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.repository().await;
    f.outside_chat().await;
    f.application
        .shows
        .show(
            "outside",
            "project",
            serde_json::from_value(json!({
                "id":"route","kind":"route","caption":"private-outside-show"
            }))
            .unwrap(),
        )
        .await
        .unwrap();
    let (question, decision_seq) = f.held_step("outside").await;
    let mut mobile = String::new();
    let workflow = json!({"id":"flow","spec":{"title":"private-outside-workflow","nodes":[
        {"id":"work","action":{"type":"session","cwd":project,"argv":["/bin/echo","private-outside-command"],"resources":{"memory_bytes":1048576,"disk_bytes":0}}}
    ]}});
    let (status, reply) = f.owner("POST", "/v2/workflows", Some(workflow)).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{reply}");
    let plan = json!({"id":"roadmap","title":"private-outside-plan","max_active":1,
        "nodes":[{"id":"work","task":{"project_id":"project","title":"work","instruction":"private-outside-plan-work",
        "worker":{"sandbox":{"mode":"outside_sandbox"}},"reviewer":{},"gate":{"argv":["true"]}}}]});
    let (status, reply) = f.owner("POST", "/v2/portfolio/plans", Some(plan)).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    let gate = json!({"id":"verify","argv":["/bin/echo","private-outside-gate"]});
    let (status, created) = f
        .owner("POST", "/v2/projects/project/gates", Some(gate))
        .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    let (_, catalog) = f.owner("GET", "/v2/catalog", None).await;
    let mut document = catalog["document"].clone();
    let mut reviewer = document["harnesses"][0].clone();
    reviewer["id"] = json!("reviewer");
    reviewer["executable"] = json!("/bin/cat");
    reviewer["capabilities"] = json!(["structured_chat", "review", "resume", "mcp_tools"]);
    document["harnesses"].as_array_mut().unwrap().push(reviewer);
    let server = f.root.path().join("fixture-mcp");
    support::write_executable(
        &server,
        r#"#!/usr/bin/python3
import json, sys
for line in sys.stdin:
    request = json.loads(line)
    if "id" not in request:
        continue
    if request["method"] == "initialize":
        result = {"protocolVersion":request["params"]["protocolVersion"],"capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}
    elif request["method"] == "tools/list":
        result = {"tools":[{"name":name,"inputSchema":{"type":"object"}} for name in ["echo","browser_snapshot"]]}
    elif request["method"] == "tools/call":
        result = {"content":[{"type":"text","text":"private-outside-mcp-result"}]}
    else:
        result = {}
    print(json.dumps({"jsonrpc":"2.0","id":request["id"],"result":result}),flush=True)
"#,
        "500",
    );
    document["mcp_servers"] = json!([{"id":"fixture","label":"Fixture","enabled":true,
        "transport":{"kind":"stdio","executable":server},"allowed_tools":["echo","browser_snapshot"],
        "approval_required":true,"project_roots":[project]}]);
    document["browsers"] = json!([{"id":"browser","label":"Browser","enabled":true,"kind":"controlled",
        "control_protocol":"mcp","mcp_server_id":"fixture","url":"https://example.invalid","project_roots":[project]}]);
    assert_eq!(
        f.owner(
            "POST",
            "/v2/catalog",
            Some(json!({"expected_revision":catalog["revision"],"document":document}))
        )
        .await
        .0,
        StatusCode::OK
    );
    for (id, approved) in [("completed", true), ("pending", false)] {
        let (status, record) = f.owner("POST","/v2/mcp/servers/fixture/tools/echo",Some(json!({
            "project_id":"project","operation_id":id,"arguments":{"text":"private-outside-argument"},"approved":approved
        }))).await;
        assert_eq!(status, StatusCode::OK, "{record}");
        if approved {
            assert!(
                record["result"]
                    .to_string()
                    .contains("private-outside-mcp-result"),
                "{record}"
            );
        }
    }
    f.seed_project_notes().await;
    let task = json!({"id":"quest","project_id":"project","title":"private-outside-task","instruction":"private-outside-instruction",
        "worker":{"selection":{"mode":"explicit","profile_id":"goblin"},"sandbox":{"mode":"outside_sandbox"}},
        "reviewer":{"selection":{"mode":"explicit","profile_id":"reviewer"}},"gate":{"argv":["/bin/true"]}});
    let mut inside = task.clone();
    inside["id"] = json!("inside");
    inside["title"] = json!("public task");
    inside["instruction"] = json!("Read the public notes");
    inside["worker"]["sandbox"]["mode"] = json!("project_write");
    let mut shipped = task.clone();
    shipped["id"] = json!("shipped");
    let mut peer = inside.clone();
    peer["id"] = json!("peer");
    for request in [task, inside, shipped, peer] {
        let (status, created) = f.owner("POST", "/v2/tasks", Some(request)).await;
        assert_eq!(status, StatusCode::OK, "{created}");
    }
    rusqlite::Connection::open(f.service.state_dir.join("state.sqlite3"))
        .unwrap()
        .execute_batch(
            "INSERT INTO edit_overlaps_v1(seq,project_id,first_task_id,second_task_id,path,detected_at_ms)
             VALUES(1,'project','inside','quest','private-outside-overlap',1),
                   (2,'project','inside','peer','public',1);
             INSERT INTO edit_overlap_decisions_v2(overlap_seq,continues_task_id,decided_by,reason,decided_at_ms)
             VALUES(2,'peer','ceo','private-outside-reason',2);",
        )
        .unwrap();
    assert_eq!(f.start_raw("shell", None).await, StatusCode::ACCEPTED);
    for (route, id) in [("turns", "first"), ("queue", "later")] {
        let path = format!("/v2/chats/outside/{route}");
        assert!(
            f.owner(
                "POST",
                &path,
                Some(json!({"id":id,"text":format!("private-outside-{id}")}))
            )
            .await
            .0
            .is_success()
        );
    }
    assert_eq!(
        f.owner(
            "POST",
            "/v2/sessions/shell/send",
            Some(json!({"operation_id":"lost","text":"lose reply"}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let recording = uuid::Uuid::new_v4().to_string();
    {
        let db = rusqlite::Connection::open(f.service.state_dir.join("state.sqlite3")).unwrap();
        db.execute(
            "INSERT INTO speech_history_v1 VALUES('project',?1,'private-outside-dictation',1)",
            [&recording],
        )
        .unwrap();
        db.execute("INSERT INTO show_pictures_v1 VALUES(?1,'project','image/jpeg',640,400,length(?2),?2,1,'writer')",rusqlite::params![digest,picture]).unwrap();
        db.execute("INSERT INTO harness_takeovers SELECT chat_id,'taken',1,
            json_set(stored,'$.interactive',json('true'),'$.record.id','taken','$.record.provider_session_id','private-outside-takeover','$.record.state','completed')
            FROM harness_turns WHERE chat_id='outside' AND id='first'",[]).unwrap();
        for (position, id, task, state, title) in [
            (
                1,
                "landing",
                "quest",
                "awaiting_owner",
                "private-outside-landing",
            ),
            (2, "done", "shipped", "landed", "private-outside-shipped"),
            (3, "review", "inside", "awaiting_owner", "Ready to review"),
            (4, "public", "peer", "landed", "Shipped a change"),
        ] {
            let landing = json!({"id":id,"project_id":"project","position":position,"task_id":task,"state":state,"lander":"owner",
                "worktree_project_id":format!("worktree-{task}"),"branch":format!("goblins/{task}"),"fingerprint":"test",
                "gate":{"id":"verify","argv":["true"]},"gate_id":"verify","head":"abc","title":title,"body":title});
            db.execute(
                "INSERT INTO merge_train_v1 VALUES(?1,'project',?2,?3,?4,?5)",
                rusqlite::params![id, position, task, state, landing.to_string()],
            )
            .unwrap();
        }
        let record = json!({"operation_id":"recorded","project_id":"project","branch":"goblins/work","head":"abc","gate_id":"verify",
            "fingerprint":"test","state":"failed","url":"https://example.invalid","auto":false,"fence":1,"created_at_ms":1});
        for kind in ["commit", "merge"] {
            db.execute(
                "INSERT INTO delivery_operations_v1 VALUES(?1,'project','recorded','digest',?2)",
                rusqlite::params![kind, record.to_string()],
            )
            .unwrap();
        }
        db.execute(
            "INSERT INTO ships_v1 VALUES('project','recorded','digest',?1)",
            [record.to_string()],
        )
        .unwrap();
    }
    let ssh = "/v2/projects/project/quick-connect/ssh";
    assert_eq!(f.owner("POST",ssh,Some(json!({"id":"host","label":"Test","hostname":"host.example","username":"worker","port":22}))).await.0,StatusCode::OK);
    let scope = goblins_core::bridge::BridgeScope {
        chat_id: "outside".into(),
        project_id: "project".into(),
        server_ids: Default::default(),
        browser_ids: Default::default(),
        read_only: false,
    };
    for (name, arguments) in [
        (
            "goblins_ask_for_key",
            json!({"id":"picture","provider":"openrouter","why":"private-outside-key"}),
        ),
        (
            "goblins_propose_graph",
            json!({"id":"plan","plan":{"id":"proposal","title":"private-outside-proposal","max_active":1,
            "nodes":[{"id":"work","task":{"project_id":"project","title":"work","instruction":"test","worker":{},"reviewer":{},"gate":{"argv":["true"]}}}]}}),
        ),
    ] {
        f.application
            .bridge
            .call(
                &scope,
                serde_json::from_value(json!({"name":name,"arguments":arguments})).unwrap(),
            )
            .await
            .unwrap();
    }
    let proposals = f.application.portfolio_queue.proposals().await.unwrap();
    let proposal = &proposals[0].id;
    for route in [
        "/v2/shows",
        "/v2/cards",
        "/v2/portfolio/proposals",
        "/v2/tasks",
        "/v2/tasks/inside/edits",
        "/v2/workflows/flow",
        "/v2/portfolio/plans",
        "/v2/merge-train/landing",
        "/v2/projects/project/speech",
        "/v2/mcp/operations?project_id=project",
        "/v2/mcp/servers/fixture/operations/completed?project_id=project",
        "/v2/approvals",
        "/v2/projects/project/context",
        "/v2/context/search?q=report",
        "/v2/questions",
        "/v2/projects/project/gates",
        "/v2/chats/outside",
        "/v2/away/report",
    ] {
        assert!(
            f.owner("GET", route, None)
                .await
                .1
                .to_string()
                .contains("private-outside-"),
            "{route}"
        );
    }
    f.application.github.read_through(Arc::new(ProjectGithub));
    assert!(
        Command::new("git")
            .current_dir(&project)
            .args([
                "remote",
                "add",
                "origin",
                "https://github.com/acme/atlas.git"
            ])
            .status()
            .unwrap()
            .success()
    );
    let router = goblinsd::phone::router(f.control.clone(), CancellationToken::new());
    let mut failures = Vec::new();
    let (status, _, edits) = f
        .phone("GET", "/v2/tasks/inside/edits", &phone.credential(), None)
        .await;
    use StatusCode as S;
    let overlaps = json_of(&edits)["overlaps"].as_array().unwrap().clone();
    if status != S::OK
        || overlaps.len() != 1
        || overlaps[0]["id"] != 2
        || overlaps[0].to_string().contains("private-outside-")
    {
        failures.push("mixed overlap or outside CEO reason visible".into());
    }
    let (status, _, choice) = f
        .phone(
            "POST",
            "/v2/portfolio/overlaps/2/decide",
            &phone.credential(),
            Some(json!({"continues":"inside","reason":"phone supplied text"})),
        )
        .await;
    let (_, saved) = f.owner("GET", "/v2/tasks/peer/edits", None).await;
    if status != S::OK
        || json_of(&choice)["overlap"]["decision"]["reason"] != "Chosen from the phone"
        || saved["overlaps"][0]["decision"]["reason"] != "Chosen from the phone"
    {
        failures.push("phone text stored as an owner reason".into());
    }
    let (_, desktop) = f.owner("GET", "/v2/cards", None).await;
    let reviews = desktop["cards"].as_array().unwrap();
    let review_hash = |task: &str| {
        reviews
            .iter()
            .find(|card| card["kind"] == "review" && card["task_id"] == task)
            .unwrap()["sha256"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let outside_hash = review_hash("quest");
    let inside_hash = review_hash("inside");
    assert!(
        reviews
            .iter()
            .any(|card| card["kind"] == "shipped" && card["task_id"] == "shipped")
    );
    let mut routes = OWNER_ROUTES
        .iter()
        .filter(|(method, path, reach)| {
            *reach != Reach::Denied
                || matches!(
                    (*method, *path),
                    (
                        "GET",
                        "/v2/mcp/servers/{id}/tools" | "/v2/projects/{id}/speech"
                    ) | (
                        "POST",
                        "/v2/mcp/servers/{id}/tools/{tool}"
                            | "/v2/browser/{id}/action"
                            | "/v2/approvals/{id}/decide"
                            | "/v2/projects/{id}/context"
                    )
                )
        })
        .map(|(method, path, _)| (method.to_string(), path.to_string()))
        .collect::<Vec<_>>();
    routes.extend(declared_routes("/api/"));
    routes.sort_by_key(|(method, path)| {
        (
            path != "/api/pair",
            method != "GET",
            path.ends_with("/logout"),
            path.ends_with("/cancel"),
            path.ends_with("/disconnect"),
        )
    });
    for (method, pattern) in routes {
        let (method, pattern) = (method.as_str(), pattern.as_str());
        let mut credentials = if pattern.starts_with("/api/") {
            vec![("cookie", mobile.as_str())]
        } else {
            phone.credential().to_vec()
        };
        let mut path = pattern.to_owned();
        let mut expected = S::OK;
        let mut body = None;
        match (method, pattern) {
            (
                "GET",
                "/v2/health"
                | "/v2/resources"
                | "/v2/workflows"
                | "/v2/sessions"
                | "/v2/doctor"
                | "/v2/agents"
                | "/v2/updates"
                | "/v2/acp/permissions"
                | "/v2/playbooks"
                | "/v2/portfolio/ceo"
                | "/v2/portfolio/proposals"
                | "/v2/portfolio/plans"
                | "/v2/orchestration/current"
                | "/v2/orchestration/history"
                | "/v2/orchestration/diagnostics"
                | "/v2/questions"
                | "/v2/tasks"
                | "/v2/git/pull-requests"
                | "/v2/git/issues"
                | "/v2/projects"
                | "/v2/catalog"
                | "/v2/dispatch/quotas"
                | "/v2/chats"
                | "/v2/approvals"
                | "/v2/shows"
                | "/v2/away"
                | "/v2/away/report"
                | "/v2/cards"
                | "/v2/environment"
                | "/v2/browsers/sites"
                | "/v2/updates/preference"
                | "/api/status",
            ) => {}
            ("GET", "/v2/acp/registry") => {}
            ("GET", "/v2/orchestration/stream") => path.push_str("?after=0"),
            ("GET", "/v2/agents/{id}" | "/v2/agents/{id}/models") => {
                path = pattern.replace("{id}", "fixture-agent")
            }
            ("GET", "/v2/workflows/{id}") | ("POST", "/v2/workflows/{id}/cancel") => {
                path = pattern.replace("{id}", "flow")
            }
            (
                "GET",
                "/v2/sessions/{id}" | "/v2/sessions/{id}/read" | "/v2/sessions/{id}/events/stream",
            ) => {
                path = pattern.replace("{id}", "shell");
                expected = S::FORBIDDEN;
            }
            ("GET", "/v2/sessions/{id}/terminal/ws") => {
                let (status, ticket) = f
                    .owner(
                        "POST",
                        "/v2/sessions/shell/terminal/ticket",
                        Some(json!({"cols":80,"rows":24})),
                    )
                    .await;
                assert_eq!(status, S::OK);
                let (head, _) = tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    open_terminal(port, "shell", ticket["ticket"].as_str().unwrap()),
                )
                .await
                .unwrap();
                assert!(head.starts_with("HTTP/1.1 400 "));
                continue;
            }
            (
                "POST",
                "/v2/sessions/{id}/send"
                | "/v2/sessions/{id}/interrupt"
                | "/v2/sessions/{id}/kill"
                | "/v2/sessions/{id}/operations/{operation}/acknowledge"
                | "/v2/sessions/{id}/terminal/ticket",
            ) => {
                path = pattern
                    .replace("{id}", "shell")
                    .replace("{operation}", "lost");
                expected = S::FORBIDDEN;
                body = Some(match pattern.rsplit('/').next().unwrap() {
                    "send" => json!({"operation_id":"send","text":"hello"}),
                    "interrupt" | "kill" => json!({"operation_id":"stop"}),
                    "acknowledge" => json!({"note":"Checked"}),
                    "ticket" => json!({"cols":80,"rows":24}),
                    _ => unreachable!(),
                });
            }
            ("GET", "/v2/projects/{id}/speech") => {
                path = pattern.replace("{id}", "project");
                expected = S::FORBIDDEN;
            }
            (
                "GET",
                "/v2/projects/{id}/task-skills"
                | "/v2/projects/{id}/rules"
                | "/v2/projects/{id}/quick-connect/ssh"
                | "/v2/projects/{id}/quick-connect/workers"
                | "/v2/projects/{id}/files"
                | "/v2/projects/{id}/changes"
                | "/v2/projects/{id}/context"
                | "/v2/projects/{id}/worktrees"
                | "/v2/projects/{id}/gates"
                | "/v2/projects/{id}/environment",
            ) => path = pattern.replace("{id}", "project"),
            ("GET", "/v2/projects/{id}/file") => {
                path = "/v2/projects/project/file?path=notes.txt".into()
            }
            ("GET", "/v2/projects/{id}/image") => {
                path = "/v2/projects/project/image?path=picture.jpg".into()
            }
            ("GET", "/v2/projects/{id}/repository-index") => {
                path = "/v2/projects/project/repository-index?q=report".into()
            }
            ("GET", "/v2/context/search") => path.push_str("?q=report"),
            ("GET", "/v2/projects/{id}/gates/{gate}") => {
                path = "/v2/projects/project/gates/verify".into()
            }
            (
                "GET",
                "/v2/projects/{id}/commit/{operation}"
                | "/v2/projects/{id}/merge/{operation}"
                | "/v2/projects/{id}/ship/{operation}",
            ) => {
                path = pattern
                    .replace("{id}", "project")
                    .replace("{operation}", "recorded")
            }
            ("GET", "/v2/git/pull-requests/{project}/{number}") => {
                path = "/v2/git/pull-requests/project/1".into()
            }
            ("GET", "/v2/git/pull-requests/{project}/{number}/file") => {
                path = format!(
                    "/v2/git/pull-requests/project/1/file?path=notes.txt&head={}",
                    "a".repeat(40)
                )
            }
            ("GET", "/v2/mcp/operations") => path.push_str("?project_id=project"),
            ("GET", "/v2/mcp/servers/{id}/operations/{operation}") => {
                path = "/v2/mcp/servers/fixture/operations/completed?project_id=project".into()
            }
            ("GET", "/v2/mcp/servers/{id}/tools") => {
                path = "/v2/mcp/servers/fixture/tools?project_id=project".into();
                expected = S::FORBIDDEN;
            }
            ("POST", "/v2/mcp/servers/{id}/tools/{tool}") => {
                path = "/v2/mcp/servers/fixture/tools/echo".into();
                body = Some(
                    json!({"project_id":"project","operation_id":"phone-call","approved":true,"arguments":{"text":"test"}}),
                );
                expected = S::FORBIDDEN;
            }
            ("POST", "/v2/mcp/servers/{id}/disconnect") => {
                path = "/v2/mcp/servers/fixture/disconnect".into()
            }
            ("POST", "/v2/approvals/{id}/decide") => {
                path = "/v2/approvals/pending/decide".into();
                body = Some(json!({"project_id":"project","server_id":"fixture","approve":true}));
                expected = S::FORBIDDEN;
            }
            ("POST", "/v2/browser/{id}/action") => {
                path = "/v2/browser/browser/action".into();
                body = Some(
                    json!({"project_id":"project","operation_id":"browser-call","approved":true,"action":"snapshot"}),
                );
                expected = S::FORBIDDEN;
            }
            ("POST", "/v2/projects/{id}/context") => {
                path = "/v2/projects/project/context".into();
                body = Some(
                    json!({"id":"from-phone","title":"Report","body":"Pinned message","pinned":true}),
                );
                expected = S::FORBIDDEN;
            }
            ("GET", "/v2/shows/pictures/{sha256}" | "/v2/browsers/sites/pictures/{sha256}") => {
                path = pattern.replace("{sha256}", &digest)
            }
            ("PUT", "/v2/shows/quiet") => body = Some(json!({"quiet":true})),
            ("POST", "/v2/projects/{id}/speech") => {
                path = "/v2/projects/project/speech".into();
                credentials.push(("content-type", "audio/wav"));
                expected = S::BAD_REQUEST;
            }
            ("POST", "/v2/projects/{id}/speech/{entry}/delete") => {
                path = format!("/v2/projects/project/speech/{recording}/delete")
            }
            ("POST", "/v2/projects/{id}/worktrees") => {
                path = "/v2/projects/project/worktrees".into();
                body = Some(json!({"id":"extra","base":"HEAD"}));
            }
            ("POST", "/v2/projects/{id}/rules/decisions") => {
                path = "/v2/projects/project/rules/decisions".into();
                for (hash, result) in [
                    ("1".repeat(64), S::FORBIDDEN),
                    (inside_hash.clone(), S::OK),
                    (inside_hash.clone(), S::FORBIDDEN),
                ] {
                    let (actual, _, _) = through(
                        &router,
                        method,
                        &path,
                        &credentials,
                        Some(json!({"sha256":hash})),
                    )
                    .await;
                    if actual != result {
                        failures.push(format!("rule decision expected {result} got {actual}"));
                    }
                }
                body = Some(json!({"sha256":outside_hash}));
                expected = S::FORBIDDEN;
            }
            ("POST", "/v2/projects/{id}/repository-index") => {
                path = pattern.replace("{id}", "project")
            }
            ("POST", "/v2/projects/{id}/repository-index/semantic") => {
                path = pattern.replace("{id}", "project");
                expected = S::BAD_REQUEST;
            }
            ("POST", "/v2/projects/{id}/quick-connect/ssh/{host}/open") => {
                path = "/v2/projects/project/quick-connect/ssh/host/open".into();
                body = Some(json!({"operation_id":format!("ssh-{}",uuid::Uuid::new_v4())}));
            }
            ("POST", "/v2/projects/{id}/gates/{gate}/cancel") => {
                path = "/v2/projects/project/gates/verify/cancel".into();
                body = Some(json!({"operation_id":"cancel-gate"}));
            }
            (
                "POST",
                "/v2/projects/{id}/commit" | "/v2/projects/{id}/merge" | "/v2/projects/{id}/ship",
            ) => {
                path = pattern.replace("{id}", "project");
                body = Some(match pattern.rsplit('/').next().unwrap() {
                    "commit" => {
                        json!({"operation_id":"recorded","branch":"goblins/task","message":"Commit","expected_fingerprint":"1".repeat(64)})
                    }
                    "merge" => {
                        json!({"operation_id":"recorded","ship_operation_id":"recorded","gate_id":"verify","expected_head":"1".repeat(40)})
                    }
                    "ship" => {
                        json!({"operation_id":"recorded","gate_id":"verify","title":"Task","body":"Summary","draft":true})
                    }
                    _ => unreachable!(),
                });
                expected = S::BAD_REQUEST;
            }
            ("POST", "/v2/route") => {
                body = Some(
                    json!({"project_dir":project,"selection":{"mode":"explicit","profile_id":"goblin"}}),
                )
            }
            ("GET", "/v2/chats/{id}") => path = "/v2/chats/outside".into(),
            (
                "GET",
                "/v2/chats/{id}/takeovers"
                | "/v2/chats/{id}/turns/{turn}/events"
                | "/v2/chats/{id}/turns/{turn}/agui",
            ) => {
                path = pattern
                    .replace("{id}", "outside")
                    .replace("{turn}", "first");
                expected = S::FORBIDDEN;
            }
            ("POST", "/v2/chats") => {
                body = Some(
                    json!({"id":"outside","project_id":"project","selection":{"mode":"explicit","profile_id":"goblin"},"sandbox":{"mode":"outside_sandbox"}}),
                );
                expected = S::FORBIDDEN;
            }
            (
                "POST",
                "/v2/chats/{id}/turns/{turn}/cancel" | "/v2/chats/{id}/takeovers/{takeover}/cancel",
            ) => {
                path = pattern
                    .replace("{id}", "outside")
                    .replace("{turn}", "first")
                    .replace("{takeover}", "taken");
                body = Some(json!({"operation_id":"stop"}));
            }
            (
                "POST",
                "/v2/chats/{id}/turns"
                | "/v2/chats/{id}/queue"
                | "/v2/chats/{id}/turns/{turn}/steer"
                | "/v2/chats/{id}/queue/{message}"
                | "/v2/chats/{id}/commands"
                | "/v2/chats/{id}/permission-mode"
                | "/v2/chats/{id}/turns/{turn}/permissions/{request}"
                | "/v2/chats/{id}/takeover",
            ) => {
                path = pattern
                    .replace("{id}", "outside")
                    .replace("{turn}", "first")
                    .replace("{message}", "later")
                    .replace("{request}", &uuid::Uuid::new_v4().to_string());
                expected = S::FORBIDDEN;
                body = Some(match pattern.rsplit('/').next().unwrap() {
                    "turns" | "queue" | "steer" => json!({"id":"from-phone","text":"change"}),
                    "{message}" => json!({"action":"edit","expected_revision":1,"text":"change"}),
                    "commands" => json!({"id":"command","command":"echo hello"}),
                    "permission-mode" => json!({"mode":"supervised"}),
                    "{request}" => json!({"option_index":0}),
                    "takeover" => json!({"operation_id":"take"}),
                    _ => unreachable!(),
                });
            }
            ("POST", "/v2/portfolio/ceo/start") => {
                body = Some(json!({"project_id":"project","chat_id":"outside"}));
                expected = S::FORBIDDEN;
            }
            ("POST", "/v2/agui") => {
                body = Some(
                    json!({"threadId":"outside","runId":"next","messages":[{"role":"user","id":"question","content":"hello"}]}),
                );
                expected = S::FORBIDDEN;
            }
            (
                "POST",
                "/v2/projects/{project}/questions/{id}/answer"
                | "/api/projects/{project}/questions/{id}/answer",
            ) => {
                path = pattern
                    .replace("{project}", "project")
                    .replace("{id}", &question);
                body = Some(json!({"kind":"choice","index":0}));
                expected = S::FORBIDDEN;
            }
            ("GET", "/v2/tasks/{id}" | "/v2/tasks/{id}/checks" | "/v2/tasks/{id}/edits") => {
                path = pattern.replace("{id}", "quest");
                expected = S::FORBIDDEN;
            }
            ("POST", "/v2/tasks/{id}/resume") => {
                path = "/v2/tasks/quest/resume".into();
                body = Some(json!({"instruction":"change"}));
                expected = S::FORBIDDEN;
            }
            ("POST", "/v2/tasks/{id}/land") => {
                path = "/v2/tasks/quest/land".into();
                body = Some(json!({"id":"land"}));
                expected = S::FORBIDDEN;
            }
            ("POST", "/v2/tasks/{id}/cancel") => {
                path = "/v2/tasks/quest/cancel".into();
                body = Some(json!({"operation_id":"stop-task"}));
            }
            ("GET", "/v2/merge-train") => path.push_str("?project=project"),
            ("GET", "/v2/merge-train/{id}") | ("POST", "/v2/merge-train/{id}/remove") => {
                path = pattern.replace("{id}", "landing");
                expected = S::FORBIDDEN;
            }
            ("POST", "/v2/portfolio/overlaps/{id}/decide") => {
                path = "/v2/portfolio/overlaps/1/decide".into();
                body = Some(json!({"continues":"inside","reason":"Continue"}));
                expected = S::FORBIDDEN;
            }
            ("GET", "/v2/portfolio/proposals/{id}") => {
                path = pattern.replace("{id}", proposal);
                expected = S::FORBIDDEN;
            }
            ("POST", "/v2/portfolio/proposals/{id}/approve") => {
                path = pattern.replace("{id}", proposal);
                body = Some(json!({"revision":1}));
                expected = S::FORBIDDEN;
            }
            ("POST", "/v2/portfolio/proposals/{id}/decline") => {
                path = pattern.replace("{id}", proposal);
                body = Some(json!({"revision":1,"note":"Review later"}));
            }
            ("POST", "/v2/portfolio/plans/{id}/stop") => path = pattern.replace("{id}", "roadmap"),
            ("POST", "/v2/away/on" | "/v2/away/off") => {}
            ("POST", "/v2/away/decisions/{seq}/change") => {
                path = pattern.replace("{seq}", &decision_seq.to_string());
                body = Some(json!({"text":"Review later"}));
            }
            ("POST", "/api/pair") => {
                mobile = f.pair_mobile("/v2/mobile/pairing/ceo").await;
                continue;
            }
            ("GET", "/api/ceo" | "/api/ceo/turns/{id}/messages") => {
                path = pattern.replace("{id}", "first");
                expected = S::FORBIDDEN;
            }
            ("POST", "/api/ceo/turns" | "/api/ceo/queue" | "/api/ceo/turns/{id}/steer") => {
                path = pattern.replace("{id}", "first");
                body = Some(json!({"id":"from-phone","text":"change"}));
                expected = S::FORBIDDEN;
            }
            ("POST", "/api/ceo/queue/{id}") => {
                path = pattern.replace("{id}", "later");
                body = Some(json!({"action":"edit","expected_revision":1,"text":"change"}));
                expected = S::FORBIDDEN;
            }
            ("POST", "/api/logout") => {}
            _ => panic!("missing phone case for {method} {pattern}"),
        }
        assert!(!path.contains('{'), "{method} {pattern}");
        let (status, headers, reply) = through(&router, method, &path, &credentials, body).await;
        let text = String::from_utf8_lossy(&reply);
        let has_content = [
            "private-outside-",
            "fixture output",
            r#"["/bin/echo","shell"]"#,
        ]
        .iter()
        .any(|marker| text.contains(marker));
        let is_stream = headers
            .get("content-type")
            .is_some_and(|value| value.as_bytes().starts_with(b"text/event-stream"));
        if pattern == "/v2/projects/{id}/repository-index/semantic"
            && !text.contains("local embeddings are not configured")
        {
            failures.push("semantic index did not reach the unconfigured embedder".into());
        }
        if status != expected || has_content || is_stream != (pattern == "/v2/orchestration/stream")
        {
            failures.push(format!(
                "{method} {pattern} expected {expected} got {status} content={has_content}"
            ));
        }
        if method == "GET" {
            let data = json_of(&reply);
            match pattern {
                "/v2/cards" => {
                    let cards = data["cards"].as_array().unwrap();
                    if !cards
                        .iter()
                        .any(|card| card["kind"] == "review" && card["sha256"] == inside_hash)
                        || !cards
                            .iter()
                            .any(|card| card["kind"] == "shipped" && card["task_id"] == "peer")
                        || text.contains(&outside_hash)
                    {
                        failures
                            .push("phone did not get exactly the contained landing cards".into());
                    }
                }
                "/v2/approvals"
                | "/v2/mcp/operations"
                | "/v2/mcp/servers/{id}/operations/{operation}" => {
                    let records = match pattern {
                        "/v2/approvals" => {
                            data["approvals"].as_array().cloned().unwrap_or_default()
                        }
                        "/v2/mcp/operations" => {
                            data["operations"].as_array().cloned().unwrap_or_default()
                        }
                        _ => vec![data["operation"].clone()],
                    };
                    let count = if pattern == "/v2/mcp/operations" {
                        2
                    } else {
                        1
                    };
                    if records.len() != count
                        || records.iter().any(|r| {
                            r.as_object().is_none_or(|object| object.len() != 4)
                                || r["server_id"] != "fixture"
                                || r["tool"] != "echo"
                                || !r["state"].is_string()
                                || !r["created_at_ms"].is_number()
                        })
                    {
                        failures.push(format!("{pattern} must return only status"));
                    }
                }
                "/v2/projects/{id}/context" | "/v2/context/search" => {
                    let authors = data["entries"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|note| note["id"].as_str().unwrap())
                        .collect::<BTreeSet<_>>();
                    if authors != BTreeSet::from(["owner", "writer"]) {
                        failures.push(format!("{pattern} must show only visible notes"));
                    }
                }
                "/v2/git/pull-requests/{project}/{number}/file" => {
                    assert_eq!(data["content"], "report")
                }
                "/v2/git/pull-requests/{project}/{number}" => {
                    assert_eq!(data["page"]["row"]["number"], 1, "{data}")
                }
                "/v2/acp/registry" => assert_eq!(data["agents"][0]["id"], "fixture-agent"),
                "/v2/orchestration/stream" => assert!(text.contains("observations")),
                _ => {}
            }
        }
    }
    let operations = f.application.mcp.operations("project").await.unwrap();
    let notes = f.application.projects.context("project").await.unwrap();
    if operations.len() != 2 || !operations.iter().any(|op| op.state == "awaiting_approval") {
        failures.push("phone changed MCP operations".into());
    }
    if notes.iter().any(|note| note.id == "from-phone") {
        failures.push("phone wrote a pinned owner note".into());
    }
    let decision = f
        .application
        .questions
        .decision("project".into(), question)
        .await
        .unwrap();
    let queued = f
        .application
        .chats
        .status("outside")
        .await
        .unwrap()
        .message_queue;
    f.application.phone.stop().await;

    assert!(failures.is_empty(), "{failures:?}");
    assert_eq!(decision, None);
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].text, "private-outside-later");
}

#[tokio::test]
async fn a_phone_cannot_answer_a_question_from_an_unconfined_goblin() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    let cookie = f.pair_mobile("/v2/mobile/pairing").await;
    f.outside_chat().await;
    f.application
        .bridge
        .call(
            &goblins_core::bridge::BridgeScope {
                chat_id: "outside".into(),
                project_id: "project".into(),
                server_ids: Default::default(),
                browser_ids: Default::default(),
                read_only: false,
            },
            serde_json::from_value(json!({"name":"goblins_ask_owner","arguments":{
                "id":"ship","prompt":"Ship the release?","choices":["Yes","No"]
            }}))
            .unwrap(),
        )
        .await
        .unwrap();
    let (_, cards) = f.owner("GET", "/v2/questions", None).await;
    let id = cards["questions"][0]["id"].as_str().unwrap();
    let path = format!("/projects/project/questions/{id}/answer");
    let answer = json!({"kind":"custom","text":"Wait for review"});

    let paired = f
        .phone(
            "POST",
            &format!("/v2{path}"),
            &phone.credential(),
            Some(answer.clone()),
        )
        .await
        .0;
    let mobile = f
        .phone(
            "POST",
            &format!("/api{path}"),
            &[("cookie", &cookie)],
            Some(answer),
        )
        .await
        .0;
    let before = f
        .application
        .questions
        .decision("project".into(), id.into())
        .await
        .unwrap();
    let desktop = f
        .owner(
            "POST",
            &format!("/v2{path}"),
            Some(json!({"kind":"choice","index":1})),
        )
        .await
        .0;
    let correction = json!({"expected_revision":1,"correction":"Wait until tomorrow"});
    let corrected = f
        .phone(
            "POST",
            &format!("/v2{path}"),
            &phone.credential(),
            Some(correction.clone()),
        )
        .await
        .0;
    let legacy = f
        .phone(
            "POST",
            &format!("/api{path}"),
            &[("cookie", &cookie)],
            Some(correction.clone()),
        )
        .await
        .0;
    let history = f.owner("GET", "/v2/questions", None).await.1;
    let desktop_correction = f
        .owner("POST", &format!("/v2{path}"), Some(correction))
        .await
        .0;
    f.application.phone.stop().await;

    assert_eq!([corrected, legacy], [StatusCode::FORBIDDEN; 2]);
    assert!(history["questions"][0].get("corrections").is_none());
    assert_eq!(desktop_correction, StatusCode::OK);
    assert_eq!([paired, mobile], [StatusCode::FORBIDDEN; 2]);
    assert_eq!(before, None);
    assert_eq!(desktop, StatusCode::OK);
}

#[tokio::test]
async fn a_phone_answer_and_a_different_desktop_answer_record_once() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    f.assign_ceo().await;
    let (status, asked) = f.ceo_asks("ship").await;
    assert_eq!(status, StatusCode::OK, "{asked}");
    let (_, questions) = f.owner("GET", "/v2/questions", None).await;
    let id = questions["questions"][0]["id"].as_str().unwrap();
    let answer = &format!("/v2/projects/project/questions/{id}/answer");
    let phone_client = json!({"client": "phone", "device_id": phone.id});

    let (on_phone, _, phone_reply) = f
        .phone(
            "POST",
            answer,
            &phone.credential(),
            Some(json!({"kind":"choice","index":0})),
        )
        .await;
    let (different, different_reply) = f
        .owner("POST", answer, Some(json!({"kind":"choice","index":1})))
        .await;
    let (same, same_reply) = f
        .owner("POST", answer, Some(json!({"kind":"choice","index":0})))
        .await;
    let (_, cards) = f.owner("GET", "/v2/questions", None).await;

    assert_eq!(
        on_phone,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&phone_reply)
    );
    assert_eq!(json_of(&phone_reply)["decided_by"], phone_client);
    assert_eq!(different, StatusCode::BAD_REQUEST, "{different_reply}");
    assert!(
        different_reply["error"]
            .as_str()
            .unwrap()
            .contains("another decision was already recorded")
    );
    assert_eq!(same, StatusCode::OK, "{same_reply}");
    assert_eq!(same_reply["decided_by"], phone_client);
    let card = &cards["questions"][0];
    assert_eq!(card["answer"], json!({"kind":"choice","index":0}));
    assert_eq!(card["decided_by"], phone_client);
    f.application.phone.stop().await;
}

#[tokio::test]
async fn a_phone_and_desktop_correction_append_once_to_the_asking_chat() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    f.assign_ceo().await;
    assert_eq!(f.ceo_asks("ship-it").await.0, StatusCode::OK);
    let (_, cards) = f.owner("GET", "/v2/questions", None).await;
    let question = &cards["questions"][0];
    let path = format!(
        "/v2/projects/project/questions/{}/answer",
        question["id"].as_str().unwrap()
    );
    let original = json!({"kind":"choice","index":1});
    assert_eq!(
        f.owner("POST", &path, Some(original.clone())).await.0,
        StatusCode::OK
    );
    let correction = |text: &str| json!({"expected_revision":1,"correction":text});
    let credential = phone.credential();
    let ((mobile, _, _), (desktop, _)) = tokio::join!(
        f.phone("POST", &path, &credential, Some(correction("Ship Monday"))),
        f.owner("POST", &path, Some(correction("Ship Tuesday")))
    );
    assert_ne!(
        mobile.is_success(),
        desktop.is_success(),
        "{mobile} {desktop}"
    );
    let winner = if mobile.is_success() {
        "Ship Monday"
    } else {
        "Ship Tuesday"
    };
    assert_eq!(
        f.owner("POST", &path, Some(correction(winner))).await.0,
        StatusCode::OK
    );
    let (_, _, history) = f.phone("GET", "/v2/questions", &credential, None).await;
    let card = &json_of(&history)["questions"][0];
    assert_eq!(card["answer"], original);
    assert_eq!(card["corrections"].as_array().unwrap().len(), 1);
    assert_eq!(card["corrections"][0]["text"], winner);
    let chat = f.application.chats.status("ceo").await.unwrap();
    assert_eq!(
        chat.message_queue
            .iter()
            .filter(|message| message.text.contains(winner))
            .count(),
        1
    );
    let second = json!({"expected_revision":2,"correction":"Wait for review"});
    assert_eq!(
        f.phone("POST", &path, &credential, Some(second)).await.0,
        StatusCode::OK
    );
    assert!(
        !f.owner("POST", &path, Some(correction("Stale")))
            .await
            .0
            .is_success()
    );
    f.application.phone.stop().await;
}

#[tokio::test]
async fn an_attached_answer_requires_the_asking_chats_upload_and_is_delivered_once() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    f.assign_ceo().await;
    let other = json!({"id":"other","project_id":"project","selection":{"mode":"explicit","profile_id":"ceo"}});
    assert!(
        f.owner("POST", "/v2/chats", Some(other))
            .await
            .0
            .is_success()
    );
    assert_eq!(f.ceo_asks("ship-it").await.0, StatusCode::OK);
    let (_, cards) = f.owner("GET", "/v2/questions", None).await;
    let question = &cards["questions"][0];
    assert_eq!(question["chat_id"], "ceo");
    let path = format!(
        "/v2/projects/project/questions/{}/answer",
        question["id"].as_str().unwrap()
    );
    let upload = |chat| {
        f.application
            .attachments
            .upload(chat, "project", "draft", "notes.txt", b"release notes")
    };
    let file = upload("other").await.unwrap();
    let attached = json!({"answer":{"kind":"custom","text":"See notes"},"attachments":[file.id]});
    assert!(
        !f.owner("POST", &path, Some(attached.clone()))
            .await
            .0
            .is_success()
    );
    upload("ceo").await.unwrap();
    let picture = f
        .application
        .attachments
        .upload(
            "ceo",
            "project",
            "shot",
            "login.png",
            b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x03\x08\x06\0\0\0\0\0\0\0",
        )
        .await
        .unwrap();
    let attached =
        json!({"answer":{"kind":"custom","text":"See notes"},"attachments":[file.id,picture.id]});
    let mut oversized = attached.clone();
    oversized["attachments"] = json!(vec![picture.id.clone(); 9]);
    assert_eq!(
        f.owner("POST", &path, Some(oversized)).await.0,
        StatusCode::BAD_REQUEST
    );
    assert!(
        !f.phone("POST", &path, &phone.credential(), Some(attached.clone()))
            .await
            .0
            .is_success()
    );
    for _ in 0..2 {
        assert_eq!(
            f.owner("POST", &path, Some(attached.clone())).await.0,
            StatusCode::OK
        );
    }
    assert!(
        !f.owner("POST", &path, Some(attached["answer"].clone()))
            .await
            .0
            .is_success()
    );
    let chat = f.application.chats.status("ceo").await.unwrap();
    assert_eq!(chat.message_queue.len(), 1);
    assert_eq!(
        chat.message_queue[0].attachments,
        [file.id, picture.id.clone()]
    );
    assert!(
        f.application
            .attachments
            .picture("other", "project", &picture.id)
            .await
            .unwrap()
            .is_none()
    );
    let stolen = json!({"id":"foreign","text":"Read","attachments":[picture.id]});
    assert_eq!(
        f.owner("POST", "/v2/chats/other/queue", Some(stolen))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert!(
        f.application
            .chats
            .status("other")
            .await
            .unwrap()
            .message_queue
            .is_empty()
    );
    f.application.phone.stop().await;
}

#[tokio::test]
async fn a_phone_queuing_a_ceo_message_during_shutdown_gets_a_conflict() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    f.register_project().await;
    f.assign_ceo().await;
    let (issued, ticket) = f
        .owner(
            "POST",
            "/v2/mobile/pairing/ceo",
            Some(json!({"label":"Phone","project_ids":["project"]})),
        )
        .await;
    assert_eq!(issued, StatusCode::OK);
    let (paired, headers, _) = f
        .phone(
            "POST",
            "/api/pair",
            &[],
            Some(json!({"code":ticket["ticket"]["code"]})),
        )
        .await;
    assert_eq!(paired, StatusCode::OK);
    let cookie = headers["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    f.application.engine_stop.stop_after_tick().await;
    let message = json!({"id":"mobile-stop","text":"Continue the backlog"});

    let (status, _, body) = f
        .phone(
            "POST",
            "/api/ceo/queue",
            &[("cookie", cookie)],
            Some(message.clone()),
        )
        .await;
    let (owner_status, _) = f.owner("POST", "/v2/chats/ceo/queue", Some(message)).await;
    f.application.phone.stop().await;

    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(json_of(&body)["error"], "engine is stopping");
    assert_eq!(owner_status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn phone_and_legacy_mobile_requests_in_flight_finish_during_shutdown() {
    let f = Fixture::new().await;
    let port = f.set_up_phone().await;
    f.register_project().await;
    let mut requests = Vec::new();
    for (owner, gateway, field) in [
        ("/v2/phone/pairing", "/v2/device/pair", "pairing"),
        ("/v2/mobile/pairing", "/api/pair", "ticket"),
    ] {
        let mut input = json!({"label":"Phone"});
        if field == "ticket" {
            input["project_ids"] = json!(["project"]);
        }
        let (status, ticket) = f.owner("POST", owner, Some(input)).await;
        assert_eq!(status, StatusCode::OK);
        let body = json!({"code":ticket[field]["code"]}).to_string();
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        let request = format!(
            "POST {gateway} HTTP/1.1\r\nHost: {PHONE_HOST}\r\nOrigin: {PHONE_ORIGIN}\r\nContent-Type: application/json\r\nExpect: 100-continue\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let head = tokio::time::timeout(std::time::Duration::from_secs(5), read_head(&mut stream))
            .await
            .unwrap();
        assert!(head.starts_with("HTTP/1.1 100"));
        requests.push((stream, body, gateway));
    }

    let (stopped, answer) = f.owner("POST", "/v2/engine/stop-if-quiet", None).await;
    f.application.phone.stop().await;

    assert_eq!(stopped, StatusCode::OK, "{answer}");
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_err()
    );
    for (mut stream, body, gateway) in requests {
        stream.write_all(body.as_bytes()).await.unwrap();
        let head = tokio::time::timeout(std::time::Duration::from_secs(5), read_head(&mut stream))
            .await
            .unwrap();
        assert!(head.starts_with("HTTP/1.1 200"), "{gateway} did not finish");
    }
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        f.application.engine_stop.drain(),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn a_phone_request_that_never_sends_its_body_does_not_delay_a_quiet_stop() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    let router = goblinsd::phone::router(f.control.clone(), CancellationToken::new());
    let endless = |path: &str, headers: &[(&str, &str)]| {
        let mut request = Request::builder()
            .method("POST")
            .uri(path)
            .header("Host", PHONE_HOST)
            .header("Origin", PHONE_ORIGIN)
            .header("Content-Type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request
            .body(Body::from_stream(futures_util::stream::pending::<
                Result<axum::body::Bytes, std::io::Error>,
            >()))
            .unwrap()
    };
    let unpaired = endless("/v2/device/pair", &[]);
    let paired = endless(
        "/v2/projects/project/questions/ship/answer",
        &phone.credential(),
    );
    let (first, second) = (router.clone(), router);
    let held = [
        tokio::spawn(async move { first.oneshot(unpaired).await }),
        tokio::spawn(async move { second.oneshot(paired).await }),
    ];
    tokio::task::yield_now().await;

    let stopped = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        f.owner("POST", "/v2/engine/stop-if-quiet", None),
    )
    .await;

    let (status, answer) = stopped.expect("the stop does not wait for bodies that never come");
    assert_eq!(status, StatusCode::OK, "{answer}");
    for request in held {
        request.abort();
    }
    f.application.phone.stop().await;
}

#[tokio::test]
async fn a_repeated_answer_after_a_lost_reply_wakes_the_ceo_once() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    f.assign_ceo().await;
    let (status, asked) = f.ceo_asks("ship-it").await;
    assert_eq!(status, StatusCode::OK, "{asked}");
    f.application.tick().await.unwrap();
    let (_, cards) = f.owner("GET", "/v2/questions", None).await;
    let card = cards["questions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|card| card["prompt"] == "Ship the release?")
        .unwrap()
        .clone();
    let answer = format!(
        "/v2/projects/{}/questions/{}/answer",
        card["project_id"].as_str().unwrap(),
        card["id"].as_str().unwrap()
    );
    let told = "The owner answered your question ship-it.";

    let mut replies = Vec::new();
    for _ in 0..2 {
        replies.push(
            f.phone(
                "POST",
                &answer,
                &phone.credential(),
                Some(json!({"kind":"choice","index":0})),
            )
            .await
            .0,
        );
    }
    for _ in 0..3 {
        f.application.tick().await.unwrap();
    }
    let woken = f.wakes_naming(told).await;
    replies.push(
        f.phone(
            "POST",
            &answer,
            &phone.credential(),
            Some(json!({"kind":"choice","index":0})),
        )
        .await
        .0,
    );
    for _ in 0..3 {
        f.application.tick().await.unwrap();
    }
    let woken_after_another_repeat = f.wakes_naming(told).await;
    let (_, after) = f.owner("GET", "/v2/questions", None).await;
    let answered = after["questions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|answered| answered["id"] == card["id"])
        .unwrap()
        .clone();

    assert!(
        replies.iter().all(|status| *status == StatusCode::OK),
        "{replies:?}"
    );
    assert_eq!(woken, 1);
    assert_eq!(woken_after_another_repeat, 1);
    assert_eq!(
        answered["decided_by"],
        json!({"client":"phone","device_id":phone.id})
    );
    f.application.phone.stop().await;
}

#[tokio::test]
async fn a_request_through_funnel_is_refused() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let funnel = [("Tailscale-Funnel-Request", "?1")];

    let mut refusals = Vec::new();
    for (method, path, body) in [
        ("GET", "/v2/health", None),
        ("GET", "/", None),
        (
            "POST",
            "/v2/device/pair",
            Some(json!({"code": "0".repeat(12)})),
        ),
    ] {
        let (status, _, reply) = f.phone(method, path, &funnel, body).await;
        refusals.push((path, status, reply));
    }
    let (inside, _, _) = f.phone("GET", "/v2/health", &[], None).await;

    for (path, status, reply) in refusals {
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
        assert!(is_refusal(status, &reply), "{path}");
    }
    assert_eq!(inside, StatusCode::OK);
    f.application.phone.stop().await;
}

#[tokio::test]
async fn junk_elsewhere_cannot_refuse_a_pairing_attempt_and_pairing_has_its_own_budget() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let (_, issued) = f
        .owner("POST", "/v2/phone/pairing", Some(json!({"label": "Pixel"})))
        .await;
    let code = issued["pairing"]["code"].as_str().unwrap().to_owned();
    let listener = goblinsd::phone::router(f.control.clone(), CancellationToken::new());
    let junk_code = format!(
        "{}{}",
        if code.starts_with('Z') { 'Y' } else { 'Z' },
        &code[1..]
    );

    for _ in 0..60 {
        through(&listener, "GET", "/v2/health", &[], None).await;
    }
    let (elsewhere_refused, elsewhere_headers, elsewhere_body) =
        through(&listener, "GET", "/v2/health", &[], None).await;
    let (paired, _, _) = through(
        &listener,
        "POST",
        "/v2/device/pair",
        &[],
        Some(json!({"code": code})),
    )
    .await;
    let budget = goblinsd::phone::router(f.control.clone(), CancellationToken::new());
    let mut junk = Vec::new();
    for _ in 0..10 {
        junk.push(
            through(
                &budget,
                "POST",
                "/v2/device/pair",
                &[],
                Some(json!({"code": junk_code.clone()})),
            )
            .await
            .0,
        );
    }
    let (over_budget, budget_headers, budget_body) = through(
        &budget,
        "POST",
        "/v2/device/pair",
        &[],
        Some(json!({"code": junk_code})),
    )
    .await;

    assert_eq!(elsewhere_refused, StatusCode::TOO_MANY_REQUESTS);
    assert!(elsewhere_headers.contains_key("retry-after"));
    assert!(json_of(&elsewhere_body)["retry_after_seconds"].is_u64());
    assert_eq!(paired, StatusCode::OK);
    assert!(
        junk.iter()
            .all(|status| *status == StatusCode::UNAUTHORIZED)
    );
    assert_eq!(over_budget, StatusCode::TOO_MANY_REQUESTS);
    let wait: u64 = budget_headers["retry-after"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&wait), "{wait}");
    assert_eq!(json_of(&budget_body)["retry_after_seconds"], wait);
    f.application.phone.stop().await;
}

#[tokio::test]
async fn a_saved_row_that_no_longer_validates_is_reported_and_the_engine_still_starts() {
    let f = Fixture::new().await;
    let port = f.set_up_phone().await;
    f.application.phone.stop().await;
    rusqlite::Connection::open(f.root.path().join("state/state.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE phone_listener_v1 SET origin='http://box.example.ts.net'",
            [],
        )
        .unwrap();

    let f = f.restart().await;
    let (_, report) = f.owner("GET", "/v2/phone", None).await;

    let listener = &report["listener"];
    assert_eq!(listener["running"], false);
    assert_eq!(listener["port"], DEFAULT_PORT);
    assert!(
        listener["problem"]
            .as_str()
            .is_some_and(|problem| problem.contains("saved phone settings")),
        "{listener} on {port}"
    );
}

#[tokio::test]
async fn a_port_held_by_another_program_is_reported_and_retried_only_by_setup() {
    let f = Fixture::new().await;
    let port = f.set_up_phone().await;
    f.application.phone.stop().await;
    let holder = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .unwrap();

    let f = f.restart().await;
    let (_, held) = f.owner("GET", "/v2/phone", None).await;
    std::net::TcpStream::from(std::os::fd::OwnedFd::from(holder.into_std().unwrap()))
        .shutdown(std::net::Shutdown::Both)
        .unwrap();
    let (_, still_held) = f.owner("GET", "/v2/phone", None).await;
    let (status, retried) = f
        .owner(
            "POST",
            "/v2/phone/setup",
            Some(json!({"origin": PHONE_ORIGIN, "port": port})),
        )
        .await;

    assert_eq!(held["listener"]["running"], false);
    assert_eq!(held["listener"]["origin"], PHONE_ORIGIN);
    assert!(
        held["listener"]["problem"]
            .as_str()
            .is_some_and(|problem| problem.contains(&format!("port {port}"))),
        "{held}"
    );
    assert_eq!(still_held["listener"], held["listener"]);
    assert_eq!(status, StatusCode::OK, "{retried}");
    assert_eq!(
        retried["listener"],
        json!({"port": port, "origin": PHONE_ORIGIN, "running": true, "problem": null})
    );
    f.application.phone.stop().await;
}

#[tokio::test]
async fn the_unpaired_limit_runs_before_any_store_lookup() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let listener = goblinsd::phone::router(f.control.clone(), CancellationToken::new());
    for _ in 0..60 {
        through(&listener, "GET", "/v2/health", &[], None).await;
    }
    let malformed = [
        ("Cookie", "__Host-goblins-device=not-a-device-cookie"),
        ("X-Goblins-Device", "not-a-device-key"),
    ];

    let before = f.service.store.steps();
    let mut refused = Vec::new();
    for _ in 0..50 {
        refused.push(
            through(&listener, "GET", "/v2/health", &malformed, None)
                .await
                .0,
        );
        refused.push(
            through(&listener, "GET", "/v2/questions", &[], None)
                .await
                .0,
        );
    }
    let after = f.service.store.steps();

    assert!(
        refused
            .iter()
            .all(|status| *status == StatusCode::TOO_MANY_REQUESTS)
    );
    assert_eq!(before, after);
    f.application.phone.stop().await;
}

#[tokio::test]
async fn a_pairing_attempt_is_held_to_its_budget_before_any_device_lookup() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let listener = goblinsd::phone::router(f.control.clone(), CancellationToken::new());
    let junk = json!({"code": "0".repeat(12)});
    for _ in 0..10 {
        through(
            &listener,
            "POST",
            "/v2/device/pair",
            &[],
            Some(junk.clone()),
        )
        .await;
    }
    let cookie = format!("__Host-goblins-device={}", "a".repeat(64));
    let key = "b".repeat(64);
    let stale = [
        ("Cookie", cookie.as_str()),
        ("X-Goblins-Device", key.as_str()),
    ];

    let before = f.service.store.steps();
    let (status, _, _) = through(&listener, "POST", "/v2/device/pair", &stale, Some(junk)).await;
    let after = f.service.store.steps();

    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(before, after);
    f.application.phone.stop().await;
}

#[tokio::test]
async fn the_pairing_routes_take_at_most_one_kibibyte() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let long = "x".repeat(1100);

    let (owner_long, _) = f
        .owner(
            "POST",
            "/v2/phone/pairing",
            Some(json!({"label": long.clone()})),
        )
        .await;
    let (phone_long, _, _) = f
        .phone("POST", "/v2/device/pair", &[], Some(json!({"code": long})))
        .await;
    let (owner_short, issued) = f
        .owner("POST", "/v2/phone/pairing", Some(json!({"label": "Pixel"})))
        .await;
    let (phone_short, _, _) = f
        .phone(
            "POST",
            "/v2/device/pair",
            &[],
            Some(json!({"code": issued["pairing"]["code"]})),
        )
        .await;

    assert_eq!(owner_long, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(phone_long, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(owner_short, StatusCode::OK);
    assert_eq!(phone_short, StatusCode::OK);
    f.application.phone.stop().await;
}

impl Fixture {
    async fn contained_session(&self, id: &str) -> StatusCode {
        self.register_project().await;
        let (_, chats) = self.owner("GET", "/v2/chats", None).await;
        if chats["chats"]
            .as_array()
            .is_none_or(|chats| !chats.iter().any(|chat| chat["id"] == "contained"))
        {
            self.goblin_chat("contained", json!({"mode": "project_write"}))
                .await;
        }
        let status = self
            .owner(
                "POST",
                "/v2/chats/contained/commands",
                Some(json!({"id": id, "command": "echo hi"})),
            )
            .await
            .0;
        self.service.tick().await.unwrap();
        status
    }

    async fn start_raw(&self, id: &str, phone: Option<&Paired>) -> StatusCode {
        let body = json!({"id":id,"cwd":self.root.path().join("project"),"argv":["/bin/echo",id],
            "resources":{"memory_bytes":1048576,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"},
            "priority":0});
        let status = match phone {
            Some(phone) => {
                self.phone("POST", "/v2/sessions", &phone.credential(), Some(body))
                    .await
                    .0
            }
            None => self.owner("POST", "/v2/sessions", Some(body)).await.0,
        };
        self.service.tick().await.unwrap();
        status
    }

    async fn phone_ticket(&self, session: &str, phone: &Paired) -> (StatusCode, String) {
        let (status, _, body) = self
            .phone(
                "POST",
                &format!("/v2/sessions/{session}/terminal/ticket"),
                &phone.credential(),
                Some(json!({"cols": 80, "rows": 24})),
            )
            .await;
        let ticket = json_of(&body)["ticket"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        (status, ticket)
    }
}

async fn open_terminal(port: u16, session: &str, ticket: &str) -> (String, tokio::net::TcpStream) {
    let nonce = format!("{}==", &uuid::Uuid::new_v4().simple().to_string()[..22]);
    let mut terminal = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    terminal
        .write_all(
            format!(
                "GET /v2/sessions/{session}/terminal/ws HTTP/1.1\r\nHost: {PHONE_HOST}\r\nOrigin: {PHONE_ORIGIN}\r\n\
                 Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
                 Sec-WebSocket-Key: {nonce}\r\nSec-WebSocket-Protocol: goblins-terminal, ticket.{ticket}\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    (read_head(&mut terminal).await, terminal)
}

async fn open_stream(port: u16, phone: &Paired) -> (String, tokio::net::TcpStream) {
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    stream
        .write_all(
            format!(
                "GET /v2/orchestration/stream HTTP/1.1\r\nHost: {PHONE_HOST}\r\nCookie: {}\r\n\
                 X-Goblins-Device: {}\r\nConnection: close\r\n\r\n",
                phone.cookie, phone.key
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    (read_head(&mut stream).await, stream)
}

#[tokio::test]
async fn moving_the_listener_ends_the_old_listeners_streams_and_sockets() {
    let f = Fixture::new().await;
    let first_port = f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    assert_eq!(f.contained_session("shell").await, StatusCode::ACCEPTED);
    let (status, ticket) = f.phone_ticket("shell", &phone).await;
    assert_eq!(status, StatusCode::OK);
    let (upgraded, terminal) = open_terminal(first_port, "shell", &ticket).await;
    let (streaming, stream) = open_stream(first_port, &phone).await;
    let terminal_closed = tokio::spawn(read_until_closed(terminal));
    let stream_closed = tokio::spawn(read_until_closed(stream));

    let second_port = f.free_port();
    let (moved, reply) = f
        .owner(
            "POST",
            "/v2/phone/setup",
            Some(json!({"origin": PHONE_ORIGIN, "port": second_port})),
        )
        .await;
    let terminal_closed =
        tokio::time::timeout(std::time::Duration::from_secs(1), terminal_closed).await;
    let stream_closed =
        tokio::time::timeout(std::time::Duration::from_secs(1), stream_closed).await;
    let served = over_tcp(second_port, PHONE_HOST, "/v2/health").await;

    assert!(upgraded.starts_with("HTTP/1.1 101"), "{upgraded}");
    assert!(streaming.starts_with("HTTP/1.1 200"), "{streaming}");
    assert_eq!(moved, StatusCode::OK, "{reply}");
    assert!(terminal_closed.is_ok(), "the old terminal stayed open");
    assert!(stream_closed.is_ok(), "the old stream stayed open");
    assert_eq!(status_line(&served), "HTTP/1.1 200 OK");
    f.application.phone.stop().await;
}

#[tokio::test]
async fn a_phone_has_a_terminal_ticket_budget_of_its_own() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    assert_eq!(f.contained_session("shell").await, StatusCode::ACCEPTED);

    let mut minted = Vec::new();
    for _ in 0..16 {
        minted.push(f.phone_ticket("shell", &phone).await.0);
    }
    let (over_budget, _) = f.phone_ticket("shell", &phone).await;
    let (desktop, desktop_ticket) = f
        .owner(
            "POST",
            "/v2/sessions/shell/terminal/ticket",
            Some(json!({"cols": 80, "rows": 24})),
        )
        .await;

    assert!(minted.iter().all(|status| *status == StatusCode::OK));
    assert_eq!(over_budget, StatusCode::BAD_REQUEST);
    assert_eq!(desktop, StatusCode::OK, "{desktop_ticket}");
    f.application.phone.stop().await;
}

#[tokio::test]
async fn a_phone_entry_lists_the_running_sessions_that_phone_started() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    let other = f.pair_phone("Tablet").await;
    f.register_project().await;
    f.goblin_chat("contained", json!({"mode": "project_write"}))
        .await;

    let from_phone = f.phone_command(&phone, "contained", "from-phone").await;
    let from_other = f.phone_command(&other, "contained", "from-tablet").await;
    let from_desk = f.contained_session("from-desk").await;
    let (_, listed) = f.owner("GET", "/v2/phone", None).await;
    let entry = listed["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|device| device["id"] == phone.id)
        .unwrap()
        .clone();
    let (revoked, reply) = f
        .owner(
            "POST",
            &format!("/v2/phone/devices/{}/revoke", phone.id),
            Some(json!({})),
        )
        .await;
    let (_, still) = f.owner("GET", "/v2/sessions/from-phone", None).await;

    assert_eq!(from_phone, StatusCode::ACCEPTED);
    assert_eq!(from_other, StatusCode::ACCEPTED);
    assert_eq!(from_desk, StatusCode::ACCEPTED);
    assert_eq!(entry["sessions"], json!(["from-phone"]));
    assert_eq!(revoked, StatusCode::OK);
    assert_eq!(reply["device"]["sessions"], json!(["from-phone"]));
    assert_eq!(still["session"]["launch_state"], "running");
    f.application.phone.stop().await;
}

const FAKE_NPM: &str = include_str!("../../goblins-core/tests/fixtures/fake_npm.py");
const FAKE_AGENT: &str = include_str!("../../goblins-core/tests/fixtures/acp_agent.py");
const REGISTRY_URL: &str = "https://registry.fixture.invalid/registry.json";

struct LocalRegistry(PathBuf);

impl Fetch for LocalRegistry {
    fn fetch<'a>(&'a self, url: &'a str, destination: &'a Path, _limit: u64) -> FetchFuture<'a> {
        Box::pin(async move {
            anyhow::ensure!(url == REGISTRY_URL, "the fixture network is offline");
            fs::copy(&self.0, destination)?;
            Ok(())
        })
    }
}

fn writable(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            fs::set_permissions(entry.path(), fs::Permissions::from_mode(0o700)).unwrap();
            writable(&entry.path());
        }
    }
}

impl Fixture {
    async fn with_asking_agent(asked: Value) -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("runtime.json"), br#"{"terminals":[]}"#).unwrap();
        let npm = root.path().join("npm");
        let agent = json!(FAKE_AGENT.replace("\r\n", "\n"));
        support::write_executable(
            &npm,
            FAKE_NPM.replace("\r\n", "\n").replacen(
                "#!/usr/bin/python3\n",
                &format!("#!/usr/bin/python3\nCHANNEL = None\nAGENT = {agent}\n"),
                1,
            ),
            "500",
        );
        let registry = root.path().join("registry.json");
        let listed = json!({"version": "1.0.0", "agents": [{
            "id": "fixture-agent", "name": "Fixture Agent", "version": "1.0.0",
            "description": "A fixture agent",
            "distribution": {"npx": {
                "package": "@fixture/fixture-agent@1.0.0", "args": ["agent-auth-ask"],
                "env": {"FAKE_ELICIT": asked.to_string()}
            }}
        }]});
        fs::write(&registry, listed.to_string()).unwrap();
        let config = AgentConfig {
            npm,
            registry_url: REGISTRY_URL.into(),
            fetch: Arc::new(LocalRegistry(registry)),
            probe_timeout: std::time::Duration::from_secs(60),
            ..AgentConfig::default()
        };
        Self::open(root, Vec::new(), Some(config)).await
    }
}

#[tokio::test]
async fn the_owner_sees_a_spent_budget_card_but_the_paired_phone_does_not() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    let project = f.root.path().join("project");
    for args in [
        &["init", "-q"][..],
        &["config", "user.name", "Fixture"],
        &["config", "user.email", "fixture@example.invalid"],
        &["config", "commit.gpgsign", "false"],
        &["commit", "-q", "--allow-empty", "-m", "base"],
    ] {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&project)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "{args:?}");
    }
    f.register_project().await;
    let (_, catalog) = f.owner("GET", "/v2/catalog", None).await;
    let capabilities = json!([
        "structured_chat",
        "streaming",
        "resume",
        "coding",
        "review",
        "mcp_tools"
    ]);
    let profile = |id: &str, executable: &str| json!({"id": id, "label": id, "enabled": true, "vendor": "codex", "protocol": "json_lines", "executable": executable, "capabilities": capabilities});
    let (status, reply) = f
        .owner(
            "POST",
            "/v2/catalog",
            Some(json!({"expected_revision": catalog["revision"], "document": {"harnesses": [profile("worker", "/bin/echo"), profile("reviewer", "/bin/cat")]}})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    let resources = json!({"memory_bytes": 1024 * 1024, "cpu_slots": 1, "disk_bytes": 0, "max_processes": 8, "enforcement": "admission_only"});
    let (status, reply) = f
        .owner(
            "POST",
            "/v2/tasks",
            Some(json!({"id": "spent", "project_id": "project", "title": "Spend the budget", "instruction": "Check the notes.",
                "worker": {"selection": {"mode": "explicit", "profile_id": "worker"}, "resources": resources},
                "reviewer": {"selection": {"mode": "explicit", "profile_id": "reviewer"}, "resources": resources},
                "gate": {"argv": ["/bin/true"], "resources": resources}})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    rusqlite::Connection::open(f.root.path().join("state/state.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,'$.record.state','needs_attention','$.record.is_budget_spent',json('true')) WHERE id='spent'",
            [],
        )
        .unwrap();

    let (owner_status, owner) = f.owner("GET", "/v2/cards", None).await;
    let (phone_status, _, seen) = f.phone("GET", "/v2/cards", &phone.credential(), None).await;

    assert_eq!(owner_status, StatusCode::OK, "{owner}");
    assert_eq!(owner["cards"][0]["kind"], "budget_spent");
    assert_eq!(owner["cards"][0]["task_id"], "spent");
    assert_eq!(phone_status, StatusCode::OK);
    assert_eq!(json_of(&seen)["cards"], json!([]));
    f.application.phone.stop().await;
}

#[tokio::test]
async fn a_phone_sees_only_the_host_of_an_address_an_agent_asks_to_open() {
    let device = format!(
        "https://login.example.com/device?user_code={}&state={}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let f = Fixture::with_asking_agent(json!({
        "mode": "url", "elicitationId": "device", "url": device, "message": "Approve the device"
    }))
    .await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    let (installed, install) = f
        .owner(
            "POST",
            "/v2/agents/fixture-agent/install",
            Some(json!({"operation_id": "press-1"})),
        )
        .await;
    assert_eq!(installed, StatusCode::OK, "{install}");
    let press = f.owner(
        "POST",
        "/v2/agents/fixture-agent/sign-in",
        Some(json!({"operation_id": "press-2", "method_id": "login"})),
    );
    tokio::pin!(press);
    let card = loop {
        tokio::select! {
            ended = &mut press => panic!("the sign-in ended before it asked: {ended:?}"),
            () = tokio::task::yield_now() => {}
        }
        let (_, listed) = f.owner("GET", "/v2/cards", None).await;
        let asked = listed["cards"]
            .as_array()
            .unwrap()
            .iter()
            .find(|card| card["kind"] == "elicitation")
            .cloned();
        if let Some(card) = asked {
            break card;
        }
    };

    let (status, _, seen) = f.phone("GET", "/v2/cards", &phone.credential(), None).await;
    let answer = format!("/v2/cards/{}/answer", card["id"].as_str().unwrap());
    let (cancelled, _) = f
        .owner("POST", &answer, Some(json!({"action": "cancel"})))
        .await;
    let (signed, _) = press.await;

    assert_eq!(card["ask"]["url"], device);
    assert_eq!(status, StatusCode::OK);
    let seen = json_of(&seen);
    let mut on_the_phone = card.clone();
    on_the_phone["ask"] = json!({"kind": "host_only", "host": "login.example.com"});
    assert_eq!(
        seen["cards"]
            .as_array()
            .unwrap()
            .iter()
            .find(|card| card["kind"] == "elicitation"),
        Some(&on_the_phone)
    );
    assert!(!seen.to_string().contains("/device"), "{seen}");
    assert_eq!(cancelled, StatusCode::OK);
    assert_eq!(signed, StatusCode::OK);
    f.application.phone.stop().await;
    writable(f.root.path());
}

#[tokio::test]
async fn manually_configured_http_servers_can_list_local_tools() {
    use axum::{Json, response::IntoResponse, routing::post};
    let fixture = Fixture::new().await;
    fixture.register_project().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new().route(
        "/mcp",
        post(|Json(request): Json<Value>| async move {
            let result = match request["method"].as_str().unwrap() {
                "initialize" => json!({
                    "protocolVersion":request["params"]["protocolVersion"],
                    "capabilities":{"tools":{}}, "serverInfo":{"name":"local","version":"1"}
                }),
                "notifications/initialized" => return StatusCode::ACCEPTED.into_response(),
                "tools/list" => json!({"tools":[{"name":"echo","inputSchema":{"type":"object"}}]}),
                _ => return StatusCode::BAD_REQUEST.into_response(),
            };
            Json(json!({"jsonrpc":"2.0","id":request["id"],"result":result})).into_response()
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (_, catalog) = fixture.owner("GET", "/v2/catalog", None).await;
    let entries = ["localhost", "127.0.0.1"].map(|host| {
        json!({
            "id":host.replace('.',"-"), "label":"Local", "enabled":true,
            "transport":{"kind":"http","url":format!("http://{host}:{port}/mcp")}
        })
    });
    let (status, _) = fixture
        .owner(
            "POST",
            "/v2/catalog",
            Some(json!({
                "expected_revision":catalog["revision"], "document":{"mcp_servers":entries}
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    for id in ["localhost", "127-0-0-1"] {
        let (status, response) = fixture
            .owner(
                "GET",
                &format!("/v2/mcp/servers/{id}/tools?project_id=project"),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{response}");
        assert_eq!(response["tools"][0]["name"], "echo");
    }
    server.abort();
}

const IMPORT: &str = "/v2/mcp/import";

#[tokio::test]
async fn only_the_owner_can_confirm_the_exact_reviewed_connector() {
    let fixture = Fixture::new().await;
    fixture.register_project().await;
    let other = fixture.root.path().join("other");
    fs::create_dir(&other).unwrap();
    let (status, _) = fixture
        .owner(
            "POST",
            "/v2/projects",
            Some(json!({"id":"other","name":"Other","cwd":other})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let manifest = json!({
        "$schema":goblins_core::integrations::mcp_registry::SCHEMA, "name":"io.example/weather",
        "description":"Forecast", "version":"1.2.3",
        "remotes":[{"type":"streamable-http","url":"https://example.org/mcp"}]
    });
    let mut request = json!({"project_id":"project","manifest":manifest.to_string(),"allowed_tools":["forecast"]});
    let (_, before) = fixture.owner("GET", "/v2/catalog", None).await;
    let (status, preview) = fixture.owner("POST", IMPORT, Some(request.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        preview["review"]["connector"]["server"]["transport"]["url"],
        "https://example.org/mcp"
    );
    assert_eq!(
        preview["review"]["connector"]["server"]["is_registry_import"],
        true
    );
    request["confirm"] = preview["review"].clone();
    let mut changed = request.clone();
    changed["confirm"]["connector"]["server"]["is_registry_import"] = false.into();
    assert_eq!(
        fixture.owner("POST", IMPORT, Some(changed)).await.0,
        StatusCode::CONFLICT
    );
    let descriptor = fixture
        .application
        .bridge
        .prepare(goblins_core::bridge::BridgeScope {
            chat_id: "weather".into(),
            project_id: "project".into(),
            server_ids: BTreeSet::new(),
            browser_ids: BTreeSet::new(),
            read_only: false,
        })
        .await
        .unwrap();
    let bridge: Value = serde_json::from_slice(&fs::read(descriptor).unwrap()).unwrap();
    let response = fixture
        .owner
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(IMPORT)
                .header("Host", OWNER_ADDRESS)
                .header("Origin", OWNER_ORIGIN)
                .header(
                    "Authorization",
                    format!("Bearer {}", bridge["capability_token"].as_str().unwrap()),
                )
                .header("Content-Type", "application/json")
                .body(Body::from(request.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    for (from, to) in [
        ("weather", "other"),
        ("1.2.3", "1.2.4"),
        ("example.org", "other.example"),
    ] {
        let mut changed = request.clone();
        changed["manifest"] = manifest.to_string().replace(from, to).into();
        assert_eq!(
            fixture.owner("POST", IMPORT, Some(changed)).await.0,
            StatusCode::CONFLICT
        );
    }
    for (key, value, expected) in [
        ("project_id", json!("other"), StatusCode::CONFLICT),
        ("project_id", json!("missing"), StatusCode::BAD_REQUEST),
        ("allowed_tools", json!(["write"]), StatusCode::CONFLICT),
        ("manifest", json!("{"), StatusCode::BAD_REQUEST),
        (
            "manifest",
            json!("x".repeat(300_000)),
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
    ] {
        let mut changed = request.clone();
        changed[key] = value;
        assert_eq!(
            fixture.owner("POST", IMPORT, Some(changed)).await.0,
            expected
        );
    }
    assert_eq!(fixture.owner("GET", "/v2/catalog", None).await.1, before);
    assert_eq!(
        fixture.owner("POST", IMPORT, Some(request.clone())).await.0,
        StatusCode::OK
    );
    assert_eq!(
        fixture.owner("POST", IMPORT, Some(request)).await.0,
        StatusCode::CONFLICT
    );
    let (_, after) = fixture.owner("GET", "/v2/catalog", None).await;
    let server = &after["document"]["mcp_servers"][0];
    assert_eq!(server, &preview["review"]["connector"]["server"]);
    assert_eq!(
        server["project_roots"],
        json!([fixture.root.path().join("project")])
    );
    let id = server["id"].as_str().unwrap();
    for (project, server, tool, error) in [
        ("other", id, "forecast", "outside"),
        ("project", "other", "forecast", "not enabled"),
        ("project", id, "write", "allowlist"),
        ("project", id, "forecast", "awaiting_approval"),
    ] {
        let (status, response) = fixture.owner("POST", &format!("/v2/mcp/servers/{server}/tools/{tool}"),
            Some(json!({"project_id":project,"operation_id":"weather","arguments":{},"approved":false}))).await;
        assert_eq!(status.is_success(), error == "awaiting_approval");
        assert!(response.to_string().contains(error), "{response}");
    }
}

#[tokio::test]
async fn importing_a_package_only_stores_references_and_never_installs_or_connects() {
    let fixture = Fixture::new().await;
    fixture.register_project().await;
    let hidden = format!("{}{}", "Bearer ", uuid::Uuid::new_v4().simple());
    let manifest = json!({
        "$schema":goblins_core::integrations::mcp_registry::SCHEMA,
        "name":"io.example/weather","description":"Weather","version":"1.0.0",
        "packages":[{"registryType":"npm","identifier":"weather","version":"2.0.0","transport":{"type":"stdio"},
            "environmentVariables":[{"name":"FORECAST","value":hidden},{"name":"WEATHER_KEY","isSecret":true,"default":hidden}]}]
    });
    let mut request =
        json!({"project_id":"project","manifest":manifest.to_string(),"allowed_tools":[]});
    let (status, preview) = fixture.owner("POST", IMPORT, Some(request.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!preview.to_string().contains(&hidden));
    request["confirm"] = preview["review"].clone();
    assert_eq!(
        fixture.owner("POST", IMPORT, Some(request)).await.0,
        StatusCode::OK
    );
    let (_, catalog) = fixture.owner("GET", "/v2/catalog", None).await;
    assert!(!catalog.to_string().contains(&hidden));
    let server = &catalog["document"]["mcp_servers"][0];
    assert_eq!(server["transport"]["executable"], "npx");
    assert_eq!(server["is_registry_import"], true);
    let env = catalog["document"]["environments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|env| env["id"] == server["environment_id"])
        .unwrap();
    for name in ["FORECAST", "WEATHER_KEY"] {
        let reference = &env["set"][name]["reference"];
        assert_eq!(reference["kind"], "environment");
        assert!(
            reference["name"]
                .as_str()
                .unwrap()
                .ends_with(&format!("_{name}"))
        );
    }
    assert!(
        fixture
            .application
            .mcp
            .operations("project")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        fs::read_dir(fixture.root.path().join("project"))
            .unwrap()
            .next()
            .is_none()
    );
}
