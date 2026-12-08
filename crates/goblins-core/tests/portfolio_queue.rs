use goblins_core::{
    portfolio_queue::{
        NodeSpec, Observed, Phase, PlanSpec, PortfolioQueue, ProposalDecision, ProposalStatus,
        Repeat,
    },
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
        follows: None,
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
    let first = queue.advance(nothing_driven()).await.unwrap().unwrap();
    assert_eq!(first.task["project_id"], "alpha");
    let mut tasks = BTreeMap::from([(first.task_id.clone(), TaskState::Planning)]);
    assert!(queue.advance(seen(tasks.clone())).await.unwrap().is_none());
    tasks.insert(first.task_id.clone(), TaskState::NeedsAttention);
    let second = queue.advance(seen(tasks.clone())).await.unwrap().unwrap();
    assert_eq!(second.task["project_id"], "beta");
    tasks.insert(second.task_id.clone(), TaskState::Ready);
    assert!(queue.advance(seen(tasks.clone())).await.unwrap().is_none());
    tasks.insert(first.task_id.clone(), TaskState::Ready);
    let dependent = queue.advance(seen(tasks.clone())).await.unwrap().unwrap();
    assert_eq!(dependent.task["project_id"], "gamma");
    tasks.insert(dependent.task_id, TaskState::Ready);
    assert!(queue.advance(seen(tasks)).await.unwrap().is_none());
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

    let held_back = queue.advance(two_session_machine(&driven)).await.unwrap();
    let reasons: Vec<Option<String>> = queue
        .waiting()
        .await
        .unwrap()
        .into_iter()
        .map(|node| node.reason)
        .collect();
    driven.insert("manual-2".to_owned(), TaskState::Ready);
    let released = queue.advance(two_session_machine(&driven)).await.unwrap();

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
    let claim = queue.advance(nothing_driven()).await.unwrap().unwrap();

    let tracked = queue.tracked().await.unwrap();

    let ids: Vec<&str> = tracked.iter().map(|node| node.task_id.as_str()).collect();
    assert_eq!(ids, [claim.task_id.as_str()]);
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
    let claim = queue.advance(nothing_driven()).await.unwrap().unwrap();
    drop(queue);
    let queue = PortfolioQueue::open(StateStore::open(&db).unwrap())
        .await
        .unwrap();
    assert!(queue.advance(nothing_driven()).await.unwrap().is_none());
    let plans = queue.list().await.unwrap();
    assert_eq!(plans[0].runs[0].nodes[0].phase, Phase::Uncertain);
    assert!(
        queue
            .advance(seen(BTreeMap::from([(claim.task_id, TaskState::Ready)])))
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
    assert!(queue.advance(nothing_driven()).await.unwrap().is_none());
    clock.0.store(10_000, Ordering::SeqCst);
    let first = queue.advance(nothing_driven()).await.unwrap().unwrap();
    let mut tasks = BTreeMap::from([(first.task_id.clone(), TaskState::Ready)]);
    assert!(queue.advance(seen(tasks.clone())).await.unwrap().is_none());
    assert_eq!(queue.list().await.unwrap()[0].runs[1].due_at_ms, 70_000);
    clock.0.store(69_999, Ordering::SeqCst);
    assert!(queue.advance(seen(tasks.clone())).await.unwrap().is_none());
    clock.0.store(100_000, Ordering::SeqCst);
    let next = queue.advance(seen(tasks.clone())).await.unwrap().unwrap();
    assert_ne!(next.task_id, first.task_id);
    tasks.insert(next.task_id, TaskState::Ready);
    assert!(queue.advance(seen(tasks)).await.unwrap().is_none());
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
    let first = queue.advance(nothing_driven()).await.unwrap().unwrap();
    clock.0.store(2_000, Ordering::SeqCst);
    assert!(
        queue
            .advance(seen(BTreeMap::from([(first.task_id, TaskState::Ready)])))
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
    assert!(queue.advance(nothing_driven()).await.unwrap().is_none());
    assert!(queue.list().await.unwrap().is_empty());
    let restarted = PortfolioQueue::open(store).await.unwrap();
    assert_eq!(restarted.proposals().await.unwrap()[0].node_count, 3);
    let saved = restarted.proposal("proposal".into()).await.unwrap();
    assert_eq!(saved, proposal);
    restarted.submit(saved.spec).await.unwrap();
    assert!(restarted.advance(nothing_driven()).await.unwrap().is_some());
}

async fn proposed(dir: &tempfile::TempDir) -> PortfolioQueue {
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    queue
        .propose("proposal".into(), "ceo".into(), spec())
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
        .resolve("proposal".into(), ProposalDecision::Approve)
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
    let dispatch = queue.advance(nothing_driven()).await.unwrap().unwrap();
    assert_eq!(dispatch.task["project_id"], "alpha");
}

#[tokio::test]
async fn declining_a_proposal_records_the_note_and_submits_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let queue = proposed(&dir).await;

    let outcome = queue
        .resolve("proposal".into(), decline(Some("Too broad for one plan")))
        .await
        .unwrap();

    assert!(matches!(
        &outcome.proposal.status,
        ProposalStatus::Declined { note: Some(note), .. } if note == "Too broad for one plan"
    ));
    assert!(outcome.plan.is_none());
    assert!(queue.list().await.unwrap().is_empty());
    assert!(queue.advance(nothing_driven()).await.unwrap().is_none());
}

#[tokio::test]
async fn resolving_an_unknown_proposal_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let queue = proposed(&dir).await;

    for decision in [ProposalDecision::Approve, decline(None)] {
        let error = queue.resolve("missing".into(), decision).await.unwrap_err();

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
            .resolve("proposal".into(), decision.clone())
            .await
            .unwrap();

        let repeated = queue.resolve("proposal".into(), decision).await.unwrap();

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
        let recorded = queue.resolve("proposal".into(), first).await.unwrap();
        let plans_before = queue.list().await.unwrap().len();

        let error = queue.resolve("proposal".into(), second).await.unwrap_err();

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
        queue.propose(id.into(), "ceo".into(), plan).await.unwrap();
    }
    queue
        .resolve("accepted".into(), ProposalDecision::Approve)
        .await
        .unwrap();
    queue
        .resolve("refused".into(), decline(Some("Not now")))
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
        .propose("expiring".into(), "ceo".into(), expiring)
        .await
        .unwrap();
    let mut edited = spec();
    edited.max_active = 2;
    queue.submit(edited).await.unwrap();
    queue
        .propose("taken".into(), "ceo".into(), spec())
        .await
        .unwrap();
    clock.0.store(2_000, Ordering::SeqCst);

    let expired = queue
        .resolve("expiring".into(), ProposalDecision::Approve)
        .await
        .unwrap_err();
    let conflicting = queue
        .resolve("taken".into(), ProposalDecision::Approve)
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
            .resolve("proposal".into(), decline(Some(note)))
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
    // Arrange: as many unanswered proposals as the queue holds.
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    let propose = |number: usize| {
        queue.propose(
            format!("proposal-{number}"),
            "ceo".into(),
            single_node_plan(&format!("plan-{number}")),
        )
    };
    for number in 0..64 {
        propose(number).await.unwrap();
    }

    // Act
    let over_the_limit = propose(64).await;
    for number in 0..64 {
        queue
            .resolve(format!("proposal-{number}"), decline(None))
            .await
            .unwrap();
    }
    let mut after_answers = Vec::new();
    for number in 64..128 {
        after_answers.push(propose(number).await);
    }
    let over_the_limit_again = propose(128).await;

    // Assert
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
    // Arrange: more answered proposals than the listing keeps, then pending ones.
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    for number in 0..70 {
        let id = format!("answered-{number:02}");
        queue
            .propose(id.clone(), "ceo".into(), single_node_plan(&id))
            .await
            .unwrap();
        queue.resolve(id, decline(None)).await.unwrap();
    }
    for number in 0..3 {
        let id = format!("pending-{number}");
        queue
            .propose(id.clone(), "ceo".into(), single_node_plan(&id))
            .await
            .unwrap();
    }

    // Act
    let listed = queue.proposals().await.unwrap();

    // Assert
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
    // Arrange: as many open plans as the queue holds.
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

    // Act: one plan's only task becomes ready, and the owner stops another.
    let claim = queue.advance(nothing_driven()).await.unwrap().unwrap();
    let ready = seen(BTreeMap::from([(claim.task_id.clone(), TaskState::Ready)]));
    queue.advance(ready).await.unwrap();
    let after_one_finished = queue.submit(single_node_plan("one-more")).await;
    let still_full = queue.submit(single_node_plan("two-more")).await;
    queue.stop("plan-63".into()).await.unwrap();
    queue
        .advance(seen(BTreeMap::from([(claim.task_id, TaskState::Ready)])))
        .await
        .unwrap();
    let after_one_stopped = queue.submit(single_node_plan("two-more")).await;

    // Assert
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
    // Arrange: a claimed task that never appears.
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    queue.submit(single_node_plan("plan")).await.unwrap();
    queue.advance(nothing_driven()).await.unwrap().unwrap();

    // Act
    queue.advance(nothing_driven()).await.unwrap();
    let while_unresolved = queue.list().await.unwrap()[0].clone();
    queue.stop("plan".into()).await.unwrap();
    queue.advance(nothing_driven()).await.unwrap();
    let after_stop = queue.list().await.unwrap()[0].clone();

    // Assert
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
        nodes: vec![NodeSpec {
            id: "more".into(),
            priority: 0,
            depends_on: Vec::new(),
            task: json!({"project_id":"alpha","title":"More","instruction":"Also cover the empty input."}),
            follows: Some("held".into()),
        }],
    }
}

/// The held task in `state`, with `applied` as the follow-up claim it recorded.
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
    // Arrange
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    queue.submit(follow_up_plan()).await.unwrap();

    // Act
    let while_running = queue
        .advance(held(TaskState::Implementing, None))
        .await
        .unwrap();
    let waiting = only_node(&queue).await;
    let claim = queue
        .advance(held(TaskState::Ready, None))
        .await
        .unwrap()
        .unwrap();
    let after_applied = queue
        .advance(held(TaskState::Implementing, Some(&claim.task_id)))
        .await
        .unwrap();
    let linked = only_node(&queue).await;

    // Assert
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
async fn a_claimed_follow_up_that_was_not_applied_is_uncertain_and_never_claimed_again() {
    // Arrange
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    queue.submit(follow_up_plan()).await.unwrap();
    queue
        .advance(held(TaskState::Ready, None))
        .await
        .unwrap()
        .unwrap();

    // Act
    let first = queue.advance(held(TaskState::Ready, None)).await.unwrap();
    let second = queue.advance(held(TaskState::Ready, None)).await.unwrap();

    // Assert
    assert!(first.is_none() && second.is_none());
    let node = only_node(&queue).await;
    assert_eq!(node.phase, Phase::Uncertain);
    assert!(
        node.reason
            .unwrap()
            .contains("claimed follow-up not observed")
    );
}

#[tokio::test]
async fn a_follow_up_whose_held_task_was_not_observed_waits_and_is_not_claimed() {
    // Arrange
    let dir = tempfile::tempdir().unwrap();
    let queue = PortfolioQueue::open(StateStore::open(dir.path().join("db")).unwrap())
        .await
        .unwrap();
    queue.submit(follow_up_plan()).await.unwrap();

    // Act
    let tracked = queue.tracked().await.unwrap();
    let dispatch = queue.advance(nothing_driven()).await.unwrap();

    // Assert
    assert_eq!(tracked.len(), 1);
    assert_eq!(tracked[0].follows.as_deref(), Some("held"));
    assert!(dispatch.is_none());
    let node = only_node(&queue).await;
    assert_eq!(node.phase, Phase::Pending);
    assert_eq!(tracked[0].task_id, node.task_id);
    assert_eq!(
        node.reason.as_deref(),
        Some("waiting for the held task to be ready for a follow-up")
    );
}

#[tokio::test]
async fn a_follow_up_node_must_be_a_bare_instruction_that_does_not_repeat() {
    // Arrange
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
        // Act
        let error = queue.submit(plan).await.unwrap_err();

        // Assert
        assert!(error.to_string().contains("a follow-up names"), "{error}");
    }
    assert!(queue.list().await.unwrap().is_empty());
}
