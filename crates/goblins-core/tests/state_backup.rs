#![cfg(unix)]

use goblins_core::{
    archive::{Archive, Step},
    backup::{self, Manifest},
    controller::Controller,
    decided_by::Client,
    questions::{Answer, Question, QuestionInbox},
    state::StateStore,
};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tempfile::TempDir;

fn card(id: &str) -> Question {
    Question {
        id: id.into(),
        project_id: "one".into(),
        prompt: format!("Decide {id}?"),
        choices: vec!["Yes".into(), "No".into()],
        recommended: Some(0),
    }
}

fn private(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)
            .unwrap();
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    std::io::Write::write_all(&mut options.open(path).unwrap(), bytes).unwrap();
}

fn sha256(path: &Path) -> String {
    hex::encode(Sha256::digest(fs::read(path).unwrap()))
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn tree(root: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, at: &Path, seen: &mut BTreeMap<String, String>) {
        for name in names(at) {
            let path = at.join(&name);
            let key = path.strip_prefix(root).unwrap().display().to_string();
            let metadata = fs::symlink_metadata(&path).unwrap();
            if metadata.file_type().is_symlink() {
                seen.insert(
                    key,
                    format!("link {}", fs::read_link(&path).unwrap().display()),
                );
            } else if metadata.is_dir() {
                seen.insert(key, "folder".into());
                walk(root, &path, seen);
            } else {
                seen.insert(key, sha256(&path));
            }
        }
    }
    let mut seen = BTreeMap::new();
    walk(root, root, &mut seen);
    seen
}

fn questions_version(database: &Path) -> i64 {
    Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap()
        .query_row("SELECT version FROM questions_schema", [], |row| row.get(0))
        .unwrap()
}

fn holds_card(database: &Path, id: &str) -> bool {
    Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|connection| {
            connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM owner_questions WHERE id=?1)",
                [id],
                |row| row.get(0),
            )
        })
        .unwrap_or(false)
}

struct Engine {
    _controller: Controller,
    store: StateStore,
    inbox: QuestionInbox,
}

impl Engine {
    async fn stop(self) {
        let closed = self.store.when_closed();
        drop(self);
        closed.await;
    }
}

async fn engine(state: &Path) -> Engine {
    let controller = Controller::open(state).unwrap();
    let store = StateStore::open(state.join(backup::DATABASE)).unwrap();
    Engine {
        _controller: controller,
        inbox: QuestionInbox::open(store.clone()).await.unwrap(),
        store,
    }
}

struct Fixture {
    root: TempDir,
    state: PathBuf,
    backup: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        let backup = root.path().join("backup");
        Self {
            root,
            state,
            backup,
        }
    }

    async fn with_a_backup() -> Self {
        let fixture = Self::new();
        let engine = engine(&fixture.state).await;
        engine.inbox.ask(card("first")).await.unwrap();
        engine.inbox.ask(card("second")).await.unwrap();
        engine
            .inbox
            .answer(
                "one".into(),
                "first".into(),
                Answer::Choice { index: 1 },
                Client::Desktop,
            )
            .await
            .unwrap();
        private(&fixture.state.join(backup::POLICY), b"{\"fixture\":true}\n");
        engine.stop().await;
        backup::write(&fixture.state, &fixture.backup).unwrap();
        fixture
    }

    fn manifest(&self) -> Value {
        serde_json::from_slice(&fs::read(self.backup.join(backup::MANIFEST)).unwrap()).unwrap()
    }

    fn rewrite_manifest(&self, change: impl FnOnce(&mut Value)) {
        let mut manifest = self.manifest();
        change(&mut manifest);
        private(
            &self.backup.join(backup::MANIFEST),
            &serde_json::to_vec_pretty(&manifest).unwrap(),
        );
    }

    fn list_again(&self, name: &str) {
        let path = self.backup.join(name);
        let (bytes, hash) = (fs::metadata(&path).unwrap().len(), sha256(&path));
        self.rewrite_manifest(|manifest| {
            let entry = manifest["files"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|entry| entry["path"] == name)
                .unwrap();
            entry["bytes"] = json!(bytes);
            entry["sha256"] = json!(hash);
        });
    }

    fn refused(&self) -> String {
        let before = tree(self.root.path());
        let error = backup::restore(&self.backup, &self.state).unwrap_err();
        assert_eq!(
            tree(self.root.path()),
            before,
            "a refused restore changed something"
        );
        format!("{error:#}")
    }
}

#[tokio::test]
async fn a_backup_of_a_running_state_is_a_consistent_copy_under_a_hashed_manifest() {
    let fixture = Fixture::new();
    let engine = engine(&fixture.state).await;
    engine
        .inbox
        .ask(card("asked-through-the-engine"))
        .await
        .unwrap();
    private(&fixture.state.join(backup::POLICY), b"{\"fixture\":true}\n");
    let database = fixture.state.join(backup::DATABASE);
    let writer = Connection::open(&database).unwrap();
    writer.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    writer
        .execute(
            "INSERT INTO owner_questions(project_id,id,question,created_at_ms) VALUES('one','still-in-the-log',?1,1)",
            [serde_json::to_string(&card("still-in-the-log")).unwrap()],
        )
        .unwrap();
    let file_copy = fixture.root.path().join("file-copy.sqlite3");
    fs::copy(&database, &file_copy).unwrap();
    assert!(
        !holds_card(&file_copy, "still-in-the-log"),
        "the row must still be in the write-ahead log for this test to tell a file copy apart"
    );

    let written = backup::write(&fixture.state, &fixture.backup).unwrap();
    engine
        .inbox
        .ask(card("asked-after-the-backup"))
        .await
        .unwrap();

    assert_eq!(written.directory, fixture.backup.canonicalize().unwrap());
    assert_eq!(
        names(&fixture.backup),
        [
            backup::POLICY,
            backup::IDENTITY,
            backup::MANIFEST,
            backup::DATABASE
        ]
    );
    assert_eq!(mode(&fixture.backup), 0o700);
    for name in names(&fixture.backup) {
        assert_eq!(mode(&fixture.backup.join(&name)), 0o600, "{name}");
    }
    let copy = fixture.backup.join(backup::DATABASE);
    assert!(holds_card(&copy, "asked-through-the-engine"));
    assert!(holds_card(&copy, "still-in-the-log"));
    assert!(!holds_card(&copy, "asked-after-the-backup"));
    let opened = Connection::open_with_flags(&copy, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let check: String = opened
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(check, "ok");

    let manifest: Manifest =
        serde_json::from_slice(&fs::read(fixture.backup.join(backup::MANIFEST)).unwrap()).unwrap();
    assert_eq!(manifest, written.manifest);
    assert_eq!(manifest.format, "goblins-state-backup");
    assert_eq!(manifest.format_version, 2);
    assert_eq!(manifest.engine_version, env!("CARGO_PKG_VERSION"));
    let sessions: i64 = opened
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(manifest.schema["sessions"], sessions);
    assert_eq!(manifest.schema["questions"], questions_version(&copy));
    assert!(manifest.schema.len() > 20);
    let listed: Vec<&str> = manifest
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(listed, [backup::POLICY, backup::IDENTITY, backup::DATABASE]);
    for file in &manifest.files {
        let path = fixture.backup.join(&file.path);
        assert_eq!(file.bytes, fs::metadata(&path).unwrap().len());
        assert_eq!(file.sha256, sha256(&path));
    }
    assert_eq!(
        fs::read(fixture.backup.join(backup::IDENTITY)).unwrap(),
        fs::read(fixture.state.join(backup::IDENTITY)).unwrap()
    );
    assert_eq!(backup::verify(&fixture.backup).unwrap(), manifest);
}

#[tokio::test]
async fn a_backup_leaves_keys_and_run_time_records_out_and_says_which() {
    let fixture = Fixture::new();
    engine(&fixture.state).await.stop().await;
    let marker = format!("marker-{}", uuid::Uuid::new_v4().simple());
    for kept_out in [
        "secrets/file-key",
        "secrets/secrets.json",
        "secret-store.json",
        "connection.json",
        "bridges/chat/bridge.json",
        "chats/chat/turn/launch.json",
        "agents/agent/home/account/sign-in.json",
        "worker-client/identity.json",
    ] {
        private(&fixture.state.join(kept_out), marker.as_bytes());
    }

    let written = backup::write(&fixture.state, &fixture.backup).unwrap();

    assert_eq!(
        written.left_out,
        [
            "agents",
            "bridges",
            "chats/chat/turn/launch.json",
            "connection.json",
            "controller.lock",
            "secret-store.json",
            "secrets",
            "worker-client"
        ]
    );
    assert_eq!(
        names(&fixture.backup),
        [
            "chats",
            backup::IDENTITY,
            backup::MANIFEST,
            backup::DATABASE
        ]
    );
    assert!(!fixture.backup.join("chats/chat/turn/launch.json").exists());
    for name in [backup::IDENTITY, backup::MANIFEST, backup::DATABASE] {
        let bytes = fs::read(fixture.backup.join(&name)).unwrap();
        assert!(
            !bytes
                .windows(marker.len())
                .any(|window| window == marker.as_bytes()),
            "{name} holds a value that was only in a file the backup leaves out"
        );
    }
    assert!(!serde_json::to_string(&written).unwrap().contains(&marker));
    assert!(backup::KEYS.contains("not in a backup"));
}

#[tokio::test]
async fn a_backup_is_refused_where_it_would_overwrite_or_has_no_goblins_state_to_copy() {
    let fixture = Fixture::new();
    engine(&fixture.state).await.stop().await;
    let refused = |state: &Path, destination: &Path| {
        let before = tree(fixture.root.path());
        let error = backup::write(state, destination).unwrap_err();
        assert_eq!(tree(fixture.root.path()), before);
        format!("{error:#}")
    };

    fs::create_dir(&fixture.backup).unwrap();
    assert!(refused(&fixture.state, &fixture.backup).contains("already exists"));
    fs::remove_dir(&fixture.backup).unwrap();

    assert!(
        refused(&fixture.state, &fixture.state.join("inside"))
            .contains("inside the state directory")
    );

    let empty = fixture.root.path().join("empty");
    fs::DirBuilder::new().mode(0o700).create(&empty).unwrap();
    assert!(refused(&empty, &fixture.backup).contains("no Goblins state"));

    let foreign = fixture.root.path().join("foreign");
    fs::DirBuilder::new().mode(0o700).create(&foreign).unwrap();
    private(&foreign.join(backup::DATABASE), b"");
    Connection::open(foreign.join(backup::DATABASE))
        .unwrap()
        .execute_batch("PRAGMA application_id=7; CREATE TABLE other(id INTEGER);")
        .unwrap();
    assert!(refused(&foreign, &fixture.backup).contains("not a Goblins state database"));
}

#[tokio::test]
async fn restore_swaps_the_backup_in_and_keeps_the_replaced_state_beside_it() {
    let fixture = Fixture::with_a_backup().await;
    let identity = fs::read(fixture.state.join(backup::IDENTITY)).unwrap();
    let kept_in_place = format!("kept-{}", uuid::Uuid::new_v4().simple());
    private(
        &fixture.state.join("secrets/file-key"),
        kept_in_place.as_bytes(),
    );
    private(&fixture.state.join("chats/chat/turn/events.jsonl"), b"{}\n");
    private(&fixture.state.join("connection.json"), b"{}\n");
    let later = engine(&fixture.state).await;
    later
        .inbox
        .answer("one".into(), "second".into(), Answer::Skip, Client::Desktop)
        .await
        .unwrap();
    later.inbox.ask(card("third")).await.unwrap();
    later.stop().await;
    private(
        &fixture.state.join(backup::POLICY),
        b"{\"fixture\":\"changed\"}\n",
    );

    let restored = backup::restore(&fixture.backup, &fixture.state).unwrap();

    assert_eq!(restored.state_dir, fixture.state.canonicalize().unwrap());
    let previous = restored.previous.clone().unwrap();
    assert_eq!(
        previous.parent().unwrap(),
        fixture.root.path().canonicalize().unwrap()
    );
    assert!(
        previous
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("state.before-restore-")
    );
    assert_eq!(
        names(fixture.root.path()).len(),
        3,
        "state, backup and the kept state only"
    );
    assert!(holds_card(&previous.join(backup::DATABASE), "third"));
    assert_eq!(
        fs::read(previous.join(backup::POLICY)).unwrap(),
        b"{\"fixture\":\"changed\"}\n"
    );
    assert!(!previous.join("secrets").exists());

    assert_eq!(mode(&fixture.state), 0o700);
    assert_eq!(
        fs::read(fixture.state.join(backup::IDENTITY)).unwrap(),
        identity
    );
    assert_eq!(
        fs::read(fixture.state.join(backup::POLICY)).unwrap(),
        b"{\"fixture\":true}\n"
    );
    assert_eq!(
        fs::read(fixture.state.join("secrets/file-key")).unwrap(),
        kept_in_place.as_bytes()
    );
    assert!(previous.join("chats/chat/turn/events.jsonl").exists());
    assert!(!fixture.state.join("chats").exists());
    assert!(!fixture.state.join("connection.json").exists());
    assert!(!fixture.state.join("restore-pending.json").exists());

    let engine = engine(&fixture.state).await;
    let cards = engine.inbox.cards().await.unwrap();
    let seen: Vec<(&str, Option<&Answer>)> = cards
        .iter()
        .map(|card| (card.question.id.as_str(), card.answer.as_ref()))
        .collect();
    assert_eq!(seen.len(), 2);
    assert!(seen.contains(&("first", Some(&Answer::Choice { index: 1 }))));
    assert!(seen.contains(&("second", None)));
    assert!(
        engine
            .inbox
            .answer(
                "one".into(),
                "first".into(),
                Answer::Choice { index: 0 },
                Client::Desktop,
            )
            .await
            .is_err(),
        "a decision made before the backup stays made"
    );
}

#[tokio::test]
async fn a_restore_pairs_no_phone_or_worker_again_that_was_revoked_after_the_backup() {
    let fixture = Fixture::new();
    engine(&fixture.state).await.stop().await;
    Connection::open(fixture.state.join(backup::DATABASE))
        .unwrap()
        .execute_batch(
            "INSERT INTO mobile_devices_v1(id,label,scope,created_at_ms,expires_at_ms,status,token_hash,kind,key_hash)
             VALUES('phone','Phone','[]',1,9000000000000,'paired','token','owner_phone','key');
             INSERT INTO trusted_workers_v1(id,enabled,max_jobs) VALUES('worker',1,1);",
        )
        .unwrap();
    backup::write(&fixture.state, &fixture.backup).unwrap();

    backup::restore(&fixture.backup, &fixture.state).unwrap();

    let restored = Connection::open(fixture.state.join(backup::DATABASE)).unwrap();
    let phone: (String, Option<String>, Option<String>) = restored
        .query_row(
            "SELECT status,token_hash,key_hash FROM mobile_devices_v1 WHERE id='phone'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    let is_enabled: bool = restored
        .query_row(
            "SELECT enabled FROM trusted_workers_v1 WHERE id='worker'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(phone, ("revoked".into(), None, None));
    assert!(!is_enabled);
}

#[tokio::test]
async fn restore_creates_a_state_directory_that_does_not_exist_yet() {
    let fixture = Fixture::with_a_backup().await;
    let elsewhere = fixture.root.path().join("new-home/state");

    let restored = backup::restore(&fixture.backup, &elsewhere).unwrap();

    assert!(restored.previous.is_none());
    assert_eq!(mode(&elsewhere), 0o700);
    assert_eq!(names(elsewhere.parent().unwrap()), ["state"]);
    assert_eq!(
        fs::read(elsewhere.join(backup::IDENTITY)).unwrap(),
        fs::read(fixture.state.join(backup::IDENTITY)).unwrap()
    );
    let engine = engine(&elsewhere).await;
    assert_eq!(engine.inbox.cards().await.unwrap().len(), 2);
}

fn archive_month(state: &Path, month: &str) {
    let path = state.join("archive").join(format!("{month}.sqlite3"));
    private(&path, b"");
    Connection::open(path)
        .unwrap()
        .execute_batch("CREATE TABLE unit(id TEXT); INSERT INTO unit VALUES('quest-old');")
        .unwrap();
}

fn name_in_the_archive_index(state: &Path, month: &str) {
    Connection::open(state.join(backup::DATABASE))
        .unwrap()
        .execute(
            "INSERT INTO archive_index_v1(kind,id,project_id,settled_at_ms,month,bytes,sha256,state,next_part,parts)
             VALUES('task','quest-old','one',0,?1,1,'digest','archived',0,0)",
            [month],
        )
        .unwrap();
}

#[tokio::test]
async fn the_archived_months_are_backed_up_and_restored_with_the_database() {
    let fixture = Fixture::new();
    engine(&fixture.state).await.stop().await;
    archive_month(&fixture.state, "2025-01");
    name_in_the_archive_index(&fixture.state, "2025-01");
    let elsewhere = fixture.root.path().join("elsewhere/state");

    let written = backup::write(&fixture.state, &fixture.backup).unwrap();
    backup::restore(&fixture.backup, &elsewhere).unwrap();

    assert!(!written.left_out.contains(&"archive".to_owned()));
    assert_eq!(mode(&fixture.backup.join("archive")), 0o700);
    assert_eq!(mode(&fixture.backup.join("archive/2025-01.sqlite3")), 0o600);
    assert_eq!(mode(&elsewhere.join("archive")), 0o700);
    let kept: String = Connection::open(elsewhere.join("archive/2025-01.sqlite3"))
        .unwrap()
        .query_row("SELECT id FROM unit", [], |row| row.get(0))
        .unwrap();
    assert_eq!(kept, "quest-old");
}

const DAY_MS: i64 = 86_400_000;
const SETTLED_MS: i64 = 1_735_689_600_000;

fn a_finished_chat_of_no_quest(state: &Path) {
    let database = Connection::open(state.join(backup::DATABASE)).unwrap();
    database
        .execute(
            "INSERT INTO projects_v1(id,name,cwd,created_at_ms) VALUES('one','One','/work/one',0)",
            [],
        )
        .unwrap();
    for (chat, at) in [("loose", SETTLED_MS), ("anchor", SETTLED_MS + 399 * DAY_MS)] {
        let folder = state
            .join("chats")
            .join(format!("instance-{chat}"))
            .join("turn");
        database
            .execute(
                "INSERT INTO harness_chats(id,stored) VALUES(?1,?2)",
                rusqlite::params![
                    chat,
                    json!({"instance_id": format!("instance-{chat}"), "updated_at_ms": at, "spec": {"cwd": "/work/one"}})
                        .to_string()
                ],
            )
            .unwrap();
        database
            .execute(
                "INSERT INTO harness_turns(chat_id,id,ordinal,stored) VALUES(?1,'turn',0,?2)",
                rusqlite::params![
                    chat,
                    json!({"directory": folder, "record": {"id": "turn", "state": "completed", "updated_at_ms": at}})
                        .to_string()
                ],
            )
            .unwrap();
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("journal.jsonl"),
            format!("{{\"chat\":\"{chat}\"}}\n"),
        )
        .unwrap();
    }
}

async fn archive_everything(archive: &Archive) {
    let mut cursor = None;
    loop {
        match archive
            .step(cursor.clone(), SETTLED_MS + 400 * DAY_MS)
            .await
            .unwrap()
        {
            Step::Examined(next) => cursor = Some(next),
            Step::Working => {}
            Step::Finished => return,
            Step::Held { why, .. } => panic!("{why}"),
        }
    }
}

#[tokio::test]
async fn an_archived_chat_is_backed_up_restored_and_read_back() {
    let fixture = Fixture::new();
    let running = engine(&fixture.state).await;
    a_finished_chat_of_no_quest(&fixture.state);
    let archive = Archive::new(running.store.clone(), &fixture.state);
    archive_everything(&archive).await;
    drop(archive);
    running.stop().await;
    let elsewhere = fixture.root.path().join("elsewhere/state");

    backup::write(&fixture.state, &fixture.backup).unwrap();
    backup::restore(&fixture.backup, &elsewhere).unwrap();

    assert_eq!(fixture.manifest()["schema"]["archive"], json!(4));
    assert!(!elsewhere.join("chats/instance-loose").exists());
    assert_eq!(
        one(
            &elsewhere.join(backup::DATABASE),
            "SELECT group_concat(id) FROM harness_chats"
        ),
        "anchor"
    );
    let restored = engine(&elsewhere).await;
    let archive = Archive::new(restored.store.clone(), &elsewhere);
    let read = archive.read("chat", "loose").await.unwrap();
    assert_eq!(read.archived.month, "2025-01");
    assert_eq!(read.record["instance_id"], "instance-loose");
    assert_eq!(read.turns.len(), 1);
    let page = archive.list("chat", None).await.unwrap();
    assert_eq!(page.units.len(), 1);
    drop(archive);
    restored.stop().await;
}

#[tokio::test]
async fn a_backup_from_before_archived_chats_restores_and_its_archive_index_migrates() {
    let fixture = Fixture::new();
    engine(&fixture.state).await.stop().await;
    archive_month(&fixture.state, "2025-01");
    name_in_the_archive_index(&fixture.state, "2025-01");
    Connection::open(fixture.state.join(backup::DATABASE))
        .unwrap()
        .execute_batch(
            "DROP TRIGGER archive_keeps_turns_in_order;
             DROP INDEX archive_unsettled_tasks_v1;
             DROP TABLE archive_kept_turns_v1;
             CREATE TABLE archive_index_older(
                kind TEXT NOT NULL CHECK(kind IN ('task')),
                id TEXT NOT NULL,
                project_id TEXT NOT NULL,
                settled_at_ms INTEGER NOT NULL,
                month TEXT NOT NULL,
                bytes INTEGER NOT NULL CHECK(bytes>=0),
                sha256 TEXT NOT NULL,
                state TEXT NOT NULL CHECK(state IN ('copying','verifying','removing','purging','archived')),
                next_part INTEGER NOT NULL,
                parts INTEGER NOT NULL,
                PRIMARY KEY(kind,id));
             INSERT INTO archive_index_older SELECT kind,id,project_id,settled_at_ms,month,bytes,sha256,state,next_part,parts FROM archive_index_v1;
             DROP TABLE archive_index_v1;
             ALTER TABLE archive_index_older RENAME TO archive_index_v1;
             CREATE INDEX archive_index_in_progress_v1 ON archive_index_v1(kind,id) WHERE state<>'archived';
             CREATE INDEX archive_index_by_month_v1 ON archive_index_v1(month);
             UPDATE archive_schema SET version=3;",
        )
        .unwrap();
    let elsewhere = fixture.root.path().join("elsewhere/state");

    backup::write(&fixture.state, &fixture.backup).unwrap();
    backup::restore(&fixture.backup, &elsewhere).unwrap();
    engine(&elsewhere).await.stop().await;

    assert_eq!(fixture.manifest()["schema"]["archive"], json!(3));
    let database = elsewhere.join(backup::DATABASE);
    assert_eq!(
        one(
            &database,
            "SELECT CAST(version AS TEXT) FROM archive_schema"
        ),
        "4"
    );
    assert_eq!(
        one(
            &database,
            "SELECT kind||'/'||id||'/'||month||'/'||state FROM archive_index_v1"
        ),
        "task/quest-old/2025-01/archived"
    );
    Connection::open(&database)
        .unwrap()
        .execute(
            "INSERT INTO archive_index_v1(kind,id,project_id,settled_at_ms,month,bytes,sha256,state,next_part,parts,chat_id)
             VALUES('chat','later','one',0,'2025-01',1,'digest','archived',0,0,'later')",
            [],
        )
        .unwrap();
}

#[tokio::test]
async fn a_month_archived_after_the_backup_stays_with_the_replaced_state() {
    let fixture = Fixture::with_a_backup().await;
    archive_month(&fixture.state, "2025-02");

    let restored = backup::restore(&fixture.backup, &fixture.state).unwrap();

    assert!(!fixture.state.join("archive").exists());
    let kept = restored.previous.unwrap().join("archive/2025-02.sqlite3");
    assert!(kept.is_file());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn restore_is_refused_while_a_folder_or_file_of_the_state_is_mounted() {
    const ROOT: &str = "GOBLINS_TEST_RESTORE_ROOT";
    if let Some(root) = std::env::var_os(ROOT) {
        let root = Path::new(&root);
        let refused = backup::restore(&root.join("backup"), &root.join("state")).unwrap_err();
        assert!(format!("{refused:#}").contains("mounted"), "{refused:#}");
        return;
    }
    for is_folder in [true, false] {
        let fixture = Fixture::with_a_backup().await;
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("only-copy"), "kept").unwrap();
        let (source, mounted) = if is_folder {
            let mounted = fixture.state.join("worktrees");
            fs::create_dir_all(&mounted).unwrap();
            (outside.path().to_owned(), mounted)
        } else {
            let mounted = fixture.state.join("secret-store.json");
            private(&mounted, b"{}\n");
            (outside.path().join("only-copy"), mounted)
        };
        let before = tree(fixture.root.path());

        let run = std::process::Command::new("bwrap")
            .args(["--dev-bind", "/", "/", "--bind"])
            .args([&source, &mounted])
            .arg("--")
            .arg(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "restore_is_refused_while_a_folder_or_file_of_the_state_is_mounted",
            ])
            .env(ROOT, fixture.root.path())
            .output()
            .unwrap();

        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stdout)
        );
        assert_eq!(tree(fixture.root.path()), before);
    }
}

#[tokio::test]
async fn a_backup_is_refused_where_an_archived_month_is_missing_or_is_a_link() {
    for is_link in [false, true] {
        let fixture = Fixture::new();
        engine(&fixture.state).await.stop().await;
        name_in_the_archive_index(&fixture.state, "2025-01");
        if is_link {
            let outside = fixture.root.path().join("outside");
            archive_month(&outside, "2025-01");
            fs::DirBuilder::new()
                .mode(0o700)
                .create(fixture.state.join("archive"))
                .unwrap();
            std::os::unix::fs::symlink(
                outside.join("archive/2025-01.sqlite3"),
                fixture.state.join("archive/2025-01.sqlite3"),
            )
            .unwrap();
        }

        let refused = backup::write(&fixture.state, &fixture.backup);

        assert!(refused.is_err(), "is_link {is_link}");
        assert!(!fixture.backup.exists(), "is_link {is_link}");
    }
}

#[tokio::test]
async fn restore_is_refused_while_an_engine_holds_the_state_directory() {
    let fixture = Fixture::with_a_backup().await;
    let running = engine(&fixture.state).await;

    let before = names(fixture.root.path());
    let error = format!(
        "{:#}",
        backup::restore(&fixture.backup, &fixture.state).unwrap_err()
    );

    assert_eq!(
        error,
        "an engine is running on this state directory; stop it, then run the restore again"
    );
    assert_eq!(names(fixture.root.path()), before);
    running.inbox.ask(card("still-working")).await.unwrap();
}

type Damage = (&'static str, fn(&Fixture));

#[tokio::test]
async fn a_damaged_or_cut_short_backup_is_refused_whole() {
    let damage: [Damage; 7] = [
        ("does not match its manifest", |fixture| {
            let path = fixture.backup.join(backup::DATABASE);
            let mut bytes = fs::read(&path).unwrap();
            let middle = bytes.len() / 2;
            bytes[middle] ^= 0xff;
            private(&path, &bytes);
        }),
        ("does not match its manifest", |fixture| {
            let path = fixture.backup.join(backup::DATABASE);
            let bytes = fs::read(&path).unwrap();
            private(&path, &bytes[..bytes.len() / 2]);
        }),
        ("does not match its manifest", |fixture| {
            private(&fixture.backup.join(backup::IDENTITY), b"\"changed\"\n");
        }),
        ("manifest is damaged or cut short", |fixture| {
            let path = fixture.backup.join(backup::MANIFEST);
            let bytes = fs::read(&path).unwrap();
            private(&path, &bytes[..bytes.len() / 2]);
        }),
        ("it has no manifest", |fixture| {
            fs::remove_file(fixture.backup.join(backup::MANIFEST)).unwrap();
        }),
        ("is missing", |fixture| {
            fs::remove_file(fixture.backup.join(backup::POLICY)).unwrap();
        }),
        ("its manifest does not list", |fixture| {
            private(&fixture.backup.join("extra.json"), b"{}\n");
        }),
    ];
    for (reason, break_it) in damage {
        let fixture = Fixture::with_a_backup().await;
        break_it(&fixture);
        let error = fixture.refused();
        assert!(error.contains(reason), "{reason}: {error}");
        assert!(backup::verify(&fixture.backup).is_err());
    }
}

#[tokio::test]
async fn paths_that_leave_the_backup_and_links_inside_it_are_refused() {
    for path in [
        "../state/installation.json",
        "/etc/hostname",
        "a/../../b",
        ".",
    ] {
        let fixture = Fixture::with_a_backup().await;
        fixture.rewrite_manifest(|manifest| {
            manifest["files"][0]["path"] = json!(path);
        });
        let error = fixture.refused();
        assert!(error.contains("outside the backup"), "{path}: {error}");
    }

    let fixture = Fixture::with_a_backup().await;
    fixture.rewrite_manifest(|manifest| {
        manifest["files"][0]["path"] = json!("secret-store.json");
    });
    assert!(fixture.refused().contains("does not restore"));

    let fixture = Fixture::with_a_backup().await;
    let outside = fixture.root.path().join("outside.json");
    fs::rename(fixture.backup.join(backup::IDENTITY), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, fixture.backup.join(backup::IDENTITY)).unwrap();
    assert!(
        fixture
            .refused()
            .contains("links and folders inside a backup are refused")
    );

    let fixture = Fixture::with_a_backup().await;
    fs::hard_link(
        fixture.backup.join(backup::IDENTITY),
        fixture.root.path().join("second-name.json"),
    )
    .unwrap();
    assert!(
        fixture
            .refused()
            .contains("links and folders inside a backup are refused")
    );

    let fixture = Fixture::with_a_backup().await;
    fs::DirBuilder::new()
        .mode(0o700)
        .create(fixture.backup.join("folder"))
        .unwrap();
    assert!(
        fixture
            .refused()
            .contains("links and folders inside a backup are refused")
    );
}

#[tokio::test]
async fn a_backup_from_a_newer_schema_or_format_is_refused_with_one_reason_and_one_step() {
    let fixture = Fixture::with_a_backup().await;
    let known = questions_version(&fixture.backup.join(backup::DATABASE));
    Connection::open(fixture.backup.join(backup::DATABASE))
        .unwrap()
        .execute("UPDATE questions_schema SET version=99", [])
        .unwrap();
    fixture.list_again(backup::DATABASE);
    fixture.rewrite_manifest(|manifest| manifest["schema"]["questions"] = json!(99));
    assert_eq!(
        fixture.refused(),
        format!(
            "this backup was written by a newer Goblins: its questions tables are at version 99, and this build knows versions up to {known}; restore it with the build that wrote it or a newer one"
        )
    );

    let fixture = Fixture::with_a_backup().await;
    fixture.rewrite_manifest(|manifest| manifest["schema"]["not_built_yet"] = json!(1));
    assert_eq!(
        fixture.refused(),
        "this backup was written by a newer Goblins: it holds not_built_yet tables this build does not know; restore it with the build that wrote it or a newer one"
    );

    let fixture = Fixture::with_a_backup().await;
    fixture.rewrite_manifest(|manifest| {
        manifest["format_version"] = json!(3);
        manifest["added_later"] = json!(true);
    });
    assert_eq!(
        fixture.refused(),
        "this backup is in format 3, and this build reads formats up to 2; restore it with the build that wrote it or a newer one"
    );
}

const ARCHIVED_MONTH: &str = "archive/2025-01.sqlite3";

async fn a_backup_holding_an_archived_month_marked(application_id: i64, version: i64) -> Fixture {
    let fixture = Fixture::new();
    engine(&fixture.state).await.stop().await;
    archive_month(&fixture.state, "2025-01");
    name_in_the_archive_index(&fixture.state, "2025-01");
    backup::write(&fixture.state, &fixture.backup).unwrap();
    let month = Connection::open(fixture.backup.join(ARCHIVED_MONTH)).unwrap();
    month
        .pragma_update(None, "application_id", application_id)
        .unwrap();
    month.pragma_update(None, "user_version", version).unwrap();
    drop(month);
    fixture.list_again(ARCHIVED_MONTH);
    fixture
}

#[tokio::test]
async fn a_backup_whose_archived_month_a_newer_build_wrote_or_another_program_made_is_refused_whole()
 {
    const ARCHIVE_APPLICATION_ID: i64 = 0x4742_4841;
    let current = a_backup_holding_an_archived_month_marked(ARCHIVE_APPLICATION_ID, 1).await;
    backup::verify(&current.backup).unwrap();

    let newer = a_backup_holding_an_archived_month_marked(ARCHIVE_APPLICATION_ID, 99).await;
    assert_eq!(
        newer.refused(),
        "this backup was written by a newer Goblins: its archive/2025-01.sqlite3 is at version 99, and this build knows versions up to 1; restore it with the build that wrote it or a newer one"
    );
    let elsewhere = newer.root.path().join("other-machine/state");
    assert!(backup::clone(&newer.backup, &elsewhere).is_err());
    assert!(!elsewhere.exists());

    let foreign = a_backup_holding_an_archived_month_marked(0x0102_0304, 1).await;
    assert_eq!(
        foreign.refused(),
        "the backup's archive/2025-01.sqlite3 is not a Goblins archive"
    );
}

#[tokio::test]
async fn restoring_again_first_finishes_a_restore_that_stopped_after_the_swap() {
    let fixture = Fixture::with_a_backup().await;
    let replaced = fixture.root.path().join("state.restoring-fixture");
    fs::DirBuilder::new().mode(0o700).create(&replaced).unwrap();
    private(&replaced.join("secrets/file-key"), b"carried");
    private(
        &fixture.state.join("restore-pending.json"),
        &pending(&fixture.state),
    );

    backup::restore(&fixture.backup, &fixture.state).unwrap();

    assert_eq!(
        fs::read(fixture.state.join("secrets/file-key")).unwrap(),
        b"carried"
    );
}

#[tokio::test]
async fn an_engine_start_finishes_a_restore_that_stopped_after_the_swap() {
    let fixture = Fixture::new();
    engine(&fixture.state).await.stop().await;
    let replaced = fixture.root.path().join("state.restoring-fixture");
    fs::DirBuilder::new().mode(0o700).create(&replaced).unwrap();
    private(&replaced.join("secrets/file-key"), b"carried");
    private(&replaced.join(backup::DATABASE), b"replaced database");
    private(&replaced.join(backup::IDENTITY), b"\"replaced\"\n");
    private(&replaced.join("connection.json"), b"{}\n");
    private(
        &fixture.state.join("restore-pending.json"),
        &pending(&fixture.state),
    );

    engine(&fixture.state).await.stop().await;

    assert_eq!(
        fs::read(fixture.state.join("secrets/file-key")).unwrap(),
        b"carried"
    );
    assert!(!fixture.state.join("restore-pending.json").exists());
    assert!(!fixture.state.join("connection.json").exists());
    let kept = fixture.root.path().join("state.before-restore-1");
    assert_eq!(
        names(&kept),
        ["connection.json", backup::IDENTITY, backup::DATABASE]
    );
    assert!(!replaced.exists());
    assert_ne!(
        fs::read(fixture.state.join(backup::IDENTITY)).unwrap(),
        b"\"replaced\"\n"
    );
}

fn pending(state: &Path) -> Vec<u8> {
    let entries: Vec<_> = [backup::DATABASE, backup::POLICY, backup::IDENTITY]
        .into_iter()
        .filter(|name| state.join(name).exists())
        .map(|name| {
            let path = state.join(name);
            backup::Entry {
                path: name.into(),
                bytes: path.metadata().unwrap().len(),
                sha256: sha256(&path),
            }
        })
        .collect();
    let hash = hex::encode(Sha256::digest(
        serde_json::to_vec(&(entries, Vec::<String>::new())).unwrap(),
    ));
    serde_json::to_vec(&json!({"staging":"state.restoring-fixture","kept":"state.before-restore-1","staged_sha256":hash})).unwrap()
}

fn one(database: &Path, query: &str) -> String {
    Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap()
        .query_row(query, [], |row| row.get(0))
        .unwrap()
}

fn rows(database: &Path, table: &str) -> i64 {
    Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap()
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
}

const ORCHESTRATION: &str = "SELECT namespace FROM orchestration_meta_v1";
const SEMANTIC: &str = "SELECT namespace FROM semantic_namespace_v1";
const BRIDGED: &str = "chat_bridges_v1";
const PHONE_ADDRESS: &str = "phone_listener_v1";

async fn a_backup_holding_caches_and_tokens() -> Fixture {
    let fixture = Fixture::new();
    let engine = engine(&fixture.state).await;
    engine.inbox.ask(card("before-the-backup")).await.unwrap();
    engine.stop().await;
    Connection::open(fixture.state.join(backup::DATABASE))
        .unwrap()
        .execute_batch(
            "INSERT INTO chat_bridges_v1(chat_id,token_hash,scope) VALUES('chat','bridge-hash','{}');
             INSERT INTO orchestration_cache_digests_v1(scope,revision,digest) VALUES('project',1,'digest');
             INSERT INTO redis_indexes_v1(name,model,dimension,created_at_ms,last_used_ms) VALUES('index','model',8,1,1);
             INSERT INTO mobile_devices_v1(id,label,scope,created_at_ms,expires_at_ms,status,token_hash,kind,key_hash)
             VALUES('phone','Phone','[]',1,9000000000000,'paired','token','owner_phone','key');
             INSERT INTO phone_listener_v1(singleton,origin,port) VALUES(1,'https://original.example.ts.net',47100);",
        )
        .unwrap();
    backup::write(&fixture.state, &fixture.backup).unwrap();
    fixture
}

#[tokio::test]
async fn a_clone_is_a_new_installation_with_its_own_cache_namespaces_and_none_of_the_originals_tokens()
 {
    let fixture = a_backup_holding_caches_and_tokens().await;
    let original = fixture.state.join(backup::DATABASE);
    let original_identity = fs::read(fixture.state.join(backup::IDENTITY)).unwrap();
    let elsewhere = fixture.root.path().join("other-machine/state");

    let cloned = backup::clone(&fixture.backup, &elsewhere).unwrap();

    let copy = elsewhere.join(backup::DATABASE);
    assert!(cloned.previous.is_none());
    assert_eq!(mode(&elsewhere), 0o700);
    assert_eq!(mode(&elsewhere.join(backup::IDENTITY)), 0o600);
    assert_ne!(
        fs::read(elsewhere.join(backup::IDENTITY)).unwrap(),
        original_identity
    );
    assert_ne!(one(&copy, ORCHESTRATION), one(&original, ORCHESTRATION));
    assert_ne!(one(&copy, SEMANTIC), one(&original, SEMANTIC));
    for table in [
        BRIDGED,
        "orchestration_cache_digests_v1",
        "redis_indexes_v1",
        "semantic_manifest_v1",
        PHONE_ADDRESS,
    ] {
        assert_eq!(rows(&copy, table), 0, "{table}");
    }
    assert_eq!(rows(&original, BRIDGED), 1, "the original keeps its own");
    assert_eq!(
        rows(&original, PHONE_ADDRESS),
        1,
        "the original keeps its own"
    );
    assert_eq!(
        one(
            &copy,
            "SELECT status FROM mobile_devices_v1 WHERE id='phone'"
        ),
        "revoked"
    );
    let engine = engine(&elsewhere).await;
    let cards = engine.inbox.cards().await.unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].question.id, "before-the-backup");
}

#[tokio::test]
async fn a_clone_never_runs_as_the_original_installation_and_two_clones_are_two_installations() {
    let fixture = a_backup_holding_caches_and_tokens().await;
    let original = Controller::open(&fixture.state).unwrap().installation_id;
    let (first, second) = (
        fixture.root.path().join("first-machine/state"),
        fixture.root.path().join("second-machine/state"),
    );
    let restored_here = fixture.root.path().join("same-machine/state");

    backup::clone(&fixture.backup, &first).unwrap();
    backup::clone(&fixture.backup, &second).unwrap();
    backup::restore(&fixture.backup, &restored_here).unwrap();

    let first = Controller::open(&first).unwrap().installation_id;
    let second = Controller::open(&second).unwrap().installation_id;
    let same = Controller::open(&restored_here).unwrap().installation_id;
    assert!(uuid::Uuid::parse_str(&first).is_ok(), "{first}");
    assert_ne!(first, original);
    assert_ne!(second, original);
    assert_ne!(first, second);
    assert_eq!(
        same, original,
        "a restore on the same machine keeps its identity"
    );
    assert_eq!(
        rows(&restored_here.join(backup::DATABASE), PHONE_ADDRESS),
        1,
        "a restore on the same machine keeps its phone address"
    );
}

#[tokio::test]
async fn a_clone_over_an_existing_state_keeps_that_machines_keys_and_takes_a_new_identity() {
    let fixture = a_backup_holding_caches_and_tokens().await;
    let there = fixture.root.path().join("other-machine/state");
    engine(&there).await.stop().await;
    let its_identity = fs::read(there.join(backup::IDENTITY)).unwrap();
    let its_key = format!("kept-{}", uuid::Uuid::new_v4().simple());
    private(&there.join("secrets/file-key"), its_key.as_bytes());

    let cloned = backup::clone(&fixture.backup, &there).unwrap();

    assert!(cloned.previous.is_some());
    let identity = fs::read(there.join(backup::IDENTITY)).unwrap();
    assert_ne!(identity, its_identity);
    assert_ne!(
        identity,
        fs::read(fixture.state.join(backup::IDENTITY)).unwrap()
    );
    assert_eq!(
        fs::read(there.join("secrets/file-key")).unwrap(),
        its_key.as_bytes()
    );
    assert_eq!(rows(&there.join(backup::DATABASE), BRIDGED), 0);
}

#[tokio::test]
async fn a_clone_is_refused_whole_like_a_restore() {
    let fixture = a_backup_holding_caches_and_tokens().await;
    let copy = fixture.backup.join(backup::DATABASE);
    let bytes = fs::read(&copy).unwrap();
    private(&copy, &bytes[..bytes.len() / 2]);
    let elsewhere = fixture.root.path().join("other-machine/state");

    let error = backup::clone(&fixture.backup, &elsewhere).unwrap_err();

    assert!(
        format!("{error:#}").contains("does not match its manifest"),
        "{error:#}"
    );
    assert!(!elsewhere.exists());
}

#[tokio::test]
async fn durable_files_travel_together_and_a_missing_journal_blocks_restore() {
    let fixture = Fixture::new();
    engine(&fixture.state).await.stop().await;
    let journal = "chats/instance/turn/events.jsonl";
    let files = [
        journal,
        "chats/instance/turn/result.json",
        "chats/instance/pi-state/session.jsonl",
        "attachments/project/content",
        "computer/project/picture",
        "notes/project/readme.md",
        "config/settings.json",
    ];
    for name in files {
        private(&fixture.state.join(name), b"{}\n");
    }
    private(
        &fixture.state.join("chats/instance/turn/launch.json"),
        b"private",
    );
    let written = backup::write(&fixture.state, &fixture.backup).unwrap();
    let target = fixture.root.path().join("target");
    backup::clone(&fixture.backup, &target).unwrap();
    for name in files {
        assert_eq!(fs::read(target.join(name)).unwrap(), b"{}\n");
        assert_eq!(mode(&target.join(name)), 0o600);
    }
    assert!(!target.join("chats/instance/turn/launch.json").exists());
    assert!(
        written
            .left_out
            .iter()
            .any(|name| name.ends_with("launch.json"))
    );
    fs::remove_file(fixture.backup.join(journal)).unwrap();
    fixture.rewrite_manifest(|manifest| {
        manifest["files"]
            .as_array_mut()
            .unwrap()
            .retain(|entry| entry["path"] != journal);
    });
    assert!(fixture.refused().contains("inventory"));
}

#[tokio::test]
async fn a_future_module_is_refused_before_controller_or_database_writes() {
    for change in [
        "UPDATE questions_schema SET version=999",
        "CREATE TABLE future_schema(singleton INTEGER, version INTEGER)",
    ] {
        let fixture = Fixture::new();
        engine(&fixture.state).await.stop().await;
        let path = fixture.state.join(backup::DATABASE);
        Connection::open(&path)
            .unwrap()
            .execute_batch(&format!("PRAGMA journal_mode=DELETE; {change}"))
            .unwrap();
        fs::remove_file(fixture.state.join(backup::IDENTITY)).unwrap();
        fs::remove_file(fixture.state.join("controller.lock")).unwrap();
        let before = tree(&fixture.state);
        assert!(StateStore::open(&path).is_err());
        assert_eq!(tree(&fixture.state), before);
        assert!(Controller::open(&fixture.state).is_err());
        assert_eq!(tree(&fixture.state), before);
    }
}

#[tokio::test]
async fn an_incomplete_swap_never_releases_the_previous_state_or_starts() {
    let fixture = Fixture::with_a_backup().await;
    let staging = fixture.root.path().join("state.restoring-fixture");
    private(&staging.join("secrets/file-key"), b"held");
    private(
        &fixture.state.join("restore-pending.json"),
        &pending(&fixture.state),
    );
    private(&fixture.state.join(backup::POLICY), b"damaged");
    let before = tree(fixture.root.path());

    assert!(Controller::open(&fixture.state).is_err());
    assert_eq!(tree(fixture.root.path()), before);
}

#[tokio::test]
async fn the_copy_excludes_uncommitted_changes_and_requires_every_indexed_attachment() {
    let fixture = Fixture::new();
    let running = engine(&fixture.state).await;
    let database = fixture.state.join(backup::DATABASE);
    let writer = Connection::open(&database).unwrap();
    let digest = hex::encode(Sha256::digest(b"document"));
    let file = fixture.state.join("attachments/one").join(&digest);
    private(&file, b"document");
    writer.execute(
        "INSERT INTO chat_attachments_v1 VALUES('chat','operation','one',?1,'notes','text',8,NULL,NULL,1)", [&digest]
    ).unwrap();
    writer
        .execute_batch("BEGIN IMMEDIATE; DELETE FROM chat_attachments_v1;")
        .unwrap();

    let written = backup::write(&fixture.state, &fixture.backup).unwrap();
    writer.execute_batch("ROLLBACK").unwrap();
    assert!(
        written.manifest.tables[backup::DATABASE]
            .iter()
            .any(|name| name == "project_notes_v1")
    );
    assert_eq!(
        rows(
            &fixture.backup.join(backup::DATABASE),
            "chat_attachments_v1"
        ),
        1
    );
    fs::remove_file(&file).unwrap();
    let broken = fixture.root.path().join("missing");
    assert!(backup::write(&fixture.state, &broken).is_err());
    assert!(!broken.exists());
    drop(writer);
    running.stop().await;
}

#[tokio::test]
async fn archived_launch_material_stays_off_the_copy_and_turn_paths_follow_the_clone() {
    let fixture = Fixture::new();
    let running = engine(&fixture.state).await;
    a_finished_chat_of_no_quest(&fixture.state);
    let launch = "chats/instance-loose/turn/launch.json";
    private(&fixture.state.join(launch), uuid::Uuid::new_v4().as_bytes());
    archive_everything(&Archive::new(running.store.clone(), &fixture.state)).await;
    running.stop().await;
    let query = "SELECT count(*) FROM archived_parts_v1 WHERE name LIKE '%/launch.json@%' AND length(body)>0";
    let count = |root: &Path| {
        Connection::open(root.join(ARCHIVED_MONTH))
            .unwrap()
            .query_row(query, [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(count(&fixture.state), 1);
    backup::write(&fixture.state, &fixture.backup).unwrap();
    let target = fixture.root.path().join("clone");
    backup::clone(&fixture.backup, &target).unwrap();
    assert_eq!(count(&target), 0);
    assert_eq!(count(&fixture.state), 1);
    assert_eq!(
        one(
            &target.join(backup::DATABASE),
            "SELECT json_extract(stored,'$.directory') FROM harness_turns WHERE chat_id='anchor'"
        ),
        target.join("chats/instance-anchor/turn").to_str().unwrap()
    );
}

#[tokio::test]
async fn future_archive_versions_are_refused_before_installation_writes() {
    let fixture = Fixture::new();
    engine(&fixture.state).await.stop().await;
    archive_month(&fixture.state, "2025-01");
    Connection::open(fixture.state.join(ARCHIVED_MONTH))
        .unwrap()
        .pragma_update(None, "user_version", 999)
        .unwrap();
    fs::remove_file(fixture.state.join(backup::IDENTITY)).unwrap();
    fs::remove_file(fixture.state.join("controller.lock")).unwrap();
    let before = tree(&fixture.state);

    assert!(Controller::open(&fixture.state).is_err());
    assert_eq!(tree(&fixture.state), before);
}
