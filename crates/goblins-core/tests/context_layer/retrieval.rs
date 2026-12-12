use crate::fixture::{StageFixture, commit, git, show};
use goblins_core::{
    context::{
        ContextPack, ContextService, DEFAULT_BUDGET, Fallback, ItemKind, NoteReach, RedisAddress,
        RetrieveRequest, ServedBy, Source,
    },
    projects::{NoteWriter, WriteContext},
    secrets::Scrubber,
};
use sha2::{Digest, Sha256};

pub struct Indexed {
    pub fixture: StageFixture,
    pub head: String,
}

pub async fn indexed() -> Indexed {
    let steps: String = (1..=150)
        .map(|step| format!("pub fn step_{step}() -> u32 {{\n    {step}\n}}\n"))
        .collect();
    let cache = format!("{steps}pub fn rebuild_cache_index() -> bool {{\n    true\n}}\n");
    let fixture = StageFixture::new(
        &[
            ("README.md", "fixture\n"),
            ("src/cache.rs", &cache),
            ("src/plain.rs", "pub fn plain() {}\n"),
            (
                ".goblins/notes/build.md",
                "Rebuild the cache index with make cache.\n",
            ),
        ],
        &[(
            "src/cache.rs",
            "pub fn rebuild_cache_index() -> bool {\n    false\n}\n",
        )],
    )
    .await;
    for project in ["source", "other"] {
        fixture
            .projects
            .refresh_repository_index(project)
            .await
            .unwrap();
        fixture
            .projects
            .put_context(
                project,
                WriteContext {
                    id: "agent-cache".into(),
                    title: "Cache".into(),
                    body: format!("The {project} cache index rebuild needs a clean tree."),
                    expected_updated_at_ms: None,
                    pinned: None,
                },
                NoteWriter::Agent {
                    task_id: Some(format!("{project}-task")),
                    chat_id: format!("{project}-chat"),
                    goblin: Some("Pip".into()),
                },
            )
            .await
            .unwrap();
    }
    let head = git(&fixture.source, &["rev-parse", "HEAD"]);
    Indexed { fixture, head }
}

fn request(head: &str, query: &str) -> RetrieveRequest {
    RetrieveRequest {
        project_id: "source".into(),
        revision: head.into(),
        query: query.into(),
        budget: DEFAULT_BUDGET,
        exclude: Vec::new(),
        notes: NoteReach::Relevant,
    }
}

fn assert_only_the_source_project(pack: &ContextPack) {
    for item in &pack.items {
        assert!(!item.text.contains("other cache"), "{}", item.text);
        assert!(!item.text.contains("false"), "{}", item.text);
    }
}

#[tokio::test]
async fn retrieval_is_keyword_only_and_errorless_without_redis() {
    let Indexed { fixture, head } = indexed().await;
    let context = ContextService::open(fixture.projects.clone(), fixture.chats.clone(), None);

    let pack = context
        .retrieve(
            request(&head, "Rebuild the cache index"),
            &Scrubber::default(),
        )
        .await
        .unwrap();

    assert_eq!(pack.served_by, ServedBy::Keyword);
    assert_eq!(pack.fallback, Some(Fallback::RedisAbsent));
    assert_eq!(pack.revision, head);
    assert_eq!(pack.budget_tokens, DEFAULT_BUDGET.total());
    assert_eq!(
        pack.used_tokens,
        pack.items.iter().map(|item| item.tokens).sum::<u32>()
    );
    let ids: Vec<&str> = pack.items.iter().map(|item| item.id.as_str()).collect();
    assert!(ids.contains(&"note:agent-cache"), "{ids:?}");
    assert!(ids.contains(&"note:.goblins/notes/build.md"), "{ids:?}");
    let first_code = pack
        .items
        .iter()
        .find(|item| item.kind == ItemKind::Code)
        .unwrap();
    assert!(first_code.text.contains("rebuild_cache_index"));
    assert_only_the_source_project(&pack);
    assert!(pack.timings_ms.total >= pack.timings_ms.keyword);
}

#[tokio::test]
async fn retrieval_reports_the_reason_when_redis_refuses() {
    let Indexed { fixture, head } = indexed().await;
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let refused = ContextService::open(
        fixture.projects.clone(),
        fixture.chats.clone(),
        Some(RedisAddress {
            port,
            user: None,
            password_file: None,
        }),
    );
    let absent = ContextService::open(fixture.projects.clone(), fixture.chats.clone(), None);

    let pack = refused
        .retrieve(
            request(&head, "Rebuild the cache index"),
            &Scrubber::default(),
        )
        .await
        .unwrap();
    let keyword = absent
        .retrieve(
            request(&head, "Rebuild the cache index"),
            &Scrubber::default(),
        )
        .await
        .unwrap();

    assert_eq!(pack.served_by, ServedBy::Keyword);
    assert_eq!(pack.fallback, Some(Fallback::RedisError));
    let ids = |pack: &ContextPack| {
        pack.items
            .iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&pack), ids(&keyword));
    assert_only_the_source_project(&pack);
}

#[tokio::test]
async fn every_code_item_reproduces_from_git_show() {
    let Indexed { fixture, head } = indexed().await;
    let context = ContextService::open(fixture.projects.clone(), fixture.chats.clone(), None);
    let mut wide = request(&head, "step rebuild cache index plain");
    wide.budget.code = 16_000;

    let pack = context.retrieve(wide, &Scrubber::default()).await.unwrap();

    let code: Vec<_> = pack
        .items
        .iter()
        .filter(|item| item.kind == ItemKind::Code)
        .collect();
    assert!(code.len() >= 3, "{:?}", pack.stowed);
    for item in code {
        let Source::Code(source) = &item.source else {
            panic!("a code item without a code source");
        };
        assert_eq!(source.commit, head);
        let file = show(
            &fixture.source,
            &["show", &format!("{}:{}", source.commit, source.path)],
        );
        let lines: Vec<&str> = file.split_inclusive('\n').collect();
        let excerpt: String =
            lines[source.start_line as usize - 1..source.end_line as usize].concat();
        assert_eq!(item.text, excerpt);
        assert_eq!(
            source.sha256,
            hex::encode(Sha256::digest(excerpt.as_bytes()))
        );
        assert_eq!(
            source.blob,
            git(
                &fixture.source,
                &["rev-parse", &format!("{}:{}", source.commit, source.path)]
            )
        );
        assert_eq!(
            item.id,
            format!(
                "code:{}:{}-{}",
                source.path, source.start_line, source.end_line
            )
        );
        let read = context
            .read("source", &head, &item.id, NoteReach::Relevant)
            .await
            .unwrap();
        assert_eq!(read.text, item.text);
    }
    assert!(
        context
            .read("other", &head, "code:src/cache.rs:1-3", NoteReach::Relevant)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_warm_note_and_code_index_cannot_cross_a_commit_or_archive() {
    let Indexed { fixture, head } = indexed().await;
    let context = ContextService::open(fixture.projects.clone(), fixture.chats.clone(), None);
    let query = "rebuild cache index";
    let scrubber = Scrubber::default();
    let prior = context
        .retrieve(request(&head, query), &scrubber)
        .await
        .unwrap();
    let code = prior
        .items
        .iter()
        .find(|item| item.kind == ItemKind::Code)
        .unwrap();
    let note = "note:.goblins/notes/build.md";
    assert!(
        prior
            .items
            .iter()
            .any(|item| item.id == note && item.text.contains("make cache"))
    );

    let next = commit(
        &fixture.source,
        &[
            (
                ".goblins/notes/build.md",
                "Rebuild the cache index with make refresh.\n",
            ),
            ("src/cache.rs", "pub fn rebuild_cache_index_v2() {}\n"),
        ],
    );
    let stale = context
        .retrieve(request(&next, query), &scrubber)
        .await
        .unwrap();
    assert_eq!(stale.fallback, Some(Fallback::IndexStale));
    assert!(stale.items.iter().all(|item| item.kind != ItemKind::Code));
    assert!(
        stale
            .items
            .iter()
            .any(|item| item.id == note && item.text.contains("make refresh"))
    );
    assert!(
        context
            .read("source", &next, &code.id, NoteReach::Relevant)
            .await
            .is_err()
    );
    fixture
        .projects
        .refresh_repository_index("source")
        .await
        .unwrap();
    assert!(
        context
            .read("source", &head, &code.id, NoteReach::Relevant)
            .await
            .is_err()
    );
    let fresh = context
        .retrieve(request(&next, query), &scrubber)
        .await
        .unwrap();
    assert!(fresh.items.iter().any(
        |item| matches!(&item.source, Source::Code(source) if source.commit == next)
            && item.text.contains("rebuild_cache_index_v2")
    ));
    assert_only_the_source_project(&fresh);

    rusqlite::Connection::open(&fixture.database)
        .unwrap()
        .execute(
            "INSERT INTO project_archives_v1 VALUES('source','archived')",
            [],
        )
        .unwrap();
    assert!(
        context
            .retrieve(request(&next, query), &scrubber)
            .await
            .is_err()
    );
    assert!(
        context
            .read("source", &next, note, NoteReach::Relevant)
            .await
            .is_err()
    );
}
