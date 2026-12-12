#![cfg(unix)]

mod support;

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    ceo_wake::WAKE_ID_PREFIX,
    controller::write_json,
    portfolio_queue::Phase,
    resources::ResourcePolicy,
    session::SessionService,
    tasks::{TaskState, TaskStepKind, TaskStepState},
    workflow::WorkflowService,
};
use goblinsd::{
    application::Application,
    control::{ConnectionInfo, Control, router},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:32125";
const OWNER_TOKEN: &str = "test-instance-token";
const PROJECTS: [&str; 3] = ["alpha", "beta", "gamma"];
const APPROVED_REVIEW: &str =
    r#"{"verdict":"approved","summary":"The change satisfies the requested scope.","findings":[]}"#;
const HELD_OPEN: &str = "Hold this work open.";

const CONTEXT_HEAVY: &str = "Rework the whole fixture in one conversation.";

struct Launch {
    conversation: PathBuf,
    turn_id: String,
    text: String,
    resumed: Option<String>,
    session: String,
}

enum Step<'a> {
    Turn(&'a str),
    Command,
}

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

const SEED_HISTORY: &str = r#"import sqlite3, sys
db = sqlite3.connect(sys.argv[1], timeout=30)
db.execute("CREATE TEMP TABLE n(i INTEGER PRIMARY KEY)")
db.executemany("INSERT INTO n VALUES(?)", ((i,) for i in range(1, int(sys.argv[2]) + 1)))
old_chats = "(SELECT DISTINCT (i-1)/1000 AS k FROM n)"
done = "NOT EXISTS(SELECT 1 FROM harness_turns u WHERE u.chat_id=c.id AND json_extract(u.stored,'$.record.state')<>'completed')"
CEO_TURNS_BELOW_THE_CHAT_LIMIT = 900
finished_earlier = "'$.record.updated_at_ms',json_extract(t.stored,'$.record.updated_at_ms')-i"
statements = [
    "INSERT INTO projects_v1(id,name,cwd,created_at_ms) SELECT p.id||'-h'||i,p.name,p.cwd||'-h'||i,p.created_at_ms FROM projects_v1 p,n WHERE p.id LIKE 'task-%'",
    "INSERT INTO sessions(id,request_digest,priority,created_at_ms,data) SELECT s.id||'-h'||i,s.request_digest,s.priority,s.created_at_ms,json_set(s.data,'$.record.id',s.id||'-h'||i,'$.request.id',s.id||'-h'||i) FROM sessions s,n WHERE json_extract(s.data,'$.record.launch_state')='finished'",
    f"INSERT INTO harness_chats(id,stored) SELECT c.id||'-h'||i,json_set(c.stored,'$.spec.id',c.id||'-h'||i) FROM harness_chats c,n WHERE c.id<>'ceo' AND {done}",
    f"INSERT INTO harness_turns(chat_id,id,ordinal,stored) SELECT t.chat_id||'-h'||i,t.id,t.ordinal,json_set(t.stored,'$.record.session_id',json_extract(t.stored,'$.record.session_id')||'-h'||i,'$.session_request.id',json_extract(t.stored,'$.session_request.id')||'-h'||i,{finished_earlier}) FROM harness_turns t JOIN harness_chats c ON c.id=t.chat_id,n WHERE c.id<>'ceo' AND {done}",
    "INSERT INTO gates_v1(project_id,id,data) SELECT g.project_id,g.id||'-h'||i,json_set(g.data,'$.record.id',g.id||'-h'||i,'$.record.session_id',json_extract(g.data,'$.record.session_id')||'-h'||i,'$.request.id',json_extract(g.data,'$.request.id')||'-h'||i) FROM gates_v1 g,n WHERE json_extract(g.data,'$.record.status')='passed'",
    "INSERT INTO autonomous_tasks_v1(id,stored) SELECT t.id||'-h'||i,json_set(t.stored,'$.record.id',t.id||'-h'||i,'$.record.worktree_project_id',json_extract(t.stored,'$.record.worktree_project_id')||'-h'||i) FROM autonomous_tasks_v1 t,n WHERE json_extract(t.stored,'$.record.state')='ready'",
    "INSERT INTO portfolio_proposals_v1(id,body) SELECT p.id||'-h'||i,json_set(p.body,'$.id',p.id||'-h'||i,'$.spec.id',json_extract(p.body,'$.spec.id')||'-h'||i) FROM portfolio_proposals_v1 p,n",
    "INSERT INTO portfolio_proposal_resolutions_v1(proposal_id,decision,note,resolved_at_ms) SELECT r.proposal_id||'-h'||i,r.decision,r.note,r.resolved_at_ms FROM portfolio_proposal_resolutions_v1 r,n",
    "INSERT INTO portfolio_plans_v1(id,body) SELECT p.id||'-h'||i,json_set(p.body,'$.spec.id',p.id||'-h'||i,'$.record.id',p.id||'-h'||i) FROM portfolio_plans_v1 p,n WHERE json_extract(p.body,'$.record.finished_at_ms') IS NOT NULL",
    f"INSERT INTO harness_chats(id,stored) SELECT 'ceo-old-'||k,json_set(c.stored,'$.spec.id','ceo-old-'||k) FROM harness_chats c,{old_chats} WHERE c.id='ceo'",
    f"INSERT INTO harness_turns(chat_id,id,ordinal,stored) SELECT 'ceo-old-'||((i-1)/1000),'ceo-wake-h'||i,(i-1)%1000,json_set(t.stored,'$.record.id','ceo-wake-h'||i,{finished_earlier}) FROM (SELECT stored FROM harness_turns WHERE chat_id='ceo' AND id LIKE 'ceo-wake-%' AND json_extract(stored,'$.record.state')='completed' LIMIT 1) t,n",
    "INSERT INTO harness_message_queue_v1(chat_id,id,ordinal,stored) SELECT 'ceo-old-'||((i-1)/1000),'ceo-wake-h'||i,(i-1)%1000,json_set(q.stored,'$.record.id','ceo-wake-h'||i) FROM (SELECT stored FROM harness_message_queue_v1 WHERE chat_id='ceo' AND json_extract(stored,'$.record.state')='dispatched' LIMIT 1) q,n",
    f"INSERT INTO harness_turns(chat_id,id,ordinal,stored) SELECT 'ceo','ceo-wake-c'||i,(SELECT MAX(ordinal) FROM harness_turns WHERE chat_id='ceo')+i,json_set(t.stored,'$.record.id','ceo-wake-c'||i,{finished_earlier}) FROM (SELECT stored FROM harness_turns WHERE chat_id='ceo' AND id LIKE 'ceo-wake-%' AND json_extract(stored,'$.record.state')='completed' LIMIT 1) t,n WHERE i<={CEO_TURNS_BELOW_THE_CHAT_LIMIT}",
    f"INSERT INTO portfolio_ceo_history_v1(project_id,chat_id,replaced_at_ms) SELECT 'alpha','ceo-old-'||k,1 FROM {old_chats}",
    "INSERT INTO task_messages_v1(task_id,chat_id,request_id,sender,body,created_at_ms) SELECT (SELECT id FROM autonomous_tasks_v1 WHERE json_extract(stored,'$.record.state')='ready' LIMIT 1),'history','report-'||i,'worker','Progress.',1 FROM n",
    "INSERT INTO task_message_receipts_v1 SELECT seq,'ceo',1 FROM task_messages_v1",
    "INSERT INTO owner_questions(project_id,id,question,created_at_ms,answer,answered_at_ms) SELECT 'alpha','history-'||i,json_object('id','history-'||i,'project_id','alpha','prompt','Old?','choices',json_array('Yes'),'recommended',NULL),1,json_object('kind','skip'),2 FROM n",
    "INSERT INTO ceo_wake_questions_v1(project_id,question_id,request_id,is_settled) SELECT 'alpha','history-'||i,'history-'||i,1 FROM n",
    "INSERT INTO portfolio_stalls_v1(plan_id,node_id,project_id,title,reason,created_at_ms) SELECT 'history','node','alpha','Old','Old reason.',1 FROM n",
    "UPDATE ceo_wake_v1 SET observation_seq=(SELECT MAX(seq) FROM orchestration_events_v1),message_seq=(SELECT MAX(seq) FROM task_messages_v1),resolution_seq=(SELECT MAX(seq) FROM portfolio_proposal_resolutions_v1)",
    "UPDATE ceo_wake_cursors_v1 SET seq=(SELECT MAX(seq) FROM portfolio_stalls_v1) WHERE source='stall'",
    "INSERT INTO task_sessions_v1(chat_id,task_id,project_id,started_at_ms) SELECT 'history-chat-'||i,'history-'||i,'beta',1 FROM n",
    "INSERT INTO chat_edits_v1(chat_id,path,reported_at_ms) SELECT 'history-chat-'||i,'notes.md',1 FROM n",
    "INSERT INTO task_observations_v1(task_id,project_id,chat_id,observed_at_ms,files,is_incomplete) SELECT 'history-'||i,'beta','history-chat-'||i,1,1,0 FROM n",
    "INSERT INTO task_edits_v1(task_id,project_id,path,regions) SELECT 'history-'||i,'beta','notes.md',NULL FROM n",
    "INSERT INTO edit_overlaps_v1(project_id,first_task_id,second_task_id,path,first_regions,second_regions,detected_at_ms) SELECT 'beta','history-'||i,'history-z'||i,'notes.md',NULL,NULL,1 FROM n",
    "UPDATE edit_overlap_cursors_v1 SET seq=(SELECT MAX(seq) FROM task_edits_v1) WHERE name='pass'",
    "UPDATE edit_overlap_cursors_v1 SET seq=(SELECT MAX(seq) FROM edit_overlaps_v1) WHERE name='wake'",
]
with db:
    for statement in statements:
        db.execute(statement)
print(db.execute("SELECT (SELECT count(*) FROM autonomous_tasks_v1),(SELECT count(*) FROM portfolio_proposals_v1),(SELECT count(*) FROM harness_turns WHERE id LIKE 'ceo-wake-%')").fetchone())
"#;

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
        support::write_executable(&path, content, "500");
    }
    path
}

fn small_resources() -> Value {
    json!({"memory_bytes":1024*1024,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"})
}

fn task(project: &str, title: &str, instruction: &str) -> Value {
    let agent = json!({"selection":{"mode":"explicit","profile_id":"fixture"},"resources":small_resources()});
    let reviewer = json!({"selection":{"mode":"explicit","profile_id":"fixture-review"},"resources":small_resources()});
    json!({"project_id":project,"title":title,"instruction":instruction,
        "worker":agent,"reviewer":reviewer,"gate":{"argv":["/bin/true"],"resources":small_resources()}})
}

struct Work {
    steps: u64,
    rows_written: u64,
}

struct Fixture {
    root: TempDir,
    service: Arc<SessionService>,
    application: Arc<Application>,
    app: Router,
    launches: RefCell<Vec<Launch>>,
}

impl Fixture {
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
            launches: RefCell::new(Vec::new()),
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
        let review_profile = json!({"id":"fixture-review","label":"Fixture review","enabled":true,"vendor":"codex","protocol":"json_lines","executable":"/bin/cat","capabilities":["structured_chat","streaming","resume","review","mcp_tools"]});
        fixture
            .ok(
                "POST",
                "/v2/catalog",
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile,review_profile]}}),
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

    async fn tick(&self) {
        self.service.tick().await.unwrap();
        self.application.tick().await.unwrap();
        self.application
            .tasks
            .finish_context_builds()
            .await
            .unwrap();
        self.application.agents.tick().await.unwrap();
    }

    async fn work_of_one_pass(&self) -> Work {
        let store = &self.service.store;
        let (steps, rows_written) = (store.steps(), store.rows_written());
        self.tick().await;
        Work {
            steps: store.steps() - steps,
            rows_written: store.rows_written() - rows_written,
        }
    }

    fn terminals(&self) -> Vec<Value> {
        let runtime: Value =
            serde_json::from_slice(&fs::read(self.root.path().join("runtime.json")).unwrap())
                .unwrap();
        runtime["terminals"].as_array().unwrap().clone()
    }

    fn live_terminals(&self) -> usize {
        self.live_addresses().len()
    }

    fn live_addresses(&self) -> BTreeSet<String> {
        self.terminals()
            .iter()
            .filter(|terminal| terminal["state"] == "live")
            .map(|terminal| terminal["address"].as_str().unwrap().to_owned())
            .collect()
    }

    fn agents_act(&self, finishes: impl Fn(&str, Step) -> bool) -> usize {
        let path = self.root.path().join("runtime.json");
        let mut runtime: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let mut ended = 0;
        for terminal in runtime["terminals"].as_array_mut().unwrap() {
            if terminal["state"] != "live" {
                continue;
            }
            let address = terminal["address"].as_str().unwrap().to_owned();
            if terminal["argv"][1] == "internal-harness-run" {
                let descriptor = PathBuf::from(terminal["argv"][2].as_str().unwrap());
                let launch: Value =
                    serde_json::from_slice(&fs::read(&descriptor).unwrap()).unwrap();
                let prompt = launch["text"].as_str().unwrap();
                if !finishes(&address, Step::Turn(prompt)) {
                    continue;
                }
                self.launches.borrow_mut().push(answer_turn(
                    descriptor.parent().unwrap(),
                    &launch,
                    prompt,
                ));
            } else if !finishes(&address, Step::Command) {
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

    async fn settle(&self, finishes: impl Fn(Step) -> bool) {
        for _ in 0..200 {
            self.tick().await;
            if self.agents_act(|_, step| finishes(step)) == 0 && self.is_settled().await {
                return;
            }
        }
        panic!("the controller did not settle");
    }

    async fn is_settled(&self) -> bool {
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
            .filter(|task| is_driven(task.state))
            .count();
        let wake = self.application.ceo_wake.status().await.unwrap();
        !is_admitting && held == live && driven == live && wake.pending_id.is_none()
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

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send(method, path, body, ("X-Goblins-Token", OWNER_TOKEN.into()))
            .await
    }

    async fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, value) = self.call(method, path, Some(body)).await;
        assert!(status.is_success(), "{method} {path}: {status}: {value}");
        value
    }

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

    async fn approved_plan(&self, id: &str, max_active: usize, nodes: Value) -> Value {
        let proposed = self
            .ceo_tool(
                "goblins_propose_graph",
                json!({"id":format!("{id}-request"),"catalog_revision":self.ceo_tool("goblins_playbooks",json!({"id":format!("{id}-request")})).await["catalog_revision"],"reason":"These requests need a combined graph.","plan":{"id":id,"title":"Requested work","max_active":max_active,"nodes":nodes}}),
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

    fn sql(&self, script: &str) -> String {
        let output = std::process::Command::new("/usr/bin/python3")
            .arg("-c")
            .arg("import sqlite3,sys; db=sqlite3.connect(sys.argv[1],timeout=30); rows=[r for statement in sys.argv[2].split(';;') for r in db.execute(statement).fetchall()]; db.commit(); print(rows[-1][0] if rows else '')")
            .arg(self.root.path().join("state/state.sqlite3"))
            .arg(script)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn count_plan_writes(&self) {
        self.sql("CREATE TABLE plan_writes(n INTEGER NOT NULL);;INSERT INTO plan_writes VALUES(0);;CREATE TRIGGER count_plan_writes AFTER UPDATE ON portfolio_plans_v1 BEGIN UPDATE plan_writes SET n=n+1; END");
    }

    fn plan_writes(&self) -> u64 {
        self.sql("SELECT n FROM plan_writes").parse().unwrap()
    }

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

fn is_driven(state: TaskState) -> bool {
    !matches!(
        state,
        TaskState::Ready | TaskState::Cancelled | TaskState::NeedsAttention | TaskState::Uncertain
    )
}

fn answer_turn(directory: &Path, launch: &Value, prompt: &str) -> Launch {
    let turn_id = launch["turn_id"].as_str().unwrap();
    let conversation = directory.parent().unwrap().to_owned();
    let resumed = launch["resume_id"].as_str().map(str::to_owned);
    let session = resumed.clone().unwrap_or_else(|| {
        format!(
            "provider-{}",
            conversation.file_name().unwrap().to_string_lossy()
        )
    });
    if prompt.contains(HELD_OPEN) {
        fs::write(
            Path::new(launch["cwd"].as_str().unwrap()).join("notes.md"),
            "Held open.\n",
        )
        .unwrap();
    }
    if prompt.contains(CONTEXT_HEAVY) && prompt.contains("Implement the requested work") {
        write_json(
            &directory.join("usage.json"),
            &json!({"turn_id":turn_id,"used":180_000,"size":200_000,"reported_at_ms":1}),
        )
        .unwrap();
    }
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
    Launch {
        conversation,
        turn_id: turn_id.to_owned(),
        text: prompt.to_owned(),
        resumed,
        session,
    }
}

const UNAPPROVED_SKILL: &str = "unapproved-skill";

fn stalls_reported(wake: &str) -> usize {
    let mut count = 0;
    let mut is_after_a_stall = false;
    for line in wake.lines() {
        if line.starts_with("- Plan ") {
            count += 1;
            is_after_a_stall = true;
        } else if let Some(more) = line
            .strip_prefix("- And ")
            .and_then(|rest| rest.strip_suffix(" more of the same kind."))
            .filter(|_| is_after_a_stall)
        {
            count += more.parse::<usize>().unwrap();
        } else {
            is_after_a_stall = false;
        }
    }
    count
}

fn reported_changes(wake: &str) -> usize {
    wake.lines()
        .skip_while(|line| !line.starts_with("What changed"))
        .skip(1)
        .take_while(|line| !line.is_empty())
        .count()
}

struct PassesBehindHistory {
    quiet: Work,
    finishing_a_turn: Work,
}

async fn passes_behind_history(history: usize) -> PassesBehindHistory {
    let f = Fixture::new(4).await;
    let finished = f
        .approved_plan(
            "finished",
            32,
            json!([{"id":"work","task":task("alpha", "Finished work", "Change the fixture.")}]),
        )
        .await;
    f.settle(|_| true).await;
    let finished_task = finished["runs"][0]["nodes"][0]["task_id"].as_str().unwrap();
    let state = f.application.tasks.get(finished_task).await.unwrap().state;
    assert_eq!(state, TaskState::Ready);
    f.approved_plan(
        "live",
        32,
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

    let quiet = f.work_of_one_pass().await;
    assert_eq!(f.live_terminals(), 2);
    f.agents_act(|_, step| matches!(step, Step::Turn(_)));
    let finishing_a_turn = f.work_of_one_pass().await;
    assert_eq!(
        f.sql("SELECT seq FROM edit_overlap_cursors_v1 WHERE name='pass'"),
        f.sql("SELECT MAX(seq) FROM task_edits_v1")
    );
    let held = f
        .application
        .tasks
        .list()
        .await
        .unwrap()
        .into_iter()
        .find(|task| task.title == HELD_OPEN)
        .unwrap();
    let (_, edits) = f
        .call("GET", &format!("/v2/tasks/{}/edits", held.id), None)
        .await;
    assert_eq!(
        edits["files"],
        json!([{"path":"notes.md","whole_file":true,"lines":[]}])
    );

    PassesBehindHistory {
        quiet,
        finishing_a_turn,
    }
}

const STEPS_A_RANDOM_KEY_POSITION_CAN_SHIFT_A_PASS: u64 = 64;

#[tokio::test]
async fn a_pass_does_the_same_work_behind_a_hundred_or_five_thousand_finished_items_and_a_quiet_one_writes_nothing()
 {
    let _serial = SERIAL.lock().await;

    let short_history = passes_behind_history(100).await;
    let long_history = passes_behind_history(5_000).await;

    for (pass, short, long) in [
        ("quiet", &short_history.quiet, &long_history.quiet),
        (
            "finishing a turn",
            &short_history.finishing_a_turn,
            &long_history.finishing_a_turn,
        ),
    ] {
        println!(
            "{pass} pass with live work: {} SQLite steps and {} rows written behind 100 finished items, {} and {} behind 5000",
            short.steps, short.rows_written, long.steps, long.rows_written
        );
        assert!(
            long.steps.abs_diff(short.steps) <= STEPS_A_RANDOM_KEY_POSITION_CAN_SHIFT_A_PASS,
            "{pass} pass: {} SQLite steps behind 5000 finished items, {} behind 100",
            long.steps,
            short.steps
        );
        assert_eq!(long.rows_written, short.rows_written, "{pass} pass");
    }
    assert_eq!(short_history.quiet.rows_written, 0);
}

const HISTORY_FROM_EARLIER_DAYS: &str = "UPDATE harness_chats SET stored=json_set(stored,'$.updated_at_ms',1) WHERE id LIKE '%-h%' OR id LIKE 'ceo-old-%'";

async fn steps_of_creating_a_goblin_chat(history: usize) -> u64 {
    let f = Fixture::new(4).await;
    f.approved_plan(
        "finished",
        32,
        json!([{"id":"work","task":task("alpha", "Finished work", "Change the fixture.")}]),
    )
    .await;
    f.settle(|_| true).await;
    f.seed_history(history);
    f.sql(HISTORY_FROM_EARLIER_DAYS);
    let goblin = json!({"id":"next-goblin","project_id":"gamma","selection":{"mode":"explicit","profile_id":"fixture"},"resources":small_resources()});

    let before = f.service.store.steps();
    let created = f.ok("POST", "/v2/chats", goblin).await;
    let steps = f.service.store.steps() - before;

    assert!(created["chat"]["name"].is_string(), "{created}");
    steps
}

#[tokio::test]
async fn creating_a_goblin_chat_costs_the_same_behind_a_hundred_or_five_thousand_finished_quests() {
    let _serial = SERIAL.lock().await;

    let short = steps_of_creating_a_goblin_chat(100).await;
    let long = steps_of_creating_a_goblin_chat(5_000).await;

    println!(
        "creating a goblin chat: {short} SQLite steps behind 100 finished quests, {long} behind 5000"
    );
    assert!(
        long.abs_diff(short) <= STEPS_A_RANDOM_KEY_POSITION_CAN_SHIFT_A_PASS,
        "creating a goblin chat: {long} SQLite steps behind 5000 finished quests, {short} behind 100"
    );
}

const MACHINE_FULL: &str =
    "waiting for a running task to finish: this machine runs 2 sessions at once";

struct QuietPass {
    steps: u64,
    plan_writes: u64,
}

async fn a_quiet_pass_with_waiting_work(plans: usize, waiting_per_plan: usize) -> QuietPass {
    let f = Fixture::new(2).await;
    let waiting_work = |plan: usize| -> Vec<Value> {
        (0..waiting_per_plan)
            .map(|number| {
                json!({"id":format!("waiting-{number}"),
                    "task":task("alpha", &format!("Waiting work {plan}-{number}"), "Change the fixture.")})
            })
            .collect()
    };
    let mut held = vec![
        json!({"id":"held-beta","priority":100,"task":task("beta", HELD_OPEN, HELD_OPEN)}),
        json!({"id":"held-gamma","priority":100,"task":task("gamma", HELD_OPEN, HELD_OPEN)}),
    ];
    held.extend(waiting_work(0));
    f.approved_plan("live-0", 32, json!(held)).await;
    for plan in 1..plans {
        f.approved_plan(&format!("live-{plan}"), 32, json!(waiting_work(plan)))
            .await;
    }
    f.settle(|step| match step {
        Step::Turn(prompt) => !prompt.contains(HELD_OPEN),
        Step::Command => true,
    })
    .await;
    f.count_plan_writes();

    let steps = f.work_of_one_pass().await.steps;

    assert_eq!(f.application.tasks.list().await.unwrap().len(), 2);
    let reasons: Vec<Option<String>> = f
        .application
        .portfolio_queue
        .waiting()
        .await
        .unwrap()
        .into_iter()
        .map(|node| node.reason)
        .collect();
    assert_eq!(
        reasons,
        vec![Some(MACHINE_FULL.to_owned()); waiting_per_plan * plans]
    );
    QuietPass {
        steps,
        plan_writes: f.plan_writes(),
    }
}

#[tokio::test]
async fn a_pass_reads_each_waiting_plan_once_writes_none_and_never_looks_at_a_waiting_task() {
    let _serial = SERIAL.lock().await;

    let one_each = a_quiet_pass_with_waiting_work(8, 1).await;
    let thirty_each = a_quiet_pass_with_waiting_work(8, 30).await;
    let two_plans = a_quiet_pass_with_waiting_work(2, 30).await;
    let sixteen_plans = a_quiet_pass_with_waiting_work(16, 30).await;

    let steps_per_added_plan = thirty_each.steps.saturating_sub(two_plans.steps) / 6;
    println!(
        "SQLite steps of a quiet pass: {} with 8 plans of 1 waiting task, {} with 8 plans of 30, {} with 2 plans of 30, {} with 16 plans of 30; {steps_per_added_plan} for each added plan",
        one_each.steps, thirty_each.steps, two_plans.steps, sixteen_plans.steps
    );
    for pass in [&one_each, &thirty_each, &two_plans, &sixteen_plans] {
        assert_eq!(pass.plan_writes, 0);
    }
    assert!(
        thirty_each.steps.abs_diff(one_each.steps) <= STEPS_A_RANDOM_KEY_POSITION_CAN_SHIFT_A_PASS,
        "8 or 240 waiting tasks in 8 plans: {} and {} steps",
        one_each.steps,
        thirty_each.steps
    );
    assert!(
        sixteen_plans.steps.saturating_sub(thirty_each.steps)
            <= 8 * steps_per_added_plan + STEPS_A_RANDOM_KEY_POSITION_CAN_SHIFT_A_PASS,
        "8 or 16 waiting plans: {} and {} steps",
        thirty_each.steps,
        sixteen_plans.steps
    );
}

async fn a_quiet_pass_with_work_waiting_on_claims(
    plans: usize,
    waiting_per_plan: usize,
) -> QuietPass {
    let f = Fixture::new(8).await;
    let waiting_work = |plan: usize| -> Vec<Value> {
        (0..waiting_per_plan)
            .map(|number| {
                json!({"id":format!("waiting-{number}"),
                    "task":task("alpha", &format!("Waiting work {plan}-{number}"), "Change the fixture.")})
            })
            .collect()
    };
    let mut held =
        vec![json!({"id":"held-alpha","priority":100,"task":task("alpha", HELD_OPEN, HELD_OPEN)})];
    held.extend(waiting_work(0));
    f.approved_plan("live-0", 32, json!(held)).await;
    for plan in 1..plans {
        f.approved_plan(&format!("live-{plan}"), 32, json!(waiting_work(plan)))
            .await;
    }
    f.settle(|step| match step {
        Step::Turn(prompt) => !prompt.contains(HELD_OPEN),
        Step::Command => true,
    })
    .await;
    f.count_plan_writes();

    let steps = f.work_of_one_pass().await.steps;

    let running = f.application.tasks.list().await.unwrap();
    assert_eq!(running.len(), 1);
    let waiting_for = format!(
        "waiting for quest {} \"{HELD_OPEN}\": it claims the whole project, which overlaps this work's claim the whole project",
        running[0].id
    );
    for node in f.application.portfolio_queue.waiting().await.unwrap() {
        assert_eq!(node.reason.as_deref(), Some(waiting_for.as_str()));
    }
    QuietPass {
        steps,
        plan_writes: f.plan_writes(),
    }
}

#[tokio::test]
async fn work_waiting_behind_a_running_quests_claims_costs_a_pass_the_same_for_one_or_thirty_per_plan()
 {
    let _serial = SERIAL.lock().await;

    let one_each = a_quiet_pass_with_work_waiting_on_claims(8, 1).await;
    let thirty_each = a_quiet_pass_with_work_waiting_on_claims(8, 30).await;

    println!(
        "SQLite steps of a quiet pass with work waiting on a running quest's claims: {} with 8 plans of 1, {} with 8 plans of 30",
        one_each.steps, thirty_each.steps
    );
    assert_eq!(one_each.plan_writes, 0);
    assert_eq!(thirty_each.plan_writes, 0);
    assert!(
        thirty_each.steps.abs_diff(one_each.steps) <= STEPS_A_RANDOM_KEY_POSITION_CAN_SHIFT_A_PASS,
        "8 or 240 tasks waiting on claims in 8 plans: {} and {} steps",
        one_each.steps,
        thirty_each.steps
    );
}

const MACHINE_SESSIONS: usize = 2;
const PLAN_MAX_ACTIVE_ABOVE_THE_MACHINE: usize = 3;
const PASSES_BEFORE_WORK_COUNTS_AS_STALLED: usize = 300;

#[derive(Default)]
struct Watch {
    passes: usize,
    peak_running: usize,
    live_after_the_previous_pass: BTreeSet<String>,
    queued_before: BTreeSet<String>,
    queued_passes: BTreeMap<String, usize>,
    session_waits: usize,
    task_waits: usize,
    node_waits: usize,
}

impl Watch {
    async fn pass(&mut self, f: &Fixture) {
        self.passes += 1;
        assert!(
            self.passes <= PASSES_BEFORE_WORK_COUNTS_AS_STALLED,
            "the controller made no progress"
        );
        f.tick().await;

        let live = f.live_addresses();
        let sessions = f.service.list().await.unwrap();
        let reserved = sessions
            .iter()
            .filter(|session| session.reservation_held)
            .count();
        assert!(
            live.len() <= MACHINE_SESSIONS && reserved <= MACHINE_SESSIONS,
            "{} live, {reserved} reserved",
            live.len()
        );
        self.peak_running = self.peak_running.max(live.len());

        let mut queued = BTreeSet::new();
        for session in sessions
            .iter()
            .filter(|session| session.launch_state == "queued")
        {
            if self.queued_before.contains(&session.id) {
                assert!(!session.queue_reasons.is_empty(), "{}", session.id);
                self.session_waits += 1;
            }
            queued.insert(session.id.clone());
        }
        self.queued_before = queued;

        let tasks = f.application.tasks.list().await.unwrap();
        let driven = tasks.iter().filter(|task| is_driven(task.state)).count();
        assert!(driven <= MACHINE_SESSIONS, "{driven} tasks are driven");
        for task in &tasks {
            assert!(
                task.state == TaskState::Ready || is_driven(task.state),
                "{}: {:?}",
                task.id,
                task.last_error
            );
            let is_queued = is_driven(task.state)
                && task
                    .steps
                    .last()
                    .is_some_and(|step| step.state == TaskStepState::Queued);
            let passes = self.queued_passes.entry(task.id.clone()).or_default();
            *passes = if is_queued { *passes + 1 } else { 0 };
            assert!(
                *passes < 3 || task.waiting_reason.is_some(),
                "{} waits silently",
                task.id
            );
            self.task_waits += usize::from(task.waiting_reason.is_some());
        }

        for node in f.application.portfolio_queue.waiting().await.unwrap() {
            assert!(node.reason.is_some(), "{} {}", node.plan_id, node.node_id);
            self.node_waits += 1;
        }

        let ceo = f.application.chats.status("ceo").await.unwrap();
        let outstanding = ceo
            .message_queue
            .iter()
            .map(|message| &message.id)
            .chain(
                ceo.turns
                    .iter()
                    .filter(|turn| !turn.state.is_terminal())
                    .map(|turn| &turn.id),
            )
            .filter(|id| id.starts_with(WAKE_ID_PREFIX))
            .count();
        assert!(outstanding <= 1, "{outstanding} wakes are outstanding");

        let running_for_two_passes: BTreeSet<String> = live
            .intersection(&self.live_after_the_previous_pass)
            .cloned()
            .collect();
        f.agents_act(|address, _| running_for_two_passes.contains(address));
        self.live_after_the_previous_pass =
            live.difference(&running_for_two_passes).cloned().collect();
    }
}

#[tokio::test]
async fn fifty_requests_across_three_projects_stay_bounded_and_land_follow_ups_in_place() {
    let _serial = SERIAL.lock().await;

    let f = Fixture::new(MACHINE_SESSIONS as u32).await;
    let mut watch = Watch::default();
    let mut refusals: BTreeMap<String, usize> = BTreeMap::new();

    let mut first: BTreeMap<&str, String> = BTreeMap::new();
    for project in PROJECTS {
        let nodes: Vec<Value> = (0..8)
            .map(|number| {
                let instruction = if project == "gamma" && number == 0 {
                    CONTEXT_HEAVY
                } else {
                    "Change the fixture."
                };
                let mut work = task(project, &format!("{project} work {number}"), instruction);
                let mut priority = 100 - number;
                if project == "beta" && number == 1 {
                    work["skills"] = json!([UNAPPROVED_SKILL]);
                    priority = 100;
                }
                json!({"id":format!("work-{number}"),"priority":priority,"task":work})
            })
            .collect();
        let plan = f
            .approved_plan(
                &format!("{project}-first"),
                PLAN_MAX_ACTIVE_ABOVE_THE_MACHINE,
                json!(nodes),
            )
            .await;
        first.insert(
            project,
            plan["runs"][0]["nodes"][0]["task_id"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    while f.application.tasks.list().await.unwrap().len() < MACHINE_SESSIONS {
        watch.pass(&f).await;
    }

    let running = f.application.tasks.list().await.unwrap();
    assert!(running.iter().all(|task| is_driven(task.state)));
    for (number, task) in running.iter().cycle().take(14).enumerate() {
        let request = format!("running-{number}");
        let reply = f
            .ceo_tool(
                "goblins_propose_follow_up",
                json!({"id":request,"task_id":task.id,"project_id":task.project_id,"instruction":"Also log the result."}),
            )
            .await;
        assert_eq!(reply["status"], "owner_review_required", "{reply}");
        assert_eq!(reply["routes"][0]["route"], "after_current_work", "{reply}");
        f.ceo_tool(
            "goblins_task_message_send",
            json!({"id":request,"task_id":task.id,"text":"Also log the result."}),
        )
        .await;
    }
    let is_ready = async |task_id: &String| {
        f.application.tasks.get(task_id).await.unwrap().state == TaskState::Ready
    };
    while !(is_ready(&first["alpha"]).await
        && is_ready(&first["beta"]).await
        && is_ready(&first["gamma"]).await)
    {
        watch.pass(&f).await;
    }

    for (index, project) in PROJECTS.into_iter().enumerate() {
        let elsewhere = &first[PROJECTS[(index + 1) % PROJECTS.len()]];
        let targets: [&String; 4] = match project {
            "gamma" => [&first[project], &first[project], elsewhere, elsewhere],
            _ => [&first[project], elsewhere, elsewhere, elsewhere],
        };
        let mut nodes: Vec<Value> = targets
            .into_iter()
            .enumerate()
            .map(|(number, task_id)| {
                json!({"id":format!("more-{number}"),"priority":500,"follows":task_id,
                    "task":{"project_id":project,"title":format!("More {project} work {number}"),"instruction":"Also cover the empty input."}})
            })
            .collect();
        let proposal = loop {
            let reply = f
                .ceo_tool(
                    "goblins_propose_graph",
                    json!({"id":format!("{project}-more-request"),"catalog_revision":f.ceo_tool("goblins_playbooks",json!({"id":format!("{project}-more-request")})).await["catalog_revision"],"reason":"These requests need a combined graph.","plan":{"id":format!("{project}-more"),"title":"More requested work","max_active":PLAN_MAX_ACTIVE_ABOVE_THE_MACHINE,"nodes":nodes}}),
                )
                .await;
            if reply["status"] == "owner_review_required" {
                break reply["proposal_id"].as_str().unwrap().to_owned();
            }
            assert_eq!(reply["status"], "not_routed", "{reply}");
            *refusals
                .entry(reply["reason"].as_str().unwrap().to_owned())
                .or_default() += 1;
            let node = nodes
                .iter_mut()
                .find(|node| node["id"] == reply["node_id"])
                .unwrap();
            let title = format!("{project} new session for {}", node["id"].as_str().unwrap());
            *node = json!({"id":node["id"],"priority":-100,"task":task(project, &title, "Extend the fixture.")});
        };
        f.ok(
            "POST",
            &format!("/v2/portfolio/proposals/{proposal}/approve"),
            json!({}),
        )
        .await;
    }
    let has_landed = async |task_id: &String| {
        let task = f.application.tasks.get(task_id).await.unwrap();
        task.state == TaskState::Ready && task.follow_ups.len() == 1
    };
    while !(has_landed(&first["alpha"]).await && has_landed(&first["beta"]).await) {
        watch.pass(&f).await;
    }

    assert_eq!(
        refusals,
        BTreeMap::from([
            ("context_nearly_full".to_owned(), 2),
            ("other_project".to_owned(), 8),
        ])
    );
    let messages = f.ceo_tool("goblins_task_messages", json!({})).await["messages"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(messages, 14);

    let tasks = f.application.tasks.list().await.unwrap();
    let launches = f.launches.take();
    let continued: Vec<&Launch> = launches
        .iter()
        .filter(|launch| launch.turn_id.starts_with("follow-up-"))
        .collect();
    assert_eq!(continued.len(), 2);
    for launch in continued {
        let opening = launches
            .iter()
            .find(|earlier| {
                earlier.conversation == launch.conversation && earlier.turn_id == "turn-1"
            })
            .unwrap();
        assert_eq!(opening.resumed, None);
        assert_eq!(launch.resumed.as_ref(), Some(&opening.session));
        assert_eq!(launch.session, opening.session);
    }
    for task in &tasks {
        let implementing: Vec<_> = task
            .steps
            .iter()
            .filter(|step| step.kind == TaskStepKind::Implement)
            .collect();
        assert_eq!(
            implementing.len(),
            usize::from(task.steps.len() > 1) + task.follow_ups.len()
        );
        assert!(
            implementing
                .iter()
                .all(|step| step.chat_id == implementing[0].chat_id)
        );
    }
    assert_eq!(
        tasks
            .iter()
            .map(|task| task.follow_ups.len())
            .sum::<usize>(),
        2
    );
    let gamma = f.application.tasks.get(&first["gamma"]).await.unwrap();
    assert!(gamma.follow_ups.is_empty());

    let terminals = f.terminals();
    let sessions = f.service.list().await.unwrap();
    let launched: BTreeSet<&str> = terminals
        .iter()
        .map(|terminal| terminal["labels"]["goblins.session"].as_str().unwrap())
        .collect();
    assert_eq!(terminals.len(), launched.len());
    assert_eq!(
        terminals.len(),
        sessions
            .iter()
            .filter(|session| session.address.is_some())
            .count()
    );
    let plans = f.application.portfolio_queue.list().await.unwrap();
    let nodes: Vec<_> = plans
        .iter()
        .flat_map(|plan| &plan.runs)
        .flat_map(|run| &run.nodes)
        .collect();
    assert_eq!(messages + nodes.len(), 50);
    assert_eq!(
        nodes
            .iter()
            .map(|node| &node.task_id)
            .collect::<BTreeSet<_>>()
            .len(),
        nodes.len()
    );
    let created: BTreeSet<&String> = tasks.iter().map(|task| &task.id).collect();
    let applied: BTreeSet<&String> = tasks.iter().flat_map(|task| &task.follow_ups).collect();
    let mut waiting = 0;
    let mut refused = 0;
    for node in &nodes {
        match node.phase {
            Phase::Pending => {
                assert!(node.reason.is_some(), "{} waits silently", node.id);
                waiting += 1;
            }
            Phase::Uncertain => {
                assert!(
                    node.reason
                        .as_deref()
                        .is_some_and(|reason| reason.contains("unknown owner-approved skill")),
                    "{}: {:?}",
                    node.id,
                    node.reason
                );
                refused += 1;
            }
            Phase::Dispatching | Phase::Linked => {
                let work = match &node.follows {
                    Some(_) => &applied,
                    None => &created,
                };
                assert!(
                    work.contains(&node.task_id),
                    "{} is claimed without its work",
                    node.id
                );
            }
            phase => panic!("node {} is {phase:?}: {:?}", node.id, node.reason),
        }
    }
    assert_eq!(refused, 1);
    assert_eq!(nodes.len() - waiting - refused, tasks.len() + applied.len());

    for plan in plans.iter().filter(|plan| plan.finished_at_ms.is_none()) {
        f.ok(
            "POST",
            &format!("/v2/portfolio/plans/{}/stop", plan.id),
            json!({}),
        )
        .await;
    }
    while !(f.is_settled().await && f.live_terminals() == 0) {
        watch.pass(&f).await;
    }
    let stopped = f
        .application
        .portfolio_queue
        .list()
        .await
        .unwrap()
        .iter()
        .flat_map(|plan| &plan.runs)
        .flat_map(|run| &run.nodes)
        .filter(|node| node.phase == Phase::Stopped)
        .count();
    let finished = f.application.tasks.list().await.unwrap();
    let launches: Vec<Launch> = launches.into_iter().chain(f.launches.take()).collect();

    let wakes: Vec<&str> = launches
        .iter()
        .filter(|launch| launch.turn_id.starts_with(WAKE_ID_PREFIX))
        .map(|launch| launch.text.as_str())
        .collect();
    let approvals = wakes[0]
        .lines()
        .filter(|line| line.starts_with("- The owner approved your proposal"))
        .count();
    assert_eq!(approvals, 3, "{}", wakes[0]);
    let reported: usize = wakes.iter().map(|wake| reported_changes(wake)).sum();
    for task in &finished {
        assert_eq!(task.state, TaskState::Ready, "{}", task.id);
        let ready_line = format!("  - Task {} ", task.id);
        let reports: Vec<usize> = wakes
            .iter()
            .map(|wake| {
                wake.lines()
                    .filter(|line| line.starts_with(&ready_line) && line.contains(" is ready"))
                    .count()
            })
            .filter(|count| *count > 0)
            .collect();
        assert!(reports.iter().all(|count| *count == 1), "{}", task.id);
        assert!(
            (1..=1 + task.follow_ups.len()).contains(&reports.len()),
            "{} was reported ready in {} wakes",
            task.id,
            reports.len()
        );
    }
    let stalls_reported: usize = wakes.iter().map(|wake| stalls_reported(wake)).sum();
    assert_eq!(stalls_reported, stopped + refused);

    println!(
        "{} passes, {} tasks, {} sessions, {} wakes reporting {reported} changes, {waiting} nodes still waiting, waits seen: {} session, {} task, {} node",
        watch.passes,
        tasks.len(),
        sessions.len(),
        wakes.len(),
        watch.session_waits,
        watch.task_waits,
        watch.node_waits
    );
    assert!(reported > wakes.len());
    assert_eq!(watch.peak_running, MACHINE_SESSIONS);
    assert!(
        waiting > 0,
        "the requested work never exceeded what could run"
    );
    assert!(watch.session_waits > 0 && watch.task_waits > 0 && watch.node_waits > 0);
}

#[tokio::test]
async fn an_approved_step_claimed_just_before_a_stop_still_runs() {
    let _serial = SERIAL.lock().await;
    let f = Fixture::new(MACHINE_SESSIONS as u32).await;
    f.approved_plan(
        "approved",
        1,
        json!([{"id":"work","task":task("alpha", "Approved work", "Change the fixture.")}]),
    )
    .await;
    let claimed_before_the_stop = f
        .application
        .portfolio_queue
        .advance(f.application.tasks.observer().unwrap())
        .await
        .unwrap()
        .unwrap();

    f.settle(|_| true).await;

    let task = f
        .application
        .tasks
        .get(&claimed_before_the_stop.task_id)
        .await
        .unwrap();
    assert_eq!(task.state, TaskState::Ready);
    let plan = &f.application.portfolio_queue.list().await.unwrap()[0];
    assert_eq!(plan.runs[0].nodes[0].phase, Phase::Linked);
    let launches = f.launches.take();
    assert!(
        launches
            .iter()
            .filter(|launch| launch.turn_id.starts_with(WAKE_ID_PREFIX))
            .all(|launch| !launch.text.contains("was not started"))
    );
}
