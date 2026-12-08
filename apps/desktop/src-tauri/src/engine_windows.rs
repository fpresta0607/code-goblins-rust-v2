//! Windows: the engine is a Linux program and runs inside WSL2. This file
//! runs `wsl.exe` and reaches the forwarded loopback port; what the output
//! means is decided in `wsl`.
//!
//! The controller's instance token never crosses into Windows. The engine's
//! own client authenticates with the private record inside the distribution,
//! and Windows receives the address alone. The public health check over the
//! forwarded port then shows that a Goblins controller answers there.
use crate::{
    connection,
    status::{Problem, Step},
    wsl::{self, Answers, EngineState, Layout, Outcome, Plan},
};
use std::{
    env, fs,
    io::{self, Read, Write},
    net::SocketAddr,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use tauri::Url;

pub const QUIT_LABEL: &str = "Quit desktop";

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Long enough for a stopped distribution to boot on its first command.
const ANSWER: Duration = Duration::from_secs(45);
const INSTALL: Duration = Duration::from_secs(300);
const START: Duration = Duration::from_secs(60);
const FORWARD: Duration = Duration::from_secs(10);
/// The shell is closing and nobody is watching, so it does not linger.
const EXIT: Duration = Duration::from_secs(10);

pub struct Engine {
    resources: PathBuf,
    layout: Layout,
    /// The distribution of the engine this shell last reached.
    distribution: Mutex<Option<String>>,
    /// A shipped version that failed to start and was rolled back in this run.
    rolled_back: Mutex<Option<String>>,
}

/// `wsl.exe` by its full path, so nothing else on the search path can stand in.
fn wsl_exe() -> Option<Command> {
    let path = PathBuf::from(env::var_os("SystemRoot")?)
        .join("System32")
        .join("wsl.exe");
    let mut command = Command::new(path);
    // A windowed application would otherwise flash a console for every call.
    command.creation_flags(CREATE_NO_WINDOW);
    Some(command)
}

fn run(arguments: &[&str], input: Option<String>, limit: Duration) -> Outcome {
    let Some(mut command) = wsl_exe() else {
        return Outcome::Unavailable;
    };
    command
        .args(arguments)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else {
        return Outcome::Unavailable;
    };
    // Both pipes are served from their own threads: a child that never reads
    // or never stops writing must still meet the time limit below.
    let (sender, output) = mpsc::channel();
    if let Some(mut stdout) = child.stdout.take() {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if stdout.read_to_end(&mut bytes).is_ok() {
                let _ = sender.send(bytes);
            }
        });
    }
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        // A child that exits before reading is reported by its exit code.
        thread::spawn(move || stdin.write_all(text.as_bytes()));
    }
    let deadline = Instant::now() + limit;
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Outcome::TimedOut;
            }
        }
    };
    match (code, output.recv_timeout(Duration::from_secs(5))) {
        (Some(code), Ok(stdout)) => Outcome::Exited { code, stdout },
        _ => Outcome::TimedOut,
    }
}

/// Every command starts in the Linux home directory. Started from the shell's
/// own folder it would run on a mounted Windows drive.
fn in_distribution(distribution: &str) -> [&str; 7] {
    [
        "--distribution",
        distribution,
        "--cd",
        "~",
        "--exec",
        "/bin/sh",
        "-s",
    ]
}

fn unavailable(detail: Option<String>) -> Problem {
    wsl::failed(
        "ubuntu-unavailable",
        "Ubuntu did not answer",
        detail.as_deref(),
    )
}

/// WSL forwards a loopback port of the distribution to Windows. That is
/// checked here, never assumed: the page is only opened once the controller
/// answers on the Windows side.
fn reach(address: SocketAddr) -> Result<Url, Problem> {
    let blocked = || {
        Problem::new(
            "loopback-blocked",
            "The engine runs in Ubuntu but Windows cannot reach it",
        )
    };
    let origin = format!("http://{address}");
    let client = connection::client().map_err(|_| blocked())?;
    let deadline = Instant::now() + FORWARD;
    while connection::health(&client, &origin).is_err() {
        if Instant::now() >= deadline {
            return Err(blocked());
        }
        thread::sleep(Duration::from_millis(200));
    }
    Url::parse(&format!("{origin}/")).map_err(|_| blocked())
}

impl Engine {
    pub fn locate(resources: PathBuf) -> connection::Result<Self> {
        Ok(Self {
            resources,
            layout: Layout::INSTALLED,
            distribution: Mutex::new(None),
            rolled_back: Mutex::new(None),
        })
    }

    /// One action of the host script. An error carries what the failed step
    /// said, when it said anything.
    fn host(
        &self,
        distribution: &str,
        action: &str,
        variables: &[(&str, &str)],
        limit: Duration,
    ) -> Result<Answers, Option<String>> {
        let text = wsl::script(self.layout, action, variables);
        match run(&in_distribution(distribution), Some(text), limit) {
            Outcome::Exited { code: 0, stdout } => wsl::answers(&stdout).ok_or(None),
            Outcome::Exited { stdout, .. } => Err(wsl::complaint(&stdout)),
            Outcome::Unavailable | Outcome::TimedOut => Err(None),
        }
    }

    fn state(&self, distribution: &str, limit: Duration) -> Result<EngineState, Problem> {
        let answers = self
            .host(distribution, "status", &[], limit)
            .map_err(unavailable)?;
        wsl::engine_state(&answers).ok_or_else(|| unavailable(None))
    }

    fn engine_files(&self) -> PathBuf {
        self.resources.join("runtime").join("engine")
    }

    fn shipped(&self) -> Result<Option<wsl::Shipped>, Problem> {
        let unreadable = || {
            Problem::new(
                "install-failed",
                "The engine manifest in this installation cannot be read",
            )
        };
        match fs::read(self.engine_files().join("manifest.json")) {
            Ok(manifest) => wsl::shipped(&manifest).map(Some).ok_or_else(unreadable),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(unreadable()),
        }
    }

    /// The controller runs in the foreground of this `wsl.exe`, which keeps
    /// the distribution alive for it. Neither is tied to the shell: the engine
    /// writes to its own log, and the process is left alone when the shell exits.
    fn launch(&self, distribution: &str) -> Result<Child, Problem> {
        let failed = || Problem::new("start-failed", "The engine could not be started in Ubuntu");
        let mut child = wsl_exe()
            .ok_or_else(failed)?
            .args(in_distribution(distribution))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| failed())?;
        let text = wsl::script(self.layout, "start", &[]);
        let mut stdin = child.stdin.take().ok_or_else(failed)?;
        // A launcher that dies before reading is seen as its exit while waiting.
        thread::spawn(move || stdin.write_all(text.as_bytes()));
        Ok(child)
    }

    fn await_engine(
        &self,
        distribution: &str,
        host: &mut Child,
        progress: &dyn Fn(Step),
    ) -> Result<Url, Problem> {
        let deadline = Instant::now() + START;
        loop {
            if let EngineState::Running { address, .. } = self.state(distribution, ANSWER)? {
                progress(wsl::STEP_LOOPBACK);
                return reach(address);
            }
            if !matches!(host.try_wait(), Ok(None)) {
                return Err(Problem::engine_exited());
            }
            // Never stop or start again here: the engine may still come up.
            if Instant::now() >= deadline {
                return Err(Problem::start_unconfirmed());
            }
            thread::sleep(Duration::from_millis(300));
        }
    }

    /// Select the previous version again after an update that did not start.
    fn roll_back(&self, distribution: &str, commit: String) -> Problem {
        match self.host(distribution, "rollback", &[], ANSWER) {
            Ok(_) => {
                if let Ok(mut rolled_back) = self.rolled_back.lock() {
                    *rolled_back = Some(commit);
                }
                Problem::new(
                    "update-rolled-back",
                    "The new engine version did not start and the previous one is selected again",
                )
            }
            Err(detail) => wsl::failed(
                "install-failed",
                "The new engine version did not start and the previous one could not be selected",
                detail.as_deref(),
            ),
        }
    }

    fn bring_up(&self, start: bool, progress: &dyn Fn(Step)) -> Result<Url, Problem> {
        progress(wsl::STEP_WSL);
        let (distribution, must_start) = wsl::detect(
            &run(&["--status"], None, ANSWER),
            &run(&["--list", "--verbose"], None, ANSWER),
        )
        .distribution()?;
        progress(if must_start {
            wsl::STEP_DISTRIBUTION
        } else {
            wsl::STEP_TOOLS
        });
        let answers = self
            .host(&distribution, "probe", &[], ANSWER)
            .map_err(unavailable)?;
        let probe = wsl::probe(&answers).ok_or_else(|| unavailable(None))?;
        if !probe.missing.is_empty() {
            return Err(wsl::tools_missing(&probe.missing));
        }

        progress(Step::FINDING);
        match self.state(&distribution, ANSWER)? {
            EngineState::Running { address, .. } => {
                progress(wsl::STEP_LOOPBACK);
                let url = reach(address)?;
                self.remember(distribution);
                return Ok(url);
            }
            EngineState::Unverifiable => return Err(Problem::engine_unverified()),
            EngineState::Unanswered => {
                return Err(Problem::new(
                    "engine-unanswered",
                    "The engine is running in Ubuntu but does not answer",
                ));
            }
            EngineState::Stopped => {}
        }
        if !start {
            return Err(Problem::new("engine-stopped", "No engine is running"));
        }

        let files = self.engine_files();
        let files = files
            .to_str()
            .map(wsl::plain_path)
            .ok_or_else(Problem::engine_files_missing)?;
        let rolled_back = self
            .rolled_back
            .lock()
            .ok()
            .and_then(|commit| commit.clone());
        let mut updated = None;
        match wsl::plan(
            self.shipped()?,
            probe.selected.as_deref(),
            rolled_back.as_deref(),
        ) {
            Plan::Nothing => return Err(Problem::engine_files_missing()),
            Plan::Keep => {}
            Plan::Install(shipped) => {
                progress(wsl::STEP_INSTALL);
                let variables = [
                    ("RESOURCES", files),
                    ("COMMIT", shipped.commit.as_str()),
                    ("ARCHIVE", shipped.archive.as_str()),
                ];
                self.host(&distribution, "install", &variables, INSTALL)
                    .map_err(|detail| {
                        wsl::failed(
                            "install-failed",
                            "The engine could not be installed in Ubuntu",
                            detail.as_deref(),
                        )
                    })?;
                // Only an update has a previous version to go back to.
                updated = probe.selected.is_some().then_some(shipped.commit);
            }
        }
        if !probe.has_herdr {
            progress(wsl::STEP_HERDR);
            let variables = [
                ("RESOURCES", files),
                ("HERDR_ARCHIVE", wsl::HERDR_ARCHIVE),
                ("HERDR_SHA256", wsl::HERDR_SHA256),
            ];
            self.host(&distribution, "herdr", &variables, INSTALL)
                .map_err(|detail| {
                    wsl::failed(
                        "herdr-failed",
                        "Herdr Core could not be placed",
                        detail.as_deref(),
                    )
                })?;
        }

        progress(Step::STARTING);
        let mut host = self.launch(&distribution)?;
        progress(Step::WAITING);
        match (
            self.await_engine(&distribution, &mut host, progress),
            updated,
        ) {
            (Ok(url), _) => {
                self.remember(distribution);
                Ok(url)
            }
            (Err(problem), Some(commit)) if problem == Problem::engine_exited() => {
                Err(self.roll_back(&distribution, commit))
            }
            (Err(problem), _) => Err(problem),
        }
    }

    fn remember(&self, distribution: String) {
        if let Ok(mut reached) = self.distribution.lock() {
            *reached = Some(distribution);
        }
    }

    pub fn start_or_connect(&self, start: bool) -> connection::Result<Url> {
        self.bring_up(start, &|_| {})
            .map_err(|problem| problem.reason.into())
    }

    /// An idle engine would hold the WSL virtual machine and its memory for
    /// nothing, so the shell stops the one it installed when it has no
    /// running or queued job. Anything it cannot confirm is left running.
    pub fn shell_exited(&self) {
        let Some(distribution) = self.distribution.lock().ok().and_then(|name| name.clone()) else {
            return;
        };
        if !self
            .state(&distribution, EXIT)
            .is_ok_and(|state| wsl::should_stop(&state))
        {
            return;
        }
        let stopped = self.host(&distribution, "stop", &[], EXIT);
        if !stopped.is_ok_and(|answers| {
            answers
                .get("stopped")
                .is_some_and(|stopped| stopped == "yes")
        }) {
            eprintln!("desktop exit: engine stop not confirmed");
        }
    }
}

/// Checks against a real WSL2 Ubuntu, run by hand and in this order:
/// `cargo test live_ -- --ignored --nocapture --test-threads=1`.
/// They touch only the two scratch folders named below under the Linux home.
/// `GOBLINS_DESKTOP_CHECK_RESOURCES` names a folder shaped like the installed
/// resources, and `GOBLINS_DESKTOP_CHECK_HERDR_SHA256` is the checksum of the
/// Herdr archive placed in it for the check.
#[cfg(test)]
mod live {
    use super::*;

    const CHECK: Layout = Layout {
        root: "goblins-desktop-check-install",
        state: "goblins-desktop-check-state",
    };

    fn engine() -> Engine {
        let resources = env::var_os("GOBLINS_DESKTOP_CHECK_RESOURCES")
            .expect("GOBLINS_DESKTOP_CHECK_RESOURCES names the scratch installer folder");
        Engine {
            resources: PathBuf::from(resources),
            layout: CHECK,
            distribution: Mutex::new(None),
            rolled_back: Mutex::new(None),
        }
    }

    fn narrate(started: Instant) -> impl Fn(Step) {
        move |step| println!("{:>6} ms  {}", started.elapsed().as_millis(), step.line)
    }

    fn ubuntu() -> String {
        let found = wsl::detect(
            &run(&["--status"], None, ANSWER),
            &run(&["--list", "--verbose"], None, ANSWER),
        );
        println!("detected {found:?}");
        found.distribution().expect("a WSL 2 Ubuntu").0
    }

    #[test]
    #[ignore = "needs WSL2 with Ubuntu and a scratch installer folder"]
    fn live_1_herdr_is_placed_only_when_its_checksum_matches() {
        let engine = engine();
        let distribution = ubuntu();
        let files = engine.engine_files();
        let files = wsl::plain_path(files.to_str().expect("UTF-8 path"));
        let place = |checksum: &str| {
            let variables = [
                ("RESOURCES", files),
                ("HERDR_ARCHIVE", wsl::HERDR_ARCHIVE),
                ("HERDR_SHA256", checksum),
            ];
            engine.host(&distribution, "herdr", &variables, INSTALL)
        };
        // The scratch archive is not the published one, so the pinned value refuses it.
        assert_eq!(
            place(wsl::HERDR_SHA256),
            Err(Some(
                "Herdr Core does not match its pinned SHA-256".to_string()
            ))
        );
        let probe = engine
            .host(&distribution, "probe", &[], ANSWER)
            .expect("probe");
        assert!(!wsl::probe(&probe).expect("probe answers").has_herdr);
        let checksum = env::var("GOBLINS_DESKTOP_CHECK_HERDR_SHA256")
            .expect("GOBLINS_DESKTOP_CHECK_HERDR_SHA256");
        assert_eq!(place(&checksum).expect("placed")["herdr"], "present");
    }

    #[test]
    #[ignore = "needs WSL2 with Ubuntu and a scratch installer folder"]
    fn live_2_install_start_and_reach_the_engine_from_windows() {
        let engine = engine();
        let started = Instant::now();
        let url = engine
            .bring_up(true, &narrate(started))
            .expect("engine reached from Windows");
        println!("{:>6} ms  answered at {url}", started.elapsed().as_millis());
        let state = engine.state(&ubuntu(), ANSWER).expect("status");
        println!("{state:?}");
        assert!(matches!(state, EngineState::Running { is_ours: true, .. }));
        // The test process now ends without `shell_exited`, as a shell that
        // leaves its engine running does.
    }

    #[test]
    #[ignore = "needs the engine left running by live_2 and one job started in it"]
    fn live_3_exit_leaves_a_busy_engine_running() {
        let engine = engine();
        let started = Instant::now();
        engine
            .bring_up(false, &narrate(started))
            .expect("reconnected to the running engine");
        let distribution = ubuntu();
        let before = engine.state(&distribution, ANSWER).expect("status");
        println!("{before:?}");
        assert!(matches!(
            before,
            EngineState::Running {
                is_ours: true,
                active_jobs: 1..,
                ..
            }
        ));
        engine.shell_exited();
        assert_eq!(engine.state(&distribution, ANSWER), Ok(before));
    }

    #[test]
    #[ignore = "needs the engine left running by live_2 with no job in it"]
    fn live_4_exit_stops_an_idle_engine() {
        let engine = engine();
        let started = Instant::now();
        engine
            .bring_up(false, &narrate(started))
            .expect("reconnected to the running engine");
        let stopping = Instant::now();
        engine.shell_exited();
        println!("{:>6} ms  to stop", stopping.elapsed().as_millis());
        assert_eq!(engine.state(&ubuntu(), ANSWER), Ok(EngineState::Stopped));
    }

    #[test]
    #[ignore = "needs a stopped engine and an installer folder whose newer engine exits at once"]
    fn live_5_an_update_that_does_not_start_is_rolled_back() {
        let engine = engine();
        let started = Instant::now();
        let problem = engine
            .bring_up(true, &narrate(started))
            .expect_err("the update cannot start");
        println!(
            "{:>6} ms  {}",
            started.elapsed().as_millis(),
            problem.reason
        );
        assert_eq!(problem.anchor, "update-rolled-back");
        // Trying again in the same run keeps the previous version.
        let url = engine
            .bring_up(true, &narrate(started))
            .expect("previous version starts");
        println!("{:>6} ms  answered at {url}", started.elapsed().as_millis());
    }
}
