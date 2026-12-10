use goblins_core::{
    projects::{ProjectService, RegisterProject},
    scheduled_asks::{RunState, Schedule, ScheduleError, ScheduleSpec, ScheduledAsks, Timing},
    state::{Clock, StateStore},
};
use rusqlite::Connection;
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
};
use tempfile::TempDir;

const PROJECT: &str = "source";
const START_MS: i64 = 1_800_000_000_000;
const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;

struct TestClock(AtomicI64);

impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct Fixture {
    root: TempDir,
    clock: Arc<TestClock>,
    store: StateStore,
    asks: ScheduledAsks,
}

async fn open(root: &TempDir, clock: Arc<TestClock>) -> (StateStore, ScheduledAsks) {
    let store = StateStore::open_with_clock(root.path().join("state").join("state.sqlite3"), clock)
        .unwrap();
    let asks = ScheduledAsks::open(store.clone()).await.unwrap();
    (store, asks)
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join(PROJECT)).unwrap();
        fs::create_dir(root.path().join("state")).unwrap();
        let clock = Arc::new(TestClock(AtomicI64::new(START_MS)));
        let (store, asks) = open(&root, clock.clone()).await;
        ProjectService::open(store.clone(), root.path().join("state"))
            .await
            .unwrap()
            .register(RegisterProject {
                id: PROJECT.into(),
                name: "Source".into(),
                cwd: root.path().join(PROJECT),
            })
            .await
            .unwrap();
        Self {
            root,
            clock,
            store,
            asks,
        }
    }

    async fn restarted(self) -> Self {
        let Self {
            root,
            clock,
            store,
            asks,
        } = self;
        drop(asks);
        drop(store);
        let (store, asks) = open(&root, clock.clone()).await;
        Self {
            root,
            clock,
            store,
            asks,
        }
    }

    fn at(&self, after_start_ms: i64) {
        self.clock
            .0
            .store(START_MS + after_start_ms, Ordering::SeqCst);
    }

    fn sql(&self) -> Connection {
        Connection::open(self.root.path().join("state").join("state.sqlite3")).unwrap()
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

    async fn only(&self) -> Schedule {
        let mut listed = self.asks.list().await.unwrap();
        assert_eq!(listed.len(), 1, "{listed:?}");
        listed.remove(0)
    }

    async fn tick(&self) {
        self.asks.tick().await.unwrap();
    }
}

fn spec(timing: Timing) -> ScheduleSpec {
    ScheduleSpec {
        project_id: PROJECT.into(),
        title: "Dependency audit".into(),
        ask: "Audit the dependencies and report what changed.".into(),
        timing,
    }
}

fn once(after_start_ms: i64) -> ScheduleSpec {
    spec(Timing::Once {
        at_ms: START_MS + after_start_ms,
    })
}

fn every(first_after_start_ms: i64, interval_seconds: i64) -> ScheduleSpec {
    spec(Timing::Every {
        first_at_ms: START_MS + first_after_start_ms,
        interval_seconds,
    })
}

#[tokio::test]
async fn a_saved_ask_is_listed_with_its_next_due_time_and_survives_a_restart() {
    let f = Fixture::new().await;
    f.asks
        .create("audit".into(), every(HOUR_MS, 3600))
        .await
        .unwrap();
    f.asks
        .create("release".into(), once(2 * HOUR_MS))
        .await
        .unwrap();
    let saved = f.asks.list().await.unwrap();

    let f = f.restarted().await;
    let after_restart = f.asks.list().await.unwrap();

    assert_eq!(
        saved
            .iter()
            .map(|schedule| (
                schedule.id.as_str(),
                schedule.next_due_at_ms,
                schedule.revision,
                schedule.is_paused,
                schedule.last_run.is_some()
            ))
            .collect::<Vec<_>>(),
        [
            ("audit", Some(START_MS + HOUR_MS), 1, false, false),
            ("release", Some(START_MS + 2 * HOUR_MS), 1, false, false)
        ]
    );
    assert_eq!(saved[0].spec, every(HOUR_MS, 3600));
    assert_eq!(after_restart, saved);
}

#[tokio::test]
async fn a_schedule_that_cannot_run_is_refused_when_it_is_saved() {
    let f = Fixture::new().await;
    let unknown_project = ScheduleSpec {
        project_id: "elsewhere".into(),
        ..once(HOUR_MS)
    };
    let blank_title = ScheduleSpec {
        title: "  ".into(),
        ..once(HOUR_MS)
    };
    let blank_ask = ScheduleSpec {
        ask: String::new(),
        ..once(HOUR_MS)
    };
    let ask_with_nul = ScheduleSpec {
        ask: "audit\0now".into(),
        ..once(HOUR_MS)
    };
    let oversized_ask = ScheduleSpec {
        ask: "a".repeat(8 * 1024 + 1),
        ..once(HOUR_MS)
    };
    let refused = [
        ("a/slash", once(HOUR_MS), "an id with a slash"),
        ("audit", unknown_project, "a project that is not registered"),
        ("audit", blank_title, "a blank title"),
        ("audit", blank_ask, "an empty ask"),
        ("audit", ask_with_nul, "an ask with a NUL"),
        ("audit", oversized_ask, "an ask over its limit"),
        ("audit", once(0), "a time that is not in the future"),
        (
            "audit",
            every(0, 3600),
            "a first time that is not in the future",
        ),
        ("audit", every(HOUR_MS, 59), "an interval under a minute"),
        (
            "audit",
            every(HOUR_MS, 31_536_001),
            "an interval over a year",
        ),
        (
            "audit",
            once(i64::MAX - START_MS),
            "a time beyond the calendar",
        ),
    ];

    for (id, spec, what) in refused {
        let outcome = f.asks.create(id.into(), spec).await;

        assert!(
            matches!(outcome, Err(ScheduleError::Invalid(_))),
            "{what}: {outcome:?}"
        );
    }
    assert!(f.asks.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_schedule_for_an_archived_project_is_refused() {
    let f = Fixture::new().await;
    f.sql()
        .execute(
            "INSERT INTO project_archives_v1 VALUES(?1,'fixture archive')",
            [PROJECT],
        )
        .unwrap();

    let outcome = f.asks.create("audit".into(), once(HOUR_MS)).await;

    assert!(
        matches!(outcome, Err(ScheduleError::Invalid(_))),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn a_schedule_whose_project_was_archived_starts_nothing_until_the_project_returns() {
    let f = Fixture::new().await;
    f.asks.create("audit".into(), once(HOUR_MS)).await.unwrap();
    f.sql()
        .execute(
            "INSERT INTO project_archives_v1 VALUES(?1,'fixture archive')",
            [PROJECT],
        )
        .unwrap();
    f.at(HOUR_MS);
    f.tick().await;
    let while_archived = f.runs();
    f.sql()
        .execute(
            "DELETE FROM project_archives_v1 WHERE project_id=?1",
            [PROJECT],
        )
        .unwrap();
    f.tick().await;
    f.tick().await;

    assert!(while_archived.is_empty(), "{while_archived:?}");
    assert_eq!(
        f.runs(),
        [("audit".to_owned(), START_MS + HOUR_MS, "waiting".to_owned())]
    );
}

#[tokio::test]
async fn saving_an_id_again_returns_the_saved_schedule_and_refuses_a_different_ask() {
    let f = Fixture::new().await;
    let saved = f.asks.create("audit".into(), once(HOUR_MS)).await.unwrap();

    let repeated = f.asks.create("audit".into(), once(HOUR_MS)).await;
    let different = f.asks.create("audit".into(), once(2 * HOUR_MS)).await;

    assert_eq!(repeated.unwrap(), saved);
    assert!(
        matches!(different, Err(ScheduleError::Conflict(_))),
        "{different:?}"
    );
    assert_eq!(f.asks.list().await.unwrap(), [saved]);
}

#[tokio::test]
async fn a_one_time_ask_runs_exactly_once_for_its_due_time_across_ticks_and_a_restart() {
    let f = Fixture::new().await;
    f.asks
        .create("release".into(), once(10 * MINUTE_MS))
        .await
        .unwrap();
    f.at(10 * MINUTE_MS - 1);
    f.tick().await;
    let before_its_time = f.runs();

    f.at(10 * MINUTE_MS);
    f.tick().await;
    f.tick().await;
    let at_its_time = f.runs();
    let listed = f.only().await;
    let f = f.restarted().await;
    f.at(3 * HOUR_MS);
    f.tick().await;
    f.tick().await;

    assert!(before_its_time.is_empty(), "{before_its_time:?}");
    assert_eq!(
        at_its_time,
        [(
            "release".to_owned(),
            START_MS + 10 * MINUTE_MS,
            "waiting".to_owned()
        )]
    );
    assert_eq!(listed.next_due_at_ms, None);
    let run = listed.last_run.unwrap();
    assert_eq!(
        (run.due_at_ms, run.state, run.missed_count),
        (START_MS + 10 * MINUTE_MS, RunState::Waiting, 0)
    );
    assert_eq!(f.runs(), at_its_time);
}

#[tokio::test]
async fn two_passes_racing_for_one_due_time_start_one_run() {
    let f = Fixture::new().await;
    f.asks
        .create("release".into(), once(HOUR_MS))
        .await
        .unwrap();
    f.at(HOUR_MS);

    let (first, second) = tokio::join!(f.asks.tick(), f.asks.tick());

    first.unwrap();
    second.unwrap();
    assert_eq!(f.runs().len(), 1, "{:?}", f.runs());
}

#[tokio::test]
async fn a_restart_after_missed_due_times_runs_once_and_records_which_were_missed() {
    let f = Fixture::new().await;
    f.asks
        .create("audit".into(), every(HOUR_MS, 3600))
        .await
        .unwrap();
    f.at(4 * HOUR_MS + 30 * MINUTE_MS);
    let f = f.restarted().await;

    f.tick().await;
    f.tick().await;

    assert_eq!(
        f.runs(),
        [(
            "audit".to_owned(),
            START_MS + 4 * HOUR_MS,
            "waiting".to_owned()
        )]
    );
    let listed = f.only().await;
    let run = listed.last_run.unwrap();
    assert_eq!(
        run.missed_due_at_ms,
        [1, 2, 3, 4].map(|hours| START_MS + hours * HOUR_MS)
    );
    assert_eq!(run.missed_count, 4);
    assert_eq!(listed.next_due_at_ms, Some(START_MS + 5 * HOUR_MS));
}

#[tokio::test]
async fn a_one_time_ask_missed_while_the_controller_was_down_runs_once_and_says_so() {
    let f = Fixture::new().await;
    f.asks
        .create("release".into(), once(10 * MINUTE_MS))
        .await
        .unwrap();
    f.at(3 * HOUR_MS);
    let f = f.restarted().await;

    f.tick().await;
    f.tick().await;

    assert_eq!(f.runs().len(), 1, "{:?}", f.runs());
    let run = f.only().await.last_run.unwrap();
    assert_eq!(run.due_at_ms, START_MS + 10 * MINUTE_MS);
    assert_eq!(run.missed_due_at_ms, [START_MS + 10 * MINUTE_MS]);
    assert_eq!(run.missed_count, 1);
}

#[tokio::test]
async fn a_due_time_reached_while_the_controller_runs_is_not_recorded_as_missed() {
    let f = Fixture::new().await;
    f.asks
        .create("audit".into(), every(HOUR_MS, 3600))
        .await
        .unwrap();
    f.at(HOUR_MS + 500);

    f.tick().await;

    let run = f.only().await.last_run.unwrap();
    assert_eq!(run.due_at_ms, START_MS + HOUR_MS);
    assert!(run.missed_due_at_ms.is_empty(), "{run:?}");
    assert_eq!(run.missed_count, 0);
}

#[tokio::test]
async fn a_long_outage_keeps_the_newest_missed_due_times_and_counts_them_all() {
    let f = Fixture::new().await;
    f.asks
        .create("audit".into(), every(MINUTE_MS, 60))
        .await
        .unwrap();
    f.at(1000 * MINUTE_MS + 30_000);
    let f = f.restarted().await;

    f.tick().await;

    assert_eq!(f.runs().len(), 1);
    let run = f.only().await.last_run.unwrap();
    assert_eq!(run.due_at_ms, START_MS + 1000 * MINUTE_MS);
    assert_eq!(run.missed_count, 1000);
    assert_eq!(run.missed_due_at_ms.len(), 32);
    assert_eq!(
        run.missed_due_at_ms.first().copied(),
        Some(START_MS + 969 * MINUTE_MS)
    );
    assert_eq!(
        run.missed_due_at_ms.last().copied(),
        Some(START_MS + 1000 * MINUTE_MS)
    );
}

#[tokio::test]
async fn a_run_that_has_not_ended_is_not_started_again_at_the_next_due_time() {
    let f = Fixture::new().await;
    f.asks
        .create("audit".into(), every(HOUR_MS, 3600))
        .await
        .unwrap();
    f.at(HOUR_MS);
    f.tick().await;

    f.at(2 * HOUR_MS);
    f.tick().await;
    f.at(3 * HOUR_MS);
    f.tick().await;

    assert_eq!(
        f.runs(),
        [("audit".to_owned(), START_MS + HOUR_MS, "waiting".to_owned())]
    );
}

#[tokio::test]
async fn pausing_withdraws_an_ask_not_yet_handed_over_and_resuming_starts_at_the_next_due_time() {
    let f = Fixture::new().await;
    f.asks
        .create("audit".into(), every(HOUR_MS, 3600))
        .await
        .unwrap();
    f.at(HOUR_MS);
    f.tick().await;

    let paused = f.asks.pause("audit").await.unwrap();
    f.at(5 * HOUR_MS + 1);
    f.tick().await;
    let runs_while_paused = f.runs();
    let resumed = f.asks.resume("audit").await.unwrap();
    f.tick().await;
    let runs_after_resume = f.runs();
    f.at(6 * HOUR_MS);
    f.tick().await;

    assert!(paused.is_paused);
    assert_eq!(paused.last_run.unwrap().state, RunState::Withdrawn);
    assert_eq!(
        runs_while_paused,
        [(
            "audit".to_owned(),
            START_MS + HOUR_MS,
            "withdrawn".to_owned()
        )]
    );
    assert!(!resumed.is_paused);
    assert_eq!(resumed.next_due_at_ms, Some(START_MS + 6 * HOUR_MS));
    assert_eq!(runs_after_resume, runs_while_paused);
    let run = f.only().await.last_run.unwrap();
    assert_eq!(
        (run.due_at_ms, run.state, run.missed_count),
        (START_MS + 6 * HOUR_MS, RunState::Waiting, 0)
    );
    assert_eq!(f.runs().len(), 2);
}

#[tokio::test]
async fn resuming_a_one_time_ask_whose_time_passed_is_refused_and_it_stays_paused() {
    let f = Fixture::new().await;
    f.asks
        .create("release".into(), once(HOUR_MS))
        .await
        .unwrap();
    f.asks.pause("release").await.unwrap();
    f.at(2 * HOUR_MS);

    let outcome = f.asks.resume("release").await;
    f.tick().await;

    assert!(
        matches!(outcome, Err(ScheduleError::Conflict(_))),
        "{outcome:?}"
    );
    assert!(f.only().await.is_paused);
    assert!(f.runs().is_empty());
}

#[tokio::test]
async fn resuming_a_one_time_ask_withdrawn_after_its_time_is_refused_until_it_has_a_new_time() {
    let f = Fixture::new().await;
    f.asks
        .create("release".into(), once(HOUR_MS))
        .await
        .unwrap();
    f.at(HOUR_MS);
    f.tick().await;
    let paused = f.asks.pause("release").await.unwrap();

    let outcome = f.asks.resume("release").await;
    let still_paused = f.only().await.is_paused;
    let retimed = f
        .asks
        .edit("release", paused.revision, once(3 * HOUR_MS))
        .await
        .unwrap();
    let resumed = f.asks.resume("release").await.unwrap();
    f.at(3 * HOUR_MS);
    f.tick().await;

    assert!(
        matches!(outcome, Err(ScheduleError::Conflict(_))),
        "{outcome:?}"
    );
    assert!(still_paused);
    assert!(retimed.is_paused);
    assert_eq!(resumed.next_due_at_ms, Some(START_MS + 3 * HOUR_MS));
    assert_eq!(
        f.runs(),
        [
            (
                "release".to_owned(),
                START_MS + HOUR_MS,
                "withdrawn".to_owned()
            ),
            (
                "release".to_owned(),
                START_MS + 3 * HOUR_MS,
                "waiting".to_owned()
            )
        ]
    );
}

#[tokio::test]
async fn an_edit_replaces_the_ask_and_its_times_and_a_stale_edit_is_refused() {
    let f = Fixture::new().await;
    f.asks
        .create("audit".into(), every(HOUR_MS, 3600))
        .await
        .unwrap();
    let rewritten = ScheduleSpec {
        title: "Release notes".into(),
        ask: "Draft the release notes.".into(),
        ..once(3 * HOUR_MS)
    };

    let edited = f.asks.edit("audit", 1, rewritten.clone()).await.unwrap();
    let stale = f.asks.edit("audit", 1, every(HOUR_MS, 7200)).await;
    let invalid = f.asks.edit("audit", 2, every(HOUR_MS, 1)).await;
    let unknown = f.asks.edit("absent", 1, once(HOUR_MS)).await;

    assert_eq!(edited.spec, rewritten);
    assert_eq!(edited.revision, 2);
    assert_eq!(edited.next_due_at_ms, Some(START_MS + 3 * HOUR_MS));
    assert!(
        matches!(stale, Err(ScheduleError::Conflict(_))),
        "{stale:?}"
    );
    assert!(
        matches!(invalid, Err(ScheduleError::Invalid(_))),
        "{invalid:?}"
    );
    assert!(
        matches!(unknown, Err(ScheduleError::NotFound(_))),
        "{unknown:?}"
    );
    assert_eq!(f.only().await, edited);
}

#[tokio::test]
async fn an_edit_that_keeps_the_times_keeps_the_next_due_time_and_starts_nothing() {
    let f = Fixture::new().await;
    f.asks
        .create("audit".into(), every(HOUR_MS, 3600))
        .await
        .unwrap();
    f.at(HOUR_MS);
    f.tick().await;
    f.at(HOUR_MS + 30 * MINUTE_MS);
    let retitled = ScheduleSpec {
        title: "Weekly audit".into(),
        ..every(HOUR_MS, 3600)
    };

    let edited = f.asks.edit("audit", 1, retitled).await.unwrap();
    f.tick().await;

    assert_eq!(edited.next_due_at_ms, Some(START_MS + 2 * HOUR_MS));
    assert_eq!(edited.spec.title, "Weekly audit");
    assert_eq!(f.runs().len(), 1);
}

#[tokio::test]
async fn a_deleted_schedule_never_runs_and_takes_its_waiting_ask_with_it() {
    let f = Fixture::new().await;
    f.asks
        .create("release".into(), once(HOUR_MS))
        .await
        .unwrap();
    f.asks
        .create("audit".into(), every(HOUR_MS, 3600))
        .await
        .unwrap();
    f.at(HOUR_MS);
    f.asks.delete("release").await.unwrap();
    f.tick().await;

    let deleted = f.asks.delete("audit").await.unwrap();
    f.at(4 * HOUR_MS);
    f.tick().await;
    let again = f.asks.delete("audit").await;

    assert!(!deleted.is_run_in_progress);
    assert!(f.asks.list().await.unwrap().is_empty());
    assert!(f.runs().is_empty(), "{:?}", f.runs());
    assert!(
        matches!(again, Err(ScheduleError::NotFound(_))),
        "{again:?}"
    );
}

#[tokio::test]
async fn pausing_or_resuming_a_schedule_that_does_not_exist_is_not_found() {
    let f = Fixture::new().await;

    let paused = f.asks.pause("absent").await;
    let resumed = f.asks.resume("absent").await;

    assert!(
        matches!(paused, Err(ScheduleError::NotFound(_))),
        "{paused:?}"
    );
    assert!(
        matches!(resumed, Err(ScheduleError::NotFound(_))),
        "{resumed:?}"
    );
}

#[tokio::test]
async fn pausing_twice_and_resuming_twice_change_nothing_the_second_time() {
    let f = Fixture::new().await;
    f.asks
        .create("audit".into(), every(HOUR_MS, 3600))
        .await
        .unwrap();

    let paused = f.asks.pause("audit").await.unwrap();
    let paused_again = f.asks.pause("audit").await.unwrap();
    let resumed = f.asks.resume("audit").await.unwrap();
    let resumed_again = f.asks.resume("audit").await.unwrap();

    assert_eq!(paused_again, paused);
    assert_eq!(resumed_again, resumed);
    assert_eq!(resumed.next_due_at_ms, Some(START_MS + HOUR_MS));
}

async fn steps_of_passes_with_schedules_not_due(count: usize) -> (u64, u64) {
    let f = Fixture::new().await;
    for number in 0..count {
        f.asks
            .create(
                format!("later-{number}"),
                every(24 * HOUR_MS + number as i64 * MINUTE_MS, 3600),
            )
            .await
            .unwrap();
    }
    f.asks.create("due".into(), once(HOUR_MS)).await.unwrap();
    f.at(HOUR_MS);

    let before = f.store.steps();
    f.tick().await;
    let starting_one_run = f.store.steps() - before;
    assert_eq!(f.runs().len(), 1);
    f.at(2 * HOUR_MS);
    let before = f.store.steps();
    f.tick().await;
    (starting_one_run, f.store.steps() - before)
}

#[tokio::test]
async fn a_pass_does_the_same_work_with_ten_or_nine_hundred_schedules_that_are_not_due() {
    let few = steps_of_passes_with_schedules_not_due(10).await;
    let many = steps_of_passes_with_schedules_not_due(900).await;

    assert_eq!(
        many, few,
        "SQLite steps of a pass that starts one run, then of a pass with nothing due"
    );
}

#[tokio::test]
async fn a_pass_with_nothing_due_commits_no_write() {
    let f = Fixture::new().await;
    f.asks
        .create("audit".into(), every(HOUR_MS, 3600))
        .await
        .unwrap();
    let observer = f.sql();
    let committed_writes = || -> i64 {
        observer
            .query_row("PRAGMA data_version", [], |row| row.get(0))
            .unwrap()
    };
    let before = committed_writes();

    f.tick().await;
    f.tick().await;

    assert_eq!(committed_writes(), before);
}
