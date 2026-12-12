//! Wake rules for the assigned CEO conversation over the real chat queue.
//! Herdr is an isolated protocol fixture and turn receipts are written by the
//! test; no provider, account or network is used. Task records are written
//! directly, so only their committed state transitions are under test here.
#![cfg(unix)]

use goblins_core::{
    bridge::{AgentToolCall, BridgeScope, BridgeService},
    ceo_wake::{CeoWake, WAKE_ID_PREFIX},
    controller::write_json,
    decided_by::Client,
    gates::GateService,
    harness::{ChatCreateRequest, ChatService, HarnessKind, QueueAction, TurnRequest, TurnState},
    integrations::IntegrationService,
    mcp::McpService,
    orchestration::Orchestration,
    portfolio::{CeoBinding, Portfolio},
    portfolio_queue::{
        Dispatch, NodeRecord, NodeSpec, Observed, Phase, PlanSpec, PortfolioQueue, ProposalDecision,
    },
    projects::{ProjectService, RegisterProject},
    questions::{Answer, QuestionInbox},
    resources::{ResourcePolicy, ResourceRequest},
    session::SessionService,
    tasks::TaskService,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{Arc, OnceLock},
};
use tempfile::TempDir;

const PEER: &str = r#"#!/usr/bin/python3
import json,os,sys
from pathlib import Path
root=Path(os.environ['XDG_STATE_HOME']).parent.parent
path=root/'terminals.json'
methods=['hello','server.status','terminal.run','terminal.get','terminal.list','terminal.read','terminal.send','terminal.keys','terminal.interrupt','terminal.kill','events.subscribe']
def terms(): return json.loads(path.read_text()) if path.exists() else {}
for line in sys.stdin:
 r=json.loads(line); m=r['method']; p=r.get('params',{})
 if m=='hello': result={'generation':1,'version':'0.1.23','core':{'id':'wake-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
 elif m=='terminal.run':
  t=terms(); a='t'+str(len(t)+1); result={'address':a,'name':p['name'],'state':'live','labels':p['labels'],'argv':p['argv'],'cwd':p['cwd'],'pid':1234,'exit_code':None,'reason':None,'status':None,'turn':0,'reported':False}; t[a]=result; path.write_text(json.dumps(t))
 elif m=='terminal.get': result=terms()[p['terminal']]
 elif m=='terminal.list': result={'terminals':[t for t in terms().values() if all(t['labels'].get(k)==v for k,v in p.get('labels',{}).items())],'hidden_finished':0,'machines':[]}
 else: result={}
 print(json.dumps({'jsonrpc':'2.0','id':r['id'],'result':result}),flush=True)
"#;

fn peer() -> PathBuf {
    static DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = DIRECTORY.get_or_init(|| {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("hc");
        fs::write(&path, PEER).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o500)).unwrap();
        directory
    });
    directory.path().join("hc")
}

const CEO: &str = "ceo";
const PROJECT: &str = "source";

struct Fixture {
    root: TempDir,
    database: PathBuf,
    sessions: Arc<SessionService>,
    chats: Arc<ChatService>,
    bridge: Arc<BridgeService>,
    portfolio: Portfolio,
    proposals: PortfolioQueue,
    questions: QuestionInbox,
    wake: CeoWake,
    projects: Arc<ProjectService>,
    tasks: Arc<TaskService>,
}

impl Fixture {
    /// A registered project and a CEO conversation that is not yet assigned.
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join(PROJECT);
        fs::create_dir(&source).unwrap();
        let fixture = Self::open(root).await;
        fixture
            .projects
            .register(RegisterProject {
                id: PROJECT.into(),
                name: "Source".into(),
                cwd: source,
            })
            .await
            .unwrap();
        fixture.create_chat(CEO).await;
        fixture
    }

    async fn open(root: TempDir) -> Self {
        let executable = peer();
        let state_dir = root.path().join("state");
        let sessions = SessionService::open(
            &state_dir,
            &executable,
            "wake-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(32 * 1024 * 1024),
                cpu_slot_budget: Some(2),
                max_concurrent_jobs: 2,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
        )
        .await
        .unwrap();
        let store = sessions.store.clone();
        let projects = ProjectService::open(store.clone(), state_dir.clone())
            .await
            .unwrap();
        let catalog = IntegrationService::open(store.clone()).await.unwrap();
        let mcp = McpService::open(store.clone(), catalog, projects.clone())
            .await
            .unwrap();
        let bridge = BridgeService::open(
            store.clone(),
            projects.clone(),
            mcp,
            &state_dir,
            "http://127.0.0.1:43220".into(),
        )
        .await
        .unwrap();
        let chats = ChatService::open(
            sessions.clone(),
            "/bin/true".into(),
            goblins_core::harness::Sandbox::start(
                std::path::Path::new("bwrap"),
                std::path::PathBuf::from("/nonexistent/owner-home"),
            )
            .await,
        )
        .await
        .unwrap();
        let gates = GateService::open(sessions.clone(), projects.clone(), chats.clone())
            .await
            .unwrap();
        let tasks = TaskService::open(
            sessions.clone(),
            chats.clone(),
            gates,
            projects.clone(),
            bridge.clone(),
        )
        .await
        .unwrap();
        let portfolio = Portfolio::open(store.clone()).await.unwrap();
        let proposals = PortfolioQueue::open(store.clone()).await.unwrap();
        let questions = QuestionInbox::open(store.clone()).await.unwrap();
        Orchestration::open(store.clone()).await.unwrap();
        let wake = CeoWake::open(store).await.unwrap();
        Self {
            root,
            database: state_dir.join("state.sqlite3"),
            sessions,
            chats,
            bridge,
            portfolio,
            proposals,
            questions,
            wake,
            projects,
            tasks,
        }
    }

    async fn restart(self) -> Self {
        let Self {
            root,
            database,
            sessions,
            chats,
            bridge,
            portfolio,
            proposals,
            questions,
            wake,
            projects,
            tasks,
        } = self;
        drop((
            database, sessions, chats, bridge, portfolio, proposals, questions, wake, projects,
            tasks,
        ));
        Self::open(root).await
    }

    async fn create_chat(&self, id: &str) {
        self.chats
            .create(ChatCreateRequest {
                id: id.into(),
                title: None,
                kind: HarnessKind::Codex,
                executable: "/bin/true".into(),
                cwd: self.root.path().join(PROJECT),
                model: None,
                resources: ResourceRequest {
                    memory_bytes: 1024 * 1024,
                    disk_bytes: 0,
                    ..Default::default()
                },
                priority: 0,
                environment: Default::default(),
                options: Default::default(),
            })
            .await
            .unwrap();
    }

    async fn succeed_with_started(&self, chat: &str) {
        self.create_chat(chat).await;
        self.portfolio
            .succeed(self.portfolio.ceo().await.unwrap().unwrap(), chat.into())
            .await
            .unwrap();
        self.chats
            .turn(
                chat,
                TurnRequest {
                    id: "start".into(),
                    text: "Begin supervising.".into(),
                },
            )
            .await
            .unwrap();
        self.complete_turn_in(chat, "start").await;
    }

    /// An assigned CEO whose first turn has completed.
    async fn started() -> Self {
        let fixture = Self::new().await;
        fixture.assign_ceo().await;
        fixture.start_ceo().await;
        fixture
    }

    async fn assign_ceo(&self) {
        self.portfolio
            .bind(CeoBinding {
                project_id: PROJECT.into(),
                chat_id: CEO.into(),
            })
            .await
            .unwrap();
    }

    async fn start_ceo(&self) {
        self.chats
            .turn(
                CEO,
                TurnRequest {
                    id: "start".into(),
                    text: "Begin supervising.".into(),
                },
            )
            .await
            .unwrap();
        self.complete_turn("start").await;
    }

    fn sql(&self) -> Connection {
        Connection::open(&self.database).unwrap()
    }

    /// Ends a CEO turn the way a finished wrapper does: a private receipt and
    /// a terminal that exited. Pending queued messages may then be dispatched.
    async fn complete_turn(&self, turn_id: &str) {
        self.complete_turn_in(CEO, turn_id).await;
    }

    async fn complete_turn_in(&self, chat_id: &str, turn_id: &str) {
        self.chats.tick().await.unwrap();
        self.sessions.tick().await.unwrap();
        let chat = self.chats.status(chat_id).await.unwrap();
        let turn = chat.turns.iter().find(|turn| turn.id == turn_id).unwrap();
        let address = self
            .sessions
            .status(&turn.session_id)
            .await
            .unwrap()
            .address
            .unwrap();
        let stored: String = self
            .sql()
            .query_row(
                "SELECT stored FROM harness_turns WHERE chat_id=?1 AND id=?2",
                params![chat_id, turn_id],
                |row| row.get(0),
            )
            .unwrap();
        let stored: Value = serde_json::from_str(&stored).unwrap();
        write_json(
            &PathBuf::from(stored["directory"].as_str().unwrap()).join("result.json"),
            &json!({"version":1,"turn_id":turn_id,"state":"completed","provider_session_id":format!("provider-{chat_id}"),"exit_code":0,"error":null}),
        )
        .unwrap();
        let path = self.root.path().join("terminals.json");
        let mut terminals: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        terminals[&address]["state"] = json!("finished");
        terminals[&address]["exit_code"] = json!(0);
        terminals[&address]["pid"] = Value::Null;
        terminals[&address]["reason"] = json!("exit");
        fs::write(path, terminals.to_string()).unwrap();
        self.sessions.tick().await.unwrap();
        self.chats.tick().await.unwrap();
        let chat = self.chats.status(chat_id).await.unwrap();
        let turn = chat.turns.iter().find(|turn| turn.id == turn_id).unwrap();
        assert_eq!(turn.state, TurnState::Completed, "{:?}", turn.error);
    }

    async fn register(&self, id: &str, name: &str) {
        let cwd = self.root.path().join(id);
        fs::create_dir(&cwd).unwrap();
        self.projects
            .register(RegisterProject {
                id: id.into(),
                name: name.into(),
                cwd,
            })
            .await
            .unwrap();
    }

    /// Commits a task record in `state`, as the task service does on a change.
    fn task(&self, id: &str, state: &str) {
        self.task_in(PROJECT, id, state);
    }

    fn task_in(&self, project: &str, id: &str, state: &str) {
        let stored = json!({"record":{
            "project_id":project,"title":format!("Title of {id}"),"state":state,"updated_at_ms":1,
            "worktree_project_id":format!("worktree-{id}"),
            "steps":[{"chat_id":format!("worker-{id}"),"kind":"implement"}]}});
        self.sql()
            .execute(
                "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET stored=excluded.stored",
                params![id, stored.to_string()],
            )
            .unwrap();
    }

    fn ceo_scope(&self) -> BridgeScope {
        BridgeScope {
            chat_id: CEO.into(),
            project_id: PROJECT.into(),
            server_ids: Default::default(),
            browser_ids: Default::default(),
            read_only: false,
        }
    }

    async fn tool(&self, scope: &BridgeScope, name: &str, arguments: Value) -> Value {
        self.bridge
            .call(
                scope,
                AgentToolCall {
                    name: name.into(),
                    arguments: arguments.as_object().unwrap().clone(),
                },
            )
            .await
            .unwrap()
    }

    /// The implementing worker of `task` reports to the CEO; returns the sequence.
    async fn worker_message(&self, task: &str, id: &str) -> i64 {
        let scope = BridgeScope {
            chat_id: format!("worker-{task}"),
            project_id: format!("worktree-{task}"),
            ..self.ceo_scope()
        };
        self.tool(
            &scope,
            "goblins_task_message_send",
            json!({"id":id,"text":"Blocked on a schema decision."}),
        )
        .await["seq"]
            .as_i64()
            .unwrap()
    }

    /// The owner answers the newest unanswered question in the inbox.
    async fn answer_question(&self) {
        let cards = self.questions.cards().await.unwrap();
        let card = cards.iter().find(|card| card.answer.is_none()).unwrap();
        self.questions
            .answer(
                card.question.project_id.clone(),
                card.question.id.clone(),
                Answer::Choice { index: 0 },
                goblins_core::decided_by::Client::Desktop,
            )
            .await
            .unwrap();
    }

    async fn advance(&self) -> Option<Dispatch> {
        self.proposals
            .advance(self.tasks.observer().unwrap())
            .await
            .unwrap()
    }

    async fn node(&self, id: &str) -> NodeRecord {
        let plans = self.proposals.list().await.unwrap();
        plans[0].runs[0]
            .nodes
            .iter()
            .find(|node| node.id == id)
            .unwrap()
            .clone()
    }

    fn count_plan_writes(&self) -> impl Fn() -> i64 {
        let sql = self.sql();
        sql.execute_batch(
            "CREATE TABLE plan_writes(n INTEGER NOT NULL); INSERT INTO plan_writes VALUES(0);
             CREATE TRIGGER count_plan_writes AFTER UPDATE ON portfolio_plans_v1 BEGIN UPDATE plan_writes SET n=n+1; END;",
        )
        .unwrap();
        move || {
            sql.query_row("SELECT n FROM plan_writes", [], |row| row.get(0))
                .unwrap()
        }
    }

    async fn tick(&self) {
        let ceo = self.portfolio.ceo().await.unwrap();
        self.wake.tick(&self.chats, ceo.as_ref()).await.unwrap();
    }

    /// Every wake the CEO conversation holds, dispatched turns first.
    async fn wakes(&self) -> Vec<String> {
        let chat = self.chats.status(CEO).await.unwrap();
        let turns = chat.turns.into_iter().map(|turn| (turn.id, turn.text));
        let queued = chat.message_queue.into_iter().map(|m| (m.id, m.text));
        turns
            .chain(queued)
            .filter(|(id, _)| id.starts_with(WAKE_ID_PREFIX))
            .map(|(_, text)| text)
            .collect()
    }

    /// Dispatches the queued wake as a CEO turn and returns its ID.
    async fn dispatch_wake(&self) -> String {
        self.chats.tick().await.unwrap();
        let chat = self.chats.status(CEO).await.unwrap();
        assert!(chat.message_queue.is_empty());
        chat.turns.last().unwrap().id.clone()
    }
}

fn plan() -> PlanSpec {
    PlanSpec {
        id: "plan-1".into(),
        title: "Portfolio".into(),
        max_active: 1,
        not_before_ms: None,
        deadline_ms: None,
        repeat: None,
        questions: Vec::new(),
        nodes: vec![NodeSpec {
            id: "work".into(),
            priority: 0,
            depends_on: Vec::new(),
            task: json!({"project_id":PROJECT,"title":"work","instruction":"test","worker":{},"reviewer":{},"gate":{"argv":["true"]}}),
            follows: None,
            assignment: None,
        }],
    }
}

#[tokio::test]
async fn every_finished_or_stopped_task_is_reported_in_one_wake() {
    let f = Fixture::started().await;
    f.tick().await;
    for state in ["ready", "needs_attention", "uncertain", "cancelled"] {
        f.task(&format!("task-{state}"), state);
    }

    f.tick().await;

    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 1);
    assert_eq!(
        what_changed(&wakes[0]),
        [
            r#"- Project "Source" (source):"#,
            r#"  - Task task-ready "Title of task-ready" is ready: verification and independent review passed, and nothing is merged or delivered."#,
            r#"  - Task task-needs_attention "Title of task-needs_attention" needs attention: automation stopped and will not continue by itself."#,
            r#"  - Task task-uncertain "Title of task-uncertain" is uncertain: an outcome could not be confirmed and nothing is retried automatically."#,
            r#"  - Task task-cancelled "Title of task-cancelled" was cancelled."#,
        ]
    );
}

fn what_changed(wake: &str) -> Vec<&str> {
    wake.lines()
        .skip_while(|line| !line.starts_with("What changed"))
        .skip(1)
        .take_while(|line| !line.is_empty())
        .collect()
}

#[tokio::test]
async fn tasks_that_finish_together_are_one_wake_grouped_under_each_projects_name() {
    let f = Fixture::started().await;
    f.register("zeta", "Atlas").await;
    f.register("beta", "Beta").await;
    f.tick().await;
    f.task_in("beta", "task-b1", "ready");
    f.task_in(PROJECT, "task-s1", "ready");
    f.task_in("zeta", "task-z1", "needs_attention");
    f.task_in("beta", "task-b2", "cancelled");
    f.task_in(PROJECT, "task-s2", "ready");

    f.tick().await;
    f.tick().await;

    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    assert_eq!(
        what_changed(&wakes[0]),
        [
            r#"- Project "Atlas" (zeta):"#,
            r#"  - Task task-z1 "Title of task-z1" needs attention: automation stopped and will not continue by itself."#,
            r#"- Project "Beta" (beta):"#,
            r#"  - Task task-b1 "Title of task-b1" is ready: verification and independent review passed, and nothing is merged or delivered."#,
            r#"  - Task task-b2 "Title of task-b2" was cancelled."#,
            r#"- Project "Source" (source):"#,
            r#"  - Task task-s1 "Title of task-s1" is ready: verification and independent review passed, and nothing is merged or delivered."#,
            r#"  - Task task-s2 "Title of task-s2" is ready: verification and independent review passed, and nothing is merged or delivered."#,
        ]
    );
}

const HELD_BY_A_QUESTION: &str = "waiting for an answer to the question its goblin asked the owner";
const SLOT_TAKEN: &str = "portfolio active-task limit reached";

#[tokio::test]
async fn a_question_hold_ends_with_the_stage_that_asked_and_with_a_cancel() {
    let next_stage = "json_insert(stored,'$.record.steps[#]',json_object('kind','verify'))";
    let cancelling = "json_set(stored,'$.record.state','cancelling')";

    for what_happens_to_the_asking_task in [next_stage, cancelling] {
        let f = Fixture::started().await;
        f.register("alpha", "Alpha").await;
        f.register("beta", "Beta").await;
        f.tick().await;
        let node = |id: &str, project: &str, priority: i32| NodeSpec {
            id: id.into(),
            priority,
            depends_on: Vec::new(),
            task: json!({"project_id":project,"title":id,"instruction":"test","worker":{},"reviewer":{},"gate":{"argv":["true"]}}),
            follows: None,
            assignment: None,
        };
        f.proposals
            .submit(PlanSpec {
                nodes: vec![node("asks", "alpha", 100), node("eligible", "beta", 50)],
                ..plan()
            })
            .await
            .unwrap();
        let asks = f.advance().await.unwrap();
        f.task_in("alpha", &asks.task_id, "implementing");
        let goblin = BridgeScope {
            chat_id: format!("worker-{}", asks.task_id),
            project_id: format!("worktree-{}", asks.task_id),
            ..f.ceo_scope()
        };
        f.tool(
            &goblin,
            "goblins_ask_owner",
            json!({"id":"schema","prompt":"Which schema?","choices":["Keep","Replace"]}),
        )
        .await;

        f.sql()
            .execute(
                &format!("UPDATE autonomous_tasks_v1 SET stored={what_happens_to_the_asking_task} WHERE id=?1"),
                [&asks.task_id],
            )
            .unwrap();

        assert!(
            f.advance().await.is_none(),
            "{what_happens_to_the_asking_task}"
        );
        assert_eq!(f.node("asks").await.reason, None);
        assert_eq!(f.node("eligible").await.reason.as_deref(), Some(SLOT_TAKEN));
    }
}

#[tokio::test]
async fn a_goblins_open_question_frees_the_one_builder_slot_until_it_is_answered_once() {
    let f = Fixture::started().await;
    f.register("alpha", "Alpha").await;
    f.register("beta", "Beta").await;
    f.tick().await;
    let node = |id: &str, project: &str, priority: i32| NodeSpec {
        id: id.into(),
        priority,
        depends_on: Vec::new(),
        task: json!({"project_id":project,"title":id,"instruction":"test","worker":{},"reviewer":{},"gate":{"argv":["true"]}}),
        follows: None,
        assignment: None,
    };
    f.proposals
        .submit(PlanSpec {
            nodes: vec![
                node("asks", "alpha", 100),
                node("eligible", "beta", 50),
                node("last", PROJECT, 10),
            ],
            ..plan()
        })
        .await
        .unwrap();
    let asks = f.advance().await.unwrap();
    assert_eq!(asks.task["project_id"], "alpha");
    f.task_in("alpha", &asks.task_id, "implementing");
    assert!(f.advance().await.is_none());
    assert_eq!(f.node("eligible").await.reason.as_deref(), Some(SLOT_TAKEN));
    let goblin = BridgeScope {
        chat_id: format!("worker-{}", asks.task_id),
        project_id: format!("worktree-{}", asks.task_id),
        ..f.ceo_scope()
    };

    let asked = f
        .tool(
            &goblin,
            "goblins_ask_owner",
            json!({"id":"schema","prompt":"Which schema?","choices":["Keep","Replace"]}),
        )
        .await;

    assert_eq!(asked["answer"], Value::Null);
    let eligible = f.advance().await.unwrap();
    assert_eq!(eligible.task["project_id"], "beta");
    f.task_in("beta", &eligible.task_id, "implementing");
    assert!(f.advance().await.is_none());
    let blocked = f.node("asks").await;
    assert_eq!(blocked.phase, Phase::Linked);
    assert_eq!(blocked.task_id, asks.task_id);
    assert_eq!(blocked.reason.as_deref(), Some(HELD_BY_A_QUESTION));
    assert_eq!(f.node("last").await.reason.as_deref(), Some(SLOT_TAKEN));
    f.tick().await;
    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    assert!(
        wakes[0].contains("asked the owner a question"),
        "{}",
        wakes[0]
    );
    let plan_writes = f.count_plan_writes();

    f.answer_question().await;

    assert!(f.advance().await.is_none());
    assert_eq!(plan_writes(), 1);
    let continued = f.node("asks").await;
    assert_eq!(continued.phase, Phase::Linked);
    assert_eq!(continued.task_id, asks.task_id);
    assert_eq!(continued.reason, None);
    let decision = f
        .tool(&goblin, "goblins_owner_decision", json!({"id":"schema"}))
        .await;
    assert_eq!(decision["answer"], json!({"kind":"choice","index":0}));
    let card = &f.questions.cards().await.unwrap()[0];
    let again = f
        .questions
        .answer(
            card.question.project_id.clone(),
            card.question.id.clone(),
            Answer::Choice { index: 1 },
            goblins_core::decided_by::Client::Desktop,
        )
        .await;
    assert!(again.is_err());
    let restarted = PortfolioQueue::open(f.sessions.store.clone())
        .await
        .unwrap();
    for _ in 0..2 {
        let dispatch = restarted
            .advance(f.tasks.observer().unwrap())
            .await
            .unwrap();
        assert!(dispatch.is_none());
    }
    assert_eq!(plan_writes(), 1);
    f.task_in("beta", &eligible.task_id, "ready");
    assert!(f.advance().await.is_none());
    assert_eq!(f.node("last").await.reason.as_deref(), Some(SLOT_TAKEN));
    f.task_in("alpha", &asks.task_id, "ready");
    let last = f.advance().await.unwrap();
    assert_eq!(last.task["project_id"], PROJECT);
    let ids = [&asks.task_id, &eligible.task_id, &last.task_id];
    assert_eq!(
        ids.iter().collect::<std::collections::BTreeSet<_>>().len(),
        3
    );
    f.tick().await;
    assert_eq!(f.wakes().await.len(), 1);
}

#[tokio::test]
async fn a_restart_and_two_clients_leave_one_decision_and_one_wake_for_the_question_and_each_finish()
 {
    let f = Fixture::started().await;
    f.register("alpha", "Alpha").await;
    f.register("beta", "Beta").await;
    f.tick().await;
    let node = |id: &str, project: &str, priority: i32| NodeSpec {
        id: id.into(),
        priority,
        depends_on: Vec::new(),
        task: json!({"project_id":project,"title":id,"instruction":"test","worker":{},"reviewer":{},"gate":{"argv":["true"]}}),
        follows: None,
        assignment: None,
    };
    f.proposals
        .submit(PlanSpec {
            nodes: vec![
                node("asks", "alpha", 100),
                node("eligible", "beta", 50),
                node("last", PROJECT, 10),
            ],
            ..plan()
        })
        .await
        .unwrap();
    let asks = f.advance().await.unwrap();
    f.task_in("alpha", &asks.task_id, "implementing");
    let goblin = BridgeScope {
        chat_id: format!("worker-{}", asks.task_id),
        project_id: format!("worktree-{}", asks.task_id),
        ..f.ceo_scope()
    };
    f.tool(
        &goblin,
        "goblins_ask_owner",
        json!({"id":"schema","prompt":"Which schema?","choices":["Keep","Replace"]}),
    )
    .await;
    let eligible = f.advance().await.unwrap();
    f.task_in("beta", &eligible.task_id, "implementing");
    f.tick().await;
    let question_wake = f.dispatch_wake().await;
    f.complete_turn(&question_wake).await;
    let plans_before = f.proposals.list().await.unwrap();
    let cards_before = serde_json::to_value(f.questions.cards().await.unwrap()).unwrap();
    let task_ids_before = task_ids(&f);

    let f = f.restart().await;
    for _ in 0..3 {
        f.tick().await;
    }

    assert_eq!(eligible.task["project_id"], "beta");
    assert_eq!(f.proposals.list().await.unwrap(), plans_before);
    assert_eq!(
        serde_json::to_value(f.questions.cards().await.unwrap()).unwrap(),
        cards_before
    );
    assert_eq!(task_ids(&f), task_ids_before);
    assert_eq!(f.wakes().await.len(), 1);
    assert!(f.advance().await.is_none());
    let blocked = f.node("asks").await;
    assert_eq!(blocked.phase, Phase::Linked);
    assert_eq!(blocked.task_id, asks.task_id);
    assert_eq!(blocked.reason.as_deref(), Some(HELD_BY_A_QUESTION));
    let running = f.node("eligible").await;
    assert_eq!(running.phase, Phase::Linked);
    assert_eq!(running.task_id, eligible.task_id);
    assert_eq!(f.node("last").await.reason.as_deref(), Some(SLOT_TAKEN));

    let card = f.questions.cards().await.unwrap().remove(0);
    let phone = Client::Phone {
        device_id: "phone-1".into(),
    };
    let answer = |client: Client, index: usize| {
        f.questions.answer(
            card.question.project_id.clone(),
            card.question.id.clone(),
            Answer::Choice { index },
            client,
        )
    };
    let (from_phone, from_desktop) =
        tokio::join!(answer(phone.clone(), 0), answer(Client::Desktop, 1));
    let decided: Vec<_> = [(phone, 0, from_phone), (Client::Desktop, 1, from_desktop)]
        .into_iter()
        .filter(|(_, _, result)| result.is_ok())
        .collect();
    assert_eq!(decided.len(), 1);
    let (winner, choice, result) = &decided[0];
    assert_eq!(result.as_ref().unwrap().as_ref(), Some(winner));
    let late = answer(Client::Desktop, 1 - choice).await;
    assert!(late.is_err());
    let recorded = f.questions.cards().await.unwrap().remove(0);
    assert_eq!(recorded.decided_by.as_ref(), Some(winner));
    assert_eq!(recorded.answer, Some(Answer::Choice { index: *choice }));
    let delivered = f
        .tool(&goblin, "goblins_owner_decision", json!({"id":"schema"}))
        .await;
    assert_eq!(delivered["answer"], json!({"kind":"choice","index":choice}));
    let reread = f
        .tool(&goblin, "goblins_owner_decision", json!({"id":"schema"}))
        .await;
    assert_eq!(reread, delivered);
    assert!(f.advance().await.is_none());
    let continued = f.node("asks").await;
    assert_eq!(continued.phase, Phase::Linked);
    assert_eq!(continued.task_id, asks.task_id);
    assert_eq!(continued.reason, None);
    for _ in 0..3 {
        f.tick().await;
    }
    assert_eq!(f.wakes().await.len(), 1);

    f.task_in("beta", &eligible.task_id, "ready");
    for _ in 0..3 {
        f.tick().await;
    }
    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 2, "{wakes:?}");
    assert!(wakes[1].contains(&format!("Task {} ", eligible.task_id)));
    assert!(f.advance().await.is_none());
    assert_eq!(f.node("last").await.reason.as_deref(), Some(SLOT_TAKEN));
    let finish_wake = f.dispatch_wake().await;
    f.complete_turn(&finish_wake).await;
    f.task_in("alpha", &asks.task_id, "ready");
    let last = f.advance().await.unwrap();
    for _ in 0..3 {
        f.tick().await;
    }
    assert_eq!(last.task["project_id"], PROJECT);
    let ids = [&asks.task_id, &eligible.task_id, &last.task_id];
    assert_eq!(
        ids.iter().collect::<std::collections::BTreeSet<_>>().len(),
        3
    );
    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 3, "{wakes:?}");
    for id in [&asks.task_id, &eligible.task_id] {
        let reports = wakes
            .iter()
            .filter(|wake| wake.contains(&format!("Task {id} ")))
            .count();
        assert_eq!(reports, 1, "{id}");
    }
    let question_reports = wakes
        .iter()
        .filter(|wake| wake.contains("asked the owner a question"))
        .count();
    assert_eq!(question_reports, 1);
}

fn task_ids(f: &Fixture) -> Vec<String> {
    let sql = f.sql();
    let mut statement = sql
        .prepare("SELECT id FROM autonomous_tasks_v1 ORDER BY id")
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[tokio::test]
async fn a_task_that_is_still_in_progress_does_not_wake_the_ceo() {
    let f = Fixture::started().await;
    f.tick().await;
    for state in [
        "preparing",
        "planning",
        "implementing",
        "verifying",
        "repairing",
        "reviewing",
        "cancelling",
    ] {
        f.task(&format!("task-{state}"), state);
    }

    f.tick().await;

    assert!(f.wakes().await.is_empty());
    assert_eq!(f.wake.status().await.unwrap().pending_id, None);
}

#[tokio::test]
async fn a_tick_with_nothing_new_commits_no_write() {
    for is_ceo_started in [false, true] {
        let f = if is_ceo_started {
            Fixture::started().await
        } else {
            Fixture::new().await
        };
        f.tick().await;
        let observer = f.sql();
        // SQLite raises data_version when another connection commits a write.
        let committed_writes = || -> i64 {
            observer
                .query_row("PRAGMA data_version", [], |row| row.get(0))
                .unwrap()
        };
        let before = committed_writes();

        for _ in 0..3 {
            f.tick().await;
        }
        let after_idle_ticks = committed_writes();
        f.task("probe", "planning");

        assert_eq!(after_idle_ticks, before);
        assert_ne!(committed_writes(), before);
    }
}

async fn steps_of_a_quiet_pass_after_reporting(history: usize) -> u64 {
    let f = Fixture::started().await;
    f.tick().await;
    let mut sql = f.sql();
    let tx = sql.transaction().unwrap();
    for number in 0..history {
        let stored = json!({"record":{
            "project_id":PROJECT,"title":"Finished","state":"ready","updated_at_ms":1,
            "worktree_project_id":format!("worktree-{number}"),"steps":[]}});
        tx.execute(
            "INSERT INTO autonomous_tasks_v1(id,stored) VALUES(?1,?2)",
            params![format!("task-{number}"), stored.to_string()],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO ceo_wake_questions_v1(project_id,question_id,request_id,is_settled) VALUES(?1,?2,?2,1)",
            params![PROJECT, format!("question-{number}")],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    f.tick().await;
    let wake = f.dispatch_wake().await;
    f.complete_turn(&wake).await;
    f.tick().await;
    assert_eq!(f.wake.status().await.unwrap().pending_id, None);

    let before = f.sessions.store.steps();
    f.tick().await;
    f.sessions.store.steps() - before
}

#[tokio::test]
async fn a_quiet_pass_does_the_same_work_behind_ten_or_a_thousand_reported_items() {
    let short = steps_of_a_quiet_pass_after_reporting(10).await;
    let long = steps_of_a_quiet_pass_after_reporting(1000).await;

    assert_eq!(long, short, "SQLite steps of one pass");
}

async fn steps_of_a_pass_behind_ceo_turns(turns: usize, is_wake_running: bool) -> u64 {
    let f = Fixture::started().await;
    f.tick().await;
    f.sql()
        .execute_batch(&format!(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<{turns})
             INSERT INTO harness_turns(chat_id,id,ordinal,stored)
             SELECT chat_id,'history-'||i,ordinal+i,json_set(stored,'$.record.id','history-'||i)
             FROM harness_turns,n WHERE chat_id='{CEO}' AND id='start'"
        ))
        .unwrap();
    f.tick().await;
    if is_wake_running {
        f.task("finished", "ready");
        f.tick().await;
        f.dispatch_wake().await;
    }
    assert_eq!(
        f.wake.status().await.unwrap().pending_id.is_some(),
        is_wake_running
    );

    let before = f.sessions.store.steps();
    f.tick().await;
    f.sessions.store.steps() - before
}

#[tokio::test]
async fn a_pass_reads_the_open_ceo_turns_and_not_the_finished_ones() {
    for is_wake_running in [false, true] {
        let short = steps_of_a_pass_behind_ceo_turns(10, is_wake_running).await;
        let long = steps_of_a_pass_behind_ceo_turns(900, is_wake_running).await;

        assert_eq!(
            long, short,
            "SQLite steps of one pass behind 10 and 900 finished CEO turns, a wake running: {is_wake_running}"
        );
    }
}

#[tokio::test]
async fn a_wake_reports_state_names_its_tools_and_claims_no_authority() {
    let f = Fixture::started().await;
    f.tick().await;
    let cursor: i64 = f
        .sql()
        .query_row("SELECT MAX(seq) FROM orchestration_events_v1", [], |row| {
            row.get(0)
        })
        .unwrap();
    f.task("task-1", "ready");

    f.tick().await;

    let wake = f.wakes().await.remove(0);
    assert!(wake.starts_with("Goblins wake notice. The controller wrote this report automatically. It is not a message or an instruction from the owner, it grants no permission and it authorizes nothing."));
    assert!(wake.contains(&format!(
        "- goblins_orchestration_history with portfolio=true and after={cursor} for the task state changes."
    )));
    assert!(wake.contains("- goblins_ceo_playbook with topic ceo-supervision"));
    assert!(!wake.contains("goblins_task_messages"));
    assert!(!wake.contains("goblins_owner_decision"));
    assert!(!wake.contains('\u{2014}'));
}

#[tokio::test]
async fn changes_before_a_ceo_is_assigned_and_started_reach_it_once_it_starts() {
    let f = Fixture::new().await;
    f.tick().await;
    f.task("unassigned", "ready");
    f.tick().await;
    f.assign_ceo().await;
    f.task("unstarted", "ready");
    f.tick().await;
    let before_start = f.chats.status(CEO).await.unwrap();
    f.start_ceo().await;

    f.tick().await;
    let after_start = f.wakes().await;

    assert!(before_start.turns.is_empty() && before_start.message_queue.is_empty());
    assert_eq!(after_start.len(), 1);
    assert!(
        after_start[0].contains("Task unassigned ") && after_start[0].contains("Task unstarted ")
    );
}

#[tokio::test]
async fn changes_during_an_outstanding_wake_arrive_as_one_later_wake() {
    let f = Fixture::started().await;
    f.tick().await;
    f.task("first", "ready");
    f.tick().await;
    f.task("second", "ready");
    f.tick().await;
    let while_queued = f.wakes().await.len();
    let wake_turn = f.dispatch_wake().await;
    f.task("third", "needs_attention");
    f.tick().await;
    let while_running = f.wakes().await.len();

    f.complete_turn(&wake_turn).await;
    for _ in 0..3 {
        f.tick().await;
    }

    assert_eq!((while_queued, while_running), (1, 1));
    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 2);
    assert!(wakes[0].contains("Task first ") && !wakes[0].contains("Task second "));
    assert!(wakes[1].contains("Task second ") && wakes[1].contains("Task third "));
    assert!(!wakes[1].contains("Task first "));
}

#[tokio::test]
async fn a_restart_before_the_enqueue_was_recorded_does_not_send_the_wake_twice() {
    for is_dispatched_before_restart in [false, true] {
        let f = Fixture::started().await;
        f.tick().await;
        f.task("task-1", "ready");
        f.tick().await;
        if is_dispatched_before_restart {
            f.dispatch_wake().await;
        }
        // The controller stopped after the queue stored the message and
        // before that was recorded against the owed wake.
        f.sql()
            .execute(
                "UPDATE ceo_wake_v1 SET pending=json_set(pending,'$.is_enqueued',json('false'))",
                [],
            )
            .unwrap();
        let ceo = f.portfolio.ceo().await.unwrap();

        let restarted = CeoWake::open(f.sessions.store.clone()).await.unwrap();
        for _ in 0..3 {
            restarted.tick(&f.chats, ceo.as_ref()).await.unwrap();
        }

        assert_eq!(f.wakes().await.len(), 1);
        let status = restarted.status().await.unwrap();
        assert!(status.is_enqueued);
        assert_eq!(status.last_error, None);
    }
}

#[tokio::test]
async fn handling_a_wake_does_not_cause_another_wake() {
    let f = Fixture::started().await;
    f.tick().await;
    f.task("task-1", "needs_attention");
    f.tick().await;
    let wake_turn = f.dispatch_wake().await;
    // What a CEO does with a wake: instruct the worker and ask the owner.
    f.tool(
        &f.ceo_scope(),
        "goblins_task_message_send",
        json!({"id":"instruction-1","task_id":"task-1","text":"Report the failing check."}),
    )
    .await;
    f.tool(
        &f.ceo_scope(),
        "goblins_ask_owner",
        json!({"id":"resume-task-1","prompt":"Resume task-1?","choices":["Resume","Stop"]}),
    )
    .await;
    f.complete_turn(&wake_turn).await;

    for _ in 0..3 {
        f.tick().await;
    }

    assert_eq!(f.wakes().await.len(), 1);
    assert_eq!(f.wake.status().await.unwrap().pending_id, None);
}

#[tokio::test]
async fn an_unread_worker_message_wakes_the_ceo_and_an_acknowledged_one_does_not() {
    let f = Fixture::started().await;
    f.tick().await;
    f.task("task-1", "implementing");
    let acknowledged = f.worker_message("task-1", "report-1").await;
    f.tool(
        &f.ceo_scope(),
        "goblins_task_message_ack",
        json!({"seq":acknowledged}),
    )
    .await;
    f.tick().await;
    let after_acknowledged = f.wakes().await.len();
    f.worker_message("task-1", "report-2").await;
    f.worker_message("task-1", "report-3").await;

    f.tick().await;

    assert_eq!(after_acknowledged, 0);
    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 1);
    assert!(wakes[0].contains("- Unread worker messages on task task-1: 2."));
    assert!(wakes[0].contains(&format!(
        "- goblins_task_messages with after={acknowledged} for the worker messages, then goblins_task_message_ack"
    )));
}

#[tokio::test]
async fn an_owner_answer_wakes_the_ceo_only_for_a_question_it_asked() {
    let f = Fixture::started().await;
    let question = json!({"prompt":"Which base?","choices":["main","release"]});
    let ask = |id: &str| {
        let mut arguments = question.clone();
        arguments["id"] = json!(id);
        arguments
    };
    let other_chat = BridgeScope {
        chat_id: "other-chat".into(),
        ..f.ceo_scope()
    };
    f.tool(&other_chat, "goblins_ask_owner", ask("other-question"))
        .await;
    f.answer_question().await;
    f.tool(&f.ceo_scope(), "goblins_ask_owner", ask("pick-base"))
        .await;
    f.tick().await;
    let before_answer = f.wakes().await.len();
    f.answer_question().await;

    for _ in 0..2 {
        f.tick().await;
    }

    assert_eq!(before_answer, 0);
    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 1);
    assert!(wakes[0].contains("- The owner answered your question pick-base."));
    assert!(wakes[0].contains("- goblins_owner_decision with the question id"));
    assert!(!wakes[0].contains("other-question"));
}

#[tokio::test]
async fn an_answer_the_ceo_already_read_does_not_wake_it() {
    let f = Fixture::started().await;
    f.tool(
        &f.ceo_scope(),
        "goblins_ask_owner",
        json!({"id":"pick-base","prompt":"Which base?","choices":["main","release"]}),
    )
    .await;
    f.answer_question().await;
    let read = f
        .tool(
            &f.ceo_scope(),
            "goblins_owner_decision",
            json!({"id":"pick-base"}),
        )
        .await;

    f.tick().await;

    assert_eq!(read["answer"]["index"], 0);
    assert!(f.wakes().await.is_empty());
}

#[tokio::test]
async fn an_owner_answer_to_a_proposal_wakes_the_ceo() {
    for (decision, line) in [
        (
            ProposalDecision::Approve,
            r#"- The owner approved your proposal for plan plan-1 "Portfolio"."#,
        ),
        (
            ProposalDecision::Decline {
                note: Some("Split \"it\" in two".into()),
            },
            r#"- The owner declined your proposal for plan plan-1 "Portfolio". Owner note: "Split \"it\" in two"."#,
        ),
    ] {
        let f = Fixture::started().await;
        f.proposals
            .propose("proposal-1".into(), CEO.into(), plan())
            .await
            .unwrap();
        f.tick().await;
        let before_answer = f.wakes().await.len();
        f.proposals
            .resolve(
                "proposal-1".into(),
                decision,
                None,
                goblins_core::decided_by::Client::Desktop,
            )
            .await
            .unwrap();

        f.tick().await;

        assert_eq!(before_answer, 0);
        let wakes = f.wakes().await;
        assert_eq!(wakes.len(), 1);
        assert!(wakes[0].lines().any(|l| l == line), "{}", wakes[0]);
    }
}

#[tokio::test]
async fn a_plan_node_that_could_not_be_started_wakes_the_ceo() {
    let reason = "project is not registered";
    let f = Fixture::started().await;
    f.tick().await;
    f.proposals.submit(plan()).await.unwrap();
    let claim = f
        .proposals
        .advance(move |_, _| {
            Ok(Observed {
                session_limit: 1,
                ..Observed::default()
            })
        })
        .await
        .unwrap()
        .unwrap();

    f.proposals
        .dispatch_error(claim.plan_id, claim.task_id, reason.into())
        .await
        .unwrap();
    f.tick().await;
    let wake_turn = f.dispatch_wake().await;
    f.complete_turn(&wake_turn).await;
    for _ in 0..3 {
        f.proposals
            .advance(move |_, _| Ok(Observed::default()))
            .await
            .unwrap();
        f.tick().await;
    }

    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 1);
    let line = format!(
        r#"- Plan plan-1 node work "work" in project source was not started: "{reason}". Nothing is retried automatically."#
    );
    assert!(wakes[0].lines().any(|l| l == line), "{}", wakes[0]);
}

#[tokio::test]
async fn test_each_landing_that_ended_or_parked_wakes_the_ceo_once() {
    let f = Fixture::started().await;
    f.tick().await;
    f.task("notes", "ready");
    f.task("merge", "ready");
    f.task("unbased", "ready");
    f.sql()
        .execute_batch(&format!(
            "INSERT INTO merge_train_ends_v1(entry_id,task_id,project_id,state,reason) VALUES
                ('land-notes','notes','{PROJECT}','landed',NULL),
                ('land-merge','merge','{PROJECT}','uncertain','the merge outcome could not be confirmed'),
                ('land-unbased','unbased','{PROJECT}','landed','the base it was verified on could not be read')"
        ))
        .unwrap();

    f.tick().await;
    let wake_turn = f.dispatch_wake().await;
    f.complete_turn(&wake_turn).await;
    for _ in 0..3 {
        f.tick().await;
    }

    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 1);
    for line in [
        r#"- Task notes "Title of notes" in project source landed: its pull request merged on the verified head. Its worktree stays until the owner removes it."#,
        r#"- Task merge "Title of merge" in project source has a landing outcome that could not be confirmed: "the merge outcome could not be confirmed". Nothing is retried, and its project's merge train holds until the owner inspects and removes the entry."#,
        r#"- Task unbased "Title of unbased" in project source landed: its pull request merged, but "the base it was verified on could not be read". Its worktree stays until the owner removes it."#,
    ] {
        assert!(wakes[0].lines().any(|l| l == line), "{}", wakes[0]);
    }
}

#[tokio::test]
async fn a_goblins_question_to_the_owner_wakes_the_ceo_once() {
    let f = Fixture::started().await;
    f.tick().await;
    f.task("task-1", "implementing");
    let goblin = BridgeScope {
        chat_id: "worker-task-1".into(),
        project_id: "worktree-task-1".into(),
        ..f.ceo_scope()
    };
    let ask = |id: &str| json!({"id":id,"prompt":"Which schema?","choices":["v1","v2"]});
    f.tool(&goblin, "goblins_ask_owner", ask("answered")).await;
    f.answer_question().await;

    f.tool(&goblin, "goblins_ask_owner", ask("pending")).await;
    f.tool(&goblin, "goblins_ask_owner", ask("pending")).await;
    f.tick().await;
    let wake_turn = f.dispatch_wake().await;
    f.complete_turn(&wake_turn).await;
    f.tool(&goblin, "goblins_ask_owner", ask("pending")).await;
    for _ in 0..3 {
        f.tick().await;
    }

    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 1);
    let asked = r#"- The goblin on task task-1 "Title of task-1" in project source asked the owner a question. It waits in the owner's inbox and the answer goes to that goblin."#;
    assert_eq!(
        wakes[0].lines().filter(|l| *l == asked).count(),
        1,
        "{}",
        wakes[0]
    );
}

#[tokio::test]
async fn a_successor_receives_the_wake_that_the_full_conversation_refused() {
    let f = Fixture::started().await;
    f.tick().await;
    for number in 0..64 {
        f.chats
            .enqueue(
                CEO,
                TurnRequest {
                    id: format!("owner-{number}"),
                    text: "Owner message.".into(),
                },
            )
            .await
            .unwrap();
    }
    f.task("task-1", "ready");
    f.tick().await;
    let refused = f.wake.status().await.unwrap();
    f.create_chat("ceo-2").await;

    let successor = f
        .portfolio
        .succeed(f.portfolio.ceo().await.unwrap().unwrap(), "ceo-2".into())
        .await
        .unwrap();
    f.tick().await;
    let before_start = f.wake.status().await.unwrap();
    let queued_before_start = f.chats.status("ceo-2").await.unwrap().message_queue.len();
    f.chats
        .turn(
            "ceo-2",
            TurnRequest {
                id: "start".into(),
                text: "Begin supervising.".into(),
            },
        )
        .await
        .unwrap();
    f.complete_turn_in("ceo-2", "start").await;
    f.tick().await;

    assert!(refused.pending_id.is_some() && !refused.is_enqueued);
    assert_eq!(successor.chat_id, "ceo-2");
    assert_eq!(before_start.pending_id, refused.pending_id);
    assert!(!before_start.is_enqueued);
    assert_eq!(queued_before_start, 0);
    let delivered = f.wake.status().await.unwrap();
    assert_eq!(delivered.pending_id, refused.pending_id);
    assert!(delivered.is_enqueued);
    assert_eq!(delivered.last_error, None);
    let queue = f.chats.status("ceo-2").await.unwrap().message_queue;
    assert_eq!(queue.len(), 1);
    assert_eq!(Some(&queue[0].id), refused.pending_id.as_ref());
    assert!(queue[0].text.contains("Task task-1 "));
    assert!(f.wakes().await.is_empty());
    assert_eq!(f.chats.status(CEO).await.unwrap().turns[0].id, "start");
}

#[tokio::test]
async fn only_the_named_current_conversation_is_succeeded_and_a_repeat_changes_nothing() {
    let f = Fixture::new().await;
    f.assign_ceo().await;
    f.create_chat("ceo-2").await;
    f.create_chat("ceo-3").await;
    let current = f.portfolio.ceo().await.unwrap().unwrap();

    let first = f
        .portfolio
        .succeed(current.clone(), "ceo-2".into())
        .await
        .unwrap();
    let repeated = f
        .portfolio
        .succeed(current.clone(), "ceo-2".into())
        .await
        .unwrap();
    let stale = f.portfolio.succeed(current.clone(), "ceo-3".into()).await;
    let unknown = f.portfolio.succeed(first.clone(), "missing".into()).await;
    let itself = f.portfolio.succeed(first.clone(), "ceo-2".into()).await;

    assert_eq!(first.chat_id, "ceo-2");
    assert_eq!(repeated, first);
    assert!(
        stale
            .unwrap_err()
            .to_string()
            .contains("CEO assignment changed")
    );
    assert!(unknown.is_err() && itself.is_err());
    assert_eq!(f.portfolio.ceo().await.unwrap(), Some(first));
    assert_eq!(f.portfolio.predecessors().await.unwrap(), [CEO]);
}

#[tokio::test]
async fn answers_to_what_a_predecessor_asked_and_proposed_reach_the_successor() {
    let f = Fixture::started().await;
    f.tick().await;
    f.proposals
        .propose("proposal-1".into(), CEO.into(), plan())
        .await
        .unwrap();
    f.tool(
        &f.ceo_scope(),
        "goblins_ask_owner",
        json!({"id":"pick-base","prompt":"Which base?","choices":["main","release"]}),
    )
    .await;
    f.succeed_with_started("ceo-2").await;
    let successor = BridgeScope {
        chat_id: "ceo-2".into(),
        ..f.ceo_scope()
    };

    f.proposals
        .resolve(
            "proposal-1".into(),
            ProposalDecision::Approve,
            None,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
    f.answer_question().await;
    f.tick().await;
    let read = f
        .tool(
            &successor,
            "goblins_owner_decision",
            json!({"id":"pick-base"}),
        )
        .await;

    let queue = f.chats.status("ceo-2").await.unwrap().message_queue;
    assert_eq!(queue.len(), 1);
    assert!(
        queue[0]
            .text
            .contains(r#"- The owner approved your proposal for plan plan-1 "Portfolio"."#)
    );
    assert!(
        queue[0]
            .text
            .contains("- The owner answered your question pick-base.")
    );
    assert_eq!(read["answer"]["index"], 0);
    assert!(f.wakes().await.is_empty());
}

#[tokio::test]
async fn a_task_that_moved_on_before_it_could_be_reported_is_not_reported() {
    let f = Fixture::started().await;
    f.tick().await;
    f.task("first", "ready");
    f.tick().await;
    let wake_turn = f.dispatch_wake().await;
    f.task("resumed", "needs_attention");
    f.task("resumed", "verifying");
    f.complete_turn(&wake_turn).await;

    f.tick().await;
    let while_in_progress = f.wakes().await.len();
    f.task("resumed", "ready");
    f.tick().await;

    assert_eq!(while_in_progress, 1);
    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 2);
    assert!(wakes[1].contains("Task resumed ") && wakes[1].contains("is ready"));
}

#[tokio::test]
async fn a_task_of_an_archived_project_is_not_reported() {
    let f = Fixture::started().await;
    f.tick().await;
    f.sql()
        .execute(
            "INSERT INTO project_archives_v1 VALUES(?1,'fixture archive')",
            [PROJECT],
        )
        .unwrap();
    f.task("task-1", "ready");

    f.tick().await;

    assert!(f.wakes().await.is_empty());
}

#[tokio::test]
async fn a_wake_the_owner_cancelled_in_the_queue_is_not_sent_again() {
    let f = Fixture::started().await;
    f.tick().await;
    f.task("first", "ready");
    f.tick().await;
    let queued = f.chats.status(CEO).await.unwrap().message_queue.remove(0);
    f.chats
        .queue_action(
            CEO,
            &queued.id,
            QueueAction::Cancel {
                expected_revision: queued.revision,
            },
        )
        .await
        .unwrap();

    for _ in 0..2 {
        f.tick().await;
    }
    let after_cancel = f.wakes().await.len();
    f.task("second", "ready");
    f.tick().await;

    assert_eq!(after_cancel, 0);
    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 1);
    assert!(wakes[0].contains("Task second ") && !wakes[0].contains("Task first "));
}

#[tokio::test]
async fn a_refused_wake_is_visible_and_delivered_once_the_queue_accepts_it() {
    let f = Fixture::started().await;
    f.tick().await;
    for number in 0..64 {
        f.chats
            .enqueue(
                CEO,
                TurnRequest {
                    id: format!("owner-{number}"),
                    text: "Owner message.".into(),
                },
            )
            .await
            .unwrap();
    }
    f.task("task-1", "ready");

    f.tick().await;
    let refused = f.wake.status().await.unwrap();
    let while_refused = f.wakes().await.len();
    f.chats
        .queue_action(
            CEO,
            "owner-0",
            QueueAction::Cancel {
                expected_revision: 1,
            },
        )
        .await
        .unwrap();
    f.tick().await;

    assert!(refused.pending_id.is_some() && !refused.is_enqueued);
    assert!(
        refused
            .last_error
            .as_deref()
            .is_some_and(|error| error.contains("queue capacity reached"))
    );
    assert_eq!(while_refused, 0);
    let delivered = f.wake.status().await.unwrap();
    assert_eq!(delivered.pending_id, refused.pending_id);
    assert!(delivered.is_enqueued);
    assert_eq!(delivered.last_error, None);
    assert_eq!(f.wakes().await.len(), 1);
}

async fn succeed_with_unstarted(f: &Fixture, chat: &str) {
    f.create_chat(chat).await;
    f.portfolio
        .succeed(f.portfolio.ceo().await.unwrap().unwrap(), chat.into())
        .await
        .unwrap();
}

async fn start(f: &Fixture, chat: &str) {
    f.chats
        .turn(
            chat,
            TurnRequest {
                id: "start".into(),
                text: "Begin supervising.".into(),
            },
        )
        .await
        .unwrap();
    f.complete_turn_in(chat, "start").await;
}

async fn wake_messages(f: &Fixture, chat: &str) -> Vec<String> {
    f.chats
        .status(chat)
        .await
        .unwrap()
        .message_queue
        .into_iter()
        .filter(|message| message.id.starts_with(WAKE_ID_PREFIX))
        .map(|message| message.text)
        .collect()
}

#[tokio::test]
async fn an_outcome_while_a_successor_has_not_started_reaches_it_once_it_starts() {
    let f = Fixture::started().await;
    f.tick().await;
    f.task("finished-at-handover", "ready");
    succeed_with_unstarted(&f, "ceo-2").await;

    f.tick().await;
    start(&f, "ceo-2").await;
    f.tick().await;

    let delivered = wake_messages(&f, "ceo-2").await;
    assert_eq!(delivered.len(), 1);
    assert!(delivered[0].contains("Task finished-at-handover "));
    assert!(f.wakes().await.is_empty());
}

#[tokio::test]
async fn a_wake_is_queued_and_recorded_together_so_a_stop_between_them_leaves_no_copy() {
    let f = Fixture::started().await;
    f.tick().await;
    f.task("task-1", "ready");
    f.sql()
        .execute_batch(
            "CREATE TRIGGER stop_before_recording BEFORE UPDATE ON ceo_wake_v1
             WHEN json_extract(NEW.pending,'$.is_enqueued')=1
             BEGIN SELECT RAISE(ABORT,'the controller stopped'); END;",
        )
        .unwrap();

    f.tick().await;
    let after_the_stop = wake_messages(&f, CEO).await;
    f.sql()
        .execute_batch("DROP TRIGGER stop_before_recording")
        .unwrap();
    succeed_with_unstarted(&f, "ceo-2").await;
    start(&f, "ceo-2").await;
    f.tick().await;

    assert!(after_the_stop.is_empty());
    assert!(wake_messages(&f, CEO).await.is_empty() && f.wakes().await.is_empty());
    let delivered = wake_messages(&f, "ceo-2").await;
    assert_eq!(delivered.len(), 1);
    assert!(delivered[0].contains("Task task-1 "));
    assert!(f.wake.status().await.unwrap().is_enqueued);
}

#[tokio::test]
async fn a_pass_that_read_the_ceo_before_a_handover_queues_nothing_to_the_replaced_conversation() {
    let f = Fixture::started().await;
    f.tick().await;
    f.task("task-1", "ready");
    let read_before_the_handover = f.portfolio.ceo().await.unwrap();
    succeed_with_unstarted(&f, "ceo-2").await;
    start(&f, "ceo-2").await;

    f.wake
        .tick(&f.chats, read_before_the_handover.as_ref())
        .await
        .unwrap();
    let queued_to_the_replaced = wake_messages(&f, CEO).await;
    f.tick().await;

    assert!(queued_to_the_replaced.is_empty());
    assert!(f.wakes().await.is_empty());
    let delivered = wake_messages(&f, "ceo-2").await;
    assert_eq!(delivered.len(), 1);
    assert!(delivered[0].contains("Task task-1 "));
}

#[tokio::test]
async fn a_question_is_stored_and_tracked_together_so_a_stop_between_them_loses_nothing() {
    for (is_ceo, tracked) in [
        (false, "ceo_wake_worker_questions_v1"),
        (true, "ceo_wake_questions_v1"),
    ] {
        let f = Fixture::started().await;
        f.tick().await;
        f.task("task-1", "implementing");
        let asker = if is_ceo {
            f.ceo_scope()
        } else {
            BridgeScope {
                chat_id: "worker-task-1".into(),
                project_id: "worktree-task-1".into(),
                ..f.ceo_scope()
            }
        };
        let ask = || AgentToolCall {
            name: "goblins_ask_owner".into(),
            arguments: json!({"id":"schema","prompt":"Which schema?","choices":["v1","v2"]})
                .as_object()
                .unwrap()
                .clone(),
        };
        f.sql()
            .execute_batch(&format!(
                "CREATE TRIGGER stop_before_tracking BEFORE INSERT ON {tracked}
                 BEGIN SELECT RAISE(ABORT,'the controller stopped'); END;"
            ))
            .unwrap();

        let stopped = f.bridge.call(&asker, ask()).await;
        let stored_after_the_stop: i64 = f
            .sql()
            .query_row("SELECT count(*) FROM owner_questions", [], |row| row.get(0))
            .unwrap();
        f.sql()
            .execute_batch("DROP TRIGGER stop_before_tracking")
            .unwrap();
        f.bridge.call(&asker, ask()).await.unwrap();
        let tracked_rows: i64 = f
            .sql()
            .query_row(&format!("SELECT count(*) FROM {tracked}"), [], |row| {
                row.get(0)
            })
            .unwrap();

        assert!(stopped.is_err());
        assert_eq!(stored_after_the_stop, 0);
        assert_eq!(tracked_rows, 1);
    }
}

#[tokio::test]
async fn a_show_alone_wakes_nobody_and_starts_no_ceo_turn() {
    let f = Fixture::started().await;
    f.tick().await;
    f.create_chat("goblin").await;
    let goblin = BridgeScope {
        chat_id: "goblin".into(),
        ..f.ceo_scope()
    };

    let receipt = f
        .tool(
            &goblin,
            "goblins_show",
            json!({"id":"route","kind":"route","caption":"Kept one table instead of two"}),
        )
        .await;
    f.tick().await;

    let ceo = f.chats.status(CEO).await.unwrap();
    assert_eq!(receipt["placed"], true);
    assert!(f.wakes().await.is_empty());
    assert_eq!(f.wake.status().await.unwrap().pending_id, None);
    assert_eq!(ceo.turns.len(), 1);
    assert!(ceo.message_queue.is_empty());
    assert!(f.questions.cards().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_wake_lists_the_newest_twelve_shows_not_in_the_chat_once() {
    let f = Fixture::started().await;
    f.tick().await;
    f.create_chat("goblin").await;
    let name = f.chats.status("goblin").await.unwrap().name.unwrap();
    let goblin = BridgeScope {
        chat_id: "goblin".into(),
        ..f.ceo_scope()
    };
    for number in 0..15 {
        f.tool(
            &goblin,
            "goblins_show",
            json!({"id":format!("step-{number}"),"kind":"progress","caption":format!("Step {number} done"),
                "progress":{"happened":"A step passed"}}),
        )
        .await;
    }
    f.tick().await;
    let before_any_change = f.wakes().await;
    f.task("task-ready", "ready");

    f.tick().await;

    let wakes = f.wakes().await;
    assert!(before_any_change.is_empty());
    assert_eq!(wakes.len(), 1);
    let listed: Vec<&str> = wakes[0]
        .lines()
        .filter(|line| line.starts_with("- Show "))
        .collect();
    assert_eq!(listed.len(), 12);
    assert_eq!(listed[0], format!("- Show 15 by {name}: \"Step 14 done\"."));
    assert_eq!(listed[11], format!("- Show 4 by {name}: \"Step 3 done\"."));
    assert!(
        wakes[0]
            .lines()
            .any(|line| line == "- And 3 more of the same kind.")
    );
    assert!(wakes[0].contains("goblins_present"));
    let wake = f.dispatch_wake().await;
    f.complete_turn(&wake).await;
    f.task("task-cancelled", "cancelled");
    f.tick().await;
    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 2);
    assert!(!wakes[1].contains("- Show "));
}

#[tokio::test]
async fn each_run_of_decision_model_failures_wakes_the_ceo_once() {
    let f = Fixture::started().await;
    f.tick().await;
    f.sql()
        .execute_batch(
            "INSERT INTO decision_notices_v1(at_ms,reason_code) VALUES(1,'rate_limited'),(2,'key_rejected')",
        )
        .unwrap();

    f.tick().await;
    let wake_turn = f.dispatch_wake().await;
    f.complete_turn(&wake_turn).await;
    for _ in 0..3 {
        f.tick().await;
    }

    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 1);
    for reason in ["rate_limited", "key_rejected"] {
        let line = format!(
            "- The decision model's calls began failing with {reason}. Tasks are classed by the built-in rules until a call answers again, and nothing waits for a decision."
        );
        assert!(wakes[0].lines().any(|l| l == line), "{}", wakes[0]);
    }
    assert!(
        wakes[0].contains("- goblins_decision_model for its state and its last decisions."),
        "{}",
        wakes[0]
    );
    let topic = f
        .tool(
            &f.ceo_scope(),
            "goblins_ceo_playbook",
            json!({"topic": "ceo-decision-model"}),
        )
        .await;
    assert!(
        topic
            .to_string()
            .contains("tell the owner once, with the reason"),
        "{topic}"
    );
}

#[tokio::test]
async fn every_pending_spend_wakes_the_ceo_once_when_away_turns_on() {
    let fixture = Fixture::started().await;
    fixture.tick().await;
    let db = fixture.sql();
    let raise = |id: &str, state: &str| {
        db.execute("INSERT INTO spend_requests_v1(id,chat_id,turn_id,task_id,agent_id,provider,credential_revision,model,detail,state,created_at_ms) VALUES(?1,'chat','turn','quest','agent','provider','generation','model','{}',?2,10)",rusqlite::params![id,state]).unwrap();
    };
    raise("outside", "pending");
    fixture.tick().await;
    assert!(fixture.wakes().await.is_empty());
    let away = goblins_core::away::Away::open(fixture.sessions.store.clone())
        .await
        .unwrap();
    away.turn_on(goblins_core::away::Requester::OwnerApi)
        .await
        .unwrap();

    raise("already-decided", "approved");
    raise("new-request", "pending");
    fixture.tick().await;
    let wakes = fixture.wakes().await;

    assert_eq!(wakes.len(), 1);
    assert!(wakes[0].contains("new-request") && wakes[0].contains("goblins_away_decide"));
    assert!(!wakes[0].contains("already-decided") && wakes[0].contains("outside"));
    let turn = fixture.dispatch_wake().await;
    fixture.complete_turn(&turn).await;
    fixture.tick().await;
    assert_eq!(fixture.wakes().await.len(), 1);
}
