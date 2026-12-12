#![cfg(unix)]

use goblins_core::{
    backup,
    controller::Controller,
    projects::{ProjectService, RegisterProject},
    questions::{Question, QuestionInbox},
    state::StateStore,
    uninstall::{self, Request},
};
use rusqlite::Connection;
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

const STOP_FIRST: &str =
    "an engine is running on this state directory; stop it, then run the uninstall again";

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["-c", "commit.gpgsign=false"])
        .args(["-c", "user.name=Fixture"])
        .args(["-c", "user.email=fixture@example.invalid"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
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

fn paths(root: &Path) -> BTreeSet<String> {
    fn walk(root: &Path, at: &Path, seen: &mut BTreeSet<String>) {
        for entry in fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().display().to_string();
            if name.ends_with("-wal") || name.ends_with("-shm") {
                continue;
            }
            let is_folder = fs::symlink_metadata(&path).unwrap().is_dir();
            seen.insert(name);
            if is_folder {
                walk(root, &path, seen);
            }
        }
    }
    let mut seen = BTreeSet::new();
    walk(root, root, &mut seen);
    seen
}

struct Engine {
    _controller: Controller,
    store: StateStore,
    projects: std::sync::Arc<ProjectService>,
    cards: QuestionInbox,
}

impl Engine {
    async fn open(state: &Path) -> Self {
        let controller = Controller::open(state).unwrap();
        let store = StateStore::open(state.join(backup::DATABASE)).unwrap();
        Self {
            projects: ProjectService::open(store.clone(), controller.state_dir.clone())
                .await
                .unwrap(),
            cards: QuestionInbox::open(store.clone()).await.unwrap(),
            store,
            _controller: controller,
        }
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
    install: PathBuf,
    project: PathBuf,
    backup: PathBuf,
}

struct ProjectAsLeft {
    head: String,
    branches: String,
    status: String,
    tracked: Vec<u8>,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let fixture = Self {
            state: base.join("state"),
            install: base.join("install"),
            project: base.join("project"),
            backup: base.join("backup"),
            root,
        };
        fs::create_dir(&fixture.project).unwrap();
        git(&fixture.project, &["init", "-q", "-b", "main"]);
        fs::write(fixture.project.join("README.md"), "tracked\n").unwrap();
        fs::write(fixture.project.join(".gitignore"), "*.log\n").unwrap();
        git(&fixture.project, &["add", "."]);
        git(&fixture.project, &["commit", "-q", "-m", "first"]);
        git(&fixture.project, &["branch", "kept-branch"]);

        let engine = Engine::open(&fixture.state).await;
        engine
            .cards
            .ask(Question {
                id: "card".into(),
                project_id: "one".into(),
                prompt: "Keep this?".into(),
                choices: vec!["Yes".into()],
                recommended: Some(0),
            })
            .await
            .unwrap();
        engine
            .projects
            .register(RegisterProject {
                id: "one".into(),
                name: "One".into(),
                cwd: fixture.project.clone(),
            })
            .await
            .unwrap();
        for id in ["clear", "uncommitted", "unlanded", "ignored"] {
            engine
                .projects
                .create_worktree("one", id, "HEAD")
                .await
                .unwrap();
        }
        fs::write(
            fixture.worktree("uncommitted").join("draft.txt"),
            "unsaved\n",
        )
        .unwrap();
        fs::write(fixture.worktree("unlanded").join("work.txt"), "work\n").unwrap();
        git(&fixture.worktree("unlanded"), &["add", "work.txt"]);
        git(
            &fixture.worktree("unlanded"),
            &["commit", "-q", "-m", "work"],
        );
        fs::write(fixture.worktree("ignored").join("build.log"), "output\n").unwrap();
        engine.stop().await;

        private(&fixture.state.join("secrets/file-key"), b"kept key file");
        private(&fixture.state.join("chats/chat/turn/events.jsonl"), b"{}\n");
        private(&fixture.state.join(backup::POLICY), b"{\"fixture\":true}\n");
        private(&fixture.state.join("connection.json"), b"{}\n");
        for installed in [
            "versions/abc/bin/goblinsd",
            "selection.json",
            ".install.lock",
            "herdr-core/0.1.23/herdr-core",
            "notes.txt",
        ] {
            private(&fixture.install.join(installed), b"installed\n");
        }
        fixture
    }

    fn worktree(&self, id: &str) -> PathBuf {
        self.state.join("worktrees/one").join(id)
    }

    fn request(&self, remove_data: bool) -> Request {
        Request {
            state_dir: self.state.clone(),
            install_dir: Some(self.install.clone()),
            remove_data,
        }
    }

    fn project_as_left(&self) -> ProjectAsLeft {
        ProjectAsLeft {
            head: git(&self.project, &["rev-parse", "HEAD"]),
            branches: git(&self.project, &["branch", "--list"]),
            status: git(&self.project, &["status", "--porcelain"]),
            tracked: fs::read(self.project.join("README.md")).unwrap(),
        }
    }

    fn assert_project_untouched(&self, before: &ProjectAsLeft) {
        let after = self.project_as_left();
        assert_eq!(after.head, before.head);
        assert_eq!(after.branches, before.branches);
        assert_eq!(after.status, before.status);
        assert_eq!(after.tracked, before.tracked);
    }
}

fn listed(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    paths.into_iter().collect()
}

#[tokio::test]
async fn the_plan_lists_what_goes_and_what_stays_and_removes_nothing() {
    let fixture = Fixture::new().await;
    let before = paths(fixture.root.path());

    let plan = uninstall::plan(&fixture.request(true)).await.unwrap();

    assert_eq!(paths(fixture.root.path()), before);
    assert_eq!(
        listed(plan.removes.iter().map(|removal| removal.path.clone())),
        [
            fixture.install.join(".install.lock"),
            fixture.install.join("herdr-core"),
            fixture.install.join("versions"),
            fixture.install.join("selection.json"),
            fixture.state.join("connection.json"),
            fixture.state.join("controller.lock"),
            fixture.state.join(backup::POLICY),
            fixture.state.join(backup::IDENTITY),
            fixture.state.join(backup::DATABASE),
            fixture.worktree("clear"),
        ]
    );
    let kept = |path: PathBuf| {
        plan.keeps
            .iter()
            .find(|keep| keep.path == path)
            .unwrap_or_else(|| panic!("{} is not listed as kept", path.display()))
            .why
            .clone()
    };
    assert!(kept(fixture.install.join("notes.txt")).contains("installer did not write"));
    assert!(kept(fixture.state.join("secrets")).contains("saved keys"));
    assert!(kept(fixture.state.join("chats")).contains("transcripts"));
    assert!(kept(fixture.worktree("uncommitted")).contains("not committed"));
    assert!(kept(fixture.worktree("unlanded")).contains("have not landed"));
    assert!(kept(fixture.worktree("ignored")).contains("build.log"));
    assert!(kept(fixture.project.clone()).contains("never touched"));
    assert_eq!(
        plan.keeps.len(),
        7,
        "nothing is kept without being listed: {:?}",
        plan.keeps
    );
    assert!(plan.notes.iter().any(|note| note.contains("No branch")));
}

#[tokio::test]
async fn without_remove_data_only_the_installed_programs_go() {
    let fixture = Fixture::new().await;
    let project = fixture.project_as_left();
    let state_before = paths(&fixture.state);

    let plan = uninstall::plan(&fixture.request(false)).await.unwrap();
    assert!(
        plan.keeps
            .iter()
            .any(|keep| keep.path == fixture.state && keep.why.contains("--remove-data"))
    );
    let done = uninstall::run(&fixture.request(false), &fixture.backup)
        .await
        .unwrap();

    assert_eq!(done.backup, fixture.backup);
    backup::verify(&fixture.backup).unwrap();
    assert_eq!(
        paths(&fixture.install),
        BTreeSet::from(["notes.txt".to_owned()])
    );
    assert_eq!(done.removed.len(), 4);
    assert_eq!(paths(&fixture.state), state_before);
    fixture.assert_project_untouched(&project);
    let engine = Engine::open(&fixture.state).await;
    assert_eq!(engine.cards.cards().await.unwrap().len(), 1);
}

#[tokio::test]
async fn uninstall_backs_up_first_then_removes_what_the_backup_holds_and_clear_worktrees() {
    let fixture = Fixture::new().await;
    let project = fixture.project_as_left();

    let done = uninstall::run(&fixture.request(true), &fixture.backup)
        .await
        .unwrap();

    let manifest = backup::verify(&done.backup).unwrap();
    assert!(
        manifest
            .files
            .iter()
            .any(|file| file.path == backup::DATABASE)
    );
    for gone in [
        fixture.state.join(backup::DATABASE),
        fixture.state.join(backup::IDENTITY),
        fixture.state.join(backup::POLICY),
        fixture.state.join("connection.json"),
        fixture.state.join("controller.lock"),
        fixture.worktree("clear"),
        fixture.install.join("versions"),
        fixture.install.join("herdr-core"),
        fixture.install.join("selection.json"),
    ] {
        assert!(
            fs::symlink_metadata(&gone).is_err(),
            "{} is still there",
            gone.display()
        );
        assert!(done.removed.iter().any(|removal| removal.path == gone));
    }
    assert_eq!(
        fs::read(fixture.state.join("secrets/file-key")).unwrap(),
        b"kept key file"
    );
    assert!(fixture.state.join("chats/chat/turn/events.jsonl").exists());
    assert_eq!(
        fs::read_to_string(fixture.worktree("uncommitted").join("draft.txt")).unwrap(),
        "unsaved\n"
    );
    assert_eq!(
        fs::read_to_string(fixture.worktree("unlanded").join("work.txt")).unwrap(),
        "work\n"
    );
    assert_eq!(
        git(&fixture.worktree("unlanded"), &["log", "-1", "--format=%s"]),
        "work"
    );
    assert_eq!(
        fs::read_to_string(fixture.worktree("ignored").join("build.log")).unwrap(),
        "output\n"
    );
    for held in ["uncommitted", "unlanded", "ignored"] {
        assert!(
            done.kept
                .iter()
                .any(|keep| keep.path == fixture.worktree(held))
        );
    }
    fixture.assert_project_untouched(&project);
    let still_registered = git(&fixture.project, &["worktree", "list", "--porcelain"]);
    assert!(!still_registered.contains("/worktrees/one/clear"));
    assert!(still_registered.contains("/worktrees/one/unlanded"));

    backup::restore(&done.backup, &fixture.state).unwrap();
    let engine = Engine::open(&fixture.state).await;
    assert_eq!(engine.cards.cards().await.unwrap().len(), 1);
    assert_eq!(engine.projects.list().await.unwrap().len(), 1);
    assert_eq!(
        fs::read(fixture.state.join("secrets/file-key")).unwrap(),
        b"kept key file"
    );
}

#[tokio::test]
async fn untracked_work_is_kept_in_a_repository_that_hides_untracked_files_from_status() {
    let fixture = Fixture::new().await;
    git(
        &fixture.project,
        &["config", "status.showUntrackedFiles", "no"],
    );

    let done = uninstall::run(&fixture.request(true), &fixture.backup)
        .await
        .unwrap();

    assert_eq!(
        fs::read_to_string(fixture.worktree("uncommitted").join("draft.txt")).unwrap(),
        "unsaved\n"
    );
    assert!(
        done.kept
            .iter()
            .any(|keep| keep.path == fixture.worktree("uncommitted"))
    );
}

#[tokio::test]
async fn a_worktree_a_terminal_may_still_run_in_is_kept() {
    let fixture = Fixture::new().await;
    let inside = fixture.worktree("clear").join("web");
    Connection::open(fixture.state.join(backup::DATABASE))
        .unwrap()
        .execute(
            "INSERT INTO sessions(id,request_digest,priority,created_at_ms,data) VALUES('live','digest',0,0,?1)",
            [serde_json::json!({"record": {
                "cwd": inside,
                "launch_state": "running",
                "reservation_held": true,
                "updated_at_ms": 1,
            }})
            .to_string()],
        )
        .unwrap();

    let done = uninstall::run(&fixture.request(true), &fixture.backup)
        .await
        .unwrap();

    assert!(fixture.worktree("clear").join("README.md").exists());
    let kept = done
        .kept
        .iter()
        .find(|keep| keep.path == fixture.worktree("clear"))
        .unwrap();
    assert_eq!(kept.why, "a terminal may still be running in it");
}

#[tokio::test]
async fn uninstall_is_refused_while_an_engine_runs_or_where_it_could_remove_the_wrong_thing() {
    let fixture = Fixture::new().await;
    let before = paths(fixture.root.path());
    let refused = |error: anyhow::Error| {
        assert_eq!(
            paths(fixture.root.path()),
            before,
            "a refused uninstall changed something"
        );
        format!("{error:#}")
    };

    let running = Engine::open(&fixture.state).await;
    assert_eq!(
        refused(uninstall::plan(&fixture.request(true)).await.unwrap_err()),
        STOP_FIRST
    );
    assert_eq!(
        refused(
            uninstall::run(&fixture.request(true), &fixture.backup)
                .await
                .unwrap_err()
        ),
        STOP_FIRST
    );
    running.stop().await;

    let not_an_install = Request {
        install_dir: Some(fixture.project.clone()),
        ..fixture.request(true)
    };
    assert!(
        refused(
            uninstall::run(&not_an_install, &fixture.backup)
                .await
                .unwrap_err()
        )
        .contains("is not a Goblins install")
    );

    assert!(
        refused(
            uninstall::run(&fixture.request(true), &fixture.install.join("backup"))
                .await
                .unwrap_err()
        )
        .contains("outside what the uninstall removes")
    );

    fs::create_dir(&fixture.backup).unwrap();
    let error = uninstall::run(&fixture.request(true), &fixture.backup)
        .await
        .unwrap_err();
    assert!(format!("{error:#}").contains("already exists"));
    assert!(fixture.state.join(backup::DATABASE).exists());
    assert!(fixture.install.join("versions").exists());
    assert!(fixture.worktree("clear").exists());
}

#[test]
fn the_install_directory_is_found_from_an_installed_program_only() {
    let root = tempfile::tempdir().unwrap();
    let install = root.path().canonicalize().unwrap().join("install");
    let program = install.join("versions/abc/bin/goblinsd");
    private(&program, b"program\n");
    assert_eq!(uninstall::install_root_for(&program), None);
    private(&install.join("selection.json"), b"{}\n");
    assert_eq!(uninstall::install_root_for(&program), Some(install.clone()));
    let built = install.join("target/debug/goblinsd");
    private(&built, b"program\n");
    assert_eq!(uninstall::install_root_for(&built), None);
}

#[tokio::test]
async fn a_link_to_another_profile_or_an_unexpected_data_folder_blocks_removal() {
    for name in ["state", "install", "connection.json"] {
        let fixture = Fixture::new().await;
        let mut request = fixture.request(true);
        let link = fixture.root.path().join("link");
        match name {
            "state" => {
                std::os::unix::fs::symlink(&fixture.state, &link).unwrap();
                request.state_dir = link;
            }
            "install" => {
                std::os::unix::fs::symlink(&fixture.install, &link).unwrap();
                request.install_dir = Some(link);
            }
            _ => {
                fs::remove_file(fixture.state.join(name)).unwrap();
                private(&fixture.state.join(name).join("only-copy"), b"preserve");
            }
        }
        let before = paths(fixture.root.path());
        assert!(
            uninstall::run(&request, &fixture.backup).await.is_err(),
            "{name}"
        );
        assert_eq!(paths(fixture.root.path()), before);
    }
}

#[tokio::test]
async fn a_linked_policy_never_removes_work_or_another_profiles_files() {
    let fixture = Fixture::new().await;
    let other = fixture.root.path().join("other/state.sqlite3");
    private(&other, b"another profile");
    let policy = fixture.state.join(backup::POLICY);
    fs::remove_file(&policy).unwrap();
    std::os::unix::fs::symlink(&other, &policy).unwrap();
    let before = paths(fixture.root.path());

    assert!(
        uninstall::run(&fixture.request(true), &fixture.backup)
            .await
            .is_err()
    );
    assert_eq!(paths(fixture.root.path()), before);
    assert_eq!(fs::read(other).unwrap(), b"another profile");
}

#[tokio::test]
async fn uninstall_refuses_a_linked_worktrees_folder_without_tidying_it() {
    let fixture = Fixture::new().await;
    let managed = fixture.state.join("worktrees");
    let outside = fixture.root.path().join("outside");
    fs::rename(&managed, &outside).unwrap();
    fs::create_dir(outside.join("empty")).unwrap();
    std::os::unix::fs::symlink(&outside, managed).unwrap();
    let before = paths(fixture.root.path());

    assert!(
        uninstall::run(&fixture.request(true), &fixture.backup)
            .await
            .is_err()
    );
    assert_eq!(paths(fixture.root.path()), before);
}

#[tokio::test]
async fn uninstall_can_finish_after_an_interrupted_version_purge() {
    let fixture = Fixture::new().await;
    let bin = fixture.install.join("versions/abc/bin");
    if bin.metadata().unwrap().uid() == 0 {
        return;
    }
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o500)).unwrap();
    let first = uninstall::run(&fixture.request(true), &fixture.backup).await;
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(first.is_err());
    assert!(!fixture.install.join("herdr-core").exists());
    assert!(fixture.install.join("selection.json").exists());
    assert!(fixture.state.join(backup::DATABASE).exists());

    let retry = fixture.root.path().join("retry");
    uninstall::run(&fixture.request(true), &retry)
        .await
        .unwrap();
    backup::verify(&fixture.backup).unwrap();
    backup::verify(&retry).unwrap();
    assert_eq!(
        paths(&fixture.install),
        BTreeSet::from(["notes.txt".into()])
    );
    assert!(!fixture.state.join(backup::DATABASE).exists());
}
