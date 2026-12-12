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

pub struct Fixture {
    root: TempDir,
    service: Arc<SessionService>,
    application: Arc<Application>,
    app: Router,
}

impl Fixture {
    pub async fn new() -> Self {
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

    pub async fn open(root: TempDir) -> Self {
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

    pub async fn tick(&self) {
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

    pub async fn launched_turn(&self, chat_id: &str, turn_id: &str) -> (PathBuf, String) {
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

    pub async fn fail_turn(&self, chat_id: &str, turn_id: &str) {
        let (directory, address) = self.launched_turn(chat_id, turn_id).await;
        write_json(
            &directory.join("result.json"),
            &json!({"version":1,"turn_id":turn_id,"state":"failed","provider_session_id":format!("provider-{chat_id}"),"exit_code":1,"error":"the fixture failed this turn"}),
        )
        .unwrap();
        self.exit_terminal(&address);
    }

    pub async fn task_state(&self, task_id: &str) -> TaskState {
        self.application.tasks.get(task_id).await.unwrap().state
    }

    pub async fn tick_until(&self, task_id: &str, state: TaskState) {
        for _ in 0..20 {
            self.tick().await;
            if self.task_state(task_id).await == state {
                return;
            }
        }
        panic!("{task_id} never reached {state:?}");
    }

    pub async fn settle_turn(
        &self,
        chat_id: &str,
        turn_id: &str,
        message: &str,
        reported: &[&str],
    ) {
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

    pub async fn stage(&self, task_id: &str, kind: TaskStepKind) -> TaskStepRecord {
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

    pub async fn settle_stage(&self, task_id: &str, kind: TaskStepKind, reported: &[&str]) {
        let step = self.stage(task_id, kind).await;
        self.settle_turn(
            step.chat_id.as_deref().unwrap(),
            step.turn_id.as_deref().unwrap(),
            "Done.",
            reported,
        )
        .await;
    }

    pub async fn worktree(&self, task_id: &str) -> PathBuf {
        self.application
            .tasks
            .get(task_id)
            .await
            .unwrap()
            .worktree
            .unwrap()
            .path
    }

    pub async fn create_task(&self, id: &str, touches: &[&str]) {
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

    pub async fn implement(&self, task_id: &str, change: impl FnOnce(&Path), reported: &[&str]) {
        self.settle_stage(task_id, TaskStepKind::Plan, &[]).await;
        self.stage(task_id, TaskStepKind::Implement).await;
        change(&self.worktree(task_id).await);
        self.settle_stage(task_id, TaskStepKind::Implement, reported)
            .await;
        self.stage(task_id, TaskStepKind::Verify).await;
    }

    pub async fn plan_nodes(&self, plan_id: &str) -> Vec<Value> {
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

    pub async fn restart(self) -> Self {
        let Self {
            root,
            service,
            application,
            app,
        } = self;
        drop((app, application, service));
        Self::open(root).await
    }

    pub async fn tick_stopping_before_the_wake(&self) {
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

    pub async fn start_ceo(&self) {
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

    pub async fn wakes(&self) -> Vec<String> {
        let chat = self.application.chats.status("ceo").await.unwrap();
        let turns = chat.turns.into_iter().map(|turn| (turn.id, turn.text));
        let queued = chat.message_queue.into_iter().map(|m| (m.id, m.text));
        turns
            .chain(queued)
            .filter(|(id, _)| id.starts_with(WAKE_ID_PREFIX))
            .map(|(_, text)| text)
            .collect()
    }

    pub async fn settle_wakes_in_progress(&self) {
        self.tick().await;
        let chat = self.application.chats.status("ceo").await.unwrap();
        for turn in chat.turns {
            if turn.id.starts_with(WAKE_ID_PREFIX) && !turn.state.is_terminal() {
                self.settle_turn("ceo", &turn.id, "Noted.", &[]).await;
            }
        }
        self.tick().await;
    }

    pub async fn tool(&self, chat_id: &str, name: &str, arguments: Value) -> (StatusCode, Value) {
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

    pub async fn pass_gate(&self, task_id: &str) {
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

    pub async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send(method, path, body, ("X-Goblins-Token", OWNER_TOKEN.into()))
            .await
    }

    pub async fn send(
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

    pub async fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, value) = self.call(method, path, Some(body)).await;
        assert!(status.is_success(), "{method} {path}: {status}: {value}");
        value
    }
}
