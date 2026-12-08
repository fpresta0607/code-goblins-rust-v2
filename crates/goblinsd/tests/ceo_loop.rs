//! The CEO loop through the composed controller: a proposal, the owner's
//! answer and what the assigned CEO is told. Herdr and the agent are isolated
//! protocol fixtures; no provider, account or network is used.
#![cfg(unix)]

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use goblins_core::{resources::ResourcePolicy, session::SessionService, workflow::WorkflowService};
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
    json!({"id":id,"title":"Proposed work","max_active":1,"nodes":[{"id":"work","task":{
        "project_id":"project","title":"Build the fixture feature","instruction":"Implement the fixture change.",
        "worker":agent,"reviewer":agent,"gate":{"argv":["/bin/true"],"resources":small_resources()}}}]})
}

struct Fixture {
    root: TempDir,
    app: Router,
}

impl Fixture {
    /// A registered Git project with an assigned CEO conversation.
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
        let service = SessionService::open(
            &root.path().join("state"),
            &hc,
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
        let app = router(Control {
            app: application,
            sessions: service.clone(),
            workflows: WorkflowService::open(service).await.unwrap(),
            connection: ConnectionInfo {
                protocol_version: 1,
                address: HOST.parse().unwrap(),
                instance: OWNER_TOKEN.into(),
                pid: 1,
            },
            stopping: Arc::new(AtomicBool::new(false)),
            ui_dist: None,
        });
        let fixture = Self { root, app };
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

    fn ceo_capability(&self) -> String {
        let descriptor: Value = serde_json::from_slice(
            &fs::read(self.root.path().join("state/bridges/ceo/bridge.json")).unwrap(),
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
            Some(("Authorization", format!("Bearer {}", self.ceo_capability()))),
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
        for credential in [None, Some(("X-Goblins-Token", f.ceo_capability()))] {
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
