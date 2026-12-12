//! The CEO loop through the composed controller: a proposal, the owner's
//! answer and what the assigned CEO is told. Herdr and the agent are isolated
//! protocol fixtures; no provider, account or network is used.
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
        support::write_executable(&executable, PEER, "500");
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
        self.settle_turn_with(
            chat_id,
            turn_id,
            &[json!({"kind":"message","text":message,"data":{}})],
        )
        .await;
    }

    async fn settle_turn_with(&self, chat_id: &str, turn_id: &str, events: &[Value]) {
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
        let lines: String = events
            .iter()
            .zip(1..)
            .map(|(event, seq)| {
                let mut event = event.clone();
                event["seq"] = json!(seq);
                event["turn_id"] = json!(turn_id);
                event["created_at_ms"] = json!(0);
                if event.get("text").is_none() {
                    event["text"] = Value::Null;
                }
                format!("{event}\n")
            })
            .collect();
        fs::write(&journal, lines).unwrap();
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

    async fn custom_graph(&self, mut request: Value) -> (StatusCode, Value) {
        let (status, catalog) = self
            .ceo_tool("goblins_playbooks", json!({"id": request["id"]}))
            .await;
        assert_eq!(status, StatusCode::OK, "{catalog}");
        request["catalog_revision"] = catalog["catalog_revision"].clone();
        request["reason"] = json!("The requested fixture needs its own stage order.");
        self.ceo_tool("goblins_propose_graph", request).await
    }

    /// The CEO proposes `plan(plan_id)` and the proposal's stored ID is returned.
    async fn propose(&self, plan_id: &str) -> String {
        let (status, proposed) = self
            .custom_graph(json!({"id":format!("{plan_id}-request"),"plan":plan(plan_id)}))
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
        .custom_graph(json!({"id":"ceo-plan-request","plan":plan("ceo-plan")}))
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
        .custom_graph(json!({"id":"ceo-plan-request","plan":plan("ceo-plan")}))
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
        .custom_graph(json!({"id":"ceo-plan-request","plan":unregistered}))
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
    let ready = format!(
        "- Project \"Project\" (project):\n  - Task {task_id} \"Build the fixture feature\" is ready"
    );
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

async fn approve_a_follow_up(f: &Fixture, id: &str, task_id: &str, instruction: &str) -> Value {
    let (status, proposed) = f
        .ceo_tool(
            "goblins_propose_follow_up",
            json!({"id":id,"task_id":task_id,"project_id":"project","instruction":instruction}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{proposed}");
    f.ok(
        "POST",
        &format!(
            "/v2/portfolio/proposals/{}/approve",
            proposed["proposal_id"].as_str().unwrap()
        ),
        json!({}),
    )
    .await;
    proposed
}

async fn turns_of(f: &Fixture, chat_id: &str) -> Vec<goblins_core::harness::TurnRecord> {
    f.application.chats.status(chat_id).await.unwrap().turns
}

#[tokio::test]
async fn follow_ups_proposed_during_a_turn_wait_for_its_end_and_arrive_in_order_as_new_turns() {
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
    let running = f.stage(&task_id, TaskStepKind::Implement).await;
    let chat_id = running.chat_id.clone().unwrap();
    let running_turn = running.turn_id.clone().unwrap();
    let mut started = Vec::new();
    for _ in 0..20 {
        f.tick().await;
        if let Ok(chat) = f.application.chats.status(&chat_id).await
            && !chat.turns.is_empty()
        {
            started = chat.turns;
            break;
        }
    }
    let running_text = started[0].text.clone();

    let first =
        approve_a_follow_up(&f, "follow-up-1", &task_id, "Also cover the empty input.").await;
    approve_a_follow_up(&f, "follow-up-2", &task_id, "Then cover the long input.").await;
    let mut during_the_turn = Vec::new();
    for _ in 0..5 {
        f.tick().await;
        during_the_turn.push(turns_of(&f, &chat_id).await);
    }
    let waiting = f.plans().await;

    f.settle_turn(&chat_id, &running_turn, "Changed the fixture file.")
        .await;
    f.pass_gate(&task_id).await;
    let review = f.stage(&task_id, TaskStepKind::Review).await;
    let turns_before_ready = turns_of(&f, &chat_id).await;
    f.settle_turn(
        review.chat_id.as_deref().unwrap(),
        review.turn_id.as_deref().unwrap(),
        APPROVED_REVIEW,
    )
    .await;
    let mut after_the_boundary = Vec::new();
    for _ in 0..20 {
        f.tick().await;
        after_the_boundary = turns_of(&f, &chat_id).await;
        if after_the_boundary.len() > 1 {
            break;
        }
    }
    let first_running = f.application.tasks.get(&task_id).await.unwrap();
    let mut while_first_runs = Vec::new();
    for _ in 0..5 {
        f.tick().await;
        while_first_runs.push(turns_of(&f, &chat_id).await);
    }
    f.settle_stage(
        &task_id,
        TaskStepKind::Implement,
        "Covered the empty input.",
    )
    .await;
    f.pass_gate(&task_id).await;
    f.settle_stage(&task_id, TaskStepKind::Review, APPROVED_REVIEW)
        .await;
    let mut after_the_second_boundary = Vec::new();
    for _ in 0..20 {
        f.tick().await;
        after_the_second_boundary = turns_of(&f, &chat_id).await;
        if after_the_second_boundary.len() > 2 {
            break;
        }
    }

    assert_eq!(first["routes"][0]["route"], "after_current_work", "{first}");
    assert!(!during_the_turn[0][0].state.is_terminal());
    for turns in &during_the_turn {
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].id, running_turn);
        assert_eq!(turns[0].text, running_text);
        assert!(!turns[0].state.is_terminal());
    }
    assert!(!running_text.contains("empty input") && !running_text.contains("long input"));
    for plan in waiting.iter().filter(|plan| plan["id"] != "ceo-plan") {
        let node = &plan["runs"][0]["nodes"][0];
        assert_eq!(node["phase"], "pending", "{plan}");
        assert_eq!(
            node["reason"], "waiting for the held task to be ready for a follow-up",
            "{plan}"
        );
    }
    assert_eq!(turns_before_ready.len(), 1);
    assert!(turns_before_ready[0].state.is_terminal());
    assert_eq!(after_the_boundary.len(), 2);
    assert_eq!(after_the_boundary[0].id, running_turn);
    assert_eq!(after_the_boundary[0].text, running_text);
    assert!(after_the_boundary[0].state.is_terminal());
    assert_ne!(after_the_boundary[1].id, running_turn);
    assert!(
        after_the_boundary[1]
            .text
            .contains("Also cover the empty input.")
    );
    assert!(
        !after_the_boundary[1]
            .text
            .contains("Then cover the long input.")
    );
    assert_eq!(first_running.state, TaskState::Implementing);
    for turns in &while_first_runs {
        assert_eq!(turns.len(), 2);
        assert!(!turns[1].state.is_terminal());
    }
    assert_eq!(after_the_second_boundary.len(), 3);
    assert!(after_the_second_boundary[1].state.is_terminal());
    assert!(
        after_the_second_boundary[2]
            .text
            .contains("Then cover the long input.")
    );
    assert!(
        !after_the_second_boundary[2]
            .text
            .contains("Also cover the empty input.")
    );
    let ids: Vec<_> = after_the_second_boundary
        .iter()
        .map(|turn| turn.id.as_str())
        .collect();
    assert_eq!(ids[0], running_turn);
    assert_eq!(
        ids.iter().collect::<std::collections::BTreeSet<_>>().len(),
        3
    );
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
            Some(json!({"name":"goblins_playbooks","arguments":{"id":"earlier"}})),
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

fn order_question() -> Value {
    json!({"id":"order","question":"Which part lands first?","options":[{"id":"api","label":"The API"},{"id":"screen","label":"The screen"}],"recommended":"api","node_id":"work"})
}

fn questioned_plan(id: &str) -> Value {
    let mut asked = plan(id);
    asked["questions"] = json!([order_question()]);
    asked
}

fn plan_notes(operation_id: &str, revision: u32) -> Value {
    json!({"operation_id":operation_id,"revision":revision,"notes":[
        {"anchor":{"kind":"phrase","component_id":"work:0","start":14,"end":21,"quote":"fixture"},"text":"Name the fixture plainly."},
        {"anchor":{"kind":"part","component_id":"stages","part_id":"work"},"text":"Split this stage."},
        {"anchor":{"kind":"point","component_id":"work:0","x":0.25,"y":0.75},"text":"Look at this corner."},
        {"anchor":{"kind":"question","question_id":"order","option_id":"screen"},"text":"The screen"}
    ]})
}

impl Fixture {
    async fn propose_questioned(&self) -> String {
        let (status, proposed) = self
            .custom_graph(json!({"id":"asked-request","plan":questioned_plan("asked")}))
            .await;
        assert_eq!(status, StatusCode::OK, "{proposed}");
        proposed["proposal_id"].as_str().unwrap().to_owned()
    }

    async fn revise(&self, proposal: &str, notes: Value) -> (StatusCode, Value) {
        self.call(
            "POST",
            &format!("/v2/portfolio/proposals/{proposal}/revise"),
            Some(notes),
        )
        .await
    }

    async fn listed(&self, proposal: &str) -> Value {
        let listing = self.call("GET", "/v2/portfolio/proposals", None).await.1;
        listing["proposals"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == proposal)
            .unwrap()
            .clone()
    }

    async fn queued_plan_notes(&self) -> Vec<String> {
        let chat = self.application.chats.status("ceo").await.unwrap();
        chat.message_queue
            .into_iter()
            .filter(|message| message.id.starts_with("plan-notes-"))
            .map(|message| message.text)
            .collect()
    }
}

#[tokio::test]
async fn test_proposals_report_revision_and_questions() {
    let f = Fixture::new().await;

    let proposal = f.propose_questioned().await;

    let listed = f.listed(&proposal).await;
    assert_eq!(listed["revision"], 1, "{listed}");
    assert_eq!(listed["state"], "pending");
    let read = f
        .call("GET", &format!("/v2/portfolio/proposals/{proposal}"), None)
        .await
        .1;
    assert_eq!(read["proposal"]["revision"], 1, "{read}");
    assert_eq!(
        read["proposal"]["spec"]["questions"],
        json!([order_question()])
    );
    let (_, unasked) = f
        .custom_graph(json!({"id":"plain-request","plan":plan("plain")}))
        .await;
    let plain = f
        .call(
            "GET",
            &format!(
                "/v2/portfolio/proposals/{}",
                unasked["proposal_id"].as_str().unwrap()
            ),
            None,
        )
        .await
        .1;
    assert!(
        plain["proposal"]["spec"].get("questions").is_none(),
        "{plain}"
    );
}

#[tokio::test]
async fn test_plan_questions_refuse_unknown_node() {
    let f = Fixture::new().await;
    let mut unknown_node = order_question();
    unknown_node["node_id"] = json!("elsewhere");
    let mut foreign_recommendation = order_question();
    foreign_recommendation["recommended"] = json!("database");
    let mut one_option = order_question();
    one_option["options"] = json!([{"id":"api","label":"The API"}]);
    one_option["recommended"] = Value::Null;
    let mut long_label = order_question();
    long_label["options"][0]["label"] = json!("x".repeat(121));
    let mut unknown_field = order_question();
    unknown_field["hint"] = json!("Pick one");
    let refused = [
        json!([unknown_node]),
        json!([foreign_recommendation]),
        json!([one_option]),
        json!([long_label]),
        json!([unknown_field]),
        json!([order_question(), order_question()]),
        json!(
            (0..9)
                .map(|n| {
                    let mut q = order_question();
                    q["id"] = json!(format!("q{n}"));
                    q
                })
                .collect::<Vec<_>>()
        ),
    ];

    for questions in refused {
        let mut asked = plan("asked");
        asked["questions"] = questions.clone();
        let (status, answer) = f
            .custom_graph(json!({"id":"asked-request","plan":asked}))
            .await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{questions}: {answer}");
    }
    let listing = f.call("GET", "/v2/portfolio/proposals", None).await.1;
    assert_eq!(listing["proposals"], json!([]));
}

#[tokio::test]
async fn test_revise_queues_notes_once() {
    let f = Fixture::new().await;
    let proposal = f.propose_questioned().await;

    let (status, revised) = f.revise(&proposal, plan_notes("notes-1", 1)).await;

    assert_eq!(status, StatusCode::OK, "{revised}");
    assert_eq!(
        revised,
        json!({"proposal":{"id":proposal,"state":"revising","revision":1}})
    );
    let listed = f.listed(&proposal).await;
    assert_eq!(
        (&listed["state"], &listed["revision"]),
        (&json!("revising"), &json!(1))
    );
    let queued = f.queued_plan_notes().await;
    assert_eq!(queued.len(), 1, "{queued:?}");
    for expected in [
        "revision 1 of the plan \"Proposed work\"",
        "1. In stage work, on \"fixture\": Name the fixture plainly.",
        "2. On stage work: Split this stage.",
        "3. In stage work, on the picture 25% across and 75% down: Look at this corner.",
        "4. Question \"Which part lands first?\": the owner chose \"The screen\"",
    ] {
        assert!(queued[0].contains(expected), "{expected} in {}", queued[0]);
    }
    assert!(f.plans().await.is_empty());
}

#[tokio::test]
async fn test_revise_takes_the_away_guard_and_leaves_an_act_as_resolve_does() {
    let f = Fixture::new().await;
    let proposal = f.propose_questioned().await;
    let (_, other) = f
        .custom_graph(json!({"id":"other-request","plan":questioned_plan("other")}))
        .await;
    let other = other["proposal_id"].as_str().unwrap().to_owned();

    let (on, turned_on) = f.call("POST", "/v2/away/on", None).await;
    let (revised, sent) = f.revise(&proposal, plan_notes("notes-1", 1)).await;
    let (off, turned_off) = f.call("POST", "/v2/away/off", None).await;
    let report = f.call("GET", "/v2/away/report", None).await.1;
    rusqlite::Connection::open(f.root.path().join("state/state.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE away_switch_v1 SET stored='{\"state\":' WHERE singleton=1",
            [],
        )
        .unwrap();
    let (unreadable_revise, refused) = f.revise(&other, plan_notes("notes-2", 1)).await;
    let (unreadable_approve, _) = f
        .call(
            "POST",
            &format!("/v2/portfolio/proposals/{other}/approve"),
            None,
        )
        .await;

    assert!(on.is_success(), "{turned_on}");
    assert_eq!(revised, StatusCode::OK, "{sent}");
    assert!(off.is_success(), "{turned_off}");
    let acts = report["report"]["done_through_owner_api"]
        .as_array()
        .unwrap();
    assert!(
        acts.iter().any(|act| act["kind"] == "revised_proposal"
            && act["proposal_id"] == proposal.as_str()
            && act["revision"] == 1),
        "{report}"
    );
    assert!(!unreadable_revise.is_success(), "{refused}");
    assert_eq!(unreadable_revise, unreadable_approve, "{refused}");
    assert_eq!(f.queued_plan_notes().await.len(), 1);
}

#[tokio::test]
async fn test_revise_refuses_stale_revision() {
    let f = Fixture::new().await;
    let proposal = f.propose_questioned().await;

    let (ahead, refused) = f.revise(&proposal, plan_notes("notes-ahead", 2)).await;
    f.ok(
        "POST",
        &format!("/v2/portfolio/proposals/{proposal}/revise"),
        plan_notes("notes-1", 1),
    )
    .await;
    let (again, repeated) = f.revise(&proposal, plan_notes("notes-2", 1)).await;

    assert_eq!(ahead, StatusCode::CONFLICT, "{refused}");
    assert_eq!(again, StatusCode::CONFLICT, "{repeated}");
    assert_eq!(f.queued_plan_notes().await.len(), 1);
    assert_eq!(f.listed(&proposal).await["revision"], 1);
}

#[tokio::test]
async fn test_revise_requires_the_owner_token() {
    let f = Fixture::new().await;
    let proposal = f.propose_questioned().await;

    for credential in [None, Some(("X-Goblins-Token", f.ceo_capability().await))] {
        let (status, _) = f
            .send(
                "POST",
                &format!("/v2/portfolio/proposals/{proposal}/revise"),
                Some(plan_notes("notes-1", 1)),
                credential,
            )
            .await;

        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    assert_eq!(f.listed_state(&proposal).await, "pending");
    assert!(f.queued_plan_notes().await.is_empty());
}

#[tokio::test]
async fn test_revise_refuses_anchor_outside_plan() {
    let f = Fixture::new().await;
    let proposal = f.propose_questioned().await;
    let anchors = [
        (
            json!({"kind":"phrase","component_id":"work:0","start":0,"end":7,"quote":"nowhere"}),
            "Here.",
        ),
        (
            json!({"kind":"phrase","component_id":"elsewhere:0","start":14,"end":21,"quote":"fixture"}),
            "Here.",
        ),
        (
            json!({"kind":"phrase","component_id":"work:0","start":14,"end":30,"quote":"fixture"}),
            "Here.",
        ),
        (
            json!({"kind":"part","component_id":"stages","part_id":"elsewhere"}),
            "Here.",
        ),
        (
            json!({"kind":"part","component_id":"work:0","part_id":"work"}),
            "Here.",
        ),
        (
            json!({"kind":"point","component_id":"work:0","x":1.5,"y":0.5}),
            "Here.",
        ),
        (
            json!({"kind":"point","component_id":"work","x":0.5,"y":0.5}),
            "Here.",
        ),
        (
            json!({"kind":"question","question_id":"budget","option_id":"api"}),
            "The API",
        ),
        (
            json!({"kind":"question","question_id":"order","option_id":"database"}),
            "The API",
        ),
        (
            json!({"kind":"question","question_id":"order","option_id":"api"}),
            "The screen",
        ),
        (
            json!({"kind":"phrase","component_id":"work:0","start":14,"end":21,"quote":"fixture","extra":true}),
            "Here.",
        ),
    ];

    for (anchor, text) in anchors {
        let (status, refused) = f
            .revise(
                &proposal,
                json!({"operation_id":"notes-1","revision":1,"notes":[{"anchor":anchor,"text":text}]}),
            )
            .await;

        assert!(
            [StatusCode::BAD_REQUEST, StatusCode::UNPROCESSABLE_ENTITY].contains(&status),
            "{anchor}: {status}: {refused}"
        );
    }
    let (empty, _) = f
        .revise(
            &proposal,
            json!({"operation_id":"notes-1","revision":1,"notes":[]}),
        )
        .await;
    assert_eq!(empty, StatusCode::BAD_REQUEST);
    assert!(f.queued_plan_notes().await.is_empty());
    assert_eq!(f.listed_state(&proposal).await, "pending");
}

#[tokio::test]
async fn test_revise_repeat_returns_recorded_reply() {
    let f = Fixture::new().await;
    let proposal = f.propose_questioned().await;
    let (_, first) = f.revise(&proposal, plan_notes("notes-1", 1)).await;
    let mut revised = questioned_plan("asked");
    revised["title"] = json!("Proposed work, split");
    f.custom_graph(json!({"id":"asked-request","plan":revised}))
        .await;

    let (status, repeated) = f.revise(&proposal, plan_notes("notes-1", 1)).await;
    let mut other = plan_notes("notes-1", 1);
    other["notes"][0]["text"] = json!("Something else.");
    let (changed, refused) = f.revise(&proposal, other).await;

    assert_eq!(status, StatusCode::OK, "{repeated}");
    assert_eq!(repeated, first);
    assert_eq!(changed, StatusCode::CONFLICT, "{refused}");
    assert_eq!(f.queued_plan_notes().await.len(), 1);
    assert_eq!(f.listed(&proposal).await["revision"], 2);
}

#[tokio::test]
async fn test_propose_while_revising_becomes_next_revision() {
    let f = Fixture::new().await;
    let proposal = f.propose_questioned().await;
    f.ok(
        "POST",
        &format!("/v2/portfolio/proposals/{proposal}/revise"),
        plan_notes("notes-1", 1),
    )
    .await;
    let mut revised = questioned_plan("asked");
    revised["title"] = json!("Proposed work, split");

    let (status, proposed) = f
        .custom_graph(json!({"id":"asked-request","plan":revised}))
        .await;

    assert_eq!(status, StatusCode::OK, "{proposed}");
    assert_eq!(proposed["proposal_id"], proposal);
    assert_eq!(proposed["status"], "owner_review_required");
    let listed = f.listed(&proposal).await;
    assert_eq!(
        (&listed["state"], &listed["revision"]),
        (&json!("pending"), &json!(2))
    );
    assert_eq!(listed["title"], "Proposed work, split");
    let (_, repeated) = f
        .custom_graph(json!({"id":"asked-request","plan":revised}))
        .await;
    assert_eq!(repeated["status"], "owner_review_required");
    assert_eq!(f.listed(&proposal).await["revision"], 2);
}

#[tokio::test]
async fn test_propose_same_id_refused_while_pending() {
    let f = Fixture::new().await;
    let proposal = f.propose_questioned().await;
    let mut changed = questioned_plan("asked");
    changed["title"] = json!("Proposed work, changed unseen");

    let (status, refused) = f
        .custom_graph(json!({"id":"asked-request","plan":changed}))
        .await;

    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    let listed = f.listed(&proposal).await;
    assert_eq!(
        (&listed["title"], &listed["revision"]),
        (&json!("Proposed work"), &json!(1))
    );
}

#[tokio::test]
async fn test_approve_refuses_stale_revision() {
    let f = Fixture::new().await;
    let proposal = f.propose_questioned().await;
    let path = format!("/v2/portfolio/proposals/{proposal}/approve");

    let (stale, refused) = f.call("POST", &path, Some(json!({"revision":2}))).await;

    assert_eq!(stale, StatusCode::CONFLICT, "{refused}");
    assert_eq!(f.listed_state(&proposal).await, "pending");
    assert!(f.plans().await.is_empty());
    f.ok(
        "POST",
        &format!("/v2/portfolio/proposals/{proposal}/revise"),
        plan_notes("notes-1", 1),
    )
    .await;
    let (revising, refused) = f.call("POST", &path, Some(json!({"revision":1}))).await;
    assert_eq!(revising, StatusCode::CONFLICT, "{refused}");
    let mut revised = questioned_plan("asked");
    revised["title"] = json!("Proposed work, split");
    f.custom_graph(json!({"id":"asked-request","plan":revised}))
        .await;
    let (shown, approved) = f.call("POST", &path, Some(json!({"revision":2}))).await;
    assert_eq!(shown, StatusCode::OK, "{approved}");
    assert_eq!(approved["proposal"]["state"], "approved");
    assert_eq!(approved["plan"]["title"], "Proposed work, split");
}

#[tokio::test]
async fn test_approve_and_decline_keep_revision_optional_until_the_web_sends_it() {
    let f = Fixture::new().await;
    let approved_proposal = f.propose_questioned().await;
    let (_, other) = f
        .custom_graph(json!({"id":"other-request","plan":questioned_plan("other")}))
        .await;
    let declined_proposal = other["proposal_id"].as_str().unwrap().to_owned();

    let (approved, approval) = f
        .call(
            "POST",
            &format!("/v2/portfolio/proposals/{approved_proposal}/approve"),
            Some(json!({})),
        )
        .await;
    let (declined, decline) = f
        .call(
            "POST",
            &format!("/v2/portfolio/proposals/{declined_proposal}/decline"),
            Some(json!({"note":"Not now"})),
        )
        .await;

    assert_eq!(approved, StatusCode::OK, "{approval}");
    assert_eq!(approval["proposal"]["state"], "approved");
    assert_eq!(declined, StatusCode::OK, "{decline}");
    assert_eq!(decline["proposal"]["state"], "declined");
}

fn project_git(f: &Fixture, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(f.root.path().join("project"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn review_note(operation_id: &str, head: &str, text: &str) -> Value {
    json!({"operation_id":operation_id,"path":"src/main.rs","line":3,"head":head,"text":text})
}

impl Fixture {
    async fn add_note(&self, note: Value) -> (StatusCode, Value) {
        self.call("POST", "/v2/projects/project/notes", Some(note))
            .await
    }

    async fn notes(&self) -> Value {
        self.call("GET", "/v2/projects/project/notes", None).await.1
    }
}

fn review_file(f: &Fixture) {
    let source = f.root.path().join("project/src");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("main.rs"), "line\n".repeat(201)).unwrap();
}

#[tokio::test]
async fn test_note_range_must_be_ordered_bounded_and_inside_the_file() {
    let f = Fixture::new().await;
    review_file(&f);
    let head = project_git(&f, &["rev-parse", "HEAD"]);

    for (start, end) in [(0, 3), (4, 3), (201, 202), (202, 202), (1, 201)] {
        let mut note = review_note("invalid", &head, "Here.");
        note["line"] = json!(start);
        note["end_line"] = json!(end);
        let (status, refused) = f.add_note(note).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{start}-{end}: {refused}");
    }
    assert_eq!(f.notes().await, json!({"notes":[]}));

    let mut note = review_note("limit", &head, "Here.");
    note["line"] = json!(2);
    note["end_line"] = json!(201);
    let (status, added) = f.add_note(note).await;
    assert_eq!(status, StatusCode::OK, "{added}");
    assert_eq!(f.notes().await["notes"][0]["end_line"], 201);
}

#[tokio::test]
async fn test_note_range_stops_at_the_scan_limit_on_a_sparse_file() {
    use std::time::Duration;

    let f = Fixture::new().await;
    review_file(&f);
    let head = project_git(&f, &["rev-parse", "HEAD"]);
    let file = fs::File::create(f.root.path().join("project/src/main.rs")).unwrap();
    file.set_len(128 * 1024 * 1024).unwrap();
    let mut note = review_note("sparse", &head, "Here.");
    note["line"] = json!(1);
    note["end_line"] = json!(3);

    let (status, refused) = tokio::time::timeout(Duration::from_secs(5), f.add_note(note.clone()))
        .await
        .expect("a sparse file must not hold the note request open");
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        refused["error"],
        "invalid state: a note must stay within the first 64 MiB of the file"
    );
    assert_eq!(f.notes().await, json!({"notes":[]}));

    note["end_line"] = json!(1);
    assert_eq!(f.add_note(note).await.0, StatusCode::OK);
}

#[tokio::test]
async fn test_ranges_count_lines_beyond_the_preview_limit_and_in_non_utf8_files() {
    let f = Fixture::new().await;
    review_file(&f);
    let head = project_git(&f, &["rev-parse", "HEAD"]);
    let file = f.root.path().join("project/src/main.rs");
    let mut large = vec![b'a'; 512 * 1024];
    large.extend_from_slice(b"\nb\nc\nd");
    let mut results = Vec::new();
    for (id, bytes) in [("large", large), ("bytes", b"\xff\nb\nc\nd\n".to_vec())] {
        fs::write(&file, bytes).unwrap();
        let mut note = review_note(id, &head, "Here.");
        note["end_line"] = json!(4);
        results.push(f.add_note(note.clone()).await.0);
        note["operation_id"] = json!(format!("{id}-past"));
        note["end_line"] = json!(5);
        assert_eq!(f.add_note(note).await.0, StatusCode::BAD_REQUEST);
    }
    assert_eq!(results, [StatusCode::OK; 2]);
}

#[tokio::test]
async fn test_notes_list_only_current_head() {
    let f = Fixture::new().await;
    review_file(&f);
    let first = project_git(&f, &["rev-parse", "HEAD"]);

    let (status, added) = f
        .add_note(review_note("note-1", &first, "Name this plainly."))
        .await;
    project_git(&f, &["commit", "-q", "--allow-empty", "-m", "next"]);
    let second = project_git(&f, &["rev-parse", "HEAD"]);
    let after_commit = f.notes().await;
    let (_, again) = f
        .add_note(review_note("note-2", &second, "Still unclear."))
        .await;

    assert_eq!(status, StatusCode::OK, "{added}");
    let note = &added["note"];
    let mut keys: Vec<&str> = note
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["created_at_ms", "head", "id", "line", "path", "text"]
    );
    assert_eq!(
        (
            &note["id"],
            &note["path"],
            &note["line"],
            &note["head"],
            &note["text"]
        ),
        (
            &json!("note-1"),
            &json!("src/main.rs"),
            &json!(3),
            &json!(first),
            &json!("Name this plainly.")
        )
    );
    assert_eq!(after_commit, json!({"notes":[]}));
    assert_eq!(f.notes().await, json!({"notes":[again["note"].clone()]}));
}

#[tokio::test]
async fn test_notes_refuse_unknown_project() {
    let f = Fixture::new().await;
    let head = project_git(&f, &["rev-parse", "HEAD"]);

    let (listed, refused) = f.call("GET", "/v2/projects/missing/notes", None).await;
    let (added, unknown) = f
        .call(
            "POST",
            "/v2/projects/missing/notes",
            Some(review_note("note-1", &head, "Here.")),
        )
        .await;
    let mut zero_line = review_note("note-2", &head, "Here.");
    zero_line["line"] = json!(0);
    let (line, wrong_line) = f.add_note(zero_line).await;
    let (long, too_long) = f
        .add_note(review_note("note-3", &head, &"x".repeat(2049)))
        .await;

    assert_eq!(listed, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(added, StatusCode::BAD_REQUEST, "{unknown}");
    assert_eq!(line, StatusCode::BAD_REQUEST, "{wrong_line}");
    assert_eq!(long, StatusCode::BAD_REQUEST, "{too_long}");
    assert_eq!(f.notes().await, json!({"notes":[]}));
}

#[tokio::test]
async fn test_note_refuses_a_path_that_is_not_plain_and_inside_the_project() {
    let f = Fixture::new().await;
    let head = project_git(&f, &["rev-parse", "HEAD"]);

    for (index, path) in [
        "../outside.rs",
        "/etc/passwd",
        "src/../../outside.rs",
        "./src/main.rs",
        "src/ma\u{7}in.rs",
        "src/main.rs\nline 9",
        "src/\u{1b}[31mmain.rs",
    ]
    .into_iter()
    .enumerate()
    {
        let mut note = review_note(&format!("note-{index}"), &head, "Here.");
        note["path"] = json!(path);

        let (status, refused) = f.add_note(note).await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{path:?}: {refused}");
    }
    assert_eq!(f.notes().await, json!({"notes":[]}));
}

#[tokio::test]
async fn test_note_refuses_moved_head() {
    let f = Fixture::new().await;
    review_file(&f);
    let shown = project_git(&f, &["rev-parse", "HEAD"]);
    project_git(&f, &["commit", "-q", "--allow-empty", "-m", "moved"]);

    let mut note = review_note("note-1", &shown, "Name this plainly.");
    for end in [Value::Null, json!(8)] {
        note["end_line"] = end;
        let (status, refused) = f.add_note(note.clone()).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    }
    assert_eq!(f.notes().await, json!({"notes":[]}));
}

#[tokio::test]
async fn test_note_reaches_ceo_once() {
    check_note_delivery(None, "line 3").await;
}

#[tokio::test]
async fn test_range_reaches_ceo_once() {
    check_note_delivery(Some(8), "lines 3-8").await;
}

async fn check_note_delivery(end: Option<u32>, location: &str) {
    let f = Fixture::new().await;
    review_file(&f);
    f.start_ceo().await;
    let head = project_git(&f, &["rev-parse", "HEAD"]);
    let mut note = review_note("note-1", &head, "Name this plainly.");
    note["end_line"] = json!(end);
    let told = |wakes: Vec<String>| {
        wakes
            .iter()
            .filter(|wake| wake.contains("\"Name this plainly.\""))
            .count()
    };

    let (status, first) = f.add_note(note.clone()).await;
    assert_eq!(status, StatusCode::OK, "{first}");
    f.tick().await;
    f.tick().await;
    let after_note = f.wakes().await;
    f.handle_wake().await;
    fs::remove_file(f.root.path().join("project/src/main.rs")).unwrap();
    let (_, repeated) = f.add_note(note).await;
    f.tick().await;
    f.tick().await;

    assert_eq!(told(after_note.clone()), 1, "{after_note:?}");
    assert!(
        after_note.iter().any(|wake| wake.contains(&format!(
            "review note on \"src/main.rs\" {location} in project project"
        ))),
        "{after_note:?}"
    );
    assert_eq!(repeated, first);
    assert_eq!(told(f.wakes().await), 1);
}

#[tokio::test]
async fn test_decline_refuses_stale_revision() {
    let f = Fixture::new().await;
    let proposal = f.propose_questioned().await;
    let path = format!("/v2/portfolio/proposals/{proposal}/decline");

    let (stale, refused) = f
        .call("POST", &path, Some(json!({"revision":2,"note":"Not now"})))
        .await;

    assert_eq!(stale, StatusCode::CONFLICT, "{refused}");
    assert_eq!(f.listed_state(&proposal).await, "pending");
    let (shown, declined) = f
        .call("POST", &path, Some(json!({"revision":1,"note":"Not now"})))
        .await;
    assert_eq!(shown, StatusCode::OK, "{declined}");
    assert_eq!(declined["proposal"]["state"], "declined");
    assert_eq!(declined["proposal"]["note"], "Not now");
}

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

fn png(width: u32, height: u32, padding: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    bytes.resize(bytes.len() + padding, 0);
    bytes
}

fn digest_of(bytes: &[u8]) -> String {
    hex::encode(aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, bytes))
}

impl Fixture {
    fn stored_attachment(&self, digest: &str) -> PathBuf {
        self.root
            .path()
            .join("state/attachments/project")
            .join(digest)
    }

    async fn upload_as(
        &self,
        operation: &str,
        name: Option<&str>,
        bytes: Vec<u8>,
        token: Option<&str>,
    ) -> (StatusCode, Value) {
        self.upload_into("ceo", operation, name, bytes, token).await
    }

    async fn upload_into(
        &self,
        chat: &str,
        operation: &str,
        name: Option<&str>,
        bytes: Vec<u8>,
        token: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method("POST")
            .uri(format!("/v2/chats/{chat}/attachments/{operation}"))
            .header("Host", HOST)
            .header("Origin", format!("http://{HOST}"))
            .header("Content-Type", "application/octet-stream");
        if let Some(name) = name {
            request = request.header(
                "X-Goblins-File-Name",
                axum::http::HeaderValue::from_bytes(name.as_bytes()).unwrap(),
            );
        }
        if let Some(token) = token {
            request = request.header("X-Goblins-Token", token);
        }
        let response = self
            .app
            .clone()
            .oneshot(request.body(Body::from(bytes)).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&body).unwrap_or_else(|_| json!({})),
        )
    }

    async fn upload(&self, operation: &str, name: &str, bytes: Vec<u8>) -> (StatusCode, Value) {
        self.upload_as(operation, Some(name), bytes, Some(OWNER_TOKEN))
            .await
    }

    async fn attachment(&self, digest: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let request = Request::builder()
            .method("GET")
            .uri(format!("/v2/chats/ceo/attachments/{digest}"))
            .header("Host", HOST)
            .header("X-Goblins-Token", OWNER_TOKEN)
            .body(Body::empty())
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, headers, body.to_vec())
    }
}

#[tokio::test]
async fn test_upload_stores_by_digest() {
    let f = Fixture::new().await;
    let picture = png(3, 2, 0);

    let (status, uploaded) = f.upload("upload-1", "diagram.png", picture.clone()).await;
    let (_, text) = f
        .upload("upload-2", "notes.md", b"# Notes\n".to_vec())
        .await;
    let (_, binary) = f.upload("upload-3", "data.bin", vec![0, 1, 2]).await;

    assert_eq!(status, StatusCode::OK, "{uploaded}");
    let attachment = &uploaded["attachment"];
    let mut keys: Vec<&str> = attachment
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "bytes",
            "created_at_ms",
            "height",
            "id",
            "kind",
            "name",
            "width"
        ]
    );
    assert_eq!(
        (
            &attachment["id"],
            &attachment["name"],
            &attachment["kind"],
            &attachment["bytes"],
            &attachment["width"],
            &attachment["height"]
        ),
        (
            &json!(digest_of(&picture)),
            &json!("diagram.png"),
            &json!("image"),
            &json!(picture.len()),
            &json!(3),
            &json!(2)
        )
    );
    let stored = f.stored_attachment(&digest_of(&picture));
    assert_eq!(fs::read(&stored).unwrap(), picture);
    assert_eq!(
        fs::metadata(&stored).unwrap().permissions().mode() & 0o777,
        0o600
    );
    for folder in ["state/attachments", "state/attachments/project"] {
        let mode = fs::metadata(f.root.path().join(folder))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700, "{folder}");
    }
    assert_eq!(text["attachment"]["kind"], "text");
    assert!(text["attachment"].get("width").is_none(), "{text}");
    assert_eq!(binary["attachment"]["kind"], "file");
}

#[tokio::test]
async fn test_upload_refuses_over_size() {
    let f = Fixture::new().await;

    let (empty, refused) = f.upload("upload-1", "empty.txt", Vec::new()).await;
    let (too_long, _) = f
        .upload("upload-2", "large.txt", vec![b'x'; 20 * 1024 * 1024 + 1])
        .await;
    let (too_large_picture, large) = f
        .upload("upload-3", "large.png", png(10, 10, 8 * 1024 * 1024))
        .await;

    assert_eq!(empty, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(too_long, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(too_large_picture, StatusCode::PAYLOAD_TOO_LARGE, "{large}");
    let folder = f.root.path().join("state/attachments/project");
    assert!(!folder.exists() || fs::read_dir(folder).unwrap().next().is_none());
}

#[tokio::test]
async fn test_upload_refuses_over_project_quota() {
    let f = Fixture::new().await;
    for number in 0..500 {
        let (status, uploaded) = f
            .upload(
                &format!("upload-{number}"),
                "note.txt",
                format!("note {number}\n").into_bytes(),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{number}: {uploaded}");
    }

    let (status, refused) = f
        .upload("upload-500", "note.txt", b"one too many\n".to_vec())
        .await;
    let (again, kept) = f
        .upload("upload-again", "note.txt", b"note 7\n".to_vec())
        .await;

    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert!(!f.stored_attachment(&digest_of(b"one too many\n")).exists());
    assert_eq!(again, StatusCode::OK, "{kept}");
}

#[tokio::test]
async fn test_upload_name_never_becomes_a_path() {
    let f = Fixture::new().await;
    let name = "../../escape.txt";

    let (status, uploaded) = f.upload("upload-1", name, b"inside\n".to_vec()).await;
    let (long, refused) = f
        .upload("upload-2", &"n".repeat(256), b"inside\n".to_vec())
        .await;
    let (unnamed, _) = f
        .upload_as("upload-3", None, b"inside\n".to_vec(), Some(OWNER_TOKEN))
        .await;

    assert_eq!(status, StatusCode::OK, "{uploaded}");
    assert_eq!(uploaded["attachment"]["name"], name);
    assert!(f.stored_attachment(&digest_of(b"inside\n")).is_file());
    let mut folders = vec![f.root.path().to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            assert_ne!(
                path.file_name().unwrap(),
                "escape.txt",
                "{}",
                path.display()
            );
            if path.is_dir() && !path.is_symlink() {
                folders.push(path);
            }
        }
    }
    assert_eq!(long, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(unnamed, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_upload_name_refuses_bidirectional_and_zero_width_characters() {
    let f = Fixture::new().await;

    for (index, name) in [
        "photo\u{202e}gnp.exe",
        "pho\u{200b}to.png",
        "a\u{2066}b\u{2069}.txt",
        "\u{feff}notes.md",
        "notes\u{200d}.md",
    ]
    .into_iter()
    .enumerate()
    {
        let (status, refused) = f
            .upload(&format!("upload-{index}"), name, b"inside\n".to_vec())
            .await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{name:?}: {refused}");
    }
    assert!(!f.stored_attachment(&digest_of(b"inside\n")).exists());
}

#[tokio::test]
async fn test_engine_start_removes_an_attachment_no_row_accounts_for() {
    let f = Fixture::new().await;
    let picture = png(3, 2, 0);
    f.upload("upload-1", "diagram.png", picture.clone()).await;
    let orphan = f.stored_attachment(&digest_of(b"left by a stop\n"));
    fs::write(&orphan, b"left by a stop\n").unwrap();

    let f = f.restart().await;

    assert!(!orphan.exists());
    assert_eq!(
        fs::read(f.stored_attachment(&digest_of(&picture))).unwrap(),
        picture
    );
    assert_eq!(f.attachment(&digest_of(&picture)).await.0, StatusCode::OK);
}

#[tokio::test]
async fn test_upload_repeat_returns_same_attachment() {
    let f = Fixture::new().await;
    let (_, first) = f
        .upload("upload-1", "notes.md", b"# Notes\n".to_vec())
        .await;

    let (status, repeated) = f
        .upload("upload-1", "notes.md", b"# Notes\n".to_vec())
        .await;
    let (other, refused) = f
        .upload("upload-1", "notes.md", b"# Other\n".to_vec())
        .await;

    assert_eq!(status, StatusCode::OK, "{repeated}");
    assert_eq!(repeated, first);
    assert_eq!(other, StatusCode::CONFLICT, "{refused}");
    assert!(!f.stored_attachment(&digest_of(b"# Other\n")).exists());
}

#[tokio::test]
async fn test_upload_refuses_a_picture_for_an_agent_that_said_it_takes_none() {
    let f = Fixture::new().await;
    let catalog = f.call("GET", "/v2/catalog", None).await.1;
    let mut harnesses = catalog["document"]["harnesses"].as_array().unwrap().clone();
    harnesses.push(json!({"id":"fixture-acp","label":"Fixture ACP","enabled":true,"vendor":"custom","protocol":"acp","executable":"/bin/echo",
        "arguments":[{"kind":"literal","value":"--acp"}],"capabilities":["structured_chat","streaming","resume"]}));
    f.ok(
        "POST",
        "/v2/catalog",
        json!({"expected_revision":catalog["revision"],"document":{"harnesses":harnesses}}),
    )
    .await;
    f.ok(
        "POST",
        "/v2/chats",
        json!({"id":"acp","project_id":"project","selection":{"mode":"explicit","profile_id":"fixture-acp"},"resources":small_resources()}),
    )
    .await;
    let picture = png(3, 2, 0);
    let upload = |operation: &'static str, bytes: Vec<u8>| {
        f.upload_into(
            "acp",
            operation,
            Some("diagram.png"),
            bytes,
            Some(OWNER_TOKEN),
        )
    };
    let (unknown, _) = upload("upload-1", picture.clone()).await;
    f.ok(
        "POST",
        "/v2/chats/acp/turns",
        json!({"id":"turn-1","text":"Look"}),
    )
    .await;
    f.settle_turn_with(
        "acp",
        "turn-1",
        &[
            json!({"kind":"acp_capabilities","data":{"protocol_version":1,"prompt_image":false}}),
            json!({"kind":"message","text":"Looked.","data":{}}),
        ],
    )
    .await;
    f.tick().await;

    let (refused, reason) = upload("upload-2", png(4, 2, 0)).await;
    let (notes, _) = upload("upload-3", b"# Notes\n".to_vec()).await;
    let (ceo, _) = f.upload("upload-4", "diagram.png", png(4, 2, 0)).await;

    assert_eq!(
        unknown,
        StatusCode::OK,
        "an agent that never connected is not refused"
    );
    assert_eq!(refused, StatusCode::BAD_REQUEST, "{reason}");
    assert_eq!(reason["error"], "this agent does not take pictures");
    assert_eq!(notes, StatusCode::OK, "text still goes to it");
    assert_eq!(
        ceo,
        StatusCode::OK,
        "a native harness keeps its own transport"
    );
}

#[tokio::test]
async fn test_upload_requires_the_owner_token() {
    let f = Fixture::new().await;

    for token in [None, Some(f.ceo_capability().await)] {
        let (status, _) = f
            .upload_as(
                "upload-1",
                Some("notes.md"),
                b"# Notes\n".to_vec(),
                token.as_deref(),
            )
            .await;

        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    assert!(!f.stored_attachment(&digest_of(b"# Notes\n")).exists());
}

#[tokio::test]
async fn test_attachment_read_returns_picture_with_digest() {
    let f = Fixture::new().await;
    let picture = png(3, 2, 16);
    let digest = digest_of(&picture);
    f.upload("upload-1", "diagram.png", picture.clone()).await;

    let (status, headers, body) = f.attachment(&digest).await;
    let (unknown, _, _) = f.attachment(&"0".repeat(64)).await;
    let (malformed, _, _) = f.attachment("not-a-digest").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, picture);
    for (name, value) in [
        ("content-type", "image/png"),
        ("x-goblins-sha256", digest.as_str()),
        ("x-goblins-image-width", "3"),
        ("x-goblins-image-height", "2"),
        ("x-content-type-options", "nosniff"),
    ] {
        assert_eq!(headers[name], value, "{name}");
    }
    assert_eq!(unknown, StatusCode::NOT_FOUND);
    assert_eq!(malformed, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn test_attachment_read_refuses_svg() {
    let f = Fixture::new().await;
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="3" height="2"/>"#.to_vec();
    let (_, uploaded) = f.upload("upload-1", "diagram.svg", svg.clone()).await;

    let (status, headers, _) = f.attachment(&digest_of(&svg)).await;

    assert_eq!(uploaded["attachment"]["kind"], "text");
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_ne!(headers.get("content-type").unwrap(), "image/svg+xml");
}

#[tokio::test]
async fn test_unused_upload_swept_after_a_day() {
    let f = Fixture::new().await;
    let picture = png(3, 2, 0);
    let (_, uploaded) = f.upload("upload-1", "diagram.png", picture.clone()).await;
    let created = uploaded["attachment"]["created_at_ms"].as_i64().unwrap();
    let stored = f.stored_attachment(&digest_of(&picture));

    f.application
        .attachments
        .sweep(created + DAY_MS - 1)
        .await
        .unwrap();
    let kept = stored.exists();
    f.application
        .attachments
        .sweep(created + DAY_MS + 1)
        .await
        .unwrap();

    assert!(kept);
    assert!(!stored.exists());
    assert_eq!(
        f.attachment(&digest_of(&picture)).await.0,
        StatusCode::NOT_FOUND
    );
}

impl Fixture {
    async fn uploaded(&self, operation: &str, name: &str, bytes: &[u8]) -> String {
        let (status, uploaded) = self.upload(operation, name, bytes.to_vec()).await;
        assert_eq!(status, StatusCode::OK, "{uploaded}");
        uploaded["attachment"]["id"].as_str().unwrap().to_owned()
    }

    async fn queue_files(&self, message: &str, attachments: &[&String]) -> (StatusCode, Value) {
        self.call(
            "POST",
            "/v2/chats/ceo/queue",
            Some(json!({"id":message,"text":"Read these","attachments":attachments})),
        )
        .await
    }

    async fn launched_files(&self, turn_id: &str) -> Vec<Value> {
        for _ in 0..20 {
            self.tick().await;
            let launched = fs::read_dir(self.root.path().join("state/chats"))
                .unwrap()
                .flat_map(|chat| fs::read_dir(chat.unwrap().path()).unwrap())
                .filter_map(|turn| fs::read(turn.unwrap().path().join("launch.json")).ok())
                .map(|bytes| serde_json::from_slice::<Value>(&bytes).unwrap())
                .find(|descriptor| descriptor["turn_id"] == turn_id);
            if let Some(descriptor) = launched {
                return descriptor["attachments"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
            }
        }
        panic!("the turn {turn_id} was never launched");
    }

    async fn sweep_long_after(&self) {
        self.application
            .attachments
            .sweep(goblins_core::state::now_ms() + 2 * DAY_MS)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn attached_answer_survives_restart_and_a_correction_is_a_new_turn() {
    let f = Fixture::new().await;
    f.start_ceo().await;
    let request = json!({"id":"layout","prompt":"Which layout?","choices":[]});
    let (status, _) = f.ceo_tool("goblins_ask_owner", request.clone()).await;
    assert_eq!(status, StatusCode::OK);
    let (_, listed) = f.call("GET", "/v2/questions", None).await;
    let id = listed["questions"][0]["id"].as_str().unwrap();
    let path = format!("/v2/projects/project/questions/{id}/answer");
    let picture = f.uploaded("example", "layout.png", &png(4, 3, 0)).await;
    let answer = json!({"kind":"custom","text":"The first layout"});
    let attached = json!({"answer":answer,"attachments":[picture]});
    f.ok("POST", &path, attached.clone()).await;
    let f = f.restart().await;
    f.ok("POST", &path, attached).await;
    let turn = format!("answer-{id}-1");
    let files = f.launched_files(&turn).await;
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["id"], picture);
    assert_eq!(files[0]["is_current"], true);
    f.settle_turn("ceo", &turn, "Noted.").await;

    let correction = json!({"expected_revision":1,"correction":"The second layout"});
    f.ok("POST", &path, correction.clone()).await;
    f.ok("POST", &path, correction).await;
    let next = format!("answer-{id}-2");
    let previous_files = f.launched_files(&next).await;
    assert!(
        previous_files
            .iter()
            .all(|file| file["is_current"] == false)
    );
    f.settle_turn("ceo", &next, "Changed.").await;
    let chat = f.application.chats.status("ceo").await.unwrap();
    let messages = chat
        .turns
        .iter()
        .filter(|turn| turn.id.starts_with("answer-"))
        .collect::<Vec<_>>();
    assert_eq!(messages.len(), 2);
    assert!(messages[0].text.contains("The first layout"));
    assert!(messages[1].text.contains("The second layout"));
    assert!(f.wakes().await.is_empty());
    f.ok(
        "POST",
        &path,
        json!({"expected_revision":2,"correction":"Use both layouts"}),
    )
    .await;
    for (tool, arguments) in [
        ("goblins_ask_owner", request),
        ("goblins_owner_decision", json!({"id":"layout"})),
    ] {
        let (status, reply) = f.ceo_tool(tool, arguments).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            reply,
            json!({
                "id":"layout", "answer":answer,
                "latest_correction":{"revision":3, "text":"Use both layouts"},
                "attachment_delivery":"queued_message"
            })
        );
    }
}

#[tokio::test]
async fn test_queue_keeps_attachments() {
    let f = Fixture::new().await;
    let picture = f.uploaded("upload-1", "diagram.png", &png(3, 2, 0)).await;
    let notes = f.uploaded("upload-2", "notes.md", b"# Notes\n").await;
    let unused = f.uploaded("upload-3", "spare.md", b"# Spare\n").await;

    let (status, queued) = f.queue_files("message-1", &[&picture, &notes]).await;
    let (again, repeated) = f.queue_files("message-1", &[&picture, &notes]).await;
    let (other, refused) = f.queue_files("message-1", &[&picture]).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{queued}");
    assert_eq!((again, &repeated), (StatusCode::ACCEPTED, &queued));
    assert_eq!(other, StatusCode::CONFLICT, "{refused}");

    let f = f.restart().await;
    f.sweep_long_after().await;

    let chat = f.application.chats.status("ceo").await.unwrap();
    assert_eq!(
        chat.message_queue[0].attachments,
        [picture.clone(), notes.clone()]
    );
    assert!(f.stored_attachment(&picture).exists());
    assert!(f.stored_attachment(&notes).exists());
    assert!(
        !f.stored_attachment(&unused).exists(),
        "an unused upload is still swept"
    );

    let files = f.launched_files("message-1").await;
    f.sweep_long_after().await;

    let given: Vec<_> = files
        .iter()
        .map(|file| {
            (
                file["id"].as_str().unwrap(),
                file["name"].as_str().unwrap(),
                file["media_type"].as_str(),
                file["is_current"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        given,
        [
            (picture.as_str(), "diagram.png", Some("image/png"), true),
            (notes.as_str(), "notes.md", Some("text/plain"), true),
        ]
    );
    assert!(
        f.stored_attachment(&picture).exists(),
        "a sent file is kept"
    );

    f.settle_turn("ceo", "message-1", "Read.").await;
    f.tick().await;
    f.ok(
        "POST",
        "/v2/chats/ceo/turns",
        json!({"id":"turn-2","text":"And again"}),
    )
    .await;
    let earlier = f.launched_files("turn-2").await;

    assert_eq!(earlier.len(), 2, "{earlier:?}");
    assert!(
        earlier.iter().all(|file| file["is_current"] == false),
        "{earlier:?}"
    );
}

#[tokio::test]
async fn test_a_chat_goes_on_after_files_it_sent_earlier_are_lost() {
    let f = Fixture::new().await;
    let picture = f.uploaded("upload-1", "diagram.png", &png(3, 2, 0)).await;
    let notes = f.uploaded("upload-2", "notes.md", b"# Notes\n").await;
    let kept = f.uploaded("upload-3", "kept.png", &png(4, 2, 0)).await;
    let (status, queued) = f.queue_files("message-1", &[&picture, &notes, &kept]).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{queued}");
    assert_eq!(f.launched_files("message-1").await.len(), 3);
    f.settle_turn("ceo", "message-1", "Read.").await;
    f.tick().await;
    fs::remove_file(f.stored_attachment(&picture)).unwrap();
    fs::remove_file(f.stored_attachment(&notes)).unwrap();

    f.ok(
        "POST",
        "/v2/chats/ceo/turns",
        json!({"id":"turn-2","text":"And again"}),
    )
    .await;
    let earlier = f.launched_files("turn-2").await;

    assert_eq!(earlier.len(), 1, "{earlier:?}");
    assert_eq!(earlier[0]["id"], kept);
    assert_eq!(earlier[0]["media_type"], "image/png");
}

#[tokio::test]
async fn test_queue_forgets_the_files_of_a_cancelled_message() {
    let f = Fixture::new().await;
    let notes = f.uploaded("upload-1", "notes.md", b"# Notes\n").await;
    let (status, queued) = f.queue_files("message-1", &[&notes]).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{queued}");

    f.ok(
        "POST",
        "/v2/chats/ceo/queue/message-1",
        json!({"action":"cancel","expected_revision":1}),
    )
    .await;
    f.sweep_long_after().await;

    assert!(!f.stored_attachment(&notes).exists());
}

#[tokio::test]
async fn test_queue_refuses_unknown_attachment() {
    let f = Fixture::new().await;
    let notes = f.uploaded("upload-1", "notes.md", b"# Notes\n").await;
    let mut nine = Vec::new();
    for number in 0..9 {
        nine.push(
            f.uploaded(&format!("upload-{}", number + 2), "n.md", &[b'a' + number])
                .await,
        );
    }

    for attachments in [
        vec!["0".repeat(64)],
        vec!["not-a-digest".to_owned()],
        vec![notes.clone(), notes.clone()],
        nine,
    ] {
        for route in ["queue", "turns"] {
            let (status, refused) = f
                .call(
                    "POST",
                    &format!("/v2/chats/ceo/{route}"),
                    Some(json!({"id":"message-1","text":"Read these","attachments":attachments})),
                )
                .await;

            assert_eq!(
                status,
                StatusCode::BAD_REQUEST,
                "{route} {attachments:?}: {refused}"
            );
        }
    }
    let chat = f.application.chats.status("ceo").await.unwrap();
    assert!(chat.message_queue.is_empty() && chat.turns.is_empty());
}

#[tokio::test]
async fn test_turn_refuses_attachment_from_other_project() {
    let f = Fixture::new().await;
    let elsewhere = f
        .application
        .attachments
        .upload("ceo", "other", "upload-1", "notes.md", b"# Theirs\n")
        .await
        .unwrap()
        .id;

    for route in ["queue", "turns"] {
        let (status, refused) = f
            .call(
                "POST",
                &format!("/v2/chats/ceo/{route}"),
                Some(json!({"id":"message-1","text":"Read this","attachments":[elsewhere]})),
            )
            .await;

        assert_eq!(status, StatusCode::BAD_REQUEST, "{route}: {refused}");
    }
    let chat = f.application.chats.status("ceo").await.unwrap();
    assert!(chat.message_queue.is_empty() && chat.turns.is_empty());
}

#[tokio::test]
async fn new_work_needs_a_request_specific_catalog_read_and_one_reason() {
    let f = Fixture::new().await;
    let mut request = json!({"id":"inventory","plan":plan("inventory")});
    let tool = "goblins_propose_graph";

    let (status, _) = f.ceo_tool(tool, request.clone()).await;
    assert!(!status.is_success());
    let (status, catalog) = f
        .ceo_tool("goblins_playbooks", json!({"id":"inventory"}))
        .await;
    assert_eq!(status, StatusCode::OK, "{catalog}");
    request["catalog_revision"] = catalog["catalog_revision"].clone();
    for reason in [
        json!(null),
        json!(" "),
        json!("two\nlines"),
        json!("x".repeat(513)),
    ] {
        request["reason"] = reason;
        assert!(!f.ceo_tool(tool, request.clone()).await.0.is_success());
    }
    request["reason"] = json!("A read-only inventory needs no build or audit.");
    request["id"] = json!("another");
    assert!(!f.ceo_tool(tool, request.clone()).await.0.is_success());
    request["id"] = json!("inventory");
    request["plan"]["nodes"][0]["task"]["instruction"] = json!("List the shipped manuals.");
    let (status, answer) = f.ceo_tool(tool, request.clone()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer, f.ceo_tool(tool, request.clone()).await.1);
    let id = answer["proposal_id"].as_str().unwrap();
    let saved = f
        .call("GET", &format!("/v2/portfolio/proposals/{id}"), None)
        .await
        .1;
    let choice = &saved["proposal"]["choice"];
    assert!(choice["playbook_id"].is_null());
    assert_eq!(choice["reason"], request["reason"]);
    assert_eq!(choice["catalog_revision"], catalog["catalog_revision"]);
    request["reason"] = json!("Changed reason.");
    assert!(!f.ceo_tool(tool, request).await.0.is_success());
    assert!(f.plans().await.is_empty());
}

#[tokio::test]
async fn scripted_ceo_matches_unlabelled_requests_using_the_catalog_guidance() {
    let f = Fixture::new().await;
    for (index, (objective, expected)) in [
        ("Rework the settings screen.", "design-work"),
        (
            "The export button is broken. Also cover empty exports.",
            "bug-fix",
        ),
        ("Add a new capability for importing orders.", "new-feature"),
        ("Give me an audit of sign-in.", "security-review"),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("request-{index}");
        let (_, catalog) = f.ceo_tool("goblins_playbooks", json!({"id":id})).await;
        let entry = catalog["playbooks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| {
                let guidance = entry["when_to_use"].as_str().unwrap().to_lowercase();
                ["screen", "broken", "new capability", "audit"]
                    .iter()
                    .any(|term| objective.contains(term) && guidance.contains(term))
            })
            .unwrap();
        let mut stages = json!({});
        for stage in entry["stages"].as_array().unwrap() {
            stages[stage["id"].as_str().unwrap()] = json!({"touches":["src"],
                "assignment":{"choice":"new","reason":"No running quest covers this change."}});
        }
        let request = json!({"id":id,"catalog_revision":catalog["catalog_revision"],"stages":stages,
            "reason":entry["when_to_use"],"playbook_id":entry["id"],"project_id":"project","objective":objective});

        let (status, answer) = f.ceo_tool("goblins_propose_playbook", request).await;

        assert_eq!(status, StatusCode::OK, "{answer}");
        let proposal = answer["proposal_id"].as_str().unwrap();
        let saved = f
            .call("GET", &format!("/v2/portfolio/proposals/{proposal}"), None)
            .await
            .1;
        assert_eq!(saved["proposal"]["choice"]["playbook_id"], expected);
        for node in saved["proposal"]["spec"]["nodes"].as_array().unwrap() {
            assert_eq!(node["task"]["touches"], json!(["src"]));
            assert_eq!(node["assignment"]["choice"], "new");
            if expected == "bug-fix" {
                assert!(
                    node["task"]["instruction"]
                        .as_str()
                        .unwrap()
                        .contains(objective)
                );
            }
        }
        assert_eq!(saved["proposal"]["choice"]["reason"], entry["when_to_use"]);
        assert_eq!(saved["proposal"]["state"], "pending");
        assert_eq!(
            saved["proposal"]["spec"]["nodes"].as_array().unwrap().len(),
            entry["stages"].as_array().unwrap().len()
        );
    }
    assert!(f.plans().await.is_empty());
}
