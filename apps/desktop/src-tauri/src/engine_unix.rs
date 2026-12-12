//! Linux and macOS: the engine is a bundled native binary on this machine.
use crate::{
    connection, record,
    status::{Checked, Problem, Quiet, Step},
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
    io::{self, Read},
    os::unix::{
        fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::Url;

const QUIET_STOP: Duration = Duration::from_secs(50);
const MAX_ANSWER_BYTES: u64 = 64 * 1024;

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

fn is_stopped(state: &Path) -> bool {
    if !matches!(fs::symlink_metadata(state.join("connection.json")), Err(error) if error.kind() == io::ErrorKind::NotFound)
    {
        return false;
    }
    match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(state.join("controller.lock"))
    {
        Ok(lock) => {
            lock.metadata().is_ok_and(|metadata| metadata.is_file()) && lock.try_lock().is_ok()
        }
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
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
        if let Ok(engine) = connected {
            match &self.prepare(&bundled, true) {
                Some(Update::Switching { .. }) => self.answered(),
                Some(update) => self.stop_previous_when_quiet(update, &bundled),
                None => {}
            }
            self.report(&engine);
            return record::home(&engine).map_err(|_| Problem::launch_refused());
        }
        record::private_state(state, true).map_err(|_| Problem::start_failed())?;
        // A stale or ambiguous instance is not authority to launch another one.
        if !is_stopped(state) {
            return Err(Problem::engine_unverified());
        }
        let prepared = self.prepare(&bundled, false);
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
        let state = self.state.clone();
        let watching = self.watching.clone();
        thread::spawn(move || {
            while !is_stopped(&state) {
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
    pub fn shell_exited(&self) -> Option<String> {
        None
    }

    pub fn work(&self) -> Checked {
        self.work_within(QUIET_STOP)
    }

    fn work_within(&self, limit: Duration) -> Checked {
        if !self.is_recorded() {
            return Checked::NotRunning;
        }
        self.ask_client("work", limit)
            .map_or(Checked::Unconfirmed, |(code, answer)| {
                Checked::from_command(code, &answer)
            })
    }

    pub fn stop_when_quiet(&self) -> Quiet {
        self.stop_within(QUIET_STOP)
    }

    fn stop_within(&self, limit: Duration) -> Quiet {
        if !self.is_recorded() {
            return if is_stopped(&self.state) {
                Quiet::NotRunning
            } else {
                Quiet::Unconfirmed
            };
        }
        self.ask_client("stop", limit)
            .map_or(Quiet::Unconfirmed, |(code, answer)| {
                Quiet::from_command(code, &answer)
            })
    }

    fn is_recorded(&self) -> bool {
        fs::symlink_metadata(self.state.join("connection.json")).is_ok()
    }

    fn ask_client(&self, command: &str, limit: Duration) -> Option<(Option<i32>, Vec<u8>)> {
        let binary = executable(&self.resources.join("runtime/goblinsd")).ok()?;
        let mut child = Command::new(binary)
            .arg("--state-dir")
            .arg(&self.state)
            .arg(command)
            .args(if command == "stop" {
                &["--if-quiet"][..]
            } else {
                &[]
            })
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let deadline = Instant::now() + limit;
        let mut stdout = child.stdout.take()?;
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let mut answer = Vec::new();
            let read = (&mut stdout)
                .take(MAX_ANSWER_BYTES + 1)
                .read_to_end(&mut answer);
            let is_complete = read.is_ok() && answer.len() as u64 <= MAX_ANSWER_BYTES;
            let _ = io::copy(&mut stdout, &mut io::sink());
            let _ = sender.send(is_complete.then_some(answer));
        });
        let answer = receiver.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Some((status.code(), answer.ok()??)),
                Ok(None) if Instant::now() < deadline => {
                    thread::park_timeout(
                        deadline
                            .saturating_duration_since(Instant::now())
                            .min(Duration::from_millis(10)),
                    );
                }
                Ok(None) => {
                    child.kill().ok()?;
                    let _ = child.wait();
                    return None;
                }
                Err(_) => return None,
            }
        }
    }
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

    #[test]
    fn the_previous_engine_must_release_both_its_record_and_its_lock() {
        let state = tempfile::tempdir().unwrap();
        let lock = std::fs::File::create(state.path().join("controller.lock")).unwrap();
        lock.try_lock().unwrap();
        assert!(!super::is_stopped(state.path()));
        drop(lock);
        let record = state.path().join("connection.json");
        std::fs::write(&record, "{}").unwrap();
        assert!(!super::is_stopped(state.path()));
        std::fs::remove_file(record).unwrap();
        assert!(super::is_stopped(state.path()));
    }

    #[test]
    fn stop_engine_reports_what_the_engines_own_client_answered() {
        use super::Duration;
        use crate::status::{Checked, Quiet, Work};
        use std::{fs, process::Command};
        let root = tempfile::tempdir().unwrap();
        let engine_with = |name: &str, client: Option<&str>| {
            let state = root.path().join(name).join("state");
            let resources = root.path().join(name).join("resources");
            fs::create_dir_all(&state).unwrap();
            fs::create_dir_all(resources.join("runtime")).unwrap();
            fs::write(state.join("connection.json"), "{}").unwrap();
            if let Some(client) = client {
                let written = Command::new("/bin/sh")
                    .args(["-c", "printf '%s' \"$1\" > \"$0\" && chmod 700 \"$0\""])
                    .arg(resources.join("runtime/goblinsd"))
                    .arg(client)
                    .status()
                    .unwrap();
                assert!(written.success());
            }
            let update = crate::app_update::AppUpdate::open(
                state.clone(),
                resources.clone(),
                env!("CARGO_PKG_VERSION"),
            )
            .unwrap()
            .recorded;
            super::Engine {
                state,
                resources,
                update,
                watching: Default::default(),
            }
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
                    "#!/bin/sh\nprintf '{\"turns\":1,\"queued_messages\":0,\"active_jobs\":0,\"queued_jobs\":2}'\nexit 75\n",
                ),
                Quiet::Busy(Work {
                    turns: 1,
                    queued_messages: 0,
                    active_jobs: 0,
                    queued_jobs: 2,
                }),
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
        #[cfg(target_os = "linux")]
        {
            let abandoned = engine_with(
                "abandoned",
                Some("#!/bin/sh\necho $$ > \"$2/pid\"\nexec >&-\nexec tail -f /dev/null\n"),
            );
            let result = abandoned.stop_within(Duration::from_secs(1));
            let pid = fs::read_to_string(abandoned.state.join("pid")).unwrap();
            assert_eq!(result, Quiet::Unconfirmed);
            assert!(
                !std::path::Path::new("/proc").join(pid.trim()).exists(),
                "the timeout must finish reaping its own client"
            );
        }
        let hung = engine_with("hung", Some("#!/bin/sh\nexec sleep 60\n"));
        let started = std::time::Instant::now();
        assert_eq!(
            hung.stop_within(Duration::from_millis(500)),
            Quiet::Unconfirmed
        );
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "a client that never answers is left behind"
        );
        for (name, script) in [
            (
                "floods",
                "#!/bin/sh\nhead -c 200000 /dev/zero\nexec sleep 60\n",
            ),
            ("lingers", "#!/bin/sh\nexec >&-\nexec sleep 60\n"),
        ] {
            let started = std::time::Instant::now();
            assert_eq!(
                engine_with(name, Some(script)).stop_within(Duration::from_millis(500)),
                Quiet::Unconfirmed,
                "{name}"
            );
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "{name}: the deadline covers the exit, not only the output"
            );
        }
        let idle = engine_with("idle", None);
        fs::remove_file(idle.state.join("connection.json")).unwrap();
        assert_eq!(idle.stop_when_quiet(), Quiet::NotRunning);
        assert_eq!(idle.work(), Checked::NotRunning);
        let counting = engine_with(
            "counting",
            Some(
                "#!/bin/sh\nprintf '{\"turns\":0,\"queued_messages\":1,\"active_jobs\":0,\"queued_jobs\":0}'\n",
            ),
        );
        assert_eq!(
            counting.work(),
            Checked::Running(Work {
                turns: 0,
                queued_messages: 1,
                active_jobs: 0,
                queued_jobs: 0,
            })
        );
        assert_eq!(
            hung.work_within(Duration::from_millis(500)),
            Checked::Unconfirmed
        );
    }
}
