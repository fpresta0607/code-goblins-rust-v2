//! Linux and macOS: the engine is a bundled native binary on this machine.
use crate::{
    connection, record,
    status::{Problem, Quiet, Step},
};
use std::{
    env,
    fs::{self, OpenOptions},
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tauri::Url;

pub const QUIT_LABEL: &str = "Quit desktop (leave engine running)";

pub struct Engine {
    state: PathBuf,
    resources: PathBuf,
}

fn home_dir() -> connection::Result<PathBuf> {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or("HOME is missing")?;
    Ok(home.canonicalize()?)
}

fn executable(path: &Path) -> connection::Result<PathBuf> {
    if !path.is_absolute() {
        return Err("executable path must be absolute".into());
    }
    let path = path.canonicalize()?;
    let meta = fs::metadata(&path)?;
    if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
        return Err("required executable is unavailable".into());
    }
    Ok(path)
}

fn herdr_candidates(resources: &Path, home: &Path) -> [PathBuf; 6] {
    [
        resources.join("runtime/herdr-core"),
        home.join(".local/bin/hc"),
        home.join(".cargo/bin/hc"),
        PathBuf::from("/opt/homebrew/bin/hc"),
        PathBuf::from("/usr/local/bin/hc"),
        PathBuf::from("/usr/bin/hc"),
    ]
}

fn herdr(resources: &Path) -> connection::Result<PathBuf> {
    if let Some(path) = env::var_os("GOBLINS_HC") {
        return executable(Path::new(&path));
    }
    herdr_candidates(resources, &home_dir()?)
        .iter()
        .find_map(|path| executable(path).ok())
        .ok_or_else(|| "install pinned Herdr Core 0.1.23 or set GOBLINS_HC".into())
}

impl Engine {
    pub fn locate(resources: PathBuf, _local_data: PathBuf) -> connection::Result<Self> {
        let home = home_dir()?;
        let state = env::var_os("GOBLINS_STATE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/state/goblins-v2"));
        Ok(Self { state, resources })
    }

    /// Reach the running engine, or start the bundled one. Each step is
    /// announced before it begins.
    pub fn start_or_connect(
        &self,
        progress: &dyn Fn(Step),
        _is_pressed: bool,
    ) -> Result<Url, Problem> {
        let (state, resources) = (self.state.as_path(), self.resources.as_path());
        progress(Step::FINDING);
        if let Ok(engine) = record::connect(state) {
            return record::home(&engine).map_err(|_| Problem::launch_refused());
        }
        record::private_state(state, true).map_err(|_| Problem::start_failed())?;
        // A stale or ambiguous instance is not authority to launch another one.
        if fs::symlink_metadata(state.join("connection.json")).is_ok() {
            return Err(Problem::engine_unverified());
        }
        let binary = executable(&resources.join("runtime/goblinsd"))
            .map_err(|_| Problem::engine_files_missing())?;
        let ui = resources
            .join("runtime/web")
            .canonicalize()
            .map_err(|_| Problem::engine_files_missing())?;
        if !ui.join("index.html").is_file() {
            return Err(Problem::engine_files_missing());
        }
        let hc = herdr(resources).map_err(|_| herdr_missing())?;
        progress(Step::STARTING);
        let mut child = launch(state, &binary, &ui, &hc).map_err(|_| Problem::start_failed())?;
        progress(Step::WAITING);
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            match child.try_wait() {
                Ok(None) => {}
                Ok(Some(_)) => return Err(Problem::engine_exited()),
                Err(_) => return Err(Problem::start_failed()),
            }
            if let Ok(engine) = record::connect(state) {
                thread::spawn(move || {
                    let _ = child.wait();
                });
                return record::home(&engine).map_err(|_| Problem::launch_refused());
            }
            thread::sleep(Duration::from_millis(200));
        }
        // Never kill or relaunch on timeout. Reconcile the possible live child.
        thread::spawn(move || {
            let _ = child.wait();
        });
        Err(Problem::start_unconfirmed())
    }

    pub fn proves(&self, page: &Url) -> bool {
        record::connect(&self.state).is_ok_and(|engine| record::serves(&engine, page))
    }

    /// The controller is this user's own process here and outlives the shell.
    pub fn shell_exited(&self) {}

    /// Asks the engine, through its own client, to stop when no turn or job
    /// is running or queued. The client returns once the engine has gone.
    pub fn stop_when_quiet(&self) -> Quiet {
        if fs::symlink_metadata(self.state.join("connection.json")).is_err() {
            return Quiet::NotRunning;
        }
        let Ok(binary) = executable(&self.resources.join("runtime/goblinsd")) else {
            return Quiet::Unconfirmed;
        };
        Command::new(binary)
            .arg("--state-dir")
            .arg(&self.state)
            .args(["stop", "--when-quiet"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_or(Quiet::Unconfirmed, |output| {
                Quiet::from_command(output.status.code(), &output.stdout)
            })
    }
}

fn herdr_missing() -> Problem {
    Problem::new("herdr-missing", "Herdr Core 0.1.23 is not installed")
}

fn launch(state: &Path, binary: &Path, ui: &Path, hc: &Path) -> connection::Result<Child> {
    let log = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(state.join("desktop-engine.log"))?;
    let metadata = log.metadata()?;
    // SAFETY: geteuid has no arguments.
    if !metadata.is_file()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
    {
        return Err("engine log is not a private regular file".into());
    }
    let stderr = log.try_clone()?;
    Ok(Command::new(binary)
        .arg("--state-dir")
        .arg(state)
        .arg("serve")
        .arg("--hc")
        .arg(hc)
        .arg("--ui-dist")
        .arg(ui)
        .arg("--listen")
        .arg("127.0.0.1:0")
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(stderr))
        .process_group(0)
        .spawn()?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_offline_page_has_a_block_for_missing_herdr() {
        use crate::status::page;
        page::assert_offers_the_owner_a_way_on(page::SHELL, &super::herdr_missing());
    }

    #[test]
    fn the_herdr_core_the_package_carries_is_used_before_any_other() {
        let candidates = super::herdr_candidates(
            std::path::Path::new("/usr/lib/Code Goblins"),
            std::path::Path::new("/home/owner"),
        );

        assert_eq!(
            candidates[0],
            std::path::Path::new("/usr/lib/Code Goblins/runtime/herdr-core")
        );
    }

    #[test]
    fn stop_engine_reports_what_the_engines_own_client_answered() {
        use crate::status::Quiet;
        use std::{fs, process::Command};
        let root = tempfile::tempdir().unwrap();
        let engine_with = |name: &str, client: Option<&str>| {
            let state = root.path().join(name).join("state");
            let resources = root.path().join(name).join("resources");
            fs::create_dir_all(&state).unwrap();
            fs::create_dir_all(resources.join("runtime")).unwrap();
            fs::write(state.join("connection.json"), "{}").unwrap();
            if let Some(client) = client {
                // Written by another process, so no open handle of this one
                // keeps the script busy when it runs.
                let written = Command::new("/bin/sh")
                    .args(["-c", "printf '%s' \"$1\" > \"$0\" && chmod 700 \"$0\""])
                    .arg(resources.join("runtime/goblinsd"))
                    .arg(client)
                    .status()
                    .unwrap();
                assert!(written.success());
            }
            super::Engine { state, resources }
        };
        let cases = [
            (
                "stopped",
                Some("#!/bin/sh\nprintf '{\"stopped\":true}'\n"),
                Quiet::Stopped,
            ),
            (
                "busy",
                Some(
                    "#!/bin/sh\nprintf '{\"turns\":1,\"active_jobs\":0,\"queued_jobs\":2}'\nexit 75\n",
                ),
                Quiet::Busy {
                    turns: 1,
                    active_jobs: 0,
                    queued_jobs: 2,
                },
            ),
            ("failed", Some("#!/bin/sh\nexit 1\n"), Quiet::Unconfirmed),
            ("no-client", None, Quiet::Unconfirmed),
        ];

        for (name, client, expected) in cases {
            assert_eq!(
                engine_with(name, client).stop_when_quiet(),
                expected,
                "{name}"
            );
        }
        let idle = engine_with("idle", None);
        fs::remove_file(idle.state.join("connection.json")).unwrap();
        assert_eq!(idle.stop_when_quiet(), Quiet::NotRunning);
    }
}
