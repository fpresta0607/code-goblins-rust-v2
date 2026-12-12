use crate::{
    backup::{self, DATABASE, IDENTITY, POLICY},
    controller::{Controller, Held, LOCK_FILE},
    housekeeping::{Outcome, purge},
    projects::ProjectService,
    state::StateStore,
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    io::ErrorKind,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
};

const CONNECTION: &str = "connection.json";
const WORKTREES: &str = "worktrees";
const SELECTION: &str = "selection.json";
const VERSIONS: &str = "versions";
const INSTALLED: [(&str, &str); 4] = [
    (".install.lock", "the installer's lock file"),
    ("herdr-core", "the Herdr Core the installer unpacked"),
    (SELECTION, "the record of which engine version is selected"),
    (VERSIONS, "the installed engine versions"),
];
const STATE_FILES: [(&str, &str); 5] = [
    (CONNECTION, "the record of the last engine's address"),
    (LOCK_FILE, "the lock an engine holds while it runs"),
    (POLICY, "the dispatch policy; it is in the backup"),
    (IDENTITY, "the installation identity; it is in the backup"),
    (
        DATABASE,
        "the engine's database with its write-ahead files; it is in the backup",
    ),
];
const SIDECARS: [&str; 2] = ["state.sqlite3-wal", "state.sqlite3-shm"];

#[derive(Debug, Clone)]
pub struct Request {
    pub state_dir: PathBuf,
    pub install_dir: Option<PathBuf>,
    pub remove_data: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Removal {
    pub path: PathBuf,
    pub what: String,
    #[serde(skip)]
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Installed,
    StateFile,
    Database,
    Lock,
    Worktree { project_id: String, id: String },
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Keep {
    pub path: PathBuf,
    pub why: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub removes: Vec<Removal>,
    pub keeps: Vec<Keep>,
    pub notes: Vec<String>,
    #[serde(skip)]
    install_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Done {
    pub backup: PathBuf,
    pub removed: Vec<Removal>,
    pub kept: Vec<Keep>,
    pub notes: Vec<String>,
}

struct Stopped {
    controller: Controller,
    store: StateStore,
    projects: Arc<ProjectService>,
}

struct Engine<'a> {
    state_dir: &'a Path,
    store: &'a StateStore,
    projects: &'a ProjectService,
}

impl Stopped {
    fn engine(&self) -> Engine<'_> {
        Engine {
            state_dir: &self.controller.state_dir,
            store: &self.store,
            projects: &self.projects,
        }
    }
}

impl Plan {
    pub fn install_dir(&self) -> Option<&Path> {
        self.install_dir.as_deref()
    }
}

pub async fn plan(request: &Request) -> Result<Plan> {
    let stopped = stopped(&request.state_dir).await?;
    survey(&stopped.engine(), request).await
}

pub async fn plan_while_running(
    request: &Request,
    store: &StateStore,
    projects: &ProjectService,
) -> Result<Plan> {
    let state_dir = request.state_dir.canonicalize().with_context(|| {
        format!(
            "there is no Goblins state at {}",
            request.state_dir.display()
        )
    })?;
    let engine = Engine {
        state_dir: &state_dir,
        store,
        projects,
    };
    survey(&engine, request).await
}

pub async fn run(request: &Request, backup: &Path) -> Result<Done> {
    let stopped = stopped(&request.state_dir).await?;
    let plan = survey(&stopped.engine(), request).await?;
    let state_dir = &stopped.controller.state_dir;
    outside_what_is_removed(backup, state_dir, plan.install_dir.as_deref())?;
    let written = backup::write(state_dir, backup)?;
    finish(stopped, plan, written, request.remove_data).await
}

async fn finish(
    stopped: Stopped,
    plan: Plan,
    written: backup::Written,
    remove_data: bool,
) -> Result<Done> {
    let state_dir = stopped.controller.state_dir.clone();
    backup::verify(&written.directory)
        .context("the backup did not verify, so nothing was removed")?;

    let mut removed = Vec::new();
    let mut kept = plan.keeps;
    let (worktrees, files): (Vec<Removal>, Vec<Removal>) = plan
        .removes
        .into_iter()
        .partition(|removal| matches!(removal.kind, Kind::Worktree { .. }));
    for removal in worktrees {
        let Kind::Worktree { project_id, id } = &removal.kind else {
            continue;
        };
        let outcome = stopped.projects.remove_worktree(project_id, id, None).await;
        match outcome {
            Ok(record) if record.state == "removed" => removed.push(removal),
            Ok(_) => kept.push(Keep {
                path: removal.path,
                why: "Git would not remove it, so it holds something that is not committed".into(),
            }),
            Err(error) => kept.push(Keep {
                path: removal.path,
                why: format!("it could not be removed safely: {error:#}"),
            }),
        }
    }
    let Stopped {
        controller,
        store,
        projects,
    } = stopped;
    let closed = store.when_closed();
    drop((projects, store));
    closed.await;
    let (locks, files): (Vec<Removal>, Vec<Removal>) = files
        .into_iter()
        .partition(|removal| removal.kind == Kind::Lock);
    for removal in files.into_iter().chain(locks) {
        delete(&removal)?;
        removed.push(removal);
    }
    drop(controller);
    tidy(
        remove_data.then_some(state_dir.as_path()),
        plan.install_dir.as_deref(),
    );
    Ok(Done {
        backup: written.directory,
        removed,
        kept,
        notes: plan.notes,
    })
}

pub fn install_root_for(program: &Path) -> Option<PathBuf> {
    let versions = program.parent()?.parent()?.parent()?;
    let root = versions.parent()?;
    (program.parent()?.file_name()? == "bin"
        && versions.file_name()? == VERSIONS
        && root.join(SELECTION).is_file())
    .then(|| root.to_owned())
}

async fn stopped(state_dir: &Path) -> Result<Stopped> {
    let missing = || format!("there is no Goblins state at {}", state_dir.display());
    ensure!(
        std::fs::symlink_metadata(state_dir)
            .with_context(missing)?
            .is_dir(),
        "the uninstall needs a real state folder"
    );
    let state_dir = state_dir.canonicalize().with_context(missing)?;
    ensure!(state_dir.join(DATABASE).is_file(), "{}", missing());
    let controller = Controller::open(&state_dir).map_err(|error| {
        if error.is::<Held>() {
            anyhow::anyhow!(
                "an engine is running on this state directory; stop it, then run the uninstall again"
            )
        } else {
            error
        }
    })?;
    let store = StateStore::open(state_dir.join(DATABASE))?;
    let projects = ProjectService::open(store.clone(), controller.state_dir.clone()).await?;
    Ok(Stopped {
        controller,
        store,
        projects,
    })
}

async fn survey(engine: &Engine<'_>, request: &Request) -> Result<Plan> {
    let state_dir = engine.state_dir;
    let registered: Vec<PathBuf> = engine
        .projects
        .list()
        .await?
        .into_iter()
        .map(|project| project.cwd)
        .filter(|cwd| !cwd.starts_with(state_dir))
        .collect();
    let state_dir = &state_dir.to_path_buf();
    let mut plan = Plan {
        removes: Vec::new(),
        keeps: Vec::new(),
        notes: vec![
            "No branch is removed in any repository.".into(),
            "Keys saved in the system keyring are not touched.".into(),
            backup::KEYS.into(),
        ],
        install_dir: None,
    };
    match &request.install_dir {
        Some(install_dir) => {
            let install_dir = installed(install_dir, state_dir, &registered)?;
            let mut entries = names(&install_dir)?;
            entries.sort_by_key(|name| name == SELECTION);
            for name in entries {
                let path = install_dir.join(&name);
                match INSTALLED.iter().find(|(installed, _)| *installed == name) {
                    Some((_, what)) => plan.removes.push(Removal {
                        path,
                        what: (*what).into(),
                        kind: Kind::Installed,
                    }),
                    None => plan.keeps.push(Keep {
                        path,
                        why: "the installer did not write it".into(),
                    }),
                }
            }
            plan.install_dir = Some(install_dir);
        }
        None => plan.notes.push(
            "No installed programs were named or found beside this program; --install-dir names them."
                .into(),
        ),
    }
    if request.remove_data {
        if let Some(entry) = crate::housekeeping::mounted_in(state_dir)? {
            anyhow::bail!("unmount {entry} before removing engine data");
        }
        data(engine, &mut plan).await?;
    } else {
        plan.keeps.push(Keep {
            path: state_dir.clone(),
            why: "all engine data stays; --remove-data removes what the backup holds".into(),
        });
    }
    plan.keeps.extend(registered.into_iter().map(|path| Keep {
        path,
        why: "a registered project's own repository is never touched".into(),
    }));
    Ok(plan)
}

async fn data(engine: &Engine<'_>, plan: &mut Plan) -> Result<()> {
    let state_dir = engine.state_dir;
    for (name, what) in STATE_FILES {
        let path = state_dir.join(name);
        if path.try_exists()? {
            let found = path.symlink_metadata()?;
            ensure!(
                found.is_file() && found.nlink() == 1,
                "{name} must be a regular file with one link"
            );
            plan.removes.push(Removal {
                path,
                what: what.into(),
                kind: match name {
                    DATABASE => Kind::Database,
                    LOCK_FILE => Kind::Lock,
                    _ => Kind::StateFile,
                },
            });
        }
    }
    for name in names(state_dir)? {
        let handled = STATE_FILES.iter().any(|(file, _)| *file == name)
            || SIDECARS.contains(&name.as_str())
            || name == WORKTREES;
        if !handled {
            plan.keeps.push(Keep {
                path: state_dir.join(&name),
                why: match name.as_str() {
                    "secrets" | "secret-store.json" => "saved keys; a backup does not hold them",
                    "agents" => "agent programs and provider sign-ins; a backup does not hold them",
                    "chats" => "transcripts and private launch records stay here",
                    "archive" => "archived quests; the backup holds a copy and these stay",
                    _ => "kept outside the set of engine files selected for removal",
                }
                .into(),
            });
        }
    }
    let managed = state_dir.join(WORKTREES);
    ensure!(
        managed.symlink_metadata()?.is_dir(),
        "worktrees must be a real folder"
    );
    let projects = names(&managed)?;
    for project in &projects {
        ensure!(
            !managed.join(project).symlink_metadata()?.is_symlink(),
            "a worktree project folder is linked"
        );
    }
    let terminals = live_terminals(engine.store).await?;
    let mut recorded = Vec::new();
    for worktree in engine.projects.managed_worktrees().await? {
        let is_there = std::fs::symlink_metadata(&worktree.path).is_ok();
        if worktree.state == "removed" || !is_there || !worktree.path.starts_with(&managed) {
            continue;
        }
        recorded.push(worktree.path.clone());
        if terminals.iter().any(|cwd| cwd.starts_with(&worktree.path)) {
            plan.keeps.push(Keep {
                path: worktree.path,
                why: "a terminal may still be running in it".into(),
            });
            continue;
        }
        let hold = engine
            .projects
            .worktree_hold(&worktree.project_id, &worktree.id, &[])
            .await;
        match hold {
            Ok(None) => plan.removes.push(Removal {
                path: worktree.path,
                what: "a managed worktree with nothing unlanded, uncommitted or ignored in it"
                    .into(),
                kind: Kind::Worktree {
                    project_id: worktree.project_id,
                    id: worktree.id,
                },
            }),
            Ok(Some(hold)) => plan.keeps.push(Keep {
                path: worktree.path,
                why: hold.to_string(),
            }),
            Err(error) => plan.keeps.push(Keep {
                path: worktree.path,
                why: format!("it could not be checked: {error:#}"),
            }),
        }
    }
    for project in projects {
        let folder = managed.join(project);
        if !folder.is_dir() {
            continue;
        }
        for name in names(&folder)? {
            let path = folder.join(name);
            if !recorded.contains(&path) {
                plan.keeps.push(Keep {
                    path,
                    why: "the engine has no record that clears it".into(),
                });
            }
        }
    }
    Ok(())
}

async fn live_terminals(store: &StateStore) -> Result<Vec<PathBuf>> {
    Ok(store
        .call(|db, _| {
            let mut statement = db.prepare(
                "SELECT json_extract(data,'$.record.cwd') FROM sessions
                 WHERE json_extract(data,'$.record.reservation_held')
                    OR json_extract(data,'$.record.launch_state') NOT IN ('finished','cancelled')
                    OR EXISTS(SELECT 1 FROM session_operations o
                              WHERE o.session_id=sessions.id AND o.state IN ('pending','uncertain'))",
            )?;
            let found = statement
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(found.into_iter().map(PathBuf::from).collect())
        })
        .await?)
}

fn installed(install_dir: &Path, state_dir: &Path, registered: &[PathBuf]) -> Result<PathBuf> {
    ensure!(
        install_dir.symlink_metadata()?.is_dir(),
        "the uninstall needs a real install folder"
    );
    let install_dir = install_dir
        .canonicalize()
        .with_context(|| format!("there is no install directory at {}", install_dir.display()))?;
    ensure!(
        install_dir.metadata()?.uid() == state_dir.metadata()?.uid()
            && install_dir
                .join(SELECTION)
                .symlink_metadata()
                .is_ok_and(|found| found.is_file())
            && install_dir
                .join(VERSIONS)
                .symlink_metadata()
                .is_ok_and(|found| found.is_dir()),
        "{} is not a Goblins install: it has no {SELECTION} beside a {VERSIONS} folder",
        install_dir.display()
    );
    if let Some(entry) = crate::housekeeping::mounted_in(&install_dir)? {
        anyhow::bail!("unmount {entry} before removing the installation");
    }
    let apart = |other: &Path| !install_dir.starts_with(other) && !other.starts_with(&install_dir);
    ensure!(
        apart(state_dir) && registered.iter().all(|project| apart(project)),
        "{} shares a folder with the state directory or a registered project, so nothing in it is removed",
        install_dir.display()
    );
    Ok(install_dir)
}

fn outside_what_is_removed(
    backup: &Path,
    state_dir: &Path,
    install_dir: Option<&Path>,
) -> Result<()> {
    let parent = match backup.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let Ok(parent) = parent.canonicalize() else {
        return Ok(());
    };
    let inside = |folder: &Path| parent.starts_with(folder);
    ensure!(
        !inside(state_dir) && !install_dir.is_some_and(inside),
        "write the backup outside what the uninstall removes; {} is inside it",
        backup.display()
    );
    Ok(())
}

fn names(directory: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

fn delete(removal: &Removal) -> Result<()> {
    let gone = |result: std::io::Result<()>| match result {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("remove {}", removal.path.display()))
        }
        _ => Ok(()),
    };
    let is_folder =
        std::fs::symlink_metadata(&removal.path).is_ok_and(|metadata| metadata.is_dir());
    if is_folder {
        ensure!(
            removal.kind == Kind::Installed,
            "a state file became a folder during uninstall"
        );
        let parent = removal.path.parent().context("the folder has no parent")?;
        let name = removal
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .context("the folder has no name")?;
        while purge(parent, name).with_context(|| format!("remove {}", removal.path.display()))?
            == Outcome::More
        {}
        return Ok(());
    }
    gone(std::fs::remove_file(&removal.path))?;
    if removal.kind == Kind::Database {
        let folder = removal
            .path
            .parent()
            .context("the database has no folder")?;
        for sidecar in SIDECARS {
            gone(std::fs::remove_file(folder.join(sidecar)))?;
        }
    }
    Ok(())
}

fn tidy(state_dir: Option<&Path>, install_dir: Option<&Path>) {
    let managed = state_dir
        .map(|state_dir| state_dir.join(WORKTREES))
        .filter(|folder| folder.symlink_metadata().is_ok_and(|found| found.is_dir()));
    if let Some(managed) = &managed {
        for project in names(managed).unwrap_or_default() {
            let _ = std::fs::remove_dir(managed.join(project));
        }
    }
    for folder in [managed.as_deref(), state_dir, install_dir]
        .into_iter()
        .flatten()
    {
        let _ = std::fs::remove_dir(folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn uninstall_verifies_the_written_copy_before_removing_anything() {
        let root = tempfile::tempdir().unwrap();
        let state_dir = root.path().join("state");
        drop(Controller::open(&state_dir).unwrap());
        let store = StateStore::open(state_dir.join(DATABASE)).unwrap();
        let closed = store.when_closed();
        drop(store);
        closed.await;
        let stopped = stopped(&state_dir).await.unwrap();
        let request = Request {
            state_dir: state_dir.clone(),
            install_dir: None,
            remove_data: true,
        };
        let plan = survey(&stopped.engine(), &request).await.unwrap();
        let written = backup::write(&state_dir, &root.path().join("copy")).unwrap();
        std::fs::write(written.directory.join(IDENTITY), b"truncated").unwrap();

        let error = finish(stopped, plan, written, true).await.unwrap_err();
        assert!(error.to_string().contains("did not verify"));
        assert!(state_dir.join(DATABASE).exists());
        assert!(state_dir.join(IDENTITY).exists());
    }
}
