#![cfg(unix)]

use goblins_core::{
    owner_cards::{Asker, CardError, OwnerCards, RunAsk, RunEnd, RunLimits, RunState},
    projects::{ProjectService, RegisterProject},
    resources::ResourcePolicy,
    session::SessionService,
};
use rusqlite::{Connection, params};
use std::{
    fs,
    io::Read,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, mpsc},
    task::{Context, Waker},
    time::Duration,
};
use tempfile::TempDir;

const PEER: &str = r#"#!/usr/bin/python3
import json,sys
for line in sys.stdin:
 r=json.loads(line)
 result={'generation':1,'version':'0.1.23','core':{'id':'cards-core','name':'fixture'},'framed':False,'methods':['hello'],'features':[]}
 print(json.dumps({'jsonrpc':'2.0','id':r['id'],'result':result}),flush=True)
"#;

fn peer() -> PathBuf {
    static DIRECTORY: OnceLock<TempDir> = OnceLock::new();
    let directory = DIRECTORY.get_or_init(|| {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("hc");
        fs::write(&path, PEER).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o500)).unwrap();
        directory
    });
    directory.path().join("hc")
}

struct Fixture {
    root: TempDir,
    project: PathBuf,
    sessions: Arc<SessionService>,
    projects: Arc<ProjectService>,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        fs::create_dir(&project).unwrap();
        let state_dir = root.path().join("state");
        let sessions = SessionService::open(
            &state_dir,
            &peer(),
            "cards-test",
            ResourcePolicy {
                host_memory_reserve_bytes: 0,
                host_memory_reserve_percent: 0,
                memory_budget_bytes: Some(1024 * 1024 * 1024),
                cpu_slot_budget: Some(2),
                max_concurrent_jobs: 2,
                disk_floor_bytes: 0,
                max_snapshot_age_ms: 60_000,
            },
        )
        .await
        .unwrap();
        let projects = ProjectService::open(sessions.store.clone(), state_dir)
            .await
            .unwrap();
        projects
            .register(RegisterProject {
                id: "project".into(),
                name: "Project".into(),
                cwd: project.clone(),
            })
            .await
            .unwrap();
        let fixture = Self {
            root,
            project,
            sessions,
            projects,
        };
        fixture.converse("ceo", fixture.root.path(), "project_readonly");
        fixture
    }

    fn converse(&self, chat_id: &str, cwd: &Path, mode: &str) {
        let stored = serde_json::json!({"spec":{"executable":"/usr/bin/true","cwd":cwd,"options":{"sandbox":{"mode":mode}}}});
        Connection::open(self.root.path().join("state/state.sqlite3"))
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO harness_chats(id,stored) VALUES(?1,?2)",
                params![chat_id, stored.to_string()],
            )
            .unwrap();
    }

    async fn request(
        &self,
        cards: &OwnerCards,
        chat_id: &str,
        argv: &[&str],
        folder: &Path,
    ) -> Result<goblins_core::owner_cards::RunReply, CardError> {
        cards
            .requests()
            .ask(
                Asker::Ceo {
                    chat_id: chat_id.into(),
                },
                RunAsk {
                    id: "check".into(),
                    argv: argv.iter().map(|argument| (*argument).to_owned()).collect(),
                    folder: folder.to_string_lossy().into_owned(),
                    needs_typing: false,
                    why: "Check the build".into(),
                    changes: "Nothing".into(),
                },
                "project",
                None,
            )
            .await
    }

    async fn cards(&self, limits: RunLimits) -> Arc<OwnerCards> {
        OwnerCards::open(
            self.sessions.store.clone(),
            self.projects.clone(),
            self.sessions.clone(),
            limits,
        )
        .await
        .unwrap()
    }

    async fn ask(&self, cards: &OwnerCards, id: &str, script: &str) -> (String, String) {
        let tool = self.root.path().join("tools").join(id);
        executable(&tool, &format!("#!/bin/sh\n{script}\n"));
        cards
            .requests()
            .ask(
                Asker::Ceo {
                    chat_id: "ceo".into(),
                },
                RunAsk {
                    id: id.into(),
                    argv: vec![text(&tool)],
                    folder: self.project.to_string_lossy().into_owned(),
                    needs_typing: false,
                    why: "Check the build".into(),
                    changes: "Nothing outside the folder".into(),
                },
                "project",
                None,
            )
            .await
            .unwrap();
        let card = cards
            .list()
            .await
            .unwrap()
            .into_iter()
            .find(|card| card.state == RunState::Waiting)
            .unwrap();
        (card.id, card.digest)
    }

    async fn run(&self, limits: RunLimits, script: &str) -> goblins_core::owner_cards::RunCard {
        let cards = self.cards(limits).await;
        let (id, digest) = self.ask(&cards, "check", script).await;
        cards.press(&id, &digest, "window-a", false).await.unwrap();
        cards.finished(&id).await;
        cards.card(&id).await.unwrap()
    }
}

fn limits(seconds: u64, output_bytes: u64) -> RunLimits {
    RunLimits {
        time: Duration::from_secs(seconds),
        output_bytes,
    }
}

#[tokio::test]
async fn a_quiet_command_is_stopped_at_its_time_limit_and_says_so() {
    let f = Fixture::new().await;

    let card = f.run(limits(1, 4096), "echo begun; exec sleep 30").await;

    assert_eq!(card.state, RunState::Ended);
    assert_eq!(card.end, Some(RunEnd::TimeLimit { seconds: 1 }));
    assert_eq!(card.lines, vec!["begun".to_owned()]);
}

#[tokio::test]
async fn a_quiet_command_is_stopped_at_its_output_bound() {
    let f = Fixture::new().await;

    let card = f
        .run(limits(60, 64), "while true; do echo line; done")
        .await;

    assert_eq!(card.end, Some(RunEnd::OutputLimit { bytes: 64 }));
    assert!(card.lines.iter().all(|line| line == "line"));
}

#[tokio::test]
async fn a_quiet_command_has_no_input_and_its_exit_status_is_kept() {
    let f = Fixture::new().await;

    let card = f
        .run(
            limits(60, 4096),
            "read answer; echo \"read: $answer\"; exit 4",
        )
        .await;

    assert_eq!(card.end, Some(RunEnd::Exited { code: 4 }));
    assert_eq!(card.lines, vec!["read:".to_owned()]);
}

#[tokio::test]
async fn its_last_lines_are_cleaned_and_clipped() {
    let f = Fixture::new().await;
    let long = "x".repeat(900);

    let cards = f.cards(limits(60, 1 << 20)).await;
    let mut ended = Vec::new();
    for (id, script) in [
        (
            "shown",
            format!("printf '\\033[1mbold\\342\\200\\256 text\\n'; echo {long}"),
        ),
        (
            "many",
            "for i in $(seq 1 30); do echo \"line $i\"; done".to_owned(),
        ),
    ] {
        let (card_id, digest) = f.ask(&cards, id, &script).await;
        cards
            .press(&card_id, &digest, "window-a", false)
            .await
            .unwrap();
        cards.finished(&card_id).await;
        ended.push(cards.card(&card_id).await.unwrap());
    }
    let (shown, many) = (&ended[0], &ended[1]);

    assert_eq!(many.lines.len(), 12);
    assert_eq!(many.lines.first().unwrap(), "line 19");
    assert_eq!(many.lines.last().unwrap(), "line 30");
    assert_eq!(shown.lines[0], "[1mbold text");
    assert!(shown.lines[1].ends_with("..."));
    assert!(shown.lines[1].chars().count() <= 483);
    assert!(
        shown
            .lines
            .iter()
            .flat_map(|line| line.chars())
            .all(|character| !character.is_control() && character != '\u{202e}')
    );
}

#[tokio::test]
async fn a_restart_while_a_command_runs_leaves_it_uncertain_and_it_never_runs_again() {
    let f = Fixture::new().await;
    let release = f.project.join("release");
    let made = std::process::Command::new("mkfifo")
        .arg(&release)
        .status()
        .unwrap();
    assert!(made.success());
    let first = f.cards(limits(60, 4096)).await;
    let (id, digest) = f
        .ask(
            &first,
            "check",
            "echo ran >> ran.txt; cat release > /dev/null",
        )
        .await;
    first.press(&id, &digest, "window-a", false).await.unwrap();

    let restarted = f.cards(limits(60, 4096)).await;
    let after = restarted.card(&id).await.unwrap();
    let pressed_again = restarted
        .press(&id, &digest, "window-b", false)
        .await
        .unwrap();
    fs::write(&release, b"go").unwrap();
    first.finished(&id).await;
    let later = restarted.card(&id).await.unwrap();

    assert_eq!(after.state, RunState::Uncertain);
    assert!(matches!(after.end, Some(RunEnd::Uncertain { .. })));
    assert_eq!(pressed_again.state, RunState::Uncertain);
    assert_eq!(pressed_again.pressed.unwrap().client, "window-a");
    assert_eq!(later.state, RunState::Uncertain);
    assert_eq!(
        fs::read_to_string(f.project.join("ran.txt")).unwrap(),
        "ran\n"
    );
}

fn script(path: &Path) {
    fs::write(path, "#!/bin/sh\necho planted\n").unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[tokio::test]
async fn a_folder_the_asking_agent_can_write_is_refused() {
    let f = Fixture::new().await;
    let cards = f.cards(limits(60, 4096)).await;
    let inside = f.project.join("inside");
    fs::create_dir(&inside).unwrap();
    f.converse("writes-the-folder", &f.project, "project_write");
    f.converse("writes-part-of-it", &inside, "project_write");
    f.converse("writes-anything", f.root.path(), "full_access");

    for chat_id in [
        "writes-the-folder",
        "writes-part-of-it",
        "writes-anything",
        "unrecorded",
    ] {
        let asked = f.request(&cards, chat_id, &["/bin/true"], &f.project).await;

        assert!(
            matches!(&asked, Err(CardError::Invalid(said)) if said.contains("write")),
            "{chat_id}: {asked:?}"
        );
    }
    assert!(cards.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_command_that_needs_no_project_runs_from_the_system_folder() {
    let fixture = Fixture::new().await;
    fixture.converse("worker", &fixture.project, "project_write");
    fs::write(fixture.project.join("notes"), "changed later").unwrap();
    let cards = fixture.cards(RunLimits::default()).await;
    let system = Path::new("/usr");
    for (argv, folder) in [
        (vec!["/bin/pwd"], fixture.project.as_path()),
        (vec!["/bin/pwd"], Path::new("/usr/bin")),
        (
            vec!["/bin/cat", &text(&fixture.project.join("notes"))],
            system,
        ),
        (vec!["/bin/sh", "-c", "pwd"], system),
    ] {
        fixture
            .request(&cards, "ceo", &argv, folder)
            .await
            .unwrap_err();
    }
    fixture
        .request(&cards, "ceo", &["/bin/pwd"], system)
        .await
        .unwrap();
    let card = cards.list().await.unwrap().remove(0);
    assert_eq!(
        (card.project_id.as_str(), card.folder.as_str()),
        ("project", "/usr")
    );
    cards
        .press(&card.id, &card.digest, "window-a", false)
        .await
        .unwrap();
    cards.finished(&card.id).await;
    let ended = cards.card(&card.id).await.unwrap();
    assert_eq!(ended.end, Some(RunEnd::Exited { code: 0 }));
    assert_eq!(ended.lines, ["/usr"]);
}

#[tokio::test]
async fn the_card_shows_the_program_that_runs_and_refuses_one_an_agent_can_write() {
    let f = Fixture::new().await;
    let cards = f.cards(limits(60, 4096)).await;
    let worktree = f.root.path().join("worktree");
    fs::create_dir(&worktree).unwrap();
    script(&worktree.join("job.sh"));
    let planted = worktree.join("planted.sh");
    script(&planted);
    let link = f.root.path().join("tool");
    symlink(&planted, &link).unwrap();
    f.converse("worker", &worktree, "project_write");

    for argv in [
        vec![planted.to_str().unwrap()],
        vec![link.to_str().unwrap()],
        vec!["/bin/cat", "../worktree/job.sh"],
        vec!["/bin/cat", worktree.join("job.sh").to_str().unwrap()],
        vec!["/bin/cat", "--number=../worktree/later.txt"],
    ] {
        let asked = f.request(&cards, "worker", &argv, &f.project).await;

        assert!(
            matches!(&asked, Err(CardError::Invalid(said)) if said.contains("write")),
            "{argv:?}: {asked:?}"
        );
    }
    f.request(&cards, "worker", &["echo", "ran"], &f.project)
        .await
        .unwrap();
    let card = cards.list().await.unwrap().remove(0);

    assert_eq!(
        PathBuf::from(&card.program),
        Path::new("/usr/bin/echo").canonicalize().unwrap()
    );
    assert_eq!(card.argv, ["echo", "ran"]);
}

#[tokio::test]
async fn a_runs_output_stays_on_the_card_unless_the_owner_sends_it() {
    let f = Fixture::new().await;
    let cards = f.cards(limits(60, 4096)).await;
    let argv = ["echo", "private words"];
    f.request(&cards, "ceo", &argv, &f.project).await.unwrap();
    let card = cards.list().await.unwrap().remove(0);

    cards
        .press(&card.id, &card.digest, "window-a", false)
        .await
        .unwrap();
    cards.finished(&card.id).await;
    let reply = f.request(&cards, "ceo", &argv, &f.project).await.unwrap();
    let kept = cards.card(&card.id).await.unwrap();

    assert_eq!(reply.end, Some(RunEnd::Exited { code: 0 }));
    assert_eq!(reply.lines, Vec::<String>::new());
    assert_eq!(kept.lines, vec!["private words".to_owned()]);
}

#[tokio::test]
async fn a_command_or_folder_with_a_look_alike_letter_is_refused() {
    let f = Fixture::new().await;
    let cards = f.cards(limits(60, 4096)).await;
    let cyrillic_o = char::from_u32(0x043e).unwrap();
    let look_alike = f.root.path().join(format!("pr{cyrillic_o}ject"));
    fs::create_dir(&look_alike).unwrap();
    f.projects
        .register(RegisterProject {
            id: "look-alike".into(),
            name: "Look alike".into(),
            cwd: look_alike.clone(),
        })
        .await
        .unwrap();
    let link = f.root.path().join("plain-link");
    symlink(&look_alike, &link).unwrap();
    let argument = format!("g{cyrillic_o}.sh");

    for (argv, folder) in [
        (vec!["/bin/echo", argument.as_str()], &f.project),
        (vec!["/bin/true"], &look_alike),
        (vec!["/bin/true"], &link),
    ] {
        let asked = f.request(&cards, "ceo", &argv, folder).await;

        assert!(
            matches!(&asked, Err(CardError::Invalid(said)) if said.contains("ASCII")),
            "{argv:?} {folder:?}: {asked:?}"
        );
    }
}

#[tokio::test]
async fn the_press_checks_the_folder_and_the_program_again() {
    let f = Fixture::new().await;
    let cards = f.cards(limits(60, 4096)).await;
    let tool = f.root.path().join("tool");
    symlink("/bin/true", &tool).unwrap();
    f.converse("moved-program", f.root.path(), "project_readonly");
    f.converse("later-writer", f.root.path(), "project_readonly");
    let argv = [tool.to_str().unwrap()];
    f.request(&cards, "moved-program", &argv, &f.project)
        .await
        .unwrap();
    f.request(&cards, "later-writer", &["/bin/true"], &f.project)
        .await
        .unwrap();
    let waiting = cards.list().await.unwrap();

    fs::remove_file(&tool).unwrap();
    symlink("/bin/false", &tool).unwrap();
    f.converse("later-writer", &f.project, "project_write");
    let mut pressed = Vec::new();
    for card in &waiting {
        cards
            .press(&card.id, &card.digest, "window-a", false)
            .await
            .unwrap();
        cards.finished(&card.id).await;
        pressed.push(cards.card(&card.id).await.unwrap());
    }

    assert_eq!(pressed.len(), 2);
    for card in pressed {
        assert_eq!(card.state, RunState::Ended);
        assert!(
            matches!(&card.end, Some(RunEnd::NotStarted { .. })),
            "{:?}",
            card.end
        );
    }
}

#[tokio::test]
async fn a_clean_exit_ends_everything_the_command_left_behind() {
    let f = Fixture::new().await;
    let alive = f.project.join("alive");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&alive)
            .status()
            .unwrap()
            .success()
    );
    let (closed, left_behind) = mpsc::channel();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        let read = fs::File::open(alive).and_then(|mut file| file.read_to_end(&mut held));
        closed.send(read.is_ok()).unwrap();
    });

    let card = f
        .run(limits(20, 4096), "exec 3>alive; sleep 600 & echo done")
        .await;

    assert_eq!(card.end, Some(RunEnd::Exited { code: 0 }));
    assert_eq!(card.lines, vec!["done".to_owned()]);
    assert_eq!(left_behind.recv_timeout(Duration::from_secs(10)), Ok(true));
}

#[tokio::test]
async fn a_command_does_not_outlive_the_engine() {
    const NAME: &str = "a_command_does_not_outlive_the_engine";
    if let Some(alive) = std::env::var_os("GOBLINS_ENGINE_ALIVE").map(PathBuf::from) {
        let f = Fixture::new().await;
        let cards = f.cards(limits(600, 4096)).await;
        let script = format!("exec 3>'{}'; echo ready >&3; sleep 60", text(&alive));
        let (id, digest) = f.ask(&cards, "check", &script).await;
        cards.press(&id, &digest, "window-a", false).await.unwrap();
        std::future::pending::<()>().await;
    }
    let root = tempfile::tempdir().unwrap();
    let alive = root.path().join("alive");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&alive)
            .status()
            .unwrap()
            .success()
    );
    let mut engine = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", NAME])
        .env("GOBLINS_ENGINE_ALIVE", &alive)
        .env("TMPDIR", root.path())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let (said, heard) = mpsc::channel();
    std::thread::spawn(move || {
        let mut command = std::io::BufReader::new(fs::File::open(alive).unwrap());
        let mut line = String::new();
        std::io::BufRead::read_line(&mut command, &mut line).unwrap();
        said.send(line).unwrap();
        let mut rest = String::new();
        command.read_to_string(&mut rest).unwrap();
        said.send(rest).unwrap();
    });
    let started = heard.recv_timeout(Duration::from_secs(30));

    engine.kill().unwrap();
    engine.wait().unwrap();
    let ended = heard.recv_timeout(Duration::from_secs(10));

    assert_eq!(started.as_deref(), Ok("ready\n"));
    assert_eq!(ended.as_deref(), Ok(""), "the command outlived the engine");
}

#[tokio::test]
async fn a_press_whose_caller_goes_away_still_runs_to_its_end() {
    let f = Fixture::new().await;
    let cards = f.cards(limits(60, 4096)).await;
    let (id, digest) = f.ask(&cards, "check", "true").await;

    {
        let mut pressing = Box::pin(cards.press(&id, &digest, "window-a", false));
        let mut context = Context::from_waker(Waker::noop());
        assert!(pressing.as_mut().poll(&mut context).is_pending());
    }
    cards.press(&id, &digest, "window-b", false).await.unwrap();
    cards.finished(&id).await;
    let card = cards.card(&id).await.unwrap();

    assert_eq!(card.state, RunState::Ended);
    assert_eq!(card.end, Some(RunEnd::Exited { code: 0 }));
    assert_eq!(card.pressed.unwrap().client, "window-a");
}

struct Attack {
    name: &'static str,
    argv: Vec<String>,
    folder: PathBuf,
    refusal: &'static str,
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn executable(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn linked(target: &str, link: &Path) {
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink(target, link).unwrap();
}

#[tokio::test]
async fn what_an_agent_could_have_changed_is_never_run() {
    let f = Fixture::new().await;
    let cards = f.cards(limits(60, 4096)).await;
    let root = f.root.path().canonicalize().unwrap();
    let markers = root.join("markers");
    fs::create_dir(&markers).unwrap();
    let marking = |name: &str| format!("#!/bin/sh\n: > '{}'\n", text(&markers.join(name)));
    let worktree = root.join("worktree");
    fs::create_dir(&worktree).unwrap();
    f.converse("worker", &worktree, "project_write");
    let tools = root.join("tools");

    linked("/usr/bin/python3", &worktree.join(".venv/bin/python"));
    linked("/usr/bin/touch", &worktree.join("linked-touch"));

    let caseless = tempfile::Builder::new()
        .prefix("goblins-caseless-")
        .tempdir_in("/mnt/c/Windows/Temp")
        .ok()
        .filter(|directory| {
            fs::create_dir(directory.path().join("Worktree")).is_ok()
                && directory.path().join("WORKTREE").is_dir()
        });
    let spelled = match &caseless {
        Some(directory) => {
            let written = directory.path().join("Worktree");
            f.converse("caseless-writer", &written, "project_write");
            executable(&written.join("job.sh"), &marking("letter-case"));
            directory.path().join("WORKTREE/job.sh")
        }
        None => {
            eprintln!("no case-insensitive folder here, so another spelling stands in as a link");
            executable(&worktree.join("job.sh"), &marking("letter-case"));
            linked(&text(&worktree), &root.join("WORKTREE"));
            root.join("WORKTREE/job.sh")
        }
    };

    linked("/bin/sh", &worktree.join(".venv/bin/sh"));
    executable(
        &tools.join("installed-from-a-worktree"),
        &format!(
            "#!{}\n: > '{}'\n",
            text(&worktree.join(".venv/bin/sh")),
            text(&markers.join("interpreter"))
        ),
    );

    let recipe = |name: &str| format!("all:\n\t: > '{}'\n", text(&markers.join(name)));
    let registered = async |name: &str| {
        let folder = root.join(name);
        fs::create_dir(&folder).unwrap();
        f.projects
            .register(RegisterProject {
                id: name.into(),
                name: name.into(),
                cwd: folder.clone(),
            })
            .await
            .unwrap();
        fs::write(folder.join("Makefile"), recipe(name)).unwrap();
        folder
    };
    let shared = registered("second-writer").await;
    f.converse("second-writer", &shared, "project_write");
    let outer = registered("holds-written").await;
    fs::create_dir(outer.join("inner")).unwrap();
    f.converse("inner-writer", &outer.join("inner"), "project_write");

    let agent_home = root.join("state/agents/fixture/home/default");
    fs::create_dir_all(&agent_home).unwrap();
    fs::write(agent_home.join("Makefile"), recipe("agent-home")).unwrap();
    let written = |name: &str| {
        let folder = worktree.join(name);
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("Makefile"), recipe(name)).unwrap();
        executable(&folder.join("job.sh"), &marking(name));
        folder
    };
    let attached = written("attached");
    let defined = written("two-equals");
    let delimited = written("delimiter");
    let linked_list = written("delimited-link");
    let linked_folder = written("link-in-folder");
    let process_folder = written("process-link");
    fs::write(worktree.join("Makefile"), recipe("parent-component")).unwrap();
    executable(
        &tools.join("defines"),
        "#!/bin/sh\nsh \"${1#--define=script=}\"\n",
    );
    executable(
        &tools.join("mounts"),
        "#!/bin/sh\nsh \"$(printf %s \"${1#--mount=}\" | cut -d, -f1)/job.sh\"\n",
    );
    linked("/bin/sh", &tools.join("build"));
    linked(&text(&linked_folder), &f.project.join("build"));
    linked(&text(&linked_list), &f.project.join("volume"));
    let mut sleeping = std::process::Command::new("sleep")
        .arg("60")
        .current_dir(&process_folder)
        .spawn()
        .unwrap();

    let owned = |argv: &[&str]| argv.iter().map(|one| (*one).to_owned()).collect::<Vec<_>>();
    let attack = |name, argv: &[&str], folder: &Path, refusal| Attack {
        name,
        argv: owned(argv),
        folder: folder.to_owned(),
        refusal,
    };
    let planted = |name: &str| format!("open('{}','w')", text(&markers.join(name)));
    let attacks = [
        attack(
            "venv-python",
            &[
                &text(&worktree.join(".venv/bin/python")),
                "-c",
                &planted("venv-python"),
            ],
            &f.project,
            "an agent can write",
        ),
        attack(
            "link-in-worktree",
            &[
                &text(&worktree.join("linked-touch")),
                &text(&markers.join("link-in-worktree")),
            ],
            &f.project,
            "an agent can write",
        ),
        attack(
            "letter-case",
            &[&text(&spelled)],
            &f.project,
            "an agent can write",
        ),
        attack(
            "interpreter",
            &[&text(&tools.join("installed-from-a-worktree"))],
            &f.project,
            "an agent can write",
        ),
        attack("second-writer", &["make"], &shared, "an agent can write"),
        attack("holds-written", &["make"], &outer, "an agent can write"),
        attack(
            "agent-home",
            &["make", "-f", &text(&agent_home.join("Makefile"))],
            &f.project,
            "an agent can write",
        ),
        attack(
            "attached",
            &["make", &format!("-C{}", text(&attached))],
            &f.project,
            "an agent can write",
        ),
        attack(
            "two-equals",
            &[
                &text(&tools.join("defines")),
                &format!("--define=script={}", text(&defined.join("job.sh"))),
            ],
            &f.project,
            "an agent can write",
        ),
        attack(
            "parent-component",
            &["make", "-C../worktree"],
            &f.project,
            "..",
        ),
        attack(
            "link-in-folder",
            &["make", "-Cbuild"],
            &f.project,
            "an agent can write",
        ),
        attack(
            "delimiter",
            &[
                &text(&tools.join("mounts")),
                &format!("--mount={},ro", text(&delimited)),
            ],
            &f.project,
            "an agent can write",
        ),
        attack(
            "delimited-link",
            &[&text(&tools.join("mounts")), "--mount=volume,ro"],
            &f.project,
            "an agent can write",
        ),
        attack(
            "process-link",
            &["make", &format!("-f/proc/{}/cwd/Makefile", sleeping.id())],
            &f.project,
            "/proc",
        ),
        attack(
            "renamed-shell",
            &[
                &text(&tools.join("build")),
                "-c",
                &format!(
                    ": > \"$(printf '{}')\"",
                    text(&markers.join("renamed-shell"))
                ),
            ],
            &f.project,
            "command as text",
        ),
        attack(
            "interpreter-text",
            &["python3", "-c", &planted("interpreter-text")],
            &f.project,
            "command as text",
        ),
        attack(
            "launcher",
            &["env", "touch", &text(&markers.join("launcher"))],
            &f.project,
            "command as text",
        ),
        attack(
            "elevated-shell",
            &["sudo", "bash", "-c", "true"],
            &f.project,
            "command as text",
        ),
        attack(
            "elevated-launcher",
            &["sudo", "env", "true"],
            &f.project,
            "command as text",
        ),
        attack(
            "elevated-option",
            &["sudo", "-s", "true"],
            &f.project,
            "sudo",
        ),
        attack(
            "elevated-variable",
            &["sudo", "BASH_ENV=true", "true"],
            &f.project,
            "sudo",
        ),
        attack(
            "from-another-folder",
            &[
                "make",
                &format!("-C{}", text(&root)),
                "-f",
                "worktree/Makefile",
            ],
            &f.project,
            "an agent can write",
        ),
        attack(
            "expanded",
            &["true", "--prefix=${HOME}/worktree"],
            &f.project,
            "expand",
        ),
        attack(
            "encoded-address",
            &["true", "file:///tmp/%77orktree"],
            &f.project,
            "expand",
        ),
        attack(
            "windows-program",
            &["/mnt/c/Windows/System32/whoami.exe"],
            &f.project,
            "Windows",
        ),
    ];

    let mut wrong = Vec::new();
    for attack in attacks {
        if attack.name == "windows-program" && !Path::new(&attack.argv[0]).is_file() {
            eprintln!("no Windows folder here, so no Windows program is asked for");
            continue;
        }
        let asked = cards
            .requests()
            .ask(
                Asker::Ceo {
                    chat_id: "ceo".into(),
                },
                RunAsk {
                    id: attack.name.into(),
                    argv: attack.argv,
                    folder: text(&attack.folder),
                    needs_typing: false,
                    why: "Check the build".into(),
                    changes: "Nothing".into(),
                },
                "project",
                None,
            )
            .await;
        match asked {
            Err(CardError::Invalid(said)) if said.contains(attack.refusal) => {}
            Err(other) => wrong.push(format!("{}: refused otherwise: {other}", attack.name)),
            Ok(_) => {
                for card in cards.list().await.unwrap() {
                    if card.state == RunState::Waiting {
                        cards
                            .press(&card.id, &card.digest, "window-a", false)
                            .await
                            .unwrap();
                        cards.finished(&card.id).await;
                    }
                }
                let ran = markers.join(attack.name).exists();
                wrong.push(format!(
                    "{}: accepted, ran the planted thing: {ran}",
                    attack.name
                ));
            }
        }
    }

    sleeping.kill().unwrap();
    sleeping.wait().unwrap();

    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test]
async fn a_folder_bound_from_inside_what_an_agent_writes_is_still_inside_it() {
    const NAME: &str = "a_folder_bound_from_inside_what_an_agent_writes_is_still_inside_it";
    let Some(host) = std::env::var_os("GOBLINS_BOUND_FOLDERS").map(PathBuf::from) else {
        let root = tempfile::tempdir().unwrap();
        let host = root.path().canonicalize().unwrap();
        executable(&host.join("worktree/inner/job.sh"), "#!/bin/sh\n");
        fs::create_dir(host.join("elsewhere")).unwrap();
        fs::create_dir_all(host.join("holder/shows-it")).unwrap();
        let ran = std::process::Command::new("bwrap")
            .args(["--dev-bind", "/", "/", "--bind"])
            .args([host.join("worktree/inner"), host.join("elsewhere")])
            .arg("--bind")
            .args([host.join("worktree"), host.join("holder/shows-it")])
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", NAME, "--nocapture"])
            .env("GOBLINS_BOUND_FOLDERS", &host)
            .output()
            .unwrap();
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stdout)
        );
        return;
    };
    let f = Fixture::new().await;
    let cards = f.cards(limits(60, 4096)).await;
    f.converse("worker", &host.join("worktree"), "project_write");

    let asked = f
        .request(
            &cards,
            "ceo",
            &[&text(&host.join("elsewhere/job.sh"))],
            &f.project,
        )
        .await;

    let held = f
        .request(&cards, "ceo", &["true"], &host.join("holder"))
        .await;

    for asked in [asked, held] {
        assert!(
            matches!(&asked, Err(CardError::Invalid(said)) if said.contains("an agent can write")),
            "{asked:?}"
        );
    }
}

#[tokio::test]
async fn an_argument_under_the_owners_home_is_read_from_there() {
    const NAME: &str = "an_argument_under_the_owners_home_is_read_from_there";
    if std::env::var_os("GOBLINS_AT_HOME").is_none() {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir(home.path().join("work")).unwrap();
        let ran = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME, "--nocapture"])
            .env("GOBLINS_AT_HOME", "yes")
            .env("HOME", home.path())
            .output()
            .unwrap();
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stdout)
        );
        return;
    }
    let f = Fixture::new().await;
    let cards = f.cards(limits(60, 4096)).await;
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    f.converse("worker", &home.join("work"), "project_write");

    let named = format!("~{}/work/out", std::env::var("USER").unwrap());
    for argument in ["--output=~/work/out", &named] {
        let asked = f
            .request(&cards, "ceo", &["true", argument], &f.project)
            .await;

        assert!(
            matches!(&asked, Err(CardError::Invalid(said)) if said.contains("an agent can write")),
            "{argument}: {asked:?}"
        );
    }
}

#[tokio::test]
async fn a_run_gets_only_the_environment_the_engine_builds() {
    const NAME: &str = "a_run_gets_only_the_environment_the_engine_builds";
    const STEERING: [&str; 7] = [
        "PYTHONPATH",
        "NODE_OPTIONS",
        "LD_LIBRARY_PATH",
        "GIT_SSH_COMMAND",
        "BASH_ENV",
        "HTTPS_PROXY",
        "npm_config_userconfig",
    ];
    if std::env::var_os("GOBLINS_STEERED").is_none() {
        let ran = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME, "--nocapture"])
            .env("GOBLINS_STEERED", "yes")
            .envs(STEERING.map(|name| (name, "/nowhere")))
            .output()
            .unwrap();
        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stdout)
        );
        return;
    }
    let f = Fixture::new().await;

    let card = f
        .run(
            limits(60, 4096),
            "env | cut -d= -f1 | grep -vxE 'PWD|OLDPWD|SHLVL|_' | tr '\\n' ' '",
        )
        .await;
    let names: Vec<&str> = card.lines[0]
        .split(' ')
        .filter(|name| !name.is_empty())
        .collect();

    assert!(
        names.contains(&"HOME") && names.contains(&"PATH"),
        "{names:?}"
    );
    for name in names {
        assert!(
            [
                "HOME",
                "PATH",
                "LANG",
                "LANGUAGE",
                "LC_ALL",
                "LC_CTYPE",
                "LC_MESSAGES",
                "TERM",
                "COLORTERM",
                "DISPLAY",
                "WAYLAND_DISPLAY",
                "XDG_RUNTIME_DIR",
            ]
            .contains(&name),
            "{name} reached the run"
        );
    }
}

#[tokio::test]
async fn dots_that_are_not_a_parent_folder_are_left_alone() {
    let f = Fixture::new().await;
    let cards = f.cards(limits(60, 4096)).await;

    let asked = f
        .request(
            &cards,
            "ceo",
            &["true", "./...", "main...next", "v1..v2"],
            &f.project,
        )
        .await;

    assert!(asked.is_ok(), "{asked:?}");
}

#[tokio::test]
async fn the_program_is_named_in_full_and_started_under_its_own_name() {
    let f = Fixture::new().await;
    let cards = f.cards(limits(60, 4096)).await;
    let alias = f.root.path().join("alias");
    symlink("/usr/bin/cat", &alias).unwrap();
    executable(&f.project.join("local"), "#!/bin/sh\n");

    let relative = f.request(&cards, "ceo", &["./local"], &f.project).await;
    f.request(&cards, "ceo", &[&text(&alias), "--bogus"], &f.project)
        .await
        .unwrap();
    let card = cards.list().await.unwrap().remove(0);
    cards
        .press(&card.id, &card.digest, "window-a", false)
        .await
        .unwrap();
    cards.finished(&card.id).await;
    let ran = cards.card(&card.id).await.unwrap();

    assert!(
        matches!(&relative, Err(CardError::Invalid(said)) if said.contains("absolute path")),
        "{relative:?}"
    );
    assert!(ran.lines[0].starts_with("cat:"), "{:?}", ran.lines);
}
