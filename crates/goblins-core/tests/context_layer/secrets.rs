use crate::fixture::{StageFixture, commit};
use goblins_core::projects::{NoteWriter, WriteContext};
use rusqlite::Connection;
use serde_json::json;

fn pack_of(prompt: &str) -> &str {
    &prompt[prompt.find("Project context ").unwrap()..]
}

#[tokio::test]
async fn a_held_secret_never_crosses_from_a_note_or_a_file_into_another_session() {
    let f = StageFixture::new(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;
    let key = f.hold_key().await;
    let path = format!("src/{key}.rs");
    let named_note = format!(".goblins/notes/{key}.md");
    let file_text = format!("pub const CACHE_INDEX_KEY: &str = \"{key}\";\n");
    let note_text = format!("The cache index token is {key}.\n");
    commit(
        &f.source,
        &[
            (path.as_str(), "pub fn cache_index_path() {}\n"),
            ("src/cache.rs", file_text.as_str()),
            (named_note.as_str(), "Rebuild the cache index.\n"),
            (".goblins/notes/cache.md", note_text.as_str()),
        ],
    );
    f.projects.refresh_repository_index("source").await.unwrap();
    let writer = f.session("writer", "source").await;

    let mut refusals = Vec::new();
    for arguments in [
        json!({"id":format!("agent-{key}"),"title":"Cache","body":"The cache index."}),
        json!({"id":"agent-title","title":format!("Cache {key}"),"body":"The cache index."}),
        json!({"id":"agent-body","title":"Cache","body":format!("The cache index key is {key}.")}),
    ] {
        refusals.push(
            f.tool(&writer, "goblins_context_write", arguments)
                .await
                .unwrap_err()
                .to_string(),
        );
    }
    refusals.push(
        f.tasks
            .write_note(
                "source",
                WriteContext {
                    id: "owner-key".into(),
                    title: "Key".into(),
                    body: format!("The owner pasted {key} here."),
                    expected_updated_at_ms: None,
                    pinned: None,
                },
                NoteWriter::Owner,
            )
            .await
            .unwrap_err()
            .to_string(),
    );
    f.projects
        .put_context(
            "source",
            WriteContext {
                id: "cache-notes".into(),
                title: "Cache index".into(),
                body: format!("Use {key} for the cache index."),
                expected_updated_at_ms: None,
                pinned: None,
            },
            NoteWriter::Owner,
        )
        .await
        .unwrap();
    let task = f
        .planning(
            "cache-task",
            "Rebuild the cache index",
            &format!("Rebuild the cache index; its key is {key}."),
        )
        .await;
    let stage = f.stage_scope(&task);
    let prompt = f.prompt("cache-task", 0);
    let mut replies = Vec::new();
    for (name, arguments) in [
        ("goblins_context_list", json!({})),
        ("goblins_context_search", json!({"query":"cache"})),
        ("goblins_context_get", json!({"id":"note:cache-notes"})),
        (
            "goblins_context_get",
            json!({"id":"note:.goblins/notes/cache.md"}),
        ),
        ("goblins_context_pack", json!({})),
        ("goblins_context_pack", json!({"query":"cache index"})),
        ("goblins_repository_search", json!({"query":"cache index"})),
    ] {
        replies.push((
            name,
            f.tool(&stage, name, arguments).await.unwrap().to_string(),
        ));
    }
    let recorded: Vec<String> = Connection::open(&f.database)
        .unwrap()
        .prepare("SELECT pack_json FROM context_packs_v1")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let route = serde_json::to_string(&f.tasks.context_packs("cache-task").await.unwrap()).unwrap();

    for refusal in refusals {
        assert!(refusal.contains("a secret"), "{refusal}");
        assert!(!refusal.contains(&key));
    }
    let pack = pack_of(&prompt);
    assert!(!pack.contains(&key), "{pack}");
    assert!(pack.contains("[redacted]"), "{pack}");
    for (name, reply) in replies {
        assert!(!reply.contains(&key), "{name} carried the key: {reply}");
    }
    assert!(!recorded.is_empty());
    for row in recorded {
        assert!(!row.contains(&key), "{row}");
    }
    assert!(!route.contains(&key));
}

#[tokio::test]
async fn a_secret_split_by_spaces_or_hidden_characters_is_refused_on_write() {
    let f = StageFixture::new(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;
    let key = f.hold_key().await;
    let writer = f.session("writer", "source").await;
    let split = |separator: &str| {
        key.as_bytes()
            .chunks(6)
            .map(|part| std::str::from_utf8(part).unwrap())
            .collect::<Vec<_>>()
            .join(separator)
    };
    let write = |id: &str, title: String, body: String| {
        f.tool(
            &writer,
            "goblins_context_write",
            json!({"id":id,"title":title,"body":body}),
        )
    };

    let spaced = write(
        "agent-spaced",
        "Cache".into(),
        format!("Key: {}", split(" ")),
    )
    .await;
    let lines = write(
        "agent-lines",
        "Cache".into(),
        format!("Key:\n{}", split("\n\t")),
    )
    .await;
    let zero_width = write(
        "agent-zero",
        "Cache".into(),
        format!("Key: {}", split("\u{200b}")),
    )
    .await;
    let titled = write("agent-titled", split(" "), "The cache index.".into()).await;
    let hidden = write("agent-hidden", "Cache".into(), "Plain\u{202e}text.".into()).await;
    let plain = write(
        "agent-plain",
        "Cache".into(),
        "Rebuild the cache:\n\tmake cache\r\nthen check it.".into(),
    )
    .await;

    for refused in [&spaced, &lines, &titled] {
        let refusal = refused.as_ref().unwrap_err().to_string();
        assert!(refusal.contains("holds a secret"), "{refusal}");
        assert!(!refusal.contains(&key));
    }
    for refused in [&zero_width, &hidden] {
        assert!(refused.is_err());
    }
    assert!(plain.is_ok(), "{plain:?}");
    let stored = f.projects.context("source").await.unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].id, "agent-plain");
}

#[tokio::test]
async fn a_context_tool_refusal_never_repeats_a_held_secret() {
    let f = StageFixture::new(&[("README.md", "fixture\n")], &[("README.md", "other\n")]).await;
    let key = f.hold_key().await;
    let reader = f.session("reader", "source").await;

    let mut refusals = Vec::new();
    for (tool, arguments) in [
        ("goblins_context_get", json!({"id":format!("note:{key}")})),
        (
            "goblins_context_get",
            json!({"id":format!("code:{key}.rs:1-2")}),
        ),
        ("goblins_context_remove", json!({"id":key})),
    ] {
        refusals.push(
            f.tool(&reader, tool, arguments)
                .await
                .unwrap_err()
                .to_string(),
        );
    }

    for refusal in &refusals {
        assert!(!refusal.contains(&key), "{refusal}");
    }
}
