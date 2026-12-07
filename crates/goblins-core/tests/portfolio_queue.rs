use goblins_core::{
    portfolio_queue::{NodeSpec, Phase, PlanSpec, PortfolioQueue, Repeat},
    state::{Clock, StateStore},
    tasks::TaskState,
};
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
};

struct TestClock(AtomicI64);
impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}
fn node(id: &str, project: &str, priority: i32, depends_on: &[&str]) -> NodeSpec {
    NodeSpec {
        id: id.into(),
        priority,
        depends_on: depends_on.iter().map(|id| (*id).into()).collect(),
        task: json!({"project_id":project,"title":id,"instruction":"test","worker":{},"reviewer":{},"gate":{"argv":["true"]}}),
    }
}
fn spec() -> PlanSpec {
    PlanSpec {
        id: "three-projects".into(),
        title: "Portfolio".into(),
        max_active: 1,
        not_before_ms: None,
        deadline_ms: None,
        repeat: None,
        nodes: vec![
            node("first", "alpha", 100, &[]),
            node("second", "beta", 50, &[]),
            node("dependent", "gamma", 500, &["first"]),
        ],
    }
}

#[tokio::test]
async fn three_projects_release_idle_capacity_and_unlock_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    let plan = queue.submit(spec()).await.unwrap();
    let duplicate = queue.submit(spec()).await.unwrap();
    assert_eq!(
        plan.runs[0].nodes[0].task_id,
        duplicate.runs[0].nodes[0].task_id
    );
    let mut changed = spec();
    changed.max_active = 2;
    assert!(queue.submit(changed).await.is_err());
    let first = queue.advance(BTreeMap::new()).await.unwrap().unwrap();
    assert_eq!(first.task["project_id"], "alpha");
    let mut tasks = BTreeMap::from([(first.task_id.clone(), TaskState::Planning)]);
    assert!(queue.advance(tasks.clone()).await.unwrap().is_none());
    tasks.insert(first.task_id.clone(), TaskState::NeedsAttention);
    let second = queue.advance(tasks.clone()).await.unwrap().unwrap();
    assert_eq!(second.task["project_id"], "beta");
    tasks.insert(second.task_id.clone(), TaskState::Ready);
    assert!(queue.advance(tasks.clone()).await.unwrap().is_none());
    tasks.insert(first.task_id.clone(), TaskState::Ready);
    let dependent = queue.advance(tasks.clone()).await.unwrap().unwrap();
    assert_eq!(dependent.task["project_id"], "gamma");
    tasks.insert(dependent.task_id, TaskState::Ready);
    assert!(queue.advance(tasks).await.unwrap().is_none());
    assert!(
        queue.list().await.unwrap()[0].runs[0]
            .completed_at_ms
            .is_some()
    );
}

#[tokio::test]
async fn lost_claim_is_never_redispatched_and_late_task_is_reconciled() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db");
    let queue = PortfolioQueue::open(StateStore::open(&db).unwrap())
        .await
        .unwrap();
    let mut plan = spec();
    plan.nodes.truncate(1);
    queue.submit(plan).await.unwrap();
    let claim = queue.advance(BTreeMap::new()).await.unwrap().unwrap();
    drop(queue);
    let queue = PortfolioQueue::open(StateStore::open(&db).unwrap())
        .await
        .unwrap();
    assert!(queue.advance(BTreeMap::new()).await.unwrap().is_none());
    let plans = queue.list().await.unwrap();
    assert_eq!(plans[0].runs[0].nodes[0].phase, Phase::Uncertain);
    assert!(
        queue
            .advance(BTreeMap::from([(claim.task_id, TaskState::Ready)]))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        queue.list().await.unwrap()[0].runs[0].nodes[0].phase,
        Phase::Linked
    );
}

#[tokio::test]
async fn recurring_graph_waits_for_completion_and_never_catches_up() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock(AtomicI64::new(1_000)));
    let queue = PortfolioQueue::open(
        StateStore::open_with_clock(dir.path().join("db"), clock.clone()).unwrap(),
    )
    .await
    .unwrap();
    let mut plan = spec();
    plan.nodes.truncate(1);
    plan.not_before_ms = Some(2_000);
    plan.repeat = Some(Repeat {
        runs: 2,
        interval_seconds: 60,
    });
    queue.submit(plan).await.unwrap();
    assert!(queue.advance(BTreeMap::new()).await.unwrap().is_none());
    clock.0.store(10_000, Ordering::SeqCst);
    let first = queue.advance(BTreeMap::new()).await.unwrap().unwrap();
    let mut tasks = BTreeMap::from([(first.task_id.clone(), TaskState::Ready)]);
    assert!(queue.advance(tasks.clone()).await.unwrap().is_none());
    assert_eq!(queue.list().await.unwrap()[0].runs[1].due_at_ms, 70_000);
    clock.0.store(69_999, Ordering::SeqCst);
    assert!(queue.advance(tasks.clone()).await.unwrap().is_none());
    clock.0.store(100_000, Ordering::SeqCst);
    let next = queue.advance(tasks.clone()).await.unwrap().unwrap();
    assert_ne!(next.task_id, first.task_id);
    tasks.insert(next.task_id, TaskState::Ready);
    assert!(queue.advance(tasks).await.unwrap().is_none());
    assert_eq!(queue.list().await.unwrap()[0].runs.len(), 2);
}

#[tokio::test]
async fn rejects_cycles_and_stops_future_tasks_at_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock(AtomicI64::new(1_000)));
    let queue = PortfolioQueue::open(
        StateStore::open_with_clock(dir.path().join("db"), clock.clone()).unwrap(),
    )
    .await
    .unwrap();
    let mut cyclic = spec();
    cyclic.nodes[0].depends_on = vec!["dependent".into()];
    assert!(queue.submit(cyclic).await.is_err());
    let mut plan = spec();
    plan.deadline_ms = Some(2_000);
    queue.submit(plan).await.unwrap();
    let first = queue.advance(BTreeMap::new()).await.unwrap().unwrap();
    clock.0.store(2_000, Ordering::SeqCst);
    assert!(
        queue
            .advance(BTreeMap::from([(first.task_id, TaskState::Ready)]))
            .await
            .unwrap()
            .is_none()
    );
    let plans = queue.list().await.unwrap();
    assert!(plans[0].stopped);
    assert_eq!(plans[0].runs[0].nodes[1].phase, Phase::Stopped);
    assert_eq!(plans[0].runs[0].nodes[2].phase, Phase::Stopped);
}

#[tokio::test]
async fn ceo_proposal_is_immutable_and_does_not_authorize_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let store = StateStore::open(dir.path().join("db")).unwrap();
    let queue = PortfolioQueue::open(store.clone()).await.unwrap();
    let proposal = queue
        .propose("proposal".into(), "ceo".into(), spec())
        .await
        .unwrap();
    assert_eq!(
        queue
            .propose("proposal".into(), "ceo".into(), spec())
            .await
            .unwrap(),
        proposal
    );
    let mut changed = spec();
    changed.max_active = 2;
    assert!(
        queue
            .propose("proposal".into(), "ceo".into(), changed)
            .await
            .is_err()
    );
    assert!(queue.advance(BTreeMap::new()).await.unwrap().is_none());
    assert!(queue.list().await.unwrap().is_empty());
    let restarted = PortfolioQueue::open(store).await.unwrap();
    assert_eq!(restarted.proposals().await.unwrap()[0].node_count, 3);
    let saved = restarted.proposal("proposal".into()).await.unwrap();
    assert_eq!(saved, proposal);
    restarted.submit(saved.spec).await.unwrap();
    assert!(restarted.advance(BTreeMap::new()).await.unwrap().is_some());
}
