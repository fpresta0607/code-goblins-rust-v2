#![cfg(target_os = "linux")]

use goblins_core::{
    resources::{EnforcementMode, ResourcePolicy, ResourceRequest, WaitCode},
    session::{
        SessionActionRequest, SessionError, SessionSendRequest, SessionService, SessionStartRequest,
    },
};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{Arc, OnceLock},
};
use tempfile::TempDir;

// Persistent protocol peer: each hc transport exits independently while its
// JSON terminal registry survives, just as Goblins must treat a live core.
// No terminal program or model provider is started by this fixture.
const PEER: &str = r#"#!/usr/bin/python3
import json, os, sys, fcntl
from pathlib import Path
# SessionService passes <fixture root>/<state directory>/herdr explicitly.
root = Path(os.environ['XDG_STATE_HOME']).parent.parent
methods = ['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
def emit(req, result=None, error=None):
    value={'jsonrpc':'2.0','id':req['id']}
    value['error' if error else 'result'] = error or result
    sys.stdout.write(json.dumps(value)+'\n'); sys.stdout.flush()
for line in sys.stdin:
    req=json.loads(line); method=req['method']; p=req['params']
    with (root/'requests.jsonl').open('a') as log:
        log.write(json.dumps(req)+'\n')
    with (root/'runtime.lock').open('a') as lock:
        fcntl.flock(lock,fcntl.LOCK_EX)
        cfg=json.loads((root/'config.json').read_text())
        state=json.loads((root/'runtime.json').read_text())
        error=None
        if method=='hello':
            result={'generation':1,'version':'0.1.23','core':{'id':cfg.get('core_id','core-1'),'name':'fixture'},'framed':False,'methods':methods,'features':[]}
        elif method=='terminal.run':
            result={'address':'t'+str(state['next']),'name':p['name'],'state':'live','argv':p['argv'],'cwd':p['cwd'],'labels':p['labels'],'pid':1000+state['next'],'exit_code':None,'reason':None,'status':{'state':'idle'},'turn':0,'reported':True}
            state['next']+=1; state['terminals'].append(result)
        elif method=='terminal.list':
            terminals=[t for t in state['terminals'] if (p.get('all') or t['state']=='live') and all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())]
            result={'terminals':terminals,'hidden_finished':0,'machines':[]}
        elif method in ['terminal.get','terminal.kill']:
            result=next((t for t in state['terminals'] if t['address']==p['terminal']),None)
            if result is None:
                error={'code':-32000,'message':'no terminal','data':{'kind':'not_found'}}
            elif method=='terminal.kill':
                result.update(state='finished',pid=None,reason='killed',exit_code=None,status=None)
                state['kills'].append(p['terminal'])
        elif method=='terminal.send':
            state['sends'].append({'terminal':p['terminal'],'text':p['text']})
            result={'status':'idle','turn':len(state['sends']),'started':True}
        elif method=='terminal.interrupt':
            state['interrupts'].append(p['terminal'])
            result={'outcome':'stopped','key':'esc'}
        elif method=='terminal.read':
            result={'text':'fixture output','complete':True,'how':'history'}
        else:
            error={'code':-32601,'message':'unimplemented fixture method','data':{'kind':'not_found'}}
            result=None
        temporary=root/'runtime.tmp'
        temporary.write_text(json.dumps(state)); os.replace(temporary,root/'runtime.json')
    if cfg.get('lose_reply')==method:
        sys.stderr.write('reply lost after mutation\n'); sys.stderr.flush(); sys.exit(9)
    emit(req,result,error)
"#;

struct Fixture {
    root: TempDir,
    executable: PathBuf,
    state_dir: PathBuf,
    project: PathBuf,
}

fn peer_executable() -> PathBuf {
    static PEER_DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = PEER_DIRECTORY.get_or_init(|| {
        let directory = tempfile::Builder::new()
            .prefix("goblins-session-peer-")
            .tempdir()
            .unwrap();
        let executable = directory.path().join("hc-fixture");
        fs::write(&executable, PEER).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();
        directory
    });
    // Close the only executable writer before any peer or service probe can
    // fork. Per-test configuration stays outside this immutable executable.
    directory.path().join("hc-fixture")
}

impl Fixture {
    fn new(config: Value) -> Self {
        let executable = peer_executable();
        let root = tempfile::tempdir().unwrap();
        let state_dir = root.path().join("goblins-state");
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        fs::write(
            root.path().join("config.json"),
            serde_json::to_vec(&config).unwrap(),
        )
        .unwrap();
        fs::write(
            root.path().join("runtime.json"),
            br#"{"next":1,"terminals":[],"sends":[],"kills":[],"interrupts":[]}"#,
        )
        .unwrap();
        Self {
            root,
            executable,
            state_dir,
            project,
        }
    }

    async fn service(&self) -> Arc<SessionService> {
        SessionService::open(
            &self.state_dir,
            &self.executable,
            "goblins-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(16 * 1024 * 1024),
                cpu_slot_budget: Some(1),
                max_concurrent_jobs: 1,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 5_000,
            },
        )
        .await
        .unwrap()
    }

    fn request(&self, id: &str) -> SessionStartRequest {
        SessionStartRequest {
            id: id.into(),
            cwd: self.project.clone(),
            argv: vec!["/bin/echo".into(), id.into()],
            resources: ResourceRequest {
                memory_bytes: 1024 * 1024,
                cpu_slots: 1,
                disk_bytes: 0,
                max_processes: 8,
                enforcement: EnforcementMode::AdmissionOnly,
            },
            priority: 0,
        }
    }

    fn runtime(&self) -> Value {
        serde_json::from_slice(&fs::read(self.root.path().join("runtime.json")).unwrap()).unwrap()
    }

    fn requests(&self, method: &str) -> Vec<Value> {
        fs::read_to_string(self.root.path().join("requests.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|request| request["method"] == method)
            .collect()
    }

    fn configure(&self, config: Value) {
        fs::write(
            self.root.path().join("config.json"),
            serde_json::to_vec(&config).unwrap(),
        )
        .unwrap();
    }

    fn finish(&self, address: &str) {
        let mut runtime = self.runtime();
        let terminal = runtime["terminals"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|terminal| terminal["address"] == address)
            .unwrap();
        terminal["state"] = json!("finished");
        terminal["pid"] = Value::Null;
        terminal["exit_code"] = json!(0);
        terminal["reason"] = json!("exited");
        terminal["status"] = Value::Null;
        fs::write(
            self.root.path().join("runtime.json"),
            serde_json::to_vec(&runtime).unwrap(),
        )
        .unwrap();
    }
}

#[tokio::test]
async fn queue_dispatch_reserves_capacity_and_zero_exit_does_not_claim_verification() {
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    let first = service.start(fixture.request("first")).await.unwrap();
    let mut second = fixture.request("second");
    second.priority = -1;
    service.start(second).await.unwrap();
    assert_eq!(first.launch_state, "queued");
    assert!(fixture.requests("terminal.run").is_empty());
    service.tick().await.unwrap();
    let first = service.status("first").await.unwrap();
    assert_eq!(
        first.launch_state, "running",
        "launch error: {:?}; queue: {:?}",
        first.last_error, first.queue_reasons
    );
    assert!(first.reservation_held);
    let second = service.status("second").await.unwrap();
    assert_eq!(second.launch_state, "queued");
    assert!(
        second
            .queue_reasons
            .iter()
            .any(|reason| reason.code == WaitCode::Concurrency)
    );
    let budget = service.resources().await.unwrap();
    assert_eq!(budget.active_jobs, 1);
    assert_eq!(budget.budget.memory_reserved_bytes, 1024 * 1024);
    assert_eq!(fixture.requests("terminal.run").len(), 1);
    fixture.finish(first.address.as_deref().unwrap());
    service.tick().await.unwrap();
    let retired = service.status("first").await.unwrap();
    assert_eq!(retired.launch_state, "finished");
    assert!(!retired.reservation_held);
    assert_eq!(retired.verification, "not_run");
    assert_eq!(
        service.status("second").await.unwrap().launch_state,
        "running"
    );
    assert_eq!(fixture.requests("terminal.run").len(), 2);
}

#[tokio::test]
async fn durable_launch_survives_controller_restart_without_another_terminal() {
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    service.start(fixture.request("one")).await.unwrap();
    service.tick().await.unwrap();
    let identity = service.status("one").await.unwrap();
    assert_eq!(identity.launch_state, "running");
    drop(service);
    let reopened = fixture.service().await;
    reopened.tick().await.unwrap();
    let recovered = reopened.status("one").await.unwrap();
    assert_eq!(recovered.address, identity.address);
    assert_eq!(recovered.core_id, identity.core_id);
    assert!(recovered.reservation_held);
    assert_eq!(fixture.requests("terminal.run").len(), 1);
    let retried = reopened.start(fixture.request("one")).await.unwrap();
    assert_eq!(retried.address, identity.address);
    assert_eq!(fixture.requests("terminal.run").len(), 1);
}

#[tokio::test]
async fn a_launch_cut_off_by_a_stop_is_uncertain_after_restart_and_never_run_again() {
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    service.start(fixture.request("one")).await.unwrap();
    service.tick().await.unwrap();
    drop(service);
    let database = rusqlite::Connection::open(fixture.state_dir.join("state.sqlite3")).unwrap();
    database
        .execute(
            "UPDATE sessions SET data=json_set(data,'$.record.launch_state','launching','$.record.address',NULL,'$.record.terminal',NULL) WHERE id='one'",
            [],
        )
        .unwrap();
    let mut runtime = fixture.runtime();
    runtime["terminals"] = json!([]);
    fs::write(
        fixture.root.path().join("runtime.json"),
        serde_json::to_vec(&runtime).unwrap(),
    )
    .unwrap();

    let reopened = fixture.service().await;
    reopened.tick().await.unwrap();
    reopened.tick().await.unwrap();

    let recovered = reopened.status("one").await.unwrap();
    assert_eq!(recovered.launch_state, "uncertain");
    assert!(recovered.reservation_held);
    assert!(
        recovered
            .last_error
            .as_deref()
            .unwrap()
            .contains("0 matching terminals")
    );
    assert_eq!(fixture.requests("terminal.run").len(), 1);
}

#[tokio::test]
async fn lost_launch_reply_is_reconciled_by_labels_without_releasing_its_budget() {
    let fixture = Fixture::new(json!({"lose_reply":"terminal.run"}));
    let service = fixture.service().await;
    service.start(fixture.request("one")).await.unwrap();
    service.tick().await.unwrap();
    let uncertain = service.status("one").await.unwrap();
    assert_eq!(uncertain.launch_state, "uncertain");
    assert!(uncertain.reservation_held);
    assert!(uncertain.address.is_none());
    assert_eq!(service.resources().await.unwrap().active_jobs, 1);
    drop(service);
    let reopened = fixture.service().await;
    reopened.tick().await.unwrap();
    let reconciled = reopened.status("one").await.unwrap();
    assert_eq!(reconciled.launch_state, "running");
    assert_eq!(reconciled.address.as_deref(), Some("t1"));
    assert!(reconciled.reservation_held);
    let listings = fixture.requests("terminal.list");
    assert_eq!(listings.last().unwrap()["params"]["all"], true);
    assert_eq!(fixture.requests("terminal.run").len(), 1);
}

#[tokio::test]
async fn replacement_core_or_missing_launch_record_never_frees_uncertain_capacity() {
    let fixture = Fixture::new(json!({"lose_reply":"terminal.run"}));
    let service = fixture.service().await;
    service.start(fixture.request("one")).await.unwrap();
    service.tick().await.unwrap();
    service.start(fixture.request("two")).await.unwrap();
    fixture.configure(json!({"core_id":"replacement-core"}));
    service.tick().await.unwrap();
    assert!(service.status("one").await.unwrap().reservation_held);
    assert_eq!(service.status("two").await.unwrap().launch_state, "queued");
    assert_eq!(fixture.requests("terminal.run").len(), 1);
    fixture.configure(json!({}));
    let mut runtime = fixture.runtime();
    runtime["terminals"] = json!([]);
    fs::write(
        fixture.root.path().join("runtime.json"),
        serde_json::to_vec(&runtime).unwrap(),
    )
    .unwrap();
    service.tick().await.unwrap();
    let missing = service.status("one").await.unwrap();
    assert!(missing.reservation_held);
    assert!(
        missing
            .last_error
            .as_deref()
            .unwrap()
            .contains("0 matching terminals")
    );
    assert_eq!(fixture.requests("terminal.run").len(), 1);
}

#[tokio::test]
async fn completed_send_replays_durable_result_and_reused_operation_payload_conflicts() {
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    service.start(fixture.request("one")).await.unwrap();
    service.tick().await.unwrap();
    let send = SessionSendRequest {
        operation_id: "input-1".into(),
        text: "continue with the tests".into(),
    };
    let response = service.send("one", send.clone()).await.unwrap();
    drop(service);
    let reopened = fixture.service().await;
    assert_eq!(reopened.send("one", send).await.unwrap(), response);
    assert!(matches!(
        reopened
            .send(
                "one",
                SessionSendRequest {
                    operation_id: "input-1".into(),
                    text: "different action".into()
                }
            )
            .await,
        Err(SessionError::Conflict(_))
    ));
    assert!(matches!(
        reopened
            .interrupt(
                "one",
                SessionActionRequest {
                    operation_id: "input-1".into()
                }
            )
            .await,
        Err(SessionError::Conflict(_))
    ));
    assert_eq!(fixture.runtime()["sends"].as_array().unwrap().len(), 1);
    assert!(
        fixture.runtime()["interrupts"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn lost_input_reply_stays_uncertain_and_is_never_sent_again_after_restart() {
    let fixture = Fixture::new(json!({"lose_reply":"terminal.send"}));
    let service = fixture.service().await;
    service.start(fixture.request("one")).await.unwrap();
    service.tick().await.unwrap();
    let send = SessionSendRequest {
        operation_id: "input-1".into(),
        text: "do this once".into(),
    };
    assert!(matches!(
        service.send("one", send.clone()).await,
        Err(SessionError::Uncertain(_))
    ));
    drop(service);
    let reopened = fixture.service().await;
    assert!(matches!(
        reopened.send("one", send).await,
        Err(SessionError::Uncertain(_))
    ));
    assert_eq!(fixture.runtime()["sends"].as_array().unwrap().len(), 1);
    assert!(reopened.status("one").await.unwrap().reservation_held);
    reopened.tick().await.unwrap();
    let status = reopened.status("one").await.unwrap();
    assert_eq!(status.unresolved_operations.len(), 1);
    assert_eq!(status.unresolved_operations[0].operation_id, "input-1");
    assert_eq!(status.unresolved_operations[0].kind, "send");
    assert_eq!(status.unresolved_operations[0].state, "uncertain");
    assert_eq!(
        reopened.list().await.unwrap()[0].unresolved_operations,
        status.unresolved_operations
    );
    let public = serde_json::to_string(&status).unwrap();
    assert!(!public.contains("do this once"));
    let events = reopened.store.events(0, 1000).await.unwrap();
    assert!(
        events
            .iter()
            .any(|event| event.payload.get("state") == Some(&json!("uncertain")))
    );
    assert!(
        !serde_json::to_string(&events)
            .unwrap()
            .contains("do this once")
    );
}

#[tokio::test]
async fn queued_cancel_and_repeated_live_kill_do_not_spawn_or_send_extra_controls() {
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    service.start(fixture.request("cancelled")).await.unwrap();
    let action = SessionActionRequest {
        operation_id: "cancel-1".into(),
    };
    assert_eq!(
        service
            .kill("cancelled", action.clone())
            .await
            .unwrap()
            .launch_state,
        "cancelled"
    );
    assert_eq!(
        service
            .kill("cancelled", action)
            .await
            .unwrap()
            .launch_state,
        "cancelled"
    );
    service.tick().await.unwrap();
    assert!(fixture.requests("terminal.run").is_empty());
    service.start(fixture.request("running")).await.unwrap();
    service.tick().await.unwrap();
    let action = SessionActionRequest {
        operation_id: "stop-1".into(),
    };
    let stopped = service.kill("running", action.clone()).await.unwrap();
    assert_eq!(stopped.launch_state, "finished");
    assert!(!stopped.reservation_held);
    assert_eq!(
        service.kill("running", action).await.unwrap().launch_state,
        "finished"
    );
    assert_eq!(fixture.runtime()["kills"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_second_controller_cannot_dispatch_the_same_state_directory() {
    let fixture = Fixture::new(json!({}));
    let _owner = fixture.service().await;
    let duplicate = SessionService::open(
        &fixture.state_dir,
        &fixture.executable,
        "goblins-test",
        ResourcePolicy::default(),
    )
    .await;
    assert!(duplicate.is_err());
    assert!(fixture.requests("terminal.run").is_empty());
}

#[tokio::test]
async fn queued_cancel_rolls_back_the_whole_transaction_on_persistence_failure() {
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    service.start(fixture.request("one")).await.unwrap();
    let database = rusqlite::Connection::open(fixture.state_dir.join("state.sqlite3")).unwrap();
    database.execute_batch("CREATE TRIGGER fixture_cancel_failure BEFORE INSERT ON session_events WHEN NEW.kind='session.cancelled' BEGIN SELECT RAISE(ABORT,'fixture interrupted transaction'); END;").unwrap();
    let action = SessionActionRequest {
        operation_id: "cancel-1".into(),
    };
    assert!(service.kill("one", action.clone()).await.is_err());
    assert_eq!(service.status("one").await.unwrap().launch_state, "queued");
    let count: i64 = database
        .query_row("SELECT COUNT(*) FROM session_operations", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        count, 0,
        "failed local cancellation must leave no independently committed pending intent"
    );
    database
        .execute_batch("DROP TRIGGER fixture_cancel_failure;")
        .unwrap();
    assert_eq!(
        service.kill("one", action).await.unwrap().launch_state,
        "cancelled"
    );
    let (state, result): (String, String) = database
        .query_row(
            "SELECT state,result FROM session_operations WHERE operation_id='cancel-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(state, "complete");
    assert_eq!(
        serde_json::from_str::<Value>(&result).unwrap()["launch_state"],
        "cancelled"
    );
    drop(database);
    drop(service);
    let reopened = fixture.service().await;
    reopened.tick().await.unwrap();
    assert_eq!(
        reopened.status("one").await.unwrap().launch_state,
        "cancelled"
    );
    assert!(fixture.requests("terminal.run").is_empty());
}

#[tokio::test]
async fn an_interrupted_queued_cancel_intent_never_becomes_a_new_launch() {
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    service.start(fixture.request("one")).await.unwrap();
    // Reproduce a durable intent from the former two-transaction cancellation
    // window. Startup must keep it visible and refuse to dispatch it.
    let database = rusqlite::Connection::open(fixture.state_dir.join("state.sqlite3")).unwrap();
    database.execute("INSERT INTO session_operations(session_id,operation_id,kind,digest,state) VALUES('one','old-cancel','kill','interrupted','pending')", []).unwrap();
    drop(database);
    drop(service);
    let reopened = fixture.service().await;
    reopened.tick().await.unwrap();
    let record = reopened.status("one").await.unwrap();
    assert_eq!(record.launch_state, "queued");
    assert!(!record.reservation_held);
    assert_eq!(record.unresolved_operations[0].operation_id, "old-cancel");
    assert_eq!(record.unresolved_operations[0].state, "pending");
    assert!(fixture.requests("terminal.run").is_empty());
    reopened
        .acknowledge_operation(
            "one",
            "old-cancel",
            "I inspected the cancellation and accept its unknown outcome".into(),
        )
        .await
        .unwrap();
    assert!(
        reopened
            .status("one")
            .await
            .unwrap()
            .unresolved_operations
            .is_empty()
    );
    reopened.tick().await.unwrap();
    assert_eq!(reopened.status("one").await.unwrap().launch_state, "queued");
    assert!(
        reopened
            .status("one")
            .await
            .unwrap()
            .last_error
            .unwrap()
            .contains("Cancellation is unresolved")
    );
    assert!(
        fixture.requests("terminal.run").is_empty(),
        "acknowledgement must not retract a cancellation intent"
    );
    drop(reopened);
    fixture.service().await.tick().await.unwrap();
    assert!(fixture.requests("terminal.run").is_empty());
}

#[tokio::test]
async fn concurrent_ticks_and_enqueue_retries_keep_one_launch_and_one_reservation() {
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    let (first, retry) = tokio::join!(
        service.start(fixture.request("one")),
        service.start(fixture.request("one"))
    );
    assert_eq!(first.unwrap().id, retry.unwrap().id);
    let (first, second) = tokio::join!(service.tick(), service.tick());
    first.unwrap();
    second.unwrap();
    assert_eq!(fixture.requests("terminal.run").len(), 1);
    assert_eq!(service.resources().await.unwrap().active_jobs, 1);
}

#[tokio::test]
async fn workflow_binding_checks_the_frozen_request_without_resolving_paths_again() {
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    let program = fixture.project.join("program");
    fs::write(&program, b"#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let mut frozen = fixture.request("workflow-child");
    frozen.argv[0] = program.canonicalize().unwrap().to_str().unwrap().to_owned();
    frozen.cwd = frozen.cwd.canonicalize().unwrap();
    service.start(frozen.clone()).await.unwrap();
    fs::remove_file(&program).unwrap();
    assert_eq!(
        service
            .status_matching(&frozen.id, &frozen)
            .await
            .unwrap()
            .launch_state,
        "queued"
    );
    let mut substitute = frozen.clone();
    substitute.argv[1] = "a different workflow step".into();
    assert!(matches!(
        service.status_matching(&frozen.id, &substitute).await,
        Err(SessionError::Conflict(_))
    ));
    substitute = frozen.clone();
    substitute.resources.memory_bytes += 1;
    assert!(matches!(
        service.status_matching(&frozen.id, &substitute).await,
        Err(SessionError::Conflict(_))
    ));
    assert!(fixture.requests("terminal.run").is_empty());
}

#[tokio::test]
async fn non_utf8_canonical_paths_are_rejected_without_enqueuing_a_changed_path() {
    use std::{
        ffi::OsString,
        os::unix::{ffi::OsStringExt, fs::symlink},
    };
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    let non_utf8 = fixture
        .project
        .join(OsString::from_vec(b"program-\xff".to_vec()));
    fs::write(&non_utf8, b"#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&non_utf8, fs::Permissions::from_mode(0o700)).unwrap();
    let alias = fixture.project.join("valid-name");
    symlink(&non_utf8, &alias).unwrap();
    let mut request = fixture.request("invalid-executable");
    request.argv[0] = alias.to_str().unwrap().to_owned();
    assert!(
        matches!(service.start(request).await, Err(SessionError::Invalid(message)) if message.contains("UTF-8"))
    );
    let directory = fixture
        .root
        .path()
        .join(OsString::from_vec(b"project-\xff".to_vec()));
    fs::create_dir(&directory).unwrap();
    let mut request = fixture.request("invalid-directory");
    request.cwd = directory;
    assert!(
        matches!(service.start(request).await, Err(SessionError::Invalid(message)) if message.contains("UTF-8"))
    );
    assert!(service.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn acknowledged_input_survives_restart_without_replaying_the_original_operation() {
    let fixture = Fixture::new(json!({"lose_reply":"terminal.send"}));
    let service = fixture.service().await;
    service.start(fixture.request("one")).await.unwrap();
    service.tick().await.unwrap();
    let send = SessionSendRequest {
        operation_id: "once".into(),
        text: "original private instruction".into(),
    };
    assert!(matches!(
        service.send("one", send.clone()).await,
        Err(SessionError::Uncertain(_))
    ));
    let note = "I inspected this operation and accept that its outcome is unknown";
    let record = service
        .acknowledge_operation("one", "once", note.into())
        .await
        .unwrap();
    assert!(record.unresolved_operations.is_empty());
    assert!(record.reservation_held);
    assert_eq!(record.launch_state, "running");
    assert_eq!(record.verification, "not_run");
    service
        .acknowledge_operation("one", "once", note.into())
        .await
        .unwrap();
    assert!(matches!(
        service
            .acknowledge_operation("one", "once", "a different note".into())
            .await,
        Err(SessionError::Conflict(_))
    ));
    let events = service.store.events(0, 1000).await.unwrap();
    let acknowledgements: Vec<_> = events
        .iter()
        .filter(|event| event.kind == "session.operation_acknowledged")
        .collect();
    assert_eq!(acknowledgements.len(), 1);
    assert_eq!(acknowledgements[0].payload["note"], note);
    assert_eq!(acknowledgements[0].payload["outcome"], "unknown");
    assert!(
        !serde_json::to_string(&events)
            .unwrap()
            .contains("original private instruction")
    );
    let database = rusqlite::Connection::open(fixture.state_dir.join("state.sqlite3")).unwrap();
    let original: (String, Option<String>) = database
        .query_row(
            "SELECT state,result FROM session_operations WHERE operation_id='once'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(original, ("uncertain".into(), None));
    drop(database);
    drop(service);
    let reopened = fixture.service().await;
    assert!(
        reopened
            .status("one")
            .await
            .unwrap()
            .unresolved_operations
            .is_empty()
    );
    assert!(matches!(
        reopened.send("one", send).await,
        Err(SessionError::Uncertain(_))
    ));
    assert_eq!(fixture.runtime()["sends"].as_array().unwrap().len(), 1);
    fixture.configure(json!({}));
    reopened
        .send(
            "one",
            SessionSendRequest {
                operation_id: "new-operator-instruction".into(),
                text: "a deliberately new request".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(fixture.runtime()["sends"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn acknowledgement_validates_the_note_and_requires_an_unknown_existing_operation() {
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    service.start(fixture.request("one")).await.unwrap();
    for note in [
        String::new(),
        " \n\t".into(),
        "invalid\0note".into(),
        "é".repeat(1025),
    ] {
        assert!(matches!(
            service.acknowledge_operation("one", "missing", note).await,
            Err(SessionError::Invalid(_))
        ));
    }
    assert!(matches!(
        service
            .acknowledge_operation("one", "missing", "inspected".into())
            .await,
        Err(SessionError::NotFound(_))
    ));
    service.tick().await.unwrap();
    service
        .send(
            "one",
            SessionSendRequest {
                operation_id: "complete".into(),
                text: "known successful delivery".into(),
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        service
            .acknowledge_operation("one", "complete", "inspected".into())
            .await,
        Err(SessionError::Conflict(_))
    ));
    let database = rusqlite::Connection::open(fixture.state_dir.join("state.sqlite3")).unwrap();
    let count: i64 = database
        .query_row(
            "SELECT COUNT(*) FROM session_operation_acknowledgements",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn acknowledging_a_control_never_releases_an_uncertain_launch_reservation() {
    let fixture = Fixture::new(json!({"lose_reply":"terminal.run"}));
    let service = fixture.service().await;
    service.start(fixture.request("one")).await.unwrap();
    service.tick().await.unwrap();
    assert!(matches!(
        service
            .kill(
                "one",
                SessionActionRequest {
                    operation_id: "stop-uncertain-launch".into()
                }
            )
            .await,
        Err(SessionError::Uncertain(_))
    ));
    let before = service.status("one").await.unwrap();
    assert_eq!(before.launch_state, "uncertain");
    assert!(before.reservation_held);
    let acknowledged = service
        .acknowledge_operation(
            "one",
            "stop-uncertain-launch",
            "I accept the unknown control outcome; the launch still needs reconciliation".into(),
        )
        .await
        .unwrap();
    assert_eq!(acknowledged.launch_state, before.launch_state);
    assert_eq!(acknowledged.address, before.address);
    assert!(acknowledged.reservation_held);
    assert_eq!(acknowledged.verification, "not_run");
    let mut runtime = fixture.runtime();
    runtime["terminals"] = json!([]);
    fs::write(
        fixture.root.path().join("runtime.json"),
        serde_json::to_vec(&runtime).unwrap(),
    )
    .unwrap();
    service.start(fixture.request("two")).await.unwrap();
    service.tick().await.unwrap();
    assert!(service.status("one").await.unwrap().reservation_held);
    assert_eq!(service.status("two").await.unwrap().launch_state, "queued");
    assert_eq!(fixture.requests("terminal.run").len(), 1);
}

#[tokio::test]
async fn schema_one_migration_preserves_operations_and_allows_explicit_acknowledgement() {
    let fixture = Fixture::new(json!({"lose_reply":"terminal.send"}));
    let service = fixture.service().await;
    service.start(fixture.request("one")).await.unwrap();
    service.tick().await.unwrap();
    let request = SessionSendRequest {
        operation_id: "legacy-input".into(),
        text: "send once across migration".into(),
    };
    assert!(matches!(
        service.send("one", request.clone()).await,
        Err(SessionError::Uncertain(_))
    ));
    drop(service);
    let database = rusqlite::Connection::open(fixture.state_dir.join("state.sqlite3")).unwrap();
    database
        .execute_batch("DROP TABLE session_operation_acknowledgements; PRAGMA user_version=1;")
        .unwrap();
    drop(database);
    let reopened = fixture.service().await;
    assert_eq!(
        reopened
            .status("one")
            .await
            .unwrap()
            .unresolved_operations
            .len(),
        1
    );
    reopened
        .acknowledge_operation(
            "one",
            "legacy-input",
            "I inspected the pre-migration operation".into(),
        )
        .await
        .unwrap();
    assert!(
        reopened
            .status("one")
            .await
            .unwrap()
            .unresolved_operations
            .is_empty()
    );
    assert!(matches!(
        reopened.send("one", request).await,
        Err(SessionError::Uncertain(_))
    ));
    assert_eq!(fixture.runtime()["sends"].as_array().unwrap().len(), 1);
    let database = rusqlite::Connection::open(fixture.state_dir.join("state.sqlite3")).unwrap();
    let version: i64 = database
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 2);
}

#[tokio::test]
async fn missing_or_nonexecutable_program_is_an_invalid_request_without_a_queue_entry() {
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    let program = fixture.project.join("unavailable-program");
    let mut request = fixture.request("missing");
    request.argv[0] = program.to_str().unwrap().into();
    assert!(matches!(
        service.start(request.clone()).await,
        Err(SessionError::Invalid(_))
    ));
    fs::write(&program, b"not executable").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o600)).unwrap();
    request.id = "not-executable".into();
    assert!(matches!(
        service.start(request).await,
        Err(SessionError::Invalid(_))
    ));
    assert!(service.list().await.unwrap().is_empty());
    assert!(fixture.requests("terminal.run").is_empty());
}

#[tokio::test]
async fn identifiers_that_normalize_to_other_http_paths_are_rejected() {
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    for id in [".", ".."] {
        assert!(matches!(
            service.start(fixture.request(id)).await,
            Err(SessionError::Invalid(_))
        ));
    }
    assert!(service.list().await.unwrap().is_empty());
    assert!(fixture.requests("terminal.run").is_empty());
}

#[tokio::test]
async fn remote_and_local_writers_share_admission_through_recovery() {
    use goblins_core::{
        projects::{ProjectService, RegisterProject},
        state::now_ms,
        worker_ledger::{Demand, HostSample, LeaseRequest},
    };

    let fixture = Fixture::new(json!({}));
    let sessions = fixture.service().await;
    let projects = ProjectService::open(sessions.store.clone(), fixture.state_dir.clone())
        .await
        .unwrap();
    projects
        .register(RegisterProject {
            id: "atlas".into(),
            name: "Atlas".into(),
            cwd: fixture.project.clone(),
        })
        .await
        .unwrap();
    let checkout = fixture.project.join("src");
    fs::create_dir(&checkout).unwrap();
    let worker = &sessions.workers;
    worker
        .register("remote-a".into(), 1, vec!["atlas".into()])
        .await
        .unwrap();
    worker
        .heartbeat(
            "remote-a".into(),
            HostSample {
                observed_at_ms: now_ms(),
                free_memory_mib: 4096,
                free_disk_mib: 4096,
                free_cpu_slots: 1,
            },
        )
        .await
        .unwrap();
    let remote = LeaseRequest {
        operation_id: "remote-first".into(),
        project_id: "atlas".into(),
        worker_id: "remote-a".into(),
        request_digest: "a".repeat(64),
        source_commit: "b".repeat(40),
        demand: Demand {
            memory_mib: 1,
            disk_mib: 1,
            cpu_slots: 1,
        },
    };
    let mut local = fixture.request("local-writer");
    local.cwd = checkout;
    sessions.start(local).await.unwrap();

    let lease = worker.reserve(remote).await.unwrap();
    worker
        .mark_dispatched("remote-first".into(), "remote-a".into(), lease.fence)
        .await
        .unwrap();
    worker.revoke("remote-a".into()).await.unwrap();
    drop(sessions);

    let sessions = fixture.service().await;
    let worker = &sessions.workers;
    sessions.tick().await.unwrap();
    let queued = sessions.status("local-writer").await.unwrap();
    assert_eq!(queued.launch_state, "queued");
    assert_eq!(queued.queue_reasons[0].code, WaitCode::ProjectWriter);
    assert!(fixture.requests("terminal.run").is_empty());

    worker
        .reconcile_stopped(
            "remote-first".into(),
            "remote-a".into(),
            lease.fence,
            "test stop observed".into(),
        )
        .await
        .unwrap();
    worker
        .register("remote-b".into(), 1, vec!["atlas".into()])
        .await
        .unwrap();
    worker
        .heartbeat(
            "remote-b".into(),
            HostSample {
                observed_at_ms: now_ms(),
                free_memory_mib: 4096,
                free_disk_mib: 4096,
                free_cpu_slots: 1,
            },
        )
        .await
        .unwrap();
    let second = LeaseRequest {
        operation_id: "remote-second".into(),
        worker_id: "remote-b".into(),
        ..lease.request
    };
    sessions.tick().await.unwrap();
    let running = sessions.status("local-writer").await.unwrap();
    assert!(running.reservation_held);
    assert!(worker.reserve(second.clone()).await.is_err());
    fixture.finish(running.address.as_deref().unwrap());
    sessions.tick().await.unwrap();
    let second_lease = worker.reserve(second).await.unwrap();
    assert!(second_lease.fence > lease.fence);
    assert_eq!(fixture.requests("terminal.run").len(), 1);
}

const STEPS_A_RANDOM_KEY_POSITION_CAN_SHIFT_A_TICK: u64 = 64;

async fn steps_of_a_quiet_tick_with_queued_sessions(queued: usize) -> u64 {
    let fixture = Fixture::new(json!({}));
    let service = fixture.service().await;
    service.start(fixture.request("running")).await.unwrap();
    service.tick().await.unwrap();
    for number in 0..queued {
        service
            .start(fixture.request(&format!("queued-{number}")))
            .await
            .unwrap();
    }
    service.tick().await.unwrap();
    assert_eq!(
        service.status("queued-0").await.unwrap().launch_state,
        "queued"
    );
    let before = service.store.steps();
    service.tick().await.unwrap();
    service.store.steps() - before
}

#[tokio::test]
async fn an_admission_pass_reads_the_queue_once_so_its_work_grows_linearly() {
    let four = steps_of_a_quiet_tick_with_queued_sessions(4).await;
    let eight = steps_of_a_quiet_tick_with_queued_sessions(8).await;
    let sixteen = steps_of_a_quiet_tick_with_queued_sessions(16).await;

    assert!(
        sixteen - eight <= 2 * (eight - four) + STEPS_A_RANDOM_KEY_POSITION_CAN_SHIFT_A_TICK,
        "SQLite steps of a tick with 4, 8 and 16 queued sessions: {four}, {eight}, {sixteen}"
    );
}
