#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{
    controller::write_json,
    resources::ResourcePolicy,
    session::SessionService,
    tasks::{TaskState, TaskStepKind, TaskStepRecord},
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
};
use tempfile::TempDir;
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:32126";
const OWNER_TOKEN: &str = "test-instance-token";
const FORM_LINES: usize = 40;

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
        result={'generation':1,'version':'0.1.23','core':{'id':'overlap-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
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
            .prefix("goblins-overlap-peer-")
            .tempdir()
            .unwrap();
        let executable = directory.path().join("hc-fixture");
        fs::write(&executable, PEER).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();
        directory
    });
    directory.path().join("hc-fixture")
}

fn small_resources() -> Value {
    json!({"memory_bytes":1024*1024,"cpu_slots":1,"disk_bytes":0,"max_processes":8,"enforcement":"admission_only"})
}

fn form() -> String {
    (1..=FORM_LINES)
        .map(|line| format!("form line {line}\n"))
        .collect()
}

fn git(cwd: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn change_lines(file: &Path, first: usize, last: usize, side: &str) {
    let text = fs::read_to_string(file).unwrap();
    let changed: String = text
        .lines()
        .enumerate()
        .map(|(index, line)| {
            if (first..=last).contains(&(index + 1)) {
                format!("{side} {line}\n")
            } else {
                format!("{line}\n")
            }
        })
        .collect();
    fs::write(file, changed).unwrap();
}

struct Fixture {
    root: TempDir,
    service: Arc<SessionService>,
    application: Arc<Application>,
    app: Router,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("runtime.json"), br#"{"terminals":[]}"#).unwrap();
        let project = root.path().join("project");
        fs::create_dir_all(project.join("src")).unwrap();
        fs::write(project.join("src/form.rs"), form()).unwrap();
        git(&project, &["init", "-q"]);
        git(&project, &["config", "user.name", "Fixture"]);
        git(&project, &["config", "user.email", "fixture@example.invalid"]);
        git(&project, &["add", "-A"]);
        git(&project, &["commit", "-q", "-m", "base"]);
        let fixture = Self::open(root).await;
        fixture
            .ok(
                "POST",
                "/v2/projects",
                json!({"id":"project","name":"Project","cwd":project}),
            )
            .await;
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
    }

    async fn open(root: TempDir) -> Self {
        let service = SessionService::open(
            &root.path().join("state"),
            &peer_executable(),
            "goblins-overlap-test",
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
        Self {
            root,
            service,
            application,
            app: router(control),
        }
    }

    async fn tick(&self) {
        self.service.tick().await.unwrap();
        self.application.tick().await.unwrap();
    }

    fn exit_terminal(&self, address: &str) {
        let path = self.root.path().join("runtime.json");
        let mut runtime: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let terminal = runtime["terminals"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|terminal| terminal["address"] == address)
            .unwrap();
        terminal["state"] = json!("finished");
        terminal["exit_code"] = json!(0);
        terminal["pid"] = Value::Null;
        terminal["reason"] = json!("exit");
        fs::write(path, runtime.to_string()).unwrap();
    }

    async fn launched_turn(&self, chat_id: &str, turn_id: &str) -> (PathBuf, String) {
        for _ in 0..20 {
            self.tick().await;
            let chat = self.application.chats.status(chat_id).await.unwrap();
            let turn = chat.turns.iter().find(|turn| turn.id == turn_id).unwrap();
            if let Ok(session) = self.service.status(&turn.session_id).await
                && let Some(address) = session.address
            {
                let directory = fs::read_dir(self.root.path().join("state/chats"))
                    .unwrap()
                    .map(|chat| {
                        chat.unwrap()
                            .path()
                            .join(turn.session_id.strip_prefix("chat-").unwrap())
                    })
                    .find(|turn| turn.is_dir())
                    .unwrap();
                return (directory, address);
            }
        }
        panic!("the turn never reached a fixture terminal");
    }

    async fn settle_turn(&self, chat_id: &str, turn_id: &str, message: &str, reported: &[&str]) {
        let (directory, address) = self.launched_turn(chat_id, turn_id).await;
        if !reported.is_empty() {
            write_json(
                &directory.join("edits.json"),
                &json!({"turn_id":turn_id,"paths":reported,"is_truncated":false}),
            )
            .unwrap();
        }
        write_json(
            &directory.join("result.json"),
            &json!({"version":1,"turn_id":turn_id,"state":"completed","provider_session_id":format!("provider-{chat_id}"),"exit_code":0,"error":null}),
        )
        .unwrap();
        let journal = directory.join("events.jsonl");
        let event = json!({"seq":1,"turn_id":turn_id,"kind":"message","text":message,"data":{},"created_at_ms":0});
        fs::write(&journal, format!("{event}\n")).unwrap();
        fs::set_permissions(journal, fs::Permissions::from_mode(0o600)).unwrap();
        self.exit_terminal(&address);
    }

    async fn stage(&self, task_id: &str, kind: TaskStepKind) -> TaskStepRecord {
        for _ in 0..20 {
            self.tick().await;
            if let Ok(task) = self.application.tasks.get(task_id).await {
                assert!(
                    !matches!(task.state, TaskState::NeedsAttention | TaskState::Uncertain),
                    "{:?}: {:?}",
                    task.state,
                    task.last_error
                );
                if let Some(step) = task.steps.last()
                    && step.kind == kind
                {
                    return step.clone();
                }
            }
        }
        panic!("the task never reached its {kind:?} stage");
    }

    async fn settle_stage(&self, task_id: &str, kind: TaskStepKind, reported: &[&str]) {
        let step = self.stage(task_id, kind).await;
        self.settle_turn(
            step.chat_id.as_deref().unwrap(),
            step.turn_id.as_deref().unwrap(),
            "Done.",
            reported,
        )
        .await;
    }

    async fn worktree(&self, task_id: &str) -> PathBuf {
        self.application
            .tasks
            .get(task_id)
            .await
            .unwrap()
            .worktree
            .unwrap()
            .path
    }

    async fn create_task(&self, id: &str, touches: &[&str]) {
        let agent = json!({"selection":{"mode":"explicit","profile_id":"fixture"},"resources":small_resources()});
        self.ok(
            "POST",
            "/v2/tasks",
            json!({"id":id,"project_id":"project","title":format!("Quest {id}"),"instruction":"Change the form.",
                "worker":agent,"reviewer":agent,"gate":{"argv":["/bin/true"],"resources":small_resources()},
                "touches":touches}),
        )
        .await;
    }

    async fn implement(&self, task_id: &str, change: impl FnOnce(&Path), reported: &[&str]) {
        self.settle_stage(task_id, TaskStepKind::Plan, &[]).await;
        self.stage(task_id, TaskStepKind::Implement).await;
        change(&self.worktree(task_id).await);
        self.settle_stage(task_id, TaskStepKind::Implement, reported)
            .await;
        self.stage(task_id, TaskStepKind::Verify).await;
    }

    async fn plan_nodes(&self, plan_id: &str) -> Vec<Value> {
        self.call("GET", "/v2/portfolio/plans", None).await.1["plans"]
            .as_array()
            .unwrap()
            .iter()
            .find(|plan| plan["id"] == plan_id)
            .unwrap()["runs"][0]["nodes"]
            .as_array()
            .unwrap()
            .clone()
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", HOST)
            .header("Origin", format!("http://{HOST}"))
            .header("Content-Type", "application/json")
            .header("X-Goblins-Token", OWNER_TOKEN)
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

    async fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, value) = self.call(method, path, Some(body)).await;
        assert!(status.is_success(), "{method} {path}: {status}: {value}");
        value
    }
}

#[tokio::test]
async fn a_stage_boundary_records_the_base_lines_a_goblin_changed_and_what_its_agent_reported() {
    let f = Fixture::new().await;
    f.create_task("quest-a", &["src"]).await;

    f.implement(
        "quest-a",
        |worktree| {
            change_lines(&worktree.join("src/form.rs"), 10, 12, "edited");
            fs::write(worktree.join("src/new.rs"), "fn new() {}\n").unwrap();
        },
        &["src/form.rs", "src/elsewhere.rs", "../escape.rs"],
    )
    .await;
    let (status, edits) = f.call("GET", "/v2/tasks/quest-a/edits", None).await;
    let implementing = f.application.tasks.get("quest-a").await.unwrap().steps[1]
        .chat_id
        .clone()
        .unwrap();

    assert_eq!(status, StatusCode::OK, "{edits}");
    assert_eq!(
        edits["files"],
        json!([
            {"path":"src/form.rs","whole_file":false,"lines":[{"first_line":10,"line_count":3}]},
            {"path":"src/new.rs","whole_file":true,"lines":[]}
        ])
    );
    assert_eq!(edits["observed_by_chat_id"], implementing.as_str());
    assert_eq!(edits["is_incomplete"], false);
    let mut reported: Vec<(String, String)> = edits["reported"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            (
                file["path"].as_str().unwrap().to_owned(),
                file["chat_id"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    reported.sort();
    assert_eq!(
        reported,
        [
            ("src/elsewhere.rs".to_owned(), implementing.clone()),
            ("src/form.rs".to_owned(), implementing)
        ]
    );
    let (missing, _) = f.call("GET", "/v2/tasks/no-such-quest/edits", None).await;
    assert_ne!(missing, StatusCode::OK);
}

fn node(id: &str, touches: &[&str], assignment: Value) -> Value {
    let agent = json!({"selection":{"mode":"explicit","profile_id":"fixture"},"resources":small_resources()});
    json!({"id":id,"assignment":assignment,"task":{"project_id":"project","title":format!("Node {id}"),
        "instruction":"Change the project.","worker":agent,"reviewer":agent,
        "gate":{"argv":["/bin/true"],"resources":small_resources()},"touches":touches}})
}

fn by_id<'a>(nodes: &'a [Value], id: &str) -> &'a Value {
    nodes.iter().find(|node| node["id"] == id).unwrap()
}

#[tokio::test]
async fn work_whose_claims_meet_a_running_quest_waits_and_names_it_while_separate_work_starts() {
    let f = Fixture::new().await;
    f.create_task("quest-a", &["src/auth"]).await;
    f.implement(
        "quest-a",
        |worktree| {
            fs::create_dir_all(worktree.join("docs")).unwrap();
            fs::write(worktree.join("docs/guide.md"), "Guide.\n").unwrap();
        },
        &[],
    )
    .await;
    let new = |reason: &str| json!({"choice":"new","reason":reason});
    let nodes = json!([
        node("claims-src", &["src"], new("A new form needs its own session.")),
        node("claims-docs", &["docs"], new("The guide is separate work.")),
        node("queued", &["lib"], json!({"choice":"queue","behind":"quest-a","reason":"It builds on the sign-in work."})),
        node("separate", &["tests"], new("Tests are separate work.")),
    ]);

    f.ok(
        "POST",
        "/v2/portfolio/plans",
        json!({"id":"more","title":"More work","max_active":8,"nodes":nodes}),
    )
    .await;
    for _ in 0..4 {
        f.tick().await;
    }
    let nodes = f.plan_nodes("more").await;

    let claims_src = by_id(&nodes, "claims-src");
    assert_eq!(claims_src["phase"], "pending");
    assert_eq!(claims_src["waits_for"], "quest-a");
    assert_eq!(
        claims_src["reason"],
        "waiting for quest quest-a \"Quest quest-a\": it claims \"src/auth\", which overlaps this work's claim \"src\""
    );
    assert_eq!(
        claims_src["assignment"],
        json!({"choice":"new","reason":"A new form needs its own session."})
    );
    let claims_docs = by_id(&nodes, "claims-docs");
    assert_eq!(claims_docs["waits_for"], "quest-a");
    assert_eq!(
        claims_docs["reason"],
        "waiting for quest quest-a \"Quest quest-a\": it has changed \"docs/guide.md\", inside this work's claim \"docs\""
    );
    let queued = by_id(&nodes, "queued");
    assert_eq!(queued["waits_for"], "quest-a");
    assert_eq!(
        queued["reason"],
        "queued behind quest quest-a as the CEO chose, until that quest leaves its running stages"
    );
    let separate = by_id(&nodes, "separate");
    assert_eq!(separate["phase"], "linked", "{separate}");
    assert!(separate.get("waits_for").is_none());
}

#[tokio::test]
async fn a_plan_refuses_an_assignment_or_a_claim_of_the_wrong_shape() {
    let f = Fixture::new().await;
    let cases = [
        node("join", &["src"], json!({"choice":"join","behind":"quest-a","reason":"Same form."})),
        node("queue", &["src"], json!({"choice":"queue","reason":"After the form."})),
        node("new", &["src"], json!({"choice":"new","behind":"quest-a","reason":"Own session."})),
        node("blank", &["src"], json!({"choice":"new","reason":"  "})),
        node("multiline", &["src"], json!({"choice":"new","reason":"one\ntwo"})),
        node("escape", &["../outside"], json!({"choice":"new","reason":"Outside."})),
        node("wildcard", &["src/*"], json!({"choice":"new","reason":"Everything."})),
        node("unknown", &["src"], json!({"choice":"merge","reason":"Merge it."})),
    ];

    for case in cases {
        let (status, reply) = f
            .call(
                "POST",
                "/v2/portfolio/plans",
                Some(json!({"id":format!("plan-{}", case["id"].as_str().unwrap()),"title":"Work","max_active":1,"nodes":[case]})),
            )
            .await;

        assert!(status.is_client_error(), "{status}: {reply}");
    }
    let (_, plans) = f.call("GET", "/v2/portfolio/plans", None).await;
    assert_eq!(plans["plans"], json!([]));
}
