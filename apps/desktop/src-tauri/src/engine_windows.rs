//! Windows: the engine is a Linux program and runs inside WSL2. This file
//! runs `wsl.exe` and reaches the forwarded loopback port; what the output
//! means is decided in `wsl`.
//!
//! The controller's instance token never crosses into Windows. The engine's
//! own client authenticates with the private record inside the distribution,
//! and Windows receives the address and a launch code. The public health check over the
//! forwarded port then shows that a Goblins controller answers there.
use crate::{
    connection, native_windows,
    setup::{
        self, Ended, Event, Linux, Machine, Phase, Port, Progress, Setup, Shown, Subsystem, Wait,
    },
    status::{Checked, Problem, Quiet, Step},
    wsl::{self, Answers, EngineState, Layout, Outcome, Plan, Wsl},
};
use goblins_desktop_update::{Event as UpdateEvent, Update, recorded::Recorded, report::Report};
use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Read, Write},
    net::SocketAddr,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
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
const PROOF: Duration = Duration::from_secs(5);
const DOWNLOAD: Duration = Duration::from_secs(30 * 60);
const QUIET_STOP: Duration = Duration::from_secs(50);
const RECORD_FILE: &str = "windows-setup.json";
const RESTART_ARGUMENTS: [&str; 5] = ["/r", "/t", "0", "/d", "p:4:2"];

#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    distribution: String,
    user: String,
}

struct Prepared {
    target: Target,
    probe: wsl::Probe,
}

pub struct Engine {
    resources: PathBuf,
    record: PathBuf,
    layout: Layout,
    setup: Mutex<Setup>,
    owner: Mutex<Option<isize>>,
    plan_lines: Mutex<Vec<String>>,
    /// The distribution and user of the engine this shell last reached.
    reached: Mutex<Option<Target>>,
    /// A shipped version that failed to start and was rolled back in this run.
    rolled_back: Mutex<Option<String>>,
    watching: AtomicBool,
}

/// A Windows program by its full path, so nothing else on the search path can stand in.
fn system_program(name: &str) -> Option<Command> {
    let mut command = Command::new(native_windows::system_program_path(name)?);
    // A windowed application would otherwise flash a console for every call.
    command.creation_flags(CREATE_NO_WINDOW);
    Some(command)
}

fn run_program(
    program: Option<Command>,
    arguments: &[&str],
    input: Option<String>,
    limit: Duration,
) -> Outcome {
    let Some(mut command) = program else {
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

fn run(arguments: &[&str], input: Option<String>, limit: Duration) -> Outcome {
    run_program(system_program("wsl.exe"), arguments, input, limit)
}

/// Every command starts in the Linux home directory. Started from the shell's
/// own folder it would run on a mounted Windows drive.
fn in_distribution(target: &Target) -> [&str; 9] {
    [
        "--distribution",
        target.distribution.as_str(),
        "--user",
        target.user.as_str(),
        "--cd",
        "~",
        "--exec",
        "/bin/sh",
        "-s",
    ]
}

fn in_setup(
    distribution: &str,
    is_root: bool,
    action: &str,
    variables: &[(&str, &str)],
    limit: Duration,
) -> Outcome {
    let mut arguments = vec!["--distribution", distribution];
    if is_root {
        arguments.extend(["--user", "root"]);
    }
    arguments.extend(["--cd", "/", "--exec", "/bin/sh", "-s"]);
    run(
        &arguments,
        Some(wsl::setup_script(action, variables)),
        limit,
    )
}

pub fn prepare_windows(step: setup::Step) -> i32 {
    let arguments: &[&str] = match step {
        setup::Step::WindowsComponents => &["--install", "--no-distribution"],
        setup::Step::WindowsUpdate => &["--update"],
        _ => return setup::ELEVATED_REFUSED_EXIT,
    };
    let _held = match native_windows::hold_preparation() {
        native_windows::Preparation::Held(held) => held,
        native_windows::Preparation::Busy => return setup::ELEVATED_BUSY_EXIT,
        native_windows::Preparation::Unavailable => return setup::ELEVATED_FAILED_EXIT,
    };
    let Some(temporary) = native_windows::private_temporary() else {
        return setup::ELEVATED_FAILED_EXIT;
    };
    let exit = match native_windows::elevated_environment(&temporary) {
        Some(environment) => {
            let program = system_program("wsl.exe").map(|mut command| {
                command.env_clear().envs(environment);
                command
            });
            wsl::elevated_exit(&run_program(program, arguments, None, DOWNLOAD))
        }
        None => setup::ELEVATED_FAILED_EXIT,
    };
    let _ = fs::remove_dir_all(&temporary);
    exit
}

fn unavailable(detail: Option<String>) -> Problem {
    wsl::ubuntu_unavailable(detail.as_deref())
}

/// WSL forwards a loopback port of the distribution to Windows. That is
/// checked here, never assumed: the page is only opened once the controller
/// answers on the Windows side.
fn reach(address: SocketAddr) -> Result<Url, Problem> {
    let origin = format!("http://{address}");
    let client = connection::client().map_err(|_| wsl::loopback_blocked())?;
    let deadline = Instant::now() + FORWARD;
    while connection::health(&client, &origin).is_err() {
        if Instant::now() >= deadline {
            return Err(wsl::loopback_blocked());
        }
        thread::sleep(Duration::from_millis(200));
    }
    Url::parse(&format!("{origin}/")).map_err(|_| wsl::loopback_blocked())
}

fn proof_from_port(home: &Url, nonce: &str, code_sha256: &str) -> Option<String> {
    let origin = home.origin().ascii_serialization();
    let response = connection::client()
        .ok()?
        .post(home.join("v2/engine-proof").ok()?)
        .header("origin", &origin)
        .header("content-type", "application/json")
        .body(format!(
            "{{\"nonce\":\"{nonce}\",\"code_sha256\":\"{code_sha256}\"}}"
        ))
        .send()
        .ok()?
        .error_for_status()
        .ok()?;
    let mut answer = Vec::new();
    response.take(4096).read_to_end(&mut answer).ok()?;
    let answer: serde_json::Value = serde_json::from_slice(&answer).ok()?;
    answer["proof"].as_str().map(str::to_owned)
}

fn load(record: &Path) -> Progress {
    fs::read(record)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

#[derive(Default)]
struct Seen {
    distribution: Option<String>,
    taken: BTreeSet<String>,
    missing: Option<Vec<&'static wsl::Tool>>,
    target: Option<Target>,
    probe: Option<wsl::Probe>,
    proposal: Option<wsl::Proposal>,
    detail: Option<String>,
}

impl Seen {
    fn proposal(&self) -> wsl::Proposal {
        let windows_user = env::var("USERNAME").unwrap_or_default();
        wsl::Proposal {
            distribution: self
                .distribution
                .clone()
                .unwrap_or_else(|| wsl::DISTRIBUTION.to_string()),
            user: self.target.as_ref().map_or_else(
                || wsl::linux_user_name(&windows_user, &self.taken),
                |target| target.user.clone(),
            ),
            packages: self
                .missing
                .clone()
                .unwrap_or_else(|| wsl::TOOLS.iter().collect()),
            is_new_distribution: self.distribution.is_none(),
        }
    }
}

struct Host<'a> {
    engine: &'a Engine,
    progress: &'a dyn Fn(Step),
    seen: Seen,
}

impl Host<'_> {
    fn inside(&mut self, distribution: String) -> Linux {
        (self.progress)(wsl::STEP_ACCOUNT);
        let account = match in_setup(&distribution, false, "account", &[], ANSWER) {
            Outcome::Exited { code: 0, stdout } => {
                wsl::answers(&stdout).and_then(|answers| wsl::account(&answers))
            }
            Outcome::Exited { stdout, .. } => {
                self.seen.detail = wsl::complaint(&stdout);
                None
            }
            Outcome::Unavailable | Outcome::TimedOut => None,
        };
        self.seen.distribution = Some(distribution.clone());
        let Some(account) = account else {
            return Linux::Unreachable;
        };
        self.seen.taken = account.taken;
        self.seen.missing = Some(account.missing);
        let Some(user) = account.user else {
            return Linux::NoUser;
        };
        let target = Target { distribution, user };
        (self.progress)(wsl::STEP_TOOLS);
        let probe = match self.engine.host(&target, "probe", &[], ANSWER) {
            Ok(answers) => wsl::probe(&answers),
            Err(detail) => {
                self.seen.detail = detail;
                None
            }
        };
        let Some(probe) = probe else {
            return Linux::Unreachable;
        };
        let linux = if probe.missing.is_empty() {
            Linux::Ready
        } else {
            Linux::Lacking
        };
        self.seen.missing = Some(probe.missing.clone());
        self.seen.target = Some(target);
        self.seen.probe = Some(probe);
        linux
    }
}

impl Port for Host<'_> {
    fn observe(&mut self) -> Machine {
        self.seen = Seen::default();
        (self.progress)(wsl::STEP_WSL);
        let boot = native_windows::boot();
        let found = wsl::detect(
            &run(&["--status"], None, ANSWER),
            &run(&["--list", "--verbose"], None, ANSWER),
        );
        let subsystem = match found {
            Wsl::Missing => Subsystem::Missing,
            Wsl::Unreadable => Subsystem::Unreadable,
            Wsl::VersionOne => Subsystem::VersionOne,
            Wsl::NoDistribution => wsl::without_distribution(
                native_windows::components(),
                &run(&["--version"], None, ANSWER),
            ),
            Wsl::Stopped(distribution) => {
                (self.progress)(wsl::STEP_DISTRIBUTION);
                Subsystem::Ubuntu(self.inside(distribution))
            }
            Wsl::Ready(distribution) => Subsystem::Ubuntu(self.inside(distribution)),
        };
        let proposal = self.seen.proposal();
        let names = proposal.names();
        self.seen.proposal = Some(proposal);
        Machine {
            boot,
            subsystem,
            names,
        }
    }

    fn run(&mut self, step: setup::Step) -> Ended {
        let unseen = || Ended::Failed("Ubuntu was not found".to_string());
        match step {
            setup::Step::WindowsComponents | setup::Step::WindowsUpdate => {
                native_windows::elevate(self.engine.owner(), step)
            }
            setup::Step::Restart => wsl::ended(run_program(
                system_program("shutdown.exe"),
                &RESTART_ARGUMENTS,
                None,
                ANSWER,
            )),
            setup::Step::Distribution => wsl::ended(run(
                &["--install", wsl::DISTRIBUTION, "--no-launch"],
                None,
                DOWNLOAD,
            )),
            setup::Step::LinuxUser => match (&self.seen.distribution, &self.seen.proposal) {
                (Some(distribution), Some(proposal)) => wsl::ended(in_setup(
                    distribution,
                    true,
                    "user",
                    &[("NAME", proposal.user.as_str())],
                    ANSWER,
                )),
                _ => unseen(),
            },
            setup::Step::Packages => match (&self.seen.distribution, &self.seen.proposal) {
                (Some(distribution), Some(proposal)) if !proposal.packages.is_empty() => {
                    wsl::ended(in_setup(
                        distribution,
                        true,
                        "packages",
                        &[("PACKAGES", wsl::packages(&proposal.packages).as_str())],
                        DOWNLOAD,
                    ))
                }
                _ => unseen(),
            },
        }
    }

    fn register_resume(&mut self) -> bool {
        native_windows::register_resume()
    }

    fn record(&mut self, progress: &Progress) -> bool {
        self.engine.save(progress)
    }

    fn forget(&mut self) {
        let _ = fs::remove_file(&self.engine.record);
    }

    fn show(&mut self, shown: &Shown) {
        if let Shown::Running(step) = shown {
            (self.progress)(wsl::running(*step));
        }
    }
}

impl Engine {
    pub fn locate(resources: PathBuf, local_data: PathBuf) -> connection::Result<Self> {
        let record = local_data.join(RECORD_FILE);
        let progress = load(&record);
        Ok(Self {
            resources,
            record,
            layout: Layout::INSTALLED,
            setup: Mutex::new(Setup::resume(progress)),
            owner: Mutex::new(None),
            plan_lines: Mutex::new(Vec::new()),
            reached: Mutex::new(None),
            rolled_back: Mutex::new(None),
            watching: AtomicBool::new(false),
        })
    }

    pub fn page(&self, template: &str) -> String {
        let lines = self
            .plan_lines
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        wsl::page_with_plan(template, &lines)
    }

    pub fn set_owner(&self, window: isize) {
        *self.owner.lock().unwrap_or_else(PoisonError::into_inner) = Some(window);
    }

    fn owner(&self) -> Option<isize> {
        *self.owner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, progress: &Progress) -> bool {
        let Some(folder) = self.record.parent() else {
            return false;
        };
        let staged = self.record.with_extension("json.new");
        serde_json::to_vec(progress).is_ok_and(|bytes| {
            fs::create_dir_all(folder).is_ok()
                && fs::write(&staged, bytes).is_ok()
                && fs::rename(&staged, &self.record).is_ok()
        })
    }

    /// One action of the host script. An error carries what the failed step
    /// said, when it said anything.
    fn host(
        &self,
        target: &Target,
        action: &str,
        variables: &[(&str, &str)],
        limit: Duration,
    ) -> Result<Answers, Option<String>> {
        let text = wsl::script(self.layout, action, variables);
        match run(&in_distribution(target), Some(text), limit) {
            Outcome::Exited { code: 0, stdout } => wsl::answers(&stdout).ok_or(None),
            Outcome::Exited { stdout, .. } => Err(wsl::complaint(&stdout)),
            Outcome::Unavailable | Outcome::TimedOut => Err(None),
        }
    }

    fn state(&self, target: &Target, limit: Duration) -> Result<EngineState, Problem> {
        let answers = self
            .host(target, "status", &[], limit)
            .map_err(unavailable)?;
        wsl::engine_state(&answers).ok_or_else(|| unavailable(None))
    }

    fn engine_files(&self) -> PathBuf {
        self.resources.join("runtime").join("engine")
    }

    fn shipped(&self) -> Result<Option<wsl::Shipped>, Problem> {
        match fs::read(self.engine_files().join("manifest.json")) {
            Ok(manifest) => wsl::shipped(&manifest)
                .map(Some)
                .ok_or_else(wsl::manifest_unreadable),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(wsl::manifest_unreadable()),
        }
    }

    /// The controller runs in the foreground of this `wsl.exe`, which keeps
    /// the distribution alive for it. Neither is tied to the shell: the engine
    /// writes to its own log, and the process is left alone when the shell exits.
    fn launch(&self, target: &Target) -> Result<Child, Problem> {
        let mut child = system_program("wsl.exe")
            .ok_or_else(Problem::start_failed)?
            .args(in_distribution(target))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| Problem::start_failed())?;
        let text = wsl::script(self.layout, "start", &[]);
        let mut stdin = child.stdin.take().ok_or_else(Problem::start_failed)?;
        // A launcher that dies before reading is seen as its exit while waiting.
        thread::spawn(move || stdin.write_all(text.as_bytes()));
        Ok(child)
    }

    fn await_engine(
        &self,
        target: &Target,
        host: &mut Child,
        progress: &dyn Fn(Step),
    ) -> Result<Url, Problem> {
        let deadline = Instant::now() + START;
        loop {
            if let EngineState::Running { address, .. } = self.state(target, ANSWER)? {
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
    fn roll_back(
        &self,
        target: Target,
        commit: String,
        progress: &dyn Fn(Step),
    ) -> Result<Url, Problem> {
        self.host(&target, "rollback", &[("COMMIT", &commit)], INSTALL)
            .map_err(|detail| wsl::rollback_failed(detail.as_deref()))?;
        *self
            .rolled_back
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(commit);
        let mut host = self.launch(&target)?;
        let home = self.await_engine(&target, &mut host, progress)?;
        self.open_home(target, home, ANSWER)
    }

    fn open_selected(
        &self,
        target: Target,
        home: Url,
        candidate: Option<&str>,
    ) -> Result<Url, Problem> {
        let page = self.open_home(target.clone(), home, ANSWER)?;
        if let Some(commit) = candidate {
            self.host(&target, "confirm-update", &[("COMMIT", commit)], INSTALL)
                .map_err(|detail| wsl::install_failed(detail.as_deref()))?;
        }
        Ok(page)
    }

    fn prepare(&self, progress: &dyn Fn(Step), is_pressed: bool) -> Result<Prepared, Problem> {
        let mut held = self.setup.lock().unwrap_or_else(PoisonError::into_inner);
        let mut host = Host {
            engine: self,
            progress,
            seen: Seen::default(),
        };
        let event = if is_pressed {
            Event::Pressed
        } else {
            Event::Start
        };
        *held = setup::drive(held.clone(), event, &mut host);
        let Seen {
            target,
            probe,
            missing,
            proposal,
            detail,
            ..
        } = host.seen;
        let missing = missing.unwrap_or_default();
        if let (Phase::Waiting(Wait::Plan(plan)), Some(proposal)) = (&held.phase, &proposal) {
            *self
                .plan_lines
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = proposal.lines(plan);
        }
        match (&held.phase, target, probe) {
            (Phase::Ready, Some(target), Some(probe)) => Ok(Prepared { target, probe }),
            (Phase::Waiting(wait), _, _) => Err(wsl::waiting(wait, &missing, detail.as_deref())),
            _ => Err(wsl::waiting(
                &Wait::Blocked(setup::Blocked::Unreadable),
                &missing,
                None,
            )),
        }
    }

    /// Reach the running engine, or prepare what Windows and Ubuntu lack,
    /// install the engine and start it. Each step is announced before it begins.
    pub fn start_or_connect(
        &self,
        progress: &dyn Fn(Step),
        is_pressed: bool,
    ) -> Result<Url, Problem> {
        let Prepared { target, probe } = self.prepare(progress, is_pressed)?;

        let shipped = self.shipped()?;
        let returned = probe.returned.filter(|commit| {
            shipped
                .as_ref()
                .is_some_and(|package| package.commit == *commit)
        });
        *self
            .rolled_back
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = returned.clone();
        progress(Step::FINDING);
        match self.state(&target, ANSWER)? {
            EngineState::Running { address, .. } => {
                progress(wsl::STEP_LOOPBACK);
                let home = reach(address)?;
                return self.open_selected(target, home, probe.pending.as_deref());
            }
            EngineState::Unverifiable => return Err(Problem::engine_unverified()),
            // A live engine that does not answer is never joined by a second one.
            EngineState::Unanswered => return Err(wsl::engine_unanswered()),
            EngineState::Stopped => {}
        }

        if let Some(commit) = probe.pending {
            return self.roll_back(target, commit, progress);
        }
        let files = self.engine_files();
        let files = files
            .to_str()
            .map(wsl::plain_path)
            .ok_or_else(Problem::engine_files_missing)?;
        let mut updated = None;
        match wsl::plan(shipped, probe.selected.as_deref(), returned.as_deref()) {
            Plan::Nothing => return Err(Problem::engine_files_missing()),
            Plan::Keep => {}
            Plan::Install(shipped) => {
                progress(wsl::STEP_INSTALL);
                let variables = [
                    ("RESOURCES", files),
                    ("COMMIT", shipped.commit.as_str()),
                    ("ARCHIVE", shipped.archive.as_str()),
                    ("SELECTED", probe.selected.as_deref().unwrap_or_default()),
                ];
                self.host(&target, "install", &variables, INSTALL)
                    .map_err(|detail| wsl::install_failed(detail.as_deref()))?;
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
            self.host(&target, "herdr", &variables, INSTALL)
                .map_err(|detail| wsl::herdr_failed(detail.as_deref()))?;
        }

        progress(Step::STARTING);
        let mut host = self.launch(&target)?;
        progress(Step::WAITING);
        match (self.await_engine(&target, &mut host, progress), updated) {
            (Ok(home), commit) => self.open_selected(target, home, commit.as_deref()),
            (Err(problem), Some(commit)) if problem == Problem::engine_exited() => {
                self.roll_back(target, commit, progress)
            }
            (Err(problem), _) => Err(problem),
        }
    }

    pub fn project_file(&self, page: &Url, project_id: &str, relative: &str) -> Option<PathBuf> {
        if !self.proves(page) {
            return None;
        }
        let target = self.reached.lock().ok()?.clone()?;
        const LIST: &str = r#"import json, pathlib, subprocess, sys
root, state = map(pathlib.Path, sys.argv[1:])
commit = json.loads((root / "selection.json").read_text())["selected"]
if len(commit) not in (40, 64) or any(c not in "0123456789abcdef" for c in commit):
    sys.exit(1)
binary = root / "versions" / commit / "bin/goblinsd"
listed = json.loads(subprocess.check_output([binary, "--state-dir", state, "project", "list"]))
project_id, relative = json.load(sys.stdin)
cwd = next(item["cwd"] for item in listed["projects"] if item["id"] == project_id)"#;
        let script = format!("{LIST}\n{}", crate::project_file::WSL_RESOLVE);
        let Outcome::Exited { code: 0, stdout } = run(
            &[
                "--distribution",
                &target.distribution,
                "--user",
                &target.user,
                "--cd",
                "~",
                "--exec",
                "/usr/bin/python3",
                "-I",
                "-c",
                &script,
                self.layout.root,
                self.layout.state,
            ],
            Some(serde_json::to_string(&(project_id, relative)).ok()?),
            PROOF,
        ) else {
            return None;
        };
        let file: String = serde_json::from_slice(&stdout).ok()?;
        if !file.starts_with('/')
            || file.contains(['\\', ':', '"'])
            || file.split('/').any(|part| part.ends_with(['.', ' ']))
        {
            return None;
        }
        Some(PathBuf::from(format!(
            r"\\wsl.localhost\{}{}",
            target.distribution,
            file.replace('/', "\\")
        )))
    }

    pub fn proves(&self, page: &Url) -> bool {
        let Some(target) = self
            .reached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        else {
            return false;
        };
        page.join("/")
            .is_ok_and(|home| self.open_home(target, home, PROOF).is_ok())
    }

    fn open_home(&self, target: Target, home: Url, limit: Duration) -> Result<Url, Problem> {
        let nonce = native_windows::nonce().ok_or_else(Problem::launch_refused)?;
        let opening = home.origin().ascii_serialization();
        let answers = self.host(
            &target,
            "open",
            &[("NONCE", &nonce), ("OPENING", &opening)],
            limit,
        );
        *self.reached.lock().unwrap_or_else(PoisonError::into_inner) = Some(target);
        let answers = answers.map_err(|_| Problem::launch_refused())?;
        wsl::proved_home(home.clone(), &answers, |code| {
            proof_from_port(&home, &nonce, &native_windows::sha256(code.as_bytes())?)
        })
    }

    pub fn reconcile_update(
        self: &Arc<Self>,
        recorded: &Recorded,
        refresh: impl FnOnce() + Send + 'static,
    ) -> Result<(), String> {
        let current = recorded.update()?;
        if matches!(current, Update::Idle { .. }) {
            return Ok(());
        }
        let target = self
            .reached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or("No verified Ubuntu engine")?;
        let shell = recorded.shell();
        let previous = match &current {
            Update::Pending {
                upgrade,
                preparing: goblins_desktop_update::Preparing::Engine,
            }
            | Update::WaitingForQuiet { upgrade }
            | Update::Switching { upgrade }
                if upgrade.to() == shell =>
            {
                Some(upgrade)
            }
            _ => None,
        };
        let mut outcome = current.clone();
        if let Some(upgrade) = previous {
            let previous = upgrade.from();
            if self
                .rolled_back
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_some()
            {
                outcome = recorded.set(Update::Returned {
                    upgrade: upgrade.clone(),
                    reason: wsl::update_rolled_back().reason,
                })?;
            } else {
                let answer = self
                    .host(
                        &target,
                        "update-engine",
                        &[
                            ("EXPECTED", &shell.to_string()),
                            ("PREVIOUS", &previous.to_string()),
                        ],
                        QUIET_STOP,
                    )
                    .map_err(|why| {
                        why.unwrap_or_else(|| "The engine did not confirm its version".into())
                    })?;
                match answer.get("update").map(String::as_str) {
                    Some("current") => outcome = recorded.mark_engine_answered()?,
                    Some("waiting" | "manual") => {
                        recorded.apply(UpdateEvent::Probed)?;
                        if !self.watching.swap(true, Ordering::AcqRel) {
                            let engine = self.clone();
                            thread::spawn(move || {
                                loop {
                                    match engine.state(&target, ANSWER) {
                                        Ok(
                                            EngineState::Running { is_ours: true, .. }
                                            | EngineState::Unanswered,
                                        ) => thread::park_timeout(Duration::from_secs(2)),
                                        Ok(EngineState::Stopped) => {
                                            refresh();
                                            break;
                                        }
                                        _ => break,
                                    }
                                }
                                engine.watching.store(false, Ordering::Release);
                            });
                        }
                        return Ok(());
                    }
                    _ => return Err("The engine update was not confirmed".into()),
                }
            }
        }
        if let Some(report) = Report::of(&outcome, shell) {
            let answer = self
                .host(
                    &target,
                    "update-report",
                    &[
                        ("EXPECTED", &outcome.selected().to_string()),
                        ("REPORT", &report.body()),
                    ],
                    ANSWER,
                )
                .map_err(|why| {
                    why.unwrap_or_else(|| "The engine did not accept the update record".into())
                })?;
            if answer.get("update").is_none_or(|value| value != "reported") {
                return Err("The update report was not confirmed".into());
            }
        }
        Ok(())
    }

    pub fn work(&self) -> Checked {
        let Some(target) = self
            .reached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        else {
            return Checked::NotRunning;
        };
        self.host(&target, "work", &[], QUIET_STOP)
            .map_or(Checked::Unconfirmed, |answers| wsl::work(&answers))
    }

    pub fn stop_when_quiet(&self) -> Quiet {
        let Some(target) = self
            .reached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        else {
            return Quiet::NotRunning;
        };
        self.host(&target, "quiet-stop", &[], QUIET_STOP)
            .map_or(Quiet::Unconfirmed, |answers| wsl::quiet(&answers))
    }

    pub fn shell_exited(&self) -> Option<String> {
        let target = self
            .reached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()?;
        let result = match self.host(&target, "stop", &[], QUIET_STOP) {
            Ok(answers)
                if answers
                    .get("quiet")
                    .is_some_and(|answer| answer == "not-owned") =>
            {
                return None;
            }
            Ok(answers) => wsl::quiet(&answers),
            Err(_) => Quiet::Unconfirmed,
        };
        match result {
            Quiet::Stopped | Quiet::NotRunning => None,
            refused => Some(refused.refusal("Desktop quit")),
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
        engine_with(PathBuf::from(resources))
    }

    fn engine_with(resources: PathBuf) -> Engine {
        Engine {
            resources,
            record: env::temp_dir().join("goblins-desktop-check-setup.json"),
            layout: CHECK,
            setup: Mutex::new(Setup::resume(Progress::default())),
            owner: Mutex::new(None),
            plan_lines: Mutex::new(Vec::new()),
            reached: Mutex::new(None),
            rolled_back: Mutex::new(None),
            watching: AtomicBool::new(false),
        }
    }

    fn narrate(started: Instant) -> impl Fn(Step) {
        move |step| println!("{:>6} ms  {}", started.elapsed().as_millis(), step.line)
    }

    fn ubuntu() -> Target {
        let found = wsl::detect(
            &run(&["--status"], None, ANSWER),
            &run(&["--list", "--verbose"], None, ANSWER),
        );
        println!("detected {found:?}");
        let (Wsl::Ready(distribution) | Wsl::Stopped(distribution)) = found else {
            panic!("a WSL 2 Ubuntu");
        };
        let Outcome::Exited { code: 0, stdout } =
            in_setup(&distribution, false, "account", &[], ANSWER)
        else {
            panic!("the account answer");
        };
        let user = wsl::answers(&stdout)
            .and_then(|answers| wsl::account(&answers))
            .and_then(|account| account.user)
            .expect("a Linux user");
        Target { distribution, user }
    }

    #[test]
    #[ignore = "needs WSL2 with Ubuntu and a scratch installer folder"]
    fn live_1_herdr_is_placed_only_when_its_checksum_matches() {
        let engine = engine();
        let target = ubuntu();
        let files = engine.engine_files();
        let files = wsl::plain_path(files.to_str().expect("UTF-8 path"));
        let place = |checksum: &str| {
            let variables = [
                ("RESOURCES", files),
                ("HERDR_ARCHIVE", wsl::HERDR_ARCHIVE),
                ("HERDR_SHA256", checksum),
            ];
            engine.host(&target, "herdr", &variables, INSTALL)
        };
        // The scratch archive is not the published one, so the pinned value refuses it.
        assert_eq!(
            place(wsl::HERDR_SHA256),
            Err(Some(
                "Herdr Core does not match its pinned SHA-256".to_string()
            ))
        );
        let probe = engine.host(&target, "probe", &[], ANSWER).expect("probe");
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
            .start_or_connect(&narrate(started), false)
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
            .start_or_connect(&narrate(started), false)
            .expect("reconnected to the running engine");
        let target = ubuntu();
        let before = engine.state(&target, ANSWER).expect("status");
        println!("{before:?}");
        assert!(matches!(
            before,
            EngineState::Running {
                is_ours: true,
                active_jobs: 1..,
                ..
            }
        ));
        let _ = engine.shell_exited();
        assert_eq!(engine.state(&target, ANSWER), Ok(before));
    }

    #[test]
    #[ignore = "needs the engine left running by live_2 with no job in it"]
    fn live_4_exit_stops_an_idle_engine() {
        let engine = engine();
        let started = Instant::now();
        engine
            .start_or_connect(&narrate(started), false)
            .expect("reconnected to the running engine");
        let stopping = Instant::now();
        let _ = engine.shell_exited();
        println!("{:>6} ms  to stop", stopping.elapsed().as_millis());
        assert_eq!(engine.state(&ubuntu(), ANSWER), Ok(EngineState::Stopped));
    }

    #[test]
    #[ignore = "needs a stopped engine and an installer folder whose newer engine exits at once"]
    fn live_5_an_update_that_does_not_start_is_rolled_back() {
        let engine = engine();
        let started = Instant::now();
        let url = engine
            .start_or_connect(&narrate(started), false)
            .expect("previous version starts without a second press");
        assert!(engine.rolled_back.lock().unwrap().is_some());
        println!("{:>6} ms  answered at {url}", started.elapsed().as_millis());
    }

    fn open_running_engine() -> Result<Url, Problem> {
        let engine = engine_with(PathBuf::new());
        let target = ubuntu();
        let EngineState::Running { address, .. } = engine.state(&target, ANSWER).expect("status")
        else {
            panic!("an engine running in the check state folder");
        };
        engine.open_home(target, reach(address)?, ANSWER)
    }

    #[test]
    fn an_engine_this_shell_never_reached_is_never_proven() {
        let engine = engine_with(PathBuf::new());

        assert!(!engine.proves(&Url::parse("http://127.0.0.1:4729/#shell").unwrap()));
    }

    #[test]
    #[ignore = "needs an engine running in the check state folder inside Ubuntu"]
    fn live_8_the_engine_that_opened_home_proves_itself_again() {
        let engine = engine_with(PathBuf::new());
        let target = ubuntu();
        let EngineState::Running { address, .. } = engine.state(&target, ANSWER).expect("status")
        else {
            panic!("an engine running in the check state folder");
        };
        let opened = engine
            .open_home(target, reach(address).expect("the port answers"), ANSWER)
            .expect("Home opens");

        assert!(engine.proves(&opened));
    }

    #[test]
    #[ignore = "needs an engine running in the check state folder inside Ubuntu"]
    fn live_6_home_opens_with_a_code_once_the_port_signs_the_nonce() {
        let url = open_running_engine().expect("Home opens");
        let fragment = url.fragment().expect("a launch fragment");
        assert!(fragment.starts_with("launch=") && fragment.ends_with("&shell"));
        println!(
            "opened {} with a launch code",
            url.origin().ascii_serialization()
        );
    }

    #[test]
    #[ignore = "needs a Windows program holding the port of an engine running in the check state folder"]
    fn live_7_a_program_that_took_the_port_is_never_handed_a_code() {
        assert_eq!(open_running_engine(), Err(wsl::port_taken()));
    }
}
