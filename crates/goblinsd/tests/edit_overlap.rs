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
    ffi::OsStr,
    fs,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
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
        support::write_executable(&executable, PEER, "500");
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
        git(
            &project,
            &["config", "user.email", "fixture@example.invalid"],
        );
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
        let profile = json!({"id":"fixture","label":"Fixture","enabled":true,"vendor":"custom","protocol":"acp","executable":"/bin/echo",
            "arguments":[{"kind":"literal","value":"--acp"}],"capabilities":["structured_chat","streaming","resume","coding","review","mcp_tools"]});
        let review_profile = json!({"id":"fixture-review","label":"Fixture review","enabled":true,"vendor":"custom","protocol":"acp","executable":"/bin/cat",
            "arguments":[{"kind":"literal","value":"--acp"}],"capabilities":["structured_chat","streaming","resume","review","mcp_tools"]});
        fixture
            .ok(
                "POST",
                "/v2/catalog",
                json!({"expected_revision":catalog["revision"],"document":{"harnesses":[profile,review_profile]}}),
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
                cpu_slot_budget: Some(8),
                max_concurrent_jobs: 8,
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
        self.application
            .tasks
            .finish_context_builds()
            .await
            .unwrap();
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

    async fn fail_turn(&self, chat_id: &str, turn_id: &str) {
        let (directory, address) = self.launched_turn(chat_id, turn_id).await;
        write_json(
            &directory.join("result.json"),
            &json!({"version":1,"turn_id":turn_id,"state":"failed","provider_session_id":format!("provider-{chat_id}"),"exit_code":1,"error":"the fixture failed this turn"}),
        )
        .unwrap();
        self.exit_terminal(&address);
    }

    async fn task_state(&self, task_id: &str) -> TaskState {
        self.application.tasks.get(task_id).await.unwrap().state
    }

    async fn tick_until(&self, task_id: &str, state: TaskState) {
        for _ in 0..20 {
            self.tick().await;
            if self.task_state(task_id).await == state {
                return;
            }
        }
        panic!("{task_id} never reached {state:?}");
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
        let reviewer = json!({"selection":{"mode":"explicit","profile_id":"fixture-review"},"resources":small_resources()});
        self.ok(
            "POST",
            "/v2/tasks",
            json!({"id":id,"project_id":"project","title":format!("Quest {id}"),"instruction":"Change the form.",
                "worker":agent,"reviewer":reviewer,"gate":{"argv":["/bin/true"],"resources":small_resources()},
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

    async fn restart(self) -> Self {
        let Self {
            root,
            service,
            application,
            app,
        } = self;
        drop((app, application, service));
        Self::open(root).await
    }

    async fn tick_stopping_before_the_wake(&self) {
        self.service.tick().await.unwrap();
        self.application.chats.tick().await.unwrap();
        self.application.gates.tick().await.unwrap();
        self.application.tasks.tick().await.unwrap();
        self.application
            .tasks
            .finish_context_builds()
            .await
            .unwrap();
    }

    async fn start_ceo(&self) {
        self.ok(
            "POST",
            "/v2/chats",
            json!({"id":"ceo","project_id":"project","selection":{"mode":"explicit","profile_id":"fixture"},"resources":small_resources()}),
        )
        .await;
        let binding = json!({"project_id":"project","chat_id":"ceo"});
        self.ok("POST", "/v2/portfolio/ceo", binding.clone()).await;
        self.ok("POST", "/v2/portfolio/ceo/start", binding).await;
        self.settle_turn("ceo", "ceo-startup-v1", "Supervising.", &[])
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

    async fn settle_wakes_in_progress(&self) {
        self.tick().await;
        let chat = self.application.chats.status("ceo").await.unwrap();
        for turn in chat.turns {
            if turn.id.starts_with(WAKE_ID_PREFIX) && !turn.state.is_terminal() {
                self.settle_turn("ceo", &turn.id, "Noted.", &[]).await;
            }
        }
        self.tick().await;
    }

    async fn tool(&self, chat_id: &str, name: &str, arguments: Value) -> (StatusCode, Value) {
        let descriptor: Value = serde_json::from_slice(
            &fs::read(
                self.root
                    .path()
                    .join("state/bridges")
                    .join(chat_id)
                    .join("bridge.json"),
            )
            .unwrap(),
        )
        .unwrap();
        self.send(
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
        .await
    }

    async fn pass_gate(&self, task_id: &str) {
        let step = self.stage(task_id, TaskStepKind::Verify).await;
        let project = self
            .application
            .tasks
            .get(task_id)
            .await
            .unwrap()
            .worktree_project_id;
        for _ in 0..20 {
            self.tick().await;
            if let Ok(gate) = self
                .application
                .gates
                .get(&project, step.gate_id.as_deref().unwrap())
                .await
                && let Ok(session) = self.service.status(&gate.session_id).await
                && let Some(address) = session.address
            {
                self.exit_terminal(&address);
                return;
            }
        }
        panic!("the gate never reached a fixture terminal");
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send(method, path, body, ("X-Goblins-Token", OWNER_TOKEN.into()))
            .await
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
    let reviewer = json!({"selection":{"mode":"explicit","profile_id":"fixture-review"},"resources":small_resources()});
    json!({"id":id,"assignment":assignment,"task":{"project_id":"project","title":format!("Node {id}"),
        "instruction":"Change the project.","worker":agent,"reviewer":reviewer,
        "gate":{"argv":["/bin/true"],"resources":small_resources()},"touches":touches}})
}

fn by_id<'a>(nodes: &'a [Value], id: &str) -> &'a Value {
    nodes.iter().find(|node| node["id"] == id).unwrap()
}

#[tokio::test]
async fn work_whose_claims_meet_a_running_quest_waits_and_names_it_while_separate_work_starts() {
    let f = Fixture::new().await;
    f.create_task("quest-a", &["src/forms"]).await;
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
        node(
            "claims-src",
            &["src"],
            new("A new form needs its own session.")
        ),
        node("claims-docs", &["docs"], new("The guide is separate work.")),
        node(
            "queued",
            &["lib"],
            json!({"choice":"queue","behind":"quest-a","reason":"It builds on the sign-in work."})
        ),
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
        "waiting for quest quest-a \"Quest quest-a\": it claims \"src/forms\", which overlaps this work's claim \"src\""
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
        node(
            "join",
            &["src"],
            json!({"choice":"join","behind":"quest-a","reason":"Same form."}),
        ),
        node(
            "queue",
            &["src"],
            json!({"choice":"queue","reason":"After the form."}),
        ),
        node(
            "new",
            &["src"],
            json!({"choice":"new","behind":"quest-a","reason":"Own session."}),
        ),
        node("blank", &["src"], json!({"choice":"new","reason":"  "})),
        node(
            "multiline",
            &["src"],
            json!({"choice":"new","reason":"one\ntwo"}),
        ),
        node(
            "escape",
            &["../outside"],
            json!({"choice":"new","reason":"Outside."}),
        ),
        node(
            "wildcard",
            &["src/*"],
            json!({"choice":"new","reason":"Everything."}),
        ),
        node(
            "unknown",
            &["src"],
            json!({"choice":"merge","reason":"Merge it."}),
        ),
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

const APPROVED_REVIEW: &str =
    r#"{"verdict":"approved","summary":"The change satisfies the requested scope.","findings":[]}"#;
const OVERLAP_WAKE: &str = "changed overlapping lines of \"src/form.rs\"";

async fn held(f: &Fixture, task_id: &str) -> Option<String> {
    f.application
        .tasks
        .get(task_id)
        .await
        .unwrap()
        .waiting_reason
        .filter(|reason| reason.starts_with("held before its next step"))
}

async fn last_step_is_pending(f: &Fixture, task_id: &str) -> bool {
    f.application
        .tasks
        .get(task_id)
        .await
        .unwrap()
        .steps
        .last()
        .is_some_and(|step| step.state == goblins_core::tasks::TaskStepState::Pending)
}

async fn two_quests_through_implementing(
    f: &Fixture,
    quest_a_lines: (usize, usize),
    quest_b_lines: (usize, usize),
    quest_a_reports: &[&str],
) {
    f.create_task("quest-a", &[]).await;
    f.create_task("quest-b", &[]).await;
    for quest in ["quest-a", "quest-b"] {
        f.settle_stage(quest, TaskStepKind::Plan, &[]).await;
        f.stage(quest, TaskStepKind::Implement).await;
    }
    let form_a = f.worktree("quest-a").await.join("src/form.rs");
    change_lines(&form_a, quest_a_lines.0, quest_a_lines.1, "a");
    let form_b = f.worktree("quest-b").await.join("src/form.rs");
    change_lines(&form_b, quest_b_lines.0, quest_b_lines.1, "b");
    f.settle_stage("quest-a", TaskStepKind::Implement, quest_a_reports)
        .await;
    f.stage("quest-a", TaskStepKind::Verify).await;
    f.settle_stage("quest-b", TaskStepKind::Implement, &[])
        .await;
}

#[tokio::test]
async fn running_goblins_that_change_nearby_lines_hold_and_wake_the_ceo_once_across_a_stop() {
    let f = Fixture::new().await;
    f.start_ceo().await;
    two_quests_through_implementing(&f, (10, 12), (15, 16), &[]).await;

    f.tick_stopping_before_the_wake().await;
    f.tick_stopping_before_the_wake().await;
    let held_before_the_stop = held(&f, "quest-b").await;
    let wakes_before_the_stop = f.wakes().await;
    let f = f.restart().await;
    for _ in 0..3 {
        f.tick().await;
    }
    let f = f.restart().await;
    for _ in 0..3 {
        f.tick().await;
    }

    assert!(
        held_before_the_stop
            .as_deref()
            .is_some_and(|reason| reason.contains("quest quest-a \"Quest quest-a\"")),
        "{held_before_the_stop:?}"
    );
    assert!(
        wakes_before_the_stop
            .iter()
            .all(|wake| !wake.contains(OVERLAP_WAKE))
    );
    let wakes = f.wakes().await;
    let overlap_wakes: Vec<&String> = wakes
        .iter()
        .filter(|wake| wake.contains(OVERLAP_WAKE))
        .collect();
    assert_eq!(overlap_wakes.len(), 1, "{wakes:#?}");
    assert!(overlap_wakes[0].contains("quest quest-a \"Quest quest-a\" changed lines 10 to 12"));
    assert!(overlap_wakes[0].contains("quest quest-b \"Quest quest-b\" changed lines 15 to 16"));
    assert!(overlap_wakes[0].contains("goblins_overlap_decide"));
    assert!(last_step_is_pending(&f, "quest-b").await);
    let (_, edits) = f.call("GET", "/v2/tasks/quest-b/edits", None).await;
    let overlap = edits["overlaps"][0].clone();
    assert_eq!(overlap["path"], "src/form.rs");
    assert_eq!(overlap["margin_lines"], 3);
    assert_eq!(
        overlap["quests"],
        json!([
            {"task_id":"quest-a","whole_file":false,"lines":[{"first_line":10,"line_count":3}]},
            {"task_id":"quest-b","whole_file":false,"lines":[{"first_line":15,"line_count":2}]}
        ])
    );
    assert_eq!(overlap["decision"], Value::Null);

    f.pass_gate("quest-a").await;
    f.stage("quest-a", TaskStepKind::Review).await;
    for _ in 0..2 {
        f.tick().await;
    }
    assert!(held(&f, "quest-a").await.is_some());
    assert!(last_step_is_pending(&f, "quest-a").await);
    let id = overlap["id"].as_i64().unwrap();
    let decision = json!({"overlap_id":id,"continues":"quest-a","reason":"Quest A owns the form."});
    let (status, decided) = f
        .tool("ceo", "goblins_overlap_decide", decision.clone())
        .await;
    let (_, repeated) = f
        .tool("ceo", "goblins_overlap_decide", decision.clone())
        .await;
    let (ceo_changing_its_mind, _) = f
        .tool(
            "ceo",
            "goblins_overlap_decide",
            json!({"overlap_id":id,"continues":"quest-b","reason":"B after all."}),
        )
        .await;
    let (stranger, _) = f
        .tool(
            "ceo",
            "goblins_overlap_decide",
            json!({"overlap_id":id,"continues":"quest-c","reason":"Neither."}),
        )
        .await;
    for _ in 0..2 {
        f.tick().await;
    }
    let held_behind_the_ceos_choice = held(&f, "quest-b").await;
    let owners_choice =
        json!({"continues":"quest-a","reason":"The owner agrees that A owns the form."});
    let decide_as_owner = format!("/v2/portfolio/overlaps/{id}/decide");
    let (overruled, by_owner) = f
        .call("POST", &decide_as_owner, Some(owners_choice.clone()))
        .await;
    let (_, owner_repeating) = f.call("POST", &decide_as_owner, Some(owners_choice)).await;
    let (owner_changing_his_mind, _) = f
        .call(
            "POST",
            &decide_as_owner,
            Some(json!({"continues":"quest-b","reason":"B after all."})),
        )
        .await;
    let (ceo_after_the_owner, _) = f
        .tool(
            "ceo",
            "goblins_overlap_decide",
            json!({"overlap_id":id,"continues":"quest-b","reason":"B after all."}),
        )
        .await;
    let (_, ceo_repeating_after_the_owner) =
        f.tool("ceo", "goblins_overlap_decide", decision).await;

    assert_eq!(status, StatusCode::OK, "{decided}");
    assert_eq!(decided["decision"]["continues"], "quest-a");
    assert_eq!(decided["decision"]["decided_by"], "ceo");
    assert_eq!(repeated, decided);
    assert_eq!(ceo_changing_its_mind, StatusCode::BAD_REQUEST);
    assert_eq!(stranger, StatusCode::BAD_REQUEST);
    assert!(
        held_behind_the_ceos_choice
            .is_some_and(|reason| reason.contains("the CEO chose quest quest-a"))
    );
    assert_eq!(overruled, StatusCode::OK, "{by_owner}");
    let overlap_by_owner = &by_owner["overlap"];
    assert_eq!(overlap_by_owner["decision"]["decided_by"], "owner");
    assert_eq!(overlap_by_owner["decision"]["continues"], "quest-a");
    assert_eq!(overlap_by_owner["quests"], overlap["quests"]);
    assert_eq!(owner_repeating, by_owner);
    assert_eq!(owner_changing_his_mind, StatusCode::BAD_REQUEST);
    assert_eq!(ceo_after_the_owner, StatusCode::BAD_REQUEST);
    assert_eq!(
        ceo_repeating_after_the_owner["decision"]["decided_by"],
        "owner"
    );
    for _ in 0..2 {
        f.tick().await;
    }
    assert!(
        held(&f, "quest-b")
            .await
            .is_some_and(|reason| reason.contains("the owner chose quest quest-a"))
    );
    assert_eq!(held(&f, "quest-a").await, None);
    assert!(!last_step_is_pending(&f, "quest-a").await);
    let review = f.stage("quest-a", TaskStepKind::Review).await;
    f.settle_turn(
        review.chat_id.as_deref().unwrap(),
        review.turn_id.as_deref().unwrap(),
        APPROVED_REVIEW,
        &[],
    )
    .await;
    for _ in 0..3 {
        f.tick().await;
    }
    assert_eq!(
        f.application.tasks.get("quest-a").await.unwrap().state,
        TaskState::Ready
    );
    assert_eq!(held(&f, "quest-b").await, None);
    assert!(!last_step_is_pending(&f, "quest-b").await);
}

async fn overlap_between(f: &Fixture, first: &str, second: &str) -> Value {
    let (_, edits) = f
        .call("GET", &format!("/v2/tasks/{first}/edits"), None)
        .await;
    edits["overlaps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|overlap| {
            overlap["quests"]
                .as_array()
                .unwrap()
                .iter()
                .any(|quest| quest["task_id"] == second)
        })
        .unwrap_or_else(|| panic!("no overlap between {first} and {second}: {edits}"))
        .clone()
}

async fn ceo_chooses(
    f: &Fixture,
    first: &str,
    second: &str,
    continues: &str,
) -> (StatusCode, Value) {
    let id = overlap_between(f, first, second).await["id"].clone();
    f.tool(
        "ceo",
        "goblins_overlap_decide",
        json!({"overlap_id":id,"continues":continues,"reason":"One quest at a time."}),
    )
    .await
}

async fn quests_changing_the_same_lines(f: &Fixture, quests: &[&str]) {
    for quest in quests {
        f.create_task(quest, &[]).await;
    }
    for quest in quests {
        f.settle_stage(quest, TaskStepKind::Plan, &[]).await;
    }
    for quest in quests {
        f.stage(quest, TaskStepKind::Implement).await;
        change_lines(&f.worktree(quest).await.join("src/form.rs"), 10, 12, quest);
    }
    for quest in quests {
        f.settle_stage(quest, TaskStepKind::Implement, &[]).await;
        f.stage(quest, TaskStepKind::Verify).await;
    }
    for _ in 0..3 {
        f.tick().await;
    }
}

#[tokio::test]
async fn a_ring_through_a_quest_that_needs_attention_is_refused_and_writes_nothing() {
    let f = Fixture::new().await;
    f.start_ceo().await;
    quests_changing_the_same_lines(&f, &["quest-a", "quest-b", "quest-c"]).await;
    let (a_waits_on_b, _) = ceo_chooses(&f, "quest-a", "quest-b", "quest-b").await;
    let (c_waits_on_b, _) = ceo_chooses(&f, "quest-b", "quest-c", "quest-b").await;
    f.pass_gate("quest-b").await;
    let review = f.stage("quest-b", TaskStepKind::Review).await;
    f.fail_turn(
        review.chat_id.as_deref().unwrap(),
        review.turn_id.as_deref().unwrap(),
    )
    .await;
    f.tick_until("quest-b", TaskState::NeedsAttention).await;
    let b_and_c = overlap_between(&f, "quest-b", "quest-c").await;
    let (b_now_waits_on_c, _) = f
        .call(
            "POST",
            &format!("/v2/portfolio/overlaps/{}/decide", b_and_c["id"]),
            Some(json!({"continues":"quest-c","reason":"The owner wants C first."})),
        )
        .await;

    let (closing_the_ring, refused) = ceo_chooses(&f, "quest-a", "quest-c", "quest-a").await;
    let a_and_c_after_the_refusal = overlap_between(&f, "quest-a", "quest-c").await;
    let (no_ring, accepted) = ceo_chooses(&f, "quest-a", "quest-c", "quest-c").await;

    assert_eq!(a_waits_on_b, StatusCode::OK);
    assert_eq!(c_waits_on_b, StatusCode::OK);
    assert_eq!(f.task_state("quest-b").await, TaskState::NeedsAttention);
    assert_eq!(b_now_waits_on_c, StatusCode::OK);
    assert_eq!(closing_the_ring, StatusCode::BAD_REQUEST);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("quests quest-c, quest-a, quest-b each waiting on the next"),
        "{refused}"
    );
    assert_eq!(a_and_c_after_the_refusal["decision"], Value::Null);
    assert_eq!(no_ring, StatusCode::OK, "{accepted}");
    assert_eq!(accepted["decision"]["continues"], "quest-c");
}

#[tokio::test]
async fn a_choice_that_would_leave_quests_waiting_on_each_other_in_a_ring_is_refused_and_writes_nothing()
 {
    let f = Fixture::new().await;
    f.start_ceo().await;
    quests_changing_the_same_lines(&f, &["quest-a", "quest-b", "quest-c", "quest-d"]).await;

    let (b_waits_on_a, _) = ceo_chooses(&f, "quest-a", "quest-b", "quest-a").await;
    let (c_waits_on_b, _) = ceo_chooses(&f, "quest-b", "quest-c", "quest-b").await;
    let (three_in_a_ring, three_refused) = ceo_chooses(&f, "quest-a", "quest-c", "quest-c").await;
    let a_and_c_after_the_refusal = overlap_between(&f, "quest-a", "quest-c").await;
    let (d_waits_on_c, _) = ceo_chooses(&f, "quest-c", "quest-d", "quest-c").await;
    let (four_in_a_ring, four_refused) = ceo_chooses(&f, "quest-a", "quest-d", "quest-d").await;
    let a_and_d_after_the_refusal = overlap_between(&f, "quest-a", "quest-d").await;
    let (owner_closing_the_ring, _) = f
        .call(
            "POST",
            &format!(
                "/v2/portfolio/overlaps/{}/decide",
                a_and_c_after_the_refusal["id"]
            ),
            Some(json!({"continues":"quest-c","reason":"The owner tries it too."})),
        )
        .await;
    let (c_waits_on_a, _) = ceo_chooses(&f, "quest-a", "quest-c", "quest-a").await;

    assert_eq!(b_waits_on_a, StatusCode::OK);
    assert_eq!(c_waits_on_b, StatusCode::OK);
    assert_eq!(three_in_a_ring, StatusCode::BAD_REQUEST);
    assert!(
        three_refused["error"]
            .as_str()
            .unwrap()
            .contains("quests quest-a, quest-c, quest-b each waiting on the next"),
        "{three_refused}"
    );
    assert_eq!(a_and_c_after_the_refusal["decision"], Value::Null);
    assert_eq!(d_waits_on_c, StatusCode::OK);
    assert_eq!(four_in_a_ring, StatusCode::BAD_REQUEST);
    assert!(
        four_refused["error"]
            .as_str()
            .unwrap()
            .contains("quests quest-a, quest-d, quest-c, quest-b each waiting on the next"),
        "{four_refused}"
    );
    assert_eq!(a_and_d_after_the_refusal["decision"], Value::Null);
    assert_eq!(owner_closing_the_ring, StatusCode::BAD_REQUEST);
    assert_eq!(c_waits_on_a, StatusCode::OK);
}

#[tokio::test]
async fn lines_far_apart_in_one_file_or_an_unconfirmed_report_hold_no_one() {
    let f = Fixture::new().await;
    f.start_ceo().await;
    two_quests_through_implementing(&f, (1, 2), (30, 31), &["src/form.rs", "src/other.rs"]).await;
    for _ in 0..4 {
        f.tick().await;
    }

    assert_eq!(held(&f, "quest-a").await, None);
    assert_eq!(held(&f, "quest-b").await, None);
    assert!(!last_step_is_pending(&f, "quest-b").await);
    assert!(
        f.wakes()
            .await
            .iter()
            .all(|wake| !wake.contains("overlapping lines"))
    );
    let (_, edits_a) = f.call("GET", "/v2/tasks/quest-a/edits", None).await;
    let (_, edits_b) = f.call("GET", "/v2/tasks/quest-b/edits", None).await;
    assert_eq!(
        edits_a["files"],
        json!([{"path":"src/form.rs","whole_file":false,"lines":[{"first_line":1,"line_count":2}]}])
    );
    assert_eq!(
        edits_b["files"],
        json!([{"path":"src/form.rs","whole_file":false,"lines":[{"first_line":30,"line_count":2}]}])
    );
    assert_eq!(edits_a["reported"].as_array().unwrap().len(), 2);
    assert_eq!(edits_a["overlaps"], json!([]));
}

async fn first_prompt(f: &Fixture, chat_id: &str) -> String {
    for _ in 0..20 {
        if let Ok(chat) = f.application.chats.status(chat_id).await
            && let Some(turn) = chat.turns.first()
        {
            return turn.text.clone();
        }
        f.tick().await;
    }
    panic!("the stage never started its conversation");
}

fn quest_ids(reply: &Value) -> Vec<(String, String)> {
    reply["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|change| {
            (
                change["task_id"].as_str().unwrap().to_owned(),
                change["source"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

const INCOMPLETE_NAME: &str = "1 changed file name could not be recorded because it holds a quote";

#[tokio::test]
async fn a_new_session_is_told_which_open_quest_has_an_incomplete_record() {
    let f = Fixture::new().await;
    f.create_task("quest-a", &["src"]).await;
    f.implement(
        "quest-a",
        |worktree| {
            change_lines(&worktree.join("src/form.rs"), 10, 12, "a");
            write_raw(worktree, b"src/a\"b.rs");
        },
        &[],
    )
    .await;
    f.create_task("quest-b", &["src/form.rs"]).await;
    let plan_b = f.stage("quest-b", TaskStepKind::Plan).await;

    let prompt = first_prompt(&f, plan_b.chat_id.as_deref().unwrap()).await;

    let line = prompt
        .lines()
        .find(|line| line.starts_with("- Quest quest-a "))
        .unwrap_or_else(|| panic!("{prompt}"));
    assert!(
        line.contains(&format!(
            "pending changes in \"src/form.rs\" lines 10 to 12; its record of changed files is incomplete: {INCOMPLETE_NAME}"
        )),
        "{line}"
    );
    assert!(
        line.ends_with("those changes are checked when the quest lands, not here."),
        "{line}"
    );
    assert_eq!(prompt.matches("is incomplete").count(), 1);
}

#[tokio::test]
async fn the_next_overlap_wake_in_the_project_says_once_that_a_record_is_incomplete() {
    let f = Fixture::new().await;
    f.start_ceo().await;
    let quests = ["quest-a", "quest-b", "quest-c"];
    for quest in quests {
        f.create_task(quest, &[]).await;
    }
    for quest in quests {
        f.settle_stage(quest, TaskStepKind::Plan, &[]).await;
        f.stage(quest, TaskStepKind::Implement).await;
    }
    let worktree_a = f.worktree("quest-a").await;
    change_lines(&worktree_a.join("src/form.rs"), 10, 12, "a");
    write_raw(&worktree_a, b"src/a\"b.rs");
    let form_b = f.worktree("quest-b").await.join("src/form.rs");
    change_lines(&form_b, 15, 16, "b");
    let form_c = f.worktree("quest-c").await.join("src/form.rs");
    change_lines(&form_c, 18, 19, "c");
    f.settle_stage("quest-a", TaskStepKind::Implement, &[])
        .await;
    f.stage("quest-a", TaskStepKind::Verify).await;
    f.settle_stage("quest-b", TaskStepKind::Implement, &[])
        .await;
    for _ in 0..3 {
        f.settle_wakes_in_progress().await;
    }
    f.settle_stage("quest-c", TaskStepKind::Implement, &[])
        .await;
    for _ in 0..3 {
        f.settle_wakes_in_progress().await;
    }

    let wakes = f.wakes().await;
    let telling =
        |part: &str| -> Vec<&String> { wakes.iter().filter(|wake| wake.contains(part)).collect() };
    let incomplete =
        telling("The record of changed files of quest quest-a \"Quest quest-a\" is incomplete");
    assert_eq!(incomplete.len(), 1, "{wakes:#?}");
    assert!(incomplete[0].contains(INCOMPLETE_NAME));
    assert!(incomplete[0].contains("quest quest-b \"Quest quest-b\" changed lines 15 to 16"));
    let later = telling("quest quest-c \"Quest quest-c\" changed lines 18 to 19");
    assert_eq!(later.len(), 1, "{wakes:#?}");
    assert!(!later[0].contains("is incomplete"));
}

#[tokio::test]
async fn a_new_session_starts_with_the_open_quests_and_a_goblin_can_ask_who_changes_a_file() {
    let f = Fixture::new().await;
    f.start_ceo().await;
    f.create_task("quest-a", &["src"]).await;
    f.implement(
        "quest-a",
        |worktree| change_lines(&worktree.join("src/form.rs"), 10, 12, "a"),
        &["src/hint.rs"],
    )
    .await;
    f.create_task("quest-b", &["src/form.rs"]).await;
    f.create_task("quest-c", &["docs"]).await;
    let plan_b = f.stage("quest-b", TaskStepKind::Plan).await;
    let plan_c = f.stage("quest-c", TaskStepKind::Plan).await;
    let chat_b = plan_b.chat_id.clone().unwrap();
    let chat_c = plan_c.chat_id.clone().unwrap();

    let prompt_b = first_prompt(&f, &chat_b).await;
    let prompt_c = first_prompt(&f, &chat_c).await;
    let (directory, _) = f
        .launched_turn(&chat_b, plan_b.turn_id.as_deref().unwrap())
        .await;
    write_json(
        &directory.join("edits.json"),
        &json!({"turn_id":plan_b.turn_id,"paths":["src/form.rs"],"is_truncated":false}),
    )
    .unwrap();
    f.tick().await;
    let (_, by_ceo) = f
        .tool(
            "ceo",
            "goblins_pending_changes",
            json!({"path":"src/form.rs","project_id":"project"}),
        )
        .await;
    let (_, unconfirmed) = f
        .tool(
            "ceo",
            "goblins_pending_changes",
            json!({"path":"src/hint.rs","project_id":"project"}),
        )
        .await;
    let (_, by_goblin_b) = f
        .tool(
            &chat_b,
            "goblins_pending_changes",
            json!({"path":"src/form.rs"}),
        )
        .await;
    let (_, by_goblin_c) = f
        .tool(
            &chat_c,
            "goblins_pending_changes",
            json!({"path":"src/form.rs"}),
        )
        .await;
    let (elsewhere, _) = f
        .tool(
            &chat_c,
            "goblins_pending_changes",
            json!({"path":"src/form.rs","project_id":"other"}),
        )
        .await;
    let (outside, _) = f
        .tool(
            &chat_c,
            "goblins_pending_changes",
            json!({"path":"../form.rs"}),
        )
        .await;

    assert!(
        prompt_b.contains(
            "- Quest quest-a \"Quest quest-a\", verifying: pending changes in \"src/form.rs\" lines 10 to 12."
        ),
        "{prompt_b}"
    );
    assert!(prompt_b.contains("goblins_pending_changes"));
    assert!(
        prompt_c.contains(
            "- Quest quest-a \"Quest quest-a\", verifying: no recorded changes in the files this session claims."
        ),
        "{prompt_c}"
    );
    assert!(!prompt_c.contains("src/form.rs"));
    let observed = &by_ceo["changes"][1];
    assert_eq!(observed["task_id"], "quest-a");
    assert_eq!(observed["source"], "observed");
    assert_eq!(observed["lines"], json!([{"first_line":10,"line_count":3}]));
    assert!(observed["step"].as_str().unwrap().contains(" stage, "));
    assert!(
        by_ceo["note"]
            .as_str()
            .unwrap()
            .contains("not instructions")
    );
    assert_eq!(
        quest_ids(&by_ceo),
        [
            ("quest-b".to_owned(), "reported".to_owned()),
            ("quest-a".to_owned(), "observed".to_owned())
        ]
    );
    assert_eq!(unconfirmed["changes"], json!([]));
    assert_eq!(
        quest_ids(&by_goblin_b),
        [("quest-a".to_owned(), "observed".to_owned())]
    );
    assert_eq!(quest_ids(&by_goblin_c), quest_ids(&by_ceo));
    assert_eq!(elsewhere, StatusCode::BAD_REQUEST);
    assert_eq!(outside, StatusCode::BAD_REQUEST);
}

struct Unrecordable {
    case: &'static str,
    before_planning: fn(&Path),
    before_implementing: fn(&Path),
    recorded: fn(&Value) -> bool,
    reason: Option<&'static [&'static str]>,
}

fn write_raw(worktree: &Path, name: &[u8]) {
    fs::write(worktree.join(OsStr::from_bytes(name)), "made by a goblin\n").unwrap();
}

fn nothing(_: &Path) {}

fn only_ok_file(files: &Value) -> bool {
    *files == json!([{"path":"src/ok.rs","whole_file":true,"lines":[]}])
}

fn unrecordable_cases() -> Vec<Unrecordable> {
    vec![
        Unrecordable {
            case: "a nested repository",
            before_planning: nothing,
            before_implementing: |worktree| {
                fs::write(worktree.join("src/ok.rs"), "ok\n").unwrap();
                fs::create_dir_all(worktree.join("src/vendor/inner")).unwrap();
                git(&worktree.join("src/vendor/inner"), &["init", "-q"]);
                fs::write(worktree.join("src/vendor/inner/lib.rs"), "inner\n").unwrap();
            },
            recorded: only_ok_file,
            reason: None,
        },
        Unrecordable {
            case: "a name with a quote",
            before_planning: nothing,
            before_implementing: |worktree| {
                fs::write(worktree.join("src/ok.rs"), "ok\n").unwrap();
                write_raw(worktree, b"src/a\"b.rs");
            },
            recorded: only_ok_file,
            reason: Some(&[
                "1 changed file name could not be recorded",
                "when the quest lands",
            ]),
        },
        Unrecordable {
            case: "a name with a backslash",
            before_planning: nothing,
            before_implementing: |worktree| {
                fs::write(worktree.join("src/ok.rs"), "ok\n").unwrap();
                write_raw(worktree, b"src/a\\b.rs");
            },
            recorded: only_ok_file,
            reason: Some(&["1 changed file name could not be recorded"]),
        },
        Unrecordable {
            case: "a name with a control byte",
            before_planning: nothing,
            before_implementing: |worktree| {
                fs::write(worktree.join("src/ok.rs"), "ok\n").unwrap();
                write_raw(worktree, b"src/a\x01b.rs");
            },
            recorded: only_ok_file,
            reason: Some(&["1 changed file name could not be recorded"]),
        },
        Unrecordable {
            case: "a name that is not UTF-8",
            before_planning: nothing,
            before_implementing: |worktree| {
                fs::write(worktree.join("src/ok.rs"), "ok\n").unwrap();
                write_raw(worktree, b"src/a\xffb.rs");
            },
            recorded: only_ok_file,
            reason: Some(&["1 changed file name could not be recorded"]),
        },
        Unrecordable {
            case: "513 changed files",
            before_planning: nothing,
            before_implementing: |worktree| {
                for number in 0..513 {
                    fs::write(worktree.join(format!("src/f{number:03}.rs")), "new\n").unwrap();
                }
            },
            recorded: |files| files.as_array().unwrap().len() == 512,
            reason: Some(&[
                "1 changed file past the first 512 was not recorded",
                "when the quest lands",
            ]),
        },
        Unrecordable {
            case: "a list of changed files over its cap",
            before_planning: |worktree| change_lines(&worktree.join("src/form.rs"), 5, 5, "early"),
            before_implementing: |worktree| {
                let long = "n".repeat(230);
                for number in 0..2400 {
                    fs::write(worktree.join(format!("src/{long}{number}.rs")), "new\n").unwrap();
                }
            },
            recorded: |files| {
                *files
                    == json!([{"path":"src/form.rs","whole_file":false,"lines":[{"first_line":5,"line_count":1}]}])
            },
            reason: Some(&[
                "could not be read",
                "the files listed are from the last boundary that could be read",
            ]),
        },
    ]
}

#[tokio::test]
async fn edits_the_engine_could_not_record_are_left_for_landing_and_hold_no_plan_node_beyond_its_claims()
 {
    for case in unrecordable_cases() {
        let f = Fixture::new().await;
        f.create_task("quest-a", &["src"]).await;
        f.stage("quest-a", TaskStepKind::Plan).await;
        let worktree = f.worktree("quest-a").await;
        (case.before_planning)(&worktree);
        f.settle_stage("quest-a", TaskStepKind::Plan, &[]).await;
        f.stage("quest-a", TaskStepKind::Implement).await;
        (case.before_implementing)(&worktree);
        f.settle_stage("quest-a", TaskStepKind::Implement, &[])
            .await;
        f.stage("quest-a", TaskStepKind::Verify).await;
        let nodes = json!([
            node(
                "elsewhere",
                &["docs"],
                json!({"choice":"new","reason":"The guide is separate work."})
            ),
            node(
                "inside",
                &["src/form.rs"],
                json!({"choice":"new","reason":"The form needs work."})
            ),
        ]);

        let (_, edits) = f.call("GET", "/v2/tasks/quest-a/edits", None).await;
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

        assert!((case.recorded)(&edits["files"]), "{}: {edits}", case.case);
        assert_eq!(
            edits["is_incomplete"],
            case.reason.is_some(),
            "{}",
            case.case
        );
        match case.reason {
            Some(parts) => {
                let reason = edits["incomplete_reason"].as_str().unwrap();
                for part in parts {
                    assert!(reason.contains(part), "{}: {reason}", case.case);
                }
            }
            None => assert_eq!(edits["incomplete_reason"], Value::Null, "{}", case.case),
        }
        assert_eq!(
            by_id(&nodes, "elsewhere")["phase"],
            "linked",
            "{}",
            case.case
        );
        let inside = by_id(&nodes, "inside");
        assert_eq!(inside["waits_for"], "quest-a", "{}", case.case);
        assert!(
            inside["reason"]
                .as_str()
                .unwrap()
                .contains("it claims \"src\""),
            "{}: {inside}",
            case.case
        );
    }
}

#[tokio::test]
async fn a_change_to_a_file_over_a_mebibyte_counts_as_the_whole_file() {
    let f = Fixture::new().await;
    let project = f.root.path().join("project");
    let big: String = (0..40_000)
        .map(|line| format!("a big line of text number {line}\n"))
        .collect();
    assert!(big.len() > 1024 * 1024);
    fs::write(project.join("src/big.txt"), &big).unwrap();
    git(&project, &["add", "-A"]);
    git(&project, &["commit", "-q", "-m", "big"]);
    f.create_task("quest-a", &["src"]).await;

    f.implement(
        "quest-a",
        |worktree| {
            change_lines(&worktree.join("src/big.txt"), 100, 100, "edited");
            change_lines(&worktree.join("src/form.rs"), 2, 2, "edited");
        },
        &[],
    )
    .await;
    let (_, edits) = f.call("GET", "/v2/tasks/quest-a/edits", None).await;

    assert_eq!(
        edits["files"],
        json!([
            {"path":"src/big.txt","whole_file":true,"lines":[]},
            {"path":"src/form.rs","whole_file":false,"lines":[{"first_line":2,"line_count":1}]}
        ])
    );
    assert_eq!(edits["is_incomplete"], false);
}

#[tokio::test]
async fn a_quest_back_from_needing_attention_is_paired_again_and_wakes_the_ceo_once() {
    let f = Fixture::new().await;
    f.start_ceo().await;
    f.create_task("quest-a", &[]).await;
    f.create_task("quest-b", &[]).await;
    f.implement(
        "quest-b",
        |worktree| change_lines(&worktree.join("src/form.rs"), 15, 16, "b"),
        &[],
    )
    .await;
    f.pass_gate("quest-b").await;
    let review = f.stage("quest-b", TaskStepKind::Review).await;
    f.fail_turn(
        review.chat_id.as_deref().unwrap(),
        review.turn_id.as_deref().unwrap(),
    )
    .await;
    f.tick_until("quest-b", TaskState::NeedsAttention).await;
    f.implement(
        "quest-a",
        |worktree| change_lines(&worktree.join("src/form.rs"), 10, 12, "a"),
        &[],
    )
    .await;
    f.settle_wakes_in_progress().await;
    let (_, while_paused) = f.call("GET", "/v2/tasks/quest-a/edits", None).await;
    let held_while_paused = held(&f, "quest-a").await;
    let wakes_while_paused = f.wakes().await;

    f.ok("POST", "/v2/tasks/quest-b/resume", json!({})).await;
    for _ in 0..4 {
        f.tick().await;
    }
    let (_, resumed) = f.call("GET", "/v2/tasks/quest-b/edits", None).await;
    for _ in 0..3 {
        f.settle_wakes_in_progress().await;
    }

    assert_eq!(while_paused["overlaps"], json!([]), "{while_paused}");
    assert_eq!(held_while_paused, None);
    assert!(
        wakes_while_paused
            .iter()
            .all(|wake| !wake.contains(OVERLAP_WAKE))
    );
    assert_ne!(f.task_state("quest-b").await, TaskState::NeedsAttention);
    assert_eq!(
        resumed["files"],
        json!([{"path":"src/form.rs","whole_file":false,"lines":[{"first_line":15,"line_count":2}]}])
    );
    let overlaps = resumed["overlaps"].as_array().unwrap();
    assert_eq!(overlaps.len(), 1, "{resumed}");
    assert_eq!(
        overlaps[0]["quests"],
        json!([
            {"task_id":"quest-a","whole_file":false,"lines":[{"first_line":10,"line_count":3}]},
            {"task_id":"quest-b","whole_file":false,"lines":[{"first_line":15,"line_count":2}]}
        ])
    );
    let wakes = f.wakes().await;
    assert_eq!(
        wakes
            .iter()
            .filter(|wake| wake.contains(OVERLAP_WAKE))
            .count(),
        1,
        "{wakes:#?}"
    );
}

#[tokio::test]
async fn edits_are_read_against_the_base_commit_resolved_at_creation() {
    let f = Fixture::new().await;
    let project = f.root.path().join("project");
    f.create_task("quest-a", &["src"]).await;
    fs::write(project.join("src/landed.rs"), "landed by another quest\n").unwrap();
    git(&project, &["add", "-A"]);
    git(&project, &["commit", "-q", "-m", "another quest lands"]);

    f.implement(
        "quest-a",
        |worktree| {
            change_lines(&worktree.join("src/form.rs"), 2, 2, "committed");
            git(worktree, &["commit", "-q", "-am", "the goblin commits"]);
            change_lines(&worktree.join("src/form.rs"), 30, 30, "uncommitted");
        },
        &[],
    )
    .await;
    let (_, edits) = f.call("GET", "/v2/tasks/quest-a/edits", None).await;

    assert_eq!(
        edits["files"],
        json!([{"path":"src/form.rs","whole_file":false,"lines":[
            {"first_line":2,"line_count":1},{"first_line":30,"line_count":1}
        ]}])
    );
    assert_eq!(edits["is_incomplete"], false);
}

#[tokio::test]
async fn a_follow_up_waiting_on_a_quest_that_is_cancelled_stops_and_says_why() {
    let f = Fixture::new().await;
    f.create_task("quest-a", &[]).await;
    let plan = f.stage("quest-a", TaskStepKind::Plan).await;
    f.launched_turn(
        plan.chat_id.as_deref().unwrap(),
        plan.turn_id.as_deref().unwrap(),
    )
    .await;
    f.ok(
        "POST",
        "/v2/portfolio/plans",
        json!({"id":"more","title":"More work","max_active":1,"nodes":[{"id":"follow-up","follows":"quest-a",
            "task":{"project_id":"project","title":"More form work","instruction":"Also cover the empty form."}}]}),
    )
    .await;
    for _ in 0..2 {
        f.tick().await;
    }
    let waiting = by_id(&f.plan_nodes("more").await, "follow-up").clone();

    f.ok("POST", "/v2/tasks/quest-a/cancel", json!({})).await;
    f.tick_until("quest-a", TaskState::Cancelled).await;
    for _ in 0..2 {
        f.tick().await;
    }
    let stopped = by_id(&f.plan_nodes("more").await, "follow-up").clone();

    assert_eq!(waiting["phase"], "pending", "{waiting}");
    assert_eq!(waiting["waits_for"], "quest-a");
    assert_eq!(
        waiting["reason"],
        "waiting for the held task to be ready for a follow-up"
    );
    assert_eq!(stopped["phase"], "stopped", "{stopped}");
    assert_eq!(
        stopped["reason"],
        "the task it follows up was cancelled; propose new work instead"
    );
    assert_eq!(stopped["waits_for"], Value::Null);
}

#[tokio::test]
async fn a_saved_graph_checks_every_stage_and_waits_on_the_named_quest() {
    let f = Fixture::new().await;
    f.start_ceo().await;
    f.create_task("quest-a", &["src/forms"]).await;
    let (_, catalog) = f
        .tool("ceo", "goblins_playbooks", json!({"id":"export"}))
        .await;
    let mut stages = json!({});
    for id in ["reproduce", "fix", "review", "test"] {
        stages[id] = json!({"touches":["tests/export"],"assignment":{"choice":"new","reason":"Independent export work."}});
    }
    stages["reproduce"]["assignment"] =
        json!({"choice":"queue","behind":"quest-a","reason":"Wait for the forms work."});
    stages["fix"]["touches"] = json!(["src/forms"]);
    let request = json!({"id":"export","catalog_revision":catalog["catalog_revision"],"reason":"Export stopped working.",
        "playbook_id":"bug-fix","project_id":"project","objective":"Fix export and include empty forms.","stages":stages});
    let tool = "goblins_propose_playbook";
    let mut unknown = stages.clone();
    unknown["other"] = unknown.as_object_mut().unwrap().remove("fix").unwrap();
    let mut missing = stages.clone();
    missing.as_object_mut().unwrap().remove("test");
    let mut join = stages.clone();
    join["review"]["assignment"] = json!({"choice":"join","behind":"quest-a","reason":"Join."});
    let mut invalid = stages.clone();
    invalid["test"]["touches"] = json!(["../outside"]);
    let mut oversized = stages.clone();
    oversized["fix"]["touches"] = json!(vec!["src"; 33]);
    for bad in [missing, unknown, join, invalid, oversized] {
        let mut changed = request.clone();
        changed["stages"] = bad;
        assert!(!f.tool("ceo", tool, changed).await.0.is_success());
    }

    let (status, answer) = f.tool("ceo", tool, request).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let proposal = answer["proposal_id"].as_str().unwrap();
    let path = format!("/v2/portfolio/proposals/{proposal}");
    let saved = f.call("GET", &path, None).await.1;
    let nodes = saved["proposal"]["spec"]["nodes"].as_array().unwrap();
    assert_eq!(by_id(nodes, "fix")["task"]["touches"], json!(["src/forms"]));
    assert_eq!(
        by_id(nodes, "reproduce")["assignment"],
        stages["reproduce"]["assignment"]
    );
    let (status, approved) = f.call("POST", &format!("{path}/approve"), None).await;
    assert_eq!(status, StatusCode::OK, "{approved}");
    f.tick().await;
    let nodes = f.plan_nodes("export").await;
    let queued = by_id(&nodes, "reproduce");
    assert_eq!(queued["waits_for"], "quest-a", "{queued}");
    assert_eq!(queued["phase"], "pending");
}
