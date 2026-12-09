use crate::fixture::StageFixture;
use goblins_core::projects::{NoteWriter, WriteContext};
use serde_json::json;

fn owners(id: &str, body: &str, expected: Option<i64>, pinned: Option<bool>) -> WriteContext {
    WriteContext {
        id: id.into(),
        title: format!("{id} title"),
        body: body.into(),
        expected_updated_at_ms: expected,
        pinned,
    }
}

#[tokio::test]
async fn a_pinned_note_changes_only_by_the_owner() {
    let f = StageFixture::new(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;
    let first = f
        .planning("first", "First task", "Do the first thing.")
        .await;
    let second = f
        .planning("second", "Second task", "Do the second thing.")
        .await;
    let first_stage = f.stage_scope(&first);
    let second_stage = f.stage_scope(&second);
    let ceo = f.ceo().await;
    let written = f
        .tool(
            &first_stage,
            "goblins_context_write",
            json!({"id":"agent-first","title":"First","body":"Written by the first task."}),
        )
        .await
        .unwrap();
    let theirs = f
        .tool(
            &second_stage,
            "goblins_context_write",
            json!({"id":"agent-second","title":"Second","body":"Written by the second task."}),
        )
        .await
        .unwrap();
    let mut pin = owners(
        "agent-first",
        "Written by the first task.",
        written["entry"]["updated_at_ms"].as_i64(),
        Some(true),
    );
    pin.title = "First".into();
    let pinned = f
        .projects
        .put_context("source", pin, NoteWriter::Owner)
        .await
        .unwrap();

    let mut refusals = Vec::new();
    for scope in [&second_stage, &first_stage, &ceo] {
        refusals.push(
            f.tool(
                scope,
                "goblins_context_write",
                json!({"id":"agent-first","title":"First","body":"Replaced.","expected_updated_at_ms":pinned.updated_at_ms}),
            )
            .await,
        );
    }
    let across_tasks = f
        .tool(
            &first_stage,
            "goblins_context_write",
            json!({"id":"agent-second","title":"Second","body":"Taken over.","expected_updated_at_ms":theirs["entry"]["updated_at_ms"]}),
        )
        .await;
    let notes = f.projects.context("source").await.unwrap();
    let owner_edit = f
        .projects
        .put_context(
            "source",
            owners(
                "agent-first",
                "The owner's own words.",
                Some(pinned.updated_at_ms),
                None,
            ),
            NoteWriter::Owner,
        )
        .await
        .unwrap();

    assert!(pinned.pinned);
    for refusal in refusals {
        let refusal = refusal.unwrap_err().to_string();
        assert!(
            refusal.contains("the owner must unpin it first"),
            "{refusal}"
        );
    }
    let refusal = across_tasks.unwrap_err().to_string();
    assert!(
        refusal.contains("belongs to another goblin's task or session"),
        "{refusal}"
    );
    let body_of = |id: &str| {
        notes
            .iter()
            .find(|note| note.id == id)
            .map(|note| note.body.clone())
            .unwrap()
    };
    assert_eq!(body_of("agent-first"), "Written by the first task.");
    assert_eq!(body_of("agent-second"), "Written by the second task.");
    assert!(owner_edit.pinned);
    assert_eq!(owner_edit.body, "The owner's own words.");
}
