#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    ceo_wake::WAKE_ID_PREFIX,
    controller::write_json,
    resources::ResourcePolicy,
    session::SessionService,
    state::{Clock, now_ms},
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
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
};
use tempfile::TempDir;
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:32126";
const OWNER_TOKEN: &str = "test-instance-token";
const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;

const PEER: &str = r#"#!/usr/bin/python3
import json, os, sys
from pathlib import Path
root=Path(os.environ['XDG_STATE_HOME']).parent.parent
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
for line in sys.stdin:
    req=json.loads(line); p=req.get('params',{}); method=req['method']
    state=json.loads((root/'runtime.json').read_text())
    error=None
    if method=='hello':
        result={'generation':1,'version':'0.1.23','core':{'id':'schedules-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
    elif method=='terminal.run':
        result={'address':'t'+str(len(state['terminals'])+1),'name':p['name'],'state':'live','argv':p['argv'],'cwd':p['cwd'],'labels':p['labels'],'pid':1000,'exit_code':None,'reason':None,'status':None,'turn':0,'reported':False}
        state['terminals'].append(result)
    elif method=='terminal.list':
        result={'terminals':[t for t in state['terminals'] if (p.get('all') or t['state']=='live') and all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
    elif method in ['terminal.get','terminal.kill']:
        result=next((t for t in state['terminals'] if t['address']==p['terminal']),None)
        if result is None:
            error={'code':-32000,'message':'no terminal','data':{'kind':'not_found'}}
        elif method=='terminal.kill':
            result.update(state='finished',pid=None,reason='killed',exit_code=None,status=None)
    elif method=='terminal.read':
        result={'text':'fixture output','complete':True,'how':'history'}
    else:
        result=None; error={'code':-32601,'message':'fixture method unavailable','data':{'kind':'not_found'}}
    (root/'runtime.tmp').write_text(json.dumps(state)); os.replace(root/'runtime.tmp',root/'runtime.json')
    response={'jsonrpc':'2.0','id':req['id']}
    response['error' if error else 'result']=error or result
    print(json.dumps(response),flush=True)
"#;

fn peer_executable() -> PathBuf {
    static PEER_DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = PEER_DIRECTORY.get_or_init(|| {
        let directory = tempfile::Builder::new()
            .prefix("goblins-schedules-peer-")
            .tempdir()
            .unwrap();
        let executable = directory.path().join("hc-fixture");
        fs::write(&executable, PEER).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();
        directory
    });
    directory.path().join("hc-fixture")
}

struct TestClock(AtomicI64);

impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct Fixture {
    root: TempDir,
    clock: Arc<TestClock>,
    start_ms: i64,
    service: Arc<SessionService>,
    application: Arc<Application>,
    app: Router,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("runtime.json"),
            br#"{"terminals":[],"sends":[]}"#,
        )
        .unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        for args in [
            &["init", "-q"][..],
            &["config", "user.name", "Fixture"],
            &["config", "user.email", "fixture@example.invalid"],
            &["commit", "-q", "--allow-empty", "-m", "base"],
        ] {
            let output = std::process::Command::new("git")
                .arg("-C")
                .arg(&project)
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let start_ms = now_ms();
        let clock = Arc::new(TestClock(AtomicI64::new(start_ms)));
        let fixture = Self::open(root, clock, start_ms).await;
        fixture
            .ok(
                "POST",
                "/v2/projects",
                json!({"id":"project","name":"Project","cwd":project}),
            )
            .await;
        fixture
    }

    async fn with_a_started_ceo() -> Self {
        let fixture = Self::new().await;
        let catalog = fixture.call("GET", "/v2/catalog", None).await.1;
        let profile = json!({"id":"fixture","label":"Fixture","enabled":true,"vendor":"codex","protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat","streaming","resume","coding","review","mcp_tools"]});
        fixture
            .ok(
                "POST",
                "/v2/catalog",
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}}),
            )
            .await;
        let resources = json!({"memory_bytes":1024*1024,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"});
        fixture
            .ok(
                "POST",
                "/v2/chats",
                json!({"id":"ceo","project_id":"project","selection":{"mode":"explicit","profile_id":"fixture"},"resources":resources}),
            )
            .await;
        let ceo = json!({"project_id":"project","chat_id":"ceo"});
        fixture.ok("POST", "/v2/portfolio/ceo", ceo.clone()).await;
        fixture.ok("POST", "/v2/portfolio/ceo/start", ceo).await;
        fixture.settle_turn("ceo-startup-v1").await;
        fixture.tick().await;
        fixture
    }

    async fn open(root: TempDir, clock: Arc<TestClock>, start_ms: i64) -> Self {
        let service = SessionService::open_with_clock(
            &root.path().join("state"),
            &peer_executable(),
            "goblins-schedules-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(64 * 1024 * 1024),
                cpu_slot_budget: Some(4),
                max_concurrent_jobs: 4,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
            clock.clone(),
        )
        .await
        .unwrap();
        let application = Application::open(
            service.clone(),
            std::env::current_exe().unwrap(),
            format!("http://{HOST}"),
        )
        .await
        .unwrap();
        let app = router(Control {
            app: application.clone(),
            sessions: service.clone(),
            workflows: WorkflowService::open(service.clone()).await.unwrap(),
            connection: ConnectionInfo {
                protocol_version: 1,
                address: HOST.parse().unwrap(),
                instance: OWNER_TOKEN.into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        Self {
            root,
            clock,
            start_ms,
            service,
            application,
            app,
        }
    }

    async fn restart(self) -> Self {
        let Self {
            root,
            clock,
            start_ms,
            service,
            application,
            app,
        } = self;
        drop((app, application, service));
        Self::open(root, clock, start_ms).await
    }

    fn at(&self, after_start_ms: i64) {
        self.clock
            .0
            .store(self.start_ms + after_start_ms, Ordering::SeqCst);
    }

    async fn tick(&self) {
        self.service.tick().await.unwrap();
        self.application.tick().await.unwrap();
    }

    async fn ticks(&self, count: usize) {
        for _ in 0..count {
            self.tick().await;
        }
    }

    async fn settle_turn(&self, turn_id: &str) {
        let mut launched = None;
        for _ in 0..20 {
            self.tick().await;
            let chat = self.application.chats.status("ceo").await.unwrap();
            let turn = chat.turns.iter().find(|turn| turn.id == turn_id).unwrap();
            if let Ok(session) = self.service.status(&turn.session_id).await
                && let Some(address) = session.address
            {
                launched = Some((turn.session_id.clone(), address));
                break;
            }
        }
        let (session_id, address) = launched.expect("the turn never reached a fixture terminal");
        let directory = fs::read_dir(self.root.path().join("state/chats"))
            .unwrap()
            .map(|chat| {
                chat.unwrap()
                    .path()
                    .join(session_id.strip_prefix("chat-").unwrap())
            })
            .find(|turn| turn.is_dir())
            .unwrap();
        write_json(
            &directory.join("result.json"),
            &json!({"version":1,"turn_id":turn_id,"state":"completed","provider_session_id":"provider-ceo","exit_code":0,"error":null}),
        )
        .unwrap();
        let path = self.root.path().join("runtime.json");
        let mut runtime: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let terminal = runtime["terminals"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|terminal| terminal["address"] == address.as_str())
            .unwrap();
        terminal["state"] = json!("finished");
        terminal["exit_code"] = json!(0);
        terminal["pid"] = Value::Null;
        terminal["reason"] = json!("exit");
        fs::write(path, runtime.to_string()).unwrap();
    }

    async fn ceo_takes_the_wake(&self) {
        let mut wake = None;
        for _ in 0..20 {
            self.tick().await;
            let chat = self.application.chats.status("ceo").await.unwrap();
            wake = chat
                .turns
                .into_iter()
                .find(|turn| turn.id.starts_with(WAKE_ID_PREFIX) && !turn.state.is_terminal())
                .map(|turn| turn.id);
            if wake.is_some() {
                break;
            }
        }
        self.settle_turn(&wake.expect("no wake was dispatched"))
            .await;
        self.tick().await;
    }

    async fn wakes(&self) -> Vec<String> {
        let chat = self.application.chats.status("ceo").await.unwrap();
        let turns = chat.turns.into_iter().map(|turn| (turn.id, turn.text));
        let queued = chat.message_queue.into_iter().map(|m| (m.id, m.text));
        turns
            .chain(queued)
            .filter(|(id, _)| id.starts_with(WAKE_ID_PREFIX))
            .map(|(_, text)| text)
            .collect()
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        token: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", HOST)
            .header("Origin", format!("http://{HOST}"))
            .header("Content-Type", "application/json");
        if let Some(token) = token {
            request = request.header("X-Goblins-Token", token);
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
        self.send(method, path, body, Some(OWNER_TOKEN)).await
    }

    async fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, value) = self.call(method, path, Some(body)).await;
        assert!(status.is_success(), "{method} {path}: {status}: {value}");
        value
    }

    async fn listed(&self) -> Vec<Value> {
        let (status, listing) = self.call("GET", "/v2/schedules", None).await;
        assert_eq!(status, StatusCode::OK, "{listing}");
        listing["schedules"].as_array().unwrap().clone()
    }

    fn hourly(&self, id: &str) -> Value {
        json!({"id":id,"project_id":"project","title":"Dependency audit",
            "ask":"Audit the dependencies and report what changed.",
            "timing":{"kind":"every","first_at_ms":self.start_ms + HOUR_MS,"interval_seconds":3600}})
    }

    fn once(&self, id: &str, after_start_ms: i64) -> Value {
        json!({"id":id,"project_id":"project","title":"Release notes","ask":"Draft the release notes.",
            "timing":{"kind":"once","at_ms":self.start_ms + after_start_ms}})
    }

    fn edit(&self, expected_revision: i64) -> Value {
        json!({"expected_revision":expected_revision,"project_id":"project","title":"Weekly audit",
            "ask":"Audit the dependencies.",
            "timing":{"kind":"every","first_at_ms":self.start_ms + 2 * HOUR_MS,"interval_seconds":604_800}})
    }
}

#[tokio::test]
async fn every_schedule_route_refuses_a_request_without_the_owner_token() {
    let f = Fixture::new().await;
    f.ok("POST", "/v2/schedules", f.hourly("audit")).await;
    let saved = f.listed().await;
    let requests = [
        ("GET", "/v2/schedules", None),
        ("POST", "/v2/schedules", Some(f.once("release", HOUR_MS))),
        ("POST", "/v2/schedules/audit/edit", Some(f.edit(1))),
        ("POST", "/v2/schedules/audit/pause", None),
        ("POST", "/v2/schedules/audit/resume", None),
        ("POST", "/v2/schedules/audit/delete", None),
    ];

    for (method, path, body) in requests {
        for token in [None, Some("another-token")] {
            let (status, refused) = f.send(method, path, body.clone(), token).await;

            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {refused}");
            assert_eq!(refused["error"], "missing or stale instance token");
        }
    }
    assert_eq!(f.listed().await, saved);
}

#[tokio::test]
async fn a_created_schedule_is_listed_with_its_next_due_time_and_no_result_yet() {
    let f = Fixture::new().await;

    let created = f.ok("POST", "/v2/schedules", f.hourly("audit")).await;
    let listed = f.listed().await;

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0], created["schedule"]);
    assert_eq!(listed[0]["id"], "audit");
    assert_eq!(listed[0]["project_id"], "project");
    assert_eq!(listed[0]["title"], "Dependency audit");
    assert_eq!(listed[0]["timing"]["interval_seconds"], 3600);
    assert_eq!(listed[0]["next_due_at_ms"], f.start_ms + HOUR_MS);
    assert_eq!(listed[0]["revision"], 1);
    assert_eq!(listed[0]["is_paused"], false);
    assert_eq!(listed[0]["last_run"], Value::Null);
}

#[tokio::test]
async fn a_schedule_with_invalid_input_is_refused_and_nothing_is_saved() {
    let f = Fixture::new().await;
    let with = |change: fn(&mut Value)| {
        let mut body = f.hourly("audit");
        change(&mut body);
        body
    };
    let refused = [
        (
            with(|body| body["timing"]["interval_seconds"] = json!(5)),
            StatusCode::BAD_REQUEST,
        ),
        (
            with(|body| body["timing"]["first_at_ms"] = json!(1)),
            StatusCode::BAD_REQUEST,
        ),
        (
            with(|body| body["project_id"] = json!("elsewhere")),
            StatusCode::BAD_REQUEST,
        ),
        (
            with(|body| body["ask"] = json!("   ")),
            StatusCode::BAD_REQUEST,
        ),
        (
            with(|body| body["id"] = json!("not/an/id")),
            StatusCode::BAD_REQUEST,
        ),
        (
            with(|body| body["timing"]["kind"] = json!("cron")),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            with(|body| body["run_as"] = json!("owner")),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            with(|body| {
                body.as_object_mut().unwrap().remove("title");
            }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ];

    for (body, expected) in refused {
        let (status, reply) = f.call("POST", "/v2/schedules", Some(body.clone())).await;

        assert_eq!(status, expected, "{body}: {reply}");
    }
    assert!(f.listed().await.is_empty());
}

#[tokio::test]
async fn an_edit_replaces_the_schedule_and_a_stale_or_unknown_one_is_refused() {
    let f = Fixture::new().await;
    f.ok("POST", "/v2/schedules", f.hourly("audit")).await;

    let edited = f.ok("POST", "/v2/schedules/audit/edit", f.edit(1)).await;
    let (stale, stale_reply) = f
        .call("POST", "/v2/schedules/audit/edit", Some(f.edit(1)))
        .await;
    let (unknown, _) = f
        .call("POST", "/v2/schedules/absent/edit", Some(f.edit(1)))
        .await;
    let mut invalid = f.edit(2);
    invalid["timing"]["interval_seconds"] = json!(1);
    let (invalid, _) = f
        .call("POST", "/v2/schedules/audit/edit", Some(invalid))
        .await;

    assert_eq!(edited["schedule"]["title"], "Weekly audit");
    assert_eq!(edited["schedule"]["revision"], 2);
    assert_eq!(
        edited["schedule"]["next_due_at_ms"],
        f.start_ms + 2 * HOUR_MS
    );
    assert_eq!(stale, StatusCode::CONFLICT, "{stale_reply}");
    assert!(
        stale_reply["error"]
            .as_str()
            .unwrap()
            .contains("changed since it was read"),
        "{stale_reply}"
    );
    assert_eq!(unknown, StatusCode::NOT_FOUND);
    assert_eq!(invalid, StatusCode::BAD_REQUEST);
    assert_eq!(f.listed().await, [edited["schedule"].clone()]);
}

#[tokio::test]
async fn a_schedule_is_paused_and_resumed_and_an_unknown_one_is_not_found() {
    let f = Fixture::new().await;
    f.ok("POST", "/v2/schedules", f.hourly("audit")).await;
    f.ok("POST", "/v2/schedules", f.once("release", HOUR_MS))
        .await;

    let paused = f.ok("POST", "/v2/schedules/audit/pause", Value::Null).await;
    let listed_while_paused = f.listed().await;
    let resumed = f
        .ok("POST", "/v2/schedules/audit/resume", Value::Null)
        .await;
    f.ok("POST", "/v2/schedules/release/pause", Value::Null)
        .await;
    f.at(2 * HOUR_MS);
    let (passed, passed_reply) = f.call("POST", "/v2/schedules/release/resume", None).await;
    let (unknown_pause, _) = f.call("POST", "/v2/schedules/absent/pause", None).await;
    let (unknown_resume, _) = f.call("POST", "/v2/schedules/absent/resume", None).await;

    assert_eq!(paused["schedule"]["is_paused"], true);
    assert_eq!(listed_while_paused[0]["is_paused"], true);
    assert_eq!(resumed["schedule"]["is_paused"], false);
    assert_eq!(resumed["schedule"]["next_due_at_ms"], f.start_ms + HOUR_MS);
    assert_eq!(passed, StatusCode::CONFLICT, "{passed_reply}");
    assert_eq!(unknown_pause, StatusCode::NOT_FOUND);
    assert_eq!(unknown_resume, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_deleted_schedule_is_gone_and_deleting_it_again_is_not_found() {
    let f = Fixture::new().await;
    f.ok("POST", "/v2/schedules", f.hourly("audit")).await;

    let (status, deleted) = f.call("POST", "/v2/schedules/audit/delete", None).await;
    let (again, _) = f.call("POST", "/v2/schedules/audit/delete", None).await;

    assert_eq!(status, StatusCode::OK, "{deleted}");
    assert_eq!(
        deleted["deleted"],
        json!({"id":"audit","is_run_in_progress":false})
    );
    assert_eq!(again, StatusCode::NOT_FOUND);
    assert!(f.listed().await.is_empty());
}

#[tokio::test]
async fn a_due_ask_reaches_the_ceo_exactly_once_with_two_clients_connected_and_across_a_restart() {
    let f = Fixture::with_a_started_ceo().await;
    let body = f.once("release", HOUR_MS);
    let (first_client, second_client) = tokio::join!(
        f.call("POST", "/v2/schedules", Some(body.clone())),
        f.call("POST", "/v2/schedules", Some(body.clone()))
    );
    f.at(HOUR_MS);

    for _ in 0..3 {
        let (_, first, second) = tokio::join!(f.tick(), f.listed(), f.listed());
        assert_eq!(first.len(), 1, "{first:?}");
        assert_eq!(second.len(), 1, "{second:?}");
    }
    let (first_sees, second_sees) = tokio::join!(f.listed(), f.listed());
    let wakes_before_restart = f.wakes().await;
    let f = f.restart().await;
    f.at(HOUR_MS + MINUTE_MS);
    f.ticks(3).await;
    let wakes_after_restart = f.wakes().await.len();
    f.ceo_takes_the_wake().await;
    f.ticks(3).await;
    let (first_ends, second_ends) = tokio::join!(f.listed(), f.listed());

    assert_eq!(first_client.0, StatusCode::OK, "{}", first_client.1);
    assert_eq!(second_client.0, StatusCode::OK, "{}", second_client.1);
    assert_eq!(first_client.1, second_client.1);
    assert_eq!(first_sees, second_sees);
    assert_eq!(first_sees[0]["last_run"]["state"], "in_progress");
    assert_eq!(first_sees[0]["last_run"]["due_at_ms"], f.start_ms + HOUR_MS);
    assert_eq!(first_sees[0]["next_due_at_ms"], Value::Null);
    assert_eq!(wakes_before_restart.len(), 1, "{wakes_before_restart:?}");
    assert!(
        wakes_before_restart[0]
            .contains(r#"- Scheduled ask release "Release notes" for project project"#),
        "{}",
        wakes_before_restart[0]
    );
    assert_eq!(wakes_after_restart, 1);
    assert_eq!(first_ends, second_ends);
    assert_eq!(first_ends[0]["last_run"]["state"], "handed");
    assert_eq!(first_ends[0]["last_run"]["missed_count"], 0);
    assert_eq!(f.wakes().await.len(), 1);
    let chat = f.application.chats.status("ceo").await.unwrap();
    assert_eq!(
        chat.turns
            .iter()
            .filter(|turn| !turn.id.starts_with(WAKE_ID_PREFIX))
            .map(|turn| turn.id.as_str())
            .collect::<Vec<_>>(),
        ["ceo-startup-v1"]
    );
}

#[tokio::test]
async fn a_restart_over_missed_due_times_runs_once_and_the_list_says_which_were_missed() {
    let f = Fixture::with_a_started_ceo().await;
    f.ok("POST", "/v2/schedules", f.hourly("audit")).await;
    f.at(3 * HOUR_MS + 10 * MINUTE_MS);

    let f = f.restart().await;
    f.ticks(3).await;
    let listed = f.listed().await;

    let run = &listed[0]["last_run"];
    assert_eq!(run["due_at_ms"], f.start_ms + 3 * HOUR_MS);
    assert_eq!(
        run["missed_due_at_ms"],
        json!([
            f.start_ms + HOUR_MS,
            f.start_ms + 2 * HOUR_MS,
            f.start_ms + 3 * HOUR_MS
        ])
    );
    assert_eq!(run["missed_count"], 3);
    assert_eq!(listed[0]["next_due_at_ms"], f.start_ms + 4 * HOUR_MS);
    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    assert!(
        wakes[0].contains(
            "The controller was not running at that time, so it reaches you late, and it is the one run for all 3 due times that passed meanwhile:"
        ),
        "{}",
        wakes[0]
    );
}
