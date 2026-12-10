#![cfg(target_os = "linux")]

use goblins_core::{
    backup,
    decided_by::Client,
    gates::{GateService, MergeRecord, MergeRequest},
    harness::{ChatService, Sandbox},
    portfolio_queue::{NodeSpec, PlanSpec, PortfolioQueue},
    projects::ProjectService,
    questions::{Answer, Question, QuestionInbox},
    resources::{EnforcementMode, ResourcePolicy, ResourceRequest},
    rules::RuleDecisions,
    session::{SessionError, SessionSendRequest, SessionService, SessionStartRequest},
};
use rusqlite::Connection;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::TempDir;

const PEER: &str = r#"#!/usr/bin/python3
import json, os, sys
from pathlib import Path
root = Path(os.environ['XDG_STATE_HOME']).parent.parent
methods = ['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
for line in sys.stdin:
    request = json.loads(line); method = request['method']; params = request['params']
    with (root/'requests.jsonl').open('a') as log:
        log.write(json.dumps(request)+'\n')
    config = json.loads((root/'config.json').read_text())
    state = json.loads((root/'runtime.json').read_text())
    result = None; error = None
    if method == 'hello':
        result = {'generation':1,'version':'0.1.23','core':{'id':'core-1','name':'fixture'},'framed':False,'methods':methods,'features':[]}
    elif method == 'terminal.run':
        result = {'address':'t'+str(state['next']),'name':params['name'],'state':'live','argv':params['argv'],'cwd':params['cwd'],'labels':params['labels'],'pid':1000+state['next'],'exit_code':None,'reason':None,'status':{'state':'idle'},'turn':0,'reported':True}
        state['next'] += 1; state['terminals'].append(result)
    elif method == 'terminal.list':
        wanted = params.get('labels', {})
        result = {'terminals':[t for t in state['terminals'] if (params.get('all') or t['state']=='live') and all(t['labels'].get(k)==v for k,v in wanted.items())],'hidden_finished':0,'machines':[]}
    elif method == 'terminal.get':
        result = next((t for t in state['terminals'] if t['address']==params['terminal']), None)
        if result is None:
            error = {'code':-32000,'message':'no terminal','data':{'kind':'not_found'}}
    elif method == 'terminal.send':
        state['sends'].append(params['terminal'])
        result = {'status':'idle','turn':len(state['sends']),'started':True}
    else:
        error = {'code':-32601,'message':'fixture method unavailable','data':{'kind':'not_found'}}
    (root/'runtime.tmp').write_text(json.dumps(state)); os.replace(root/'runtime.tmp', root/'runtime.json')
    if config.get('lose_reply') == method:
        sys.exit(9)
    reply = {'jsonrpc':'2.0','id':request['id']}
    reply['error' if error else 'result'] = error or result
    print(json.dumps(reply), flush=True)
"#;

struct Engine {
    sessions: Arc<SessionService>,
    gates: Arc<GateService>,
    quests: PortfolioQueue,
    cards: QuestionInbox,
    rules: RuleDecisions,
}

impl Engine {
    async fn stop(self) {
        let closed = self.sessions.store.when_closed();
        drop(self);
        closed.await;
    }

    async fn seen_by_the_owner(&self) -> Value {
        json!({
            "quests": self.quests.list().await.unwrap(),
            "cards": self.cards.cards().await.unwrap(),
            "rules": self.rules.approved("one").await.unwrap(),
        })
    }
}

struct Fixture {
    root: TempDir,
    peer: PathBuf,
    state: PathBuf,
    project: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let peer = root.path().join("hc-fixture");
        fs::write(&peer, PEER).unwrap();
        fs::set_permissions(&peer, fs::Permissions::from_mode(0o500)).unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        fs::write(
            root.path().join("runtime.json"),
            br#"{"next":1,"terminals":[],"sends":[]}"#,
        )
        .unwrap();
        let fixture = Self {
            state: root.path().join("goblins-state"),
            root,
            peer,
            project,
        };
        fixture.lose_reply_to(None);
        fixture
    }

    fn lose_reply_to(&self, method: Option<&str>) {
        fs::write(
            self.root.path().join("config.json"),
            json!({ "lose_reply": method }).to_string(),
        )
        .unwrap();
    }

    fn runtime(&self) -> Value {
        serde_json::from_slice(&fs::read(self.root.path().join("runtime.json")).unwrap()).unwrap()
    }

    fn asked_of_herdr(&self, method: &str) -> usize {
        fs::read_to_string(self.root.path().join("requests.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter(|line| serde_json::from_str::<Value>(line).unwrap()["method"] == method)
            .count()
    }

    async fn engine(&self) -> Engine {
        let sessions = SessionService::open(
            &self.state,
            &self.peer,
            "goblins-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(16 * 1024 * 1024),
                cpu_slot_budget: Some(2),
                max_concurrent_jobs: 2,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 5_000,
            },
        )
        .await
        .unwrap();
        let store = sessions.store.clone();
        let projects = ProjectService::open(store.clone(), sessions.state_dir.clone())
            .await
            .unwrap();
        let sandbox =
            Sandbox::start(Path::new("bwrap"), PathBuf::from("/nonexistent/owner-home")).await;
        let chats = ChatService::open(sessions.clone(), self.peer.clone(), sandbox)
            .await
            .unwrap();
        Engine {
            gates: GateService::open(sessions.clone(), projects, chats)
                .await
                .unwrap(),
            quests: PortfolioQueue::open(store.clone()).await.unwrap(),
            cards: QuestionInbox::open(store.clone()).await.unwrap(),
            rules: RuleDecisions::open(store).await.unwrap(),
            sessions,
        }
    }

    fn launch(&self, id: &str) -> SessionStartRequest {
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
}

fn card(id: &str) -> Question {
    Question {
        id: id.into(),
        project_id: "one".into(),
        prompt: format!("Decide {id}?"),
        choices: vec!["Yes".into(), "No".into()],
        recommended: Some(0),
    }
}

fn quests(id: &str) -> PlanSpec {
    let quest = |id: &str, priority| NodeSpec {
        id: id.into(),
        priority,
        depends_on: Vec::new(),
        task: json!({"project_id":"one","title":id,"instruction":"test","worker":{},"reviewer":{},"gate":{"argv":["true"]}}),
        follows: None,
        assignment: None,
    };
    PlanSpec {
        id: id.into(),
        title: "Quests".into(),
        max_active: 1,
        not_before_ms: None,
        deadline_ms: None,
        repeat: None,
        nodes: vec![quest("first", 100), quest("second", 50)],
        questions: Vec::new(),
    }
}

fn input() -> SessionSendRequest {
    SessionSendRequest {
        operation_id: "input-1".into(),
        text: "do this once".into(),
    }
}

fn landing() -> MergeRequest {
    MergeRequest {
        operation_id: "landing-1".into(),
        ship_operation_id: "ship-1".into(),
        gate_id: "gate-1".into(),
        expected_head: "0".repeat(40),
        auto: false,
        ready: false,
        subject: None,
        body: None,
    }
}

fn record_a_merge_sent_without_its_reply(state: &Path) {
    let request = landing();
    let record = MergeRecord {
        operation_id: request.operation_id.clone(),
        project_id: "one".into(),
        gate_id: request.gate_id.clone(),
        head: request.expected_head.clone(),
        url: "https://example.invalid/pull/1".into(),
        state: "pending".into(),
        auto: false,
        error: None,
        fence: 0,
        created_at_ms: 1,
        merged_onto: None,
    };
    Connection::open(state.join(backup::DATABASE))
        .unwrap()
        .execute(
            "INSERT INTO delivery_operations_v1(kind,project_id,operation_id,digest,data) VALUES('merge','one',?1,?2,?3)",
            [
                request.operation_id.clone(),
                hex::encode(Sha256::digest(serde_json::to_vec(&request).unwrap())),
                serde_json::to_string(&record).unwrap(),
            ],
        )
        .unwrap();
}

#[tokio::test]
async fn a_restored_engine_shows_what_the_backup_held_and_repeats_nothing_that_may_have_happened() {
    let fixture = Fixture::new();
    let engine = fixture.engine().await;
    engine
        .quests
        .submit(quests("before-the-backup"))
        .await
        .unwrap();
    engine.cards.ask(card("decided")).await.unwrap();
    engine.cards.ask(card("open")).await.unwrap();
    engine
        .cards
        .answer(
            "one".into(),
            "decided".into(),
            Answer::Choice { index: 1 },
            Client::Desktop,
        )
        .await
        .unwrap();
    let rule = hex::encode(Sha256::digest(b"a rule the owner approved once"));
    engine.rules.record("one", &rule).await.unwrap();

    engine.sessions.start(fixture.launch("ran")).await.unwrap();
    engine.sessions.tick().await.unwrap();
    assert_eq!(
        engine.sessions.status("ran").await.unwrap().launch_state,
        "running"
    );
    fixture.lose_reply_to(Some("terminal.send"));
    assert!(matches!(
        engine.sessions.send("ran", input()).await,
        Err(SessionError::Uncertain(_))
    ));
    fixture.lose_reply_to(Some("terminal.run"));
    engine
        .sessions
        .start(fixture.launch("cut-off"))
        .await
        .unwrap();
    engine.sessions.tick().await.unwrap();
    fixture.lose_reply_to(None);
    let at_backup_time = engine.seen_by_the_owner().await;
    engine.stop().await;
    Connection::open(fixture.state.join(backup::DATABASE))
        .unwrap()
        .execute(
            "UPDATE sessions SET data=json_set(data,'$.record.launch_state','launching') WHERE id='cut-off'",
            [],
        )
        .unwrap();
    record_a_merge_sent_without_its_reply(&fixture.state);
    let (launches, inputs) = (
        fixture.asked_of_herdr("terminal.run"),
        fixture.asked_of_herdr("terminal.send"),
    );
    assert_eq!((launches, inputs), (2, 1));

    let saved = fixture.root.path().join("backup");
    backup::write(&fixture.state, &saved).unwrap();

    let later = fixture.engine().await;
    later
        .quests
        .submit(quests("after-the-backup"))
        .await
        .unwrap();
    later
        .cards
        .answer("one".into(), "open".into(), Answer::Skip, Client::Desktop)
        .await
        .unwrap();
    assert_ne!(later.seen_by_the_owner().await, at_backup_time);
    later.stop().await;
    let mut runtime = fixture.runtime();
    runtime["terminals"]
        .as_array_mut()
        .unwrap()
        .retain(|terminal| terminal["argv"][1] != "cut-off");
    fs::write(
        fixture.root.path().join("runtime.json"),
        runtime.to_string(),
    )
    .unwrap();

    backup::restore(&saved, &fixture.state).unwrap();
    let restored = fixture.engine().await;
    restored.sessions.tick().await.unwrap();
    restored.sessions.tick().await.unwrap();

    assert_eq!(restored.seen_by_the_owner().await, at_backup_time);
    assert!(
        restored
            .cards
            .answer(
                "one".into(),
                "decided".into(),
                Answer::Choice { index: 0 },
                Client::Desktop
            )
            .await
            .is_err(),
        "a once-only decision made before the backup cannot be made again"
    );

    let cut_off = restored.sessions.status("cut-off").await.unwrap();
    assert_eq!(cut_off.launch_state, "uncertain");
    assert!(
        cut_off
            .last_error
            .as_deref()
            .unwrap()
            .contains("it will not be started again")
    );
    assert_eq!(
        restored.sessions.status("ran").await.unwrap().launch_state,
        "running"
    );
    assert_eq!(fixture.asked_of_herdr("terminal.run"), launches);

    assert!(matches!(
        restored.sessions.send("ran", input()).await,
        Err(SessionError::Uncertain(_))
    ));
    let unresolved = restored
        .sessions
        .status("ran")
        .await
        .unwrap()
        .unresolved_operations;
    assert_eq!(unresolved.len(), 1);
    assert_eq!(unresolved[0].operation_id, "input-1");
    assert_eq!(unresolved[0].state, "uncertain");
    assert_eq!(fixture.asked_of_herdr("terminal.send"), inputs);

    let merge = restored.gates.merge("one", landing()).await.unwrap();
    assert_eq!(merge.state, "uncertain");
    assert!(merge.error.unwrap().contains("inspect its outcome"));
}
