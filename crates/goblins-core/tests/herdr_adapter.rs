#![cfg(target_os = "linux")]

use goblins_core::herdr::{
    Herdr, HerdrError, InputState, ListRequest, RunRequest, SendRequest, SubscribeRequest,
    TerminalIdentity,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap, fs, os::unix::fs::PermissionsExt, path::PathBuf, sync::OnceLock,
    time::Duration,
};
use tempfile::TempDir;

// A protocol peer, not an agent or terminal runtime. It records requests and
// returns source-shaped hc RPC records without launching a core or provider.
const PEER: &str = r#"#!/usr/bin/python3
import json, os, sys, time
from pathlib import Path
root = Path(os.environ['XDG_STATE_HOME'])
cfg = json.loads((root / 'config.json').read_text())
with (root / 'invocations.jsonl').open('a') as f:
    f.write(json.dumps({'argv':sys.argv[1:], 'session':os.environ.get('HC_SESSION'), 'socket':os.environ.get('HC_SOCKET')})+'\n')
methods = ['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
def emit(value, split=False):
    data = json.dumps(value, separators=(',',':'))+'\n'
    if split:
        sys.stdout.write(data[:7]); sys.stdout.flush(); time.sleep(.06)
        sys.stdout.write(data[7:]); sys.stdout.flush()
    else:
        sys.stdout.write(data); sys.stdout.flush()
def terminal(params=None):
    p = params or {}
    return {'address':'t7','name':p.get('name','goblin-test'),'state':'live',
            'labels':p.get('labels',{'goblins.run':'run-1'}),'argv':p.get('argv',['/bin/echo']),
            'cwd':p.get('cwd','/work'),'pid':1234,'exit_code':None,'reason':None,
            'status':{'state':'done','app':'fixture','future':'retained'},
            'turn':4,'reported':True,'holder':'holder-1','future_fact':{'preserve':True}}
for line in sys.stdin:
    req=json.loads(line)
    with (root / 'requests.jsonl').open('a') as f:
        f.write(json.dumps(req)+'\n')
    method=req['method']; params=req['params']
    if cfg.get('silent') == method:
        time.sleep(10); continue
    if cfg.get('lost') == method:
        sys.stderr.write('transport fixture exited\n'); sys.stderr.flush(); sys.exit(9)
    if cfg.get('truncated') == method:
        sys.stdout.write('{"jsonrpc":"2.0"'); sys.stdout.flush(); sys.exit(0)
    if cfg.get('invalid_json') == method:
        sys.stdout.write('not-json\n'); sys.stdout.flush(); continue
    if cfg.get('oversized') == method:
        sys.stdout.write('x' * (16 * 1024 * 1024 + 1)); sys.stdout.flush(); continue
    if cfg.get('rpc_error') == method:
        emit({'jsonrpc':'2.0','id':req['id'],'error':{'code':-32000,'message':'status changed','data':{'kind':'status_mismatch','hint':'inspect first'}}})
        continue
    if method=='hello':
        result={'generation':cfg.get('generation',1),'version':cfg.get('version','0.1.23'),
                'core':{'id':cfg.get('core_id','core-1'),'name':'fixture'},'framed':cfg.get('framed',False),
                'methods':[m for m in methods if m!=cfg.get('missing_method')], 'features':['events','status']}
    elif method=='server.status':
        result={'core':{'id':cfg.get('core_id','core-1'),'name':'fixture'},'version':'0.1.23','pid':77,'uptime_ms':800,'holders':[]}
    elif method=='terminal.run': result=terminal(params)
    elif method=='terminal.get': result=terminal()
    elif method=='terminal.kill':
        result=terminal(); result.update(state='finished',pid=None,exit_code=None,reason='killed')
    elif method=='terminal.list':
        result={'terminals':[terminal()],'hidden_finished':0,'machines':[]}
    elif method=='terminal.read': result={'text':'retained output','complete':False,'how':'screen','why':'working'}
    elif method=='terminal.send': result={'status':'idle','turn':4,'started':None,'future_send':'retained'}
    elif method=='terminal.keys': result={'status':'working','turn':4}
    elif method=='terminal.interrupt': result={'outcome':'unknown','key':'ctrl+c'}
    elif method=='events.subscribe': result={'seq':cfg.get('snapshot_seq',40),'terminals':[terminal()],'channel':None}
    else:
        sys.stderr.write('unexpected method '+method); sys.exit(8)
    response={'jsonrpc':'2.0','id':req['id']+(1 if cfg.get('wrong_id')==method else 0),'result':result}
    if cfg.get('both_result_error')==method: response['error']={'code':-32000,'message':'wrong'}
    emit(response, cfg.get('split_response')==method)
    if method=='events.subscribe':
        for index, notification in enumerate(cfg.get('notifications',[])):
            emit(notification, cfg.get('split_notification',False) and index==0)
        time.sleep(10)
"#;

struct Fixture {
    root: TempDir,
    client: Herdr,
}

fn peer_executable() -> PathBuf {
    static PEER_DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = PEER_DIRECTORY.get_or_init(|| {
        let directory = tempfile::Builder::new()
            .prefix("goblins-hc-peer-")
            .tempdir()
            .unwrap();
        let executable = directory.path().join("hc-fixture");
        fs::write(&executable, PEER).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();
        directory
    });
    // Publish one closed, immutable executable before any fixture can spawn.
    // Per-test executable writes can otherwise race another thread's fork:
    // its inherited writable fd remains open until exec and causes ETXTBSY.
    directory.path().join("hc-fixture")
}

impl Fixture {
    fn new(config: Value) -> Self {
        let executable = peer_executable();
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("config.json"),
            serde_json::to_vec(&config).unwrap(),
        )
        .unwrap();
        let client = Herdr::new(&executable, "goblins-test")
            .unwrap()
            .with_state_home(root.path())
            .unwrap()
            .with_timeout(Duration::from_secs(2))
            .unwrap();
        Self { root, client }
    }

    fn requests(&self) -> Vec<Value> {
        fs::read_to_string(self.root.path().join("requests.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn launches(&self) -> usize {
        self.requests()
            .iter()
            .filter(|request| request["method"] == "terminal.run")
            .count()
    }

    fn run(&self) -> RunRequest {
        RunRequest {
            expected_core_id: "core-1".into(),
            argv: vec![
                "/bin/echo".into(),
                "literal $HOME; $(touch forbidden)\n--flag".into(),
            ],
            cwd: PathBuf::from("/work space"),
            name: "goblin-test".into(),
            labels: BTreeMap::from([("goblins.run".into(), "run-1".into())]),
            env: BTreeMap::new(),
        }
    }
}

fn identity() -> TerminalIdentity {
    TerminalIdentity {
        core_id: "core-1".into(),
        address: "t7".into(),
    }
}

fn event(seq: u64) -> Value {
    json!({"jsonrpc":"2.0","method":"event","params":{"seq":seq,"type":"status","terminal":"t7","data":{"status":{"state":"working"}}}})
}

#[tokio::test]
async fn concurrent_peers_keep_configuration_and_request_logs_isolated() {
    let first = Fixture::new(json!({"core_id":"first-core"}));
    let second = Fixture::new(json!({"core_id":"second-core"}));
    let (first_hello, second_hello) = tokio::join!(first.client.hello(), second.client.hello());
    assert_eq!(first_hello.unwrap().core.id, "first-core");
    assert_eq!(second_hello.unwrap().core.id, "second-core");
    assert_eq!(first.requests().len(), 1);
    assert_eq!(second.requests().len(), 1);
    assert_eq!(first.launches(), 0);
    assert_eq!(second.launches(), 0);
}

#[tokio::test]
async fn run_uses_rpc_argv_and_persistent_terminal_flags_without_a_shell_or_wait() {
    let fixture = Fixture::new(json!({"split_response":"terminal.run"}));
    let request = fixture.run();
    let result = fixture.client.run(&request).await.unwrap();
    assert_eq!(result.identity, identity());
    assert_eq!(
        result.terminal.state, "live",
        "a reported done status is not process exit"
    );
    assert_eq!(result.terminal.status.unwrap().state, "done");
    assert_eq!(
        result.terminal.extra["future_fact"],
        json!({"preserve":true})
    );
    let calls = fixture.requests();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0]["method"], "hello");
    let params = &calls[1]["params"];
    assert_eq!(params["argv"], json!(request.argv));
    assert_eq!(params["cwd"], "/work space");
    for name in ["wait", "keep", "rm"] {
        assert_eq!(params[name], false);
    }
    for name in ["no_parent", "no_notify", "outlive_parent"] {
        assert_eq!(params[name], true);
    }
    assert!(params.get("line").is_none());
    assert!(!fixture.root.path().join("forbidden").exists());
    let invocation: Value = serde_json::from_str(
        fs::read_to_string(fixture.root.path().join("invocations.jsonl"))
            .unwrap()
            .lines()
            .next()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        invocation["argv"],
        json!(["connect", "--session", "goblins-test"])
    );
    assert_eq!(invocation["session"], "goblins-test");
}

#[tokio::test]
async fn incompatible_generation_version_and_methods_refuse_before_launch() {
    for config in [
        json!({"generation":2}),
        json!({"version":"0.1.22"}),
        json!({"framed":true}),
        json!({"missing_method":"terminal.kill"}),
    ] {
        let fixture = Fixture::new(config);
        assert!(matches!(
            fixture.client.run(&fixture.run()).await,
            Err(HerdrError::Incompatible(_))
        ));
        assert_eq!(fixture.launches(), 0);
    }
}

#[tokio::test]
async fn replaced_core_cannot_receive_a_saved_identity_mutation() {
    let fixture = Fixture::new(json!({"core_id":"replacement-core"}));
    assert!(matches!(
        fixture.client.kill(&identity()).await,
        Err(HerdrError::CoreChanged { .. })
    ));
    assert!(matches!(
        fixture.client.run(&fixture.run()).await,
        Err(HerdrError::CoreChanged { .. })
    ));
    assert!(
        fixture
            .requests()
            .iter()
            .all(|request| request["method"] == "hello")
    );
    let wrong = TerminalIdentity {
        core_id: "core-1".into(),
        address: "reusable-name".into(),
    };
    assert!(matches!(
        fixture.client.kill(&wrong).await,
        Err(HerdrError::InvalidInput(_))
    ));
}

#[tokio::test]
async fn uncertain_launch_is_reported_once_without_a_second_mutation() {
    let fixture = Fixture::new(json!({"lost":"terminal.run"}));
    assert!(matches!(
        fixture.client.run(&fixture.run()).await,
        Err(HerdrError::Disconnected { .. })
    ));
    assert_eq!(fixture.launches(), 1);
}

#[tokio::test]
async fn timeout_does_not_retry_or_kill_the_core() {
    let fixture = Fixture::new(json!({"silent":"terminal.run"}));
    let client = fixture
        .client
        .clone()
        .with_timeout(Duration::from_millis(100))
        .unwrap();
    assert!(matches!(
        client.run(&fixture.run()).await,
        Err(HerdrError::Timeout {
            method: "terminal.run"
        })
    ));
    assert_eq!(fixture.launches(), 1);
    assert!(
        !fixture
            .requests()
            .iter()
            .any(|request| request["method"] == "server.stop"
                || request["method"] == "terminal.kill")
    );
}

#[tokio::test]
async fn malformed_envelopes_and_truncated_json_do_not_become_success() {
    for config in [
        json!({"wrong_id":"terminal.run"}),
        json!({"both_result_error":"terminal.run"}),
        json!({"truncated":"terminal.run"}),
        json!({"invalid_json":"terminal.run"}),
    ] {
        let fixture = Fixture::new(config);
        assert!(matches!(
            fixture.client.run(&fixture.run()).await,
            Err(HerdrError::Protocol { .. })
        ));
        assert_eq!(fixture.launches(), 1);
    }
}

#[tokio::test]
async fn input_precondition_and_rpc_refusal_are_preserved() {
    let fixture = Fixture::new(json!({}));
    let sent = fixture
        .client
        .send(
            &identity(),
            &SendRequest {
                text: "literal\nnext line".into(),
                force: false,
                only_if: Some(InputState::Idle),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        sent.started, None,
        "lack of status evidence must remain unknown"
    );
    let calls = fixture.requests();
    assert_eq!(calls[1]["params"]["if"], "idle");
    assert_eq!(calls[1]["params"]["force"], false);
    assert_eq!(calls[1]["params"]["wait"], false);
    let rejected = Fixture::new(json!({"rpc_error":"terminal.send"}));
    let error = rejected
        .client
        .send(
            &identity(),
            &SendRequest {
                text: "hello".into(),
                force: false,
                only_if: Some(InputState::Idle),
            },
        )
        .await
        .unwrap_err();
    match error {
        HerdrError::Rpc { kind, hint, .. } => {
            assert_eq!(kind, "status_mismatch");
            assert_eq!(hint.as_deref(), Some("inspect first"));
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert_eq!(rejected.requests().len(), 2);
}

#[tokio::test]
async fn listing_read_and_controls_keep_runtime_evidence_distinct() {
    let fixture = Fixture::new(json!({}));
    let listing = fixture
        .client
        .list(&ListRequest {
            all: true,
            labels: BTreeMap::from([("goblins.run".into(), "run-1".into())]),
        })
        .await
        .unwrap();
    assert_eq!(listing.core_id, "core-1");
    assert_eq!(listing.terminals[0].address, "t7");
    let read = fixture.client.read(&identity(), 20).await.unwrap();
    assert!(!read.complete);
    assert_eq!(read.why.as_deref(), Some("working"));
    let keys = fixture
        .client
        .keys(&identity(), &["ctrl+c".into()])
        .await
        .unwrap();
    assert_eq!(keys.status.as_deref(), Some("working"));
    let interrupt = fixture.client.interrupt(&identity()).await.unwrap();
    assert_eq!(interrupt.outcome, "unknown");
    let killed = fixture.client.kill(&identity()).await.unwrap();
    assert_eq!(killed.terminal.state, "finished");
    assert_eq!(killed.terminal.reason.as_deref(), Some("killed"));
    assert_eq!(killed.terminal.exit_code, None);
    assert_eq!(
        fixture.client.server_status().await.unwrap().core.id,
        "core-1"
    );
}

#[tokio::test]
async fn events_begin_with_snapshot_and_missed_replaces_the_sequence_boundary() {
    let fixture = Fixture::new(json!({"notifications":[
        event(40),event(41),
        {"jsonrpc":"2.0","method":"missed","params":{"seq":50,"terminals":[]}},
        event(49),event(51),
        {"jsonrpc":"2.0","method":"heartbeat","params":{"seq":51}}
    ]}));
    let mut events = fixture
        .client
        .events(&SubscribeRequest::default())
        .await
        .unwrap();
    assert_eq!(events.hello.core.id, "core-1");
    assert_eq!(events.snapshot.seq, 40);
    assert_eq!(events.next().await.unwrap().unwrap().seq, 41);
    let missed = events.next().await.unwrap().unwrap();
    assert_eq!(missed.method, "missed");
    assert!(events.snapshot.terminals.is_empty());
    assert_eq!(events.next().await.unwrap().unwrap().seq, 51);
    assert_eq!(events.next().await.unwrap().unwrap().method, "heartbeat");
    assert_eq!(events.last_seq(), 51);
    drop(events);
    assert!(
        !fixture
            .requests()
            .iter()
            .any(|request| request["method"] == "terminal.kill"
                || request["method"] == "server.stop")
    );
}

#[tokio::test]
async fn canceled_read_retains_a_partial_notification() {
    let fixture = Fixture::new(json!({"split_notification":true,"notifications":[event(41)]}));
    let mut events = fixture
        .client
        .events(&SubscribeRequest::default())
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(15), events.next())
            .await
            .is_err()
    );
    assert_eq!(events.last_seq(), 40);
    let event = events.next().await.unwrap().unwrap();
    assert_eq!(event.seq, 41);
    assert_eq!(event.raw["params"]["terminal"], "t7");
}

#[tokio::test]
async fn reconnect_accepts_new_snapshot_sequence_instead_of_reusing_an_old_cursor() {
    let fixture = Fixture::new(json!({"snapshot_seq":100}));
    let first = fixture
        .client
        .events(&SubscribeRequest::default())
        .await
        .unwrap();
    assert_eq!(first.last_seq(), 100);
    drop(first);
    fs::write(
        fixture.root.path().join("config.json"),
        b"{\"snapshot_seq\":1}",
    )
    .unwrap();
    let second = fixture
        .client
        .events(&SubscribeRequest::default())
        .await
        .unwrap();
    assert_eq!(second.last_seq(), 1);
    for request in fixture
        .requests()
        .iter()
        .filter(|request| request["method"] == "events.subscribe")
    {
        assert!(request["params"].get("after").is_none());
        assert!(request["params"].get("fromCursor").is_none());
    }
}

#[tokio::test]
async fn overlong_protocol_records_are_bounded_without_repeating_a_mutation() {
    let fixture = Fixture::new(json!({"oversized":"terminal.run"}));
    assert!(matches!(
        fixture.client.run(&fixture.run()).await,
        Err(HerdrError::OutputLimit { limit: 16_777_216 })
    ));
    assert_eq!(fixture.launches(), 1);
}

#[tokio::test]
async fn invalid_event_or_backwards_snapshot_ends_the_projection_until_reconnect() {
    for notification in [
        json!({"jsonrpc":"2.0","method":"event","params":{"seq":41,"type":"status"}}),
        json!({"jsonrpc":"2.0","params":{"seq":41}}),
        json!({"jsonrpc":"2.0","method":"heartbeat","params":{}}),
        json!({"jsonrpc":"2.0","method":"missed","params":{"seq":39,"terminals":[]}}),
        json!({"jsonrpc":"2.0","method":"missed","params":{"seq":41,"terminals":"invalid"}}),
    ] {
        let fixture = Fixture::new(json!({"notifications":[notification,event(42)]}));
        let mut events = fixture
            .client
            .events(&SubscribeRequest::default())
            .await
            .unwrap();
        assert!(matches!(
            events.next().await,
            Err(HerdrError::Protocol { .. })
        ));
        assert_eq!(events.last_seq(), 40);
        assert!(
            events.next().await.unwrap().is_none(),
            "corrupt projections require a new snapshot"
        );
    }
}
