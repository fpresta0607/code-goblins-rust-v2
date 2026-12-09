use crate::{fixture::StageFixture, keyrings::TestKeyring};
use goblins_core::tasks::{ResumeTask, TaskState, TaskStepKind};
use rusqlite::{Connection, params};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

async fn fixture(keyring: &Arc<TestKeyring>) -> StageFixture {
    StageFixture::with_keyring(
        &[("README.md", "fixture\n")],
        &[("README.md", "other\n")],
        Some(keyring.clone()),
    )
    .await
}

fn is_packed(f: &StageFixture, task: &str) -> bool {
    f.stored(task)["actions"][0]["turn"]["text"]
        .as_str()
        .is_some_and(|text| text.contains("Project context "))
}

fn resume() -> ResumeTask {
    ResumeTask {
        instruction: None,
        reset_repair_budget: false,
    }
}

fn packed_rows(f: &StageFixture, task: &str) -> i64 {
    Connection::open(&f.database)
        .unwrap()
        .query_row(
            "SELECT count(*) FROM context_packs_v1 WHERE task_id=?1",
            [task],
            |row| row.get(0),
        )
        .unwrap()
}

fn stored_edit(f: &StageFixture, task: &str, path: &str, value: &str) {
    Connection::open(&f.database)
        .unwrap()
        .execute(
            "UPDATE autonomous_tasks_v1 SET stored=json_set(stored,?2,?3) WHERE id=?1",
            params![task, path, value],
        )
        .unwrap();
}

async fn tick_while_held(f: &StageFixture, keyring: &TestKeyring, during: impl AsyncFnOnce()) {
    keyring.hold();
    let tasks = f.tasks.clone();
    let ticking = tokio::spawn(async move { tasks.tick().await });
    tokio::time::timeout(Duration::from_secs(20), keyring.entered.notified())
        .await
        .expect("the pack never read the key store");
    during().await;
    keyring.open();
    ticking.await.unwrap().unwrap();
    f.tasks.finish_context_builds().await.unwrap();
}

async fn settle(f: &StageFixture) {
    f.tasks.tick().await.unwrap();
    f.tasks.finish_context_builds().await.unwrap();
}

#[tokio::test]
async fn a_failed_pack_build_is_built_again_on_resume_and_adds_no_gate() {
    let keyring = TestKeyring::new();
    keyring.locked.store(true, Ordering::SeqCst);
    let f = fixture(&keyring).await;
    f.tasks
        .create(f.request("locked", "Build the project", "Build it."))
        .await
        .unwrap();
    settle(&f).await;
    let failed = f.tasks.get("locked").await.unwrap();

    let with_instruction = f
        .tasks
        .resume(
            "locked",
            ResumeTask {
                instruction: Some("Try another way.".into()),
                reset_repair_budget: false,
            },
        )
        .await;
    keyring.locked.store(false, Ordering::SeqCst);
    let resumed = f.tasks.resume("locked", resume()).await.unwrap();
    settle(&f).await;
    let after = f.tasks.get("locked").await.unwrap();

    assert_eq!(failed.state, TaskState::NeedsAttention);
    assert!(
        failed
            .last_error
            .as_deref()
            .is_some_and(|error| error.contains("context pack")),
        "{:?}",
        failed.last_error
    );
    assert!(with_instruction.is_err());
    assert_eq!(resumed.state, TaskState::Planning);
    assert_eq!(resumed.steps.len(), 1);
    assert_eq!(after.steps.len(), 1, "{:?}", after.last_error);
    assert_eq!(after.steps[0].kind, TaskStepKind::Plan);
    assert!(f.prompt("locked", 0).contains("Project context "));
}

#[tokio::test]
async fn an_oversize_prompt_stops_the_stage_and_resume_adds_no_gate() {
    let keyring = TestKeyring::new();
    let f = fixture(&keyring).await;
    f.hold_key().await;
    f.tasks
        .create(f.request("oversize", "Build the project", "Build it."))
        .await
        .unwrap();
    let crowded = "x".repeat(256 * 1024 - 64);

    tick_while_held(&f, &keyring, async || {
        stored_edit(&f, "oversize", "$.actions[0].turn.text", &crowded)
    })
    .await;
    let stopped = f.tasks.get("oversize").await.unwrap();
    let resumed = f.tasks.resume("oversize", resume()).await.unwrap();
    settle(&f).await;
    let again = f.tasks.get("oversize").await.unwrap();

    assert_eq!(stopped.state, TaskState::NeedsAttention);
    assert!(
        stopped
            .last_error
            .as_deref()
            .is_some_and(|error| error.contains("prompt limit"))
    );
    assert_eq!(resumed.steps.len(), 1);
    assert_eq!(again.state, TaskState::NeedsAttention);
    assert_eq!(again.steps.len(), 1);
    let stage_chat = again.steps[0].chat_id.clone().unwrap();
    assert!(f.chats.status(&stage_chat).await.is_err());
}

#[tokio::test]
async fn cancelling_a_task_while_its_pack_builds_sends_no_pack() {
    let keyring = TestKeyring::new();
    let f = fixture(&keyring).await;
    f.hold_key().await;
    f.tasks
        .create(f.request("cancelled", "Build the project", "Build it."))
        .await
        .unwrap();

    tick_while_held(&f, &keyring, async || {
        f.tasks.cancel("cancelled").await.unwrap();
    })
    .await;
    settle(&f).await;
    let cancelled = f.tasks.get("cancelled").await.unwrap();

    assert_eq!(cancelled.state, TaskState::Cancelled);
    assert!(!f.prompt("cancelled", 0).contains("Project context "));
    assert_eq!(packed_rows(&f, "cancelled"), 0);
}

#[tokio::test]
async fn a_pack_built_for_an_older_order_is_never_attached() {
    let keyring = TestKeyring::new();
    let f = fixture(&keyring).await;
    f.hold_key().await;
    f.tasks
        .create(f.request("stale", "Build the project", "Build it."))
        .await
        .unwrap();

    tick_while_held(&f, &keyring, async || {
        stored_edit(
            &f,
            "stale",
            "$.actions[0].pack.query",
            "Build the project again",
        )
    })
    .await;
    let after_stale = f.prompt("stale", 0);
    settle(&f).await;

    assert!(!after_stale.contains("Project context "));
    assert!(f.prompt("stale", 0).contains("Project context "));
    assert_eq!(packed_rows(&f, "stale"), 1);
}

#[tokio::test]
async fn a_slow_pack_build_holds_up_only_its_own_task() {
    let keyring = TestKeyring::new();
    let f = fixture(&keyring).await;
    f.hold_key().await;
    for id in ["slow", "quick"] {
        f.tasks
            .create(f.request(id, "Build the project", "Build it."))
            .await
            .unwrap();
    }
    keyring.hold();
    let tasks = f.tasks.clone();
    let ticking = tokio::spawn(async move { tasks.tick().await });
    tokio::time::timeout(Duration::from_secs(20), keyring.entered.notified())
        .await
        .expect("the pack never read the key store");

    let quick = tokio::time::timeout(Duration::from_secs(10), async {
        while !is_packed(&f, "quick") {
            f.tasks.tick().await.unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    let slow_was_waiting = !is_packed(&f, "slow");
    keyring.open();
    ticking.await.unwrap().unwrap();
    f.tasks.finish_context_builds().await.unwrap();

    assert!(quick.is_ok(), "the quick task waited for the slow pack");
    assert!(is_packed(&f, "slow"));
    assert!(slow_was_waiting);
}
