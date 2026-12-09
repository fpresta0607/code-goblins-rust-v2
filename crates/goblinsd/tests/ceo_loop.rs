//! The CEO loop through the composed controller: a proposal, the owner's
//! answer and what the assigned CEO is told. Herdr and the agent are isolated
//! protocol fixtures; no provider, account or network is used.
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
    path::PathBuf,
    sync::{Arc, OnceLock, atomic::AtomicBool},
};
use tempfile::TempDir;
use tower::ServiceExt;

const HOST: &str = "127.0.0.1:32124";
const OWNER_TOKEN: &str = "test-instance-token";

// An isolated Herdr protocol peer. It records requested terminals and never
// starts a process, so a test decides when and how each session ends.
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
        result={'generation':1,'version':'0.1.23','core':{'id':'ceo-loop-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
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
            .prefix("goblins-ceo-loop-peer-")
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

fn plan(id: &str) -> Value {
    let agent = json!({"selection":{"mode":"explicit","profile_id":"fixture"},"resources":small_resources()});
    let reviewer = json!({"selection":{"mode":"explicit","profile_id":"fixture-review"},"resources":small_resources()});
    json!({"id":id,"title":"Proposed work","max_active":1,"nodes":[{"id":"work","task":{
        "project_id":"project","title":"Build the fixture feature","instruction":"Implement the fixture change.",
        "worker":agent,"reviewer":reviewer,"gate":{"argv":["/bin/true"],"resources":small_resources()}}}]})
}

struct Fixture {
    root: TempDir,
    service: Arc<SessionService>,
    application: Arc<Application>,
    app: Router,
    control: Control,
}

impl Fixture {
    /// A registered Git project with an assigned CEO conversation.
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
                json!({"id":"ceo","project_id":"project","selection":{"mode":"explicit","profile_id":"fixture"},"resources":small_resources()}),
            )
            .await;
        fixture
            .ok(
                "POST",
                "/v2/portfolio/ceo",
                json!({"project_id":"project","chat_id":"ceo"}),
            )
            .await;
        fixture
    }

    /// The controller's services over whatever the state directory holds.
    async fn open(root: TempDir) -> Self {
        let service = SessionService::open(
            &root.path().join("state"),
            &peer_executable(),
            "goblins-ceo-loop-test",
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
            app: router(control.clone()),
            control,
        }
    }

    /// Stops every service and opens new ones over the same state directory.
    async fn restart(self) -> Self {
        let Self {
            root,
            service,
            application,
            app,
            control,
        } = self;
        drop((app, control, application, service));
        Self::open(root).await
    }

    /// One pass of the serving loop.
    async fn tick(&self) {
        self.service.tick().await.unwrap();
        self.application.tick().await.unwrap();
        self.application
            .tasks
            .finish_context_builds()
            .await
            .unwrap();
    }

    /// The same pass, stopped before the step that wakes the CEO.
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

    /// Ends a launched turn the way a finished wrapper does: a private receipt
    /// with the final message, and a terminal that exited. The caller ticks.
    async fn settle_turn(&self, chat_id: &str, turn_id: &str, message: &str) {
        let mut launched = None;
        for _ in 0..20 {
            self.tick().await;
            let chat = self.application.chats.status(chat_id).await.unwrap();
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
            &json!({"version":1,"turn_id":turn_id,"state":"completed","provider_session_id":format!("provider-{chat_id}"),"exit_code":0,"error":null}),
        )
        .unwrap();
        let journal = directory.join("events.jsonl");
        let event = json!({"seq":1,"turn_id":turn_id,"kind":"message","text":message,"data":{},"created_at_ms":0});
        fs::write(&journal, format!("{event}\n")).unwrap();
        fs::set_permissions(journal, fs::Permissions::from_mode(0o600)).unwrap();
        self.exit_terminal(&address);
    }

    /// Ticks until the task's newest stage is `kind` and returns that stage.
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

    /// Ends the task's `kind` agent stage with `message` as its final output.
    async fn settle_stage(&self, task_id: &str, kind: TaskStepKind, message: &str) {
        let step = self.stage(task_id, kind).await;
        self.settle_turn(
            step.chat_id.as_deref().unwrap(),
            step.turn_id.as_deref().unwrap(),
            message,
        )
        .await;
    }

    /// Ends the task's verification command successfully.
    async fn pass_gate(&self, task_id: &str) {
        let step = self.stage(task_id, TaskStepKind::Verify).await;
        let project = self
            .application
            .tasks
            .get(task_id)
            .await
            .unwrap()
            .worktree_project_id;
        let mut address = None;
        for _ in 0..20 {
            self.tick().await;
            if let Ok(gate) = self
                .application
                .gates
                .get(&project, step.gate_id.as_deref().unwrap())
                .await
                && let Ok(session) = self.service.status(&gate.session_id).await
                && session.address.is_some()
            {
                address = session.address;
                break;
            }
        }
        self.exit_terminal(&address.expect("the gate never reached a fixture terminal"));
    }

    /// The owner starts the assigned CEO and its first turn completes.
    async fn start_ceo(&self) {
        self.ok(
            "POST",
            "/v2/portfolio/ceo/start",
            json!({"project_id":"project","chat_id":"ceo"}),
        )
        .await;
        self.settle_turn("ceo", "ceo-startup-v1", "Supervising.")
            .await;
        self.tick().await;
    }

    /// Every wake the CEO conversation holds, dispatched turns first.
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

    /// The CEO takes the wake that is queued or running and ends that turn.
    async fn handle_wake(&self) {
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
        self.settle_turn("ceo", &wake.expect("no wake was dispatched"), "Noted.")
            .await;
        self.tick().await;
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        credential: Option<(&str, String)>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("Host", HOST)
            .header("Origin", format!("http://{HOST}"))
            .header("Content-Type", "application/json");
        if let Some((name, value)) = credential {
            request = request.header(name, value);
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

    /// An owner request carrying the controller's instance token.
    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send(
            method,
            path,
            body,
            Some(("X-Goblins-Token", OWNER_TOKEN.into())),
        )
        .await
    }

    async fn ok(&self, method: &str, path: &str, body: Value) -> Value {
        let (status, value) = self.call(method, path, Some(body)).await;
        assert!(status.is_success(), "{method} {path}: {status}: {value}");
        value
    }

    async fn ceo_capability(&self) -> String {
        let ceo = self.application.portfolio.ceo().await.unwrap().unwrap();
        let descriptor: Value = serde_json::from_slice(
            &fs::read(
                self.root
                    .path()
                    .join("state/bridges")
                    .join(ceo.chat_id)
                    .join("bridge.json"),
            )
            .unwrap(),
        )
        .unwrap();
        descriptor["capability_token"].as_str().unwrap().to_owned()
    }

    /// A tool call made with the assigned CEO's scoped bridge capability.
    async fn ceo_tool(&self, name: &str, arguments: Value) -> (StatusCode, Value) {
        self.send(
            "POST",
            "/v2/agent/tools/call",
            Some(json!({"name":name,"arguments":arguments})),
            Some((
                "Authorization",
                format!("Bearer {}", self.ceo_capability().await),
            )),
        )
        .await
    }

    /// The CEO proposes `plan(plan_id)` and the proposal's stored ID is returned.
    async fn propose(&self, plan_id: &str) -> String {
        let (status, proposed) = self
            .ceo_tool(
                "goblins_propose_graph",
                json!({"id":format!("{plan_id}-request"),"plan":plan(plan_id)}),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{proposed}");
        assert_eq!(proposed["status"], "owner_review_required");
        proposed["proposal_id"].as_str().unwrap().to_owned()
    }

    async fn listed_state(&self, proposal: &str) -> Value {
        let listing = self.call("GET", "/v2/portfolio/proposals", None).await.1;
        listing["proposals"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == proposal)
            .unwrap()["state"]
            .clone()
    }

    async fn plans(&self) -> Vec<Value> {
        self.call("GET", "/v2/portfolio/plans", None).await.1["plans"]
            .as_array()
            .unwrap()
            .clone()
    }
}

#[tokio::test]
async fn approving_a_proposal_admits_exactly_the_stored_plan() {
    let f = Fixture::new().await;
    let proposal = f.propose("ceo-plan").await;
    let stored = f
        .call("GET", &format!("/v2/portfolio/proposals/{proposal}"), None)
        .await
        .1["proposal"]["spec"]
        .clone();

    let (status, approved) = f
        .call(
            "POST",
            &format!("/v2/portfolio/proposals/{proposal}/approve"),
            None,
        )
        .await;

    assert_eq!(status, StatusCode::OK, "{approved}");
    assert_eq!(approved["proposal"]["state"], "approved");
    assert_eq!(approved["proposal"]["spec"], stored);
    assert_eq!(approved["plan"]["id"], "ceo-plan");
    assert_eq!(f.plans().await, [approved["plan"].clone()]);
    // A plan ID admits one exact spec, so an identical direct submission of
    // the stored spec is the same plan and a changed one is refused.
    let resubmitted = f.ok("POST", "/v2/portfolio/plans", stored.clone()).await;
    assert_eq!(resubmitted["plan"], approved["plan"]);
    let mut changed = stored;
    changed["max_active"] = json!(2);
    let (status, _) = f.call("POST", "/v2/portfolio/plans", Some(changed)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(f.listed_state(&proposal).await, "approved");
    let (_, reread) = f
        .ceo_tool(
            "goblins_propose_graph",
            json!({"id":"ceo-plan-request","plan":plan("ceo-plan")}),
        )
        .await;
    assert_eq!(reread["status"], "approved");
    assert_eq!(reread["plan_id"], "ceo-plan");
}

#[tokio::test]
async fn declining_a_proposal_records_the_note_and_admits_nothing() {
    let f = Fixture::new().await;
    let proposal = f.propose("ceo-plan").await;

    let (status, declined) = f
        .call(
            "POST",
            &format!("/v2/portfolio/proposals/{proposal}/decline"),
            Some(json!({"note":"Split this into two plans"})),
        )
        .await;

    assert_eq!(status, StatusCode::OK, "{declined}");
    assert_eq!(declined["proposal"]["state"], "declined");
    assert_eq!(declined["proposal"]["note"], "Split this into two plans");
    assert_eq!(declined["plan"], Value::Null);
    assert!(f.plans().await.is_empty());
    assert_eq!(f.listed_state(&proposal).await, "declined");
    let (_, reread) = f
        .ceo_tool(
            "goblins_propose_graph",
            json!({"id":"ceo-plan-request","plan":plan("ceo-plan")}),
        )
        .await;
    assert_eq!(reread["status"], "declined");
    assert_eq!(reread["owner_note"], "Split this into two plans");
}

#[tokio::test]
async fn resolving_an_unknown_proposal_is_refused() {
    let f = Fixture::new().await;
    f.propose("ceo-plan").await;

    for (action, body) in [("approve", None), ("decline", Some(json!({})))] {
        let (status, refused) = f
            .call(
                "POST",
                &format!("/v2/portfolio/proposals/agent-missing/{action}"),
                body,
            )
            .await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
        assert_eq!(
            refused["error"],
            "invalid state: unknown portfolio proposal"
        );
    }
    assert!(f.plans().await.is_empty());
}

#[tokio::test]
async fn repeating_a_resolution_returns_the_recorded_outcome() {
    for (action, body) in [
        ("approve", None),
        ("decline", Some(json!({}))),
        ("decline", Some(json!({"note":"Not now"}))),
    ] {
        let f = Fixture::new().await;
        let proposal = f.propose("ceo-plan").await;
        let path = format!("/v2/portfolio/proposals/{proposal}/{action}");
        let (_, first) = f.call("POST", &path, body.clone()).await;

        let (status, repeated) = f.call("POST", &path, body).await;

        assert_eq!(status, StatusCode::OK, "{repeated}");
        assert_eq!(repeated, first);
        assert_eq!(f.plans().await.len(), usize::from(action == "approve"));
    }
}

#[tokio::test]
async fn a_resolved_proposal_cannot_be_resolved_the_other_way() {
    for (first, second, state, plans) in [
        ("decline", "approve", "declined", 0),
        ("approve", "decline", "approved", 1),
    ] {
        let f = Fixture::new().await;
        let proposal = f.propose("ceo-plan").await;
        let path = |action: &str| format!("/v2/portfolio/proposals/{proposal}/{action}");
        f.ok("POST", &path(first), json!({})).await;

        let (status, refused) = f.call("POST", &path(second), Some(json!({}))).await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
        assert_eq!(
            refused["error"],
            format!("invalid state: proposal was already {state}")
        );
        assert_eq!(f.listed_state(&proposal).await, state);
        assert_eq!(f.plans().await.len(), plans);
    }
}

#[tokio::test]
async fn resolving_a_proposal_requires_the_owner_token() {
    let f = Fixture::new().await;
    let proposal = f.propose("ceo-plan").await;

    for action in ["approve", "decline"] {
        for credential in [None, Some(("X-Goblins-Token", f.ceo_capability().await))] {
            let (status, _) = f
                .send(
                    "POST",
                    &format!("/v2/portfolio/proposals/{proposal}/{action}"),
                    Some(json!({})),
                    credential,
                )
                .await;

            assert_eq!(status, StatusCode::FORBIDDEN);
        }
    }
    assert_eq!(f.listed_state(&proposal).await, "pending");
    assert!(f.plans().await.is_empty());
}

#[tokio::test]
async fn approval_checks_task_templates_like_a_direct_submission() {
    let f = Fixture::new().await;
    let mut unregistered = plan("ceo-plan");
    unregistered["nodes"][0]["task"]["project_id"] = json!("unregistered");
    let (_, proposed) = f
        .ceo_tool(
            "goblins_propose_graph",
            json!({"id":"ceo-plan-request","plan":unregistered}),
        )
        .await;
    let proposal = proposed["proposal_id"].as_str().unwrap();

    let (status, refused) = f
        .call(
            "POST",
            &format!("/v2/portfolio/proposals/{proposal}/approve"),
            None,
        )
        .await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(refused["error"], "project is not registered");
    assert_eq!(f.listed_state(proposal).await, "pending");
    assert!(f.plans().await.is_empty());
}

const APPROVED_REVIEW: &str =
    r#"{"verdict":"approved","summary":"The change satisfies the requested scope.","findings":[]}"#;

#[tokio::test]
async fn an_approved_task_reaching_ready_wakes_the_ceo_exactly_once_across_restarts() {
    // Arrange: a started CEO whose proposal the owner approved, and the
    // admitted task driven through its real stages by the controller tick.
    let f = Fixture::new().await;
    f.start_ceo().await;
    let proposal = f.propose("ceo-plan").await;
    let approved = f
        .ok(
            "POST",
            &format!("/v2/portfolio/proposals/{proposal}/approve"),
            json!({}),
        )
        .await;
    let task_id = approved["plan"]["runs"][0]["nodes"][0]["task_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let ready = format!("Task {task_id} \"Build the fixture feature\" in project project is ready");
    f.handle_wake().await;
    f.settle_stage(&task_id, TaskStepKind::Plan, "Change the fixture file.")
        .await;
    f.settle_stage(
        &task_id,
        TaskStepKind::Implement,
        "Changed the fixture file.",
    )
    .await;
    f.pass_gate(&task_id).await;
    // The review ends and the task is Ready, and the controller stops before
    // the step of that pass that would have queued the wake.
    f.settle_stage(&task_id, TaskStepKind::Review, APPROVED_REVIEW)
        .await;
    f.tick_stopping_before_the_wake().await;
    let state_before_restart = f.application.tasks.get(&task_id).await.unwrap().state;
    let wakes_before_restart = f.wakes().await;

    // Act: restart, let the wake be queued, and restart again around it.
    let f = f.restart().await;
    for _ in 0..3 {
        f.tick().await;
    }
    let wakes_after_first_restart = f.wakes().await;
    let owed = f.call("GET", "/v2/portfolio/ceo", None).await.1["wake"].clone();
    let f = f.restart().await;
    for _ in 0..3 {
        f.tick().await;
    }
    f.handle_wake().await;
    for _ in 0..3 {
        f.tick().await;
    }

    // Assert
    assert_eq!(state_before_restart, TaskState::Ready);
    assert_eq!(wakes_before_restart.len(), 1);
    assert!(
        wakes_before_restart[0]
            .contains("- The owner approved your proposal for plan ceo-plan \"Proposed work\".")
    );
    assert!(!wakes_before_restart[0].contains(&ready));
    assert_eq!(wakes_after_first_restart.len(), 2);
    assert!(
        owed["pending_id"]
            .as_str()
            .unwrap()
            .starts_with(WAKE_ID_PREFIX)
    );
    assert_eq!(owed["is_enqueued"], true);
    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 2);
    assert_eq!(wakes.iter().filter(|wake| wake.contains(&ready)).count(), 1);
    assert!(wakes[1].contains(&ready));
    let settled = f.call("GET", "/v2/portfolio/ceo", None).await.1["wake"].clone();
    assert_eq!(settled["pending_id"], Value::Null);
    assert_eq!(settled["last_error"], Value::Null);
}

#[tokio::test]
async fn an_approved_follow_up_lands_in_the_session_that_already_holds_the_work() {
    let f = Fixture::new().await;
    f.start_ceo().await;
    let proposal = f.propose("ceo-plan").await;
    let approved = f
        .ok(
            "POST",
            &format!("/v2/portfolio/proposals/{proposal}/approve"),
            json!({}),
        )
        .await;
    let task_id = approved["plan"]["runs"][0]["nodes"][0]["task_id"]
        .as_str()
        .unwrap()
        .to_owned();
    f.handle_wake().await;
    f.settle_stage(&task_id, TaskStepKind::Plan, "Change the fixture file.")
        .await;
    f.settle_stage(
        &task_id,
        TaskStepKind::Implement,
        "Changed the fixture file.",
    )
    .await;
    f.pass_gate(&task_id).await;
    f.settle_stage(&task_id, TaskStepKind::Review, APPROVED_REVIEW)
        .await;
    f.handle_wake().await;
    let ready = f.application.tasks.get(&task_id).await.unwrap();
    let implementing_chat = ready.steps[1].chat_id.clone().unwrap();
    let chats_before = f.application.chats.list().await.unwrap().len();

    let (_, proposed) = f
        .ceo_tool(
            "goblins_propose_follow_up",
            json!({"id":"more","task_id":task_id,"project_id":"project","instruction":"Also cover the empty input."}),
        )
        .await;
    let before_approval = f.application.tasks.get(&task_id).await.unwrap();
    f.ok(
        "POST",
        &format!(
            "/v2/portfolio/proposals/{}/approve",
            proposed["proposal_id"].as_str().unwrap()
        ),
        json!({}),
    )
    .await;
    f.handle_wake().await;
    f.settle_stage(
        &task_id,
        TaskStepKind::Implement,
        "Covered the empty input.",
    )
    .await;
    f.pass_gate(&task_id).await;
    f.settle_stage(&task_id, TaskStepKind::Review, APPROVED_REVIEW)
        .await;
    for _ in 0..3 {
        f.tick().await;
    }

    assert_eq!(ready.state, TaskState::Ready);
    assert_eq!(proposed["status"], "owner_review_required", "{proposed}");
    assert_eq!(proposed["routes"][0]["chat_id"], implementing_chat.as_str());
    assert_eq!(before_approval.steps.len(), ready.steps.len());
    let task = f.application.tasks.get(&task_id).await.unwrap();
    assert_eq!(task.state, TaskState::Ready, "{:?}", task.last_error);
    assert_eq!(task.follow_ups.len(), 1);
    assert_eq!(
        task.steps[4].chat_id.as_deref(),
        Some(implementing_chat.as_str())
    );
    let chat = f
        .application
        .chats
        .status(&implementing_chat)
        .await
        .unwrap();
    assert_eq!(chat.turns.len(), 2);
    assert!(chat.turns[1].text.contains("Also cover the empty input."));
    assert_eq!(
        f.application.chats.list().await.unwrap().len(),
        chats_before + 1
    );
    let plans = f.plans().await;
    let follow_up = plans.iter().find(|plan| plan["id"] == "more").unwrap();
    let node = &follow_up["runs"][0]["nodes"][0];
    assert_eq!(node["follows"], task_id.as_str());
    assert_eq!(node["phase"], "linked");
    assert_eq!(node["task_state"], "ready");
    assert_eq!(f.application.tasks.list().await.unwrap().len(), 1);
}

#[tokio::test]
async fn the_ceo_reads_why_admitted_work_is_still_waiting() {
    let f = Fixture::new().await;
    f.start_ceo().await;
    for plan_id in ["plan-a", "plan-b"] {
        let proposal = f.propose(plan_id).await;
        f.ok(
            "POST",
            &format!("/v2/portfolio/proposals/{proposal}/approve"),
            json!({}),
        )
        .await;
    }

    for _ in 0..3 {
        f.tick().await;
    }
    let (status, current) = f
        .ceo_tool("goblins_orchestration_current", json!({"portfolio":true}))
        .await;

    assert_eq!(status, StatusCode::OK, "{current}");
    assert_eq!(current["work"].as_array().unwrap().len(), 1);
    assert_eq!(
        current["queued"],
        json!([{"plan_id":"plan-b","node_id":"work","project_id":"project",
            "title":"Build the fixture feature","reason":"portfolio active-task limit reached"}])
    );
}

#[tokio::test]
async fn the_owner_hands_the_ceo_role_to_a_successor_and_keeps_the_earlier_conversation() {
    let f = Fixture::new().await;
    f.start_ceo().await;
    let earlier_capability = f.ceo_capability().await;
    let hand_over = json!({"project_id":"project","chat_id":"ceo","profile_id":"fixture"});

    let handed = f
        .ok("POST", "/v2/portfolio/ceo/successor", hand_over.clone())
        .await;
    let successor = handed["ceo"]["chat_id"].as_str().unwrap().to_owned();
    let (stale_status, _) = f
        .call("POST", "/v2/portfolio/ceo/successor", Some(hand_over))
        .await;
    let (earlier_status, _) = f
        .send(
            "POST",
            "/v2/agent/tools/call",
            Some(json!({"name":"goblins_playbooks","arguments":{}})),
            Some(("Authorization", format!("Bearer {earlier_capability}"))),
        )
        .await;
    let started = f
        .ok(
            "POST",
            "/v2/portfolio/ceo/start",
            json!({"project_id":"project","chat_id":successor}),
        )
        .await;
    let proposal = f.propose("after-handover").await;

    assert_ne!(successor, "ceo");
    assert_eq!(handed["previous"]["chat_id"], "ceo");
    assert_eq!(stale_status, StatusCode::BAD_REQUEST);
    assert_eq!(earlier_status, StatusCode::BAD_REQUEST);
    let state = f.call("GET", "/v2/portfolio/ceo", None).await.1;
    assert_eq!(state["ceo"]["chat_id"], successor.as_str());
    assert_eq!(state["previous"], json!(["ceo"]));
    let earlier = f.call("GET", "/v2/chats/ceo", None).await.1;
    assert_eq!(earlier["chat"]["turns"][0]["id"], "ceo-startup-v1");
    let current = f
        .call("GET", &format!("/v2/chats/{successor}"), None)
        .await
        .1;
    assert!(earlier["chat"].get("name").is_none(), "{earlier}");
    assert!(current["chat"].get("name").is_none(), "{current}");
    assert_eq!(started["turn"]["id"], "ceo-startup-v1");
    assert_eq!(f.listed_state(&proposal).await, "pending");
}

#[tokio::test]
async fn the_controller_pass_does_not_advance_a_stored_workflow_graph() {
    let f = Fixture::new().await;
    let graph = json!({"id":"legacy-graph","spec":{"title":"Legacy graph","nodes":[
        {"id":"command","action":{"type":"session","cwd":f.root.path().join("project"),"argv":["/bin/echo","legacy"],"resources":{"memory_bytes":1024*1024,"disk_bytes":0}}}
    ]}});
    let submitted = f.ok("POST", "/v2/workflows", graph).await;

    for _ in 0..3 {
        goblinsd::control::tick(&f.control).await;
    }

    let (_, stored) = f.call("GET", "/v2/workflows/legacy-graph", None).await;
    assert_eq!(stored["workflow"], submitted["workflow"]);
    assert!(f.service.list().await.unwrap().is_empty());
    assert_eq!(submitted["scheduler"], "stopped");
    assert_eq!(stored["scheduler"], "stopped");
}
