#![cfg(unix)]

use goblins_core::{
    away::{Act, Away, Requester, Switch},
    bridge::BridgeService,
    ceo_wake::{CeoWake, WAKE_ID_PREFIX},
    controller::write_json,
    gates::GateService,
    harness::{ChatCreateRequest, ChatService, HarnessKind, QueueAction, TurnRequest, TurnState},
    integrations::IntegrationService,
    mcp::McpService,
    orchestration::Orchestration,
    portfolio::{CeoBinding, Portfolio},
    portfolio_queue::PortfolioQueue,
    projects::{ProjectService, RegisterProject},
    questions::QuestionInbox,
    resources::{ResourcePolicy, ResourceRequest},
    scheduled_asks::{RunState, Schedule, ScheduleSpec, ScheduledAsks, Timing},
    session::SessionService,
    state::{Clock, StateStore},
    tasks::TaskService,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicI64, Ordering},
    },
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
 if m=='hello': result={'generation':1,'version':'0.1.23','core':{'id':'schedule-core','name':'fixture'},'framed':False,'methods':methods,'features':[]}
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
const START_MS: i64 = 1_800_000_000_000;
const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const ASK: &str = "Audit the dependencies and report what changed.";
const OWNER: Requester = Requester::OwnerApi;

struct TestClock(AtomicI64);

impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct Fixture {
    root: TempDir,
    database: PathBuf,
    clock: Arc<TestClock>,
    sessions: Arc<SessionService>,
    chats: Arc<ChatService>,
    portfolio: Portfolio,
    proposals: PortfolioQueue,
    questions: QuestionInbox,
    away: Away,
    wake: CeoWake,
    asks: ScheduledAsks,
    _bridge: Arc<BridgeService>,
    _tasks: Arc<TaskService>,
}

impl Fixture {
    async fn new() -> Self {
        let executable = peer();
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join(PROJECT);
        fs::create_dir(&source).unwrap();
        let state_dir = root.path().join("state");
        let clock = Arc::new(TestClock(AtomicI64::new(START_MS)));
        let sessions = SessionService::open_with_clock(
            &state_dir,
            &executable,
            "schedule-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(32 * 1024 * 1024),
                cpu_slot_budget: Some(2),
                max_concurrent_jobs: 2,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
            clock.clone(),
        )
        .await
        .unwrap();
        let store = sessions.store.clone();
        let projects = ProjectService::open(store.clone(), state_dir.clone())
            .await
            .unwrap();
        projects
            .register(RegisterProject {
                id: PROJECT.into(),
                name: "Source".into(),
                cwd: source.clone(),
            })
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
            projects,
            bridge.clone(),
        )
        .await
        .unwrap();
        let portfolio = Portfolio::open(store.clone()).await.unwrap();
        let proposals = PortfolioQueue::open(store.clone()).await.unwrap();
        let questions = QuestionInbox::open(store.clone()).await.unwrap();
        Orchestration::open(store.clone()).await.unwrap();
        let away = Away::open(store.clone()).await.unwrap();
        let wake = CeoWake::open(store.clone()).await.unwrap();
        let asks = ScheduledAsks::open(store).await.unwrap();
        let fixture = Self {
            root,
            database: state_dir.join("state.sqlite3"),
            clock,
            sessions,
            chats,
            portfolio,
            proposals,
            questions,
            away,
            wake,
            asks,
            _bridge: bridge,
            _tasks: tasks,
        };
        fixture.create_chat(CEO).await;
        fixture
    }

    async fn started() -> Self {
        let fixture = Self::new().await;
        fixture.assign_and_start_ceo().await;
        fixture.pass().await;
        fixture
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

    async fn assign_and_start_ceo(&self) {
        self.portfolio
            .bind(CeoBinding {
                project_id: PROJECT.into(),
                chat_id: CEO.into(),
            })
            .await
            .unwrap();
        self.owner_says("start", "Begin supervising.").await;
    }

    async fn owner_says(&self, turn_id: &str, text: &str) {
        self.chats
            .turn(
                CEO,
                TurnRequest {
                    id: turn_id.into(),
                    text: text.into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            self.end_turn(turn_id, Some("completed")).await,
            TurnState::Completed
        );
    }

    async fn restart_the_scheduler(&mut self) {
        let store = StateStore::open_with_clock(&self.database, self.clock.clone()).unwrap();
        self.wake = CeoWake::open(store.clone()).await.unwrap();
        self.asks = ScheduledAsks::open(store).await.unwrap();
    }

    fn at(&self, after_start_ms: i64) {
        self.clock
            .0
            .store(START_MS + after_start_ms, Ordering::SeqCst);
    }

    fn sql(&self) -> Connection {
        Connection::open(&self.database).unwrap()
    }

    fn runs(&self) -> Vec<(String, i64, String)> {
        self.sql()
            .prepare("SELECT schedule_id,due_at_ms,state FROM scheduled_ask_runs_v1 ORDER BY seq")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    async fn end_turn(&self, turn_id: &str, receipt: Option<&str>) -> TurnState {
        self.chats.tick().await.unwrap();
        self.sessions.tick().await.unwrap();
        let chat = self.chats.status(CEO).await.unwrap();
        let turn = chat.turns.iter().find(|turn| turn.id == turn_id).unwrap();
        let address = self
            .sessions
            .status(&turn.session_id)
            .await
            .unwrap()
            .address
            .unwrap();
        if let Some(state) = receipt {
            let stored: String = self
                .sql()
                .query_row(
                    "SELECT stored FROM harness_turns WHERE chat_id=?1 AND id=?2",
                    params![CEO, turn_id],
                    |row| row.get(0),
                )
                .unwrap();
            let stored: Value = serde_json::from_str(&stored).unwrap();
            let is_completed = state == "completed";
            write_json(
                &PathBuf::from(stored["directory"].as_str().unwrap()).join("result.json"),
                &json!({"version":1,"turn_id":turn_id,"state":state,"provider_session_id":"provider-ceo",
                    "exit_code":if is_completed { 0 } else { 1 },
                    "error":if is_completed { Value::Null } else { json!("the agent stopped") }}),
            )
            .unwrap();
        }
        let path = self.root.path().join("terminals.json");
        let mut terminals: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        terminals[&address]["state"] = json!("finished");
        terminals[&address]["exit_code"] = json!(0);
        terminals[&address]["pid"] = Value::Null;
        terminals[&address]["reason"] = json!("exit");
        fs::write(path, terminals.to_string()).unwrap();
        self.sessions.tick().await.unwrap();
        self.chats.tick().await.unwrap();
        let chat = self.chats.status(CEO).await.unwrap();
        chat.turns
            .iter()
            .find(|turn| turn.id == turn_id)
            .unwrap()
            .state
    }

    async fn pass(&self) {
        self.asks.tick().await.unwrap();
        let ceo = self.portfolio.ceo().await.unwrap();
        self.wake.tick(&self.chats, ceo.as_ref()).await.unwrap();
    }

    async fn passes(&self, count: usize) {
        for _ in 0..count {
            self.pass().await;
        }
    }

    async fn wakes(&self) -> Vec<(String, String)> {
        let chat = self.chats.status(CEO).await.unwrap();
        let turns = chat.turns.into_iter().map(|turn| (turn.id, turn.text));
        let queued = chat.message_queue.into_iter().map(|m| (m.id, m.text));
        turns
            .chain(queued)
            .filter(|(id, _)| id.starts_with(WAKE_ID_PREFIX))
            .collect()
    }

    async fn messages_that_are_not_wakes(&self) -> Vec<String> {
        let chat = self.chats.status(CEO).await.unwrap();
        let turns = chat.turns.into_iter().map(|turn| turn.id);
        let queued = chat.message_queue.into_iter().map(|m| m.id);
        turns
            .chain(queued)
            .filter(|id| !id.starts_with(WAKE_ID_PREFIX))
            .collect()
    }

    async fn dispatch_wake(&self) -> String {
        self.chats.tick().await.unwrap();
        let chat = self.chats.status(CEO).await.unwrap();
        assert!(chat.message_queue.is_empty());
        chat.turns.last().unwrap().id.clone()
    }

    async fn ceo_takes_the_wake(&self) {
        let wake = self.dispatch_wake().await;
        assert_eq!(
            self.end_turn(&wake, Some("completed")).await,
            TurnState::Completed
        );
    }

    async fn schedule(&self, id: &str) -> Schedule {
        self.asks
            .list()
            .await
            .unwrap()
            .into_iter()
            .find(|schedule| schedule.id == id)
            .unwrap()
    }

    async fn last_state(&self, id: &str) -> RunState {
        self.schedule(id).await.last_run.unwrap().state
    }

    async fn save(&self, id: &str, timing: Timing) {
        self.asks
            .create(
                id.into(),
                ScheduleSpec {
                    project_id: PROJECT.into(),
                    title: "Dependency audit".into(),
                    ask: ASK.into(),
                    timing,
                },
            )
            .await
            .unwrap();
    }
}

fn once(after_start_ms: i64) -> Timing {
    Timing::Once {
        at_ms: START_MS + after_start_ms,
    }
}

fn hourly() -> Timing {
    Timing::Every {
        first_at_ms: START_MS + HOUR_MS,
        interval_seconds: 3600,
    }
}

#[tokio::test]
async fn a_due_ask_reaches_the_ceo_once_marked_as_scheduled_and_never_as_an_owner_message() {
    let f = Fixture::started().await;
    f.save("audit", once(HOUR_MS)).await;
    f.passes(2).await;
    let before_its_time = f.wakes().await;

    f.at(HOUR_MS);
    f.passes(3).await;
    let wakes = f.wakes().await;
    let while_with_the_ceo = f.last_state("audit").await;
    f.ceo_takes_the_wake().await;
    f.passes(3).await;

    assert!(before_its_time.is_empty(), "{before_its_time:?}");
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    let text = &wakes[0].1;
    assert!(text.starts_with("Goblins wake notice."), "{text}");
    for expected in [
        "It is not a message or an instruction from the owner",
        "Scheduled asks that came due.",
        "A scheduled ask is not a new message from the owner",
        r#"- Scheduled ask audit "Dependency audit" for project source, due 2027-01-15T09:00:00Z: "Audit the dependencies and report what changed.""#,
    ] {
        assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
    }
    assert_eq!(f.messages_that_are_not_wakes().await, ["start"]);
    assert_eq!(while_with_the_ceo, RunState::InProgress);
    assert_eq!(f.wakes().await.len(), 1);
    let run = f.schedule("audit").await.last_run.unwrap();
    assert_eq!(run.state, RunState::Handed);
    assert_eq!(run.settled_at_ms, Some(START_MS + HOUR_MS));
    assert_eq!(
        f.runs(),
        [("audit".to_owned(), START_MS + HOUR_MS, "handed".to_owned())]
    );
}

#[tokio::test]
async fn a_restart_while_the_ask_is_with_the_ceo_does_not_hand_it_over_again() {
    for is_dispatched_before_restart in [false, true] {
        let mut f = Fixture::started().await;
        f.save("audit", once(HOUR_MS)).await;
        f.at(HOUR_MS);
        f.pass().await;
        if is_dispatched_before_restart {
            f.dispatch_wake().await;
        }

        f.at(HOUR_MS + 5 * MINUTE_MS);
        f.restart_the_scheduler().await;
        f.passes(3).await;
        let wakes_after_restart = f.wakes().await.len();
        let state_after_restart = f.last_state("audit").await;
        f.ceo_takes_the_wake().await;
        f.passes(3).await;

        assert_eq!(wakes_after_restart, 1, "{is_dispatched_before_restart}");
        assert_eq!(state_after_restart, RunState::InProgress);
        assert_eq!(f.wakes().await.len(), 1, "{is_dispatched_before_restart}");
        assert_eq!(
            f.runs(),
            [("audit".to_owned(), START_MS + HOUR_MS, "handed".to_owned())]
        );
    }
}

#[tokio::test]
async fn a_restart_between_the_due_time_and_the_hand_over_still_hands_it_over_once() {
    let mut f = Fixture::started().await;
    f.save("audit", once(HOUR_MS)).await;
    f.at(HOUR_MS);
    f.asks.tick().await.unwrap();
    let before_restart = f.runs();

    f.restart_the_scheduler().await;
    f.passes(3).await;

    assert_eq!(
        before_restart,
        [("audit".to_owned(), START_MS + HOUR_MS, "waiting".to_owned())]
    );
    assert_eq!(f.wakes().await.len(), 1);
    assert_eq!(
        f.runs(),
        [(
            "audit".to_owned(),
            START_MS + HOUR_MS,
            "in_progress".to_owned()
        )]
    );
}

#[tokio::test]
async fn a_recurrence_hands_over_each_due_time_once_and_one_run_for_those_it_fell_behind() {
    let f = Fixture::started().await;
    f.save("audit", hourly()).await;
    f.at(HOUR_MS);
    f.passes(2).await;
    f.at(2 * HOUR_MS);
    f.passes(2).await;
    f.at(3 * HOUR_MS + MINUTE_MS);
    f.passes(2).await;
    let while_the_first_is_with_the_ceo = f.runs();

    f.ceo_takes_the_wake().await;
    f.passes(3).await;
    let wakes = f.wakes().await;
    f.ceo_takes_the_wake().await;
    f.passes(3).await;
    f.at(4 * HOUR_MS);
    f.passes(3).await;

    assert_eq!(
        while_the_first_is_with_the_ceo,
        [(
            "audit".to_owned(),
            START_MS + HOUR_MS,
            "in_progress".to_owned()
        )]
    );
    assert_eq!(wakes.len(), 2, "{wakes:?}");
    assert!(
        wakes[1].1.contains(
            r#"- Scheduled ask audit "Dependency audit" for project source, due 2027-01-15T11:00:00Z: "Audit the dependencies and report what changed." It is also the one run for 1 earlier due time that passed without a run of its own: 2027-01-15T10:00:00Z."#
        ),
        "{}",
        wakes[1].1
    );
    assert_eq!(
        f.runs(),
        [
            ("audit".to_owned(), START_MS + HOUR_MS, "handed".to_owned()),
            (
                "audit".to_owned(),
                START_MS + 3 * HOUR_MS,
                "handed".to_owned()
            ),
            (
                "audit".to_owned(),
                START_MS + 4 * HOUR_MS,
                "in_progress".to_owned()
            ),
        ]
    );
    assert_eq!(f.wakes().await.len(), 3);
}

#[tokio::test]
async fn an_uncertain_hand_over_is_shown_as_uncertain_and_is_never_repeated() {
    let f = Fixture::started().await;
    f.save("audit", hourly()).await;
    f.at(HOUR_MS);
    f.pass().await;
    let wake = f.dispatch_wake().await;

    let turn = f.end_turn(&wake, None).await;
    f.passes(3).await;
    let shown = f.last_state("audit").await;
    f.at(2 * HOUR_MS);
    f.passes(3).await;
    f.at(3 * HOUR_MS);
    f.passes(3).await;

    assert_eq!(turn, TurnState::Uncertain);
    assert_eq!(shown, RunState::Uncertain);
    assert_eq!(f.last_state("audit").await, RunState::Uncertain);
    assert_eq!(f.wakes().await.len(), 1);
    assert_eq!(f.runs().len(), 1, "{:?}", f.runs());
    assert_eq!(f.messages_that_are_not_wakes().await, ["start"]);
}

#[tokio::test]
async fn a_failed_hand_over_is_recorded_as_failed_and_is_not_repeated() {
    let f = Fixture::started().await;
    f.save("audit", once(HOUR_MS)).await;
    f.at(HOUR_MS);
    f.pass().await;
    let wake = f.dispatch_wake().await;

    let turn = f.end_turn(&wake, Some("failed")).await;
    f.passes(3).await;
    f.at(5 * HOUR_MS);
    f.passes(3).await;

    assert_eq!(turn, TurnState::Failed);
    assert_eq!(f.last_state("audit").await, RunState::Failed);
    assert_eq!(f.wakes().await.len(), 1);
    assert_eq!(f.runs().len(), 1);
}

#[tokio::test]
async fn a_hand_over_the_owner_cancels_in_the_queue_is_recorded_as_cancelled_and_not_repeated() {
    let f = Fixture::started().await;
    f.save("audit", once(HOUR_MS)).await;
    f.at(HOUR_MS);
    f.pass().await;
    let queued = f.chats.status(CEO).await.unwrap().message_queue;

    f.chats
        .queue_action(
            CEO,
            &queued[0].id,
            QueueAction::Cancel {
                expected_revision: queued[0].revision,
            },
        )
        .await
        .unwrap();
    f.passes(3).await;
    f.chats.tick().await.unwrap();

    assert_eq!(f.last_state("audit").await, RunState::Cancelled);
    assert_eq!(f.runs().len(), 1);
    let chat = f.chats.status(CEO).await.unwrap();
    assert_eq!(
        chat.turns
            .iter()
            .map(|turn| turn.id.as_str())
            .collect::<Vec<_>>(),
        ["start"]
    );
}

#[tokio::test]
async fn an_ask_waits_for_a_started_ceo_and_is_handed_over_once_there_is_one() {
    let f = Fixture::new().await;
    f.save("audit", once(HOUR_MS)).await;
    f.at(HOUR_MS);
    f.passes(3).await;
    let without_a_ceo = (f.last_state("audit").await, f.wakes().await.len());

    f.at(2 * HOUR_MS);
    f.assign_and_start_ceo().await;
    f.passes(3).await;

    assert_eq!(without_a_ceo, (RunState::Waiting, 0));
    assert_eq!(f.wakes().await.len(), 1);
    assert_eq!(f.last_state("audit").await, RunState::InProgress);
    assert_eq!(f.runs().len(), 1);
}

#[tokio::test]
async fn an_ask_withdrawn_by_a_pause_never_reaches_the_ceo() {
    let f = Fixture::new().await;
    f.save("audit", once(HOUR_MS)).await;
    f.at(HOUR_MS);
    f.pass().await;

    f.asks.pause("audit").await.unwrap();
    f.assign_and_start_ceo().await;
    f.passes(3).await;

    assert!(f.wakes().await.is_empty());
    assert_eq!(f.last_state("audit").await, RunState::Withdrawn);
}

#[tokio::test]
async fn deleting_a_schedule_says_when_its_ask_is_already_with_the_ceo() {
    let f = Fixture::started().await;
    f.save("audit", hourly()).await;
    f.at(HOUR_MS);
    f.pass().await;

    let deleted = f.asks.delete("audit").await.unwrap();
    f.ceo_takes_the_wake().await;
    f.at(3 * HOUR_MS);
    f.passes(3).await;

    assert!(deleted.is_run_in_progress);
    assert!(f.asks.list().await.unwrap().is_empty());
    assert!(f.runs().is_empty());
    assert_eq!(f.wakes().await.len(), 1);
}

#[tokio::test]
async fn more_due_asks_than_one_wake_carries_arrive_over_two_wakes_each_once() {
    let f = Fixture::started().await;
    for number in 0..10 {
        f.save(&format!("ask-{number}"), once(HOUR_MS)).await;
    }
    f.at(HOUR_MS);

    f.passes(2).await;
    let first = f.wakes().await;
    f.ceo_takes_the_wake().await;
    f.passes(2).await;
    let both = f.wakes().await;
    f.ceo_takes_the_wake().await;
    f.passes(3).await;

    assert_eq!(first.len(), 1);
    assert_eq!(both.len(), 2);
    let carried = |text: &str| -> Vec<String> {
        (0..10)
            .map(|number| format!("ask-{number}"))
            .filter(|id| text.contains(&format!("- Scheduled ask {id} ")))
            .collect()
    };
    let (in_first, in_second) = (carried(&both[0].1), carried(&both[1].1));
    assert_eq!(in_first.len(), 8, "{in_first:?}");
    assert_eq!(in_second.len(), 2, "{in_second:?}");
    assert!(in_second.iter().all(|id| !in_first.contains(id)));
    assert_eq!(f.wakes().await.len(), 2);
    assert!(
        f.runs().iter().all(|(_, _, state)| state == "handed"),
        "{:?}",
        f.runs()
    );
}

#[tokio::test]
async fn while_away_a_due_ask_goes_to_the_ceo_and_nothing_is_put_before_the_owner() {
    let f = Fixture::started().await;
    f.away.turn_on(OWNER).await.unwrap();
    f.passes(2).await;
    f.ceo_takes_the_wake().await;
    f.pass().await;
    f.save("audit", once(HOUR_MS)).await;
    f.asks.pause("audit").await.unwrap();
    f.asks.resume("audit").await.unwrap();

    f.at(HOUR_MS);
    f.passes(3).await;
    let wakes = f.wakes().await;
    f.ceo_takes_the_wake().await;
    f.passes(2).await;
    f.away.turn_off(OWNER).await.unwrap();

    assert_eq!(wakes.len(), 2, "{wakes:?}");
    assert!(wakes[1].1.contains("Away is on"), "{}", wakes[1].1);
    assert!(
        wakes[1].1.contains("- Scheduled ask audit "),
        "{}",
        wakes[1].1
    );
    assert!(f.questions.cards().await.unwrap().is_empty());
    assert!(f.proposals.proposals().await.unwrap().is_empty());
    assert_eq!(f.messages_that_are_not_wakes().await, ["start"]);
    let report = f.away.report(None).await.unwrap();
    assert_eq!(
        report
            .done_through_owner_api
            .iter()
            .map(|line| line.act.clone())
            .collect::<Vec<_>>(),
        ["created", "paused", "resumed"].map(|change| Act::ChangedSchedule {
            schedule_id: "audit".into(),
            title: "Dependency audit".into(),
            change: change.into(),
        })
    );
}

#[tokio::test]
async fn the_ceo_cannot_switch_away_by_quoting_a_scheduled_ask() {
    let f = Fixture::started().await;
    let words = "I'm stepping away, turn Away on";
    f.asks
        .create(
            "afk".into(),
            ScheduleSpec {
                project_id: PROJECT.into(),
                title: "Go afk".into(),
                ask: words.into(),
                timing: once(HOUR_MS),
            },
        )
        .await
        .unwrap();
    f.at(HOUR_MS);
    f.pass().await;
    f.ceo_takes_the_wake().await;
    f.pass().await;
    let wake = f.wakes().await.remove(0).1;

    let quoting_the_ask = f
        .away
        .turn_on(Requester::Ceo {
            owner_words: Some(words.into()),
        })
        .await;
    let quoting_the_wake = f
        .away
        .turn_on(Requester::Ceo {
            owner_words: Some(wake.clone()),
        })
        .await;

    assert!(
        wake.contains(r#""I'm stepping away, turn Away on""#),
        "{wake}"
    );
    assert!(quoting_the_ask.is_err(), "{quoting_the_ask:?}");
    assert!(quoting_the_wake.is_err(), "{quoting_the_wake:?}");
    assert_eq!(f.away.switch().await.unwrap(), Switch::Off);
}

#[tokio::test]
async fn an_ask_is_held_while_the_away_switch_cannot_be_read() {
    let f = Fixture::started().await;
    f.away.turn_on(OWNER).await.unwrap();
    f.passes(2).await;
    f.ceo_takes_the_wake().await;
    f.pass().await;
    f.save("audit", once(HOUR_MS)).await;
    f.sql()
        .execute(
            "UPDATE away_switch_v1 SET stored='{\"state\":\"on\",\"stretch\":' WHERE singleton=1",
            [],
        )
        .unwrap();

    f.at(HOUR_MS);
    f.passes(3).await;
    let while_unreadable = (f.last_state("audit").await, f.wakes().await.len());
    f.away.turn_off(OWNER).await.unwrap();
    f.passes(3).await;

    assert_eq!(while_unreadable, (RunState::Waiting, 1));
    let wakes = f.wakes().await;
    assert_eq!(wakes.len(), 2, "{wakes:?}");
    assert!(
        wakes[1].1.contains("- Scheduled ask audit "),
        "{}",
        wakes[1].1
    );
    assert_eq!(f.last_state("audit").await, RunState::InProgress);
}
