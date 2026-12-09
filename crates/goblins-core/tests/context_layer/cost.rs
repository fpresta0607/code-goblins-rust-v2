use crate::fixture::{StageFixture, git};
use goblins_core::projects::{NoteWriter, WriteContext};
use goblins_core::{
    secrets::{Keyring, KeyringFuture, KeyringState, SecretAddress, SecretValue, StoredSecret},
    tasks::TaskState,
};
use serde_json::json;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;

struct HeldOpenKeyring {
    entered: Notify,
    release: Notify,
    released: AtomicBool,
}

impl Keyring for HeldOpenKeyring {
    fn state(&self) -> KeyringFuture<'_, KeyringState> {
        Box::pin(async { Ok(KeyringState::Available) })
    }

    fn find<'a>(&'a self, _: &'a SecretAddress) -> KeyringFuture<'a, Option<StoredSecret>> {
        Box::pin(async { Ok(Some(StoredSecret { modified_ms: None })) })
    }

    fn read<'a>(&'a self, _: &'a SecretAddress) -> KeyringFuture<'a, Option<SecretValue>> {
        Box::pin(async move {
            if !self.released.load(Ordering::SeqCst) {
                self.entered.notify_one();
                self.release.notified().await;
            }
            Ok(Some(
                SecretValue::new(format!("held{}", uuid::Uuid::new_v4().simple())).unwrap(),
            ))
        })
    }

    fn write<'a>(&'a self, _: &'a SecretAddress, _: &'a SecretValue) -> KeyringFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn delete<'a>(&'a self, _: &'a SecretAddress) -> KeyringFuture<'a, bool> {
        Box::pin(async { Ok(false) })
    }

    fn addresses(&self) -> KeyringFuture<'_, Vec<SecretAddress>> {
        Box::pin(async { Ok(vec![SecretAddress::provider("openrouter")]) })
    }
}

#[tokio::test]
async fn cancelling_another_task_never_waits_for_a_context_pack() {
    let keyring = Arc::new(HeldOpenKeyring {
        entered: Notify::new(),
        release: Notify::new(),
        released: AtomicBool::new(false),
    });
    let f = StageFixture::with_keyring(
        &[("README.md", "fixture\n")],
        &[("README.md", "other\n")],
        Some(keyring.clone()),
    )
    .await;
    f.tasks
        .create(f.request("packing", "Build the project", "Build it."))
        .await
        .unwrap();
    f.tasks
        .create(f.request("waiting", "Test the project", "Test it."))
        .await
        .unwrap();
    let tasks = f.tasks.clone();
    let ticking = tokio::spawn(async move { tasks.tick().await });

    let building = tokio::time::timeout(Duration::from_secs(20), keyring.entered.notified()).await;
    let cancelled = tokio::time::timeout(Duration::from_secs(5), f.tasks.cancel("waiting")).await;
    let tick_was_still_building = !ticking.is_finished();
    keyring.released.store(true, Ordering::SeqCst);
    keyring.release.notify_one();
    ticking.await.unwrap().unwrap();

    assert!(building.is_ok(), "the pack never read the key store");
    let cancelled = cancelled
        .expect("cancel waited for the pack of another task")
        .unwrap();
    assert_eq!(cancelled.state, TaskState::Cancelled);
    assert!(tick_was_still_building);
    let packed = f.tasks.get("packing").await.unwrap();
    assert_eq!(packed.steps.len(), 1, "{:?}", packed.last_error);
    assert!(f.prompt("packing", 0).contains("Project context "));
}

#[tokio::test]
async fn a_session_that_asks_for_context_too_often_is_told_to_wait() {
    let f = StageFixture::new(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;
    let busy = f.session("busy", "source").await;
    let calm = f.session("calm", "source").await;
    let mut answered = 0;
    let mut refusal = None;
    for _ in 0..200 {
        match f.tool(&busy, "goblins_context_list", json!({})).await {
            Ok(_) => answered += 1,
            Err(error) => {
                refusal = Some(error.to_string());
                break;
            }
        }
    }

    let refusal = refusal.expect("a session asked for context without limit");
    assert!(refusal.contains("asked for context"), "{refusal}");
    assert!(answered >= 10);
    assert!(
        f.tool(&calm, "goblins_context_list", json!({}))
            .await
            .is_ok()
    );
}

async fn git_reads_to_start_a_stage_behind(count: usize) -> u64 {
    let f = StageFixture::new(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;
    let notes = f.source.join(".goblins/notes");
    std::fs::create_dir_all(&notes).unwrap();
    let largest_committed = "Build the project and check it. ".repeat(2048);
    for index in 0..count {
        std::fs::write(
            notes.join(format!("note-{index:02}.md")),
            &largest_committed[..64 * 1024],
        )
        .unwrap();
        f.projects
            .put_context(
                "source",
                WriteContext {
                    id: format!("owner-{index:02}"),
                    title: "Build".into(),
                    body: "Build the project and check it. ".repeat(16 * 1024),
                    expected_updated_at_ms: None,
                    pinned: None,
                },
                NoteWriter::Owner,
            )
            .await
            .unwrap();
    }
    git(&f.source, &["add", "--", ".goblins"]);
    git(&f.source, &["commit", "-qm", "notes of the largest size"]);
    let before = f.projects.git_reads();
    f.planning("costly", "Build the project", "Build it and check it.")
        .await;
    assert!(
        f.prompt("costly", 0)
            .contains("Left out for the estimated budget")
    );
    f.projects.git_reads() - before
}

#[tokio::test]
async fn a_stage_start_reads_git_as_often_behind_eight_notes_as_behind_sixty_four() {
    let few = git_reads_to_start_a_stage_behind(8).await;
    let many = git_reads_to_start_a_stage_behind(64).await;

    assert_eq!(few, many);
    assert!(few <= 4, "{few}");
}
