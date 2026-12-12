#![cfg(unix)]

mod support;

use goblins_core::{
    controller::write_json,
    harness::{
        ChatCreateRequest, ChatRecord, ChatService, MessageQueueState, QueueAction,
        TakeoverRequest, TurnRequest, TurnState, choose_goblin_name, goblin_names, run_interactive,
        run_wrapper,
    },
    projects::{ProjectService, RegisterProject},
    resources::ResourcePolicy,
    session::{SessionService, SessionStartRequest},
    shows::ShowsService,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::OnceLock,
};

const PROVIDER: &str = r#"#!/usr/bin/python3
import json,os,sys,time
from pathlib import Path
root=Path.cwd()
cfg=json.loads((root/'provider.json').read_text())
prompt=sys.stdin.read()
if cfg.get('check_sandbox'):
    visible=Path(cfg['outside']).exists()
    try: (root/'sandbox-write').write_text('ok'); writable=True
    except OSError: writable=False
    print(json.dumps({'type':'thread.started','thread_id':'sandbox-thread'}),flush=True)
    print(json.dumps({'type':'item.completed','item':{'type':'agent_message','text':json.dumps({'outside_visible':visible,'project_writable':writable})}}),flush=True)
    print(json.dumps({'type':'turn.completed'}),flush=True)
    sys.exit(0)
(root/'observed.json').write_text(json.dumps({'argv':sys.argv[1:],'prompt':prompt,'secret':os.environ.get('TASK_SECRET'),'blocked':os.environ.get('BLOCKED'),'path':os.environ.get('PATH'),'engine':os.environ.get('CARGO_MANIFEST_DIR')}))
if cfg.get('delay'): time.sleep(cfg['delay'])
if cfg.get('oversized'): sys.stdout.write('x'*(1024*1024+2)+'\n'); sys.stdout.flush(); sys.exit(0)
for event in cfg.get('events',[]):
    raw=json.dumps(event)
    raw=raw.replace('REPLACE_SECRET',os.environ.get('TASK_SECRET','none'))
    if cfg.get('split'):
        sys.stdout.write(raw[:3]); sys.stdout.flush(); time.sleep(.01); sys.stdout.write(raw[3:]+'\n'); sys.stdout.flush()
    else: print(raw,flush=True)
if cfg.get('truncated'): sys.stdout.write('{"type":"turn.completed"'); sys.stdout.flush()
if cfg.get('stderr'): print('TASK_SECRET='+os.environ.get('TASK_SECRET','none'),file=sys.stderr)
sys.exit(cfg.get('exit',0))
"#;
const PEER: &str = r#"#!/usr/bin/python3
import json,os,sys
from pathlib import Path
root=Path(os.environ['XDG_STATE_HOME']).parent.parent
path=root/'terminals.json'
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
def terms(): return json.loads(path.read_text()) if path.exists() else {}
for line in sys.stdin:
 r=json.loads(line); m=r['method']; p=r.get('params',{})
 with (root/'calls.jsonl').open('a') as f: f.write(json.dumps({'request':r,'socket':os.environ.get('HC_SOCKET')})+'\n')
 if m=='hello': result={'generation':1,'version':'0.1.23','core':{'id':'chat-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
 elif m=='terminal.run':
  t=terms(); a='t'+str(len(t)+1); result={'address':a,'name':p['name'],'state':'live','labels':p['labels'],'argv':p['argv'],'cwd':p['cwd'],'pid':1234,'exit_code':None,'reason':None,'status':None,'turn':0,'reported':False}; t[a]=result; path.write_text(json.dumps(t))
 elif m=='terminal.get': result=terms()[p['terminal']]
 elif m=='terminal.list': result={'terminals':[t for t in terms().values() if all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
 elif m=='terminal.kill':
  t=terms(); result=t[p['terminal']]; result.update(state='finished',pid=None,exit_code=None,reason='killed'); path.write_text(json.dumps(t))
 else: result={}
 print(json.dumps({'jsonrpc':'2.0','id':r['id'],'result':result}),flush=True)
"#;

fn executables() -> (PathBuf, PathBuf) {
    static DIR: OnceLock<tempfile::TempDir> = OnceLock::new();
    let dir = DIR.get_or_init(|| {
        let d = tempfile::tempdir().unwrap();
        for (name, source) in [("provider", PROVIDER), ("hc", PEER)] {
            let p = d.path().join(name);
            support::write_executable(&p, source, "500");
        }
        d
    });
    (dir.path().join("provider"), dir.path().join("hc"))
}
fn descriptor(root: &Path, kind: &str, config: Value) -> PathBuf {
    fs::write(
        root.join("provider.json"),
        serde_json::to_vec(&config).unwrap(),
    )
    .unwrap();
    let turn = root.join("turn");
    fs::create_dir(&turn).unwrap();
    fs::set_permissions(&turn, fs::Permissions::from_mode(0o700)).unwrap();
    let path = turn.join("launch.json");
    write_json(&path,&json!({"version":1,"turn_id":"t1","kind":kind,"executable":executables().0,"cwd":root,"text":"private prompt\nwith a second line","model":null,"resume_id":null,"pi_session_file":root.join("pi-session.jsonl"),"environment":{},"options":{"sandbox":{"mode":"outside_sandbox"}},"containment":"uncontained"})).unwrap();
    path
}
fn bwrap() -> PathBuf {
    goblins_core::controller::executable_path(Path::new("bwrap"), Path::new("/")).unwrap()
}
fn result(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path.parent().unwrap().join("result.json")).unwrap()).unwrap()
}
fn events(path: &Path) -> String {
    fs::read_to_string(path.parent().unwrap().join("events.jsonl")).unwrap()
}
fn modify(path: &Path, f: impl FnOnce(&mut Value)) {
    let mut v: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    f(&mut v);
    write_json(path, &v).unwrap();
}

#[tokio::test]
async fn claude_streams_private_stdin_and_preserves_session_id() {
    let root = tempfile::tempdir().unwrap();
    let path = descriptor(
        root.path(),
        "claude_code",
        json!({"split":true,"events":[{"type":"system","subtype":"init","session_id":"claude-session"},{"type":"stream_event","event":{"delta":{"type":"text_delta","text":"Hello"}}},{"type":"result","subtype":"success","is_error":false,"session_id":"claude-session","result":"Hello world","usage":{"input_tokens":10}}]}),
    );
    assert_eq!(run_wrapper(&path).await.unwrap(), 0);
    let observed: Value =
        serde_json::from_slice(&fs::read(root.path().join("observed.json")).unwrap()).unwrap();
    assert_eq!(observed["prompt"], "private prompt\nwith a second line");
    assert!(!observed["argv"].to_string().contains("private prompt"));
    assert!(observed["argv"].to_string().contains("stream-json"));
    assert_eq!(result(&path)["provider_session_id"], "claude-session");
    assert!(events(&path).contains("text_delta"));
    assert!(
        run_wrapper(&path).await.is_err(),
        "claimed turns must never execute twice"
    );
}

#[tokio::test]
async fn claude_final_result_does_not_repeat_the_last_assistant_message() {
    let root = tempfile::tempdir().unwrap();
    let path = descriptor(
        root.path(),
        "claude_code",
        json!({"events":[{"type":"system","subtype":"init","session_id":"claude-session"},{"type":"assistant","message":{"content":[{"type":"text","text":"Working"},{"type":"tool_use","id":"tool-1","name":"Read"}]}},{"type":"assistant","message":{"content":[{"type":"text","text":"Done"}]}},{"type":"result","subtype":"success","is_error":false,"session_id":"claude-session","result":"Done","usage":{"input_tokens":10}}]}),
    );

    assert_eq!(run_wrapper(&path).await.unwrap(), 0);

    let messages: Vec<String> = events(&path)
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|event| event["kind"] == "message")
        .map(|event| event["text"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(messages, ["Working", "Done"]);
}

#[tokio::test]
async fn codex_resume_is_explicit_and_zero_exit_without_result_is_uncertain() {
    let root = tempfile::tempdir().unwrap();
    let path = descriptor(
        root.path(),
        "codex",
        json!({"events":[{"type":"thread.started","thread_id":"thread-a"},{"type":"item.completed","item":{"type":"agent_message","text":"Partial"}}]}),
    );
    modify(&path, |v| v["resume_id"] = json!("thread-a"));
    assert_eq!(run_wrapper(&path).await.unwrap(), 1);
    assert_eq!(result(&path)["state"], "uncertain");
    let observed: Value =
        serde_json::from_slice(&fs::read(root.path().join("observed.json")).unwrap()).unwrap();
    assert_eq!(
        &observed["argv"].as_array().unwrap()[4..],
        &[json!("resume"), json!("thread-a"), json!("-")]
    );
    assert!(!observed["argv"].to_string().contains("--last"));
}

#[tokio::test]
async fn pi_automatic_retry_is_not_completion() {
    let root = tempfile::tempdir().unwrap();
    let path = descriptor(
        root.path(),
        "pi",
        json!({"events":[{"type":"session","id":"pi-id"},{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"Retry"}],"stopReason":"stop"}},{"type":"agent_end","willRetry":true}]}),
    );
    run_wrapper(&path).await.unwrap();
    assert_eq!(result(&path)["state"], "uncertain");
    let root2 = tempfile::tempdir().unwrap();
    let path2 = descriptor(
        root2.path(),
        "pi",
        json!({"events":[{"type":"session","id":"pi-id"},{"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"Done"}],"stopReason":"stop"}},{"type":"agent_end","willRetry":false},{"type":"agent_settled","aborted":false}]}),
    );
    assert_eq!(run_wrapper(&path2).await.unwrap(), 0);
    assert_eq!(result(&path2)["state"], "completed");
}

#[tokio::test]
async fn private_environment_injection_and_public_redaction() {
    let root = tempfile::tempdir().unwrap();
    let secret = root.path().join("secret");
    fs::write(&secret, "example-private-token\n").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    let path = descriptor(
        root.path(),
        "codex",
        json!({"stderr":true,"events":[{"type":"thread.started","thread_id":"thread"},{"type":"item.completed","item":{"type":"agent_message","text":"Token REPLACE_SECRET"}},{"type":"turn.completed","usage":{"input_tokens":3}}]}),
    );
    modify(
        &path,
        |v| v["environment"] = json!({"mode":"allowlist","set":{"BLOCKED":"value"},"secret_files":{"TASK_SECRET":secret}}),
    );
    run_wrapper(&path).await.unwrap();
    let observed: Value =
        serde_json::from_slice(&fs::read(root.path().join("observed.json")).unwrap()).unwrap();
    assert_eq!(observed["secret"], "example-private-token");
    assert!(observed["path"].is_null());
    assert!(!events(&path).contains("example-private-token"));
    assert!(events(&path).contains("[redacted]"));
    assert!(
        !fs::read_to_string(&path)
            .unwrap()
            .contains("example-private-token")
    );
}

#[tokio::test]
async fn malformed_truncated_and_oversized_protocols_fail_closed() {
    for config in [json!({"truncated":true}), json!({"oversized":true})] {
        let root = tempfile::tempdir().unwrap();
        let path = descriptor(root.path(), "codex", config);
        assert_eq!(run_wrapper(&path).await.unwrap(), 1);
        assert_eq!(result(&path)["state"], "failed");
    }
}

#[tokio::test]
async fn timeout_is_bounded_and_credential_file_permissions_are_checked() {
    let root = tempfile::tempdir().unwrap();
    let path = descriptor(root.path(), "codex", json!({"delay":10}));
    modify(&path, |v| v["options"] = json!({"timeout_seconds":1}));
    let start = std::time::Instant::now();
    run_wrapper(&path).await.unwrap();
    assert!(start.elapsed().as_secs() < 5);
    assert_eq!(result(&path)["state"], "failed");
    let root = tempfile::tempdir().unwrap();
    let secret = root.path().join("bad-secret");
    fs::write(&secret, "private").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o644)).unwrap();
    let path = descriptor(root.path(), "codex", json!({}));
    modify(&path, |v| {
        v["environment"] = json!({"secret_files":{"TASK_SECRET":secret}})
    });
    run_wrapper(&path).await.unwrap();
    assert!(!root.path().join("observed.json").exists());
    assert_eq!(result(&path)["state"], "failed");
}

async fn services(root: &Path) -> (std::sync::Arc<SessionService>, std::sync::Arc<ChatService>) {
    let policy = ResourcePolicy {
        host_memory_reserve_bytes: 0,
        host_memory_reserve_percent: 0,
        max_concurrent_jobs: 10,
        cpu_slot_budget: Some(10),
        disk_floor_bytes: 0,
        ..ResourcePolicy::default()
    };
    let sessions = SessionService::open(&root.join("state"), &executables().1, "chat-test", policy)
        .await
        .unwrap();
    let chats = ChatService::open(
        sessions.clone(),
        executables().0,
        goblins_core::harness::Sandbox::start(
            Path::new("bwrap"),
            std::path::PathBuf::from("/nonexistent/owner-home"),
        )
        .await,
    )
    .await
    .unwrap();
    (sessions, chats)
}
async fn create(chats: &ChatService, root: &Path) {
    create_goblin(chats, root, "chat-one").await;
}
async fn create_goblin(chats: &ChatService, root: &Path, id: &str) -> ChatRecord {
    chats.grant_outside_sandbox(id, root).await.unwrap();
    let request: ChatCreateRequest = serde_json::from_value(json!({"id":id,"kind":"codex",
        "executable":executables().0,"cwd":root,"options":{"sandbox":{"mode":"outside_sandbox"}}}))
    .unwrap();
    chats.create(request).await.unwrap()
}
fn finish(root: &Path) {
    let path = root.join("terminals.json");
    let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for t in value.as_object_mut().unwrap().values_mut() {
        t["state"] = json!("finished");
        t["pid"] = Value::Null;
        t["exit_code"] = json!(0);
    }
    fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
}

async fn completed_chat(
    root: &Path,
) -> (std::sync::Arc<SessionService>, std::sync::Arc<ChatService>) {
    fs::write(root.join("provider.json"), serde_json::to_vec(&json!({"events":[{"type":"thread.started","thread_id":"stable-thread"},{"type":"turn.completed"}]})).unwrap()).unwrap();
    let (sessions, chats) = services(root).await;
    create(&chats, root).await;
    chats
        .turn(
            "chat-one",
            TurnRequest {
                id: "first".into(),
                text: "Work".into(),
            },
        )
        .await
        .unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let terminals: Value =
        serde_json::from_slice(&fs::read(root.join("terminals.json")).unwrap()).unwrap();
    run_wrapper(Path::new(terminals["t1"]["argv"][2].as_str().unwrap()))
        .await
        .unwrap();
    finish(root);
    sessions.tick().await.unwrap();
    chats.tick().await.unwrap();
    assert_eq!(
        chats.status("chat-one").await.unwrap().turns[0].state,
        TurnState::Completed
    );
    (sessions, chats)
}

#[tokio::test]
async fn takeover_waiting_on_the_idle_check_cannot_start_after_stop() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = completed_chat(root.path()).await;
    let mut takeover = Box::pin(chats.takeover(
        "chat-one",
        TakeoverRequest {
            operation_id: "late".into(),
        },
    ));

    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        chats
            .when_quiet(Path::new("/"), |_| async {
                assert!(futures_util::poll!(&mut takeover).is_pending());
                sessions.store.shutdown.cancel();
                Ok::<_, goblins_core::harness::HarnessError>(())
            })
            .await
            .unwrap();
        assert!(
            takeover
                .await
                .unwrap_err()
                .to_string()
                .contains("engine is stopping")
        );
        assert!(chats.takeovers("chat-one").await.unwrap().is_empty());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_turn_refused_before_session_admission_stays_queued_for_restart() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = services(root.path()).await;
    create(&chats, root.path()).await;
    let request = TurnRequest {
        id: "waiting".into(),
        text: "Work".into(),
    };
    let queued = chats.turn("chat-one", request).await.unwrap();

    sessions.store.shutdown.cancel();
    chats.tick().await.unwrap();
    drop(chats);
    drop(sessions);
    let (sessions, chats) = services(root.path()).await;

    assert_eq!(
        chats.status("chat-one").await.unwrap().turns[0].state,
        TurnState::Queued
    );
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    assert_eq!(
        sessions
            .status(&queued.session_id)
            .await
            .unwrap()
            .launch_state,
        "running"
    );
    let terminals: Value =
        serde_json::from_slice(&fs::read(root.path().join("terminals.json")).unwrap()).unwrap();
    assert_eq!(terminals.as_object().unwrap().len(), 1);
}

#[tokio::test]
async fn takeover_intent_survives_restart_blocks_turns_and_cancels_without_launch() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = completed_chat(root.path()).await;
    let request = TakeoverRequest {
        operation_id: "manual-1".into(),
    };
    let takeover = chats.takeover("chat-one", request.clone()).await.unwrap();
    assert_eq!(takeover.state, TurnState::Queued);
    let active = chats
        .when_quiet(Path::new("/"), |active| async {
            Ok::<_, goblins_core::harness::HarnessError>(active)
        })
        .await
        .unwrap();
    assert_eq!(active.len(), 1);
    assert!(active[0].contains("manual-1"));
    assert_eq!(takeover.provider_session_id, "stable-thread");
    assert!(sessions.status(&takeover.session_id).await.is_err());
    assert!(
        chats
            .turn(
                "chat-one",
                TurnRequest {
                    id: "next".into(),
                    text: "Continue".into()
                }
            )
            .await
            .is_err()
    );
    assert!(
        chats
            .takeover(
                "chat-one",
                TakeoverRequest {
                    operation_id: "manual-2".into()
                }
            )
            .await
            .is_err()
    );
    drop(chats);
    drop(sessions);
    let (sessions, chats) = services(root.path()).await;
    let recovered = chats.takeover("chat-one", request).await.unwrap();
    assert_eq!(recovered.session_id, takeover.session_id);
    assert_eq!(chats.takeovers("chat-one").await.unwrap().len(), 1);
    assert_eq!(
        chats
            .cancel_takeover("chat-one", "manual-1", "cancel-manual-1")
            .await
            .unwrap()
            .state,
        TurnState::Cancelled
    );
    assert_eq!(
        chats
            .cancel_takeover("chat-one", "manual-1", "cancel-manual-1")
            .await
            .unwrap()
            .state,
        TurnState::Cancelled
    );
    assert!(
        chats
            .cancel_takeover("chat-one", "manual-1", "different-cancellation")
            .await
            .is_err()
    );
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let terminals: Value =
        serde_json::from_slice(&fs::read(root.path().join("terminals.json")).unwrap()).unwrap();
    assert_eq!(
        terminals.as_object().unwrap().len(),
        1,
        "a cancelled queued takeover must not run"
    );
    chats
        .turn(
            "chat-one",
            TurnRequest {
                id: "next".into(),
                text: "Continue".into(),
            },
        )
        .await
        .unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let terminals: Value =
        serde_json::from_slice(&fs::read(root.path().join("terminals.json")).unwrap()).unwrap();
    let descriptor: Value =
        serde_json::from_slice(&fs::read(terminals["t2"]["argv"][2].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(descriptor["resume_id"], "stable-thread");
    assert_eq!(descriptor["interactive"], false);
}

#[tokio::test]
async fn takeover_missing_or_substituted_receipt_blocks_continuation_without_replay() {
    for wrong_receipt in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (sessions, chats) = completed_chat(root.path()).await;
        let takeover = chats
            .takeover(
                "chat-one",
                TakeoverRequest {
                    operation_id: "manual".into(),
                },
            )
            .await
            .unwrap();
        chats.tick().await.unwrap();
        sessions.tick().await.unwrap();
        chats.tick().await.unwrap();
        let terminals: Value =
            serde_json::from_slice(&fs::read(root.path().join("terminals.json")).unwrap()).unwrap();
        assert_eq!(terminals["t2"]["argv"][1], "internal-harness-interactive");
        let descriptor = PathBuf::from(terminals["t2"]["argv"][2].as_str().unwrap());
        if wrong_receipt {
            // This fixture deliberately forges a different conversation, so
            // the service must refuse even a nominally successful exit.
            write_json(&descriptor.parent().unwrap().join("result.json"),&json!({"version":1,"turn_id":"manual","state":"completed","provider_session_id":"another-thread","exit_code":0,"error":null})).unwrap();
        }
        finish(root.path());
        sessions.tick().await.unwrap();
        chats.tick().await.unwrap();
        let record = chats.takeovers("chat-one").await.unwrap().remove(0);
        assert_eq!(record.state, TurnState::Uncertain);
        assert_eq!(record.provider_session_id, "stable-thread");
        assert!(
            chats
                .turn(
                    "chat-one",
                    TurnRequest {
                        id: "next".into(),
                        text: "Continue".into()
                    }
                )
                .await
                .is_err()
        );
        drop(chats);
        drop(sessions);
        let (sessions, chats) = services(root.path()).await;
        assert_eq!(
            chats
                .takeover(
                    "chat-one",
                    TakeoverRequest {
                        operation_id: "manual".into()
                    }
                )
                .await
                .unwrap()
                .session_id,
            takeover.session_id
        );
        chats.tick().await.unwrap();
        sessions.tick().await.unwrap();
        let terminals: Value =
            serde_json::from_slice(&fs::read(root.path().join("terminals.json")).unwrap()).unwrap();
        assert_eq!(terminals.as_object().unwrap().len(), 2);
    }
}

#[tokio::test]
async fn takeover_requires_a_confirmed_inactive_conversation_and_exact_child() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = services(root.path()).await;
    create(&chats, root.path()).await;
    assert!(
        chats
            .takeover(
                "chat-one",
                TakeoverRequest {
                    operation_id: "manual".into()
                }
            )
            .await
            .is_err()
    );
    chats
        .turn(
            "chat-one",
            TurnRequest {
                id: "first".into(),
                text: "Work".into(),
            },
        )
        .await
        .unwrap();
    assert!(
        chats
            .takeover(
                "chat-one",
                TakeoverRequest {
                    operation_id: "manual".into()
                }
            )
            .await
            .is_err()
    );
    chats.cancel("chat-one", "first", "stop").await.unwrap();
    assert!(
        chats
            .takeover(
                "chat-one",
                TakeoverRequest {
                    operation_id: "manual".into()
                }
            )
            .await
            .is_err()
    );
    drop(chats);
    drop(sessions);

    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = completed_chat(root.path()).await;
    let takeover = chats
        .takeover(
            "chat-one",
            TakeoverRequest {
                operation_id: "manual".into(),
            },
        )
        .await
        .unwrap();
    sessions
        .start(SessionStartRequest {
            id: takeover.session_id,
            cwd: root.path().into(),
            argv: vec![executables().0.to_string_lossy().into_owned()],
            resources: Default::default(),
            priority: 0,
        })
        .await
        .unwrap();
    chats.tick().await.unwrap();
    assert_eq!(
        chats.takeovers("chat-one").await.unwrap()[0].state,
        TurnState::Uncertain
    );
}

#[tokio::test]
async fn interactive_wrapper_requires_a_real_pty_and_never_weakens_review() {
    let root = tempfile::tempdir().unwrap();
    let path = descriptor(root.path(), "codex", json!({}));
    modify(&path, |value| {
        value["interactive"] = json!(true);
        value["resume_id"] = json!("stable-thread");
    });
    assert_eq!(run_interactive(&path).await.unwrap(), 1);
    assert_eq!(result(&path)["state"], "failed");
    assert!(!root.path().join("observed.json").exists());
    assert!(
        run_interactive(&path).await.is_err(),
        "the wrapper invocation has one durable claim"
    );
    let root = tempfile::tempdir().unwrap();
    let path = descriptor(root.path(), "codex", json!({}));
    modify(&path, |value| {
        value["interactive"] = json!(true);
        value["resume_id"] = json!("stable-thread");
        value["options"]["restricted_review"] = json!(true);
    });
    assert!(run_interactive(&path).await.is_err());
    assert!(!path.parent().unwrap().join("claimed").exists());
}

#[tokio::test]
async fn durable_chat_dispatch_resumes_without_duplicate_launch() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("provider.json"),serde_json::to_vec(&json!({"events":[{"type":"thread.started","thread_id":"stable-thread"},{"type":"turn.completed"}]})).unwrap()).unwrap();
    let (sessions, chats) = services(root.path()).await;
    create(&chats, root.path()).await;
    let turn = TurnRequest {
        id: "turn-1".into(),
        text: "Build it".into(),
    };
    assert_eq!(
        chats.turn("chat-one", turn.clone()).await.unwrap().state,
        TurnState::Queued
    );
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let terms: Value =
        serde_json::from_slice(&fs::read(root.path().join("terminals.json")).unwrap()).unwrap();
    let descriptor = PathBuf::from(terms["t1"]["argv"][2].as_str().unwrap());
    run_wrapper(&descriptor).await.unwrap();
    finish(root.path());
    sessions.tick().await.unwrap();
    chats.tick().await.unwrap();
    let first = chats.status("chat-one").await.unwrap();
    assert_eq!(first.turns[0].state, TurnState::Completed);
    let events = chats.events("chat-one", "turn-1", 0, 100).await.unwrap();
    assert!(!events.is_empty());
    assert!(
        chats
            .events("chat-one", "turn-1", events.last().unwrap().seq, 100)
            .await
            .unwrap()
            .is_empty()
    );
    drop(chats);
    drop(sessions);
    let (sessions, chats) = services(root.path()).await;
    assert_eq!(
        chats.turn("chat-one", turn).await.unwrap().state,
        TurnState::Completed
    );
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(root.path().join("terminals.json")).unwrap())
            .unwrap()
            .as_object()
            .unwrap()
            .len(),
        1
    );
    chats
        .turn(
            "chat-one",
            TurnRequest {
                id: "turn-2".into(),
                text: "Continue".into(),
            },
        )
        .await
        .unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let terms: Value =
        serde_json::from_slice(&fs::read(root.path().join("terminals.json")).unwrap()).unwrap();
    let descriptor: Value =
        serde_json::from_slice(&fs::read(terms["t2"]["argv"][2].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(descriptor["resume_id"], "stable-thread");
}

#[tokio::test]
async fn missing_receipt_is_uncertain_and_queued_cancel_never_launches() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = services(root.path()).await;
    create(&chats, root.path()).await;
    chats
        .turn(
            "chat-one",
            TurnRequest {
                id: "first".into(),
                text: "Work".into(),
            },
        )
        .await
        .unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    finish(root.path());
    sessions.tick().await.unwrap();
    chats.tick().await.unwrap();
    assert_eq!(
        chats.status("chat-one").await.unwrap().turns[0].state,
        TurnState::Uncertain
    );
    assert!(
        chats
            .turn(
                "chat-one",
                TurnRequest {
                    id: "second".into(),
                    text: "More".into()
                }
            )
            .await
            .is_err()
    );
    let root = tempfile::tempdir().unwrap();
    let (_, chats) = services(root.path()).await;
    create(&chats, root.path()).await;
    chats
        .turn(
            "chat-one",
            TurnRequest {
                id: "first".into(),
                text: "Work".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        chats
            .cancel("chat-one", "first", "cancel-one")
            .await
            .unwrap()
            .state,
        TurnState::Cancelled
    );
    chats.tick().await.unwrap();
    assert!(!root.path().join("terminals.json").exists());
}

fn launched_terminals(root: &Path) -> usize {
    serde_json::from_slice::<Value>(&fs::read(root.join("terminals.json")).unwrap())
        .unwrap()
        .as_object()
        .unwrap()
        .len()
}

fn request(id: &str, text: &str) -> TurnRequest {
    TurnRequest {
        id: id.into(),
        text: text.into(),
    }
}

async fn second_turn_ends(
    root: &Path,
    provider: Value,
) -> (std::sync::Arc<SessionService>, std::sync::Arc<ChatService>) {
    let (sessions, chats) = completed_chat(root).await;
    chats
        .turn("chat-one", request("second", "Keep going"))
        .await
        .unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    fs::write(
        root.join("provider.json"),
        serde_json::to_vec(&provider).unwrap(),
    )
    .unwrap();
    run_wrapper(Path::new(newest_descriptor_path(root).as_str()))
        .await
        .unwrap();
    finish(root);
    sessions.tick().await.unwrap();
    chats.tick().await.unwrap();
    (sessions, chats)
}

fn newest_descriptor_path(root: &Path) -> String {
    let terminals: Value =
        serde_json::from_slice(&fs::read(root.join("terminals.json")).unwrap()).unwrap();
    terminals[format!("t{}", launched_terminals(root))]["argv"][2]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn queued(chats: &ChatService) -> Vec<goblins_core::harness::QueuedMessage> {
    chats.status("chat-one").await.unwrap().message_queue
}

#[tokio::test]
async fn a_queued_message_never_passes_an_uncertain_turn_even_when_sent_next() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = services(root.path()).await;
    create(&chats, root.path()).await;
    chats
        .turn("chat-one", request("first", "Work"))
        .await
        .unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    finish(root.path());
    sessions.tick().await.unwrap();
    chats.tick().await.unwrap();
    assert_eq!(
        chats.status("chat-one").await.unwrap().turns[0].state,
        TurnState::Uncertain
    );

    chats
        .enqueue("chat-one", request("later", "Then this"))
        .await
        .unwrap();
    chats.tick().await.unwrap();
    let promoted = chats
        .queue_action(
            "chat-one",
            "later",
            QueueAction::SendNext {
                expected_revision: 1,
            },
        )
        .await
        .unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();

    assert_eq!(promoted.revision, 2);
    let waiting = queued(&chats).await;
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].state, MessageQueueState::Pending);
    assert_eq!(
        waiting[0].blocked_reason.as_deref(),
        Some("An earlier invocation is uncertain; reconcile it before continuing.")
    );
    assert_eq!(chats.status("chat-one").await.unwrap().turns.len(), 1);
    assert_eq!(
        launched_terminals(root.path()),
        1,
        "nothing was launched again"
    );
}

#[tokio::test]
async fn a_queued_message_waits_after_a_failed_turn_until_the_owner_sends_it_next() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = second_turn_ends(
        root.path(),
        json!({"events":[{"type":"thread.started","thread_id":"stable-thread"}],"exit":1}),
    )
    .await;
    let turns = chats.status("chat-one").await.unwrap().turns;
    assert_eq!(turns[1].state, TurnState::Failed, "{:?}", turns[1]);

    chats
        .enqueue("chat-one", request("later", "Try once more"))
        .await
        .unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let waiting = queued(&chats).await;
    assert_eq!(
        waiting[0].blocked_reason.as_deref(),
        Some("Previous work needs review. Choose Send next to explicitly resume when safe.")
    );
    assert_eq!(
        launched_terminals(root.path()),
        2,
        "a failed turn is not followed by itself"
    );

    chats
        .queue_action(
            "chat-one",
            "later",
            QueueAction::SendNext {
                expected_revision: 1,
            },
        )
        .await
        .unwrap();
    let stale = chats
        .queue_action(
            "chat-one",
            "later",
            QueueAction::Cancel {
                expected_revision: 1,
            },
        )
        .await;
    chats.tick().await.unwrap();

    assert!(stale.is_err(), "a stale revision changes nothing");
    let chat = chats.status("chat-one").await.unwrap();
    assert!(chat.message_queue.is_empty());
    let resumed = chat.turns.iter().find(|turn| turn.id == "later").unwrap();
    assert_eq!(resumed.text, "Try once more");
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    assert_eq!(
        launched_terminals(root.path()),
        3,
        "exactly one turn is admitted"
    );
    let descriptor: Value =
        serde_json::from_slice(&fs::read(newest_descriptor_path(root.path())).unwrap()).unwrap();
    assert_eq!(descriptor["resume_id"], "stable-thread");
}

#[tokio::test]
async fn send_next_chosen_while_a_turn_runs_is_no_leave_to_resume_after_it_is_cancelled() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = completed_chat(root.path()).await;
    chats
        .turn("chat-one", request("second", "Keep going"))
        .await
        .unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    chats
        .enqueue("chat-one", request("later", "After that"))
        .await
        .unwrap();
    chats
        .queue_action(
            "chat-one",
            "later",
            QueueAction::SendNext {
                expected_revision: 1,
            },
        )
        .await
        .unwrap();
    chats.tick().await.unwrap();
    assert_eq!(
        queued(&chats).await[0].blocked_reason.as_deref(),
        Some("Waiting for the goblin to finish its current turn.")
    );

    chats
        .cancel("chat-one", "second", "cancel-second")
        .await
        .unwrap();
    for _ in 0..3 {
        sessions.tick().await.unwrap();
        chats.tick().await.unwrap();
    }

    let chat = chats.status("chat-one").await.unwrap();
    assert_eq!(
        chat.turns[1].state,
        TurnState::Cancelled,
        "{:?}",
        chat.turns[1]
    );
    assert_eq!(
        chat.turns.len(),
        2,
        "the cancelled turn is not followed by itself"
    );
    assert_eq!(chat.message_queue.len(), 1);
    assert_eq!(chat.message_queue[0].state, MessageQueueState::Pending);
    assert!(chat.message_queue[0].blocked_reason.is_some());
    assert_eq!(launched_terminals(root.path()), 2);
}

#[tokio::test]
async fn an_edit_from_a_second_client_on_an_old_revision_loses_no_text_and_sends_nothing() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = completed_chat(root.path()).await;
    chats
        .turn("chat-one", request("second", "Keep going"))
        .await
        .unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    chats
        .enqueue("chat-one", request("later", "First words"))
        .await
        .unwrap();
    let seen_by_both = queued(&chats).await[0].revision;

    let first = chats
        .queue_action(
            "chat-one",
            "later",
            QueueAction::Edit {
                expected_revision: seen_by_both,
                text: "Words from the phone".into(),
            },
        )
        .await
        .unwrap();
    let second = chats
        .queue_action(
            "chat-one",
            "later",
            QueueAction::Edit {
                expected_revision: seen_by_both,
                text: "Words from the desk".into(),
            },
        )
        .await;
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();

    assert_eq!(first.revision, seen_by_both + 1);
    assert!(
        matches!(
            second,
            Err(goblins_core::harness::HarnessError::Conflict(_))
        ),
        "{:?}",
        second.map(|message| message.text)
    );
    let waiting = queued(&chats).await;
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].text, "Words from the phone");
    assert_eq!(waiting[0].revision, seen_by_both + 1);
    assert_eq!(waiting[0].state, MessageQueueState::Pending);
    assert_eq!(
        launched_terminals(root.path()),
        2,
        "a conflict sends nothing"
    );
    let empty = chats
        .queue_action(
            "chat-one",
            "later",
            QueueAction::Edit {
                expected_revision: first.revision,
                text: "  ".into(),
            },
        )
        .await;
    assert!(empty.is_err());
    assert_eq!(queued(&chats).await[0].text, "Words from the phone");
}

#[tokio::test]
async fn changed_resume_identity_and_incomplete_followup_never_report_success() {
    let root = tempfile::tempdir().unwrap();
    let path = descriptor(
        root.path(),
        "codex",
        json!({"events":[{"type":"thread.started","thread_id":"wrong-thread"},{"type":"turn.completed"}]}),
    );
    modify(&path, |v| v["resume_id"] = json!("expected-thread"));
    run_wrapper(&path).await.unwrap();
    assert_eq!(result(&path)["state"], "failed");
    let root = tempfile::tempdir().unwrap();
    let path = descriptor(
        root.path(),
        "codex",
        json!({"events":[{"type":"thread.started","thread_id":"a"},{"type":"turn.completed"},{"type":"turn.started"}]}),
    );
    run_wrapper(&path).await.unwrap();
    assert_eq!(result(&path)["state"], "uncertain");
}

#[tokio::test]
async fn direct_session_cannot_substitute_a_durable_chat_child() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = services(root.path()).await;
    create(&chats, root.path()).await;
    let turn = chats
        .turn(
            "chat-one",
            TurnRequest {
                id: "first".into(),
                text: "Work".into(),
            },
        )
        .await
        .unwrap();
    sessions
        .start(SessionStartRequest {
            id: turn.session_id,
            cwd: root.path().into(),
            argv: vec![executables().0.to_string_lossy().into_owned()],
            resources: Default::default(),
            priority: 0,
        })
        .await
        .unwrap();
    chats.tick().await.unwrap();
    assert_eq!(
        chats.status("chat-one").await.unwrap().turns[0].state,
        TurnState::Uncertain
    );
    assert!(!root.path().join("terminals.json").exists());
}

#[tokio::test]
async fn installations_with_the_same_session_name_pin_distinct_sockets() {
    let mut sockets = Vec::new();
    for _ in 0..2 {
        let root = tempfile::tempdir().unwrap();
        let (sessions, chats) = services(root.path()).await;
        create(&chats, root.path()).await;
        chats
            .turn(
                "chat-one",
                TurnRequest {
                    id: "first".into(),
                    text: "Work".into(),
                },
            )
            .await
            .unwrap();
        chats.tick().await.unwrap();
        sessions.tick().await.unwrap();
        let lines = fs::read_to_string(root.path().join("calls.jsonl")).unwrap();
        let record: Value = serde_json::from_str(lines.lines().next().unwrap()).unwrap();
        let socket = record["socket"].as_str().unwrap().to_owned();
        assert!(socket.contains("goblins-hc-"));
        assert!(socket.len() < 80);
        sockets.push(socket);
    }
    assert_ne!(sockets[0], sockets[1]);
}

#[tokio::test]
async fn native_mcp_configs_use_only_scoped_descriptor_paths() {
    for kind in ["claude_code", "codex", "pi"] {
        let root = tempfile::tempdir().unwrap();
        let path = descriptor(root.path(), kind, json!({}));
        modify(
            &path,
            |v| v["options"]["mcp_bridge"] = json!({"command":executables().0,"args":["mcp","--bridge",root.path().join("bridge.json")]}),
        );
        run_wrapper(&path).await.unwrap();
        let observed: Value =
            serde_json::from_slice(&fs::read(root.path().join("observed.json")).unwrap()).unwrap();
        let args = observed["argv"].to_string();
        match kind {
            "claude_code" => {
                assert!(args.contains("--mcp-config"));
                let config: Value = serde_json::from_slice(
                    &fs::read(path.parent().unwrap().join("mcp.json")).unwrap(),
                )
                .unwrap();
                let server = config["mcpServers"]
                    .as_object()
                    .unwrap()
                    .values()
                    .next()
                    .unwrap();
                assert_eq!(server["args"][1], "--bridge");
                assert!(!server.to_string().contains("capability_token"));
            }
            "codex" => {
                assert!(args.contains("mcp_servers.goblins_"));
                assert!(args.contains(".required=true"));
            }
            "pi" => {
                assert!(args.contains("builtin:mcp"));
                let source =
                    fs::read_to_string(path.parent().unwrap().join("goblins-mcp.ts")).unwrap();
                assert!(source.contains("pi.registerMcpServer"));
                assert!(source.contains("process.exit(78)"));
            }
            _ => unreachable!(),
        }
        assert!(!args.contains("--state-dir"));
    }
}

#[tokio::test]
async fn restricted_review_uses_native_discovery_controls_and_rejects_pi_mcp() {
    for (kind, required) in [
        (
            "claude_code",
            vec![
                "--restricted",
                "--strict-mcp-config",
                "Read,Glob,Grep",
                "plan",
            ],
        ),
        (
            "codex",
            vec!["--ignore-user-config", "--ignore-rules", "read-only"],
        ),
        (
            "pi",
            vec![
                "--no-extensions",
                "--no-mcp",
                "--no-approve",
                "read,grep,find,ls",
            ],
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = descriptor(root.path(), kind, json!({}));
        modify(&path, |v| v["options"]["restricted_review"] = json!(true));
        run_wrapper(&path).await.unwrap();
        let observed: Value =
            serde_json::from_slice(&fs::read(root.path().join("observed.json")).unwrap()).unwrap();
        let args = observed["argv"].as_array().unwrap();
        for flag in required {
            assert!(
                args.iter().any(|arg| arg.as_str() == Some(flag)),
                "missing {flag} for {kind}"
            );
        }
        assert!(
            !args
                .iter()
                .any(|arg| arg.as_str() == Some("mcp_servers={}"))
        );
    }
    let root = tempfile::tempdir().unwrap();
    let path = descriptor(root.path(), "pi", json!({}));
    modify(&path, |v| {
        v["options"]["restricted_review"] = json!(true);
        v["options"]["mcp_bridge"] = json!({"command":executables().0,"args":[]});
    });
    assert!(run_wrapper(&path).await.is_err());
    assert!(
        !root.path().join("observed.json").exists(),
        "invalid review must not start a provider"
    );
}

#[test]
fn a_chat_request_cannot_name_its_own_mounts() {
    for named in [
        json!({"runtime_readonly_paths": ["/opt/tool"]}),
        json!({"credential_mounts": [{"path": "/home/avery/.pi/agent", "writable": true}]}),
    ] {
        let mut sandbox = json!({"mode": "project_write"});
        sandbox
            .as_object_mut()
            .unwrap()
            .extend(named.as_object().unwrap().clone());

        let parsed = serde_json::from_value::<ChatCreateRequest>(json!({
            "id": "chat-mounts", "kind": "codex", "executable": "/bin/true", "cwd": "/srv/project",
            "options": {"sandbox": sandbox}
        }));

        let error = parsed.unwrap_err().to_string();
        assert!(error.contains("unknown field"), "{named}: {error}");
    }
}

#[tokio::test]
async fn a_sandboxed_project_inside_or_around_the_state_folder_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = services(root.path()).await;
    let state = sessions.state_dir.canonicalize().unwrap();
    let project = root.path().join("project");
    for folder in [
        state.join("secrets"),
        state.join("agents/other-agent/home/default"),
        project.clone(),
    ] {
        fs::create_dir_all(&folder).unwrap();
    }
    for (id, cwd, admitted) in [
        ("chat-secrets", state.join("secrets"), false),
        (
            "chat-other-home",
            state.join("agents/other-agent/home/default"),
            false,
        ),
        ("chat-around", root.path().to_owned(), false),
        ("chat-project", project.clone(), true),
    ] {
        let request: ChatCreateRequest = serde_json::from_value(json!({
            "id": id, "kind": "codex", "executable": executables().0, "cwd": cwd,
            "options": {"sandbox": {"mode": "project_write"}}
        }))
        .unwrap();

        let created = chats.create(request).await;

        match created {
            Ok(_) => assert!(admitted, "{id} was created"),
            Err(error) => {
                assert!(!admitted, "{id}: {error}");
                assert!(error.to_string().contains("state folder"), "{id}: {error}");
            }
        }
    }
}

#[tokio::test]
async fn a_chat_saved_with_caller_mounts_or_no_sandbox_opens_sandboxed_without_them() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = services(root.path()).await;
    create(&chats, root.path()).await;
    drop(chats);
    let database = rusqlite::Connection::open(sessions.state_dir.join("state.sqlite3")).unwrap();
    database
        .execute_batch(
            "UPDATE harness_chats SET stored=json_set(stored,'$.spec.options.sandbox.mode','disabled','$.spec.options.sandbox.runtime_readonly_paths',json('[\"/opt/tool\"]'),'$.spec.options.sandbox.credential_mounts',json('[]'));
             CREATE TABLE harness_sandbox_upgrade_v1(singleton INTEGER PRIMARY KEY);",
        )
        .unwrap();

    let reopened = ChatService::open(
        sessions.clone(),
        executables().0,
        goblins_core::harness::Sandbox::start(
            Path::new("bwrap"),
            std::path::PathBuf::from("/nonexistent/owner-home"),
        )
        .await,
    )
    .await
    .unwrap();

    assert_eq!(reopened.status("chat-one").await.unwrap().id, "chat-one");
    let stored: String = database
        .query_row("SELECT stored FROM harness_chats", [], |row| row.get(0))
        .unwrap();
    assert!(!stored.contains("runtime_readonly_paths"), "{stored}");
    assert!(!stored.contains("credential_mounts"), "{stored}");
    let stored: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(
        stored["spec"]["options"]["sandbox"]["mode"],
        "project_write"
    );
}

#[tokio::test]
async fn plan_standard_and_full_map_to_the_three_modes() {
    for (id, sandbox, mode, contained) in [
        ("chat-unsaid", json!({}), "project_write", true),
        (
            "chat-plan",
            json!({"mode": "project_readonly"}),
            "project_readonly",
            true,
        ),
        (
            "chat-standard",
            json!({"mode": "project_write"}),
            "project_write",
            true,
        ),
        (
            "chat-full",
            json!({"mode": "outside_sandbox"}),
            "outside_sandbox",
            false,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (sessions, chats) = services(root.path()).await;
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        if !contained {
            chats.grant_outside_sandbox(id, &project).await.unwrap();
        }
        let request: ChatCreateRequest = serde_json::from_value(json!({"id": id, "kind": "codex",
            "executable": executables().0, "cwd": project, "options": {"sandbox": sandbox}}))
        .unwrap();
        chats.create(request).await.unwrap();

        let turn = chats
            .turn(
                id,
                TurnRequest {
                    id: "first".into(),
                    text: "Work".into(),
                },
            )
            .await
            .unwrap();
        chats.tick().await.unwrap();
        sessions.tick().await.unwrap();

        let session = sessions.status(&turn.session_id).await.unwrap();
        assert_eq!(
            session.launch_state, "running",
            "{id}: {:?}",
            session.queue_reasons
        );
        let terminals: Value =
            serde_json::from_slice(&fs::read(root.path().join("terminals.json")).unwrap()).unwrap();
        let path = terminals[session.address.unwrap()]["argv"][2]
            .as_str()
            .unwrap();
        let launched: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(launched["options"]["sandbox"]["mode"], mode, "{id}");
        assert_eq!(
            launched["containment"].get("bubblewrap").is_some(),
            contained,
            "{id}"
        );
        assert_eq!(launched["containment"] == "uncontained", !contained, "{id}");
        finish(root.path());
        sessions.tick().await.unwrap();
    }
}

#[tokio::test]
async fn working_outside_the_sandbox_is_bound_to_one_chat_instance_and_folder_until_it_ends() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = services(root.path()).await;
    let other = root.path().join("other");
    fs::create_dir(&other).unwrap();
    let request = || -> ChatCreateRequest {
        serde_json::from_value(json!({"id": "chat-full", "kind": "codex",
            "executable": executables().0, "cwd": root.path(),
            "options": {"sandbox": {"mode": "outside_sandbox"}}}))
        .unwrap()
    };
    let database = || rusqlite::Connection::open(root.path().join("state/state.sqlite3")).unwrap();
    let first_turn = || TurnRequest {
        id: "first".into(),
        text: "Work".into(),
    };
    let before = goblins_core::state::now_ms();

    let ungranted = chats.create(request()).await.unwrap_err();
    chats
        .grant_outside_sandbox("chat-full", &other)
        .await
        .unwrap();
    let elsewhere = chats.create(request()).await.unwrap_err();
    let grant = chats
        .grant_outside_sandbox("chat-full", root.path())
        .await
        .unwrap();
    chats.create(request()).await.unwrap();
    database()
        .execute(
            "UPDATE full_access_grants_v2 SET ends_at_ms=?1",
            [before - 1],
        )
        .unwrap();
    let ended = chats.turn("chat-full", first_turn()).await.unwrap_err();
    database()
        .execute("DELETE FROM harness_chats WHERE id='chat-full'", [])
        .unwrap();
    let held: i64 = database()
        .query_row("SELECT count(*) FROM full_access_grants_v2", [], |row| {
            row.get(0)
        })
        .unwrap();
    let recreated = chats.create(request()).await.unwrap_err();

    for refused in [&ungranted, &elsewhere, &ended, &recreated] {
        assert!(refused.to_string().contains("live grant"), "{refused}");
    }
    assert_eq!(grant.chat_id, "chat-full");
    assert_eq!(grant.cwd, root.path().canonicalize().unwrap());
    assert!(grant.granted_at_ms >= before);
    assert!(grant.ends_at_ms > grant.granted_at_ms);
    assert_eq!(held, 0);
    drop(sessions);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn real_bubblewrap_hides_outside_files_and_enforces_project_mode() {
    let outside = tempfile::tempdir().unwrap();
    let outside_file = outside.path().join("private-other-project");
    fs::write(&outside_file, "not visible").unwrap();
    for (mode, writable) in [("project_readonly", false), ("project_write", true)] {
        let root = tempfile::tempdir().unwrap();
        let path = descriptor(
            root.path(),
            "codex",
            json!({"check_sandbox":true,"outside":outside_file}),
        );
        modify(&path, |v| {
            v["options"]["sandbox"] = json!({"mode":mode,"network":"disabled"});
            v["containment"] = json!({"bubblewrap":{"program":bwrap(),"readable":[]}});
        });
        let code = run_wrapper(&path).await.unwrap();
        assert_eq!(code, 0, "{}", result(&path));
        let lines = events(&path);
        let answer = lines
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .find(|v| v["kind"] == "message")
            .unwrap();
        let proof: Value = serde_json::from_str(answer["text"].as_str().unwrap()).unwrap();
        assert_eq!(proof["outside_visible"], false);
        assert_eq!(proof["project_writable"], writable);
        assert_eq!(root.path().join("sandbox-write").exists(), writable);
    }
}

#[tokio::test]
async fn a_sandboxed_provider_gets_no_variable_of_the_engines_environment() {
    for kind in ["codex", "claude_code"] {
        let root = tempfile::tempdir().unwrap();
        let path = descriptor(root.path(), kind, json!({}));
        modify(&path, |v| {
            v["options"]["sandbox"] = json!({"mode":"project_write"});
            v["containment"] = json!({"bubblewrap":{"program":bwrap(),"readable":[]}});
            v["environment"] = json!({"set":{"BLOCKED":"value"}});
        });

        run_wrapper(&path).await.unwrap();

        let observed: Value =
            serde_json::from_slice(&fs::read(root.path().join("observed.json")).unwrap()).unwrap();
        assert_eq!(observed["engine"], Value::Null, "{kind}");
        assert_eq!(observed["blocked"], "value", "{kind}");
    }
}

#[tokio::test]
async fn a_child_environment_cannot_steer_the_loader_or_set_the_path() {
    for set in [
        json!({"LD_PRELOAD":"/tmp/planted.so"}),
        json!({"ld_library_path":"/tmp"}),
        json!({"DYLD_INSERT_LIBRARIES":"/tmp/planted.dylib"}),
        json!({"GCONV_PATH":"/tmp"}),
        json!({"HOSTALIASES":"/tmp/hosts"}),
        json!({"PATH":"/tmp"}),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = descriptor(root.path(), "codex", json!({}));
        modify(&path, |v| v["environment"] = json!({"set": set}));

        let refused = run_wrapper(&path).await;

        assert!(refused.is_err(), "{set}");
        assert!(!root.path().join("observed.json").exists(), "{set}");
    }
}
#[tokio::test]
async fn reasoning_effort_is_bound_to_the_native_provider_invocation() {
    for (kind, flag, value) in [
        ("claude_code", "--effort", "high"),
        ("codex", "-c", "model_reasoning_effort=high"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = descriptor(root.path(), kind, json!({}));
        modify(&path, |v| {
            v["model"] = json!("fixture-model");
            v["options"]["effort"] = json!("high");
        });
        run_wrapper(&path).await.unwrap();
        let observed: Value =
            serde_json::from_slice(&fs::read(root.path().join("observed.json")).unwrap()).unwrap();
        let argv = observed["argv"].as_array().unwrap();
        assert!(
            argv.windows(2)
                .any(|pair| pair == [json!(flag), json!(value)])
        );
        assert!(
            argv.windows(2)
                .any(|pair| pair == [json!("--model"), json!("fixture-model")])
        );
    }
    let root = tempfile::tempdir().unwrap();
    let path = descriptor(root.path(), "pi", json!({}));
    modify(&path, |v| {
        v["model"] = json!("fixture-model");
        v["options"]["effort"] = json!("high");
    });
    assert!(run_wrapper(&path).await.is_err());
    assert!(!root.path().join("observed.json").exists());
}

const ACP_FIXTURE: &str = include_str!("fixtures/acp_agent.py");

async fn acp_fixture(mode: &str, resume: bool) -> (tempfile::TempDir, PathBuf) {
    acp_fixture_with(mode, resume, |_| {}).await
}

async fn acp_fixture_with(
    mode: &str,
    resume: bool,
    configure: impl FnOnce(&mut Value),
) -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let path = descriptor(root.path(), "acp", json!({}));
    // The script outgrew the per-argument bound, so the adapter reads it from a file.
    let script = root.path().join("acp-agent.py");
    support::write_executable(&script, ACP_FIXTURE, "600");
    modify(&path, |value| {
        value["executable"] = json!("/usr/bin/python3");
        value["options"]["acp_arguments"] = json!([script, mode]);
        value["options"]["timeout_seconds"] = json!(1);
        if mode.starts_with("config-") {
            value["model"] = json!("chosen");
            value["options"]["effort"] = json!("high");
        }
        if resume {
            value["resume_id"] = json!("saved-acp");
        }
        configure(value);
    });
    write_json(
        &path.parent().unwrap().join("permission-policy.json"),
        &json!({"mode": "full_access", "allowed_in_chat": []}),
    )
    .unwrap();
    run_wrapper(&path).await.unwrap();
    (root, path)
}

#[tokio::test]
async fn acp_binds_streaming_to_the_loaded_session_and_answers_by_the_chats_mode() {
    for (mode, resume) in [("new", false), ("resume", true)] {
        let (_root, path) = acp_fixture(mode, resume).await;
        let receipt = result(&path);
        assert_eq!(receipt["state"], "completed");
        assert_eq!(receipt["provider_session_id"], "saved-acp");
        let journal = events(&path);
        assert!(journal.contains("current output"));
        assert!(journal.contains("permission yes"));
        assert!(journal.contains("allowed_by_mode"));
        assert!(!journal.contains("permission_requested"));
        assert!(journal.contains("acp_capabilities"));
        assert!(journal.contains("agent_plan"));
        assert!(journal.contains("fixture plan"));
        assert!(!journal.contains("foreign plan"));
        assert!(!journal.contains("old history"));
        assert!(!journal.contains("foreign output"));
    }
}

#[tokio::test]
async fn acp_sessions_receive_the_same_scoped_bridge_as_native_drivers() {
    let bridge = json!({
        "command": executables().0,
        "args": ["mcp", "--bridge", "/run/goblins/chat/bridge.json"]
    });
    let root = tempfile::tempdir().unwrap();
    let native = descriptor(root.path(), "claude_code", json!({}));
    modify(&native, |value| {
        value["options"]["mcp_bridge"] = bridge.clone()
    });
    run_wrapper(&native).await.unwrap();
    let config: Value =
        serde_json::from_slice(&fs::read(native.parent().unwrap().join("mcp.json")).unwrap())
            .unwrap();
    let native_servers: Vec<_> = config["mcpServers"].as_object().unwrap().values().collect();
    assert_eq!(native_servers.len(), 1);

    let secret = root.path().join("secret");
    fs::write(
        &secret,
        "example-private-token
",
    )
    .unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    for (mode, resume) in [("new", false), ("resume", true)] {
        let (root, path) = acp_fixture_with(mode, resume, |value| {
            value["options"]["mcp_bridge"] = bridge.clone();
            value["environment"] = json!({"secret_files":{"TASK_SECRET":secret}});
        })
        .await;
        assert_eq!(result(&path)["state"], "completed");
        let offered: Value =
            serde_json::from_slice(&fs::read(root.path().join("mcp-servers.json")).unwrap())
                .unwrap();
        assert_eq!(
            offered,
            json!([{
                "name": "goblins",
                "command": native_servers[0]["command"],
                "args": native_servers[0]["args"],
                "env": []
            }])
        );
        let written = format!(
            "{offered}{}{}{}",
            fs::read_to_string(&path).unwrap(),
            events(&path),
            result(&path)
        );
        assert!(!written.contains("example-private-token"));
    }
}

#[tokio::test]
async fn acp_keeps_the_files_an_agent_reports_editing_relative_to_its_worktree() {
    let (_root, path) = acp_fixture("edits", false).await;

    let report: Value =
        serde_json::from_slice(&fs::read(path.with_file_name("edits.json")).unwrap()).unwrap();

    assert_eq!(result(&path)["state"], "completed");
    assert_eq!(
        report,
        json!({"turn_id":"t1","paths":["src/form.rs","docs/new.txt","old.txt"],"is_truncated":true})
    );
}

#[tokio::test]
async fn acp_journals_every_session_update_as_a_typed_event() {
    let (_root, path) = acp_fixture("updates", false).await;
    assert_eq!(result(&path)["state"], "completed");
    let journal = events(&path);
    let rows: Vec<Value> = journal
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let one = |kind: &str| -> &Value {
        let found: Vec<_> = rows.iter().filter(|row| row["kind"] == kind).collect();
        assert_eq!(found.len(), 1, "expected exactly one {kind} event");
        found[0]
    };
    assert_eq!(one("user_delta")["text"], "echoed prompt");
    assert_eq!(one("thought_delta")["text"], "weighing options");
    assert_eq!(
        one("message_content")["data"]["block"],
        json!({"type":"resource_link","uri":"file:///report.md","name":"report.md"})
    );
    assert_eq!(
        one("tool_start")["data"],
        json!({
            "id": "tool-1", "name": "Edit notes", "status": "in_progress", "kind": "edit",
            "content": [
                {"type":"text","text":"editing"},
                {"type":"diff","path":"/project/notes.md","old_text":"before","new_text":"after"},
                {"type":"terminal","terminal_id":"term-1"}
            ],
            "locations": [{"path":"/project/notes.md","line":3}]
        })
    );
    assert!(!journal.contains("raw-input-marker"));
    assert_eq!(
        one("tool_end")["data"],
        json!({
            "id": "tool-1", "name": null, "status": "completed",
            "content": [{"type":"text","text":"terminal says done"}]
        })
    );
    assert_eq!(
        one("agent_plan")["data"]["entries"],
        json!([{"content":"fixture plan","status":"in_progress","priority":"high"}])
    );
    assert_eq!(
        one("agent_plan_update")["data"],
        json!({
            "plan_id": "plan-1", "format": "items", "truncated": false,
            "entries": [{"content":"identified step","status":"pending","priority":"low"}]
        })
    );
    assert_eq!(
        one("agent_plan_removed")["data"],
        json!({"plan_id":"plan-1"})
    );
    assert_eq!(
        one("available_commands")["data"],
        json!({"commands":[{"name":"review","description":"Review changes","input_hint":"scope"}]})
    );
    assert_eq!(one("current_mode")["data"], json!({"mode_id":"plan-mode"}));
    let reported = rows
        .iter()
        .find(|row| row["kind"] == "acp_config_options" && row["data"]["source"] == "update")
        .expect("config option update is journaled");
    assert_eq!(reported["data"]["options"][0]["selected"], "preset");
    assert_eq!(
        one("session_info")["data"],
        json!({"title":"Fixture session"})
    );
    assert_eq!(
        one("context_usage")["data"],
        json!({"used":1200,"size":200000,"cost":{"amount":0.42,"currency":"USD"}})
    );
    assert_eq!(
        one("notice")["data"],
        json!({"severity":"warning","title":"Rate limited","description":"Retrying soon"})
    );
    assert_eq!(
        one("compaction")["data"],
        json!({"id":"c1","status":"in_progress"})
    );
    let summary = one("compaction_summary_delta");
    assert_eq!(summary["text"], "summary so far");
    assert_eq!(summary["data"], json!({"id":"c1"}));
    assert_eq!(
        one("subagent")["data"],
        json!({"session_id":"child-1","title":"Helper"})
    );
    assert_eq!(
        one("session_message")["data"],
        json!({
            "message_id": "m1", "sender_session_id": "child-1",
            "content": [{"type":"text","text":"helper says hi"}]
        })
    );
    let chunk = one("session_message_delta");
    assert_eq!(chunk["text"], " and more");
    assert_eq!(chunk["data"], json!({"message_id":"m1"}));
    assert_eq!(
        one("unhandled_update")["data"],
        json!({"kind":"future_update","parsed":false})
    );
    assert_eq!(one("text_delta")["text"], "final answer");
    assert_eq!(one("message")["text"], "final answer");
}

async fn usage_chat(root: &Path) -> (std::sync::Arc<SessionService>, std::sync::Arc<ChatService>) {
    let script = root.join("acp-agent.py");
    support::write_executable(&script, ACP_FIXTURE, "600");
    let (sessions, chats) = services(root).await;
    chats
        .grant_outside_sandbox("acp-usage", root)
        .await
        .unwrap();
    let profile = serde_json::from_value(json!({
        "id":"acp-usage","kind":"acp","executable":"/usr/bin/python3","cwd":root,
        "options":{"acp_arguments":[script,"usage"],"timeout_seconds":10,
                   "sandbox":{"mode":"outside_sandbox"}}
    }))
    .unwrap();
    chats.create(profile).await.unwrap();
    (sessions, chats)
}

async fn run_usage_turn(
    root: &Path,
    sessions: &SessionService,
    chats: &ChatService,
    turn: &str,
    terminal: &str,
) -> PathBuf {
    let request = TurnRequest {
        id: turn.into(),
        text: "Work".into(),
    };
    chats.turn("acp-usage", request).await.unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let terminals: Value =
        serde_json::from_slice(&fs::read(root.join("terminals.json")).unwrap()).unwrap();
    let launch = PathBuf::from(terminals[terminal]["argv"][2].as_str().unwrap());
    assert_eq!(run_wrapper(&launch).await.unwrap(), 0);
    launch
}

async fn asking_chat(
    root: &Path,
    mode: &str,
) -> (std::sync::Arc<SessionService>, std::sync::Arc<ChatService>) {
    let script = root.join("acp-agent.py");
    support::write_executable(&script, ACP_FIXTURE, "600");
    let (sessions, chats) = services(root).await;
    chats.grant_outside_sandbox("acp-asks", root).await.unwrap();
    let profile = serde_json::from_value(json!({
        "id":"acp-asks","kind":"acp","executable":"/usr/bin/python3","cwd":root,
        "options":{"acp_arguments":[script, mode],"timeout_seconds":10,
                   "sandbox":{"mode":"outside_sandbox"}}
    }))
    .unwrap();
    chats.create(profile).await.unwrap();
    (sessions, chats)
}

async fn asking_turn(root: &Path, sessions: &SessionService, chats: &ChatService) -> PathBuf {
    let request = TurnRequest {
        id: "ask".into(),
        text: "Work".into(),
    };
    chats.turn("acp-asks", request).await.unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let terminals: Value =
        serde_json::from_slice(&fs::read(root.join("terminals.json")).unwrap()).unwrap();
    PathBuf::from(terminals["t1"]["argv"][2].as_str().unwrap())
}

async fn next_card(
    sessions: &SessionService,
    chats: &ChatService,
) -> goblins_core::harness::PermissionCard {
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        loop {
            sessions.tick().await.unwrap();
            chats.tick().await.unwrap();
            if let Some(card) = chats.permissions().await.unwrap().into_iter().next() {
                break card;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("a card appears while the agent waits")
}

fn choose(index: usize) -> goblins_core::harness::PermissionDecision {
    goblins_core::harness::PermissionDecision {
        option_index: Some(index),
    }
}

async fn decide(
    chats: &ChatService,
    card: &goblins_core::harness::PermissionCard,
    index: usize,
    scope: goblins_core::harness::DecisionScope,
) {
    chats
        .decide_permission(
            "acp-asks",
            &card.request.turn_id,
            &card.request.id,
            choose(index),
            scope,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn a_decline_reaches_the_agent_and_a_command_asks_even_with_edits_accepted() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = asking_chat(root.path(), "ask-no").await;
    chats
        .set_approval_mode(
            "acp-asks",
            goblins_core::harness::ApprovalMode::AutoAcceptEdits,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
    let launch = asking_turn(root.path(), &sessions, &chats).await;

    let owner = async {
        let card = next_card(&sessions, &chats).await;
        decide(&chats, &card, 0, goblins_core::harness::DecisionScope::Once).await;
        card
    };
    let (exit, card) = tokio::join!(run_wrapper(&launch), owner);

    assert_eq!(exit.unwrap(), 0, "the agent asserts it was told no");
    assert_eq!(card.request.command.as_deref(), Some("make migrate"));
    assert_eq!(
        card.request.folder,
        root.path().canonicalize().unwrap().to_string_lossy()
    );
    assert!(card.request.is_outside_sandbox && card.can_allow_in_chat);
    let journal = fs::read_to_string(launch.parent().unwrap().join("events.jsonl")).unwrap();
    assert!(journal.contains("chose no"));
}

#[tokio::test]
async fn the_wire_preserves_exact_numbers_and_refuses_duplicate_keys() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = asking_chat(root.path(), "ask-no_duplicate-no_exact").await;
    let launch = asking_turn(root.path(), &sessions, &chats).await;

    let owner = async {
        let first = next_card(&sessions, &chats).await;
        decide(
            &chats,
            &first,
            0,
            goblins_core::harness::DecisionScope::Once,
        )
        .await;
        let second = card_other_than(&sessions, &chats, &first.request.id).await;
        decide(
            &chats,
            &second,
            0,
            goblins_core::harness::DecisionScope::Once,
        )
        .await;
        (first, serde_json::to_value(second).unwrap())
    };
    let (exit, (first, second)) = tokio::join!(run_wrapper(&launch), owner);

    assert_eq!(exit.unwrap(), 0);
    assert!(!first.request.is_whole);
    assert_eq!(
        second["raw_input"],
        r#"{"command":"make exact","description":{"a":0.123456789012345678901,"b":184467440737095516160}}"#
    );
}

#[tokio::test]
async fn a_request_is_answered_after_the_engine_restarts() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = asking_chat(root.path(), "ask-yes").await;
    let launch = asking_turn(root.path(), &sessions, &chats).await;
    let state = root.path();

    let owner = async move {
        let before = next_card(&sessions, &chats).await;
        drop(chats);
        drop(sessions);
        let (sessions, chats) = services(state).await;
        let after = next_card(&sessions, &chats).await;
        decide(
            &chats,
            &after,
            1,
            goblins_core::harness::DecisionScope::Once,
        )
        .await;
        (before, after)
    };
    let (exit, (before, after)) = tokio::join!(run_wrapper(&launch), owner);

    assert_eq!(exit.unwrap(), 0, "the agent asserts it was allowed");
    assert_eq!(before.request.id, after.request.id);
}

#[tokio::test]
async fn allowing_a_command_in_this_chat_answers_the_next_one_without_a_card() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = asking_chat(root.path(), "ask-yes-yes").await;
    let launch = asking_turn(root.path(), &sessions, &chats).await;

    let owner = async {
        let card = next_card(&sessions, &chats).await;
        decide(&chats, &card, 1, goblins_core::harness::DecisionScope::Chat).await;
        card
    };
    let (exit, card) = tokio::join!(run_wrapper(&launch), owner);

    assert_eq!(exit.unwrap(), 0);
    let journal = fs::read_to_string(launch.parent().unwrap().join("events.jsonl")).unwrap();
    assert_eq!(journal.matches("\"permission_requested\"").count(), 1);
    assert!(journal.contains("allowed_by_mode"));
    let chat = chats.status("acp-asks").await.unwrap();
    assert_eq!(
        chat.permissions.allowed_in_chat,
        card.request.grant.iter().cloned().collect::<BTreeSet<_>>()
    );
    assert_eq!(card.request.grant.as_ref().unwrap().len(), 64);
    let reset = chats
        .set_approval_mode(
            "acp-asks",
            goblins_core::harness::ApprovalMode::Supervised,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
    assert!(reset.allowed_in_chat.is_empty());
}

async fn card_other_than(
    sessions: &SessionService,
    chats: &ChatService,
    answered: &str,
) -> goblins_core::harness::PermissionCard {
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        loop {
            sessions.tick().await.unwrap();
            chats.tick().await.unwrap();
            let waiting = chats.permissions().await.unwrap();
            if let Some(card) = waiting.into_iter().find(|card| card.request.id != answered) {
                break card;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("a second card appears while the agent waits")
}

#[tokio::test]
async fn allowing_one_command_in_this_chat_does_not_allow_a_different_one() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = asking_chat(root.path(), "ask-yes-no_clean").await;
    let launch = asking_turn(root.path(), &sessions, &chats).await;

    let owner = async {
        let first = next_card(&sessions, &chats).await;
        decide(
            &chats,
            &first,
            1,
            goblins_core::harness::DecisionScope::Chat,
        )
        .await;
        let second = card_other_than(&sessions, &chats, &first.request.id).await;
        decide(
            &chats,
            &second,
            0,
            goblins_core::harness::DecisionScope::Once,
        )
        .await;
        second
    };
    let (exit, second) = tokio::join!(run_wrapper(&launch), owner);

    assert_eq!(exit.unwrap(), 0, "the agent asserts it was told no");
    assert_eq!(second.request.command.as_deref(), Some("make clean"));
    let journal = fs::read_to_string(launch.parent().unwrap().join("events.jsonl")).unwrap();
    assert_eq!(journal.matches("\"permission_requested\"").count(), 2);
}

#[tokio::test]
async fn a_grant_that_cannot_be_written_leaves_no_answer_and_no_record_behind() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = asking_chat(root.path(), "ask-yes").await;
    let launch = asking_turn(root.path(), &sessions, &chats).await;
    let database = || rusqlite::Connection::open(root.path().join("state/state.sqlite3")).unwrap();

    let owner = async {
        let card = next_card(&sessions, &chats).await;
        database()
            .execute_batch(
                "CREATE TRIGGER stop_the_grant BEFORE INSERT ON chat_allowed_operations_v1
                 BEGIN SELECT RAISE(ABORT,'the grant cannot be written'); END;",
            )
            .unwrap();
        let failed = chats
            .decide_permission(
                "acp-asks",
                &card.request.turn_id,
                &card.request.id,
                choose(1),
                goblins_core::harness::DecisionScope::Chat,
                goblins_core::decided_by::Client::Desktop,
            )
            .await;
        let recorded: i64 = database()
            .query_row("SELECT count(*) FROM decided_by_v1", [], |row| row.get(0))
            .unwrap();
        let answer_file = launch
            .parent()
            .unwrap()
            .join("permissions")
            .join(format!("{}.decision.json", card.request.id));
        let has_answer = answer_file.exists();
        let is_still_waiting = chats.permissions().await.unwrap().len() == 1;
        database()
            .execute_batch("DROP TRIGGER stop_the_grant;")
            .unwrap();
        decide(&chats, &card, 1, goblins_core::harness::DecisionScope::Once).await;
        (failed.is_err(), recorded, has_answer, is_still_waiting)
    };
    let (exit, (failed, recorded, has_answer, is_still_waiting)) =
        tokio::join!(run_wrapper(&launch), owner);

    assert_eq!(exit.unwrap(), 0);
    assert!(
        failed,
        "the answer is refused when its grant cannot be kept"
    );
    assert_eq!(
        recorded, 0,
        "no decider is recorded for an answer that was not kept"
    );
    assert!(!has_answer, "no answer file may be written");
    assert!(is_still_waiting, "the request must still be waiting");
}

#[tokio::test]
async fn a_policy_refresh_that_fails_never_leaves_a_turn_broader_than_its_chat() {
    use goblins_core::harness::ApprovalMode;
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = asking_chat(root.path(), "ask-yes").await;
    chats
        .set_approval_mode(
            "acp-asks",
            ApprovalMode::FullAccess,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
    let launch = asking_turn(root.path(), &sessions, &chats).await;
    let turn = launch.parent().unwrap().to_owned();
    let rank = |mode: &str| {
        ["supervised", "auto_accept_edits", "full_access"]
            .iter()
            .position(|named| *named == mode)
            .unwrap()
    };
    let wrapper_mode = || {
        let policy: Value =
            serde_json::from_slice(&fs::read(turn.join("permission-policy.json")).unwrap())
                .unwrap();
        rank(policy["mode"].as_str().unwrap())
    };
    assert_eq!(wrapper_mode(), rank("full_access"));

    fs::set_permissions(&turn, fs::Permissions::from_mode(0o500)).unwrap();
    let failed = chats
        .set_approval_mode(
            "acp-asks",
            ApprovalMode::Supervised,
            goblins_core::decided_by::Client::Desktop,
        )
        .await;
    fs::set_permissions(&turn, fs::Permissions::from_mode(0o700)).unwrap();

    let chat_mode = chats.status("acp-asks").await.unwrap().permissions.mode;
    assert!(failed.is_err());
    let chat_rank = rank(serde_json::to_value(chat_mode).unwrap().as_str().unwrap());
    assert!(
        wrapper_mode() <= chat_rank,
        "the wrapper must never hold more than the chat does"
    );
}

#[tokio::test]
async fn a_product_tester_has_no_project_folder_for_owner_commands() {
    use goblins_core::{
        decided_by::Client,
        harness::{CommandRequest, HarnessError},
    };
    let root = tempfile::tempdir().unwrap();
    let (_sessions, chats) = services(root.path()).await;
    let project = root.path().join("project");
    fs::create_dir(&project).unwrap();
    let request = serde_json::from_value(json!({"id":"tester","kind":"codex",
        "executable":executables().0,"cwd":project,
        "options":{"sandbox":{"mode":"project_readonly","product":[]}}}))
    .unwrap();
    chats.create(request).await.unwrap();
    let command = CommandRequest {
        id: "read".into(),
        command: "pwd".into(),
    };

    let result = chats.run_command("tester", command, Client::Desktop).await;

    assert!(
        matches!(result, Err(HarnessError::Forbidden(_))),
        "{result:?}"
    );
}

#[tokio::test]
async fn a_phone_cannot_run_a_command_in_a_chat_that_works_outside_the_sandbox() {
    let root = tempfile::tempdir().unwrap();
    let (_sessions, chats) = services(root.path()).await;
    create_goblin(&chats, root.path(), "chat-one").await;
    let command = |id: &str| goblins_core::harness::CommandRequest {
        id: id.into(),
        command: "echo hi".into(),
    };
    let phone = goblins_core::decided_by::Client::Phone {
        device_id: "phone-1".into(),
    };

    let from_phone = chats
        .run_command("chat-one", command("from-phone"), phone)
        .await
        .unwrap_err();
    let from_desktop = chats
        .run_command(
            "chat-one",
            command("from-desktop"),
            goblins_core::decided_by::Client::Desktop,
        )
        .await;

    assert!(
        matches!(
            from_phone,
            goblins_core::harness::HarnessError::Forbidden(_)
        ),
        "{from_phone:?}"
    );
    assert!(from_desktop.is_ok(), "{from_desktop:?}");
}

#[tokio::test]
async fn a_phone_cannot_answer_a_request_in_a_chat_that_works_outside_the_sandbox() {
    use goblins_core::{decided_by::Client, harness::DecisionScope};
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = asking_chat(root.path(), "ask-yes").await;
    let launch = asking_turn(root.path(), &sessions, &chats).await;

    let owner = async {
        let card = next_card(&sessions, &chats).await;
        let phone = || Client::Phone {
            device_id: "phone-1".into(),
        };
        let mut refused = Vec::new();
        for scope in [DecisionScope::Once, DecisionScope::Chat] {
            refused.push(
                chats
                    .decide_permission(
                        "acp-asks",
                        &card.request.turn_id,
                        &card.request.id,
                        choose(1),
                        scope,
                        phone(),
                    )
                    .await
                    .unwrap_err(),
            );
        }
        let is_still_waiting = chats.permissions().await.unwrap().len() == 1;
        let granted = chats
            .status("acp-asks")
            .await
            .unwrap()
            .permissions
            .allowed_in_chat
            .len();
        decide(&chats, &card, 1, DecisionScope::Once).await;
        (refused, is_still_waiting, granted)
    };
    let (exit, (refused, is_still_waiting, granted)) = tokio::join!(run_wrapper(&launch), owner);

    assert_eq!(
        exit.unwrap(),
        0,
        "the desktop's answer still reaches the agent"
    );
    assert!(
        refused
            .iter()
            .all(|error| matches!(error, goblins_core::harness::HarnessError::Forbidden(_))),
        "{refused:?}"
    );
    assert!(is_still_waiting);
    assert_eq!(granted, 0);
}

#[tokio::test]
async fn replaying_an_outside_the_sandbox_command_needs_its_grant_to_be_live() {
    let root = tempfile::tempdir().unwrap();
    let (_sessions, chats) = services(root.path()).await;
    create_goblin(&chats, root.path(), "chat-one").await;
    let command = || goblins_core::harness::CommandRequest {
        id: "again".into(),
        command: "echo hi".into(),
    };
    let desktop = goblins_core::decided_by::Client::Desktop;
    chats
        .run_command("chat-one", command(), desktop.clone())
        .await
        .unwrap();
    rusqlite::Connection::open(root.path().join("state/state.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE full_access_grants_v2 SET ends_at_ms=1 WHERE chat_id='chat-one'",
            [],
        )
        .unwrap();

    let replay = chats.run_command("chat-one", command(), desktop).await;

    assert!(
        replay.is_err(),
        "an expired grant cannot start a stored command again"
    );
}

#[tokio::test]
async fn a_failed_answer_write_and_policy_refresh_reconcile_on_decline() {
    use goblins_core::harness::DecisionScope;
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = asking_chat(root.path(), "ask-no").await;
    let launch = asking_turn(root.path(), &sessions, &chats).await;
    let permissions = launch.parent().unwrap().join("permissions");

    let owner = async {
        let card = next_card(&sessions, &chats).await;
        fs::set_permissions(&permissions, fs::Permissions::from_mode(0o500)).unwrap();
        let failed = chats
            .decide_permission(
                "acp-asks",
                &card.request.turn_id,
                &card.request.id,
                choose(1),
                DecisionScope::Chat,
                goblins_core::decided_by::Client::Desktop,
            )
            .await;
        fs::set_permissions(&permissions, fs::Permissions::from_mode(0o700)).unwrap();
        let directory = permissions.parent().unwrap();
        let policy = directory.join("permission-policy.json");
        fs::set_permissions(directory, fs::Permissions::from_mode(0o500)).unwrap();
        let failed_refresh = chats
            .decide_permission(
                "acp-asks",
                &card.request.turn_id,
                &card.request.id,
                choose(0),
                DecisionScope::Once,
                goblins_core::decided_by::Client::Desktop,
            )
            .await;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(failed_refresh.is_err());
        let after_the_failure = chats
            .status("acp-asks")
            .await
            .unwrap()
            .permissions
            .allowed_in_chat
            .len();
        decide(&chats, &card, 0, DecisionScope::Once).await;
        let after_the_decline = chats
            .status("acp-asks")
            .await
            .unwrap()
            .permissions
            .allowed_in_chat
            .len();
        let refreshed: Value = serde_json::from_slice(&fs::read(&policy).unwrap()).unwrap();
        assert_eq!(refreshed["allowed_in_chat"], json!([]));
        fs::write(&policy, b"bad").unwrap();
        decide(&chats, &card, 0, DecisionScope::Once).await;
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(&policy).unwrap()).unwrap(),
            refreshed
        );
        (failed.is_err(), after_the_failure, after_the_decline)
    };
    let (exit, (failed, after_the_failure, after_the_decline)) =
        tokio::join!(run_wrapper(&launch), owner);

    assert_eq!(exit.unwrap(), 0, "the agent asserts it was told no");
    assert!(failed, "the answer could not be written");
    assert_eq!(after_the_failure, 1);
    assert_eq!(
        after_the_decline, 0,
        "the first attempt's grant does not outlive the decline"
    );
}

#[tokio::test]
async fn a_chat_cannot_keep_more_grants_than_its_policy_file_can_hold() {
    use goblins_core::harness::{DecisionScope, HarnessError};
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = asking_chat(root.path(), "ask-yes").await;
    let launch = asking_turn(root.path(), &sessions, &chats).await;
    let database = || rusqlite::Connection::open(root.path().join("state/state.sqlite3")).unwrap();

    let owner = async {
        let card = next_card(&sessions, &chats).await;
        database()
            .execute(
                "INSERT INTO chat_allowed_operations_v1(chat_id,operation,allowed_at_ms,granted_by)
                 VALUES('acp-asks', replace(hex(zeroblob(?1)),'0','x'), 0, 'earlier')",
                [(512 * 1024 - 10) / 2],
            )
            .unwrap();
        let refused = chats
            .decide_permission(
                "acp-asks",
                &card.request.turn_id,
                &card.request.id,
                choose(1),
                DecisionScope::Chat,
                goblins_core::decided_by::Client::Desktop,
            )
            .await;
        let is_still_waiting = chats.permissions().await.unwrap().len() == 1;
        decide(&chats, &card, 1, DecisionScope::Once).await;
        (refused, is_still_waiting)
    };
    let (exit, (refused, is_still_waiting)) = tokio::join!(run_wrapper(&launch), owner);

    assert_eq!(exit.unwrap(), 0);
    assert!(
        matches!(refused, Err(HarnessError::Conflict(_))),
        "{refused:?}"
    );
    assert!(is_still_waiting);
}

#[tokio::test]
async fn full_access_answers_without_a_card_only_after_the_owner_chooses_it() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = asking_chat(root.path(), "ask-yes").await;
    let chosen_by_default = chats.status("acp-asks").await.unwrap().permissions.mode;
    chats
        .set_approval_mode(
            "acp-asks",
            goblins_core::harness::ApprovalMode::FullAccess,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
    let launch = asking_turn(root.path(), &sessions, &chats).await;

    let exit = run_wrapper(&launch).await;

    assert_eq!(
        chosen_by_default,
        goblins_core::harness::ApprovalMode::Supervised
    );
    assert_eq!(exit.unwrap(), 0, "the agent asserts it was allowed");
    assert!(chats.permissions().await.unwrap().is_empty());
    let journal = fs::read_to_string(launch.parent().unwrap().join("events.jsonl")).unwrap();
    assert!(!journal.contains("permission_requested"));
    assert!(journal.contains("allowed_by_mode"));
}

#[tokio::test]
async fn acp_chat_reports_the_latest_usage_without_replaying_the_journal() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = usage_chat(root.path()).await;
    let usage = |chats: std::sync::Arc<ChatService>| async move {
        let mut chat = serde_json::to_value(chats.status("acp-usage").await.unwrap()).unwrap();
        // The report time is the wrapper's clock; only its presence is stable.
        if let Some(reported) = chat["usage"].get_mut("reported_at_ms") {
            assert!(reported.as_i64().unwrap() > 0);
            *reported = Value::Null;
        }
        chat["usage"].take()
    };
    assert_eq!(usage(chats.clone()).await, Value::Null);

    let mut previous = Value::Null;
    for (index, (turn, used, amount)) in [("first", 1000, 0.25), ("second", 2000, 0.5)]
        .into_iter()
        .enumerate()
    {
        let terminal = format!("t{}", index + 1);
        let launch = run_usage_turn(root.path(), &sessions, &chats, turn, &terminal).await;
        // Until the controller looks again the chat keeps its earlier figures.
        assert_eq!(usage(chats.clone()).await, previous);
        fs::remove_file(launch.parent().unwrap().join("events.jsonl")).unwrap();

        let expected = json!({
            "turn_id": turn, "used": used, "size": 200000,
            "cost": {"amount": amount, "currency": "USD"}, "reported_at_ms": null
        });
        // Read while the session is still live, then again once it is durable.
        chats.tick().await.unwrap();
        let live = chats.status("acp-usage").await.unwrap();
        assert_eq!(live.turns[index].state, TurnState::Running);
        assert_eq!(usage(chats.clone()).await, expected);
        finish(root.path());
        sessions.tick().await.unwrap();
        chats.tick().await.unwrap();
        let done = chats.status("acp-usage").await.unwrap();
        assert_eq!(done.turns[index].state, TurnState::Completed);
        assert_eq!(usage(chats.clone()).await, expected);
        previous = expected;
    }
}

#[tokio::test]
async fn a_session_keeps_when_its_agent_last_compacted_and_not_a_compaction_that_failed() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = usage_chat(root.path()).await;
    let mut compactions = Vec::new();

    for (index, turn) in ["first", "second", "third"].into_iter().enumerate() {
        let terminal = format!("t{}", index + 1);
        run_usage_turn(root.path(), &sessions, &chats, turn, &terminal).await;
        finish(root.path());
        sessions.tick().await.unwrap();
        chats.tick().await.unwrap();
        let chat = serde_json::to_value(chats.status("acp-usage").await.unwrap()).unwrap();
        compactions.push(chat["compaction"].clone());
    }

    assert_eq!(compactions[0], Value::Null);
    assert_eq!(compactions[1]["turn_id"], "second");
    assert!(compactions[1]["compacted_at_ms"].as_i64().unwrap() > 0);
    assert_eq!(compactions[2], compactions[1]);
}

#[tokio::test]
async fn a_compaction_report_for_another_turn_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = usage_chat(root.path()).await;
    let launch = run_usage_turn(root.path(), &sessions, &chats, "first", "t1").await;
    write_json(
        &launch.parent().unwrap().join("compaction.json"),
        &json!({"turn_id":"other","compacted_at_ms":1}),
    )
    .unwrap();

    chats.tick().await.unwrap();

    let chat = serde_json::to_value(chats.status("acp-usage").await.unwrap()).unwrap();
    assert_eq!(chat["compaction"], Value::Null);
    assert_eq!(chat["turns"][0]["state"], "uncertain");
    assert!(
        chat["turns"][0]["error"]
            .as_str()
            .unwrap()
            .contains("compaction report belongs to another turn")
    );
}

#[tokio::test]
async fn an_acp_turn_reports_its_step_and_shows_its_first_plan_and_its_pictures() {
    let root = tempfile::tempdir().unwrap();
    let script = root.path().join("acp-agent.py");
    support::write_executable(&script, ACP_FIXTURE, "600");
    let (sessions, chats) = services(root.path()).await;
    let projects = ProjectService::open(sessions.store.clone(), root.path().join("state"))
        .await
        .unwrap();
    projects
        .register(RegisterProject {
            id: "shows".into(),
            name: "Shows".into(),
            cwd: root.path().into(),
        })
        .await
        .unwrap();
    chats
        .grant_outside_sandbox("acp-shows", root.path())
        .await
        .unwrap();
    let profile = serde_json::from_value(json!({
        "id":"acp-shows","kind":"acp","executable":"/usr/bin/python3","cwd":root.path(),
        "options":{"acp_arguments":[script,"shows"],"timeout_seconds":10,
                   "sandbox":{"mode":"outside_sandbox"}}
    }))
    .unwrap();
    chats.create(profile).await.unwrap();
    chats
        .turn(
            "acp-shows",
            TurnRequest {
                id: "draw".into(),
                text: "Draw the page".into(),
            },
        )
        .await
        .unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let terminals: Value =
        serde_json::from_slice(&fs::read(root.path().join("terminals.json")).unwrap()).unwrap();
    let launch = PathBuf::from(terminals["t1"]["argv"][2].as_str().unwrap());

    assert_eq!(run_wrapper(&launch).await.unwrap(), 0);
    chats.tick().await.unwrap();
    finish(root.path());
    sessions.tick().await.unwrap();
    chats.tick().await.unwrap();
    chats.tick().await.unwrap();

    let chat = chats.status("acp-shows").await.unwrap();
    let page = ShowsService::new(sessions.store.clone(), projects)
        .page(0)
        .await
        .unwrap();
    let shows = serde_json::to_value(page).unwrap()["shows"].clone();
    let png = [
        &b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR"[..],
        &64u32.to_be_bytes(),
        &32u32.to_be_bytes(),
        &[8, 2, 0, 0, 0, 0, 0, 0, 0],
    ]
    .concat();
    assert_eq!(chat.turns[0].state, TurnState::Completed);
    assert_eq!(
        chat.activity
            .map(|activity| (activity.turn_id, activity.label)),
        Some(("draw".to_owned(), "Check the page".to_owned()))
    );
    assert_eq!(shows.as_array().unwrap().len(), 4, "{shows}");
    assert_eq!(
        (
            &shows[3]["kind"],
            &shows[3]["caption"],
            &shows[3]["progress"]["happened"]
        ),
        (
            &json!("progress"),
            &json!("A picture this goblin's agent made could not be kept"),
            &json!(
                "the agent sent a picture that is not a PNG or JPEG of a size the screen can show"
            )
        )
    );
    assert_eq!(
        (
            &shows[0]["origin"],
            &shows[0]["kind"],
            &shows[0]["caption"],
            &shows[0]["in_chat"],
            &shows[0]["progress"]
        ),
        (
            &json!("progress"),
            &json!("progress"),
            &Value::Null,
            &json!(false),
            &json!({"steps_done":1,"steps_total":3,"happened":"Made a plan of 3 steps","next":"Draw the sign-in page"})
        )
    );
    assert_eq!(
        (&shows[1]["origin"], &shows[1]["kind"], &shows[1]["in_chat"]),
        (&json!("picture"), &json!("picture"), &json!(true))
    );
    assert_eq!(
        shows[1]["pictures"],
        json!([{"sha256":hex::encode(Sha256::digest(&png)),"width":64,"height":32}])
    );
    assert_eq!(
        (&shows[2]["pictures"][0]["width"], &shows[2]["in_chat"]),
        (&json!(96), &json!(false))
    );
    assert!(
        shows
            .as_array()
            .unwrap()
            .iter()
            .all(|show| show["goblin"] == chat.name.clone().unwrap().as_str())
    );
}

#[tokio::test]
async fn a_picture_an_acp_agent_sent_that_cannot_be_kept_leaves_a_note_on_its_square() {
    let root = tempfile::tempdir().unwrap();
    let script = root.path().join("acp-agent.py");
    support::write_executable(&script, ACP_FIXTURE, "600");
    let (sessions, chats) = services(root.path()).await;
    let projects = ProjectService::open(sessions.store.clone(), root.path().join("state"))
        .await
        .unwrap();
    chats
        .grant_outside_sandbox("acp-unregistered", root.path())
        .await
        .unwrap();
    let profile = serde_json::from_value(json!({
        "id":"acp-unregistered","kind":"acp","executable":"/usr/bin/python3","cwd":root.path(),
        "options":{"acp_arguments":[script,"shows"],"timeout_seconds":10,
                   "sandbox":{"mode":"outside_sandbox"}}
    }))
    .unwrap();
    chats.create(profile).await.unwrap();
    chats
        .turn(
            "acp-unregistered",
            TurnRequest {
                id: "draw".into(),
                text: "Draw the page".into(),
            },
        )
        .await
        .unwrap();
    chats.tick().await.unwrap();
    sessions.tick().await.unwrap();
    let terminals: Value =
        serde_json::from_slice(&fs::read(root.path().join("terminals.json")).unwrap()).unwrap();
    let launch = PathBuf::from(terminals["t1"]["argv"][2].as_str().unwrap());

    assert_eq!(run_wrapper(&launch).await.unwrap(), 0);
    chats.tick().await.unwrap();
    finish(root.path());
    sessions.tick().await.unwrap();
    chats.tick().await.unwrap();
    chats.tick().await.unwrap();

    let page = ShowsService::new(sessions.store.clone(), projects)
        .page(0)
        .await
        .unwrap();
    let shows = serde_json::to_value(page).unwrap()["shows"].clone();
    let notes: Vec<(&str, &str, &str, &str, bool)> = shows
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .map(|show| {
            (
                show["origin"].as_str().unwrap(),
                show["kind"].as_str().unwrap(),
                show["caption"].as_str().unwrap(),
                show["progress"]["happened"].as_str().unwrap(),
                show["pictures"].as_array().unwrap().is_empty(),
            )
        })
        .collect();
    let unregistered =
        "this goblin's project is not registered, so its pictures have no place to be kept";
    let not_a_picture =
        "the agent sent a picture that is not a PNG or JPEG of a size the screen can show";
    let note = "A picture this goblin's agent made could not be kept";
    assert_eq!(
        notes,
        [
            ("picture", "progress", note, unregistered, true),
            ("picture", "progress", note, unregistered, true),
            ("picture", "progress", note, not_a_picture, true),
        ]
    );
    assert_eq!(shows[0]["origin"], "progress");
}

#[tokio::test]
async fn a_usage_report_for_another_turn_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = usage_chat(root.path()).await;
    let launch = run_usage_turn(root.path(), &sessions, &chats, "first", "t1").await;
    write_json(
        &launch.parent().unwrap().join("usage.json"),
        &json!({"turn_id":"other","used":1,"size":2,"reported_at_ms":1}),
    )
    .unwrap();
    chats.tick().await.unwrap();
    let chat = chats.status("acp-usage").await.unwrap();
    assert!(chat.usage.is_none());
    assert_eq!(chat.turns[0].state, TurnState::Uncertain);
    assert!(
        chat.turns[0]
            .error
            .as_deref()
            .unwrap()
            .contains("usage report belongs to another turn")
    );
}

#[tokio::test]
async fn acp_confirms_model_and_effort_before_new_and_resumed_prompts() {
    for (mode, resume) in [("config-new", false), ("config-resume", true)] {
        let (root, path) = acp_fixture(mode, resume).await;
        assert_eq!(result(&path)["state"], "completed");
        assert_eq!(
            fs::read_to_string(root.path().join("submitted")).unwrap(),
            mode
        );
        assert!(events(&path).contains("\"kind\":\"configuration\""));
    }
    for mode in ["config-missing", "config-mismatch"] {
        let (root, path) = acp_fixture(mode, false).await;
        assert_eq!(result(&path)["state"], "failed");
        assert_eq!(result(&path)["provider_session_id"], "saved-acp");
        assert!(!root.path().join("submitted").exists());
    }
}

#[tokio::test]
async fn restricted_acp_rejects_a_writable_or_outside_sandbox_before_launch() {
    for mode in ["outside_sandbox", "project_write"] {
        let root = tempfile::tempdir().unwrap();
        let path = descriptor(root.path(), "acp", json!({}));
        modify(&path, |value| {
            value["options"]["restricted_review"] = json!(true);
            value["options"]["sandbox"]["mode"] = json!(mode);
        });
        let error = run_wrapper(&path).await.unwrap_err();
        assert!(error.to_string().contains("read-only worktree sandbox"));
        assert!(!root.path().join("observed.json").exists());
    }
}

#[tokio::test]
async fn acp_distinguishes_rejected_resume_confirmed_cancel_and_lost_reply() {
    let (root, unsupported) = acp_fixture("unsupported", true).await;
    assert_eq!(result(&unsupported)["state"], "failed");
    assert!(!root.path().join("submitted").exists());

    let (_root, cancelled) = acp_fixture("cancel", false).await;
    assert_eq!(result(&cancelled)["state"], "cancelled");

    let (root, disconnected) = acp_fixture("disconnect", false).await;
    assert_eq!(result(&disconnected)["state"], "uncertain");
    assert_eq!(
        fs::read_to_string(root.path().join("submitted")).unwrap(),
        "disconnect"
    );
    assert!(run_wrapper(&disconnected).await.is_err());
}

fn failure_events(path: &Path) -> Vec<Value> {
    events(path)
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|event| event["kind"] == "agent_failure")
        .collect()
}

#[tokio::test]
async fn acp_journals_a_refusal_for_want_of_sign_in_in_the_agents_own_words() {
    let (_root, path) = acp_fixture("auth-required", false).await;

    let failures = failure_events(&path);
    let receipt = result(&path);

    assert_eq!(receipt["state"], "failed");
    assert_eq!(failures.len(), 1);
    let failure = &failures[0]["data"];
    assert_eq!(failure["category"], "not_signed_in");
    assert_eq!(failure["retry_at_ms"], Value::Null);
    let words = failure["message"].as_str().unwrap();
    assert!(words.contains("Run the fixture login first"), "{words}");
    // A credential-looking value in the agent's words is never written down.
    assert!(!events(&path).contains("sk-fixture-secret"));
    let shown = receipt["error"].as_str().unwrap();
    assert!(shown.starts_with("The agent is not signed in: "), "{shown}");
    assert!(!shown.contains("sk-fixture-secret"));
    let kept: Value =
        serde_json::from_slice(&fs::read(path.parent().unwrap().join("failure.json")).unwrap())
            .unwrap();
    assert_eq!(kept["turn_id"], "t1");
    assert_eq!(kept["category"], "not_signed_in");
}

#[tokio::test]
async fn acp_journals_a_usage_limit_with_the_time_the_provider_stated() {
    let (root, path) = acp_fixture("limit", false).await;

    let failures = failure_events(&path);
    let receipt = result(&path);

    // The agent answered the prompt with an error: an outcome, not a lost reply.
    assert_eq!(receipt["state"], "failed");
    assert!(root.path().join("submitted").exists());
    assert_eq!(failures.len(), 1);
    let failure = &failures[0];
    assert_eq!(failure["data"]["category"], "usage_limit");
    let wait = failure["data"]["retry_at_ms"].as_i64().unwrap()
        - failure["created_at_ms"].as_i64().unwrap();
    assert!((7_490_000..=7_500_000).contains(&wait), "{wait}");
    let shown = receipt["error"].as_str().unwrap();
    assert!(
        shown.contains("usage limit") && shown.contains("Try again in 2 hours 5 minutes"),
        "{shown}"
    );
}

#[tokio::test]
async fn acp_says_so_when_the_agents_program_is_missing_or_it_stops_mid_prompt() {
    let root = tempfile::tempdir().unwrap();
    let missing = descriptor(root.path(), "acp", json!({}));
    modify(&missing, |value| {
        value["executable"] = json!("/nonexistent/goblins-fixture-agent");
    });
    run_wrapper(&missing).await.unwrap();
    let (_root, stopped) = acp_fixture("disconnect", false).await;

    let not_installed = failure_events(&missing);
    let crashed = failure_events(&stopped);

    assert_eq!(result(&missing)["state"], "failed");
    assert_eq!(not_installed.len(), 1);
    assert_eq!(not_installed[0]["data"]["category"], "not_installed");
    // A reply that never came leaves the turn uncertain, and says the agent stopped.
    assert_eq!(result(&stopped)["state"], "uncertain");
    assert_eq!(crashed.len(), 1);
    assert_eq!(crashed[0]["data"]["category"], "crashed");
}

#[tokio::test]
async fn acp_journals_no_failure_for_a_turn_that_completed_or_was_cancelled() {
    for mode in ["new", "cancel"] {
        let (_root, path) = acp_fixture(mode, false).await;

        assert!(failure_events(&path).is_empty(), "{mode}");
        assert!(!path.parent().unwrap().join("failure.json").exists());
    }
}

#[tokio::test]
async fn acp_says_so_when_a_turn_ends_without_an_answer() {
    let (_root, path) = acp_fixture("banner", false).await;

    let failures = failure_events(&path);
    let receipt = result(&path);
    let journal: Vec<Value> = events(&path)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();

    // The agent's own completion signal stands; what is missing is said beside it.
    assert_eq!(receipt["state"], "completed");
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0]["data"]["category"], "no_answer");
    // What the agent sent before it had the prompt is not an answer to it.
    assert!(journal.iter().all(|event| event["kind"] != "message"));
    let kept: Value =
        serde_json::from_slice(&fs::read(path.parent().unwrap().join("failure.json")).unwrap())
            .unwrap();
    assert_eq!(kept["category"], "no_answer");
}

#[tokio::test]
async fn acp_keeps_what_the_agent_says_right_after_its_session_reply_every_time() {
    for _ in 0..10 {
        let (_root, path) = acp_fixture("greeting", false).await;

        let journal = events(&path);

        assert_eq!(result(&path)["state"], "completed");
        assert!(journal.contains("hello after setup"), "{journal}");
        assert!(failure_events(&path).is_empty(), "{journal}");
    }
}

const PI_RPC_FIXTURE: &str = r#"#!/usr/bin/python3
import json, sys
from pathlib import Path

def read():
    return json.loads(sys.stdin.readline())

def event(**fields):
    print(json.dumps(fields), flush=True)

def respond(request, **data):
    event(type='response', id=request['id'], command=request['type'], success=True, data=data)

assert '--print' not in sys.argv and sys.argv[sys.argv.index('--mode') + 1] == 'rpc'
state = read()
assert state['type'] == 'get_state'
respond(state, isStreaming=False, sessionId='pi-rpc-fixture')
prompt = read()
assert prompt['type'] == 'prompt' and prompt['message'] == 'Build'
event(type='agent_start')
respond(prompt, disposition='started')
steer = read()
assert steer['type'] == 'steer' and steer['id'] == 'steer:here' and steer['message'] == 'Prioritize tests'
with Path('steers.jsonl').open('a') as out:
    out.write(json.dumps(steer) + '\n')
if Path('disconnect').is_file():
    sys.exit(0)
respond(steer, disposition='queued')
event(type='message_end', message={'role':'assistant','content':[{'type':'text','text':'Tested'}], 'stopReason':'stop'})
event(type='agent_end', willRetry=False)
event(type='agent_settled', aborted=False)
"#;

#[tokio::test]
async fn pi_rpc_steering_acknowledges_once_and_never_replays_an_unknown_effect() {
    use goblins_core::harness::SteerState;
    use std::time::Duration;

    for (disconnect, expected, end) in [
        (false, SteerState::Accepted, TurnState::Completed),
        (true, SteerState::Uncertain, TurnState::Uncertain),
    ] {
        let root = tempfile::tempdir().unwrap();
        let pi = root.path().join("pi-rpc");
        support::write_executable(&pi, PI_RPC_FIXTURE, "500");
        if disconnect {
            fs::write(root.path().join("disconnect"), "").unwrap();
        }
        let (sessions, chats) = services(root.path()).await;
        chats
            .grant_outside_sandbox("pi-live", root.path())
            .await
            .unwrap();
        let profile = serde_json::from_value(json!({"id":"pi-live","kind":"pi","executable":pi,
            "cwd":root.path(), "options":{"pi_rpc":true,"timeout_seconds":10,
            "sandbox":{"mode":"outside_sandbox"}}}))
        .unwrap();
        chats.create(profile).await.unwrap();
        chats
            .turn(
                "pi-live",
                TurnRequest {
                    id: "active".into(),
                    text: "Build".into(),
                },
            )
            .await
            .unwrap();
        let instruction = TurnRequest {
            id: "here".into(),
            text: "Prioritize tests".into(),
        };
        assert!(
            chats
                .steer("pi-live", "active", instruction.clone())
                .await
                .is_err()
        );
        chats.tick().await.unwrap();
        sessions.tick().await.unwrap();
        chats.tick().await.unwrap();

        let terms: Value =
            serde_json::from_slice(&fs::read(root.path().join("terminals.json")).unwrap()).unwrap();
        let launch = PathBuf::from(terms["t1"]["argv"][2].as_str().unwrap());
        let provider = tokio::spawn(async move { run_wrapper(&launch).await.unwrap() });
        tokio::time::timeout(Duration::from_secs(4), async {
            loop {
                if chats
                    .status("pi-live")
                    .await
                    .unwrap()
                    .live_steering
                    .unwrap()
                    .available
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .expect("Pi fixture should negotiate the active transport");
        assert_eq!(
            chats
                .steer("pi-live", "active", instruction.clone())
                .await
                .unwrap()
                .state,
            SteerState::Pending
        );
        chats
            .steer("pi-live", "active", instruction.clone())
            .await
            .unwrap();
        let mismatch = TurnRequest {
            id: "here".into(),
            text: "Different text".into(),
        };
        assert!(chats.steer("pi-live", "active", mismatch).await.is_err());
        assert_eq!(provider.await.unwrap(), i32::from(disconnect));
        finish(root.path());
        sessions.tick().await.unwrap();
        chats.tick().await.unwrap();
        let status = chats.status("pi-live").await.unwrap();
        assert_eq!(status.turns[0].state, end);
        assert!(!status.live_steering.unwrap().available);
        assert_eq!(
            chats
                .steer("pi-live", "active", instruction)
                .await
                .unwrap()
                .state,
            expected
        );
        assert_eq!(
            fs::read_to_string(root.path().join("steers.jsonl"))
                .unwrap()
                .lines()
                .count(),
            1
        );
    }
}

#[tokio::test]
async fn every_goblin_keeps_its_name_across_a_restart_even_past_the_end_of_the_list() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = services(root.path()).await;
    let names = goblin_names();
    let mut created = Vec::new();
    for number in 0..names.len() + 2 {
        let id = format!("goblin-{number}");
        let chat = create_goblin(&chats, root.path(), &id).await;
        created.push((id, chat.name.unwrap()));
    }

    let again = create_goblin(&chats, root.path(), "goblin-0").await;
    drop(chats);
    drop(sessions);
    let (_sessions, chats) = services(root.path()).await;
    let restored: Vec<_> = chats
        .list()
        .await
        .unwrap()
        .into_iter()
        .map(|chat| (chat.id, chat.name.unwrap()))
        .collect();

    let (within, beyond) = created.split_at(names.len());
    let distinct: BTreeSet<_> = within.iter().map(|(_, name)| name).collect();
    assert_eq!(distinct.len(), names.len());
    for (id, name) in beyond {
        assert_eq!(name, choose_goblin_name(names, id, &BTreeSet::new()));
    }
    assert_eq!(again.name.as_ref(), Some(&created[0].1));
    assert_eq!(restored, created);
}

#[tokio::test]
async fn an_old_goblin_holds_its_name_while_it_has_open_work_or_its_last_turn_failed() {
    let root = tempfile::tempdir().unwrap();
    let (_sessions, chats) = completed_chat(root.path()).await;
    let name = chats.status("chat-one").await.unwrap().name.unwrap();
    let database = rusqlite::Connection::open(root.path().join("state/state.sqlite3")).unwrap();
    let mut probes = (0..)
        .map(|number| format!("probe-{number}"))
        .filter(|id| choose_goblin_name(goblin_names(), id, &BTreeSet::new()) == name);
    let pending = json!({"record":{"state":"pending"}}).to_string();
    let open = json!({"record":{"state":"running","updated_at_ms":0}}).to_string();

    for (case, turn_state, work, is_held) in [
        ("a completed last turn", "completed", None, false),
        ("a failed last turn", "failed", None, true),
        ("a running turn", "running", None, true),
        ("a cancelled last turn", "cancelled", None, false),
        (
            "a message waiting in its queue",
            "completed",
            Some(("harness_message_queue_v1", &pending)),
            true,
        ),
        (
            "an open takeover",
            "completed",
            Some(("harness_takeovers", &open)),
            true,
        ),
    ] {
        database
            .execute_batch(&format!(
                "DELETE FROM harness_message_queue_v1; DELETE FROM harness_takeovers;
                 UPDATE harness_chats SET stored=json_set(stored,'$.updated_at_ms',0);
                 UPDATE harness_turns SET stored=json_set(stored,'$.record.state','{turn_state}');"
            ))
            .unwrap();
        if let Some((table, stored)) = work {
            database
                .execute(
                    &format!(
                        "INSERT INTO {table}(chat_id,id,ordinal,stored) VALUES('chat-one','work',0,?1)"
                    ),
                    [stored],
                )
                .unwrap();
        }

        let probe = create_goblin(&chats, root.path(), &probes.next().unwrap()).await;

        assert_eq!(probe.name.as_ref() != Some(&name), is_held, "{case}");
    }
}
const STEPS_A_DEEPER_INDEX_CAN_ADD: u64 = 256;

async fn steps_to_create_a_goblin_after(finished: usize) -> u64 {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = services(root.path()).await;
    let mut database = rusqlite::Connection::open(root.path().join("state/state.sqlite3")).unwrap();
    let history = database.transaction().unwrap();
    for number in 0..finished {
        let id = format!("finished-{number}");
        let chat = json!({"name":"Pip","created_at_ms":number,"updated_at_ms":0});
        let turn = json!({"record":{"state":"completed","updated_at_ms":0}});
        history
            .execute(
                "INSERT INTO harness_chats(id,stored) VALUES(?1,?2)",
                rusqlite::params![id, chat.to_string()],
            )
            .unwrap();
        history
            .execute(
                "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES(?1,'turn',0,?2)",
                rusqlite::params![id, turn.to_string()],
            )
            .unwrap();
    }
    history.commit().unwrap();
    create_goblin(&chats, root.path(), "warm").await;

    let before = sessions.store.steps();
    create_goblin(&chats, root.path(), "measured").await;
    sessions.store.steps() - before
}

#[tokio::test]
async fn a_tick_rewrites_no_turn_that_did_not_change() {
    for (case, is_receipt_for_another_turn, settled_state) in [
        ("a running turn", false, TurnState::Running),
        (
            "an uncertain turn whose receipt names another turn",
            true,
            TurnState::Uncertain,
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (sessions, chats) = services(root.path()).await;
        create(&chats, root.path()).await;
        let request = TurnRequest {
            id: "first".into(),
            text: "Work".into(),
        };
        chats.turn("chat-one", request).await.unwrap();
        chats.tick().await.unwrap();
        sessions.tick().await.unwrap();
        if is_receipt_for_another_turn {
            let terminals: Value =
                serde_json::from_slice(&fs::read(root.path().join("terminals.json")).unwrap())
                    .unwrap();
            let launch = PathBuf::from(terminals["t1"]["argv"][2].as_str().unwrap());
            write_json(
                &launch.with_file_name("result.json"),
                &json!({"version":1,"turn_id":"another","state":"completed","provider_session_id":null,"exit_code":0,"error":null}),
            )
            .unwrap();
            finish(root.path());
            sessions.tick().await.unwrap();
        }
        chats.tick().await.unwrap();
        let settled = chats.status("chat-one").await.unwrap().turns.remove(0);

        let before = sessions.store.rows_written();
        chats.tick().await.unwrap();
        let written = sessions.store.rows_written() - before;

        assert_eq!(settled.state, settled_state, "{case}");
        assert_eq!(written, 0, "{case}");
    }
}

#[tokio::test]
async fn creating_a_goblin_reads_the_goblins_in_play_not_every_finished_session() {
    let few = steps_to_create_a_goblin_after(100).await;
    let many = steps_to_create_a_goblin_after(2_000).await;

    assert!(
        many <= few + STEPS_A_DEEPER_INDEX_CAN_ADD,
        "SQLite steps to create a goblin after 100 and 2000 finished sessions: {few}, {many}"
    );
}

fn stored_file(folder: &Path, name: &str, media_type: Option<&str>, bytes: &[u8]) -> Value {
    let id = hex::encode(Sha256::digest(bytes));
    let source = folder.join(&id);
    fs::write(&source, bytes).unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o600)).unwrap();
    json!({"source":source,"id":id,"name":name,"media_type":media_type,"is_current":true})
}

async fn attached_turn(mode: &str, files: &[Value]) -> (tempfile::TempDir, PathBuf) {
    acp_fixture_with(mode, false, |value| {
        value["options"]["sandbox"] = json!({"mode":"project_readonly"});
        value["options"]["timeout_seconds"] = json!(10);
        value["containment"] = json!({"bubblewrap":{"program":bwrap(),"readable":[]}});
        value["attachments"] = json!(files);
    })
    .await
}

fn reported(path: &Path) -> Value {
    let answer = events(path)
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|row| row["kind"] == "message")
        .unwrap();
    serde_json::from_str(answer["text"].as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn test_turn_carries_image_block() {
    use base64::Engine;
    let stored = tempfile::tempdir().unwrap();
    let picture = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x03\0\0\0\x02\x08\x06\0\0\0\0\0\0\0";
    let files = [
        stored_file(stored.path(), "diagram.png", Some("image/png"), picture),
        stored_file(
            stored.path(),
            "../notes v2.md",
            Some("text/plain"),
            b"# Notes\n",
        ),
    ];

    let (_root, path) = attached_turn("files-image", &files).await;

    assert_eq!(result(&path)["state"], "completed", "{}", result(&path));
    let seen = reported(&path);
    let blocks = seen["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 3, "{seen}");
    assert_eq!(blocks[0]["text"], "private prompt\nwith a second line");
    assert_eq!(blocks[1]["type"], "image", "{seen}");
    assert_eq!(blocks[1]["mimeType"], "image/png");
    assert_eq!(
        blocks[1]["data"],
        base64::engine::general_purpose::STANDARD.encode(picture)
    );
    assert_eq!(blocks[2]["type"], "resource_link", "{seen}");
    assert_eq!(blocks[2]["name"], "../notes v2.md");
    let digest = files[1]["id"].as_str().unwrap();
    assert_eq!(
        blocks[2]["uri"],
        format!("file:///tmp/goblins-attachments/{digest}.txt"),
        "the name never becomes a path"
    );
    let linked = seen["linked"].as_array().unwrap().last().unwrap();
    assert_eq!(linked["content"], "# Notes\n");
    assert_eq!(linked["writable"], false);
    assert!(
        linked["beside"].as_array().unwrap().iter().all(|name| {
            let name = name.as_str().unwrap();
            files
                .iter()
                .any(|file| name.starts_with(file["id"].as_str().unwrap()))
        }),
        "only the files themselves are mounted: {linked}"
    );
}

#[tokio::test]
async fn a_picture_is_never_sent_to_an_agent_that_does_not_advertise_picture_input() {
    let stored = tempfile::tempdir().unwrap();
    let picture = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x03\0\0\0\x02\x08\x06\0\0\0\0\0\0\0";
    let notes = stored_file(stored.path(), "notes.md", Some("text/plain"), b"# Notes\n");
    let diagram = stored_file(stored.path(), "diagram.png", Some("image/png"), picture);

    let (_refused_root, refused) = attached_turn("files-plain", &[diagram, notes.clone()]).await;
    let (_root, plain) = attached_turn("files-plain", &[notes]).await;

    let receipt = result(&refused);
    assert_eq!(receipt["state"], "failed", "{receipt}");
    assert_eq!(
        receipt["error"],
        "The agent cannot take this message: it does not take pictures, so nothing was sent; remove the picture and send again"
    );
    let journal = events(&refused);
    assert!(!journal.contains("linked"), "no prompt reached the agent");
    let rows: Vec<Value> = journal
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(
        rows.iter()
            .any(|row| row["kind"] == "acp_capabilities" && row["data"]["prompt_image"] == false),
        "{journal}"
    );
    assert!(
        rows.iter()
            .any(|row| row["kind"] == "agent_failure" && row["data"]["category"] == "unsupported"),
        "{journal}"
    );
    assert_eq!(result(&plain)["state"], "completed", "{}", result(&plain));
    let blocks = reported(&plain)["blocks"].as_array().unwrap().clone();
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[1]["type"], "resource_link");
}

#[tokio::test]
async fn the_engine_knows_whether_an_acp_agent_takes_pictures_only_once_it_has_said_so() {
    let root = tempfile::tempdir().unwrap();
    let (sessions, chats) = usage_chat(root.path()).await;
    create(&chats, root.path()).await;
    let before = chats.takes_pictures("acp-usage").await.unwrap();

    run_usage_turn(root.path(), &sessions, &chats, "first", "t1").await;

    assert_eq!(
        before, None,
        "an agent that never connected has said nothing"
    );
    assert_eq!(
        chats.takes_pictures("acp-usage").await.unwrap(),
        Some(false)
    );
    assert_eq!(
        chats.takes_pictures("chat-one").await.unwrap(),
        None,
        "a native harness has its own picture transport"
    );
    assert!(matches!(
        chats.takes_pictures("nobody").await,
        Err(goblins_core::harness::HarnessError::NotFound(_))
    ));
}

#[tokio::test]
async fn a_stored_picture_that_changed_since_its_upload_is_not_sent() {
    let stored = tempfile::tempdir().unwrap();
    let file = stored_file(
        stored.path(),
        "diagram.png",
        Some("image/png"),
        b"\x89PNG before",
    );
    fs::write(file["source"].as_str().unwrap(), b"\x89PNG after!").unwrap();

    let (_root, path) = attached_turn("files-image", &[file]).await;

    assert_ne!(result(&path)["state"], "completed");
    assert!(!events(&path).contains("linked"));
}

#[tokio::test]
async fn a_native_agent_is_told_where_its_files_are() {
    let stored = tempfile::tempdir().unwrap();
    let file = stored_file(stored.path(), "notes.md", None, b"# Notes\n");
    let root = tempfile::tempdir().unwrap();
    let path = descriptor(
        root.path(),
        "claude_code",
        json!({"events":[{"type":"result","subtype":"success","is_error":false,"session_id":"s","result":"ok"}]}),
    );
    modify(&path, |value| value["attachments"] = json!([file]));

    assert_eq!(run_wrapper(&path).await.unwrap(), 0);

    let observed: Value =
        serde_json::from_slice(&fs::read(root.path().join("observed.json")).unwrap()).unwrap();
    assert_eq!(
        observed["prompt"],
        format!(
            "private prompt\nwith a second line\n\nAttached files, read-only:\n- \"notes.md\": {}",
            file["source"].as_str().unwrap()
        )
    );
}
