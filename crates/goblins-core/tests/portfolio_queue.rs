use goblins_core::{
    portfolio_queue::{
        NodeSpec, Observed, Phase, PlanSpec, PortfolioQueue, Predecessor, ProposalDecision,
        ProposalStatus, Repeat, StageStart, Tracked,
    },
    state::{Clock, StateStore},
    tasks::TaskState,
};
use rusqlite::Connection;
use serde_json::json;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc, Mutex,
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
        follows: None,
        assignment: None,
    }
}
const MORE_SESSIONS_THAN_ANY_PLAN_DRIVES: usize = 32;

fn seen(tasks: BTreeMap<String, TaskState>) -> Observed {
    Observed {
        tasks,
        session_limit: MORE_SESSIONS_THAN_ANY_PLAN_DRIVES,
        ..Default::default()
    }
}
fn nothing_driven() -> Observed {
    seen(BTreeMap::new())
}
fn given(
    observed: Observed,
) -> impl FnOnce(&Connection, Vec<Tracked>) -> goblins_core::state::Result<Observed> + Send + 'static
{
    move |_, _| Ok(observed)
}
fn stalls(db: &Path) -> Vec<String> {
    let sql = Connection::open(db).unwrap();
    let mut query = sql
        .prepare("SELECT node_id||': '||reason FROM portfolio_stalls_v1 ORDER BY seq")
        .unwrap();
    query
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}
fn count_plan_writes(db: &Path) -> impl Fn() -> i64 {
    let sql = Connection::open(db).unwrap();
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
fn spec() -> PlanSpec {
    PlanSpec {
        id: "three-projects".into(),
        title: "Portfolio".into(),
        max_active: 1,
        not_before_ms: None,
        deadline_ms: None,
        repeat: None,
        questions: Vec::new(),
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
    let first = queue
        .advance(given(nothing_driven()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.task["project_id"], "alpha");
    let mut tasks = BTreeMap::from([(first.task_id.clone(), TaskState::Planning)]);
    assert!(
        queue
            .advance(given(seen(tasks.clone())))
            .await
            .unwrap()
            .is_none()
    );
    tasks.insert(first.task_id.clone(), TaskState::NeedsAttention);
    let second = queue
        .advance(given(seen(tasks.clone())))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second.task["project_id"], "beta");
    tasks.insert(second.task_id.clone(), TaskState::Ready);
    assert!(
        queue
            .advance(given(seen(tasks.clone())))
            .await
            .unwrap()
            .is_none()
    );
    tasks.insert(first.task_id.clone(), TaskState::Ready);
    let dependent = queue
        .advance(given(seen(tasks.clone())))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dependent.task["project_id"], "gamma");
    tasks.insert(dependent.task_id, TaskState::Ready);
    assert!(queue.advance(given(seen(tasks))).await.unwrap().is_none());
    assert!(
        queue.list().await.unwrap()[0].runs[0]
            .completed_at_ms
            .is_some()
    );
}

#[tokio::test]
async fn work_beyond_the_machines_sessions_waits_unclaimed_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    let mut plan = spec();
    plan.max_active = 3;
    plan.nodes.truncate(2);
    queue.submit(plan).await.unwrap();
    let mut driven = BTreeMap::from([
        ("manual-1".to_owned(), TaskState::Implementing),
        ("manual-2".to_owned(), TaskState::Reviewing),
    ]);
    let two_session_machine = |tasks: &BTreeMap<String, TaskState>| Observed {
        tasks: tasks.clone(),
        session_limit: 2,
        ..Default::default()
    };

    let held_back = queue
        .advance(given(two_session_machine(&driven)))
        .await
        .unwrap();
    let reasons: Vec<Option<String>> = queue
        .waiting()
        .await
        .unwrap()
        .into_iter()
        .map(|node| node.reason)
        .collect();
    driven.insert("manual-2".to_owned(), TaskState::Ready);
    let released = queue
        .advance(given(two_session_machine(&driven)))
        .await
        .unwrap();

    assert!(held_back.is_none());
    let full =
        Some("waiting for a running task to finish: this machine runs 2 sessions at once".into());
    assert_eq!(reasons, [full.clone(), full]);
    assert_eq!(released.unwrap().task["project_id"], "alpha");
}

#[tokio::test]
async fn only_claimed_nodes_are_looked_up_on_each_pass() {
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    let mut plan = spec();
    plan.max_active = 3;
    queue.submit(plan).await.unwrap();
    let claim = queue
        .advance(given(nothing_driven()))
        .await
        .unwrap()
        .unwrap();

    let looked_up = Arc::new(Mutex::new(Vec::new()));
    let seen_by_the_observer = looked_up.clone();

    queue
        .advance(move |_, tracked: Vec<Tracked>| {
            *seen_by_the_observer.lock().unwrap() =
                tracked.into_iter().map(|node| node.task_id).collect();
            Ok(nothing_driven())
        })
        .await
        .unwrap();

    assert_eq!(*looked_up.lock().unwrap(), [claim.task_id]);
}

#[tokio::test]
async fn a_claim_whose_task_a_stop_kept_from_being_created_is_dispatched_again_under_its_own_id() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db");
    let queue = PortfolioQueue::open(StateStore::open(&db).unwrap())
        .await
        .unwrap();
    let mut plan = spec();
    plan.nodes.truncate(1);
    queue.submit(plan).await.unwrap();
    let claim = queue
        .advance(given(nothing_driven()))
        .await
        .unwrap()
        .unwrap();
    drop(queue);
    let queue = PortfolioQueue::open(StateStore::open(&db).unwrap())
        .await
        .unwrap();

    let again = queue
        .advance(given(nothing_driven()))
        .await
        .unwrap()
        .unwrap();
    let created = queue
        .advance(given(seen(BTreeMap::from([(
            claim.task_id.clone(),
            TaskState::Planning,
        )]))))
        .await
        .unwrap();

    assert_eq!(again.task_id, claim.task_id);
    assert_eq!(again.task, claim.task);
    assert!(created.is_none());
    let node = &queue.list().await.unwrap()[0].runs[0].nodes[0];
    assert_eq!(node.phase, Phase::Linked);
    assert!(stalls(&db).is_empty());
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
    assert!(
        queue
            .advance(given(nothing_driven()))
            .await
            .unwrap()
            .is_none()
    );
    clock.0.store(10_000, Ordering::SeqCst);
    let first = queue
        .advance(given(nothing_driven()))
        .await
        .unwrap()
        .unwrap();
    let mut tasks = BTreeMap::from([(first.task_id.clone(), TaskState::Ready)]);
    assert!(
        queue
            .advance(given(seen(tasks.clone())))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(queue.list().await.unwrap()[0].runs[1].due_at_ms, 70_000);
    clock.0.store(69_999, Ordering::SeqCst);
    assert!(
        queue
            .advance(given(seen(tasks.clone())))
            .await
            .unwrap()
            .is_none()
    );
    clock.0.store(100_000, Ordering::SeqCst);
    let next = queue
        .advance(given(seen(tasks.clone())))
        .await
        .unwrap()
        .unwrap();
    assert_ne!(next.task_id, first.task_id);
    tasks.insert(next.task_id, TaskState::Ready);
    assert!(queue.advance(given(seen(tasks))).await.unwrap().is_none());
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
    let first = queue
        .advance(given(nothing_driven()))
        .await
        .unwrap()
        .unwrap();
    clock.0.store(2_000, Ordering::SeqCst);
    assert!(
        queue
            .advance(given(seen(BTreeMap::from([(
                first.task_id,
                TaskState::Ready
            )]))))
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
        .propose("proposal".into(), "ceo".into(), spec(), None)
        .await
        .unwrap();
    assert_eq!(
        queue
            .propose("proposal".into(), "ceo".into(), spec(), None)
            .await
            .unwrap(),
        proposal
    );
    let mut changed = spec();
    changed.max_active = 2;
    assert!(
        queue
            .propose("proposal".into(), "ceo".into(), changed, None)
            .await
            .is_err()
    );
    assert!(
        queue
            .advance(given(nothing_driven()))
            .await
            .unwrap()
            .is_none()
    );
    assert!(queue.list().await.unwrap().is_empty());
    let restarted = PortfolioQueue::open(store).await.unwrap();
    assert_eq!(restarted.proposals().await.unwrap()[0].node_count, 3);
    let saved = restarted.proposal("proposal".into()).await.unwrap();
    assert_eq!(saved, proposal);
    restarted.submit(saved.spec).await.unwrap();
    assert!(
        restarted
            .advance(given(nothing_driven()))
            .await
            .unwrap()
            .is_some()
    );
}

async fn proposed(dir: &tempfile::TempDir) -> PortfolioQueue {
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    queue
        .propose("proposal".into(), "ceo".into(), spec(), None)
        .await
        .unwrap();
    queue
}

fn decline(note: Option<&str>) -> ProposalDecision {
    ProposalDecision::Decline {
        note: note.map(str::to_owned),
    }
}

#[tokio::test]
async fn approving_a_proposal_submits_exactly_the_stored_plan() {
    let dir = tempfile::tempdir().unwrap();
    let queue = proposed(&dir).await;

    let outcome = queue
        .resolve(
            "proposal".into(),
            ProposalDecision::Approve,
            None,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();

    assert!(matches!(
        outcome.proposal.status,
        ProposalStatus::Approved { .. }
    ));
    assert_eq!(outcome.proposal.spec, spec());
    let plans = queue.list().await.unwrap();
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].id, "three-projects");
    assert_eq!(
        outcome.plan.unwrap().runs[0].nodes[0].task_id,
        plans[0].runs[0].nodes[0].task_id
    );
    let dispatch = queue
        .advance(given(nothing_driven()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dispatch.task["project_id"], "alpha");
}

#[tokio::test]
async fn declining_a_proposal_records_the_note_and_submits_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let queue = proposed(&dir).await;

    let outcome = queue
        .resolve(
            "proposal".into(),
            decline(Some("Too broad for one plan")),
            None,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();

    assert!(matches!(
        &outcome.proposal.status,
        ProposalStatus::Declined { note: Some(note), .. } if note == "Too broad for one plan"
    ));
    assert!(outcome.plan.is_none());
    assert!(queue.list().await.unwrap().is_empty());
    assert!(
        queue
            .advance(given(nothing_driven()))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn resolving_an_unknown_proposal_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let queue = proposed(&dir).await;

    for decision in [ProposalDecision::Approve, decline(None)] {
        let error = queue
            .resolve(
                "missing".into(),
                decision,
                None,
                goblins_core::decided_by::Client::Desktop,
            )
            .await
            .unwrap_err();

        assert!(error.to_string().contains("unknown portfolio proposal"));
    }
    assert!(queue.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn repeating_an_identical_resolution_returns_the_recorded_outcome() {
    for decision in [
        ProposalDecision::Approve,
        decline(None),
        decline(Some("Not now")),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let queue = proposed(&dir).await;
        let first = queue
            .resolve(
                "proposal".into(),
                decision.clone(),
                None,
                goblins_core::decided_by::Client::Desktop,
            )
            .await
            .unwrap();

        let repeated = queue
            .resolve(
                "proposal".into(),
                decision,
                None,
                goblins_core::decided_by::Client::Desktop,
            )
            .await
            .unwrap();

        assert_eq!(repeated.proposal, first.proposal);
        assert_eq!(
            repeated
                .plan
                .map(|plan| plan.runs[0].nodes[0].task_id.clone()),
            first.plan.map(|plan| plan.runs[0].nodes[0].task_id.clone())
        );
        assert!(queue.list().await.unwrap().len() <= 1);
    }
}

#[tokio::test]
async fn a_resolved_proposal_cannot_be_resolved_another_way() {
    for (first, second, expected) in [
        (decline(None), ProposalDecision::Approve, "already declined"),
        (ProposalDecision::Approve, decline(None), "already approved"),
        (
            decline(Some("Not now")),
            decline(Some("Never")),
            "different note",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let queue = proposed(&dir).await;
        let recorded = queue
            .resolve(
                "proposal".into(),
                first,
                None,
                goblins_core::decided_by::Client::Desktop,
            )
            .await
            .unwrap();
        let plans_before = queue.list().await.unwrap().len();

        let error = queue
            .resolve(
                "proposal".into(),
                second,
                None,
                goblins_core::decided_by::Client::Desktop,
            )
            .await
            .unwrap_err();

        assert!(error.to_string().contains(expected), "{error}");
        assert_eq!(
            queue.proposal("proposal".into()).await.unwrap(),
            recorded.proposal
        );
        assert_eq!(queue.list().await.unwrap().len(), plans_before);
    }
}

#[tokio::test]
async fn proposal_listing_shows_the_resolution_state_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let store = StateStore::open(dir.path().join("db")).unwrap();
    let queue = PortfolioQueue::open(store.clone()).await.unwrap();
    for id in ["waiting", "accepted", "refused"] {
        let mut plan = spec();
        plan.id = format!("plan-{id}");
        queue
            .propose(id.into(), "ceo".into(), plan, None)
            .await
            .unwrap();
    }
    queue
        .resolve(
            "accepted".into(),
            ProposalDecision::Approve,
            None,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
    queue
        .resolve(
            "refused".into(),
            decline(Some("Not now")),
            None,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
    drop(queue);

    let listing = PortfolioQueue::open(store)
        .await
        .unwrap()
        .proposals()
        .await
        .unwrap();

    let state =
        |id: &str| serde_json::to_value(listing.iter().find(|p| p.id == id).unwrap()).unwrap();
    assert_eq!(state("waiting")["state"], "pending");
    assert_eq!(state("accepted")["state"], "approved");
    assert_eq!(state("refused")["state"], "declined");
    assert_eq!(state("refused")["note"], "Not now");
}

#[tokio::test]
async fn approval_applies_submit_validation_and_leaves_a_refused_proposal_pending() {
    let dir = tempfile::tempdir().unwrap();
    let clock = Arc::new(TestClock(AtomicI64::new(1_000)));
    let queue = PortfolioQueue::open(
        StateStore::open_with_clock(dir.path().join("db"), clock.clone()).unwrap(),
    )
    .await
    .unwrap();
    let mut expiring = spec();
    expiring.id = "expiring-plan".into();
    expiring.deadline_ms = Some(2_000);
    queue
        .propose("expiring".into(), "ceo".into(), expiring, None)
        .await
        .unwrap();
    let mut edited = spec();
    edited.max_active = 2;
    queue.submit(edited).await.unwrap();
    queue
        .propose("taken".into(), "ceo".into(), spec(), None)
        .await
        .unwrap();
    clock.0.store(2_000, Ordering::SeqCst);

    let expired = queue
        .resolve(
            "expiring".into(),
            ProposalDecision::Approve,
            None,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap_err();
    let conflicting = queue
        .resolve(
            "taken".into(),
            ProposalDecision::Approve,
            None,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap_err();

    assert!(expired.to_string().contains("deadline has already passed"));
    assert!(conflicting.to_string().contains("different work"));
    for id in ["expiring", "taken"] {
        assert_eq!(
            queue.proposal(id.into()).await.unwrap().status,
            ProposalStatus::Pending
        );
    }
    assert_eq!(queue.list().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_decline_note_must_be_short_nonblank_text() {
    let dir = tempfile::tempdir().unwrap();
    let queue = proposed(&dir).await;
    let oversized = "n".repeat(513);

    for note in ["", "   ", "nul\0byte", oversized.as_str()] {
        let error = queue
            .resolve(
                "proposal".into(),
                decline(Some(note)),
                None,
                goblins_core::decided_by::Client::Desktop,
            )
            .await
            .unwrap_err();

        assert!(error.to_string().contains("decline note"), "{error}");
    }
    assert_eq!(
        queue.proposal("proposal".into()).await.unwrap().status,
        ProposalStatus::Pending
    );
}

fn single_node_plan(id: &str) -> PlanSpec {
    let mut plan = spec();
    plan.id = id.into();
    plan.nodes.truncate(1);
    plan
}

#[tokio::test]
async fn answered_proposals_do_not_count_against_the_proposal_limit() {
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    let propose = |number: usize| {
        queue.propose(
            format!("proposal-{number}"),
            "ceo".into(),
            single_node_plan(&format!("plan-{number}")),
            None,
        )
    };
    for number in 0..64 {
        propose(number).await.unwrap();
    }

    let over_the_limit = propose(64).await;
    for number in 0..64 {
        queue
            .resolve(
                format!("proposal-{number}"),
                decline(None),
                None,
                goblins_core::decided_by::Client::Desktop,
            )
            .await
            .unwrap();
    }
    let mut after_answers = Vec::new();
    for number in 64..128 {
        after_answers.push(propose(number).await);
    }
    let over_the_limit_again = propose(128).await;

    assert!(
        over_the_limit
            .unwrap_err()
            .to_string()
            .contains("await the owner's answer")
    );
    assert!(after_answers.iter().all(Result::is_ok));
    assert!(over_the_limit_again.is_err());
    let listed = queue.proposals().await.unwrap();
    let pending = listed
        .iter()
        .filter(|proposal| proposal.status == ProposalStatus::Pending)
        .count();
    assert_eq!(pending, 64);
    assert_eq!(listed.len(), 128);
    assert!(queue.proposal("proposal-0".into()).await.is_ok());
}

#[tokio::test]
async fn the_proposal_listing_keeps_every_pending_proposal_and_the_latest_answered_ones() {
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    for number in 0..70 {
        let id = format!("answered-{number:02}");
        queue
            .propose(id.clone(), "ceo".into(), single_node_plan(&id), None)
            .await
            .unwrap();
        queue
            .resolve(
                id,
                decline(None),
                None,
                goblins_core::decided_by::Client::Desktop,
            )
            .await
            .unwrap();
    }
    for number in 0..3 {
        let id = format!("pending-{number}");
        queue
            .propose(id.clone(), "ceo".into(), single_node_plan(&id), None)
            .await
            .unwrap();
    }

    let listed = queue.proposals().await.unwrap();

    let ids: Vec<&str> = listed.iter().map(|proposal| proposal.id.as_str()).collect();
    assert_eq!(listed.len(), 67);
    for pending in ["pending-0", "pending-1", "pending-2"] {
        assert!(ids.contains(&pending));
    }
    assert!(ids.contains(&"answered-69") && ids.contains(&"answered-06"));
    assert!(!ids.contains(&"answered-05"));
}

#[tokio::test]
async fn finished_plans_do_not_count_against_the_plan_limit() {
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    for number in 0..64 {
        queue
            .submit(single_node_plan(&format!("plan-{number:02}")))
            .await
            .unwrap();
    }
    let over_the_limit = queue.submit(single_node_plan("one-more")).await;

    let claim = queue
        .advance(given(nothing_driven()))
        .await
        .unwrap()
        .unwrap();
    let ready = seen(BTreeMap::from([(claim.task_id.clone(), TaskState::Ready)]));
    queue.advance(given(ready)).await.unwrap();
    let after_one_finished = queue.submit(single_node_plan("one-more")).await;
    let still_full = queue.submit(single_node_plan("two-more")).await;
    queue.stop("plan-63".into()).await.unwrap();
    queue
        .advance(given(seen(BTreeMap::from([(
            claim.task_id,
            TaskState::Ready,
        )]))))
        .await
        .unwrap();
    let after_one_stopped = queue.submit(single_node_plan("two-more")).await;

    assert!(
        over_the_limit
            .unwrap_err()
            .to_string()
            .contains("plans are still open")
    );
    assert!(after_one_finished.is_ok());
    assert!(still_full.is_err());
    assert!(after_one_stopped.is_ok());
    let plans = queue.list().await.unwrap();
    assert_eq!(plans.len(), 66);
    let finished: Vec<&str> = plans
        .iter()
        .filter(|plan| plan.finished_at_ms.is_some())
        .map(|plan| plan.id.as_str())
        .collect();
    assert_eq!(finished.len(), 2);
    assert!(finished.contains(&claim.plan_id.as_str()) && finished.contains(&"plan-63"));
}

#[tokio::test]
async fn a_plan_with_an_unresolved_node_stays_open_until_the_owner_stops_it() {
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    queue.submit(single_node_plan("plan")).await.unwrap();
    let claim = queue
        .advance(given(nothing_driven()))
        .await
        .unwrap()
        .unwrap();
    queue
        .dispatch_error(claim.plan_id, claim.task_id, "creation refused".into())
        .await
        .unwrap();

    queue.advance(given(nothing_driven())).await.unwrap();
    let while_unresolved = queue.list().await.unwrap()[0].clone();
    queue.stop("plan".into()).await.unwrap();
    queue.advance(given(nothing_driven())).await.unwrap();
    let after_stop = queue.list().await.unwrap()[0].clone();

    assert_eq!(while_unresolved.runs[0].nodes[0].phase, Phase::Uncertain);
    assert_eq!(while_unresolved.finished_at_ms, None);
    assert_eq!(after_stop.runs[0].nodes[0].phase, Phase::Uncertain);
    assert!(after_stop.finished_at_ms.is_some());
}

fn follow_up_plan() -> PlanSpec {
    PlanSpec {
        id: "more-for-held".into(),
        title: "Follow-up".into(),
        max_active: 4,
        not_before_ms: None,
        deadline_ms: None,
        repeat: None,
        questions: Vec::new(),
        nodes: vec![NodeSpec {
            id: "more".into(),
            priority: 0,
            depends_on: Vec::new(),
            task: json!({"project_id":"alpha","title":"More","instruction":"Also cover the empty input."}),
            follows: Some("held".into()),
            assignment: None,
        }],
    }
}

fn held(state: TaskState, applied: Option<&str>) -> Observed {
    Observed {
        tasks: BTreeMap::from([("held".to_owned(), state)]),
        follow_ups: applied.into_iter().map(str::to_owned).collect(),
        session_limit: MORE_SESSIONS_THAN_ANY_PLAN_DRIVES,
    }
}

async fn only_node(queue: &PortfolioQueue) -> goblins_core::portfolio_queue::NodeRecord {
    queue.list().await.unwrap()[0].runs[0].nodes[0].clone()
}

#[tokio::test]
async fn a_follow_up_waits_for_ready_work_is_claimed_once_and_links_when_applied() {
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    queue.submit(follow_up_plan()).await.unwrap();

    let while_running = queue
        .advance(given(held(TaskState::Implementing, None)))
        .await
        .unwrap();
    let waiting = only_node(&queue).await;
    let claim = queue
        .advance(given(held(TaskState::Ready, None)))
        .await
        .unwrap()
        .unwrap();
    let after_applied = queue
        .advance(given(held(TaskState::Implementing, Some(&claim.task_id))))
        .await
        .unwrap();
    let linked = only_node(&queue).await;

    assert!(while_running.is_none());
    assert_eq!(waiting.phase, Phase::Pending);
    assert_eq!(
        waiting.reason.as_deref(),
        Some("waiting for the held task to be ready for a follow-up")
    );
    assert_eq!(claim.follows.as_deref(), Some("held"));
    assert_eq!(claim.task["instruction"], "Also cover the empty input.");
    assert_ne!(claim.task_id, "held");
    assert!(after_applied.is_none());
    assert_eq!(linked.phase, Phase::Linked);
    assert_eq!(linked.task_state, Some(TaskState::Implementing));
    assert_eq!(linked.follows.as_deref(), Some("held"));
}

#[tokio::test]
async fn a_claimed_follow_up_not_yet_applied_is_dispatched_again_under_its_claim() {
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    queue.submit(follow_up_plan()).await.unwrap();
    let claim = queue
        .advance(given(held(TaskState::Ready, None)))
        .await
        .unwrap()
        .unwrap();

    let again = queue
        .advance(given(held(TaskState::Ready, None)))
        .await
        .unwrap()
        .unwrap();
    let applied = queue
        .advance(given(held(TaskState::Implementing, Some(&claim.task_id))))
        .await
        .unwrap();

    assert_eq!(again.task_id, claim.task_id);
    assert_eq!(again.follows.as_deref(), Some("held"));
    assert!(applied.is_none());
    assert_eq!(only_node(&queue).await.phase, Phase::Linked);
}

#[tokio::test]
async fn a_follow_up_whose_task_cannot_become_ready_stops_and_records_one_stall() {
    for (held_state, reason) in [
        (
            None,
            "the task it follows up no longer exists; propose new work instead",
        ),
        (
            Some(TaskState::Cancelled),
            "the task it follows up was cancelled; propose new work instead",
        ),
        (
            Some(TaskState::NeedsAttention),
            "the task it follows up needs attention; propose the follow-up again once it is ready",
        ),
        (
            Some(TaskState::Uncertain),
            "the task it follows up is uncertain; inspect it before proposing new work",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let queue = PortfolioQueue::open(StateStore::open(&db).unwrap())
            .await
            .unwrap();
        queue.submit(follow_up_plan()).await.unwrap();
        let observe = || match held_state {
            Some(state) => held(state, None),
            None => nothing_driven(),
        };

        let first = queue.advance(given(observe())).await.unwrap();
        let second = queue.advance(given(observe())).await.unwrap();

        assert!(first.is_none() && second.is_none());
        let node = only_node(&queue).await;
        assert_eq!(node.phase, Phase::Stopped);
        assert_eq!(node.reason.as_deref(), Some(reason));
        assert_eq!(stalls(&db), [format!("more: {reason}")]);
        assert!(queue.list().await.unwrap()[0].finished_at_ms.is_some());
    }
}

#[tokio::test]
async fn nodes_stopped_by_a_deadline_or_by_the_owner_each_record_one_stall() {
    for is_owner_stop in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("db");
        let clock = Arc::new(TestClock(AtomicI64::new(1_000)));
        let queue = PortfolioQueue::open(StateStore::open_with_clock(&db, clock.clone()).unwrap())
            .await
            .unwrap();
        let mut plan = spec();
        plan.deadline_ms = Some(2_000);
        queue.submit(plan).await.unwrap();
        let first = queue
            .advance(given(nothing_driven()))
            .await
            .unwrap()
            .unwrap();
        let first_is_ready = || seen(BTreeMap::from([(first.task_id.clone(), TaskState::Ready)]));

        if is_owner_stop {
            queue.stop("three-projects".into()).await.unwrap();
        } else {
            clock.0.store(2_000, Ordering::SeqCst);
        }
        queue.advance(given(first_is_ready())).await.unwrap();
        queue.advance(given(first_is_ready())).await.unwrap();

        let reason = if is_owner_stop {
            "future dispatch stopped by owner"
        } else {
            "plan stopped or deadline reached"
        };
        assert_eq!(
            stalls(&db),
            [format!("second: {reason}"), format!("dependent: {reason}")]
        );
    }
}

#[tokio::test]
async fn a_pass_that_changes_nothing_writes_no_plan() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db");
    let queue = PortfolioQueue::open(StateStore::open(&db).unwrap())
        .await
        .unwrap();
    for id in ["first-plan", "second-plan"] {
        let mut plan = spec();
        plan.id = id.into();
        plan.max_active = 3;
        queue.submit(plan).await.unwrap();
    }
    let machine_full = || Observed {
        tasks: BTreeMap::from([("manual".to_owned(), TaskState::Implementing)]),
        session_limit: 1,
        ..Default::default()
    };
    queue.advance(given(machine_full())).await.unwrap();
    let plan_writes = count_plan_writes(&db);

    for _ in 0..3 {
        queue.advance(given(machine_full())).await.unwrap();
    }

    assert_eq!(plan_writes(), 0);
    assert_eq!(queue.waiting().await.unwrap().len(), 6);
}

#[tokio::test]
async fn a_follow_up_node_must_be_a_bare_instruction_that_does_not_repeat() {
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    let mut with_launch_profile = follow_up_plan();
    with_launch_profile.nodes[0].task["worker"] = json!({});
    let mut without_instruction = follow_up_plan();
    without_instruction.nodes[0].task = json!({"project_id":"alpha","title":"More","note":"x"});
    let mut repeating = follow_up_plan();
    repeating.repeat = Some(Repeat {
        runs: 2,
        interval_seconds: 60,
    });

    for plan in [with_launch_profile, without_instruction, repeating] {
        let error = queue.submit(plan).await.unwrap_err();

        assert!(error.to_string().contains("a follow-up names"), "{error}");
    }
    assert!(queue.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_proposal_records_which_client_decided_it_once() {
    let dir = tempfile::tempdir().unwrap();
    let queue = proposed(&dir).await;
    let phone = goblins_core::decided_by::Client::Phone {
        device_id: "phone-1".into(),
    };

    let first = queue
        .resolve(
            "proposal".into(),
            ProposalDecision::Approve,
            None,
            phone.clone(),
        )
        .await
        .unwrap();
    let repeated = queue
        .resolve(
            "proposal".into(),
            ProposalDecision::Approve,
            None,
            goblins_core::decided_by::Client::Desktop,
        )
        .await
        .unwrap();
    let refused = queue
        .resolve(
            "proposal".into(),
            decline(None),
            None,
            goblins_core::decided_by::Client::Desktop,
        )
        .await;
    let listed = queue.proposals().await.unwrap();

    assert_eq!(first.proposal.decided_by, Some(phone.clone()));
    assert_eq!(repeated.proposal.decided_by, Some(phone.clone()));
    assert!(refused.is_err());
    assert_eq!(listed[0].decided_by, Some(phone));
    assert_eq!(
        serde_json::to_value(&listed[0]).unwrap()["decided_by"],
        serde_json::json!({"client": "phone", "device_id": "phone-1"})
    );
}

#[tokio::test]
async fn a_dependent_stage_names_its_predecessors_in_its_project_and_records_their_heads() {
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    let mut plan = spec();
    plan.max_active = 4;
    plan.nodes = vec![
        node("left", "alpha", 30, &[]),
        node("right", "alpha", 20, &[]),
        node("elsewhere", "beta", 10, &[]),
        node("join", "alpha", 0, &["left", "right", "elsewhere"]),
        node("after-join", "alpha", 0, &["join"]),
    ];
    queue.submit(plan).await.unwrap();
    let mut tasks = BTreeMap::new();
    let mut ids = BTreeMap::new();
    for _ in 0..3 {
        let dispatch = queue
            .advance(given(seen(tasks.clone())))
            .await
            .unwrap()
            .unwrap();
        assert!(dispatch.after.is_empty());
        assert!(dispatch.base.is_none());
        ids.insert(
            dispatch.task["title"].as_str().unwrap().to_owned(),
            dispatch.task_id.clone(),
        );
        tasks.insert(dispatch.task_id, TaskState::Ready);
    }
    let join = queue
        .advance(given(seen(tasks.clone())))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        join.after,
        [
            Predecessor {
                stage: "left".into(),
                task_id: ids["left"].clone(),
                verified_head: None,
            },
            Predecessor {
                stage: "right".into(),
                task_id: ids["right"].clone(),
                verified_head: None,
            },
        ]
    );
    let heads = BTreeMap::from([
        (ids["left"].clone(), "1".repeat(40)),
        (ids["right"].clone(), "2".repeat(40)),
    ]);
    queue
        .start_from(
            join.plan_id.clone(),
            join.task_id.clone(),
            StageStart::Heads {
                heads,
                base: "3".repeat(40),
            },
        )
        .await
        .unwrap();
    let nodes = &queue.list().await.unwrap()[0].runs[0].nodes;
    let recorded = |id: &str| nodes.iter().find(|node| node.id == id).unwrap().clone();
    assert_eq!(recorded("left").verified_head, Some("1".repeat(40)));
    assert_eq!(recorded("right").verified_head, Some("2".repeat(40)));
    assert_eq!(recorded("elsewhere").verified_head, None);
    assert_eq!(recorded("join").base, Some("3".repeat(40)));
    assert_eq!(recorded("join").phase, Phase::Dispatching);
    let reclaimed = queue
        .advance(given(seen(tasks.clone())))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reclaimed.task_id, join.task_id);
    assert_eq!(reclaimed.base, Some("3".repeat(40)));
    assert_eq!(
        reclaimed
            .after
            .iter()
            .map(|predecessor| predecessor.verified_head.clone())
            .collect::<Vec<_>>(),
        [Some("1".repeat(40)), Some("2".repeat(40))]
    );
    tasks.insert(join.task_id.clone(), TaskState::Ready);
    let last = queue
        .advance(given(seen(tasks.clone())))
        .await
        .unwrap()
        .unwrap();
    let reason = "the verified heads of stages join and others conflict in shared.txt";
    queue
        .start_from(
            last.plan_id.clone(),
            last.task_id.clone(),
            StageStart::Refused {
                heads: BTreeMap::new(),
                reason: reason.into(),
            },
        )
        .await
        .unwrap();
    let stopped = queue.list().await.unwrap()[0].runs[0]
        .nodes
        .iter()
        .find(|node| node.id == "after-join")
        .unwrap()
        .clone();
    assert_eq!(stopped.phase, Phase::Stopped);
    assert_eq!(stopped.reason.as_deref(), Some(reason));
    assert_eq!(stopped.base, None);
    assert_eq!(
        stalls(&dir.path().join("db")),
        [format!("after-join: {reason}")]
    );
    assert!(
        queue
            .start_from(
                last.plan_id,
                last.task_id,
                StageStart::Heads {
                    heads: BTreeMap::new(),
                    base: "4".repeat(40),
                },
            )
            .await
            .is_err()
    );
}
