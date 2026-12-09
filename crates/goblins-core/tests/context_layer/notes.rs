use crate::fixture::{StageFixture, commit, git};
use goblins_core::projects::{MAX_NOTES, NoteAuthor, NoteWriter, WriteContext};
use serde_json::json;

fn note(id: &str, body: &str) -> WriteContext {
    WriteContext {
        id: id.into(),
        title: format!("{id} title"),
        body: body.into(),
        expected_updated_at_ms: None,
        pinned: None,
    }
}

fn goblin_of(task: &str) -> NoteWriter {
    NoteWriter::Agent {
        task_id: Some(task.into()),
        chat_id: format!("{task}-chat"),
        goblin: Some("Pip".into()),
    }
}

#[tokio::test]
async fn agent_notes_are_marked_capped_and_one_per_task() {
    let f = StageFixture::new(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;

    let first = f
        .projects
        .put_context(
            "source",
            note("agent-first", "Run make check."),
            goblin_of("task-a"),
        )
        .await
        .unwrap();
    let second_for_the_same_task = f
        .projects
        .put_context(
            "source",
            note("agent-second", "Another."),
            goblin_of("task-a"),
        )
        .await;
    let mut update = note("agent-first", "Run make check, then make lint.");
    update.expected_updated_at_ms = Some(first.updated_at_ms);
    let updated = f
        .projects
        .put_context("source", update, goblin_of("task-a"))
        .await
        .unwrap();
    let owners = f
        .projects
        .put_context("source", note("rules", "Owner rules."), NoteWriter::Owner)
        .await
        .unwrap();
    let mut over_the_owner = note("rules", "Replaced by a goblin.");
    over_the_owner.expected_updated_at_ms = Some(owners.updated_at_ms);
    let goblin_over_the_owner = f
        .projects
        .put_context("source", over_the_owner, goblin_of("task-b"))
        .await;
    let mut pinned_by_a_goblin = note("agent-pin", "Pin me.");
    pinned_by_a_goblin.pinned = Some(true);
    let goblin_pinning = f
        .projects
        .put_context("source", pinned_by_a_goblin, goblin_of("task-c"))
        .await;
    let mut pin = note("agent-first", "Run make check, then make lint.");
    pin.pinned = Some(true);
    pin.expected_updated_at_ms = Some(updated.updated_at_ms);
    let pinned = f
        .projects
        .put_context("source", pin, NoteWriter::Owner)
        .await
        .unwrap();
    for index in 0..MAX_NOTES - 1 {
        f.projects
            .put_context(
                "source",
                note(&format!("agent-{index:03}"), "Filler."),
                goblin_of(&format!("filler-{index:03}")),
            )
            .await
            .unwrap();
    }
    let past_the_cap = f
        .projects
        .put_context(
            "source",
            note("agent-late", "One too many."),
            goblin_of("task-late"),
        )
        .await;
    let other_project = f
        .projects
        .put_context(
            "other",
            note("agent-late", "Another project."),
            goblin_of("task-late"),
        )
        .await;

    assert_eq!(first.author, NoteAuthor::Agent);
    assert_eq!(first.task_id.as_deref(), Some("task-a"));
    assert_eq!(first.goblin.as_deref(), Some("Pip"));
    assert_eq!(first.origin, "local");
    assert_eq!(first.sha256.len(), 64);
    let refusal = second_for_the_same_task.unwrap_err().to_string();
    assert!(
        refusal.contains("already keeps its note as agent-first"),
        "{refusal}"
    );
    assert_eq!(updated.body, "Run make check, then make lint.");
    assert_eq!(owners.author, NoteAuthor::Owner);
    assert!(
        goblin_over_the_owner
            .unwrap_err()
            .to_string()
            .contains("belongs to the owner")
    );
    assert!(
        goblin_pinning
            .unwrap_err()
            .to_string()
            .contains("only the owner pins")
    );
    assert!(pinned.pinned);
    assert_eq!(pinned.author, NoteAuthor::Agent);
    assert_eq!(pinned.task_id.as_deref(), Some("task-a"));
    let refusal = past_the_cap.unwrap_err().to_string();
    assert!(refusal.contains("agent-000,"), "{refusal}");
    assert!(!refusal.contains("title"), "{refusal}");
    assert!(refusal.contains("agent-004"), "{refusal}");
    assert!(!refusal.contains("agent-005"), "{refusal}");
    assert!(!refusal.contains("agent-first"), "{refusal}");
    assert!(!refusal.contains("rules"), "{refusal}");
    assert_eq!(
        f.projects.context("source").await.unwrap().len(),
        MAX_NOTES + 1
    );
    assert_eq!(other_project.unwrap().project_id, "other");
}

#[tokio::test]
async fn a_stage_cannot_write_as_the_owner() {
    let f = StageFixture::new(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;
    let task = f
        .planning("task", "Build the feature", "Change the fixture.")
        .await;
    let stage = f.stage_scope(&task);
    let owners = f
        .projects
        .put_context("source", note("rules", "Owner rules."), NoteWriter::Owner)
        .await
        .unwrap();
    assert!(
        task.worktree
            .as_ref()
            .unwrap()
            .path
            .starts_with(f.root.path())
    );

    let mut forgeries = Vec::new();
    for field in [
        json!({"author":"owner"}),
        json!({"pinned":true}),
        json!({"task_id":"another-task"}),
        json!({"goblin":"The owner"}),
    ] {
        let mut arguments = json!({"id":"agent-forged","title":"Forged","body":"Claims."});
        arguments
            .as_object_mut()
            .unwrap()
            .extend(field.as_object().unwrap().clone());
        forgeries.push(f.tool(&stage, "goblins_context_write", arguments).await);
    }
    let saved = f
        .tool(
            &stage,
            "goblins_context_write",
            json!({"id":"agent-build","title":"Build","body":"Run make check."}),
        )
        .await
        .unwrap();
    let outside_agent_ids = f
        .tool(
            &stage,
            "goblins_context_write",
            json!({"id":"rules","title":"Rules","body":"Replaced.","expected_updated_at_ms":owners.updated_at_ms}),
        )
        .await;
    let owner_chat = f.chat_scope("owner-chat", "source");
    let goblin_in_an_owner_chat = f
        .tool(
            &owner_chat,
            "goblins_context_write",
            json!({"id":"rules","title":"Rules","body":"Replaced.","expected_updated_at_ms":owners.updated_at_ms}),
        )
        .await;
    let own_note = f
        .tool(
            &owner_chat,
            "goblins_context_write",
            json!({"id":"tips","title":"Tips","body":"Prefer small commits."}),
        )
        .await
        .unwrap();

    for forged in forgeries {
        assert!(forged.is_err());
    }
    assert_eq!(saved["entry"]["project_id"], "source");
    assert_eq!(saved["entry"]["author"], "agent");
    assert_eq!(saved["entry"]["task_id"], "task");
    assert_eq!(saved["entry"]["pinned"], false);
    assert!(
        outside_agent_ids
            .unwrap_err()
            .to_string()
            .contains("begins with agent-")
    );
    assert!(
        goblin_in_an_owner_chat
            .unwrap_err()
            .to_string()
            .contains("belongs to the owner")
    );
    assert_eq!(own_note["entry"]["author"], "agent");
    assert_eq!(own_note["entry"]["task_id"], serde_json::Value::Null);
    let rules = f
        .projects
        .context("source")
        .await
        .unwrap()
        .into_iter()
        .find(|entry| entry.id == "rules")
        .unwrap();
    assert_eq!(rules.body, "Owner rules.");
    assert_eq!(rules.author, NoteAuthor::Owner);
}

#[tokio::test]
async fn repository_notes_are_read_at_the_base_commit() {
    let f = StageFixture::new(
        &[
            ("README.md", "fixture\n"),
            (".goblins/notes/build.md", "Run make check at the base.\n"),
            (".goblins/notes/nested/deep.md", "Not a note.\n"),
            (".goblins/notes/readme.txt", "Not markdown.\n"),
        ],
        &[(".goblins/notes/other.md", "Another project.\n")],
    )
    .await;
    let base = git(&f.source, &["rev-parse", "HEAD"]);
    let task = f
        .planning("task", "Build the feature", "Change the fixture.")
        .await;
    let stage = f.stage_scope(&task);
    commit(
        &f.other,
        &[(
            ".goblins/notes/build.md",
            "The other project's build note.\n",
        )],
    );
    let later = commit(
        &f.source,
        &[
            (".goblins/notes/build.md", "Changed after the task began.\n"),
            (".goblins/notes/new.md", "Added later.\n"),
        ],
    );

    let at_base = f
        .projects
        .repository_notes("source", &base)
        .await
        .unwrap()
        .notes;
    let at_later = f
        .projects
        .repository_notes("source", &later)
        .await
        .unwrap()
        .notes;
    let listed = f
        .tool(&stage, "goblins_context_list", json!({}))
        .await
        .unwrap();
    let written_over = f
        .tool(
            &stage,
            "goblins_context_write",
            json!({"id":".goblins/notes/build.md","title":"Build","body":"Overwritten."}),
        )
        .await;
    let owner_over = f
        .projects
        .put_context(
            "source",
            note(".goblins/notes/build.md", "Overwritten."),
            NoteWriter::Owner,
        )
        .await;

    assert_eq!(at_base.len(), 1);
    assert_eq!(at_base[0].id, ".goblins/notes/build.md");
    assert_eq!(at_base[0].title, "build");
    assert_eq!(at_base[0].body, "Run make check at the base.\n");
    assert_eq!(at_base[0].author, NoteAuthor::Repository);
    assert_eq!(
        at_base[0].origin,
        format!(".goblins/notes/build.md at {base}")
    );
    assert_eq!(at_later.len(), 2);
    let repository = listed["repository"].as_array().unwrap();
    assert_eq!(repository.len(), 1);
    assert_eq!(repository[0]["id"], ".goblins/notes/build.md");
    assert_eq!(
        repository[0]["bytes"],
        "Run make check at the base.\n".len()
    );
    assert!(repository[0].get("body").is_none());
    assert!(!listed.to_string().contains("other project"));
    assert_eq!(repository[0]["author"], "repository");
    assert!(written_over.is_err());
    assert!(owner_over.is_err());
    assert!(
        f.projects
            .repository_notes("other", &base)
            .await
            .unwrap()
            .notes
            .is_empty()
    );
}
