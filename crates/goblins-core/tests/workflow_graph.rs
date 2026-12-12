#![cfg(unix)]

use goblins_core::{
    resources::{ResourcePolicy, ResourceRequest},
    session::{SessionSendRequest, SessionService, SessionStartRequest},
    workflow::{
        WorkflowAction, WorkflowError, WorkflowNodeRecord, WorkflowNodeSpec, WorkflowNodeState,
        WorkflowRecord, WorkflowService, WorkflowSpec, WorkflowState, validate_spec,
    },
};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

// Durable protocol peer only. It never executes a command, launches Herdr, or
// contacts a provider; tests explicitly set each invocation's observed outcome.
const PEER: &str = r#"#!/usr/bin/python3
import json, os, sys
from pathlib import Path
# SessionService passes <fixture root>/<state directory>/herdr explicitly.
root = Path(os.environ['XDG_STATE_HOME']).parent.parent
state_path = root / 'terminals.json'
methods = ['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
def state():
    return json.loads(state_path.read_text()) if state_path.exists() else {}
def save(value):
    state_path.write_text(json.dumps(value))
for line in sys.stdin:
    req = json.loads(line)
    method = req['method']; p = req.get('params',{})
    with (root / 'calls.jsonl').open('a') as f: f.write(json.dumps(req)+'\n')
    if method == 'hello':
        result = {'generation':1,'version':'0.1.23','core':{'id':'workflow-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
    elif method == 'terminal.run':
        terms = state(); address = 't'+str(len(terms)+1)
        result = {'address':address,'name':p['name'],'state':'live','labels':p['labels'],'argv':p['argv'],'cwd':p['cwd'],'pid':1234,'exit_code':None,'reason':None,'status':None,'turn':0,'reported':False}
        terms[address] = result; save(terms)
    elif method == 'terminal.get': result = state()[p['terminal']]
    elif method == 'terminal.list':
        result = {'terminals':[t for t in state().values() if all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
    elif method == 'terminal.kill':
        terms=state(); result=terms[p['terminal']]
        result.update(state='finished',pid=None,exit_code=None,reason='killed'); save(terms)
    else:
        print(json.dumps({'jsonrpc':'2.0','id':req['id'],'error':{'code':-32601,'message':'unknown method'}}), flush=True); continue
    print(json.dumps({'jsonrpc':'2.0','id':req['id'],'result':result}), flush=True)
"#;

struct Fixture {
    root: tempfile::TempDir,
    executable: PathBuf,
    state_dir: PathBuf,
}

fn peer_executable() -> PathBuf {
    static PEER_DIRECTORY: OnceLock<tempfile::TempDir> = OnceLock::new();
    let directory = PEER_DIRECTORY.get_or_init(|| {
        let directory = tempfile::Builder::new()
            .prefix("goblins-workflow-peer-")
            .tempdir()
            .unwrap();
        let executable = directory.path().join("hc-fixture");
        fs::write(&executable, PEER).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();
        directory
    });
    // Initialize before the first service probe or peer fork; never rewrite
    // an executable while another test might inherit its writable descriptor.
    directory.path().join("hc-fixture")
}

impl Fixture {
    fn new() -> Self {
        let executable = peer_executable();
        let root = tempfile::tempdir().unwrap();
        let state_dir = root.path().join("state");
        Self {
            root,
            executable,
            state_dir,
        }
    }

    async fn open(&self) -> (Arc<SessionService>, Arc<WorkflowService>) {
        let policy = ResourcePolicy {
            host_memory_reserve_bytes: 0,
            host_memory_reserve_percent: 0,
            max_concurrent_jobs: 128,
            disk_floor_bytes: 0,
            cpu_slot_budget: Some(128),
            ..ResourcePolicy::default()
        };
        let sessions =
            SessionService::open(&self.state_dir, &self.executable, "workflow-test", policy)
                .await
                .unwrap();
        let workflows = WorkflowService::open(sessions.clone()).await.unwrap();
        (sessions, workflows)
    }

    fn node(&self, id: &str, dependencies: &[&str]) -> WorkflowNodeSpec {
        execution(id, dependencies, self.root.path())
    }

    fn finish(&self, session_id: &str, exit_code: Option<i64>) {
        let path = self.root.path().join("terminals.json");
        let mut terminals: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let terminal = terminals
            .as_object_mut()
            .unwrap()
            .values_mut()
            .find(|terminal| terminal["labels"]["goblins.session"] == session_id)
            .unwrap();
        terminal["state"] = json!("finished");
        terminal["pid"] = Value::Null;
        terminal["exit_code"] = json!(exit_code);
        terminal["reason"] = json!("exited");
        fs::write(path, serde_json::to_vec(&terminals).unwrap()).unwrap();
    }

    fn launches(&self) -> usize {
        fs::read_to_string(self.root.path().join("calls.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|request| request["method"] == "terminal.run")
            .count()
    }
}

fn execution(id: &str, dependencies: &[&str], cwd: &Path) -> WorkflowNodeSpec {
    WorkflowNodeSpec {
        id: id.into(),
        depends_on: dependencies.iter().map(|value| (*value).into()).collect(),
        action: WorkflowAction::Session {
            cwd: cwd.to_owned(),
            argv: vec!["/bin/true".into(), "private-prompt-marker".into()],
            resources: ResourceRequest {
                memory_bytes: 1024,
                disk_bytes: 0,
                ..ResourceRequest::default()
            },
            priority: 0,
        },
    }
}

fn graph(nodes: Vec<WorkflowNodeSpec>) -> WorkflowSpec {
    WorkflowSpec {
        title: Some("Development graph".into()),
        nodes,
    }
}

fn approval(id: &str, dependencies: &[&str]) -> WorkflowNodeSpec {
    WorkflowNodeSpec {
        id: id.into(),
        depends_on: dependencies.iter().map(|value| (*value).into()).collect(),
        action: WorkflowAction::Approval {
            message: "Approve this candidate before the next stage".into(),
        },
    }
}

fn node<'a>(record: &'a WorkflowRecord, id: &str) -> &'a WorkflowNodeRecord {
    record.nodes.iter().find(|node| node.id == id).unwrap()
}

#[test]
fn malformed_graphs_are_rejected_before_dispatch() {
    let cwd = Path::new("/tmp");
    for mut spec in [
        graph(vec![]),
        graph(vec![execution("a", &[], cwd), execution("a", &[], cwd)]),
        graph(vec![execution("a", &["missing"], cwd)]),
        graph(vec![execution("a", &["a"], cwd)]),
        graph(vec![
            execution("a", &["b"], cwd),
            execution("b", &["a"], cwd),
        ]),
        graph(vec![
            execution("a", &[], cwd),
            execution("b", &["a", "a"], cwd),
        ]),
        graph(
            (0..129)
                .map(|i| execution(&format!("node{i}"), &[], cwd))
                .collect(),
        ),
        graph(vec![execution("bad/id", &[], cwd)]),
        graph(vec![execution(".", &[], cwd)]),
        graph(vec![execution("..", &[], cwd)]),
    ] {
        assert!(matches!(
            validate_spec(&mut spec),
            Err(WorkflowError::Invalid(_))
        ));
    }
}

#[test]
fn validation_canonicalizes_order_without_changing_dependencies() {
    let mut spec = graph(vec![
        approval("c", &["b", "a"]),
        approval("b", &[]),
        approval("a", &[]),
    ]);
    validate_spec(&mut spec).unwrap();
    assert_eq!(
        spec.nodes
            .iter()
            .map(|node| node.id.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "c"]
    );
    assert_eq!(spec.nodes[2].depends_on, ["a", "b"]);
}

#[tokio::test]
async fn every_project_and_executable_is_validated_before_any_node_is_accepted() {
    let fixture = Fixture::new();
    let (sessions, workflows) = fixture.open().await;
    let spec = graph(vec![
        fixture.node("valid", &[]),
        execution("invalid", &["valid"], &fixture.root.path().join("missing")),
    ]);
    assert!(matches!(
        workflows.submit("bad", spec).await,
        Err(WorkflowError::Invalid(_))
    ));
    assert!(workflows.list().await.unwrap().is_empty());
    assert!(sessions.list().await.unwrap().is_empty());
    assert_eq!(fixture.launches(), 0);
}

#[tokio::test]
async fn dependency_ready_nodes_only_enter_the_authoritative_session_queue() {
    let fixture = Fixture::new();
    let (sessions, workflows) = fixture.open().await;
    workflows
        .submit(
            "build",
            graph(vec![
                fixture.node("implement", &[]),
                fixture.node("review", &["implement"]),
            ]),
        )
        .await
        .unwrap();
    workflows.tick().await.unwrap();
    let record = workflows.status("build").await.unwrap();
    assert_eq!(node(&record, "implement").state, WorkflowNodeState::Queued);
    assert_eq!(node(&record, "review").state, WorkflowNodeState::Pending);
    assert_eq!(sessions.list().await.unwrap().len(), 1);
    assert_eq!(
        fixture.launches(),
        0,
        "only SessionService::tick can launch"
    );
    assert!(
        !serde_json::to_string(&record)
            .unwrap()
            .contains("private-prompt-marker")
    );
}

#[tokio::test]
async fn approval_is_explicit_and_zero_exit_is_only_invocation_success() {
    let fixture = Fixture::new();
    let (sessions, workflows) = fixture.open().await;
    workflows
        .submit(
            "candidate",
            graph(vec![
                fixture.node("implement", &[]),
                approval("approval", &["implement"]),
                fixture.node("review", &["approval"]),
            ]),
        )
        .await
        .unwrap();
    assert!(workflows.approve("candidate", "approval").await.is_err());
    workflows.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let current = workflows.status("candidate").await.unwrap();
    fixture.finish(
        node(&current, "implement").session_id.as_deref().unwrap(),
        Some(0),
    );
    sessions.tick().await.unwrap();
    workflows.tick().await.unwrap();
    let paused = workflows.status("candidate").await.unwrap();
    assert_eq!(paused.state, WorkflowState::WaitingApproval);
    assert_eq!(
        node(&paused, "approval").state,
        WorkflowNodeState::AwaitingApproval
    );
    assert_eq!(sessions.list().await.unwrap().len(), 1);
    workflows.approve("candidate", "approval").await.unwrap();
    workflows.approve("candidate", "approval").await.unwrap();
    workflows.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let current = workflows.status("candidate").await.unwrap();
    fixture.finish(
        node(&current, "review").session_id.as_deref().unwrap(),
        Some(0),
    );
    sessions.tick().await.unwrap();
    workflows.tick().await.unwrap();
    let done = workflows.status("candidate").await.unwrap();
    assert_eq!(done.state, WorkflowState::Succeeded);
    assert_eq!(done.verification, "not_run");
    assert_eq!(fixture.launches(), 2);
}

#[tokio::test]
async fn nonzero_and_unknown_exit_block_all_downstream_nodes() {
    for exit_code in [Some(17), None] {
        let fixture = Fixture::new();
        let (sessions, workflows) = fixture.open().await;
        workflows
            .submit(
                "failure",
                graph(vec![
                    fixture.node("z-build", &[]),
                    fixture.node("m-review", &["z-build"]),
                    fixture.node("a-deliver", &["m-review"]),
                ]),
            )
            .await
            .unwrap();
        workflows.tick().await.unwrap();
        sessions.tick().await.unwrap();
        let current = workflows.status("failure").await.unwrap();
        fixture.finish(
            node(&current, "z-build").session_id.as_deref().unwrap(),
            exit_code,
        );
        sessions.tick().await.unwrap();
        workflows.tick().await.unwrap();
        let failed = workflows.status("failure").await.unwrap();
        assert_eq!(failed.state, WorkflowState::Failed);
        assert_eq!(node(&failed, "z-build").state, WorkflowNodeState::Failed);
        assert_eq!(node(&failed, "m-review").state, WorkflowNodeState::Blocked);
        assert_eq!(node(&failed, "a-deliver").state, WorkflowNodeState::Blocked);
        assert_eq!(sessions.list().await.unwrap().len(), 1);
        assert_eq!(fixture.launches(), 1);
    }
}

#[tokio::test]
async fn shutdown_refuses_new_workflows_and_preserves_pending_nodes() {
    let fixture = Fixture::new();
    let (sessions, workflows) = fixture.open().await;
    let spec = graph(vec![fixture.node("task", &[])]);
    workflows.submit("prior", spec.clone()).await.unwrap();

    sessions.store.shutdown.cancel();
    workflows.tick().await.unwrap();
    let refused = workflows.submit("late", spec).await;

    assert_eq!(
        workflows.status("prior").await.unwrap().nodes[0].state,
        WorkflowNodeState::Pending
    );
    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("engine is stopping")
    );
    assert!(workflows.status("late").await.is_err());
    drop(workflows);
    drop(sessions);
    let (sessions, workflows) = fixture.open().await;
    workflows.tick().await.unwrap();
    sessions.tick().await.unwrap();
    workflows.tick().await.unwrap();
    sessions.tick().await.unwrap();
    assert_eq!(fixture.launches(), 1);
}

#[tokio::test]
async fn repeated_submit_and_restart_keep_exact_child_identity_without_relaunch() {
    let fixture = Fixture::new();
    let (sessions, workflows) = fixture.open().await;
    let spec = graph(vec![fixture.node("task", &[])]);
    let first = workflows.submit("persistent", spec.clone()).await.unwrap();
    let duplicate = workflows.submit("persistent", spec.clone()).await.unwrap();
    assert_eq!(first.nodes, duplicate.nodes);
    workflows.tick().await.unwrap();
    sessions.tick().await.unwrap();
    assert_eq!(
        fixture.launches(),
        1,
        "{:?}",
        sessions.list().await.unwrap()
    );
    drop(workflows);
    drop(sessions);
    let (sessions, workflows) = fixture.open().await;
    let recovered = workflows.submit("persistent", spec).await.unwrap();
    assert_eq!(
        node(&first, "task").session_id,
        node(&recovered, "task").session_id
    );
    workflows.tick().await.unwrap();
    sessions.tick().await.unwrap();
    workflows.tick().await.unwrap();
    assert_eq!(fixture.launches(), 1);
    assert_eq!(sessions.list().await.unwrap().len(), 1);
}

#[tokio::test]
async fn crash_after_child_enqueue_before_graph_ack_recovers_the_same_session() {
    let fixture = Fixture::new();
    let (sessions, workflows) = fixture.open().await;
    workflows
        .submit("crash", graph(vec![fixture.node("task", &[])]))
        .await
        .unwrap();
    workflows.tick().await.unwrap();
    let first = workflows.status("crash").await.unwrap();
    assert_eq!(sessions.list().await.unwrap().len(), 1);
    drop(workflows);
    drop(sessions);
    // Restore the valid earlier crash checkpoint: graph dispatch intent was
    // committed, child enqueue committed, but graph acknowledgment was lost.
    let connection = rusqlite::Connection::open(fixture.state_dir.join("state.sqlite3")).unwrap();
    let mut checkpoint = first.clone();
    checkpoint.nodes[0].state = WorkflowNodeState::Dispatching;
    connection
        .execute(
            "UPDATE workflows SET record=?1 WHERE id='crash'",
            [serde_json::to_string(&checkpoint).unwrap()],
        )
        .unwrap();
    drop(connection);
    let (sessions, workflows) = fixture.open().await;
    workflows.tick().await.unwrap();
    sessions.tick().await.unwrap();
    assert_eq!(sessions.list().await.unwrap().len(), 1);
    assert_eq!(fixture.launches(), 1);
    assert_eq!(
        workflows.status("crash").await.unwrap().nodes[0].session_id,
        first.nodes[0].session_id
    );
}

#[tokio::test]
async fn duplicate_graph_id_with_changed_content_conflicts_and_other_graph_has_new_children() {
    let fixture = Fixture::new();
    let (_sessions, workflows) = fixture.open().await;
    let spec = graph(vec![fixture.node("task", &[])]);
    let first = workflows.submit("one", spec.clone()).await.unwrap();
    let second = workflows.submit("two", spec.clone()).await.unwrap();
    assert_ne!(first.nodes[0].session_id, second.nodes[0].session_id);
    let changed = WorkflowSpec {
        title: Some("Different intent".into()),
        ..spec
    };
    assert!(matches!(
        workflows.submit("one", changed).await,
        Err(WorkflowError::Conflict(_))
    ));
}

#[tokio::test]
async fn cancelling_before_dispatch_never_creates_child_sessions() {
    let fixture = Fixture::new();
    let (sessions, workflows) = fixture.open().await;
    workflows
        .submit(
            "cancel",
            graph(vec![
                fixture.node("task", &[]),
                approval("approval", &["task"]),
            ]),
        )
        .await
        .unwrap();
    assert_eq!(
        workflows.cancel("cancel").await.unwrap().state,
        WorkflowState::Cancelled
    );
    workflows.tick().await.unwrap();
    sessions.tick().await.unwrap();
    assert_eq!(
        workflows.cancel("cancel").await.unwrap().state,
        WorkflowState::Cancelled
    );
    assert!(workflows.approve("cancel", "approval").await.is_err());
    assert!(sessions.list().await.unwrap().is_empty());
    assert_eq!(fixture.launches(), 0);
}

#[tokio::test]
async fn cancelling_queued_child_uses_session_cancel_and_blocks_dependents() {
    let fixture = Fixture::new();
    let (sessions, workflows) = fixture.open().await;
    workflows
        .submit(
            "cancel",
            graph(vec![
                fixture.node("task", &[]),
                fixture.node("dependent", &["task"]),
            ]),
        )
        .await
        .unwrap();
    workflows.tick().await.unwrap();
    let cancelled = workflows.cancel("cancel").await.unwrap();
    assert_eq!(cancelled.state, WorkflowState::Cancelled);
    sessions.tick().await.unwrap();
    assert_eq!(sessions.list().await.unwrap()[0].launch_state, "cancelled");
    assert_eq!(fixture.launches(), 0);
}

#[tokio::test]
async fn cancelling_running_child_stops_that_session_without_starting_dependents() {
    let fixture = Fixture::new();
    let (sessions, workflows) = fixture.open().await;
    workflows
        .submit(
            "cancel",
            graph(vec![
                fixture.node("task", &[]),
                fixture.node("dependent", &["task"]),
            ]),
        )
        .await
        .unwrap();
    workflows.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let cancelled = workflows.cancel("cancel").await.unwrap();
    assert_eq!(cancelled.state, WorkflowState::Cancelled);
    workflows.tick().await.unwrap();
    sessions.tick().await.unwrap();
    assert_eq!(fixture.launches(), 1);
    assert_eq!(sessions.list().await.unwrap().len(), 1);
    assert!(!sessions.list().await.unwrap()[0].reservation_held);
}

#[tokio::test]
async fn an_exposed_child_id_cannot_substitute_another_command_or_receive_its_cancellation() {
    let fixture = Fixture::new();
    let (sessions, workflows) = fixture.open().await;
    let record = workflows
        .submit(
            "bound-request",
            graph(vec![
                fixture.node("task", &[]),
                fixture.node("dependent", &["task"]),
            ]),
        )
        .await
        .unwrap();
    let child = node(&record, "task").session_id.clone().unwrap();
    sessions
        .start(SessionStartRequest {
            id: child.clone(),
            cwd: fixture.root.path().to_owned(),
            argv: vec!["/bin/true".into(), "substituted-command".into()],
            resources: ResourceRequest {
                memory_bytes: 1024,
                disk_bytes: 0,
                ..ResourceRequest::default()
            },
            priority: 0,
        })
        .await
        .unwrap();
    sessions.tick().await.unwrap();
    workflows.tick().await.unwrap();
    let held = workflows.status("bound-request").await.unwrap();
    assert_eq!(held.state, WorkflowState::NeedsAttention);
    assert_eq!(node(&held, "dependent").state, WorkflowNodeState::Pending);
    let cancelled = workflows.cancel("bound-request").await.unwrap();
    assert_eq!(cancelled.state, WorkflowState::Cancelling);
    assert_eq!(
        sessions.status(&child).await.unwrap().launch_state,
        "running"
    );
    assert!(
        !fs::read_to_string(fixture.root.path().join("calls.jsonl"))
            .unwrap()
            .contains("terminal.kill")
    );
    fixture.finish(&child, Some(0));
    sessions.tick().await.unwrap();
    workflows.tick().await.unwrap();
    assert_ne!(
        workflows.status("bound-request").await.unwrap().state,
        WorkflowState::Succeeded
    );
}

#[tokio::test]
async fn unresolved_input_operation_blocks_dependency_even_after_zero_exit() {
    let fixture = Fixture::new();
    let (sessions, workflows) = fixture.open().await;
    let record = workflows
        .submit(
            "uncertain-input",
            graph(vec![
                fixture.node("task", &[]),
                fixture.node("dependent", &["task"]),
            ]),
        )
        .await
        .unwrap();
    workflows.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let child = node(&record, "task").session_id.as_deref().unwrap();
    assert!(
        sessions
            .send(
                child,
                SessionSendRequest {
                    operation_id: "uncertain-steer".into(),
                    text: "steering input".into()
                }
            )
            .await
            .is_err()
    );
    fixture.finish(child, Some(0));
    sessions.tick().await.unwrap();
    workflows.tick().await.unwrap();
    let held = workflows.status("uncertain-input").await.unwrap();
    assert_eq!(held.state, WorkflowState::NeedsAttention);
    assert_eq!(node(&held, "task").exit_code, Some(0));
    assert_eq!(node(&held, "task").state, WorkflowNodeState::Uncertain);
    assert_eq!(node(&held, "dependent").state, WorkflowNodeState::Pending);
    assert_eq!(sessions.list().await.unwrap().len(), 1);
}
