use crate::{fixture::StageFixture, keyrings::TestKeyring};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use goblins_core::{
    environment::{Scope, VariableWrite, WrittenValue},
    projects::{NoteWriter, WriteContext},
    secrets::SecretValue,
};
use serde_json::json;
use std::sync::atomic::Ordering;

fn percent(value: &str, upper: bool) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            _ if upper => format!("%{byte:02X}"),
            _ => format!("%{byte:02x}"),
        })
        .collect()
}

fn forms(value: &str) -> Vec<String> {
    let quoted = serde_json::to_string(value).unwrap();
    vec![
        value.to_owned(),
        quoted[1..quoted.len() - 1].to_owned(),
        percent(value, true),
        percent(value, false),
        hex::encode(value),
        hex::encode_upper(value),
        STANDARD.encode(value),
        URL_SAFE_NO_PAD.encode(value),
    ]
}

async fn hold_project_secret(f: &StageFixture, project: &str, name: &str, value: &str) {
    f.environment
        .set_variable(
            &Scope::Project(project.into()),
            name,
            VariableWrite {
                is_secret: true,
                value: Some(WrittenValue::Secret(
                    SecretValue::new(value.into()).unwrap(),
                )),
                agent_ids: Vec::new(),
            },
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn every_form_the_scrubber_knows_is_refused_on_write() {
    let f = StageFixture::new(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;
    let key = f.hold_key().await;
    let passphrase = format!(
        "pass \"word\"/{}+{}=",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    hold_project_secret(&f, "source", "CACHE_PASSPHRASE", &passphrase).await;

    let mut accepted = Vec::new();
    for (index, form) in forms(&key)
        .into_iter()
        .chain(forms(&passphrase))
        .enumerate()
    {
        let written = f
            .tasks
            .write_note(
                "source",
                WriteContext {
                    id: format!("form-{index}"),
                    title: "Cache".into(),
                    body: format!("Token {form} here."),
                    expected_updated_at_ms: None,
                    pinned: None,
                },
                NoteWriter::Owner,
            )
            .await;
        if written.is_ok() {
            accepted.push(index);
        }
    }

    assert!(accepted.is_empty(), "forms written: {accepted:?}");
}

#[tokio::test]
async fn a_project_secret_and_a_short_secret_are_refused_but_another_projects_is_not() {
    let f = StageFixture::new(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;
    let project = format!("proj{}", uuid::Uuid::new_v4().simple());
    let other = format!("othr{}", uuid::Uuid::new_v4().simple());
    hold_project_secret(&f, "source", "CACHE_TOKEN", &project).await;
    hold_project_secret(&f, "source", "CACHE_PIN", "q7Zx").await;
    hold_project_secret(&f, "other", "OTHER_TOKEN", &other).await;
    let writer = f.session("writer", "source").await;
    let write = |body: String| {
        f.tool(
            &writer,
            "goblins_context_write",
            json!({"id":"agent-held","title":"Cache","body":body}),
        )
    };

    let with_project = write(format!("Token {project}.")).await;
    let with_short = write("The pin is q7Zx.".into()).await;
    let with_other = write(format!("Token {other}.")).await;

    assert!(with_project.is_err());
    assert!(with_short.is_err());
    assert!(with_other.is_ok(), "{with_other:?}");
}

#[tokio::test]
async fn a_locked_keyring_refuses_notes_and_context_reads() {
    let keyring = TestKeyring::new();
    let f = StageFixture::with_keyring(
        &[("README.md", "fixture\n")],
        &[("README.md", "other\n")],
        Some(keyring.clone()),
    )
    .await;
    let reader = f.session("reader", "source").await;
    keyring.locked.store(true, Ordering::SeqCst);

    let written = f
        .tool(
            &reader,
            "goblins_context_write",
            json!({"id":"agent-locked","title":"Cache","body":"The cache index."}),
        )
        .await;
    let listed = f.tool(&reader, "goblins_context_list", json!({})).await;
    let packed = f
        .tool(&reader, "goblins_context_pack", json!({"query":"cache"}))
        .await;

    assert!(written.is_err());
    assert!(listed.is_err());
    assert!(packed.is_err());
    assert!(f.projects.context("source").await.unwrap().is_empty());
}

#[tokio::test]
async fn the_held_set_follows_a_saved_and_a_removed_key() {
    let f = StageFixture::new(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;
    let writer = f.session("writer", "source").await;
    let write = |id: &str, body: String| {
        f.tool(
            &writer,
            "goblins_context_write",
            json!({"id":id,"title":"Cache","body":body}),
        )
    };
    write("agent-before", "Nothing held yet.".into())
        .await
        .unwrap();

    let key = f.hold_key().await;
    let after_save = write("agent-before", format!("Token {key}.")).await;
    f.environment.remove_key("openrouter").await.unwrap();
    let stored = f.projects.context("source").await.unwrap().remove(0);
    let after_removal = f
        .tool(
            &writer,
            "goblins_context_write",
            json!({"id":"agent-before","title":"Cache","body":format!("Token {key}."),"expected_updated_at_ms":stored.updated_at_ms}),
        )
        .await;

    assert!(after_save.is_err());
    assert!(after_removal.is_ok(), "{after_removal:?}");
}

#[tokio::test]
async fn an_engine_without_a_secret_store_refuses_context_instead_of_scrubbing_nothing() {
    let f =
        StageFixture::detached(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;
    let reader = f.session("reader", "source").await;

    let listed = f.tool(&reader, "goblins_context_list", json!({})).await;
    f.tasks
        .create(f.request("detached", "Build the project", "Build it."))
        .await
        .unwrap();
    f.tasks.tick().await.unwrap();
    f.tasks.finish_context_builds().await.unwrap();
    let task = f.tasks.get("detached").await.unwrap();

    assert!(listed.unwrap_err().to_string().contains("no secret store"),);
    assert_eq!(task.state, goblins_core::tasks::TaskState::NeedsAttention);
    assert!(
        task.last_error
            .as_deref()
            .is_some_and(|error| error.contains("no secret store")),
        "{:?}",
        task.last_error
    );
}

#[tokio::test]
async fn the_ceo_is_refused_before_a_note_is_removed_when_the_keyring_is_locked() {
    let keyring = TestKeyring::new();
    let f = StageFixture::with_keyring(
        &[("README.md", "fixture\n")],
        &[("README.md", "other\n")],
        Some(keyring.clone()),
    )
    .await;
    let ceo = f.ceo().await;
    f.projects
        .put_context(
            "source",
            WriteContext {
                id: "agent-kept".into(),
                title: "Kept".into(),
                body: "A goblin's note.".into(),
                expected_updated_at_ms: None,
                pinned: None,
            },
            NoteWriter::Agent {
                task_id: Some("finished".into()),
                chat_id: "goblin".into(),
                goblin: None,
            },
        )
        .await
        .unwrap();
    keyring.locked.store(true, Ordering::SeqCst);

    let removed = f
        .tool(&ceo, "goblins_context_remove", json!({"id":"agent-kept"}))
        .await;

    assert!(removed.is_err());
    assert_eq!(f.projects.context("source").await.unwrap().len(), 1);
}
