#![cfg(unix)]

use goblins_core::{
    away::{Away, Requester},
    bridge::{AgentToolCall, BridgeScope, BridgeService},
    integrations::IntegrationService,
    mcp::McpService,
    portfolio::{CeoBinding, Portfolio},
    projects::{ProjectService, RegisterProject},
    shows::ShowsService,
    state::{Clock, StateStore},
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
};
use tempfile::TempDir;

const PROJECT: &str = "worktree";
const PIP: &str = "pip-chat";
const MOSS: &str = "moss-chat";
const CEO: &str = "ceo-chat";

struct TestClock(AtomicI64);

impl Clock for TestClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
    bytes
}

fn jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08];
    bytes.extend(height.to_be_bytes());
    bytes.extend(width.to_be_bytes());
    bytes.extend([0x03, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xff, 0xd9]);
    bytes
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn git(directory: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

struct Fixture {
    root: TempDir,
    worktree: PathBuf,
    clock: Arc<TestClock>,
    store: StateStore,
    bridge: Arc<BridgeService>,
    shows: ShowsService,
}

impl Fixture {
    async fn new() -> Self {
        let root = TempDir::new().unwrap();
        let worktree = root.path().join(PROJECT);
        fs::create_dir(&worktree).unwrap();
        for args in [
            &["init", "-q"][..],
            &["config", "user.name", "Fixture"],
            &["config", "user.email", "fixture@example.invalid"],
            &["config", "commit.gpgsign", "false"],
        ] {
            git(&worktree, args);
        }
        fs::write(worktree.join("notes.txt"), "first line\nsecond line\n").unwrap();
        git(&worktree, &["add", "notes.txt"]);
        git(&worktree, &["commit", "-q", "-m", "base"]);
        let clock = Arc::new(TestClock(AtomicI64::new(1_000_000)));
        let (store, bridge, shows) = Self::open(root.path(), clock.clone()).await;
        let fixture = Self {
            worktree: worktree.canonicalize().unwrap(),
            root,
            clock,
            store,
            bridge,
            shows,
        };
        fixture
            .add_chat(PIP, Some("Pip"))
            .add_chat(MOSS, Some("Moss"))
            .add_chat(CEO, None);
        fixture
    }

    async fn open(
        root: &Path,
        clock: Arc<TestClock>,
    ) -> (StateStore, Arc<BridgeService>, ShowsService) {
        let store = StateStore::open_with_clock(root.join("state.sqlite3"), clock).unwrap();
        let projects = ProjectService::open(store.clone(), root.join("state"))
            .await
            .unwrap();
        projects
            .register(RegisterProject {
                id: PROJECT.into(),
                name: "Worktree".into(),
                cwd: root.join(PROJECT),
            })
            .await
            .unwrap();
        let catalog = IntegrationService::open(store.clone()).await.unwrap();
        let mcp = McpService::open(store.clone(), catalog, projects.clone())
            .await
            .unwrap();
        let bridge = BridgeService::open(
            store.clone(),
            projects.clone(),
            mcp,
            &root.join("state"),
            "http://127.0.0.1:43221".into(),
        )
        .await
        .unwrap();
        (store.clone(), bridge, ShowsService::new(store, projects))
    }

    fn sql(&self) -> Connection {
        Connection::open(self.root.path().join("state.sqlite3")).unwrap()
    }

    fn add_chat(&self, id: &str, name: Option<&str>) -> &Self {
        self.sql()
            .execute(
                "INSERT INTO harness_chats(id,stored) VALUES(?1,json_object('name',?2,'spec',json_object('cwd',?3)))",
                params![id, name, self.worktree.to_str().unwrap()],
            )
            .unwrap();
        self
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        let path = self.worktree.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    async fn show(&self, chat: &str, arguments: Value) -> anyhow::Result<Value> {
        self.bridge
            .call(
                &BridgeScope {
                    chat_id: chat.into(),
                    project_id: PROJECT.into(),
                    server_ids: Default::default(),
                    browser_ids: Default::default(),
                    read_only: false,
                },
                AgentToolCall {
                    name: "goblins_show".into(),
                    arguments: arguments.as_object().unwrap().clone(),
                },
            )
            .await
    }

    async fn page(&self, after_seq: i64) -> Value {
        serde_json::to_value(self.shows.page(after_seq).await.unwrap()).unwrap()
    }

    async fn shows(&self) -> Vec<Value> {
        self.page(0).await["shows"].as_array().unwrap().clone()
    }
}

fn picture_show(id: &str, path: &str) -> Value {
    json!({"id": id, "kind": "picture", "caption": "The sign-in page after the fix", "pictures": [path]})
}

fn diagram() -> Value {
    json!({"version": 1, "kind": "diagram", "title": "Login flow",
        "nodes": [{"id": "web", "label": "Web", "x": 10, "y": 50}, {"id": "api", "label": "API", "x": 90, "y": 50}],
        "edges": [{"from": "web", "to": "api"}]})
}

fn chart() -> Value {
    json!({"version": 1, "kind": "bar", "title": "Suite time", "unit": "s",
        "items": [{"label": "before", "value": 41}, {"label": "after", "value": 12}]})
}

fn explain() -> Value {
    json!({"title": "Why the retry table must survive a restart",
        "body": "A retry table is a list of payments to try again.\nIt now lives on disk, so a restart only pauses it."})
}

#[tokio::test]
async fn a_goblin_picture_is_kept_by_digest_with_its_size_and_a_later_edit_changes_nothing() {
    let fixture = Fixture::new().await;
    let shot = png(640, 400);
    fixture.write("shots/login.png", &shot);

    let receipt = fixture
        .show(PIP, picture_show("login", "shots/login.png"))
        .await
        .unwrap();
    fixture.write("shots/login.png", &png(10, 10));

    assert_eq!(receipt, json!({"show_id": 1, "placed": true}));
    let shows = fixture.shows().await;
    assert_eq!(shows.len(), 1);
    assert_eq!(
        shows[0],
        json!({
            "seq": 1, "chat_id": PIP, "quest_id": null, "stage": null, "goblin": "Pip",
            "origin": "goblin", "kind": "picture", "line": "Look at this, Overlord.",
            "caption": "The sign-in page after the fix",
            "pictures": [{"sha256": digest(&shot), "width": 640, "height": 400}],
            "widget": null, "change": null, "explain": null, "progress": null,
            "in_chat": true, "created_at_ms": 1_000_000
        })
    );
    let kept = fixture
        .shows
        .picture(&digest(&shot))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            kept.media_type.as_str(),
            kept.width,
            kept.height,
            kept.bytes
        ),
        ("image/png", 640, 400, shot)
    );
}

#[tokio::test]
async fn a_jpeg_and_a_pair_keep_their_order_before_then_after() {
    let fixture = Fixture::new().await;
    let (before, after) = (png(800, 500), jpeg(800, 500));
    fixture.write("before.png", &before);
    fixture.write("after.jpg", &after);

    fixture
        .show(
            PIP,
            json!({"id": "checkout", "kind": "pair", "caption": "The retry banner replaces the error", "pictures": ["before.png", "after.jpg"]}),
        )
        .await
        .unwrap();

    let shows = fixture.shows().await;
    assert_eq!(
        shows[0]["pictures"],
        json!([
            {"sha256": digest(&before), "width": 800, "height": 500},
            {"sha256": digest(&after), "width": 800, "height": 500}
        ])
    );
    assert_eq!(
        fixture
            .shows
            .picture(&digest(&after))
            .await
            .unwrap()
            .unwrap()
            .media_type,
        "image/jpeg"
    );
}

#[tokio::test]
async fn a_picture_from_outside_the_worktree_or_through_a_link_is_refused() {
    let fixture = Fixture::new().await;
    let outside = fixture.root.path().join("outside.png");
    fs::write(&outside, png(10, 10)).unwrap();
    fs::create_dir(fixture.root.path().join("elsewhere")).unwrap();
    fs::write(fixture.root.path().join("elsewhere/shot.png"), png(10, 10)).unwrap();
    symlink(&outside, fixture.worktree.join("linked.png")).unwrap();
    symlink(
        fixture.root.path().join("elsewhere"),
        fixture.worktree.join("linked-folder"),
    )
    .unwrap();
    fixture.write("inside.png", &png(10, 10));
    symlink("inside.png", fixture.worktree.join("link-inside.png")).unwrap();

    for (path, reason) in [
        ("../outside.png", "cannot traverse parents"),
        (outside.to_str().unwrap(), "must be relative"),
        ("linked.png", "symbolic link"),
        ("linked-folder/shot.png", "symbolic link"),
        ("link-inside.png", "symbolic link"),
        ("missing.png", "does not exist"),
    ] {
        let refused = fixture
            .show(PIP, picture_show("outside", path))
            .await
            .unwrap_err()
            .to_string();

        assert!(
            refused.starts_with(&format!("the picture {path} cannot be shown")),
            "{refused}"
        );
        assert!(refused.contains(reason), "{path}: {refused}");
    }
    assert!(fixture.shows().await.is_empty());
}

#[tokio::test]
async fn a_file_named_like_a_picture_that_is_not_a_png_or_jpeg_is_refused() {
    let fixture = Fixture::new().await;
    for (name, bytes) in [
        (
            "vector.png",
            &br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#[..],
        ),
        (
            "page.png",
            &b"<!doctype html><html><body>hello</body></html>"[..],
        ),
        ("moving.jpg", &b"GIF89a\x01\x00\x01\x00\x00\x00\x00;"[..]),
    ] {
        fixture.write(name, bytes);

        let refused = fixture
            .show(PIP, picture_show(name.replace('.', "-").as_str(), name))
            .await
            .unwrap_err()
            .to_string();

        assert!(refused.contains("PNG and JPEG"), "{name}: {refused}");
    }
    assert!(fixture.shows().await.is_empty());
}

#[tokio::test]
async fn a_picture_over_four_mebibytes_or_of_no_size_is_refused() {
    let fixture = Fixture::new().await;
    let mut large = png(100, 100);
    large.resize(4 * 1024 * 1024 + 1, 0);
    fixture.write("large.png", &large);
    fixture.write("empty.png", &png(0, 10));
    fixture.write("wide.png", &png(9000, 10));

    for (path, reason) in [
        ("large.png", "larger than 4194304 bytes"),
        ("empty.png", "dimensions"),
        ("wide.png", "dimensions"),
    ] {
        let refused = fixture
            .show(PIP, picture_show(&path.replace('.', "-"), path))
            .await
            .unwrap_err()
            .to_string();

        assert!(refused.contains(reason), "{path}: {refused}");
    }
    assert!(fixture.shows().await.is_empty());
}

#[tokio::test]
async fn the_same_id_from_the_same_goblin_is_one_show_and_never_another() {
    let fixture = Fixture::new().await;
    fixture.write("login.png", &png(64, 64));

    let first = fixture
        .show(PIP, picture_show("login", "login.png"))
        .await
        .unwrap();
    fs::remove_file(fixture.worktree.join("login.png")).unwrap();
    let repeated = fixture
        .show(PIP, picture_show("login", "login.png"))
        .await
        .unwrap();
    let other = fixture
        .show(
            PIP,
            json!({"id": "login", "kind": "route", "caption": "Kept one table"}),
        )
        .await
        .unwrap_err();
    let moss = fixture
        .show(
            MOSS,
            json!({"id": "login", "kind": "route", "caption": "Kept one table"}),
        )
        .await
        .unwrap();

    assert_eq!(first, repeated);
    assert!(other.to_string().contains("already names another show"));
    assert_eq!(moss["show_id"], 2);
    assert_eq!(fixture.shows().await.len(), 2);
}

#[tokio::test]
async fn every_kind_is_kept_in_the_shape_the_screen_reads() {
    let fixture = Fixture::new().await;
    fixture.write("diagram.png", &png(300, 200));
    fs::write(
        fixture.worktree.join("notes.txt"),
        "first line\nchanged line\n",
    )
    .unwrap();
    let progress = json!({"steps_done": 2, "steps_total": 5, "happened": "Unit tests passed", "next": "Review by Moss"});

    for (id, arguments, field, expected) in [
        (
            "diagram-picture",
            json!({"kind": "diagram", "pictures": ["diagram.png"]}),
            "pictures",
            json!([{"sha256": digest(&png(300, 200)), "width": 300, "height": 200}]),
        ),
        (
            "diagram-widget",
            json!({"kind": "diagram", "widget": diagram()}),
            "widget",
            diagram(),
        ),
        (
            "chart",
            json!({"kind": "chart", "widget": chart()}),
            "widget",
            chart(),
        ),
        ("route", json!({"kind": "route"}), "pictures", json!([])),
        (
            "explain",
            json!({"kind": "explain", "explain": explain()}),
            "explain",
            explain(),
        ),
        (
            "explain-diagram",
            json!({"kind": "explain", "explain": explain(), "widget": diagram()}),
            "widget",
            diagram(),
        ),
        (
            "explain-picture",
            json!({"kind": "explain", "explain": explain(), "pictures": ["diagram.png"]}),
            "explain",
            explain(),
        ),
        (
            "progress",
            json!({"kind": "progress", "progress": progress.clone()}),
            "progress",
            progress.clone(),
        ),
        (
            "progress-by-stage",
            json!({"kind": "progress", "progress": {"happened": "Moved to review"}}),
            "progress",
            json!({"steps_done": null, "steps_total": null, "happened": "Moved to review", "next": null}),
        ),
        (
            "change",
            json!({"kind": "change", "path": "notes.txt"}),
            "change",
            json!({"path": "notes.txt", "added": 1, "removed": 1, "lines": [{"tone": "context", "text": "first line"}, {"tone": "remove", "text": "second line"}, {"tone": "add", "text": "changed line"}]}),
        ),
    ] {
        let mut arguments = arguments;
        arguments["id"] = json!(id);
        arguments["caption"] = json!("A piece of work worth seeing");

        let receipt = fixture.show(PIP, arguments.clone()).await;

        let shown = fixture.shows().await.into_iter().last().unwrap();
        assert!(receipt.is_ok(), "{id}: {receipt:?}");
        assert_eq!(shown["kind"], arguments["kind"], "{id}");
        assert_eq!(shown[field], expected, "{id}");
    }
}

#[tokio::test]
async fn a_new_file_is_a_change_of_added_lines_and_an_unchanged_file_is_refused() {
    let fixture = Fixture::new().await;
    fixture.write("src/retry.rs", b"pub fn retry() {}\n\tlet waited = 0;\n");

    fixture
        .show(
            PIP,
            json!({"id": "new", "kind": "change", "caption": "The retry queue", "path": "src/retry.rs"}),
        )
        .await
        .unwrap();
    let unchanged = fixture
        .show(
            PIP,
            json!({"id": "same", "kind": "change", "caption": "Nothing", "path": "notes.txt"}),
        )
        .await
        .unwrap_err();

    assert_eq!(
        fixture.shows().await[0]["change"],
        json!({"path": "src/retry.rs", "added": 2, "removed": 0, "lines": [
            {"tone": "add", "text": "pub fn retry() {}"}, {"tone": "add", "text": "\tlet waited = 0;"}
        ]})
    );
    assert!(unchanged.to_string().contains("has no change"));
}

#[tokio::test]
async fn a_change_shows_each_hidden_character_in_its_lines_as_a_visible_escape() {
    let fixture = Fixture::new().await;
    fixture.write(
        "src/admin.rs",
        "if is_admin \u{202e}{ return }\u{2066}\none\u{2028}two\r\n\u{1b}[2Jcleared\n".as_bytes(),
    );

    fixture
        .show(
            PIP,
            json!({"id": "admin", "kind": "change", "caption": "The admin check", "path": "src/admin.rs"}),
        )
        .await
        .unwrap();

    assert_eq!(
        fixture.shows().await[0]["change"]["lines"],
        json!([
            {"tone": "add", "text": "if is_admin \\u{202E}{ return }\\u{2066}"},
            {"tone": "add", "text": "one\\u{2028}two"},
            {"tone": "add", "text": "\\u{1B}[2Jcleared"}
        ])
    );
}

#[tokio::test]
async fn a_show_that_breaks_a_rule_is_refused_with_its_reason_and_nothing_is_kept() {
    let fixture = Fixture::new().await;
    fixture.write("one.png", &png(20, 20));
    for hostile in [
        "src/\u{1b}[2Jcleared.rs",
        "notes\n.txt",
        "src/\u{85}next.rs",
        "src/\u{202e}sr.nimda",
        "src/line\u{2028}two.rs",
    ] {
        fixture.write(hostile, b"a new line\n");
    }
    let html_widget =
        json!({"version": 1, "kind": "html", "title": "Page", "body": "<script>alert(1)</script>"});
    let mut scripted_chart = chart();
    scripted_chart["script"] = json!("alert(1)");

    for (arguments, reason) in [
        (json!({"kind": "route", "approved": true}), "unknown field"),
        (json!({"kind": "video"}), "unknown variant"),
        (
            json!({"kind": "route", "caption": "First line\nsecond line"}),
            "a caption is one line",
        ),
        (
            json!({"kind": "route", "caption": "x".repeat(181)}),
            "a caption is one line",
        ),
        (
            json!({"kind": "route", "caption": ""}),
            "a caption is one line",
        ),
        (
            json!({"kind": "picture"}),
            "a picture show carries one picture",
        ),
        (
            json!({"kind": "picture", "pictures": ["one.png", "one.png", "one.png"]}),
            "a picture show carries one picture",
        ),
        (
            json!({"kind": "pair", "pictures": ["one.png"]}),
            "a pair show carries two pictures",
        ),
        (
            json!({"kind": "picture", "pictures": ["one.png"], "widget": chart()}),
            "a picture show carries one picture",
        ),
        (
            json!({"kind": "chart", "widget": diagram()}),
            "a chart show carries one bar",
        ),
        (
            json!({"kind": "diagram", "widget": chart()}),
            "a diagram show carries one picture or one diagram",
        ),
        (
            json!({"kind": "chart", "widget": html_widget}),
            "a show's widget is a diagram",
        ),
        (
            json!({"kind": "chart", "widget": scripted_chart}),
            "does not know: script",
        ),
        (
            json!({"kind": "chart", "widget": {"version": 1, "kind": "bar", "title": "Big", "unit": "s", "items": [{"label": "x".repeat(25_000), "value": 1}]}}),
            "at most 24576 bytes",
        ),
        (
            json!({"kind": "route", "pictures": ["one.png"]}),
            "a route show is its caption alone",
        ),
        (
            json!({"kind": "explain"}),
            "an explain show carries explain",
        ),
        (
            json!({"kind": "explain", "explain": {"title": "t".repeat(81), "body": "Plain."}}),
            "an explanation's title",
        ),
        (
            json!({"kind": "explain", "explain": {"title": "Why", "body": "b".repeat(601)}}),
            "an explanation's body",
        ),
        (
            json!({"kind": "explain", "explain": explain(), "widget": chart()}),
            "an explain show carries explain",
        ),
        (
            json!({"kind": "picture", "pictures": ["one.png"], "explain": explain()}),
            "a picture show carries one picture",
        ),
        (
            json!({"kind": "progress"}),
            "a progress show carries progress",
        ),
        (
            json!({"kind": "progress", "progress": {"steps_done": 6, "steps_total": 5, "happened": "Too far"}}),
            "no more done than there are",
        ),
        (
            json!({"kind": "progress", "progress": {"steps_done": 2, "happened": "Half"}}),
            "both given or both left out",
        ),
        (
            json!({"kind": "progress", "progress": {"steps_done": 1, "steps_total": 25, "happened": "Long"}}),
            "at most 24 steps",
        ),
        (
            json!({"kind": "progress", "pictures": ["one.png"], "progress": {"happened": "Shot"}}),
            "a progress show carries progress",
        ),
        (
            json!({"kind": "change", "path": "../etc/passwd"}),
            "a change names a file inside the worktree",
        ),
        (
            json!({"kind": "change", "path": "src/\u{1b}[2Jcleared.rs"}),
            "no control, format or separator characters",
        ),
        (
            json!({"kind": "change", "path": "notes\n.txt"}),
            "no control, format or separator characters",
        ),
        (
            json!({"kind": "change", "path": "src/\u{85}next.rs"}),
            "no control, format or separator characters",
        ),
        (
            json!({"kind": "change", "path": "src/\u{202e}sr.nimda"}),
            "no control, format or separator characters",
        ),
        (
            json!({"kind": "change", "path": "src/line\u{2028}two.rs"}),
            "no control, format or separator characters",
        ),
        (
            json!({"kind": "route", "caption": "Kept the \u{202e}elbat snoisses"}),
            "a caption is one line",
        ),
        (
            json!({"kind": "route", "caption": "First line\u{2028}forged second line"}),
            "a caption is one line",
        ),
        (
            json!({"kind": "route", "caption": "zero\u{200b}width"}),
            "a caption is one line",
        ),
        (
            json!({"kind": "explain", "explain": {"title": "Why\u{2066} it works", "body": "Plain."}}),
            "an explanation's title",
        ),
        (
            json!({"kind": "explain", "explain": {"title": "Why", "body": "A pass\u{feff} expires.\nRefresh early."}}),
            "an explanation's body",
        ),
        (
            json!({"kind": "explain", "explain": {"title": "Why", "body": "One\u{2029}Two"}}),
            "an explanation's body",
        ),
        (
            json!({"kind": "progress", "progress": {"happened": "Tests\u{202d} passed"}}),
            "what happened",
        ),
        (
            json!({"kind": "chart", "widget": {"version": 1, "kind": "bar", "title": "Suite\u{202e} time", "unit": "s", "items": [{"label": "before", "value": 41}]}}),
            "the widget's title",
        ),
        (
            json!({"kind": "change", "path": " "}),
            "a change names a file inside the worktree",
        ),
        (json!({"kind": "route", "id": "../escape"}), "a show id is"),
    ] {
        let mut arguments = arguments;
        if arguments.get("id").is_none() {
            arguments["id"] = json!("refused");
        }
        if arguments.get("caption").is_none() {
            arguments["caption"] = json!("A caption");
        }

        let refused = fixture.show(PIP, arguments.clone()).await;

        let reason_given = refused.as_ref().unwrap_err().to_string();
        assert!(reason_given.contains(reason), "{arguments}: {reason_given}");
    }
    assert!(fixture.shows().await.is_empty());
}

#[tokio::test]
async fn the_ceo_and_unnamed_chats_make_no_shows() {
    let fixture = Fixture::new().await;

    let refused = fixture
        .show(
            CEO,
            json!({"id": "route", "kind": "route", "caption": "A route"}),
        )
        .await
        .unwrap_err();

    assert!(refused.to_string().contains("only a goblin makes shows"));
    assert!(fixture.shows().await.is_empty());
}

#[tokio::test]
async fn a_read_only_review_scope_makes_no_shows() {
    let fixture = Fixture::new().await;

    let refused = fixture
        .tool(PIP, true, "goblins_show", route("reviewed"))
        .await
        .unwrap_err();

    assert!(
        refused
            .to_string()
            .contains("a read-only review scope cannot make shows"),
        "{refused}"
    );
    assert!(fixture.shows().await.is_empty());
}

#[tokio::test]
async fn shows_survive_a_restart_in_one_order_and_a_reload_repeats_none() {
    let fixture = Fixture::new().await;
    fixture.write("one.png", &png(20, 20));
    for (chat, id) in [(PIP, "first"), (MOSS, "second"), (PIP, "third")] {
        fixture.clock.0.fetch_add(1000, Ordering::SeqCst);
        fixture
            .show(
                chat,
                json!({"id": id, "kind": "picture", "caption": id, "pictures": ["one.png"]}),
            )
            .await
            .unwrap();
    }
    let early_client = fixture.page(0).await["shows"].clone();
    let Fixture {
        root,
        worktree,
        clock,
        store,
        bridge,
        shows,
    } = fixture;
    drop((store, bridge, shows));

    let (store, bridge, shows) = Fixture::open(root.path(), clock.clone()).await;
    let fixture = Fixture {
        root,
        worktree,
        clock,
        store,
        bridge,
        shows,
    };
    let repeated = fixture
        .show(
            PIP,
            json!({"id": "third", "kind": "picture", "caption": "third", "pictures": ["one.png"]}),
        )
        .await
        .unwrap();
    fixture
        .show(
            MOSS,
            json!({"id": "fourth", "kind": "route", "caption": "fourth"}),
        )
        .await
        .unwrap();
    let early_client_next = fixture.page(3).await["shows"].clone();
    let late_client = fixture.page(0).await["shows"].clone();

    assert_eq!(repeated, json!({"show_id": 3, "placed": false}));
    let seqs = |shows: &Value| -> Vec<i64> {
        shows
            .as_array()
            .unwrap()
            .iter()
            .map(|show| show["seq"].as_i64().unwrap())
            .collect()
    };
    assert_eq!(seqs(&early_client), [1, 2, 3]);
    assert_eq!(seqs(&early_client_next), [4]);
    let mut seen = early_client.as_array().unwrap().clone();
    seen.extend(early_client_next.as_array().unwrap().iter().cloned());
    assert_eq!(Value::Array(seen), late_client);
    assert_eq!(
        late_client
            .as_array()
            .unwrap()
            .iter()
            .map(|show| show["caption"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["first", "second", "third", "fourth"]
    );
}

#[tokio::test]
async fn the_quiet_switch_is_kept_and_read_with_every_page() {
    let fixture = Fixture::new().await;

    let before = fixture.page(0).await["quiet"].clone();
    let switched = fixture.shows.set_quiet(true).await.unwrap();
    let after = fixture.page(0).await["quiet"].clone();

    assert_eq!((before, switched, after), (json!(false), true, json!(true)));
}

impl Fixture {
    fn crew(&self, count: usize) -> Vec<String> {
        (0..count)
            .map(|number| {
                let chat = format!("crew-{number}");
                self.add_chat(&chat, Some(&format!("Crewmate{number}")));
                chat
            })
            .collect()
    }

    fn at(&self, at_ms: i64) {
        self.clock.0.store(at_ms, Ordering::SeqCst);
    }

    async fn placed(&self, chat: &str, arguments: Value) -> bool {
        self.show(chat, arguments).await.unwrap()["placed"]
            .as_bool()
            .unwrap()
    }
}

fn route(id: &str) -> Value {
    json!({"id": id, "kind": "route", "caption": "Kept the sessions table and added one column"})
}

#[tokio::test]
async fn visuals_decisions_and_explanations_reach_the_chat_and_routine_work_stays_on_the_squares() {
    let fixture = Fixture::new().await;
    fixture.write("one.png", &png(20, 20));
    fixture.write("two.png", &png(30, 30));
    fs::write(fixture.worktree.join("notes.txt"), "first line\nchanged\n").unwrap();
    let crew = fixture.crew(8);
    let kinds = [
        ("picture", json!({"pictures": ["one.png"]})),
        ("pair", json!({"pictures": ["one.png", "two.png"]})),
        ("diagram", json!({"widget": diagram()})),
        ("chart", json!({"widget": chart()})),
        ("change", json!({"path": "notes.txt"})),
        ("route", json!({})),
        ("explain", json!({"explain": explain()})),
        (
            "progress",
            json!({"progress": {"happened": "Unit tests passed"}}),
        ),
    ];

    let mut placed = Vec::new();
    for ((kind, mut arguments), chat) in kinds.into_iter().zip(&crew) {
        arguments["id"] = json!(kind);
        arguments["kind"] = json!(kind);
        arguments["caption"] = json!("A piece of work");
        placed.push((kind, fixture.placed(chat, arguments).await));
    }

    assert_eq!(
        placed,
        [
            ("picture", true),
            ("pair", true),
            ("diagram", true),
            ("chart", false),
            ("change", false),
            ("route", true),
            ("explain", true),
            ("progress", false)
        ]
    );
    let in_chat: Vec<bool> = fixture
        .shows()
        .await
        .iter()
        .map(|show| show["in_chat"].as_bool().unwrap())
        .collect();
    assert_eq!(
        in_chat,
        placed.iter().map(|(_, placed)| *placed).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn a_goblin_places_one_show_in_three_minutes_and_two_in_ten() {
    let fixture = Fixture::new().await;

    let mut placed = Vec::new();
    for (number, at_ms) in [
        0, 60_000, 179_999, 180_000, 200_000, 360_000, 599_999, 600_000,
    ]
    .into_iter()
    .enumerate()
    {
        fixture.at(1_000_000 + at_ms);
        placed.push(fixture.placed(PIP, route(&format!("route-{number}"))).await);
    }

    assert_eq!(
        placed,
        [true, false, false, true, false, false, false, true]
    );
}

#[tokio::test]
async fn twenty_goblins_place_at_most_six_in_ten_minutes_and_the_ceo_the_last_two_of_eight() {
    let fixture = Fixture::new().await;
    fixture.bind_ceo().await;
    fixture.write("one.png", &png(20, 20));
    let crew = fixture.crew(20);

    for round in 0..6 {
        for (number, chat) in crew.iter().enumerate() {
            fixture.at(1_000_000 + round * 240_000 + number as i64 * 5_000);
            fixture
                .show(chat, picture_show(&format!("round-{round}"), "one.png"))
                .await
                .unwrap();
        }
    }
    let waiting_from = |shows: &[Value], chat: &str| {
        shows
            .iter()
            .rfind(|show| show["chat_id"] == chat && show["in_chat"] == false)
            .unwrap()["seq"]
            .as_i64()
            .unwrap()
    };
    let before = fixture.shows().await;
    fixture.at(1_000_000 + 5 * 240_000 + 100_000);
    let mut presented = Vec::new();
    for chat in &crew[6..9] {
        presented.push(
            fixture
                .present(waiting_from(&before, chat), "Worth a look.")
                .await
                .map_err(|error| error.to_string()),
        );
    }

    let shows = fixture.shows().await;
    let placed: Vec<(&str, &str, i64)> = shows
        .iter()
        .filter(|show| show["in_chat"] == true)
        .map(|show| {
            (
                show["chat_id"].as_str().unwrap(),
                show["line"].as_str().unwrap(),
                show["created_at_ms"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(before.len(), 120);
    assert_eq!(placed.len(), 14);
    assert!(
        presented[0].is_ok() && presented[1].is_ok(),
        "{presented:?}"
    );
    assert!(
        presented[2]
            .as_ref()
            .unwrap_err()
            .contains("the owner's chat already holds 8 shows from the last 10 minutes"),
        "{presented:?}"
    );
    for (chat, _, at) in &placed {
        let in_window = |other: &&(&str, &str, i64)| (at - 600_000 + 1..=*at).contains(&other.2);
        let all = placed.iter().filter(in_window).count();
        let by_goblins = placed
            .iter()
            .filter(in_window)
            .filter(|other| other.1 != "Worth a look.")
            .count();
        let by_this_goblin = placed
            .iter()
            .filter(in_window)
            .filter(|other| other.0 == *chat)
            .count();
        assert!(all <= 8, "{all} shows in the ten minutes up to {at}");
        assert!(by_goblins <= 6, "{by_goblins} goblin shows up to {at}");
        assert!(
            by_this_goblin <= 2,
            "{by_this_goblin} shows of {chat} up to {at}"
        );
    }
}

#[tokio::test]
async fn one_goblin_cannot_take_more_than_two_places_in_ten_minutes() {
    let fixture = Fixture::new().await;

    let mut placed = Vec::new();
    for minute in 0..10 {
        fixture.at(1_000_000 + minute * 60_000);
        placed.push(
            fixture
                .placed(PIP, route(&format!("minute-{minute}")))
                .await,
        );
    }
    fixture.at(1_000_000 + 9 * 60_000 + 30_000);
    let other_goblin = fixture.placed(MOSS, route("moss")).await;

    assert_eq!(placed.iter().filter(|is_placed| **is_placed).count(), 2);
    assert!(other_goblin);
}

#[tokio::test]
async fn nothing_is_placed_while_away_and_the_report_counts_what_was_withheld() {
    let fixture = Fixture::new().await;
    let away = Away::open(fixture.store.clone()).await.unwrap();
    away.turn_on(Requester::OwnerApi).await.unwrap();
    let crew = fixture.crew(3);

    let mut placed = Vec::new();
    for (number, chat) in crew.iter().enumerate() {
        fixture.at(1_000_000 + number as i64 * 1000);
        placed.push(fixture.placed(chat, route("while-away")).await);
    }
    placed.push(
        fixture
            .placed(
                PIP,
                json!({"id": "progress", "kind": "progress", "caption": "Steady", "progress": {"happened": "Unit tests passed"}}),
            )
            .await,
    );
    away.turn_off(Requester::OwnerApi).await.unwrap();
    let report = away.report(None).await.unwrap();
    fixture.at(1_100_000);
    let after = fixture.placed(MOSS, route("after-away")).await;

    assert_eq!(placed, [false, false, false, false]);
    assert_eq!(report.shows_withheld, Some(3));
    assert!(after);
}

#[tokio::test]
async fn nothing_is_placed_while_the_away_switch_cannot_be_read() {
    let fixture = Fixture::new().await;
    fixture
        .sql()
        .execute(
            "UPDATE away_switch_v1 SET stored='{\"state\":\"sideways\"}'",
            [],
        )
        .unwrap();

    let placed = fixture.placed(PIP, route("unreadable")).await;

    assert!(!placed);
    assert_eq!(fixture.shows().await[0]["in_chat"], false);
}

#[tokio::test]
async fn a_quiet_chat_places_nothing_and_counts_nothing_as_withheld() {
    let fixture = Fixture::new().await;
    fixture.shows.set_quiet(true).await.unwrap();
    let away = Away::open(fixture.store.clone()).await.unwrap();
    away.turn_on(Requester::OwnerApi).await.unwrap();

    let placed = fixture.placed(PIP, route("quiet")).await;
    away.turn_off(Requester::OwnerApi).await.unwrap();

    assert!(!placed);
    assert_eq!(away.report(None).await.unwrap().shows_withheld, Some(0));
}

impl Fixture {
    async fn bind_ceo(&self) {
        Portfolio::open(self.store.clone())
            .await
            .unwrap()
            .bind(CeoBinding {
                project_id: PROJECT.into(),
                chat_id: CEO.into(),
            })
            .await
            .unwrap();
    }

    async fn tool(
        &self,
        chat: &str,
        is_read_only: bool,
        name: &str,
        arguments: Value,
    ) -> anyhow::Result<Value> {
        self.bridge
            .call(
                &BridgeScope {
                    chat_id: chat.into(),
                    project_id: PROJECT.into(),
                    server_ids: Default::default(),
                    browser_ids: Default::default(),
                    read_only: is_read_only,
                },
                AgentToolCall {
                    name: name.into(),
                    arguments: arguments.as_object().unwrap().clone(),
                },
            )
            .await
    }

    async fn present(&self, show_id: i64, line: &str) -> anyhow::Result<Value> {
        self.tool(
            CEO,
            false,
            "goblins_present",
            json!({"show_id": show_id, "line": line}),
        )
        .await
    }
}

fn progress(id: &str, happened: &str) -> Value {
    json!({"id": id, "kind": "progress", "caption": "Steady work", "progress": {"happened": happened}})
}

#[tokio::test]
async fn the_ceo_presents_a_show_from_the_squares_in_its_own_words_once() {
    let fixture = Fixture::new().await;
    fixture.bind_ceo().await;
    fixture
        .show(PIP, progress("tests", "Unit tests passed"))
        .await
        .unwrap();

    let waiting = fixture
        .tool(CEO, false, "goblins_shows", json!({}))
        .await
        .unwrap();
    fixture.at(1_001_000);
    let presented = fixture
        .present(
            1,
            "Pip's login fix passes its tests, so it goes to review next.",
        )
        .await
        .unwrap();
    let again = fixture.present(1, "Once more.").await.unwrap_err();
    let after = fixture
        .tool(CEO, false, "goblins_shows", json!({}))
        .await
        .unwrap();

    assert_eq!(
        waiting,
        json!({"shows": [{"show_id": 1, "chat_id": PIP, "goblin": "Pip", "quest_id": null, "stage": null,
            "origin": "goblin", "kind": "progress", "subject": "Steady work", "created_at_ms": 1_000_000}], "more": false})
    );
    assert_eq!(presented, json!({"show_id": 2, "placed": true}));
    assert!(
        again
            .to_string()
            .contains("show 1 was already presented as show 2")
    );
    assert_eq!(after, json!({"shows": [], "more": false}));
    let shows = fixture.shows().await;
    assert_eq!(shows.len(), 2);
    assert_eq!(
        (&shows[0]["in_chat"], &shows[0]["line"]),
        (&json!(false), &json!("An update from the crew."))
    );
    assert_eq!(
        (
            &shows[1]["in_chat"],
            &shows[1]["line"],
            &shows[1]["chat_id"],
            &shows[1]["created_at_ms"]
        ),
        (
            &json!(true),
            &json!("Pip's login fix passes its tests, so it goes to review next."),
            &json!(PIP),
            &json!(1_001_000)
        )
    );
    assert_eq!(shows[1]["progress"], shows[0]["progress"]);
}

#[tokio::test]
async fn a_presentation_that_breaks_a_rule_is_refused_with_its_reason() {
    let fixture = Fixture::new().await;
    fixture.bind_ceo().await;
    fixture.write("one.png", &png(20, 20));
    fixture
        .show(MOSS, progress("moss-progress", "Review started"))
        .await
        .unwrap();
    fixture
        .show(PIP, picture_show("picture", "one.png"))
        .await
        .unwrap();
    fixture
        .show(PIP, progress("pip-progress", "Unit tests passed"))
        .await
        .unwrap();

    let long = "x".repeat(241);
    let mut refusals = Vec::new();
    for (show_id, line, reason) in [
        (1, "Two\nlines", "the CEO's line is one line"),
        (1, "Looks \u{202e}enif", "the CEO's line is one line"),
        (1, long.as_str(), "the CEO's line is one line"),
        (99, "A line", "there is no show 99"),
        (2, "A line", "show 2 is already in the owner's chat"),
        (
            3,
            "A line",
            "Pip already has a show in the owner's chat from the last 3 minutes",
        ),
    ] {
        refusals.push((
            fixture
                .present(show_id, line)
                .await
                .unwrap_err()
                .to_string(),
            reason,
        ));
    }
    fixture.shows.set_quiet(true).await.unwrap();
    refusals.push((
        fixture.present(1, "A line").await.unwrap_err().to_string(),
        "the owner has quieted shows",
    ));
    fixture.shows.set_quiet(false).await.unwrap();
    let away = Away::open(fixture.store.clone()).await.unwrap();
    away.turn_on(Requester::OwnerApi).await.unwrap();
    refusals.push((
        fixture.present(1, "A line").await.unwrap_err().to_string(),
        "Away is on",
    ));

    for (refused, reason) in refusals {
        assert!(refused.contains(reason), "{refused}");
    }
    assert_eq!(fixture.shows().await.len(), 3);
}

#[tokio::test]
async fn the_ceo_reads_the_newest_shows_not_in_the_chat_a_bounded_number_at_a_time() {
    let fixture = Fixture::new().await;
    fixture.bind_ceo().await;
    let crew = fixture.crew(30);
    for (number, chat) in crew.iter().enumerate() {
        fixture.at(1_000_000 + number as i64);
        fixture
            .show(chat, progress("progress", &format!("Step {number} passed")))
            .await
            .unwrap();
    }

    let waiting = fixture
        .tool(CEO, false, "goblins_shows", json!({}))
        .await
        .unwrap();

    let ids: Vec<i64> = waiting["shows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|show| show["show_id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, (7..=30).rev().collect::<Vec<_>>());
    assert_eq!(waiting["more"], true);
}

#[tokio::test]
async fn only_the_assigned_ceo_reads_the_crew_and_quests_and_presents_shows() {
    let fixture = Fixture::new().await;
    fixture
        .show(PIP, progress("progress", "Unit tests passed"))
        .await
        .unwrap();
    let calls = [
        ("goblins_crew", json!({})),
        ("goblins_quest", json!({"quest_id": "quest"})),
        ("goblins_shows", json!({})),
        ("goblins_present", json!({"show_id": 1, "line": "A line"})),
    ];

    let mut refused = Vec::new();
    for (name, arguments) in &calls {
        refused.push(fixture.tool(CEO, false, name, arguments.clone()).await);
    }
    fixture.bind_ceo().await;
    for (name, arguments) in &calls {
        refused.push(fixture.tool(PIP, false, name, arguments.clone()).await);
        refused.push(fixture.tool(CEO, true, name, arguments.clone()).await);
    }

    assert_eq!(refused.len(), 12);
    for refusal in refused {
        assert!(
            refusal
                .unwrap_err()
                .to_string()
                .contains("only the assigned CEO"),
        );
    }
    assert_eq!(fixture.shows().await.len(), 1);
}

#[tokio::test]
async fn a_goblin_makes_at_most_sixty_shows_an_hour_and_neither_a_repeat_nor_the_ceo_counts() {
    let fixture = Fixture::new().await;
    fixture.bind_ceo().await;
    for number in 0..59 {
        fixture.at(1_000_000 + number);
        fixture
            .show(PIP, progress(&format!("step-{number}"), "A step passed"))
            .await
            .unwrap();
    }
    fixture.at(1_000_100);
    let presented = fixture
        .present(1, "Pip's first step passed.")
        .await
        .unwrap();

    let sixtieth = fixture
        .show(PIP, progress("step-59", "A step passed"))
        .await;
    let refused = fixture
        .show(PIP, progress("step-60", "A step passed"))
        .await
        .unwrap_err();
    let repeated = fixture
        .show(PIP, progress("step-0", "A step passed"))
        .await
        .unwrap();
    let other_goblin = fixture
        .show(MOSS, progress("step-0", "A step passed"))
        .await;
    fixture.at(1_000_100 + 60 * 60 * 1000);
    let an_hour_later = fixture
        .show(PIP, progress("step-60", "A step passed"))
        .await;

    assert_eq!(presented, json!({"show_id": 60, "placed": true}));
    assert_eq!(sixtieth.unwrap(), json!({"show_id": 61, "placed": false}));
    assert!(
        refused
            .to_string()
            .contains("Pip has made 60 shows in the last 60 minutes, the most one goblin makes"),
        "{refused}"
    );
    assert_eq!(repeated, json!({"show_id": 1, "placed": false}));
    assert_eq!(other_goblin.unwrap()["show_id"], 62);
    assert_eq!(an_hour_later.unwrap()["show_id"], 63);
    assert_eq!(fixture.shows().await.len(), 63);
}

#[tokio::test]
async fn a_goblin_at_its_hourly_cap_is_refused_before_any_picture_is_read_or_diff_is_run() {
    let fixture = Fixture::new().await;
    for number in 0..60 {
        fixture
            .show(PIP, progress(&format!("step-{number}"), "A step passed"))
            .await
            .unwrap();
    }

    let mut refusals = Vec::new();
    for arguments in [
        picture_show("missing-picture", "missing.png"),
        json!({"id": "missing-change", "kind": "change", "caption": "A change", "path": "missing.rs"}),
    ] {
        refusals.push(fixture.show(PIP, arguments).await.unwrap_err().to_string());
    }

    for refused in refusals {
        assert!(
            refused.starts_with("Pip has made 60 shows in the last 60 minutes"),
            "{refused}"
        );
    }
}

fn wide_change(fixture: &Fixture, id: &str, character: &str) -> Value {
    let line = character.repeat(512);
    fixture.write(
        &format!("src/{id}.rs"),
        format!("{line}\n").repeat(96).as_bytes(),
    );
    json!({"id": id, "kind": "change", "caption": "A wide change", "path": format!("src/{id}.rs")})
}

#[tokio::test]
async fn a_show_that_takes_more_than_sixty_four_kib_is_refused_and_nothing_is_kept() {
    let fixture = Fixture::new().await;

    let refused = fixture
        .show(PIP, wide_change(&fixture, "wide", "\u{4e2d}"))
        .await
        .unwrap_err();
    let ascii = fixture.show(PIP, wide_change(&fixture, "ascii", "x")).await;

    assert!(
        refused
            .to_string()
            .contains("more than the 65536 bytes one show may take"),
        "{refused}"
    );
    assert!(ascii.is_ok(), "{ascii:?}");
    assert_eq!(fixture.shows().await.len(), 1);
}

#[tokio::test]
async fn one_goblins_shows_take_at_most_four_mib_and_the_refusal_promises_nothing() {
    let fixture = Fixture::new().await;

    let mut refused = None;
    for number in 0..100 {
        fixture.at(1_000_000 + number * 120_000);
        match fixture
            .show(PIP, wide_change(&fixture, &format!("wide-{number}"), "x"))
            .await
        {
            Ok(_) => {}
            Err(error) => {
                refused = Some(error.to_string());
                break;
            }
        }
    }
    let other_goblin = fixture.show(MOSS, route("moss")).await;

    let refused = refused.unwrap();
    assert!(
        refused.starts_with("Pip's shows already take ")
            && refused
                .contains("bytes of the 4194304 one goblin's shows may take, and this show of ")
            && !refused.contains("archived"),
        "{refused}"
    );
    let stored: i64 = fixture
        .sql()
        .query_row(
            "SELECT SUM(length(CAST(body AS BLOB))) FROM shows_v1 WHERE chat_id=?1",
            [PIP],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        stored <= 4 * 1024 * 1024 && stored > 4 * 1024 * 1024 - 64 * 1024,
        "{stored}"
    );
    assert!(other_goblin.is_ok(), "{other_goblin:?}");
}

#[tokio::test]
async fn a_goblin_whose_shows_fill_their_bytes_is_refused_before_any_picture_is_read() {
    let fixture = Fixture::new().await;
    fixture.show(PIP, route("first")).await.unwrap();
    fixture
        .sql()
        .execute(
            "UPDATE shows_v1 SET body_bytes=?1 WHERE chat_id=?2",
            params![4 * 1024 * 1024, PIP],
        )
        .unwrap();

    let refused = fixture
        .show(PIP, picture_show("missing", "missing.png"))
        .await
        .unwrap_err();

    assert_eq!(
        refused.to_string(),
        "Pip's shows already take 4194304 bytes of the 4194304 one goblin's shows may take, so no more of its shows are kept"
    );
}

#[tokio::test]
async fn a_goblin_cannot_take_the_id_a_presented_show_is_kept_under() {
    let fixture = Fixture::new().await;
    fixture.bind_ceo().await;
    fixture
        .show(PIP, progress("tests", "Unit tests passed"))
        .await
        .unwrap();
    fixture
        .show(PIP, progress("presented-1", "Took the presenter's id"))
        .await
        .unwrap();

    let presented = fixture
        .present(1, "Pip's login fix passes its tests.")
        .await
        .unwrap();

    assert_eq!(presented, json!({"show_id": 3, "placed": true}));
    let shows = fixture.shows().await;
    assert_eq!(shows[2]["line"], "Pip's login fix passes its tests.");
    assert_eq!(shows[1]["progress"]["happened"], "Took the presenter's id");
}

fn full_picture(number: u8) -> Vec<u8> {
    let mut picture = png(20, 20);
    picture.resize(4 * 1024 * 1024, number);
    picture
}

impl Fixture {
    async fn show_full_picture(&self, chat: &str, number: u8, at_ms: i64) -> String {
        let picture = full_picture(number);
        self.write(&format!("shot-{number}.png"), &picture);
        self.at(at_ms);
        self.show(
            chat,
            picture_show(&format!("shot-{number}"), &format!("shot-{number}.png")),
        )
        .await
        .unwrap();
        digest(&picture)
    }

    async fn kept(&self, digests: &[String]) -> Vec<bool> {
        let mut kept = Vec::new();
        for sha256 in digests {
            kept.push(self.shows.picture(sha256).await.unwrap().is_some());
        }
        kept
    }
}

#[tokio::test]
async fn a_goblins_pictures_make_room_within_its_share_oldest_unplaced_first() {
    let fixture = Fixture::new().await;
    fixture.bind_ceo().await;
    let mut digests = Vec::new();
    for number in 0..17u8 {
        digests.push(
            fixture
                .show_full_picture(PIP, number, 1_000_000 + i64::from(number) * 1000)
                .await,
        );
    }

    let lost = fixture
        .present(2, "The second screenshot.")
        .await
        .unwrap_err();
    fixture.at(1_000_000 + 11 * 60 * 1000);
    let presented = fixture.present(17, "The newest screenshot.").await.unwrap();

    let mut expected = vec![false; 17];
    for kept in [0, 14, 15, 16] {
        expected[kept] = true;
    }
    assert_eq!(fixture.kept(&digests).await, expected);
    assert!(
        lost.to_string()
            .contains("a picture of show 2 made room for newer ones and is no longer kept"),
        "{lost}"
    );
    assert_eq!(presented, json!({"show_id": 18, "placed": true}));
    let shows = fixture.shows().await;
    assert_eq!(shows.len(), 18);
    assert_eq!(
        (
            &shows[0]["in_chat"],
            &shows[1]["in_chat"],
            &shows[17]["pictures"]
        ),
        (&json!(true), &json!(false), &shows[16]["pictures"])
    );
}

#[tokio::test]
async fn one_goblins_pictures_never_push_out_a_picture_another_goblin_made_while_away() {
    let fixture = Fixture::new().await;
    let away = Away::open(fixture.store.clone()).await.unwrap();
    away.turn_on(Requester::OwnerApi).await.unwrap();
    let withheld = fixture.show_full_picture(MOSS, 100, 1_000_000).await;
    away.turn_off(Requester::OwnerApi).await.unwrap();
    let report = away.report(None).await.unwrap();

    let mut digests = Vec::new();
    for number in 0..16u8 {
        digests.push(
            fixture
                .show_full_picture(PIP, number, 1_001_000 + i64::from(number) * 1000)
                .await,
        );
    }

    assert_eq!(fixture.kept(&[withheld]).await, [true]);
    let kept = fixture.kept(&digests).await;
    assert_eq!(
        kept.iter().filter(|is_kept| **is_kept).count(),
        4,
        "{kept:?}"
    );
    assert_eq!(report.shows_withheld, Some(1));
    assert_eq!(fixture.shows().await.len(), 17);
}

impl Fixture {
    async fn pool_bytes(&self) -> i64 {
        self.sql()
            .query_row(
                "SELECT COALESCE(SUM(size),0) FROM show_pictures_v1",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }
}

#[tokio::test]
async fn with_every_chat_within_an_equal_part_a_new_picture_takes_only_from_its_own_chat() {
    let fixture = Fixture::new().await;
    let crew = fixture.crew(8);
    let away = Away::open(fixture.store.clone()).await.unwrap();
    let mut held: Vec<Vec<String>> = vec![Vec::new(); 8];
    let mut number = 0u8;
    let mut at = 1_000_000;
    away.turn_on(Requester::OwnerApi).await.unwrap();
    for _ in 0..2 {
        held[7].push(fixture.show_full_picture(&crew[7], number, at).await);
        (number, at) = (number + 1, at + 1000);
    }
    away.turn_off(Requester::OwnerApi).await.unwrap();
    for (chat, pictures) in held.iter_mut().enumerate().take(7) {
        for _ in 0..2 {
            pictures.push(fixture.show_full_picture(&crew[chat], number, at).await);
            (number, at) = (number + 1, at + 60_000);
        }
    }
    let full_pool = fixture.pool_bytes().await;
    let after = full_picture(number);
    fixture.write("after.png", &after);
    fixture.at(at);

    fixture
        .show(
            &crew[0],
            json!({"id": "pair", "kind": "pair", "caption": "Before and after",
                "pictures": ["shot-2.png", "after.png"]}),
        )
        .await
        .unwrap();
    let newest = fixture
        .show_full_picture(&crew[3], number + 1, at + 1000)
        .await;

    assert_eq!(full_pool, 64 * 1024 * 1024);
    let mut kept = Vec::new();
    for pictures in &held {
        kept.push(fixture.kept(pictures).await);
    }
    assert_eq!(
        kept,
        [
            vec![true, false],
            vec![true, true],
            vec![true, true],
            vec![true, false],
            vec![true, true],
            vec![true, true],
            vec![true, true],
            vec![true, true],
        ]
    );
    assert_eq!(fixture.kept(&[digest(&after), newest]).await, [true, true]);
    for round in 0..8u8 {
        let chat = &crew[usize::from(round)];
        fixture
            .show_full_picture(chat, 100 + round, at + 60_000 * i64::from(round + 2))
            .await;
    }
    assert!(fixture.pool_bytes().await <= 64 * 1024 * 1024);
    assert_eq!(fixture.shows().await.len(), 26);
}

#[tokio::test]
async fn a_chat_far_over_an_equal_part_is_the_only_one_to_lose_pictures() {
    let fixture = Fixture::new().await;
    let crew = fixture.crew(12);
    let mut others = Vec::new();
    for (number, chat) in crew.iter().enumerate() {
        others.push(
            fixture
                .show_full_picture(chat, number as u8, 1_000_000 + number as i64 * 1000)
                .await,
        );
    }
    let mut pip = Vec::new();
    for number in 0..4u8 {
        pip.push(
            fixture
                .show_full_picture(PIP, 50 + number, 1_100_000 + i64::from(number) * 1000)
                .await,
        );
    }

    let mut newest = Vec::new();
    for (number, chat) in crew.iter().take(2).enumerate() {
        newest.push(
            fixture
                .show_full_picture(chat, 80 + number as u8, 1_200_000 + number as i64 * 1000)
                .await,
        );
    }

    assert_eq!(fixture.kept(&others).await, vec![true; 12]);
    assert_eq!(fixture.kept(&newest).await, [true, true]);
    assert_eq!(fixture.kept(&pip).await, [false, false, true, true]);
    assert_eq!(fixture.pool_bytes().await, 64 * 1024 * 1024);
}

#[tokio::test]
async fn pictures_kept_before_shares_existed_make_room_first() {
    let fixture = Fixture::new().await;
    let crew = fixture.crew(8);
    let mut held: Vec<Vec<String>> = vec![Vec::new(); 8];
    let mut number = 0u8;
    for (chat, pictures) in held.iter_mut().enumerate() {
        for _ in 0..2 {
            pictures.push(
                fixture
                    .show_full_picture(&crew[chat], number, 1_000_000 + i64::from(number) * 1000)
                    .await,
            );
            number += 1;
        }
    }
    fixture
        .sql()
        .execute(
            "UPDATE show_pictures_v1 SET chat_id='' WHERE sha256=?1",
            [&held[5][1]],
        )
        .unwrap();

    held[0].push(fixture.show_full_picture(&crew[0], number, 1_100_000).await);

    let mut kept = Vec::new();
    for pictures in &held {
        kept.push(fixture.kept(pictures).await);
    }
    let mut expected = vec![vec![true, true]; 8];
    expected[0] = vec![true, true, true];
    expected[5] = vec![true, false];
    assert_eq!(kept, expected);
}

#[tokio::test]
async fn keeping_an_after_never_removes_the_before_of_the_same_show() {
    let fixture = Fixture::new().await;
    let mut digests = Vec::new();
    for number in 0..4u8 {
        digests.push(
            fixture
                .show_full_picture(PIP, number, 1_000_000 + i64::from(number) * 1000)
                .await,
        );
    }
    let after = full_picture(50);
    fixture.write("after.png", &after);
    fixture.at(1_010_000);

    fixture
        .show(
            PIP,
            json!({"id": "pair", "kind": "pair", "caption": "Before and after",
                "pictures": ["shot-1.png", "after.png"]}),
        )
        .await
        .unwrap();

    digests.push(digest(&after));
    assert_eq!(
        fixture.kept(&digests).await,
        [true, true, false, true, true]
    );
}
