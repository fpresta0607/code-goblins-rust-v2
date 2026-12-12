#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, HeaderName, HeaderValue, Request, StatusCode},
};
use goblins_core::{
    agents::{AgentConfig, Fetch, FetchFuture},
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
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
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

fn write_executable(path: &Path, contents: &str) {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", "cat > \"$0\" && chmod 500 \"$0\""])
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

fn peer_executable() -> PathBuf {
    static PEER_DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = PEER_DIRECTORY.get_or_init(|| {
        let directory = tempfile::Builder::new()
            .prefix("goblins-phone-peer-")
            .tempdir()
            .unwrap();
        let executable = directory.path().join("hc-fixture");
        write_executable(&executable, PEER);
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
                memory_budget_bytes: Some(64 * 1024 * 1024),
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
    let response = router.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let is_stream = parts
        .headers
        .get("content-type")
        .is_some_and(|value| value.as_bytes().starts_with(b"text/event-stream"));
    let body = if is_stream {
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

fn declared_owner_routes() -> BTreeSet<(String, String)> {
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
                && route.starts_with("/v2/")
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
    let declared = declared_owner_routes();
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
        ("POST", "/v2/cards/{id}/allow"),
        ("POST", "/v2/cards/{id}/withdraw"),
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
        ("GET", "/v2/mcp/servers/{id}/oauth"),
        ("POST", "/v2/mcp/servers/{id}/oauth/start"),
        ("POST", "/v2/mcp/servers/{id}/oauth/sign-out"),
        ("GET", "/v2/mcp/oauth/callback"),
        ("POST", "/v2/tool-stores"),
        ("POST", "/v2/tool-stores/remove"),
        ("POST", "/v2/agents/{id}/install"),
        ("POST", "/v2/agents/{id}/update"),
        ("POST", "/v2/agents/{id}/sign-in"),
        ("GET", "/v2/agents/{id}/sign-in-link"),
        ("GET", "/v2/agents/{id}/accounts/{account}/models"),
        ("POST", "/v2/agents/{id}/defaults"),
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
    let (sees_usage, _, usage) = f
        .phone("GET", "/v2/usage?month=2026-11", &phone.credential(), None)
        .await;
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
    assert_eq!(sees_usage, StatusCode::OK, "a phone reads usage");
    assert_eq!(json_of(&usage)["month"], "2026-11");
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
    let project = f.root.path().join("project");
    let (status, started) = f
        .owner(
            "POST",
            "/v2/sessions",
            Some(json!({"id":"shell","cwd":project,"argv":["/bin/echo","shell"],
                "resources":{"memory_bytes":1048576,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"},
                "priority":0})),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{started}");
    f.service.tick().await.unwrap();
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
async fn a_phone_answer_and_a_different_desktop_answer_record_once() {
    let f = Fixture::new().await;
    f.set_up_phone().await;
    let phone = f.pair_phone("Pixel").await;
    f.register_project().await;
    let (status, asked) = f
        .owner(
            "POST",
            "/v2/questions",
            Some(json!({"project_id":"project","id":"ship","prompt":"Ship it?","choices":["Yes","No"],"recommended":0})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{asked}");
    let answer = "/v2/projects/project/questions/ship/answer";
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
    async fn start_shell(&self, id: &str, phone: Option<&Paired>) -> StatusCode {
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
    assert_eq!(f.start_shell("shell", None).await, StatusCode::ACCEPTED);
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
    assert_eq!(f.start_shell("shell", None).await, StatusCode::ACCEPTED);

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

    let from_phone = f.start_shell("from-phone", Some(&phone)).await;
    let from_other = f.start_shell("from-tablet", Some(&other)).await;
    let from_desk = f.start_shell("from-desk", None).await;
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
        write_executable(
            &npm,
            &FAKE_NPM.replace("\r\n", "\n").replacen(
                "#!/usr/bin/python3\n",
                &format!("#!/usr/bin/python3\nCHANNEL = None\nAGENT = {agent}\n"),
                1,
            ),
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
async fn phone_usage_reads_only_stored_figures_even_for_the_current_month() {
    #[derive(Default)]
    struct BillingReader(AtomicBool);

    impl goblins_core::decision_model::GhReader for BillingReader {
        fn read<'a>(
            &'a self,
            _: &'a Path,
            args: Vec<String>,
        ) -> goblins_core::decision_model::GhFuture<'a> {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async move {
                Ok(if args[3] == "user" {
                    b"octo-owner".to_vec()
                } else {
                    b"[]".to_vec()
                })
            })
        }
    }

    let reader = Arc::new(BillingReader::default());
    let config = AgentConfig {
        gh: reader.clone(),
        ..AgentConfig::default()
    };
    let fixture = Fixture::open(tempfile::tempdir().unwrap(), Vec::new(), Some(config)).await;
    fixture.set_up_phone().await;
    let phone = fixture.pair_phone("Pixel").await;
    let month = goblinsd::usage_api::utc_month(goblins_core::state::now_ms());
    let path = format!("/v2/usage?month={month}");

    let (status, _, empty) = fixture.phone("GET", &path, &phone.credential(), None).await;
    let started_read = reader.0.swap(false, std::sync::atomic::Ordering::SeqCst);
    let (_, desktop) = fixture.owner("GET", &path, None).await;
    let refreshed = reader.0.swap(false, std::sync::atomic::Ordering::SeqCst);
    rusqlite::Connection::open(fixture.service.state_dir.join("state.sqlite3"))
        .unwrap()
        .execute("UPDATE actions_usage_v1 SET asked_at_ms=0", [])
        .unwrap();
    let (_, _, cached) = fixture.phone("GET", &path, &phone.credential(), None).await;
    fixture.application.phone.stop().await;

    assert_eq!(status, StatusCode::OK);
    assert!(!started_read);
    assert!(json_of(&empty).get("actions").is_none());
    assert!(refreshed);
    assert!(desktop["actions"].is_object());
    assert_eq!(json_of(&cached)["actions"], desktop["actions"]);
    assert!(!reader.0.load(std::sync::atomic::Ordering::SeqCst));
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
    let oauth = format!("/v2/mcp/servers/{id}/oauth");
    let (status, accounts) = fixture.owner("GET", &oauth, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(accounts["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(accounts["accounts"][0]["project_id"], "project");
    assert_eq!(accounts["accounts"][0]["signed_in"], false);
    for action in ["start", "sign-out"] {
        let path = format!("{oauth}/{action}");
        let (status, _) = fixture
            .owner("POST", &path, Some(json!({"project_id":"other"})))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let response = fixture
            .owner
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(path)
                    .header("Host", OWNER_ADDRESS)
                    .header("Origin", OWNER_ORIGIN)
                    .header(
                        "Authorization",
                        format!("Bearer {}", bridge["capability_token"].as_str().unwrap()),
                    )
                    .header("Content-Type", "application/json")
                    .body(Body::from(json!({"project_id":"project"}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }
    for (origin, status) in [
        (Some("https://wrong.example"), StatusCode::FORBIDDEN),
        (None, StatusCode::BAD_REQUEST),
    ] {
        let mut request = Request::builder()
            .uri(format!(
                "/v2/mcp/oauth/callback?state={}",
                uuid::Uuid::new_v4()
            ))
            .header("Host", OWNER_ADDRESS)
            .header("Sec-Fetch-Site", "cross-site")
            .header("Sec-Fetch-Mode", "navigate");
        if let Some(origin) = origin {
            request = request.header("Origin", origin);
        }
        let response = fixture
            .owner
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), status);
    }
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
