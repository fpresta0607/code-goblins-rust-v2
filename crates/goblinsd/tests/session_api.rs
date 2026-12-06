#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{resources::ResourcePolicy, session::SessionService, workflow::WorkflowService};
use goblinsd::control::{ConnectionInfo, Control, router};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::PathBuf,
    sync::{Arc, OnceLock, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

// An isolated protocol peer, not a coding agent. It records requested mutations
// so the API tests can distinguish enqueueing from actually starting a terminal.
const PEER: &str = r#"#!/usr/bin/python3
import json, os, sys
from pathlib import Path
# SessionService passes <fixture root>/<state directory>/herdr explicitly.
root=Path(os.environ['XDG_STATE_HOME']).parent.parent
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
for line in sys.stdin:
    req=json.loads(line); p=req['params']; method=req['method']
    state=json.loads((root/'runtime.json').read_text())
    error=None
    if method=='hello':
        result={'generation':1,'version':'0.1.23','core':{'id':'api-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
    elif (root/'unavailable').exists():
        sys.exit(7)
    elif method=='terminal.run':
        result={'address':'t'+str(len(state['terminals'])+1),'name':p['name'],'state':'live','argv':p['argv'],'cwd':p['cwd'],'labels':p['labels'],'pid':1000,'exit_code':None,'reason':None,'status':{'state':'idle'},'turn':0,'reported':True}
        state['terminals'].append(result)
    elif method=='terminal.list':
        result={'terminals':[t for t in state['terminals'] if (p.get('all') or t['state']=='live') and all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
    elif method in ['terminal.get','terminal.kill']:
        result=next((t for t in state['terminals'] if t['address']==p['terminal']),None)
        if result is None:
            error={'code':-32000,'message':'no terminal','data':{'kind':'not_found'}}
        elif method=='terminal.kill':
            result.update(state='finished',pid=None,reason='killed',exit_code=None,status=None)
    elif method=='terminal.send':
        state['sends'].append(p['text']); result={'status':'idle','turn':len(state['sends']),'started':True}
    elif method=='terminal.read':
        result={'text':'fixture output','complete':True,'how':'history'}
    elif method=='terminal.interrupt':
        result={'outcome':'stopped','key':'esc'}
    else:
        result=None; error={'code':-32601,'message':'fixture method unavailable','data':{'kind':'not_found'}}
    (root/'runtime.tmp').write_text(json.dumps(state)); os.replace(root/'runtime.tmp',root/'runtime.json')
    if method=='terminal.send' and (root/'lose-send-reply').exists():
        sys.exit(9)
    response={'jsonrpc':'2.0','id':req['id']}
    response['error' if error else 'result']=error or result
    print(json.dumps(response),flush=True)
"#;

struct Fixture {
    root: TempDir,
    project: PathBuf,
    service: Arc<SessionService>,
    workflows: Arc<WorkflowService>,
    app: Router,
}

fn peer_executable() -> PathBuf {
    static PEER_DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = PEER_DIRECTORY.get_or_init(|| {
        let directory = tempfile::Builder::new()
            .prefix("goblins-api-peer-")
            .tempdir()
            .unwrap();
        let executable = directory.path().join("hc-fixture");
        fs::write(&executable, PEER).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();
        directory
    });
    // All executable writes finish before any fixture can start a service
    // probe or peer. Configuration and runtime records remain per test.
    directory.path().join("hc-fixture")
}

impl Fixture {
    async fn new() -> Self {
        let hc = peer_executable();
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("runtime.json"),
            br#"{"terminals":[],"sends":[]}"#,
        )
        .unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        let ui = root.path().join("web");
        fs::create_dir(&ui).unwrap();
        fs::write(
            ui.join("index.html"),
            "<!doctype html><html><head></head><body>Home</body></html>",
        )
        .unwrap();
        fs::write(root.path().join("secret.txt"), "not a web asset").unwrap();
        symlink(root.path().join("secret.txt"), ui.join("escape.txt")).unwrap();
        let assets = ui.join("assets");
        fs::create_dir(&assets).unwrap();
        fs::write(assets.join("app.js"), "/* built asset */").unwrap();
        fs::write(assets.join(".env"), "not a web asset").unwrap();
        fs::write(ui.join("notes.txt"), "not a build asset").unwrap();
        fs::File::create(assets.join("oversized.js"))
            .unwrap()
            .set_len(16 * 1024 * 1024 + 1)
            .unwrap();
        symlink(root.path().join("secret.txt"), assets.join("escape.js")).unwrap();
        let service = SessionService::open(
            &root.path().join("state"),
            &hc,
            "goblins-api-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(16 * 1024 * 1024),
                cpu_slot_budget: Some(1),
                max_concurrent_jobs: 1,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 5_000,
            },
        )
        .await
        .unwrap();
        let workflows = WorkflowService::open(service.clone()).await.unwrap();
        let app = router(Control {
            sessions: service.clone(),
            workflows: workflows.clone(),
            connection: ConnectionInfo {
                protocol_version: 1,
                address: "127.0.0.1:32123".parse().unwrap(),
                instance: "test-instance-token".into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: Some(ui),
        });
        Self {
            root,
            project,
            service,
            workflows,
            app,
        }
    }
    fn start(&self, id: &str) -> Value {
        json!({"id":id,"cwd":self.project,"argv":["/bin/echo",id],"resources":{"memory_bytes":1024*1024,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"},"priority":0})
    }
    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", "127.0.0.1:32123")
            .header("Origin", "http://127.0.0.1:32123")
            .header("X-Goblins-Token", "test-instance-token")
            .header("Content-Type", "application/json")
            .body(Body::from(body.map(|v| v.to_string()).unwrap_or_default()))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!({"text":String::from_utf8_lossy(&bytes)})),
        )
    }
    fn runtime(&self) -> Value {
        serde_json::from_slice(&fs::read(self.root.path().join("runtime.json")).unwrap()).unwrap()
    }
}

#[tokio::test]
async fn authentication_covers_bootstrap_mutations_and_read_only_data() {
    let f = Fixture::new().await;
    let cases = [
        ("GET", "/v2/sessions", "127.0.0.1:32123", None, None, None),
        (
            "GET",
            "/v2/resources",
            "attacker.example:32123",
            None,
            Some("test-instance-token"),
            None,
        ),
        (
            "GET",
            "/",
            "127.0.0.1:32123",
            Some("https://attacker.example"),
            None,
            None,
        ),
        (
            "GET",
            "/",
            "127.0.0.1:32123",
            None,
            None,
            Some("cross-site"),
        ),
        (
            "POST",
            "/v2/sessions",
            "127.0.0.1:32123",
            None,
            Some("test-instance-token"),
            None,
        ),
        (
            "GET",
            "/v2/sessions",
            "127.0.0.1:32123",
            None,
            Some("old-token"),
            None,
        ),
    ];
    for (method, path, host, origin, token, fetch_site) in cases {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", host);
        if let Some(value) = origin {
            request = request.header("Origin", value);
        }
        if let Some(value) = token {
            request = request.header("X-Goblins-Token", value);
        }
        if let Some(value) = fetch_site {
            request = request.header("Sec-Fetch-Site", value);
        }
        let response = f
            .app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(response.headers()["cache-control"], "no-store");
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert!(!String::from_utf8_lossy(&body).contains("test-instance-token"));
    }
    let home = f
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/")
                .header("Host", "127.0.0.1:32123")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(home.status(), StatusCode::OK);
    assert_eq!(home.headers()["cache-control"], "no-store");
    assert!(
        home.headers()["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("frame-ancestors 'none'")
    );
    let html = String::from_utf8(
        home.into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(html.contains("name=\"goblins-instance\" content=\"test-instance-token\""));
    assert_eq!(
        f.call("GET", "/escape.txt", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        f.call("GET", "/assets/app.js", None).await.0,
        StatusCode::OK
    );
    for path in [
        "/notes.txt",
        "/assets/.env",
        "/assets/escape.js",
        "/assets/oversized.js",
    ] {
        assert_eq!(
            f.call("GET", path, None).await.0,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    assert_eq!(
        f.call("GET", "/../secret.txt", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        f.call("GET", "/v2/tasks", None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn queue_is_durable_and_http_reports_conflicts_without_claiming_verified_work() {
    let f = Fixture::new().await;
    let (status, first) = f.call("POST", "/v2/sessions", Some(f.start("first"))).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(first["session"]["launch_state"], "queued");
    assert_eq!(first["session"]["verification"], "not_run");
    assert_eq!(f.runtime()["terminals"].as_array().unwrap().len(), 0);
    assert_eq!(
        f.call("POST", "/v2/sessions", Some(f.start("second")))
            .await
            .0,
        StatusCode::ACCEPTED
    );
    f.service.tick().await.unwrap();
    let (_, one) = f.call("GET", "/v2/sessions/first", None).await;
    assert_eq!(one["session"]["launch_state"], "running", "{one}");
    let (_, two) = f.call("GET", "/v2/sessions/second", None).await;
    assert_eq!(two["session"]["launch_state"], "queued");
    assert!(
        two["session"]["queue_reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["code"] == "concurrency")
    );
    assert_eq!(
        f.call("POST", "/v2/sessions", Some(f.start("first")))
            .await
            .0,
        StatusCode::ACCEPTED
    );
    let mut different = f.start("first");
    different["argv"] = json!(["/bin/echo", "different"]);
    assert_eq!(
        f.call("POST", "/v2/sessions", Some(different)).await.0,
        StatusCode::CONFLICT
    );
    let send = json!({"operation_id":"send-once","text":"hello"});
    assert_eq!(
        f.call("POST", "/v2/sessions/first/send", Some(send.clone()))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        f.call("POST", "/v2/sessions/first/send", Some(send))
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        f.call(
            "POST",
            "/v2/sessions/first/send",
            Some(json!({"operation_id":"send-once","text":"changed"}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(f.runtime()["sends"], json!(["hello"]));
    let (_, cancelled) = f
        .call(
            "POST",
            "/v2/sessions/second/kill",
            Some(json!({"operation_id":"cancel-second"})),
        )
        .await;
    assert_eq!(cancelled["session"]["launch_state"], "cancelled");
    let mut runtime = f.runtime();
    runtime["terminals"][0]["state"] = json!("finished");
    runtime["terminals"][0]["exit_code"] = json!(0);
    runtime["terminals"][0]["reason"] = json!("exited");
    runtime["terminals"][0]["status"] = Value::Null;
    fs::write(f.root.path().join("runtime.json"), runtime.to_string()).unwrap();
    f.service.tick().await.unwrap();
    let (_, finished) = f.call("GET", "/v2/sessions/first", None).await;
    assert_eq!(finished["session"]["launch_state"], "finished");
    assert_eq!(finished["session"]["verification"], "not_run");
    assert_eq!(
        f.call("GET", "/v2/sessions/unknown", None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn unsupported_replay_and_unavailable_runtime_are_explicit() {
    let f = Fixture::new().await;
    f.call("POST", "/v2/sessions", Some(f.start("one"))).await;
    f.service.tick().await.unwrap();
    let replay = Request::builder()
        .uri("/v2/sessions/one/events/stream")
        .header("Host", "127.0.0.1:32123")
        .header("X-Goblins-Token", "test-instance-token")
        .header("Last-Event-ID", "old-core:99")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        f.app.clone().oneshot(replay).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        f.call("GET", "/v2/sessions/one/events/stream?after=99", None)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        f.call("GET", "/v2/sessions/one/read?lines=10001", None)
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let (status, read) = f.call("GET", "/v2/sessions/one/read", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(read["text"], "fixture output");
    fs::write(f.root.path().join("unavailable"), "").unwrap();
    assert_eq!(
        f.call("GET", "/v2/sessions/one/read", None).await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
}

#[tokio::test]
async fn workflow_approval_is_explicit_and_invalid_graphs_never_queue_sessions() {
    let f = Fixture::new().await;
    let request = json!({"id":"reviewed-work","spec":{"title":"Reviewed work","nodes":[
        {"id":"approval","action":{"type":"approval","message":"Allow this project command?"}},
        {"id":"implementation","depends_on":["approval"],"action":{"type":"session","cwd":f.project,"argv":["/bin/echo","approved work"],"resources":{"memory_bytes":1024*1024,"disk_bytes":0}}}
    ]}});
    assert_eq!(
        f.call("POST", "/v2/workflows", Some(request.clone()))
            .await
            .0,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        f.call("POST", "/v2/workflows", Some(request.clone()))
            .await
            .0,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        f.call(
            "POST",
            "/v2/workflows/reviewed-work/nodes/approval/approve",
            None
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    f.workflows.tick().await.unwrap();
    let (_, waiting) = f.call("GET", "/v2/workflows/reviewed-work", None).await;
    assert_eq!(waiting["workflow"]["state"], "waiting_approval");
    assert_eq!(f.service.list().await.unwrap().len(), 0);
    assert_eq!(
        f.call(
            "POST",
            "/v2/workflows/reviewed-work/nodes/approval/approve",
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    f.workflows.tick().await.unwrap();
    assert_eq!(f.service.list().await.unwrap().len(), 1);
    let (_, state) = f.call("GET", "/v2/workflows/reviewed-work", None).await;
    assert_eq!(state["workflow"]["verification"], "not_run");
    let mut changed = request.clone();
    changed["spec"]["title"] = json!("Changed intent");
    assert_eq!(
        f.call("POST", "/v2/workflows", Some(changed)).await.0,
        StatusCode::CONFLICT
    );
    let mut cycle = request;
    cycle["id"] = json!("cycle");
    cycle["spec"]["nodes"][0]["depends_on"] = json!(["implementation"]);
    assert_eq!(
        f.call("POST", "/v2/workflows", Some(cycle)).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        f.call("GET", "/v2/workflows/cycle", None).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, cancelled) = f
        .call("POST", "/v2/workflows/reviewed-work/cancel", None)
        .await;
    assert_eq!(cancelled["workflow"]["state"], "cancelled");
    assert_eq!(f.runtime()["terminals"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn acknowledging_an_uncertain_action_never_replays_it_or_releases_capacity() {
    let f = Fixture::new().await;
    f.call("POST", "/v2/sessions", Some(f.start("one"))).await;
    f.service.tick().await.unwrap();
    fs::write(f.root.path().join("lose-send-reply"), "").unwrap();
    let send = json!({"operation_id":"uncertain-send","text":"act once"});
    assert_eq!(
        f.call("POST", "/v2/sessions/one/send", Some(send.clone()))
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (_, before) = f.call("GET", "/v2/sessions/one", None).await;
    assert_eq!(
        before["session"]["unresolved_operations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let path = "/v2/sessions/one/operations/uncertain-send/acknowledge";
    assert_eq!(
        f.call("POST", path, Some(json!({"note":" "}))).await.0,
        StatusCode::BAD_REQUEST
    );
    let note = json!({"note":"Inspected the session; accepted unknown outcome"});
    let (status, ack) = f.call("POST", path, Some(note.clone())).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        ack["session"]["unresolved_operations"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(ack["session"]["reservation_held"], true);
    assert_eq!(ack["session"]["verification"], "not_run");
    assert_eq!(f.call("POST", path, Some(note)).await.0, StatusCode::OK);
    assert_eq!(
        f.call(
            "POST",
            path,
            Some(json!({"note":"different acknowledgment"}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    fs::remove_file(f.root.path().join("lose-send-reply")).unwrap();
    assert_eq!(
        f.call("POST", "/v2/sessions/one/send", Some(send)).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(f.runtime()["sends"], json!(["act once"]));
}
