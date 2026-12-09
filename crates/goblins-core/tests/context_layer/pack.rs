use crate::retrieval::{Indexed, indexed};
use goblins_core::{
    context::{Fallback, ItemKind, ServedBy, header},
    projects::{NoteWriter, WriteContext},
};
use serde_json::{Map, Value, json};
use std::path::Path;

const TITLE: &str = "Rebuild the cache index";
const GOAL: &str = "Make rebuild_cache_index report whether the cache index was rebuilt.";

fn note(id: &str, body: String) -> WriteContext {
    WriteContext {
        id: id.into(),
        title: format!("{id} title"),
        body,
        expected_updated_at_ms: None,
        pinned: None,
    }
}

async fn crowded(indexed: &Indexed) {
    let mut rules = note("rules", "Always run make check before the gate.".into());
    rules.pinned = Some(true);
    indexed
        .fixture
        .projects
        .put_context("source", rules, NoteWriter::Owner)
        .await
        .unwrap();
    for index in 0..10 {
        indexed
            .fixture
            .projects
            .put_context(
                "source",
                note(
                    &format!("agent-big-{index}"),
                    format!("The cache index note {index}. {}", "Detail. ".repeat(300)),
                ),
                NoteWriter::Agent {
                    task_id: Some(format!("earlier-{index}")),
                    chat_id: format!("earlier-{index}-chat"),
                    goblin: Some("Bree".into()),
                },
            )
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_stage_prompt_names_every_source_and_what_was_left_out() {
    let indexed = indexed().await;
    crowded(&indexed).await;
    let f = &indexed.fixture;

    let task = f.planning("cache-task", TITLE, GOAL).await;
    let prompt = f.prompt("cache-task", 0);
    let record = f.tasks.context_packs("cache-task").await.unwrap();

    assert_eq!(record.packs.len(), 1);
    let stage = &record.packs[0];
    assert_eq!(stage.stage_id, task.steps[0].id);
    assert_eq!(stage.chat_id, task.steps[0].id);
    let pack = &stage.pack;
    assert!(!pack.items.is_empty());
    for item in &pack.items {
        assert!(
            prompt.contains(&header(&item.source, Some(item.leg))),
            "{} has no header in the prompt",
            item.id
        );
        assert!(item.text.is_empty(), "a recorded pack keeps no text");
    }
    assert!(
        prompt.contains("\n[note rules by owner, local, pinned by the owner]\n| rules title\n")
    );
    assert!(prompt.contains("[note agent-cache by agent goblin Pip for task source-task, local, "));
    assert!(prompt.contains(&format!(
        "[note .goblins/notes/build.md from the repository at {}, ",
        &indexed.head[..12]
    )));
    assert!(prompt.contains("[code src/cache.rs:"));
    assert!(prompt.contains(&format!(" at {}, keyword]\n| ", &indexed.head[..12])));
    let stowed: Vec<&str> = pack.stowed.iter().map(|item| item.id.as_str()).collect();
    assert!(
        stowed.iter().any(|id| id.starts_with("note:agent-big-")),
        "{stowed:?}"
    );
    let footer = prompt.lines().last().unwrap();
    assert!(
        footer.starts_with("Left out for the estimated budget: "),
        "{footer}"
    );
    for id in &stowed {
        assert!(
            footer.contains(&format!("{id} (")),
            "{id} is missing from {footer}"
        );
    }
    assert!(footer.ends_with("Read one whole with goblins_context_get and its id."));
    assert!(prompt.contains("by keyword search, because Redis is not set up; about "));
    assert!(!prompt.contains("Selected project context"));
    assert!(!prompt.contains("The other cache index"));
    assert!(!prompt.contains("false"));
}

#[tokio::test]
async fn a_goblin_searches_its_source_project_not_its_worktree() {
    let indexed = indexed().await;
    let f = &indexed.fixture;
    let task = f.planning("cache-task", TITLE, GOAL).await;
    let stage = f.stage_scope(&task);

    let worktree_index = f
        .projects
        .search_repository_index(&task.worktree_project_id, "rebuild_cache_index")
        .await
        .unwrap();
    let searched = f
        .tool(
            &stage,
            "goblins_repository_search",
            json!({"query":"rebuild_cache_index"}),
        )
        .await
        .unwrap();
    let notes = f
        .tool(&stage, "goblins_context_search", json!({"query":"cache"}))
        .await
        .unwrap();
    let note = f
        .tool(
            &stage,
            "goblins_context_get",
            json!({"id":"note:agent-cache"}),
        )
        .await
        .unwrap();
    let code_id = f.tasks.context_packs("cache-task").await.unwrap().packs[0]
        .pack
        .items
        .iter()
        .find(|item| item.kind == ItemKind::Code)
        .unwrap()
        .id
        .clone();
    let code = f
        .tool(&stage, "goblins_context_get", json!({"id":code_id}))
        .await
        .unwrap();
    let again = f
        .tool(&stage, "goblins_context_pack", json!({}))
        .await
        .unwrap();
    let asked = f
        .tool(
            &stage,
            "goblins_context_pack",
            json!({"query":"rebuild cache"}),
        )
        .await
        .unwrap();
    let outside = f
        .tool(
            &stage,
            "goblins_context_get",
            json!({"id":"note:missing-note"}),
        )
        .await;

    assert!(worktree_index.snapshot.is_none());
    assert_eq!(searched["revision"], indexed.head);
    let found = searched["context"].as_str().unwrap();
    assert!(found.contains("[code src/cache.rs:"), "{found}");
    assert!(found.contains("rebuild_cache_index() -> bool"), "{found}");
    assert!(found.contains("true"));
    let entries = notes["entries"].as_array().unwrap();
    assert!(!entries.is_empty());
    assert!(entries.iter().any(|entry| entry["id"] == "agent-cache"));
    let note = note["context"].as_str().unwrap();
    assert!(note.contains("The source cache index"), "{note}");
    assert_eq!(code["source"]["commit"], indexed.head);
    assert!(
        code["context"]
            .as_str()
            .unwrap()
            .starts_with("[code src/cache.rs:")
    );
    for pack in [&again, &asked] {
        let text = pack["context"].as_str().unwrap();
        assert!(text.contains("[note agent-cache by agent"), "{text}");
        assert!(!text.contains("The other cache index"));
        assert!(!text.contains("false"));
    }
    assert!(outside.is_err());
}

#[tokio::test]
async fn the_quest_says_which_notes_were_dropped() {
    let indexed = indexed().await;
    crowded(&indexed).await;
    let f = &indexed.fixture;
    f.planning("cache-task", TITLE, GOAL).await;

    let record = f.tasks.context_packs("cache-task").await.unwrap();
    let missing = f.tasks.context_packs("missing-task").await;

    let pack = &record.packs[0].pack;
    assert_eq!(pack.served_by, ServedBy::Keyword);
    assert_eq!(pack.fallback, Some(Fallback::RedisAbsent));
    assert!(pack.used_tokens <= pack.budget_tokens);
    let dropped: Vec<&str> = pack
        .stowed
        .iter()
        .filter(|item| item.kind == ItemKind::Note)
        .map(|item| item.id.as_str())
        .collect();
    assert!(!dropped.is_empty());
    let kept_notes = pack
        .items
        .iter()
        .filter(|item| item.kind == ItemKind::Note)
        .map(|item| item.tokens)
        .sum::<u32>();
    for item in pack
        .stowed
        .iter()
        .filter(|item| item.kind == ItemKind::Note)
    {
        assert!(
            kept_notes + item.tokens > 4000,
            "{} would have fit",
            item.id
        );
    }
    let reply = serde_json::to_value(&record).unwrap();
    assert_eq!(reply["task_id"], "cache-task");
    assert_eq!(reply["packs"][0]["pack"]["served_by"], "keyword");
    assert_eq!(reply["packs"][0]["pack"]["fallback"], "redis_absent");
    assert_eq!(reply["packs"][0]["pack"]["stowed"][0]["reason"], "budget");
    assert!(missing.is_err());
}

fn shape(value: &Value) -> Value {
    match value {
        Value::Null => json!("null"),
        Value::Bool(_) => json!("boolean"),
        Value::Number(_) => json!("number"),
        Value::String(_) => json!("string"),
        Value::Array(items) => {
            let mut shapes: Vec<Value> = items.iter().map(shape).collect();
            shapes.sort_by_key(|shape| shape.to_string());
            shapes.dedup();
            Value::Array(shapes)
        }
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(name, value)| (name.clone(), shape(value)))
                .collect::<Map<_, _>>(),
        ),
    }
}

#[tokio::test]
async fn the_task_context_reply_has_the_shape_of_the_web_fixture() {
    let indexed = indexed().await;
    crowded(&indexed).await;
    let f = &indexed.fixture;
    f.planning("cache-task", TITLE, GOAL).await;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/web/src/gallery/task-context-fixture.json");

    let reply = serde_json::to_value(f.tasks.context_packs("cache-task").await.unwrap()).unwrap();
    let expected: Value = serde_json::from_slice(&std::fs::read(fixture).unwrap()).unwrap();

    assert_eq!(shape(&reply), shape(&expected));
}

#[tokio::test]
async fn the_owners_notes_come_before_a_flood_of_fresh_goblin_notes() {
    let f = crate::fixture::StageFixture::new(
        &[("README.md", "fixture\n")],
        &[("README.md", "other\n")],
    )
    .await;
    f.projects
        .put_context(
            "source",
            WriteContext {
                id: "owner-rules".into(),
                title: "House rules".into(),
                body: "Always run the formatter before handing work back. ".repeat(40),
                expected_updated_at_ms: None,
                pinned: None,
            },
            NoteWriter::Owner,
        )
        .await
        .unwrap();
    for index in 0..30 {
        f.projects
            .put_context(
                "source",
                WriteContext {
                    id: format!("agent-flood-{index:02}"),
                    title: "Lorem".into(),
                    body: "Lorem ipsum dolor sit amet consectetur. ".repeat(25),
                    expected_updated_at_ms: None,
                    pinned: None,
                },
                NoteWriter::Agent {
                    task_id: Some(format!("flood-{index:02}")),
                    chat_id: format!("flood-chat-{index:02}"),
                    goblin: None,
                },
            )
            .await
            .unwrap();
    }

    f.planning("fence", "Paint the fence", "Paint it green.")
        .await;

    let prompt = f.prompt("fence", 0);
    let pack = &prompt[prompt.find("Project context ").unwrap()..];
    assert!(pack.contains("Always run the formatter"), "{pack}");
}
