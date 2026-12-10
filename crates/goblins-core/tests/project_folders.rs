#![cfg(unix)]

use goblins_core::{
    project_folders::{Drive, MAX_LISTED, Machine},
    projects::{ProjectService, RegisterProject},
    state::StateStore,
};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use tempfile::TempDir;

struct Computer {
    root: TempDir,
}

impl Computer {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for folder in ["home", "mnt/c/Users/alex/AppData", "mnt/d"] {
            fs::create_dir_all(root.path().join(folder)).unwrap();
        }
        Self { root }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.path().canonicalize().unwrap().join(relative)
    }

    fn folder(&self, relative: &str) -> PathBuf {
        let path = self.path(relative);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn repository(&self, relative: &str) -> PathBuf {
        self.folder(&format!("{relative}/.git"));
        self.path(relative)
    }

    fn windows(&self) -> Machine {
        Machine {
            home: self.path("home"),
            windows_home: Some(self.path("mnt/c/Users/alex")),
            drives: vec![
                Drive {
                    letter: 'C',
                    mount: self.path("mnt/c"),
                },
                Drive {
                    letter: 'D',
                    mount: self.path("mnt/d"),
                },
            ],
        }
    }

    fn linux(&self) -> Machine {
        Machine {
            home: self.path("home"),
            windows_home: None,
            drives: Vec::new(),
        }
    }
}

fn names(machine: &Machine, folder: &Path) -> Vec<String> {
    machine
        .contents(folder.to_str().unwrap())
        .unwrap()
        .folders
        .into_iter()
        .map(|entry| entry.name)
        .collect()
}

fn aged(path: &Path, days: u64) {
    let then = SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60);
    fs::File::open(path).unwrap().set_modified(then).unwrap();
}

#[test]
fn a_windows_path_and_its_mounted_form_name_the_same_folder() {
    let computer = Computer::new();
    let dev = computer.folder("mnt/c/dev/atlas");
    let machine = computer.windows();

    for typed in [
        "C:\\dev\\atlas",
        "c:/dev/atlas/",
        "\"C:\\dev\\atlas\"",
        dev.to_str().unwrap(),
    ] {
        assert_eq!(machine.local(typed).unwrap(), dev, "{typed}");
    }
    assert_eq!(machine.local("C:\\").unwrap(), computer.path("mnt/c"));
    assert_eq!(machine.local("D:").unwrap(), computer.path("mnt/d"));
    assert_eq!(machine.local("~/code").unwrap(), computer.path("home/code"));
    assert_eq!(machine.shown(&dev), "C:\\dev\\atlas");
    assert_eq!(machine.shown(&computer.path("mnt/c")), "C:\\");
    assert_eq!(
        machine.shown(&computer.path("home/code")),
        "Linux home/code"
    );
    assert_eq!(computer.linux().shown(&computer.path("home")), "Home");
}

#[test]
fn a_path_that_is_not_whole_or_names_no_drive_here_is_refused() {
    let computer = Computer::new();
    let machine = computer.windows();

    for typed in ["projects", "", "   ", "E:\\dev", "dev\\atlas"] {
        assert!(machine.local(typed).is_err(), "{typed}");
    }
    assert!(computer.linux().local("C:\\dev").is_err());
}

#[test]
fn drives_and_the_windows_home_are_read_from_the_machine_facts() {
    let computer = Computer::new();
    let profile = computer.path("mnt/c/Users/alex");
    computer.folder("mnt/c/Users/Public");
    let mounts = format!(
        "drivers /usr/lib/wsl/drivers 9p ro,aname=drivers 0 0\n/dev/sdc / ext4 rw 0 0\nC:\\134 {} 9p rw,aname=drvfs 0 0\n",
        computer.path("mnt/c").display()
    );
    let windows_path = format!(
        "/usr/bin:{0}/Users/Public/bin:{1}/AppData/Local/Microsoft/WindowsApps",
        computer.path("mnt/c").display(),
        profile.display()
    );

    for (user_profile, path) in [
        (Some("C:\\Users\\alex"), "/usr/bin"),
        (None, windows_path.as_str()),
        (None, "/usr/bin"),
    ] {
        let machine = Machine::from_facts(computer.path("home"), &mounts, user_profile, path);
        assert_eq!(machine.drives.len(), 1, "{path}");
        assert_eq!(machine.drives[0].letter, 'C');
        assert_eq!(machine.drives[0].mount, computer.path("mnt/c"));
        assert_eq!(
            machine.windows_home.as_deref(),
            Some(profile.as_path()),
            "{path}"
        );
    }
    let without_drives = Machine::from_facts(
        computer.path("home"),
        "/dev/sdc / ext4 rw 0 0\n",
        None,
        "/usr/bin",
    );
    assert!(without_drives.drives.is_empty());
    assert_eq!(without_drives.windows_home, None);
}

#[test]
fn the_folder_with_the_most_repositories_is_suggested() {
    let computer = Computer::new();
    computer.repository("home/projects/one");
    computer.repository("mnt/c/Dev/atlas");
    computer.repository("mnt/c/Dev/site");
    computer.folder("mnt/c/Users/alex/Documents/GitHub/notes");

    let suggested = computer.windows().places().suggested.unwrap();

    assert_eq!(suggested.path, computer.path("mnt/c/Dev"));
    assert_eq!(suggested.shown, "C:\\Dev");
}

#[test]
fn of_two_folders_with_as_many_repositories_the_recently_used_one_is_suggested() {
    let computer = Computer::new();
    let old = computer.repository("home/projects/one");
    let recent = computer.repository("home/source/repos/two");
    for path in [
        old.join(".git"),
        old.clone(),
        computer.path("home/projects"),
    ] {
        aged(&path, 90);
    }
    aged(&recent.join(".git"), 1);

    let suggested = computer.linux().places().suggested.unwrap();

    assert_eq!(suggested.path, computer.path("home/source/repos"));
}

#[test]
fn nothing_is_suggested_where_no_usual_folder_exists_and_one_can_be_created_once() {
    let computer = Computer::new();
    computer.repository("mnt/c/Users/alex/stuff/hidden-away/atlas");
    let machine = computer.windows();

    let places = machine.places();
    assert!(places.suggested.is_none());
    assert_eq!(places.new_folder.shown, "C:\\Users\\alex\\Projects");
    assert_eq!(
        places
            .shortcuts
            .iter()
            .map(|shortcut| (shortcut.name.as_str(), shortcut.folder.shown.as_str()))
            .collect::<Vec<_>>(),
        [("Home", "C:\\Users\\alex"), ("C:", "C:\\"), ("D:", "D:\\")]
    );

    let created = machine.create_default().unwrap();

    assert_eq!(created.path, computer.path("mnt/c/Users/alex/Projects"));
    assert!(created.path.is_dir());
    assert_eq!(machine.places().suggested.unwrap().path, created.path);
    assert!(machine.create_default().is_err());
}

#[test]
fn a_link_is_never_followed_suggested_or_listed() {
    let computer = Computer::new();
    computer.repository("home/elsewhere/atlas");
    symlink(computer.path("home/elsewhere"), computer.path("home/dev")).unwrap();
    let projects = computer.folder("home/code");
    computer.repository("home/code/real");
    symlink(
        computer.path("home/elsewhere/atlas"),
        projects.join("linked"),
    )
    .unwrap();
    let machine = computer.linux();

    assert_eq!(machine.places().suggested.unwrap().path, projects);
    assert_eq!(names(&machine, &projects), ["real"]);
    assert!(
        machine
            .start_project(projects.to_str().unwrap(), "linked")
            .is_err()
    );
    assert!(
        machine
            .start_project(computer.path("home/dev").to_str().unwrap(), "fresh")
            .is_err()
    );
    assert!(!computer.path("home/elsewhere/fresh").exists());
}

#[test]
fn hidden_folders_and_files_are_left_out_of_the_listing() {
    let computer = Computer::new();
    let folder = computer.folder("mnt/c/dev");
    for hidden in [".worktrees", "$Recycle.Bin", "System Volume Information"] {
        computer.folder(&format!("mnt/c/dev/{hidden}"));
    }
    computer.repository("mnt/c/dev/Zeta");
    computer.folder("mnt/c/dev/alpha");
    fs::write(folder.join("secret.txt"), "never listed").unwrap();

    let contents = computer.windows().contents("C:\\dev").unwrap();

    assert_eq!(contents.folder.shown, "C:\\dev");
    assert_eq!(contents.parent.unwrap().shown, "C:\\");
    assert_eq!(
        contents
            .folders
            .iter()
            .map(|entry| (entry.name.as_str(), entry.changed_at_ms.is_some()))
            .collect::<Vec<_>>(),
        [("alpha", false), ("Zeta", true)]
    );
    assert!(!contents.is_truncated);
    assert!(
        computer
            .windows()
            .contents("C:\\")
            .unwrap()
            .parent
            .is_none()
    );
}

#[test]
fn a_folder_that_cannot_be_read_is_skipped_and_refused_by_name() {
    let computer = Computer::new();
    let folder = computer.folder("home/dev");
    computer.repository("home/dev/open");
    let closed = computer.repository("home/dev/closed");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    let machine = computer.linux();

    let listed = names(&machine, &folder);
    let suggested = machine.places().suggested.map(|folder| folder.path);
    let refused = machine.contents(closed.to_str().unwrap());
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();

    assert_eq!(listed, ["open"]);
    assert_eq!(suggested, Some(folder));
    assert!(refused.is_err());
}

#[test]
fn a_huge_folder_is_listed_only_up_to_the_bound() {
    let computer = Computer::new();
    for number in 0..MAX_LISTED + 20 {
        computer.folder(&format!("home/dev/project-{number:04}"));
    }

    let contents = computer.linux().contents("~/dev").unwrap();

    assert_eq!(contents.folders.len(), MAX_LISTED);
    assert!(contents.is_truncated);
}

#[test]
fn a_started_project_is_a_new_folder_with_a_repository_in_it() {
    let computer = Computer::new();
    computer.folder("mnt/c/dev");

    let started = computer
        .windows()
        .start_project("C:\\dev", " My shop ")
        .unwrap();

    assert_eq!(started.path, computer.path("mnt/c/dev/My shop"));
    assert_eq!(started.shown, "C:\\dev\\My shop");
    assert!(started.path.join(".git/HEAD").is_file());
}

#[test]
fn a_project_is_never_started_over_something_or_outside_its_folder() {
    let computer = Computer::new();
    let folder = computer.folder("home/dev");
    computer.folder("home/dev/taken");
    fs::write(folder.join("file"), "kept").unwrap();
    let machine = computer.linux();

    for name in [
        "taken",
        "file",
        "",
        "  ",
        ".",
        "..",
        ".hidden",
        "a/b",
        "a\\b",
        "../out",
        "what?",
        "ends.",
        "tab\there",
    ] {
        assert!(machine.start_project("~/dev", name).is_err(), "{name:?}");
    }
    assert!(machine.start_project("~/missing", "fresh").is_err());
    assert_eq!(fs::read_to_string(folder.join("file")).unwrap(), "kept");
    assert!(!computer.path("home/out").exists());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
}

#[tokio::test]
async fn a_project_registers_from_a_windows_path() {
    let computer = Computer::new();
    let atlas = computer.repository("mnt/c/dev/atlas");
    let state = computer.folder("state");
    let projects = ProjectService::open(StateStore::open(state.join("db")).unwrap(), state)
        .await
        .unwrap();
    projects.set_machine(computer.windows());

    let registered = projects
        .register(RegisterProject {
            id: "atlas".into(),
            name: "Atlas".into(),
            cwd: PathBuf::from("C:\\dev\\atlas"),
        })
        .await
        .unwrap();

    assert_eq!(registered.cwd, atlas);
}
