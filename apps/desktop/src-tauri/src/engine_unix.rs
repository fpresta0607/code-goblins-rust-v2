//! Linux and macOS: the engine is a bundled native binary on this machine.
use crate::{
    connection, record,
    status::{Problem, Step},
};
use goblins_desktop_update::{
    Update, Version,
    launch::{self as first_launch, Stopped},
    recorded::Recorded,
    report::{self, Report},
};
use std::{
    env,
    ffi::OsStr,
    fs::{self, OpenOptions},
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tauri::Url;

pub const QUIT_LABEL: &str = "Quit desktop (leave engine running)";

pub struct Engine {
    state: PathBuf,
    resources: PathBuf,
    update: Arc<Recorded>,
    watching: Arc<AtomicBool>,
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

fn herdr_candidates(resources: &Path, home: &Path) -> [PathBuf; 7] {
    [
        resources.join("runtime/herdr-core"),
        home.join(".local/share/code-goblins-v2/herdr-core/0.1.23/herdr-core"),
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
    pub fn locate(
        resources: PathBuf,
        _local_data: PathBuf,
        update: Arc<Recorded>,
    ) -> connection::Result<Self> {
        let home = home_dir()?;
        let state = env::var_os("GOBLINS_STATE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/state/goblins-v2"));
        Ok(Self {
            state,
            resources,
            update,
            watching: Arc::new(AtomicBool::new(false)),
        })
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
        let bundled = resources.join("runtime");
        let connected = record::connect(state);
        let prepared = self.prepare(&bundled, connected.is_ok());
        if let Ok(engine) = connected {
            match &prepared {
                Some(Update::Switching { .. }) => self.answered(),
                Some(update) => self.stop_previous_when_quiet(update, &bundled),
                None => {}
            }
            self.report(&engine);
            return record::home(&engine).map_err(|_| Problem::launch_refused());
        }
        record::private_state(state, true).map_err(|_| Problem::start_failed())?;
        // A stale or ambiguous instance is not authority to launch another one.
        if fs::symlink_metadata(state.join("connection.json")).is_ok() {
            return Err(Problem::engine_unverified());
        }
        let mut machine = Machine {
            state,
            resources,
            progress,
        };
        let Some(update) = prepared else {
            return start_from(&machine, &bundled).inspect(|_| self.report_started());
        };
        let (after, started) = first_launch::start(
            &mut machine,
            &update,
            self.update.shell(),
            &bundled,
            self.update.builds(),
        );
        self.record(after);
        if started.is_ok() {
            self.report_started();
        }
        started.map_err(|stopped| match stopped {
            Stopped::Launch(problem) => problem,
            Stopped::Unavailable(why) => Problem::new(
                "start-failed",
                format!("The previous engine was not started: {why}"),
            ),
        })
    }

    fn prepare(&self, bundled: &Path, is_engine_running: bool) -> Option<Update> {
        let update = self
            .update
            .update()
            .inspect_err(|problem| eprintln!("app update: {problem}"))
            .ok()?;
        let prepared =
            first_launch::prepare(&update, self.update.shell(), is_engine_running, || {
                probe(bundled)
            });
        Some(self.record(prepared))
    }

    fn record(&self, update: Update) -> Update {
        if let Err(problem) = self.update.set(update.clone()).and(self.update.tidy()) {
            eprintln!("app update: {problem}");
        }
        update
    }

    fn answered(&self) {
        match self.update.mark_engine_answered() {
            Ok(update) => {
                self.record(update);
            }
            Err(problem) => eprintln!("app update: {problem}"),
        }
    }

    pub fn project_file(&self, page: &Url, project_id: &str, relative: &str) -> Option<PathBuf> {
        let engine = record::connect(&self.state).ok()?;
        if !record::serves(&engine, page) {
            return None;
        }
        let root = record::project_root(&engine, project_id)?;
        crate::project_file::inside(&root, relative)
    }

    fn stop_previous_when_quiet(&self, update: &Update, bundled: &Path) {
        let Some(previous) = first_launch::engine_to_stop(update, self.update.shell()) else {
            return;
        };
        let words = ["stop".as_ref(), "--when-quiet".as_ref()];
        match engine_command(bundled, &self.state, &words) {
            Ok(answer) => eprintln!(
                "app update: the engine of {previous} was asked to stop once quiet: {}",
                answer.trim()
            ),
            Err(why) => eprintln!(
                "app update: the engine of {previous} could not be asked to stop once quiet: {why}"
            ),
        }
    }

    pub fn when_previous_stops(&self, then: impl FnOnce() + Send + 'static) {
        let is_waiting = self.update.update().is_ok_and(|update| {
            first_launch::engine_to_stop(&update, self.update.shell()).is_some()
        });
        if !is_waiting || self.watching.swap(true, Ordering::AcqRel) {
            return;
        }
        let record = self.state.join("connection.json");
        let watching = self.watching.clone();
        thread::spawn(move || {
            while fs::symlink_metadata(&record).is_ok() {
                thread::sleep(Duration::from_secs(2));
            }
            watching.store(false, Ordering::Release);
            then();
        });
    }

    fn report(&self, engine: &record::Connection) {
        let Ok(update) = self.update.update() else {
            return;
        };
        let Some(outcome) = Report::of(&update, self.update.shell()) else {
            return;
        };
        if let Err(problem) = record::post(engine, report::PATH, &outcome.body()) {
            eprintln!("app update: the engine was not told how the last update went: {problem}");
        }
    }

    fn report_started(&self) {
        match record::connect(&self.state) {
            Ok(engine) => self.report(&engine),
            Err(problem) => {
                eprintln!(
                    "app update: the started engine could not be reached to report the update: {problem}"
                )
            }
        }
    }

    pub fn proves(&self, page: &Url) -> bool {
        record::connect(&self.state).is_ok_and(|engine| record::serves(&engine, page))
    }

    /// The controller is this user's own process here and outlives the shell.
    pub fn shell_exited(&self) {}
}

struct Machine<'a> {
    state: &'a Path,
    resources: &'a Path,
    progress: &'a dyn Fn(Step),
}

impl first_launch::Host for Machine<'_> {
    type Engine = Url;
    type Problem = Problem;

    fn launch(&mut self, runtime: &Path) -> Result<Url, Problem> {
        start_from(self, runtime)
    }

    fn reason(&self, problem: &Problem) -> String {
        problem.reason.clone()
    }

    fn may_still_answer(&self, problem: &Problem) -> bool {
        *problem == Problem::start_unconfirmed()
    }

    fn back_up_state(&mut self, previous: &Path, copy: &Path) -> Result<(), String> {
        let words = ["backup".as_ref(), "--to".as_ref(), copy.as_os_str()];
        engine_command(previous, self.state, &words).map(drop)
    }

    fn restore_state(&mut self, previous: &Path, copy: &Path) -> Result<(), String> {
        let words = ["restore".as_ref(), "--from".as_ref(), copy.as_os_str()];
        engine_command(previous, self.state, &words).map(drop)
    }
}

fn start_from(machine: &Machine<'_>, runtime: &Path) -> Result<Url, Problem> {
    let (state, resources, progress) = (machine.state, machine.resources, machine.progress);
    let binary =
        executable(&runtime.join("goblinsd")).map_err(|_| Problem::engine_files_missing())?;
    let ui = runtime
        .join("web")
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

fn probe(runtime: &Path) -> Result<Version, String> {
    let binary = executable(&runtime.join("goblinsd"))
        .map_err(|_| "the engine file is missing or cannot be run".to_string())?;
    let output = Command::new(binary)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "asked for its version, it exited with {}",
            output.status
        ));
    }
    let printed = String::from_utf8_lossy(&output.stdout);
    let version = printed
        .split_whitespace()
        .last()
        .ok_or("asked for its version, it printed nothing")?;
    Version::try_from(version.to_string())
}

fn engine_command(runtime: &Path, state: &Path, words: &[&OsStr]) -> Result<String, String> {
    let binary = executable(&runtime.join("goblinsd")).map_err(|error| error.to_string())?;
    let output = Command::new(binary)
        .arg("--state-dir")
        .arg(state)
        .args(words)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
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
        assert_eq!(
            candidates[1],
            std::path::Path::new(
                "/home/owner/.local/share/code-goblins-v2/herdr-core/0.1.23/herdr-core"
            ),
            "the Herdr Core the setup press installed comes next"
        );
    }
}
