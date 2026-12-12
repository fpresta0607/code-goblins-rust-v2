#![cfg(unix)]

use goblins_core::{
    backup,
    controller::Controller,
    questions::{Question, QuestionInbox},
    state::StateStore,
};
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

struct Ran {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl Ran {
    fn json(&self) -> Value {
        assert_eq!(self.code, Some(0), "{}", self.stderr);
        serde_json::from_str(&self.stdout).unwrap()
    }

    fn refusal(&self) -> &str {
        assert_eq!(self.code, Some(1), "{}{}", self.stdout, self.stderr);
        assert_eq!(self.stdout, "");
        self.stderr
            .strip_prefix("Error: ")
            .unwrap_or_else(|| panic!("{}", self.stderr))
            .trim_end()
    }
}

struct Engine {
    _controller: Controller,
    store: StateStore,
    cards: QuestionInbox,
}

impl Engine {
    async fn open(state: &Path) -> Self {
        let controller = Controller::open(state).unwrap();
        let store = StateStore::open(state.join(backup::DATABASE)).unwrap();
        Self {
            cards: QuestionInbox::open(store.clone()).await.unwrap(),
            store,
            _controller: controller,
        }
    }

    async fn ask(&self, id: &str) {
        self.cards
            .ask(Question {
                id: id.into(),
                project_id: "one".into(),
                prompt: format!("Decide {id}?"),
                choices: vec!["Yes".into()],
                recommended: Some(0),
            })
            .await
            .unwrap();
    }

    async fn stop(self) {
        let closed = self.store.when_closed();
        drop(self);
        closed.await;
    }
}

struct Fixture {
    root: TempDir,
    state: PathBuf,
    backup: PathBuf,
    install: PathBuf,
    only_in_a_key_file: String,
}

fn private(path: &Path, bytes: &[u8]) {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path.parent().unwrap())
        .unwrap();
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    std::io::Write::write_all(&mut options.open(path).unwrap(), bytes).unwrap();
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let fixture = Self {
            state: base.join("state"),
            backup: base.join("backup"),
            install: base.join("install"),
            only_in_a_key_file: format!("marker-{}", uuid::Uuid::new_v4().simple()),
            root,
        };
        let engine = Engine::open(&fixture.state).await;
        engine.ask("before-the-backup").await;
        engine.stop().await;
        for kept_out in ["secrets/file-key", "connection.json"] {
            private(
                &fixture.state.join(kept_out),
                fixture.only_in_a_key_file.as_bytes(),
            );
        }
        for installed in ["versions/abc/bin/goblinsd", "selection.json"] {
            private(&fixture.install.join(installed), b"installed\n");
        }
        fixture
    }

    fn goblinsd(&self, arguments: &[&str]) -> Ran {
        let output = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
            .arg("--state-dir")
            .arg(&self.state)
            .args(arguments)
            .current_dir(self.root.path())
            .env("RUST_BACKTRACE", "0")
            .env_remove("RUST_LIB_BACKTRACE")
            .output()
            .unwrap();
        let ran = Ran {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        };
        assert!(
            !ran.stdout.contains(&self.only_in_a_key_file)
                && !ran.stderr.contains(&self.only_in_a_key_file),
            "the command printed a value that was only in a key file"
        );
        ran
    }

    async fn cards(&self) -> Vec<String> {
        let engine = Engine::open(&self.state).await;
        let mut ids: Vec<String> = engine
            .cards
            .cards()
            .await
            .unwrap()
            .into_iter()
            .map(|card| card.question.id)
            .collect();
        engine.stop().await;
        ids.sort();
        ids
    }
}

#[tokio::test]
async fn backup_writes_a_verified_copy_and_says_how_keys_are_handled() {
    let fixture = Fixture::new().await;

    let answer = fixture.goblinsd(&["backup", "--to", "backup"]).json();

    assert_eq!(answer["backup"], fixture.backup.to_str().unwrap());
    assert_eq!(answer["format_version"], 2);
    let files: Vec<&str> = answer["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            assert_eq!(file["sha256"].as_str().unwrap().len(), 64);
            file["path"].as_str().unwrap()
        })
        .collect();
    assert_eq!(files, [backup::IDENTITY, backup::DATABASE]);
    assert_eq!(
        answer["left_out"],
        serde_json::json!(["connection.json", "controller.lock", "secrets"])
    );
    assert_eq!(answer["keys"], backup::KEYS);
    backup::verify(&fixture.backup).unwrap();
    for name in [backup::MANIFEST, backup::IDENTITY, backup::DATABASE] {
        let bytes = fs::read(fixture.backup.join(name)).unwrap();
        assert!(
            !bytes
                .windows(fixture.only_in_a_key_file.len())
                .any(|window| window == fixture.only_in_a_key_file.as_bytes())
        );
    }
}

#[cfg(target_os = "linux")]
const SYNC_LOG: &str = r#"
#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <unistd.h>
int fsync(int fd) {
    char link[64], path[4096];
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
    ssize_t length = readlink(link, path, sizeof path - 1);
    if (length > 0) {
        path[length] = '\n';
        int log = open(getenv("SYNC_LOG"), O_WRONLY | O_APPEND | O_CREAT, 0600);
        if (write(log, path, length + 1) < 0) abort();
        close(log);
    }
    return ((int (*)(int))dlsym(RTLD_NEXT, "fsync"))(fd);
}
"#;

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_backup_and_every_folder_in_it_are_on_the_disk_when_it_returns() {
    let fixture = Fixture::new().await;
    private(&fixture.state.join("archive/2025-01.sqlite3"), b"");
    let shim = fixture.root.path().join("sync-log.so");
    private(&fixture.root.path().join("sync-log.c"), SYNC_LOG.as_bytes());
    let built = Command::new("cc")
        .args(["-shared", "-fPIC", "-o"])
        .arg(&shim)
        .arg(fixture.root.path().join("sync-log.c"))
        .arg("-ldl")
        .status()
        .unwrap();
    assert!(built.success());
    let log = fixture.root.path().join("synced");

    let ran = Command::new(env!("CARGO_BIN_EXE_goblinsd"))
        .arg("--state-dir")
        .arg(&fixture.state)
        .arg("backup")
        .arg("--to")
        .arg(&fixture.backup)
        .env("LD_PRELOAD", &shim)
        .env("SYNC_LOG", &log)
        .output()
        .unwrap();

    assert!(
        ran.status.success(),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let synced = fs::read_to_string(log).unwrap();
    for folder in [
        fixture.backup.join("archive"),
        fixture.backup.clone(),
        fixture.backup.parent().unwrap().to_owned(),
    ] {
        assert!(
            synced.lines().any(|line| Path::new(line) == folder),
            "{} was not synced:\n{synced}",
            folder.display()
        );
    }
}

#[tokio::test]
async fn backup_fails_without_writing_over_a_path_that_exists() {
    let fixture = Fixture::new().await;
    private(&fixture.backup.join("already-here.txt"), b"mine\n");

    let ran = fixture.goblinsd(&["backup", "--to", fixture.backup.to_str().unwrap()]);

    assert!(ran.refusal().contains("already exists"));
    assert_eq!(
        fs::read(fixture.backup.join("already-here.txt")).unwrap(),
        b"mine\n"
    );
    assert_eq!(fs::read_dir(&fixture.backup).unwrap().count(), 1);
}

#[tokio::test]
async fn restore_brings_the_backup_back_and_names_the_state_it_kept() {
    let fixture = Fixture::new().await;
    fixture.goblinsd(&["backup", "--to", "backup"]).json();
    let later = Engine::open(&fixture.state).await;
    later.ask("after-the-backup").await;
    later.stop().await;

    let answer = fixture.goblinsd(&["restore", "--from", "backup"]).json();

    assert_eq!(answer["restored"], fixture.state.to_str().unwrap());
    let kept = PathBuf::from(answer["previous_state"].as_str().unwrap());
    assert!(kept.join(backup::DATABASE).is_file());
    assert_eq!(answer["keys"], backup::KEYS);
    assert!(
        answer["in_flight"]
            .as_str()
            .unwrap()
            .contains("shows as uncertain")
    );
    assert_eq!(fixture.cards().await, ["before-the-backup"]);
    assert_eq!(
        fs::read(fixture.state.join("secrets/file-key")).unwrap(),
        fixture.only_in_a_key_file.as_bytes()
    );
}

#[tokio::test]
async fn restore_as_a_clone_gives_the_copy_a_new_identity_and_says_so() {
    let fixture = Fixture::new().await;
    fixture.goblinsd(&["backup", "--to", "backup"]).json();
    let original = fs::read(fixture.state.join(backup::IDENTITY)).unwrap();

    let same = fixture.goblinsd(&["restore", "--from", "backup"]).json();
    let kept = fs::read(fixture.state.join(backup::IDENTITY)).unwrap();
    let cloned = fixture
        .goblinsd(&["restore", "--from", "backup", "--as-clone"])
        .json();

    assert_eq!(same["clone"], Value::Null);
    assert_eq!(kept, original);
    assert!(
        cloned["clone"]
            .as_str()
            .unwrap()
            .contains("new installation"),
        "{cloned}"
    );
    assert_ne!(
        fs::read(fixture.state.join(backup::IDENTITY)).unwrap(),
        original
    );
    assert_eq!(fixture.cards().await, ["before-the-backup"]);
}

#[tokio::test]
async fn restore_as_a_clone_is_refused_without_a_backup_and_changes_nothing() {
    let fixture = Fixture::new().await;
    let identity = fs::read(fixture.state.join(backup::IDENTITY)).unwrap();

    let ran = fixture.goblinsd(&["restore", "--from", "missing", "--as-clone"]);

    assert!(
        ran.refusal().contains("there is no backup"),
        "{}",
        ran.stderr
    );
    assert_eq!(
        fs::read(fixture.state.join(backup::IDENTITY)).unwrap(),
        identity
    );
}

#[tokio::test]
async fn restore_fails_whole_on_a_damaged_backup_or_a_running_engine() {
    let fixture = Fixture::new().await;
    fixture.goblinsd(&["backup", "--to", "backup"]).json();
    let later = Engine::open(&fixture.state).await;
    later.ask("after-the-backup").await;

    let ran = fixture.goblinsd(&["restore", "--from", "backup"]);
    assert_eq!(
        ran.refusal(),
        "an engine is running on this state directory; stop it, then run the restore again"
    );
    later.stop().await;

    let copy = fixture.backup.join(backup::DATABASE);
    let bytes = fs::read(&copy).unwrap();
    private(&copy, &bytes[..bytes.len() / 2]);
    let ran = fixture.goblinsd(&["restore", "--from", "backup"]);
    assert!(ran.refusal().contains("does not match its manifest"));

    assert_eq!(
        fixture.cards().await,
        ["after-the-backup", "before-the-backup"]
    );
    assert_eq!(fs::read_dir(fixture.root.path()).unwrap().count(), 3);
}

#[tokio::test]
async fn uninstall_lists_first_and_removes_only_after_confirm_with_a_backup() {
    let fixture = Fixture::new().await;
    let install = fixture.install.to_str().unwrap();

    let listed = fixture
        .goblinsd(&["uninstall", "--install-dir", install, "--remove-data"])
        .json();

    assert_eq!(listed["confirmed"], false);
    let removes: Vec<&str> = listed["removes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|removal| removal["path"].as_str().unwrap())
        .collect();
    assert!(removes.contains(&fixture.state.join(backup::DATABASE).to_str().unwrap()));
    assert!(removes.contains(&fixture.install.join("versions").to_str().unwrap()));
    assert!(listed["keeps"].as_array().unwrap().iter().any(|keep| {
        keep["path"] == fixture.state.join("secrets").to_str().unwrap()
            && keep["why"].as_str().unwrap().contains("saved keys")
    }));
    assert!(listed["next"].as_str().unwrap().contains("--confirm"));
    assert!(fixture.state.join(backup::DATABASE).is_file());
    assert!(fixture.install.join("versions").is_dir());
    assert!(!fixture.backup.exists());

    let done = fixture
        .goblinsd(&[
            "uninstall",
            "--install-dir",
            install,
            "--remove-data",
            "--backup",
            "backup",
            "--confirm",
        ])
        .json();

    assert_eq!(done["confirmed"], true);
    assert_eq!(done["backup"], fixture.backup.to_str().unwrap());
    assert_eq!(done["removed"].as_array().unwrap().len(), removes.len());
    backup::verify(&fixture.backup).unwrap();
    assert!(!fixture.state.join(backup::DATABASE).exists());
    assert!(!fixture.install.exists());
    assert_eq!(
        fs::read(fixture.state.join("secrets/file-key")).unwrap(),
        fixture.only_in_a_key_file.as_bytes()
    );
}

#[tokio::test]
async fn uninstall_fails_and_removes_nothing_when_confirm_names_no_backup() {
    let fixture = Fixture::new().await;
    let install = fixture.install.to_str().unwrap();

    let ran = fixture.goblinsd(&[
        "uninstall",
        "--install-dir",
        install,
        "--remove-data",
        "--confirm",
    ]);

    assert_eq!(
        ran.refusal(),
        "an uninstall takes a backup before it removes anything; name a new path for it with --backup"
    );
    assert!(fixture.state.join(backup::DATABASE).is_file());
    assert!(fixture.install.join("versions").is_dir());

    let ran = fixture.goblinsd(&[
        "uninstall",
        "--install-dir",
        fixture.state.to_str().unwrap(),
        "--backup",
        "backup",
        "--confirm",
    ]);
    assert!(ran.refusal().contains("is not a Goblins install"));
    assert!(!fixture.backup.exists());
}

#[tokio::test]
async fn direct_desktop_and_service_launch_refuse_a_future_database_before_writing() {
    let fixture = Fixture::new().await;
    let database = fixture.state.join(backup::DATABASE);
    rusqlite::Connection::open(&database)
        .unwrap()
        .execute_batch("PRAGMA journal_mode=DELETE; UPDATE questions_schema SET version=999")
        .unwrap();
    fs::remove_file(fixture.state.join(backup::IDENTITY)).unwrap();
    fs::remove_file(fixture.state.join("controller.lock")).unwrap();
    let before = fs::read(&database).unwrap();
    for arguments in [
        &["serve"][..],
        &[
            "serve",
            "--hc",
            "hc",
            "--ui-dist",
            "web",
            "--listen",
            "127.0.0.1:0",
        ],
        &[
            "serve",
            "--hc",
            "hc",
            "--ui-dist",
            "web",
            "--listen",
            "127.0.0.1:4729",
        ],
    ] {
        let ran = fixture.goblinsd(arguments);
        assert!(ran.refusal().contains("version 999"), "{}", ran.stderr);
        assert!(fs::read(&database).unwrap() == before);
        for name in [
            "controller.lock",
            backup::IDENTITY,
            "state.sqlite3-wal",
            "state.sqlite3-shm",
        ] {
            assert!(!fixture.state.join(name).exists());
        }
    }
}
