//! The CEO engine behind a long history, through the composed controller.
//! Herdr is an isolated protocol peer and every agent is a stand-in that
//! answers a launched turn from its own launch descriptor. No provider,
//! account or network is used, and nothing sleeps: the test drives every
//! pass of the serving loop.
#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    controller::write_json, resources::ResourcePolicy, session::SessionService, tasks::TaskState,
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
    sync::{Arc, OnceLock, atomic::AtomicBool},
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:32125";
const OWNER_TOKEN: &str = "test-instance-token";
const PROJECTS: [&str; 3] = ["alpha", "beta", "gamma"];
const APPROVED_REVIEW: &str =
    r#"{"verdict":"approved","summary":"The change satisfies the requested scope.","findings":[]}"#;
/// The title and instruction of the task a test keeps in flight.
const HELD_OPEN: &str = "Hold this work open.";

/// What a live terminal is running, as the stand-in sees it.
enum Step<'a> {
    /// An agent turn, with its prompt.
    Turn(&'a str),
    /// A verification command.
    Command,
}

// An isolated Herdr protocol peer. It records requested terminals and never
// starts a process, so the stand-in agent decides when each one ends.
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
        result={'generation':1,'version':'0.1.23','core':{'id':'load-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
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

// Copies every stored record of the finished work `count` times, as an
// installation that has run for a long time holds them, and moves the wake
// cursors past the copies because all of it was reported long ago. Work that
// is still in flight is not copied.
const SEED_HISTORY: &str = r#"import sqlite3, sys
db = sqlite3.connect(sys.argv[1], timeout=30)
db.execute("CREATE TEMP TABLE n(i INTEGER PRIMARY KEY)")
db.executemany("INSERT INTO n VALUES(?)", ((i,) for i in range(1, int(sys.argv[2]) + 1)))
old_chats = "(SELECT DISTINCT (i-1)/1000 AS k FROM n)"
done = "NOT EXISTS(SELECT 1 FROM harness_turns u WHERE u.chat_id=c.id AND json_extract(u.stored,'$.record.state')<>'completed')"
statements = [
    "INSERT INTO projects_v1(id,name,cwd,created_at_ms) SELECT p.id||'-h'||i,p.name,p.cwd||'-h'||i,p.created_at_ms FROM projects_v1 p,n WHERE p.id LIKE 'task-%'",
    "INSERT INTO sessions(id,request_digest,priority,created_at_ms,data) SELECT s.id||'-h'||i,s.request_digest,s.priority,s.created_at_ms,json_set(s.data,'$.record.id',s.id||'-h'||i,'$.request.id',s.id||'-h'||i) FROM sessions s,n WHERE json_extract(s.data,'$.record.launch_state')='finished'",
    f"INSERT INTO harness_chats(id,stored) SELECT c.id||'-h'||i,json_set(c.stored,'$.spec.id',c.id||'-h'||i) FROM harness_chats c,n WHERE c.id<>'ceo' AND {done}",
    f"INSERT INTO harness_turns(chat_id,id,ordinal,stored) SELECT t.chat_id||'-h'||i,t.id,t.ordinal,json_set(t.stored,'$.record.session_id',json_extract(t.stored,'$.record.session_id')||'-h'||i,'$.session_request.id',json_extract(t.stored,'$.session_request.id')||'-h'||i) FROM harness_turns t JOIN harness_chats c ON c.id=t.chat_id,n WHERE c.id<>'ceo' AND {done}",
    "INSERT INTO gates_v1(project_id,id,data) SELECT g.project_id,g.id||'-h'||i,json_set(g.data,'$.record.id',g.id||'-h'||i,'$.record.session_id',json_extract(g.data,'$.record.session_id')||'-h'||i,'$.request.id',json_extract(g.data,'$.request.id')||'-h'||i) FROM gates_v1 g,n WHERE json_extract(g.data,'$.record.status')='passed'",
    "INSERT INTO autonomous_tasks_v1(id,stored) SELECT t.id||'-h'||i,json_set(t.stored,'$.record.id',t.id||'-h'||i,'$.record.worktree_project_id',json_extract(t.stored,'$.record.worktree_project_id')||'-h'||i) FROM autonomous_tasks_v1 t,n WHERE json_extract(t.stored,'$.record.state')='ready'",
    "INSERT INTO portfolio_proposals_v1(id,body) SELECT p.id||'-h'||i,json_set(p.body,'$.id',p.id||'-h'||i,'$.spec.id',json_extract(p.body,'$.spec.id')||'-h'||i) FROM portfolio_proposals_v1 p,n",
    "INSERT INTO portfolio_proposal_resolutions_v1(proposal_id,decision,note,resolved_at_ms) SELECT r.proposal_id||'-h'||i,r.decision,r.note,r.resolved_at_ms FROM portfolio_proposal_resolutions_v1 r,n",
    "INSERT INTO portfolio_plans_v1(id,body) SELECT p.id||'-h'||i,json_set(p.body,'$.spec.id',p.id||'-h'||i,'$.record.id',p.id||'-h'||i) FROM portfolio_plans_v1 p,n WHERE json_extract(p.body,'$.record.finished_at_ms') IS NOT NULL",
    f"INSERT INTO harness_chats(id,stored) SELECT 'ceo-old-'||k,json_set(c.stored,'$.spec.id','ceo-old-'||k) FROM harness_chats c,{old_chats} WHERE c.id='ceo'",
    "INSERT INTO harness_turns(chat_id,id,ordinal,stored) SELECT 'ceo-old-'||((i-1)/1000),'ceo-wake-h'||i,(i-1)%1000,json_set(t.stored,'$.record.id','ceo-wake-h'||i) FROM (SELECT stored FROM harness_turns WHERE chat_id='ceo' AND id LIKE 'ceo-wake-%' AND json_extract(stored,'$.record.state')='completed' LIMIT 1) t,n",
    "INSERT INTO harness_message_queue_v1(chat_id,id,ordinal,stored) SELECT 'ceo-old-'||((i-1)/1000),'ceo-wake-h'||i,(i-1)%1000,json_set(q.stored,'$.record.id','ceo-wake-h'||i) FROM (SELECT stored FROM harness_message_queue_v1 WHERE chat_id='ceo' AND json_extract(stored,'$.record.state')='dispatched' LIMIT 1) q,n",
    f"INSERT INTO portfolio_ceo_history_v1(project_id,chat_id,replaced_at_ms) SELECT 'alpha','ceo-old-'||k,1 FROM {old_chats}",
    "INSERT INTO task_messages_v1(task_id,chat_id,request_id,sender,body,created_at_ms) SELECT (SELECT id FROM autonomous_tasks_v1 WHERE json_extract(stored,'$.record.state')='ready' LIMIT 1),'history','report-'||i,'worker','Progress.',1 FROM n",
    "INSERT INTO task_message_receipts_v1 SELECT seq,'ceo',1 FROM task_messages_v1",
    "INSERT INTO owner_questions(project_id,id,question,created_at_ms,answer,answered_at_ms) SELECT 'alpha','history-'||i,json_object('id','history-'||i,'project_id','alpha','prompt','Old?','choices',json_array('Yes'),'recommended',NULL),1,json_object('kind','skip'),2 FROM n",
    "INSERT INTO ceo_wake_questions_v1(project_id,question_id,request_id,is_settled) SELECT 'alpha','history-'||i,'history-'||i,1 FROM n",
    "INSERT INTO portfolio_stalls_v1(plan_id,node_id,project_id,title,reason,created_at_ms) SELECT 'history','node','alpha','Old','Old reason.',1 FROM n",
    "UPDATE ceo_wake_v1 SET observation_seq=(SELECT MAX(seq) FROM orchestration_events_v1),message_seq=(SELECT MAX(seq) FROM task_messages_v1),resolution_seq=(SELECT MAX(seq) FROM portfolio_proposal_resolutions_v1)",
    "UPDATE ceo_wake_cursors_v1 SET seq=(SELECT MAX(seq) FROM portfolio_stalls_v1) WHERE source='stall'",
]
with db:
    for statement in statements:
        db.execute(statement)
print(db.execute("SELECT (SELECT count(*) FROM autonomous_tasks_v1),(SELECT count(*) FROM portfolio_proposals_v1),(SELECT count(*) FROM harness_turns WHERE id LIKE 'ceo-wake-%')").fetchone())
"#;

/// Tests in this file measure time or drive many sessions, so they run one
/// at a time.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn fixture_file(name: &str, content: &str) -> PathBuf {
    static DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = DIRECTORY.get_or_init(|| {
        tempfile::Builder::new()
            .prefix("goblins-load-fixture-")
            .tempdir()
            .unwrap()
    });
    let path = directory.path().join(name);
    if !path.exists() {
        fs::write(&path, content).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o500)).unwrap();
    }
    path
}

fn small_resources() -> Value {
    json!({"memory_bytes":1024*1024,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"})
}

/// A task template of a plan node, run by the fixture agent profile.
fn task(project: &str, title: &str, instruction: &str) -> Value {
    let agent = json!({"selection":{"mode":"explicit","profile_id":"fixture"},"resources":small_resources()});
    json!({"project_id":project,"title":title,"instruction":instruction,
        "worker":agent,"reviewer":agent,"gate":{"argv":["/bin/true"],"resources":small_resources()}})
}

struct Fixture {
    root: TempDir,
    service: Arc<SessionService>,
    application: Arc<Application>,
    app: Router,
}

impl Fixture {
    /// Three registered Git projects and an assigned, started CEO, on a
    /// machine that admits `max_sessions` sessions at once.
    async fn new(max_sessions: u32) -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("runtime.json"), br#"{"terminals":[]}"#).unwrap();
        let service = SessionService::open(
            &root.path().join("state"),
            &fixture_file("hc-fixture", PEER),
            "goblins-load-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(64 * 1024 * 1024),
                cpu_slot_budget: Some(max_sessions),
                max_concurrent_jobs: max_sessions,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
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
        let control = Control {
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
        };
        let fixture = Self {
            root,
            service,
            application,
            app: router(control),
        };
        for project in PROJECTS {
            let cwd = fixture.root.path().join(project);
            fs::create_dir(&cwd).unwrap();
            for args in [
                &["init", "-q"][..],
                &["config", "user.name", "Fixture"],
                &["config", "user.email", "fixture@example.invalid"],
                &["commit", "-q", "--allow-empty", "-m", "base"],
            ] {
                let output = std::process::Command::new("git")
                    .arg("-C")
                    .arg(&cwd)
                    .args(args)
                    .output()
                    .unwrap();
                assert!(
                    output.status.success(),
                    "{}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            fixture
                .ok(
                    "POST",
                    "/v2/projects",
                    json!({"id":project,"name":project,"cwd":cwd}),
                )
                .await;
        }
        let catalog = fixture.call("GET", "/v2/catalog", None).await.1;
        let profile = json!({"id":"fixture","label":"Fixture","enabled":true,"vendor":"codex","protocol":"json_lines","executable":"/bin/echo","capabilities":["structured_chat","streaming","resume","coding","review","mcp_tools"]});
        fixture
            .ok(
                "POST",
                "/v2/catalog",
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile]}}),
            )
            .await;
        fixture
            .ok(
                "POST",
                "/v2/chats",
                json!({"id":"ceo","project_id":"alpha","selection":{"mode":"explicit","profile_id":"fixture"},"resources":small_resources()}),
            )
            .await;
        let binding = json!({"project_id":"alpha","chat_id":"ceo"});
        fixture
            .ok("POST", "/v2/portfolio/ceo", binding.clone())
            .await;
        fixture.ok("POST", "/v2/portfolio/ceo/start", binding).await;
        fixture.settle(|_| true).await;
        fixture
    }

    /// One pass of the serving loop.
    async fn tick(&self) {
        self.service.tick().await.unwrap();
        self.application.tick().await.unwrap();
    }

    /// How long a pass of the serving loop takes without the chat service's
    /// step, in the controller's own order. Nothing is in motion while a
    /// pass is measured, so leaving that step out changes nothing the other
    /// steps see.
    async fn timed_pass_without_chats(&self) -> Duration {
        let app = &self.application;
        let started = Instant::now();
        self.service.tick().await.unwrap();
        app.gates.tick().await.unwrap();
        app.tasks.tick().await.unwrap();
        let tracked = app.portfolio_queue.tracked().await.unwrap();
        let observed = app.tasks.observe(tracked).await.unwrap();
        let dispatch = app.portfolio_queue.advance(observed).await.unwrap();
        assert!(dispatch.is_none(), "a measured pass dispatched work");
        let ceo = app.portfolio.ceo().await.unwrap();
        app.ceo_wake.tick(&app.chats, ceo.as_ref()).await.unwrap();
        started.elapsed()
    }

    fn terminals(&self) -> Vec<Value> {
        let runtime: Value =
            serde_json::from_slice(&fs::read(self.root.path().join("runtime.json")).unwrap())
                .unwrap();
        runtime["terminals"].as_array().unwrap().clone()
    }

    fn live_terminals(&self) -> usize {
        self.terminals()
            .iter()
            .filter(|terminal| terminal["state"] == "live")
            .count()
    }

    /// The stand-in for every agent and verification command. Each live
    /// terminal ends the way its process would: a turn the stand-in answers
    /// writes its receipt and final message, and a verification command exits
    /// zero. A step `finishes` rejects stays live. Returns how many terminals
    /// ended.
    fn agents_act(&self, finishes: impl Fn(Step) -> bool) -> usize {
        let path = self.root.path().join("runtime.json");
        let mut runtime: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let mut ended = 0;
        for terminal in runtime["terminals"].as_array_mut().unwrap() {
            if terminal["state"] != "live" {
                continue;
            }
            if terminal["argv"][1] == "internal-harness-run" {
                let descriptor = PathBuf::from(terminal["argv"][2].as_str().unwrap());
                let launch: Value =
                    serde_json::from_slice(&fs::read(&descriptor).unwrap()).unwrap();
                let prompt = launch["text"].as_str().unwrap();
                if !finishes(Step::Turn(prompt)) {
                    continue;
                }
                answer_turn(descriptor.parent().unwrap(), &launch, prompt);
            } else if !finishes(Step::Command) {
                continue;
            }
            terminal["state"] = json!("finished");
            terminal["exit_code"] = json!(0);
            terminal["pid"] = Value::Null;
            terminal["reason"] = json!("exit");
            ended += 1;
        }
        fs::write(path, runtime.to_string()).unwrap();
        ended
    }

    /// Passes of the serving loop, with the stand-in acting after each one,
    /// until the only work in flight is the turns the stand-in leaves open:
    /// one live terminal for each task still being driven, nothing queued,
    /// nothing left to reconcile and no wake owed.
    async fn settle(&self, finishes: impl Fn(Step) -> bool) {
        for _ in 0..200 {
            self.tick().await;
            let ended = self.agents_act(&finishes);
            let live = self.live_terminals();
            let sessions = self.service.list().await.unwrap();
            let is_admitting = sessions
                .iter()
                .any(|session| matches!(session.launch_state.as_str(), "queued" | "launching"));
            let held = sessions
                .iter()
                .filter(|session| session.reservation_held)
                .count();
            let driven = self
                .application
                .tasks
                .list()
                .await
                .unwrap()
                .iter()
                .filter(|task| {
                    !matches!(
                        task.state,
                        TaskState::Ready
                            | TaskState::Cancelled
                            | TaskState::NeedsAttention
                            | TaskState::Uncertain
                    )
                })
                .count();
            let wake = self.application.ceo_wake.status().await.unwrap();
            if ended == 0
                && !is_admitting
                && held == live
                && driven == live
                && wake.pending_id.is_none()
            {
                return;
            }
        }
        panic!("the controller did not settle");
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        credential: (&str, String),
    ) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", HOST)
            .header("Origin", format!("http://{HOST}"))
            .header("Content-Type", "application/json")
            .header(credential.0, credential.1)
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

    /// An owner request carrying the controller's instance token.
    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send(method, path, body, ("X-Goblins-Token", OWNER_TOKEN.into()))
            .await
    }

    async fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, value) = self.call(method, path, Some(body)).await;
        assert!(status.is_success(), "{method} {path}: {status}: {value}");
        value
    }

    /// A tool call made with the assigned CEO's scoped bridge capability.
    async fn ceo_tool(&self, name: &str, arguments: Value) -> Value {
        let descriptor: Value = serde_json::from_slice(
            &fs::read(self.root.path().join("state/bridges/ceo/bridge.json")).unwrap(),
        )
        .unwrap();
        let (status, value) = self
            .send(
                "POST",
                "/v2/agent/tools/call",
                Some(json!({"name":name,"arguments":arguments})),
                (
                    "Authorization",
                    format!(
                        "Bearer {}",
                        descriptor["capability_token"].as_str().unwrap()
                    ),
                ),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{name}: {value}");
        value
    }

    /// The CEO proposes a plan and the owner approves it. Returns the plan.
    async fn approved_plan(&self, id: &str, nodes: Value) -> Value {
        let proposed = self
            .ceo_tool(
                "goblins_propose_graph",
                json!({"id":format!("{id}-request"),"plan":{"id":id,"title":"Requested work","max_active":32,"nodes":nodes}}),
            )
            .await;
        assert_eq!(proposed["status"], "owner_review_required", "{proposed}");
        self.ok(
            "POST",
            &format!(
                "/v2/portfolio/proposals/{}/approve",
                proposed["proposal_id"].as_str().unwrap()
            ),
            json!({}),
        )
        .await["plan"]
            .clone()
    }

    /// Fills the state with `count` copies of everything the finished work
    /// left behind.
    fn seed_history(&self, count: usize) {
        let output = std::process::Command::new("/usr/bin/python3")
            .arg("-c")
            .arg(SEED_HISTORY)
            .arg(self.root.path().join("state/state.sqlite3"))
            .arg(count.to_string())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// What a finished wrapper leaves beside its launch descriptor: a private
/// receipt and a journal with the final message. The provider session is
/// the one the turn resumed, or a new one named after its conversation.
fn answer_turn(directory: &Path, launch: &Value, prompt: &str) {
    let turn_id = launch["turn_id"].as_str().unwrap();
    let session = launch["resume_id"].as_str().map_or_else(
        || {
            format!(
                "provider-{}",
                directory
                    .parent()
                    .unwrap()
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
            )
        },
        str::to_owned,
    );
    let message = if prompt.contains("independent READ-ONLY review") {
        APPROVED_REVIEW
    } else {
        "Done."
    };
    write_json(
        &directory.join("result.json"),
        &json!({"version":1,"turn_id":turn_id,"state":"completed","provider_session_id":session,"exit_code":0,"error":null}),
    )
    .unwrap();
    let journal = directory.join("events.jsonl");
    let event = json!({"seq":1,"turn_id":turn_id,"kind":"message","text":message,"data":{},"created_at_ms":0});
    fs::write(&journal, format!("{event}\n")).unwrap();
    fs::set_permissions(journal, fs::Permissions::from_mode(0o600)).unwrap();
}

const MEASURED_PASSES: usize = 9;

/// The cost of a pass, without the chat service's step, while work is live
/// and `history` finished tasks, proposals, plans and wakes lie behind it,
/// as the fastest of several passes. The live work is one task waiting on
/// its agent's turn and one waiting on its verification command.
async fn pass_cost(history: usize) -> Duration {
    // Arrange: one task run to ready with everything it leaves behind, two
    // tasks held in flight, and then the history copied from the finished one.
    let f = Fixture::new(4).await;
    let finished = f
        .approved_plan(
            "finished",
            json!([{"id":"work","task":task("alpha", "Finished work", "Change the fixture.")}]),
        )
        .await;
    f.settle(|_| true).await;
    let finished_task = finished["runs"][0]["nodes"][0]["task_id"].as_str().unwrap();
    let state = f.application.tasks.get(finished_task).await.unwrap().state;
    assert_eq!(state, TaskState::Ready);
    f.approved_plan(
        "live",
        json!([
            {"id":"turn","task":task("beta", HELD_OPEN, HELD_OPEN)},
            {"id":"command","task":task("gamma", "Verify the fixture", "Change the fixture.")}
        ]),
    )
    .await;
    f.settle(|step| match step {
        Step::Turn(prompt) => !prompt.contains(HELD_OPEN),
        Step::Command => false,
    })
    .await;
    assert_eq!(f.live_terminals(), 2);
    f.seed_history(history);

    // Act
    let mut fastest = Duration::MAX;
    for _ in 0..MEASURED_PASSES {
        fastest = fastest.min(f.timed_pass_without_chats().await);
    }

    assert_eq!(f.live_terminals(), 2);
    fastest
}

/// The chat service's step is left out: it belongs to another slice and
/// still reads every conversation on each pass.
#[tokio::test]
async fn a_pass_without_the_chat_step_costs_about_the_same_behind_ten_or_five_thousand_finished_items()
 {
    let _serial = SERIAL.lock().await;

    let short_history = pass_cost(10).await;
    let long_history = pass_cost(5_000).await;

    println!(
        "one pass with live work: {short_history:?} behind 10 finished items, {long_history:?} behind 5000"
    );
    assert!(
        long_history <= short_history * 2,
        "behind 5000 finished items a pass took {long_history:?}, against {short_history:?} behind 10"
    );
}
