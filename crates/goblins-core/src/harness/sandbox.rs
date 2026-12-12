//! Required operating system containment for harness launches.
//! No host root/home mount and no unsupported-platform or failed-launch fallback.
mod seatbelt;

use super::types::*;
use crate::{controller::executable_path, state::StateError};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

const START_CHECK_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_SAID: usize = 400;
pub(crate) const MAX_PRODUCT_FOLDERS: usize = 16;
const INSTALL_STEP: &str =
    "Install Bubblewrap (on Ubuntu: sudo apt install bubblewrap), then restart Goblins";
const NAMESPACES_STEP: &str =
    "Allow unprivileged user namespaces, which Bubblewrap needs, then restart Goblins";
const ENGINE_FOLDERS: [&str; 4] = ["agents", "bridges", "gates", "worktrees"];
const SHIMS: &str = "/run/goblins";
const OPENER: &str = "/run/goblins/xdg-open";
const INSTALL_HOME: &str = "/tmp/home";
const PRODUCT_TMP_BYTES: u64 = 64 * 1024 * 1024;
const PRODUCT_PROCESSES: u32 = 64;
const PRODUCT_ADDRESS_SPACE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const PRODUCT_FILE_BYTES: u64 = PRODUCT_TMP_BYTES;
const PRODUCT_OPEN_FILES: u32 = 256;
const PRODUCT_MEMORY_BYTES: u64 = 1024 * 1024 * 1024;
const PRODUCT_STARTED: &str = "goblins-product-started";
pub(crate) const LINK_OUTBOX: &str = "/run/goblins/links";
const TERMINAL_PROGRAM: [&str; 2] = ["/usr/bin/env", "--default-signal=INT,QUIT"];
const OWNER_VARIABLES: [&str; 6] = [
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
    "DBUS_SESSION_BUS_ADDRESS",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SandboxStatus {
    Ready,
    Unavailable { reason: String, step: String },
}

pub(crate) struct GateWorkspace<'a> {
    pub cwd: &'a Path,
    pub product_mounts: &'a [(PathBuf, PathBuf)],
}

#[derive(Debug)]
pub(super) enum Backend {
    Bubblewrap(PathBuf),
    Seatbelt,
}

pub struct Sandbox {
    backend: std::result::Result<Backend, SandboxStatus>,
    owner_home: PathBuf,
    session_bus: Option<String>,
    display: Option<String>,
    look: fn() -> Seen,
    memory_scope: Option<PathBuf>,
    product_refusal: Option<String>,
    user_id: u32,
}

pub(crate) struct Seen {
    sockets: Option<String>,
    listeners: String,
}

const DISPLAY_FILES: &str = "/tmp";

fn look_now() -> Seen {
    Seen {
        sockets: std::fs::read_to_string("/proc/net/unix").ok(),
        listeners: ["/proc/net/tcp", "/proc/net/tcp6"]
            .into_iter()
            .filter_map(|table| std::fs::read_to_string(table).ok())
            .collect(),
    }
}

impl Sandbox {
    pub async fn start(bwrap: &Path, owner_home: PathBuf) -> Arc<Self> {
        let program = if cfg!(target_os = "macos") {
            Path::new(seatbelt::PROGRAM)
        } else {
            bwrap
        };
        Self::start_on(std::env::consts::OS, program, owner_home).await
    }

    pub async fn start_on(target: &str, program: &Path, owner_home: PathBuf) -> Arc<Self> {
        let systemd_run = crate::resources::probe_enforcement().await.systemd_run;
        Self::start_looking(target, program, owner_home, look_now, systemd_run).await
    }

    async fn start_looking(
        target: &str,
        program: &Path,
        owner_home: PathBuf,
        look: fn() -> Seen,
        systemd_run: Option<PathBuf>,
    ) -> Arc<Self> {
        let session_bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
        let display = std::env::var("DISPLAY").ok();
        let backend = match target {
            "macos" => seatbelt::check(program).await.map(|()| Backend::Seatbelt),
            "linux" => {
                let seen = look();
                check(
                    program,
                    session_bus.as_deref(),
                    display.as_deref(),
                    seen.sockets.as_deref(),
                    &seen.listeners,
                    Path::new(DISPLAY_FILES),
                )
                .await
                .map(Backend::Bubblewrap)
            }
            _ => Err(unavailable(
                "This system has no sandbox Goblins supports",
                "Run Goblins on Linux, macOS or in WSL",
            )),
        };
        let product_refusal = match &backend {
            Ok(Backend::Bubblewrap(program)) => product_check(program).await,
            _ => None,
        };
        Arc::new(Self {
            backend,
            owner_home,
            session_bus,
            display,
            look,
            memory_scope: systemd_run.filter(|program| only_root_can_replace(program)),
            product_refusal,
            user_id: unsafe { libc::geteuid() },
        })
    }

    pub fn status(&self) -> &SandboxStatus {
        match &self.backend {
            Ok(_) => &SandboxStatus::Ready,
            Err(status) => status,
        }
    }

    pub(super) fn owner_home(&self) -> &Path {
        &self.owner_home
    }

    fn bubblewrap(&self) -> Result<PathBuf> {
        match self.program()? {
            Backend::Bubblewrap(program) => Ok(program.clone()),
            Backend::Seatbelt => Err(HarnessError::Invalid(
                "this operation requires the Linux Bubblewrap sandbox".into(),
            )),
        }
    }

    pub(super) fn program(&self) -> Result<&Backend> {
        let backend = self.backend.as_ref().map_err(|status| {
            HarnessError::Invalid(match status {
                SandboxStatus::Unavailable { reason, step } => format!("{reason}. {step}"),
                SandboxStatus::Ready => "the sandbox has no launcher".into(),
            })
        })?;
        match backend {
            Backend::Seatbelt => {
                seatbelt::trusted_program(Path::new(seatbelt::PROGRAM))?;
            }
            Backend::Bubblewrap(_) => {
                let seen = (self.look)();
                if let Err(SandboxStatus::Unavailable { reason, step }) = exposure(
                    self.session_bus.as_deref(),
                    self.display.as_deref(),
                    seen.sockets.as_deref(),
                    &seen.listeners,
                    Path::new(DISPLAY_FILES),
                ) {
                    return Err(HarnessError::Invalid(format!("{reason}. {step}")));
                }
            }
        }
        Ok(backend)
    }

    pub(crate) fn refusal(&self) -> Option<String> {
        match self.status() {
            SandboxStatus::Unavailable { reason, step } => Some(format!("{reason}. {step}")),
            SandboxStatus::Ready => None,
        }
    }
}

fn unavailable(reason: &str, step: &str) -> SandboxStatus {
    SandboxStatus::Unavailable {
        reason: reason.into(),
        step: step.into(),
    }
}

fn bus_is_reachable(address: Option<&str>, sockets: &str) -> bool {
    address.is_some_and(|address| {
        address
            .split(';')
            .any(|one| !one.trim().is_empty() && !one.starts_with("unix:path="))
    }) || sockets
        .lines()
        .filter_map(|line| line.split_whitespace().nth(7))
        .any(|name| name.starts_with('@') && name.contains("dbus"))
}

const X_DISPLAY_PORTS: std::ops::RangeInclusive<u16> = 6000..=6063;
const LISTENING: &str = "0A";
const ACCEPTS_CONNECTIONS: u32 = 0x10000;

fn has_display_files(files: &Path, number: u16) -> bool {
    files.join(format!(".X{number}-lock")).exists()
        || files.join(".X11-unix").join(format!("X{number}")).exists()
}

fn display_is_reachable(
    display: Option<&str>,
    sockets: &str,
    listeners: &str,
    files: &Path,
) -> bool {
    display.is_some_and(|display| {
        display
            .rsplit_once(':')
            .is_some_and(|(host, _)| !host.is_empty() && host != "unix")
    }) || sockets.lines().any(|line| {
        let fields = line.split_whitespace().collect::<Vec<_>>();
        let is_listening = fields
            .get(3)
            .and_then(|flags| u32::from_str_radix(flags, 16).ok())
            .is_some_and(|flags| flags & ACCEPTS_CONNECTIONS != 0);
        is_listening
            && fields
                .get(7)
                .is_some_and(|name| name.starts_with("@/tmp/.X11-unix/"))
    }) || listeners.lines().any(|line| {
        let mut fields = line.split_whitespace().skip(1);
        let port = fields
            .next()
            .and_then(|local| local.rsplit_once(':'))
            .and_then(|(_, port)| u16::from_str_radix(port, 16).ok());
        fields.nth(1) == Some(LISTENING)
            && port.is_some_and(|port| {
                X_DISPLAY_PORTS.contains(&port)
                    && has_display_files(files, port - X_DISPLAY_PORTS.start())
            })
    })
}

pub(crate) fn only_root_can_replace(program: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    program.ancestors().all(|path| {
        std::fs::metadata(path).is_ok_and(|found| found.uid() == 0 && found.mode() & 0o022 == 0)
    })
}

fn exposure(
    session_bus: Option<&str>,
    display: Option<&str>,
    sockets: Option<&str>,
    listeners: &str,
    files: &Path,
) -> std::result::Result<(), SandboxStatus> {
    let Some(sockets) = sockets else {
        return Err(unavailable(
            "The engine could not read /proc/net/unix to look for a session bus a sandboxed agent could reach",
            "Run Goblins where /proc is mounted, then restart it",
        ));
    };
    if bus_is_reachable(session_bus, sockets) {
        return Err(unavailable(
            "The session bus listens where a sandboxed agent could reach it, which would open the system keyring to agents",
            "Run the session bus on a socket file, as a systemd user session does, then restart Goblins",
        ));
    }
    if display_is_reachable(display, sockets, listeners, files) {
        return Err(unavailable(
            "An X display listens on an abstract socket or a TCP port, where a sandboxed agent could reach it and see or drive your screen",
            "Agents start on a desktop like this one once each sandbox has a network of its own, which Goblins is building; until then they start only where no display listens there, such as WSL on Windows or a machine without a desktop session",
        ));
    }
    Ok(())
}

async fn check(
    bwrap: &Path,
    session_bus: Option<&str>,
    display: Option<&str>,
    sockets: Option<&str>,
    listeners: &str,
    files: &Path,
) -> std::result::Result<PathBuf, SandboxStatus> {
    exposure(session_bus, display, sockets, listeners, files)?;
    let Ok(program) = executable_path(bwrap, Path::new("/")) else {
        return Err(unavailable(
            "Bubblewrap is not installed, so no agent can run in its sandbox",
            INSTALL_STEP,
        ));
    };
    let mut arguments = base_arguments(SandboxNetwork::Shared, true);
    arguments.extend(["--".into(), "/bin/true".into()]);
    let run = crate::agents::async_agent_process(&program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    Err(match tokio::time::timeout(START_CHECK_TIMEOUT, run).await {
        Ok(Ok(output)) if output.status.success() => match program.canonicalize() {
            Ok(installed) if only_root_can_replace(&installed) => return Ok(installed),
            _ => unavailable(
                &format!(
                    "Bubblewrap at {} can be replaced by your account, so a sandbox it starts would prove nothing",
                    program.display()
                ),
                "Install Bubblewrap from your system packages so only root can change it, then restart Goblins",
            ),
        },
        Ok(Ok(output)) => unavailable(
            &format!(
                "Bubblewrap could not start a sandbox: {}",
                said(&output.stderr)
            ),
            NAMESPACES_STEP,
        ),
        Ok(Err(error)) => unavailable(
            &format!("Bubblewrap could not be started: {error}"),
            INSTALL_STEP,
        ),
        Err(_) => unavailable(
            "Bubblewrap did not finish starting a sandbox in time",
            NAMESPACES_STEP,
        ),
    })
}

fn said(printed: &[u8]) -> String {
    let text = String::from_utf8_lossy(printed);
    let last = text.lines().rev().find(|line| !line.trim().is_empty());
    match last {
        Some(line) => line
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_SAID)
            .collect(),
        None => "it exited without saying why".into(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SandboxedCommand {
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub is_contained: bool,
    pub is_terminal: bool,
    pub options_end: usize,
    pub environment: BTreeMap<String, String>,
}

impl SandboxedCommand {
    fn uncontained(
        executable: &Path,
        args: Vec<String>,
        environment: &BTreeMap<String, String>,
    ) -> Self {
        Self {
            executable: executable.to_owned(),
            args,
            is_contained: false,
            is_terminal: false,
            options_end: 0,
            environment: environment.clone(),
        }
    }

    fn contained(
        executable: PathBuf,
        mut options: Vec<String>,
        program: Vec<String>,
        is_terminal: bool,
    ) -> Self {
        let options_end = options.len();
        options.push("--".into());
        if is_terminal {
            options.extend(TERMINAL_PROGRAM.map(str::to_owned));
        }
        options.extend(program);
        Self {
            executable,
            args: options,
            is_contained: true,
            is_terminal,
            options_end,
            environment: BTreeMap::new(),
        }
    }
}

pub(super) const SANDBOX_OWNED_VARIABLES: [&str; 4] = ["HOME", "PATH", "TMPDIR", "BROWSER"];

fn environment_arguments<'a>(args: &mut Vec<String>, names: impl IntoIterator<Item = &'a str>) {
    args.push("--clearenv".into());
    for name in names {
        let is_set_by_the_sandbox =
            OWNER_VARIABLES.contains(&name) || SANDBOX_OWNED_VARIABLES.contains(&name);
        if let (false, Ok(value)) = (is_set_by_the_sandbox, std::env::var(name)) {
            args.extend(["--setenv".into(), name.into(), value]);
        }
    }
}

fn inner_environment<'a>(
    args: &mut Vec<String>,
    variables: impl IntoIterator<Item = (&'a String, &'a String)>,
) -> Result<()> {
    for (name, value) in variables {
        if crate::child_process::steers_the_loader(name) || name == "PATH" {
            return Err(HarnessError::Invalid(format!(
                "{name} cannot be set for a sandboxed program, because it changes what the loader or the shell runs"
            )));
        }
        args.extend(["--setenv".into(), name.clone(), value.clone()]);
    }
    Ok(())
}

pub(crate) struct AgentRun<'a> {
    pub is_terminal: bool,
    pub agent: &'a str,
    pub account: &'a str,
    pub version: &'a Path,
    pub program: &'a Path,
    pub arguments: &'a [String],
    pub environment: &'a BTreeMap<String, String>,
}

fn tool_arguments(args: &mut Vec<String>, tools: &ToolMounts, path_front: &[&str]) {
    for folder in &tools.folders {
        bind(args, folder, folder, false);
    }
    for hidden in &tools.hidden {
        bind(args, Path::new("/dev/null"), hidden, false);
    }
    for (name, value) in &tools.variables {
        args.extend([
            "--setenv".into(),
            name.clone(),
            value.to_string_lossy().into_owned(),
        ]);
    }
    let engine_path = std::env::var("PATH").unwrap_or_default();
    let path = path_front
        .iter()
        .map(|front| front.to_string())
        .chain(
            tools
                .bins
                .iter()
                .map(|bin| bin.to_string_lossy().into_owned()),
        )
        .chain(std::iter::once(engine_path))
        .collect::<Vec<_>>()
        .join(":");
    args.extend(["--setenv".into(), "PATH".into(), path]);
}

fn bind_file(args: &mut Vec<String>, file: &Path, tools: &ToolMounts) {
    let is_visible = ["/usr", "/bin"]
        .iter()
        .any(|system| file.starts_with(system))
        || tools.folders.iter().any(|folder| file.starts_with(folder));
    if !is_visible {
        bind(args, file, file, false);
    }
}

fn git_arguments(args: &mut Vec<String>, cwd: &Path) -> Result<()> {
    let git = cwd.join(".git");
    match std::fs::symlink_metadata(&git) {
        Ok(found) if found.is_symlink() => Err(HarnessError::Invalid(
            "a project whose .git is a link cannot run in the sandbox".into(),
        )),
        Ok(_) => {
            bind(args, &git, &git, false);
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

async fn project_records(
    projects: &crate::projects::ProjectService,
    state: &Path,
    cwd: &Path,
) -> Result<Vec<PathBuf>> {
    admit_project(state, cwd)?;
    if !cwd.starts_with(state.join("worktrees")) {
        return Ok(Vec::new());
    }
    let repo = projects.repo(cwd).await?;
    if !repo.is_managed_worktree() {
        return Err(HarnessError::Invalid(
            "a project inside the engine's worktrees folder must be one of its managed worktrees"
                .into(),
        ));
    }
    let inspected = tokio::task::spawn_blocking(move || crate::workspace::inspect(&repo))
        .await
        .map_err(|error| HarnessError::Other(error.into()))??;
    Ok(vec![inspected.common_dir])
}

impl Sandbox {
    pub(crate) async fn gate_launch(
        &self,
        projects: &crate::projects::ProjectService,
        state: &Path,
        project_id: &str,
        workspace: GateWorkspace<'_>,
        argv: &[String],
        tools: &ToolMounts,
    ) -> Result<Vec<String>> {
        let GateWorkspace {
            cwd,
            product_mounts,
        } = workspace;
        let program = self.bubblewrap()?;
        let state = state.canonicalize()?;
        let readable = project_records(projects, &state, cwd).await?;
        let home = state.join("gates").join(project_id).join("home");
        crate::controller::private_dir(&home)?;
        for path in readable.iter().chain(std::iter::once(&home)) {
            admit_mount(&state, path, None)?;
        }
        let mut args = vec![program.to_string_lossy().into_owned()];
        args.extend(base_arguments(SandboxNetwork::Shared, true));
        environment_arguments(
            &mut args,
            crate::child_process::BASE_ENVIRONMENT
                .into_iter()
                .filter(|name| !name.to_ascii_uppercase().contains("PROXY")),
        );
        bind(&mut args, cwd, cwd, true);
        for (source, target) in product_mounts {
            bind(&mut args, source, target, true);
        }
        git_arguments(&mut args, cwd)?;
        for path in &readable {
            bind(&mut args, path, path, false);
        }
        bind(&mut args, &home, &home, true);
        home_arguments(&mut args, &home);
        tool_arguments(&mut args, tools, &[]);
        args.extend([
            "--chdir".into(),
            cwd.to_string_lossy().into_owned(),
            "--".into(),
        ]);
        args.extend(argv.iter().cloned());
        Ok(args)
    }

    pub(crate) fn caps_product_memory(&self) -> bool {
        self.memory_scope.is_some()
    }

    pub(crate) fn product_launch(
        &self,
        snapshot: &Path,
        command: Vec<String>,
    ) -> Result<SandboxedCommand> {
        let executable = self.bubblewrap()?;
        if let Some(reason) = &self.product_refusal {
            return Err(HarnessError::Invalid(reason.clone()));
        }
        if self.user_id == 0 && self.memory_scope.is_none() {
            return Err(HarnessError::Invalid(
                "product code does not run as root without a systemd user scope, because the process limit does not bind root".into(),
            ));
        }
        let mut launch = SandboxedCommand::contained(
            executable,
            product_arguments(snapshot),
            product_program(command),
            false,
        );
        if let Some(systemd_run) = &self.memory_scope {
            let scope = [
                "--user".to_owned(),
                "--scope".to_owned(),
                "--quiet".to_owned(),
                "--collect".to_owned(),
                "--description=Goblins product run".to_owned(),
                "--expand-environment=no".to_owned(),
                format!("--property=MemoryMax={PRODUCT_MEMORY_BYTES}"),
                "--property=MemorySwapMax=0".to_owned(),
                "--property=OOMPolicy=continue".to_owned(),
                format!("--property=TasksMax={PRODUCT_PROCESSES}"),
                "--".to_owned(),
                launch.executable.to_string_lossy().into_owned(),
            ];
            launch.options_end += scope.len();
            launch.args.splice(0..0, scope);
            launch.executable = systemd_run.clone();
        }
        Ok(launch)
    }

    pub(crate) fn agent_launch(
        &self,
        agents: &Path,
        opener: &Path,
        tools: &ToolMounts,
        run: AgentRun,
    ) -> Result<SandboxedCommand> {
        let AgentRun {
            is_terminal,
            agent,
            account,
            version,
            program,
            arguments,
            environment,
        } = run;
        let home = agent_home(agents, agent, account);
        let links = agent_links(agents, agent, account);
        for folder in [&home, &links] {
            crate::controller::private_dir(folder)?;
        }
        let executable = self.bubblewrap()?;
        let mut args = base_arguments(SandboxNetwork::Shared, !is_terminal);
        environment_arguments(&mut args, crate::child_process::BASE_ENVIRONMENT);
        inner_environment(&mut args, environment)?;
        bind(&mut args, version, version, false);
        bind(&mut args, &home, &home, true);
        bind_file(&mut args, opener, tools);
        args.extend([
            "--bind".into(),
            links.to_string_lossy().into_owned(),
            LINK_OUTBOX.into(),
            "--symlink".into(),
            opener.to_string_lossy().into_owned(),
            OPENER.into(),
            "--setenv".into(),
            "BROWSER".into(),
            OPENER.into(),
        ]);
        home_arguments(&mut args, &home);
        tool_arguments(&mut args, tools, &[SHIMS]);
        args.extend(["--chdir".into(), home.to_string_lossy().into_owned()]);
        let program = std::iter::once(program.to_string_lossy().into_owned())
            .chain(arguments.iter().cloned())
            .collect();
        Ok(SandboxedCommand::contained(
            executable,
            args,
            program,
            is_terminal,
        ))
    }

    pub(crate) fn screen_launch(
        &self,
        sockets: &Path,
        connector: &[String],
        display: u16,
        width: u16,
        height: u16,
    ) -> Result<Vec<String>> {
        let program = self.bubblewrap()?;
        let (first, rest) = connector
            .split_first()
            .ok_or_else(|| HarnessError::Invalid("a screen needs its connector".into()))?;
        let mut args = vec![program.to_string_lossy().into_owned()];
        args.extend(base_arguments(SandboxNetwork::Disabled, true));
        args.push("--clearenv".into());
        for (name, value) in [
            ("PATH", "/usr/bin:/bin"),
            ("HOME", "/tmp"),
            ("TMPDIR", "/tmp"),
        ] {
            args.extend(["--setenv".into(), name.into(), value.into()]);
        }
        bind(
            &mut args,
            sockets,
            Path::new(crate::screens::SCREEN_SOCKETS),
            true,
        );
        bind_file(&mut args, Path::new(first), &ToolMounts::default());
        args.extend(["--chdir".into(), "/tmp".into(), "--".into(), first.clone()]);
        args.extend(rest.iter().cloned());
        args.extend([
            "--display".into(),
            display.to_string(),
            "--width".into(),
            width.to_string(),
            "--height".into(),
            height.to_string(),
        ]);
        Ok(args)
    }

    pub(crate) fn install_launch(
        &self,
        staging: &Path,
        npm: &Path,
        arguments: Vec<String>,
        tools: &ToolMounts,
    ) -> Result<SandboxedCommand> {
        let executable = self.bubblewrap()?;
        let mut args = base_arguments(SandboxNetwork::Shared, true);
        environment_arguments(&mut args, crate::child_process::BASE_ENVIRONMENT);
        bind(&mut args, staging, staging, true);
        bind_file(&mut args, npm, tools);
        args.extend(["--dir".into(), INSTALL_HOME.into()]);
        home_arguments(&mut args, Path::new(INSTALL_HOME));
        tool_arguments(&mut args, tools, &[]);
        args.extend(["--chdir".into(), staging.to_string_lossy().into_owned()]);
        let program = std::iter::once(npm.to_string_lossy().into_owned())
            .chain(arguments)
            .collect();
        Ok(SandboxedCommand::contained(
            executable, args, program, false,
        ))
    }
}

fn home_arguments(args: &mut Vec<String>, home: &Path) {
    args.extend([
        "--setenv".into(),
        "HOME".into(),
        home.to_string_lossy().into_owned(),
        "--setenv".into(),
        "TMPDIR".into(),
        "/tmp".into(),
    ]);
    for name in OWNER_VARIABLES {
        args.extend(["--unsetenv".into(), name.into()]);
    }
}

pub(super) fn validate(policy: &SandboxPolicy, cwd: &Path) -> Result<()> {
    if let Some(folders) = &policy.product {
        let is_plain_folder = |folder: &String| {
            let path = Path::new(folder);
            path.components().count() > 0
                && path.components().all(|component| {
                    matches!(component, std::path::Component::Normal(name) if name != ".git")
                })
        };
        if policy.mode != SandboxMode::ProjectReadonly
            || folders.len() > MAX_PRODUCT_FOLDERS
            || !folders.iter().all(is_plain_folder)
        {
            return Err(HarnessError::Invalid(format!(
                "a product-only sandbox is read-only and names at most {MAX_PRODUCT_FOLDERS} plain folders inside its worktree"
            )));
        }
    }
    if policy.mode == SandboxMode::FullAccess {
        return Ok(());
    }
    validate_path(cwd)
}

fn validate_path(path: &Path) -> Result<()> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if !path.is_absolute()
        || path.to_str().is_none()
        || path.components().count() < 3
        || home.is_some_and(|home| home.starts_with(path))
    {
        return Err(HarnessError::Invalid("sandbox mounts must name a specific project, runtime, or credential path; root and whole-home mounts are forbidden".into()));
    }
    Ok(())
}

pub(super) fn admit_project(state: &Path, cwd: &Path) -> Result<()> {
    let is_worktree = cwd
        .strip_prefix(state.join("worktrees"))
        .is_ok_and(|inside| inside.components().count() >= 2);
    if state.starts_with(cwd) || (cwd.starts_with(state) && !is_worktree) {
        return Err(HarnessError::Invalid(
            "a sandboxed project cannot be inside or around the Goblins state folder, apart from the engine's own worktrees".into(),
        ));
    }
    validate_path(cwd)
}

fn admit_mount(state: &Path, path: &Path, agent: Option<&std::ffi::OsStr>) -> Result<()> {
    let is_engine_record = path.strip_prefix(state).is_ok_and(|inside| {
        let mut parts = inside.components();
        let first = parts.next().map(|part| part.as_os_str());
        let second = parts.next().map(|part| part.as_os_str());
        second.is_some()
            && first.is_some_and(|first| {
                ENGINE_FOLDERS.iter().any(|folder| first == *folder)
                    && (first != "agents" || second == agent)
            })
    });
    if state.starts_with(path) || (path.starts_with(state) && !is_engine_record) {
        return Err(HarnessError::Invalid(
            "the Goblins state folder is never mounted into a sandbox, apart from the engine's own records for the agent".into(),
        ));
    }
    validate_path(path)
}

pub(super) struct LaunchedProgram<'a> {
    pub executable: &'a Path,
    pub account: &'a str,
    pub installed_folder: Option<&'a Path>,
}

pub(super) async fn contain(
    sandbox: &Sandbox,
    projects: &crate::projects::ProjectService,
    state: &Path,
    cwd: &Path,
    launched: LaunchedProgram<'_>,
    options: &HarnessOptions,
    tools: ToolMounts,
) -> Result<Containment> {
    let LaunchedProgram {
        executable,
        account,
        installed_folder,
    } = launched;
    if options.sandbox.mode == SandboxMode::FullAccess {
        return Ok(Containment::Uncontained);
    }
    let backend = sandbox.program()?;
    let state = state.canonicalize()?;
    let mut readable = if options.sandbox.product.is_some() {
        admit_project(&state, cwd)?;
        Vec::new()
    } else {
        project_records(projects, &state, cwd).await?
    };
    let mut home = None;
    let mut launching = None;
    let agents = state.join("agents");
    if let Ok(inside) = executable.strip_prefix(&agents) {
        let (Some(agent), Some(folder)) = (inside.components().next(), installed_folder) else {
            return Err(HarnessError::Invalid(
                "a program in the agents folder runs only from an installed version of its agent"
                    .into(),
            ));
        };
        readable.push(folder.to_owned());
        let agent_home = agent_home(&agents, agent, account);
        crate::controller::private_dir(&agent_home)?;
        home = Some(agent_home);
        launching = Some(agent.as_os_str());
    }
    let descriptor = options.mcp_bridge.as_ref().and_then(|bridge| {
        bridge
            .args
            .windows(2)
            .find(|pair| pair[0] == "--bridge")
            .map(|pair| PathBuf::from(&pair[1]))
    });
    if let Some(descriptor) = descriptor {
        let folder = descriptor
            .parent()
            .map(Path::canonicalize)
            .transpose()?
            .filter(|folder| {
                folder.parent() == Some(state.join("bridges").as_path())
                    && descriptor.file_name() == Some("bridge.json".as_ref())
            })
            .ok_or_else(|| {
                HarnessError::Invalid(
                    "the MCP bridge descriptor is not one the engine wrote".into(),
                )
            })?;
        readable.push(folder);
    }
    for path in readable.iter().chain(&home) {
        admit_mount(&state, path, launching)?;
    }
    let screen = if crate::screens::display_is_held(crate::screens::GOBLIN_DISPLAY) {
        crate::screens::screen_sockets(&state, &cwd.canonicalize()?)?
    } else {
        None
    };
    let Backend::Bubblewrap(program) = backend else {
        if screen.is_some() || options.sandbox.product.is_some() {
            return Err(HarnessError::Invalid(
                "screen and product mounts require the Linux sandbox".into(),
            ));
        }
        return Ok(Containment::Seatbelt {
            readable,
            home,
            tools,
        });
    };
    Ok(Containment::Bubblewrap {
        program: program.clone(),
        readable,
        home,
        tools,
        screen,
    })
}

pub(crate) fn agent_home(agents: &Path, agent: impl AsRef<Path>, account: &str) -> PathBuf {
    agents.join(agent).join("home").join(account)
}

pub(crate) fn agent_links(agents: &Path, agent: &str, account: &str) -> PathBuf {
    agents.join(agent).join("links").join(account)
}

pub(super) fn prepare(
    d: &LaunchDescriptor,
    provider_args: Vec<String>,
    readonly_generated: &[PathBuf],
) -> Result<SandboxedCommand> {
    let policy = &d.options.sandbox;
    if !matches!(d.containment, Containment::Uncontained)
        && policy.network == SandboxNetwork::Disabled
        && d.options.mcp_bridge.is_some()
    {
        return Err(HarnessError::Invalid("the local MCP bridge needs shared networking; a separate network proxy is required for a network-isolated provider".into()));
    }
    let writable_sessions = if d.kind == HarnessKind::Pi {
        Some(d.pi_session_file.parent().ok_or_else(|| {
            HarnessError::Invalid("Pi session needs a dedicated directory".into())
        })?)
    } else {
        None
    };
    let (executable, readable, agent_home, tools, screen) = match &d.containment {
        Containment::Seatbelt {
            readable,
            home,
            tools,
        } => {
            return seatbelt::prepare(
                d,
                provider_args,
                readonly_generated,
                readable,
                home.as_deref(),
                tools,
                writable_sessions,
            );
        }
        Containment::Uncontained => {
            return Ok(SandboxedCommand::uncontained(
                &d.executable,
                provider_args,
                &d.environment.set,
            ));
        }
        Containment::Bubblewrap {
            program,
            readable,
            home,
            tools,
            screen,
        } => (program.clone(), readable, home, tools, screen),
    };
    let mut args = base_arguments(policy.network, !d.interactive);
    match d.environment.mode {
        EnvironmentMode::InheritCore => {
            environment_arguments(&mut args, crate::child_process::BASE_ENVIRONMENT)
        }
        EnvironmentMode::Allowlist => {
            environment_arguments(&mut args, d.environment.inherit.iter().map(String::as_str))
        }
    }
    inner_environment(&mut args, &d.environment.set)?;
    for name in &d.environment.unset {
        args.extend(["--unsetenv".into(), name.clone()]);
    }
    let home = match agent_home {
        Some(home) => {
            bind(&mut args, home, home, true);
            home.clone()
        }
        None => {
            let home = d
                .environment
                .set
                .get("HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
                .unwrap_or_else(|| PathBuf::from("/home/goblins"));
            if !home.is_absolute() || home.components().count() < 3 {
                return Err(HarnessError::Invalid(
                    "sandbox HOME must be a specific absolute directory".into(),
                ));
            }
            args.extend(["--dir".into(), home.to_string_lossy().into_owned()]);
            home
        }
    };
    home_arguments(&mut args, &home);
    project_arguments(&mut args, &d.cwd, policy)?;
    tool_arguments(&mut args, tools, &[]);
    for file in &d.attachments {
        bind(&mut args, &file.source, &d.attached_path(file), false);
    }
    if let Some(sockets) = screen {
        screen_arguments(&mut args, sockets, crate::screens::GOBLIN_DISPLAY);
    }
    // Binary/config files are individual mounts; never bind the descriptor's
    // parent or the controller state just to make a program accessible.
    for file in std::iter::once(&d.executable)
        .chain(readonly_generated)
        .chain(d.options.mcp_bridge.iter().map(|m| &m.command))
    {
        bind_file(&mut args, file, tools);
    }
    if let Some(config) = &d.options.claude_mcp_config {
        bind(&mut args, config, config, false);
    }
    for path in readable {
        bind(&mut args, path, path, false);
    }
    if let Some(sessions) = writable_sessions {
        bind(&mut args, sessions, sessions, true);
    }
    args.extend(["--chdir".into(), d.cwd.to_string_lossy().into_owned()]);
    let program = std::iter::once(d.executable.to_string_lossy().into_owned())
        .chain(provider_args)
        .collect();
    Ok(SandboxedCommand::contained(
        executable,
        args,
        program,
        d.interactive,
    ))
}

fn project_arguments(args: &mut Vec<String>, cwd: &Path, policy: &SandboxPolicy) -> Result<()> {
    if policy.product.is_none() {
        bind(args, cwd, cwd, policy.mode == SandboxMode::ProjectWrite);
        return git_arguments(args, cwd);
    }
    args.extend(["--dir".into(), cwd.to_string_lossy().into_owned()]);
    Ok(())
}

fn product_arguments(snapshot: &Path) -> Vec<String> {
    let mut args = sized_arguments(SandboxNetwork::Disabled, true, Some(PRODUCT_TMP_BYTES));
    args.extend([
        "--disable-userns".into(),
        "--size".into(),
        PRODUCT_TMP_BYTES.to_string(),
        "--tmpfs".into(),
        "/dev/shm".into(),
    ]);
    args.push("--clearenv".into());
    args.extend(["--dir".into(), INSTALL_HOME.into()]);
    home_arguments(&mut args, Path::new(INSTALL_HOME));
    args.extend(["--setenv".into(), "PATH".into(), "/usr/bin:/bin".into()]);
    bind(&mut args, snapshot, Path::new("/product"), false);
    args.extend(
        [
            "--chdir",
            "/product",
            "--remount-ro",
            "/dev",
            "--remount-ro",
            "/",
        ]
        .map(str::to_owned),
    );
    args
}

fn product_program(command: Vec<String>) -> Vec<String> {
    let mut program = vec![
        "/usr/bin/prlimit".to_owned(),
        format!("--nproc={PRODUCT_PROCESSES}"),
        format!("--as={PRODUCT_ADDRESS_SPACE_BYTES}"),
        format!("--fsize={PRODUCT_FILE_BYTES}"),
        format!("--nofile={PRODUCT_OPEN_FILES}"),
        "--".to_owned(),
        "/bin/sh".to_owned(),
        "-c".to_owned(),
        format!("echo {PRODUCT_STARTED} >&2; exec \"$@\""),
        "goblins-product".to_owned(),
    ];
    program.extend(command);
    program
}

async fn product_check(bwrap: &Path) -> Option<String> {
    let mut arguments = product_arguments(Path::new("/usr"));
    arguments.push("--".into());
    arguments.extend(product_program(vec!["/bin/true".into()]));
    let run = crate::agents::async_agent_process(bwrap)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    let failure = match tokio::time::timeout(START_CHECK_TIMEOUT, run).await {
        Ok(Ok(output)) if output.status.success() => return None,
        Ok(Ok(output)) => said(&output.stderr),
        Ok(Err(error)) => error.to_string(),
        Err(_) => "it did not finish in time".into(),
    };
    Some(format!(
        "Product tests cannot run on this machine, because the product sandbox did not start: {failure}. Install Bubblewrap 0.8 or newer that is not setuid, then restart Goblins"
    ))
}

pub(crate) async fn run_product_command(
    launch: SandboxedCommand,
    limit: usize,
    timeout: Duration,
) -> anyhow::Result<crate::projects::CommandOutput> {
    let mut process = crate::agents::async_agent_process(&launch.executable);
    process.args(launch.args);
    let mut ran = crate::projects::run_read(&mut process, limit, timeout).await?;
    let marker = format!("{PRODUCT_STARTED}\n");
    let Some(at) = ran
        .stderr
        .windows(marker.len())
        .position(|window| window == marker.as_bytes())
    else {
        anyhow::bail!(
            "the product sandbox did not start, so the product did not run: {}",
            said(&ran.stderr)
        );
    };
    ran.stderr.drain(..at + marker.len());
    Ok(ran)
}

fn base_arguments(network: SandboxNetwork, is_own_session: bool) -> Vec<String> {
    sized_arguments(network, is_own_session, None)
}

pub(crate) fn namespace_arguments(is_own_session: bool) -> Vec<String> {
    sized_namespace(is_own_session, None)
}

fn sized_namespace(is_own_session: bool, tmpfs_bytes: Option<u64>) -> Vec<String> {
    let mut args = [
        "--die-with-parent",
        "--unshare-user",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-uts",
        "--cap-drop",
        "ALL",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
    ]
    .map(str::to_owned)
    .to_vec();
    for target in ["/tmp", "/run"] {
        if let Some(bytes) = tmpfs_bytes {
            args.extend(["--size".into(), bytes.to_string()]);
        }
        args.extend(["--tmpfs".into(), target.into()]);
    }
    if is_own_session {
        args.push("--new-session".into());
    }
    args
}

fn sized_arguments(
    network: SandboxNetwork,
    is_own_session: bool,
    tmpfs_bytes: Option<u64>,
) -> Vec<String> {
    let mut args = sized_namespace(is_own_session, tmpfs_bytes);
    if network == SandboxNetwork::Disabled {
        args.push("--unshare-net".into());
    }
    for path in [
        "/usr",
        "/bin",
        "/sbin",
        "/lib",
        "/lib64",
        "/etc/ld.so.cache",
        "/etc/ssl/certs",
        "/etc/pki",
        "/etc/resolv.conf",
        "/etc/hosts",
        "/etc/nsswitch.conf",
        "/etc/passwd",
        "/etc/group",
        "/etc/localtime",
        "/etc/alternatives",
    ] {
        if Path::new(path).exists() {
            bind(&mut args, Path::new(path), Path::new(path), false);
        }
    }
    args
}

fn screen_arguments(args: &mut Vec<String>, sockets: &Path, display: u16) {
    bind(
        args,
        sockets,
        Path::new(crate::screens::SCREEN_SOCKETS),
        false,
    );
    args.extend([
        "--setenv".into(),
        "DISPLAY".into(),
        crate::screens::display_variable(display),
    ]);
}

pub(crate) fn bind(args: &mut Vec<String>, source: &Path, target: &Path, writable: bool) {
    args.extend([
        if writable { "--bind" } else { "--ro-bind" }.into(),
        source.to_string_lossy().into_owned(),
        target.to_string_lossy().into_owned(),
    ]);
}

pub(crate) fn upgrade_stored_sandboxes(
    tx: &rusqlite::Transaction,
    table: &str,
) -> std::result::Result<(), StateError> {
    let rows: Vec<(i64, String)> = tx
        .prepare(&format!("SELECT rowid,stored FROM {table}"))?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    for (row, stored) in rows {
        let mut value: Value = serde_json::from_str(&stored)?;
        upgrade_sandboxes(&mut value);
        tx.execute(
            &format!("UPDATE {table} SET stored=?2 WHERE rowid=?1"),
            rusqlite::params![row, serde_json::to_string(&value)?],
        )?;
    }
    Ok(())
}

fn upgrade_sandboxes(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            if let Some(Value::Object(sandbox)) = fields.get_mut("sandbox") {
                sandbox.remove("runtime_readonly_paths");
                sandbox.remove("credential_mounts");
                if sandbox.get("mode").and_then(Value::as_str) == Some("disabled") {
                    sandbox.insert("mode".into(), "project_write".into());
                }
            }
            fields.values_mut().for_each(upgrade_sandboxes);
        }
        Value::Array(items) => items.iter_mut().for_each(upgrade_sandboxes),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SANDBOX_HANG_LIMIT: Duration = Duration::from_secs(300);

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn the_start_check_passes_where_the_profile_runs() {
        for session_bus in [None, Some("unix:path=/run/user/1000/bus")] {
            let found = check(
                Path::new("bwrap"),
                session_bus,
                Some(":0"),
                Some(""),
                "",
                Path::new(NO_DISPLAY_FILES),
            )
            .await;

            assert!(found.is_ok(), "{session_bus:?}: {found:?}");
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_failed_start_check_names_one_reason_and_one_step() {
        let folder = tempfile::tempdir().unwrap();
        let refusing = folder.path().join("bwrap");
        crate::support::write_executable(
            &refusing,
            "#!/bin/sh\necho 'bwrap: setting up uid map: Permission denied' >&2\nexit 1\n",
            "700",
        );
        let replaceable = folder.path().join("own-bwrap");
        crate::support::write_executable(&replaceable, "#!/bin/sh\nexit 0\n", "700");
        let missing = folder.path().join("absent");
        let abstract_bus = "Num RefCount Protocol Flags Type St Inode Path\n\
            0000000000000000: 00000002 00000000 00010000 0001 01 4242 @/tmp/dbus-AveryBus\n";
        for (program, session_bus, sockets, reason, step) in [
            (
                missing.as_path(),
                None,
                Some(""),
                "not installed",
                "apt install bubblewrap",
            ),
            (
                refusing.as_path(),
                None,
                Some(""),
                "uid map: Permission denied",
                "user namespaces",
            ),
            (
                replaceable.as_path(),
                None,
                Some(""),
                "can be replaced by your account",
                "only root can change it",
            ),
            (
                Path::new("bwrap"),
                Some("unix:abstract=/tmp/dbus-Avery"),
                Some(""),
                "session bus",
                "socket file",
            ),
            (
                Path::new("bwrap"),
                Some("unix:path=/run/user/1000/bus;tcp:host=localhost,port=4000"),
                Some(""),
                "session bus",
                "socket file",
            ),
            (
                Path::new("bwrap"),
                None,
                Some(abstract_bus),
                "session bus",
                "socket file",
            ),
            (Path::new("bwrap"), None, None, "/proc/net/unix", "/proc"),
        ] {
            let found = check(
                program,
                session_bus,
                None,
                sockets,
                "",
                Path::new(NO_DISPLAY_FILES),
            )
            .await;

            let Err(SandboxStatus::Unavailable {
                reason: said,
                step: next,
            }) = found
            else {
                panic!("{program:?} {session_bus:?} passed the start check");
            };
            assert!(said.contains(reason), "{said}");
            assert!(next.contains(step), "{next}");
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn test_sandboxed_goblin_cannot_reach_an_abstract_display() {
        let files = tempfile::tempdir().unwrap();
        let mut arguments = base_arguments(SandboxNetwork::Disabled, true);
        arguments.push("--bind".into());
        arguments.push(files.path().to_string_lossy().into_owned());
        arguments.push("/tmp".into());
        arguments.extend([
            "--".into(),
            "/bin/sh".into(),
            "-c".into(),
            "mkfifo /tmp/ready && { Xvfb :7 -listen tcp -displayfd 3 3>/tmp/ready >/dev/null 2>&1 & read -r shown < /tmp/ready; } && cat /proc/net/unix && echo TCP && cat /proc/net/tcp /proc/net/tcp6".into(),
        ]);
        let listed = tokio::time::timeout(
            SANDBOX_HANG_LIMIT,
            crate::agents::async_agent_process("bwrap")
                .args(arguments)
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .unwrap()
        .unwrap();
        let listed = String::from_utf8(listed.stdout).unwrap();
        let (sockets, listeners) = listed.split_once("TCP\n").unwrap();
        assert!(
            sockets.contains("@/tmp/.X11-unix/X7"),
            "the probe display made no abstract socket: {sockets}"
        );
        assert!(
            listeners.contains(":1777 "),
            "the probe display listens on no TCP port: {listeners}"
        );
        let database =
            "  sl  local_address rem_address   st\n   0: 0100007F:1538 00000000:0000 0A\n";

        let reached_through_the_socket = check(
            Path::new("bwrap"),
            None,
            Some(":7"),
            Some(sockets),
            "",
            files.path(),
        )
        .await;
        let reached_through_a_port = check(
            Path::new("bwrap"),
            None,
            Some(":7"),
            Some(""),
            listeners,
            files.path(),
        )
        .await;
        let reached_through_the_network = check(
            Path::new("bwrap"),
            None,
            Some("localhost:10.0"),
            Some(""),
            "",
            files.path(),
        )
        .await;

        for found in [
            reached_through_the_socket,
            reached_through_a_port,
            reached_through_the_network,
        ] {
            let Err(SandboxStatus::Unavailable { reason, step }) = found else {
                panic!("the start check let agents start beside a reachable display");
            };
            assert!(reason.contains("X display"), "{reason}");
            assert!(step.contains("network of its own"), "{step}");
            assert!(!step.contains("-nolisten"), "{step}");
        }
        let held_without_listening = "Num RefCount Protocol Flags Type St Inode Path\n0000000000000000: 00000002 00000000 00000000 0001 01 4242 @/tmp/.X11-unix/X47\n";
        assert!(
            check(
                Path::new("bwrap"),
                None,
                Some(":7"),
                Some(held_without_listening),
                database,
                files.path(),
            )
            .await
            .is_ok()
        );
    }

    const NO_DISPLAY_FILES: &str = "/nonexistent/goblins-display-files";

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_listener_on_an_x_port_is_a_display_only_with_its_display_files() {
        let files = tempfile::tempdir().unwrap();
        let development_server =
            "  sl  local_address rem_address   st\n   0: 0100007F:1776 00000000:0000 0A\n";

        let without_files = check(
            Path::new("bwrap"),
            None,
            None,
            Some(""),
            development_server,
            files.path(),
        )
        .await;
        std::fs::write(files.path().join(".X6-lock"), "4242\n").unwrap();
        let with_files = check(
            Path::new("bwrap"),
            None,
            None,
            Some(""),
            development_server,
            files.path(),
        )
        .await;

        assert!(without_files.is_ok(), "{without_files:?}");
        assert!(with_files.is_err());
    }

    static IS_DISPLAY_LISTENING: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);

    fn looking() -> Seen {
        let sockets = if IS_DISPLAY_LISTENING.load(std::sync::atomic::Ordering::SeqCst) {
            "Num RefCount Protocol Flags Type St Inode Path\n0000000000000000: 00000002 00000000 00010000 0001 01 4242 @/tmp/.X11-unix/X0\n"
        } else {
            ""
        };
        Seen {
            sockets: Some(sockets.into()),
            listeners: String::new(),
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_display_that_starts_listening_after_the_engine_refuses_the_next_launch() {
        let home = tempfile::tempdir().unwrap();
        let sandbox = Sandbox::start_looking(
            "linux",
            Path::new("bwrap"),
            home.path().into(),
            looking,
            None,
        )
        .await;
        let before = sandbox.program();

        IS_DISPLAY_LISTENING.store(true, std::sync::atomic::Ordering::SeqCst);
        let after = sandbox.program();

        assert_eq!(sandbox.status(), &SandboxStatus::Ready);
        assert!(before.is_ok(), "{before:?}");
        let Err(refused) = after else {
            panic!("a sandbox launched beside a display that started listening");
        };
        assert!(refused.to_string().contains("X display"), "{refused}");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn test_sandboxed_goblin_cannot_start_a_windows_program() {
        let interop_paths = [Path::new("/init"), Path::new("/run/WSL"), Path::new("/mnt")];
        for network in [SandboxNetwork::Shared, SandboxNetwork::Disabled] {
            for is_own_session in [true, false] {
                let arguments = base_arguments(network, is_own_session);
                for pair in arguments.windows(2) {
                    let is_mount = matches!(
                        pair[0].as_str(),
                        "--bind" | "--ro-bind" | "--dev-bind" | "--bind-try" | "--ro-bind-try"
                    );
                    let source = Path::new(&pair[1]);
                    assert!(
                        !is_mount
                            || !interop_paths
                                .iter()
                                .any(|exposed| source.starts_with(exposed)
                                    || exposed.starts_with(source)),
                        "the sandbox mounts {source:?}, which exposes WSL interop"
                    );
                }
            }
        }
        let registration = std::fs::read_to_string("/proc/sys/fs/binfmt_misc/WSLInterop");
        let windows_program = Path::new("/mnt/c/Windows/System32/whoami.exe");
        let (Ok(registration), true) = (registration, windows_program.is_file()) else {
            eprintln!(
                "skipped the run: this machine has no WSL interop, so no Windows program starts anywhere"
            );
            return;
        };
        let outside = crate::agents::async_agent_process(windows_program)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output();
        let outside = tokio::time::timeout(SANDBOX_HANG_LIMIT, outside).await;
        if !matches!(&outside, Ok(Ok(ran)) if ran.status.success()) {
            eprintln!(
                "skipped the run: WSL interop is registered but no Windows program starts outside the sandbox either"
            );
            return;
        }

        let mut arguments = base_arguments(SandboxNetwork::Shared, true);
        bind(
            &mut arguments,
            windows_program,
            Path::new("/tmp/program.exe"),
            false,
        );
        arguments.extend([
            "--".into(),
            "/bin/sh".into(),
            "-c".into(),
            "/tmp/program.exe; started=$?; test -e /init && exit 90; test -e /run/WSL && exit 91; exit $started".into(),
        ]);
        let inside = tokio::time::timeout(
            SANDBOX_HANG_LIMIT,
            crate::agents::async_agent_process("bwrap")
                .args(arguments)
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .unwrap()
        .unwrap();

        assert!(
            !inside.status.success() && inside.stdout.is_empty(),
            "a sandboxed program started a Windows program (exit {:?}, registration {})",
            inside.status.code(),
            registration
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        );
        assert!(
            !matches!(inside.status.code(), Some(90 | 91)),
            "WSL interop is visible inside the sandbox (exit {:?})",
            inside.status.code()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn test_screen_socket_is_bound_only_into_its_quest() {
        let root = tempfile::tempdir().unwrap();
        for folder in [
            "state/worktrees/main/quest-1",
            "state/worktrees/main/quest-2",
            "project",
        ] {
            std::fs::create_dir_all(root.path().join(folder)).unwrap();
        }
        let state = root.path().join("state").canonicalize().unwrap();
        let first = crate::screens::screen_sockets(&state, &state.join("worktrees/main/quest-1"))
            .unwrap()
            .unwrap();
        let second = crate::screens::screen_sockets(&state, &state.join("worktrees/main/quest-2"))
            .unwrap()
            .unwrap();
        assert_eq!(first, state.join("screens/main/quest-1/x11"));
        assert_eq!(second, state.join("screens/main/quest-2/x11"));
        for elsewhere in [
            root.path().join("project"),
            state.clone(),
            state.join("worktrees/main"),
            state.join("worktrees/main/quest-1/src"),
            state.join("screens/main/quest-1"),
        ] {
            assert_eq!(
                crate::screens::screen_sockets(&state, &elsewhere).unwrap(),
                None,
                "{elsewhere:?}"
            );
        }
        let _live = std::os::unix::net::UnixListener::bind(first.join("X4400")).unwrap();
        let reach = "import os,socket\nassert os.environ['DISPLAY']==':4400'\nsocket.socket(socket.AF_UNIX).connect('/tmp/.X11-unix/X4400')";

        for (sockets, reaches) in [(Some(&first), true), (Some(&second), false), (None, false)] {
            let mut arguments = base_arguments(SandboxNetwork::Shared, true);
            if let Some(sockets) = sockets {
                screen_arguments(&mut arguments, sockets, 4400);
            }
            arguments.extend([
                "--".into(),
                "/usr/bin/python3".into(),
                "-c".into(),
                reach.into(),
            ]);
            let ran = tokio::time::timeout(
                SANDBOX_HANG_LIMIT,
                crate::agents::async_agent_process("bwrap")
                    .args(arguments)
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(true)
                    .output(),
            )
            .await
            .unwrap()
            .unwrap();

            assert_eq!(ran.status.success(), reaches, "{sockets:?}");
        }
    }

    #[cfg(target_os = "linux")]
    async fn reads_in_worktree(worktree: &Path, policy: &SandboxPolicy, file: &str) -> bool {
        let mut arguments = base_arguments(SandboxNetwork::Shared, true);
        project_arguments(&mut arguments, worktree, policy).unwrap();
        arguments.extend([
            "--chdir".into(),
            worktree.to_string_lossy().into_owned(),
            "--".into(),
            "/usr/bin/python3".into(),
            "-c".into(),
            "import sys\nopen(sys.argv[1]).read()".into(),
            file.into(),
        ]);
        tokio::time::timeout(
            SANDBOX_HANG_LIMIT,
            crate::agents::async_agent_process("bwrap")
                .args(arguments)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .unwrap()
        .unwrap()
        .status
        .success()
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn test_a_product_tester_sees_no_file_of_the_worktree() {
        let root = tempfile::tempdir().unwrap();
        let worktree = root.path().join("worktree");
        for (file, text) in [
            ("src/lib.rs", "fn main() {}\n"),
            ("README.md", "notes\n"),
            (".git/HEAD", "ref: refs/heads/main\n"),
            ("dist/app.txt", "built\n"),
        ] {
            std::fs::create_dir_all(worktree.join(file).parent().unwrap()).unwrap();
            std::fs::write(worktree.join(file), text).unwrap();
        }
        let tester = SandboxPolicy {
            mode: SandboxMode::ProjectReadonly,
            product: Some(Vec::new()),
            ..Default::default()
        };
        let reviewer = SandboxPolicy {
            mode: SandboxMode::ProjectReadonly,
            ..Default::default()
        };

        for file in ["dist/app.txt", "src/lib.rs", "README.md", ".git/HEAD"] {
            assert!(
                !reads_in_worktree(&worktree, &tester, file).await,
                "tester {file}"
            );
            assert!(
                reads_in_worktree(&worktree, &reviewer, file).await,
                "reviewer {file}"
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn product_code_runs_with_no_bridge_home_or_credentials() {
        let root = tempfile::tempdir().unwrap();
        let snapshot = root.path().join("snapshot");
        std::fs::create_dir_all(&snapshot).unwrap();
        std::fs::write(snapshot.join("app.txt"), "built\n").unwrap();
        let bridge = root.path().join("bridges/chat/bridge.json");
        let provider_home = root.path().join("agents/claude/home/credentials.json");
        for file in [&bridge, &provider_home] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "secret").unwrap();
        }
        let script = "import os, sys\nproblems = []\nif not set(os.environ) <= {'PATH', 'HOME', 'TMPDIR', 'PWD', 'LC_CTYPE'}:\n    problems.append(sorted(os.environ))\nif os.listdir(os.environ['HOME']):\n    problems.append('home is not empty')\nif sorted(os.listdir('/product')) != ['app.txt']:\n    problems.append(os.listdir('/product'))\nproblems += [path for path in sys.argv[1:] if os.path.exists(path)]\nsys.exit(repr(problems) if problems else 0)";
        let sandbox = Sandbox::start(Path::new("bwrap"), root.path().into()).await;
        let launch = sandbox
            .product_launch(
                &snapshot,
                vec![
                    "/usr/bin/python3".into(),
                    "-c".into(),
                    script.into(),
                    bridge.to_string_lossy().into_owned(),
                    provider_home.to_string_lossy().into_owned(),
                ],
            )
            .unwrap();

        let ran = tokio::time::timeout(
            SANDBOX_HANG_LIMIT,
            crate::agents::async_agent_process(&launch.executable)
                .args(launch.args)
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .unwrap()
        .unwrap();

        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }

    #[cfg(target_os = "linux")]
    async fn product_sandbox(owner_home: &Path) -> Sandbox {
        Arc::into_inner(Sandbox::start(Path::new("bwrap"), owner_home.into()).await).unwrap()
    }

    #[cfg(target_os = "linux")]
    async fn product_run(sandbox: &Sandbox, script: &str) -> std::process::Output {
        let snapshot = tempfile::tempdir().unwrap();
        let launch = sandbox
            .product_launch(
                snapshot.path(),
                vec!["/usr/bin/python3".into(), "-c".into(), script.into()],
            )
            .unwrap();
        tokio::time::timeout(
            SANDBOX_HANG_LIMIT,
            crate::agents::async_agent_process(&launch.executable)
                .args(launch.args)
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .unwrap()
        .unwrap()
    }

    #[cfg(target_os = "linux")]
    async fn product_output(script: &str) -> std::process::Output {
        let root = tempfile::tempdir().unwrap();
        product_run(&product_sandbox(root.path()).await, script).await
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn product_code_cannot_fork_without_bound() {
        let script = "import os, signal\nchildren = []\n\ndef end():\n    for pid in children:\n        os.kill(pid, signal.SIGKILL)\n        os.waitpid(pid, 0)\n\ntry:\n    for _ in range(400):\n        pid = os.fork()\n        if pid == 0:\n            signal.pause()\n            os._exit(0)\n        children.append(pid)\nexcept OSError:\n    end()\n    raise SystemExit(0)\nend()\nraise SystemExit(1)";

        let ran = product_output(script).await;

        assert_eq!(
            ran.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn product_code_cannot_reserve_address_space_without_bound() {
        let script = "import mmap\nheld = []\ntry:\n    for _ in range(40):\n        held.append(mmap.mmap(-1, 256 << 20))\nexcept OSError:\n    raise SystemExit(0)\nraise SystemExit(1)";

        let ran = product_output(script).await;

        assert_eq!(
            ran.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn product_code_cannot_fill_a_memory_folder_with_or_without_a_scope() {
        let script = r"import errno
for folder in ('/tmp', '/run', '/dev/shm'):
    try:
        for number in range(8):
            with open(f'{folder}/{number}', 'wb') as file:
                file.write(b'x' * (16 << 20))
    except OSError as error:
        if error.errno != errno.ENOSPC:
            raise SystemExit(f'{folder}: {error}')
    else:
        raise SystemExit(f'{folder} took 128 MiB')";
        let root = tempfile::tempdir().unwrap();
        let mut sandbox = product_sandbox(root.path()).await;

        let as_found = product_run(&sandbox, script).await;
        sandbox.memory_scope = None;
        let without_a_scope = product_run(&sandbox, script).await;

        for ran in [as_found, without_a_scope] {
            assert!(
                ran.status.success(),
                "{}",
                String::from_utf8_lossy(&ran.stderr)
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn product_code_cannot_write_to_its_root_or_devices() {
        let script = r"import errno
for path in ('/written', '/dev/written', '/product/written'):
    try:
        open(path, 'w')
    except OSError as error:
        if error.errno != errno.EROFS:
            raise SystemExit(f'{path}: {error}')
    else:
        raise SystemExit(f'{path} was written')
with open('/dev/null', 'w') as file:
    file.write('discarded')";

        let ran = product_output(script).await;

        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn product_code_cannot_create_a_user_namespace() {
        let script = r"import ctypes
if ctypes.CDLL(None).unshare(0x10000000) == 0:
    raise SystemExit('a nested user namespace was created')";

        let ran = product_output(script).await;

        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn product_code_cannot_grow_one_file_or_its_open_files_without_bound() {
        let script = r"import errno, os
held = os.memfd_create('held')
try:
    for _ in range(128):
        os.write(held, b'x' * (1 << 20))
except OSError as error:
    if error.errno != errno.EFBIG:
        raise SystemExit(str(error))
else:
    raise SystemExit('a file grew past the limit')
opened = []
try:
    for _ in range(512):
        opened.append(os.open('/dev/null', os.O_RDONLY))
except OSError as error:
    if error.errno != errno.EMFILE:
        raise SystemExit(str(error))
else:
    raise SystemExit('open files were not limited')";

        let ran = product_output(script).await;

        assert!(
            ran.status.success(),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn product_code_past_its_memory_cap_is_killed_and_reported() {
        let script = r"held = []
for _ in range(24):
    held.append(bytearray(b'x') * (64 << 20))
print('all of it was held')";
        let root = tempfile::tempdir().unwrap();
        let sandbox = product_sandbox(root.path()).await;
        if !sandbox.caps_product_memory() {
            return;
        }

        let ran = product_run(&sandbox, script).await;

        assert_eq!(
            ran.status.code(),
            Some(128 + libc::SIGKILL),
            "{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        assert!(ran.stdout.is_empty());
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn product_code_runs_as_root_only_inside_a_scope() {
        let root = tempfile::tempdir().unwrap();
        let mut sandbox = product_sandbox(root.path()).await;

        for (user_id, scope, is_allowed) in [
            (0, None, false),
            (0, Some("/usr/bin/systemd-run"), true),
            (1000, None, true),
        ] {
            sandbox.user_id = user_id;
            sandbox.memory_scope = scope.map(PathBuf::from);

            let launch = sandbox.product_launch(root.path(), vec!["/bin/true".into()]);

            assert_eq!(launch.is_ok(), is_allowed, "{user_id} {scope:?}");
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_systemd_run_your_account_could_replace_is_never_wrapped_around_a_product() {
        let root = tempfile::tempdir().unwrap();
        let replaceable = root.path().join("systemd-run");
        std::fs::write(&replaceable, "").unwrap();

        for (found, is_used) in [(replaceable, false), (PathBuf::from("/usr/bin/true"), true)] {
            let sandbox = Sandbox::start_looking(
                "linux",
                Path::new("bwrap"),
                root.path().into(),
                look_now,
                Some(found.clone()),
            )
            .await;

            assert_eq!(sandbox.caps_product_memory(), is_used, "{found:?}");
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn product_runs_are_refused_where_the_product_sandbox_does_not_start() {
        let root = tempfile::tempdir().unwrap();
        let mut sandbox = product_sandbox(root.path()).await;
        assert_eq!(sandbox.product_refusal, None);

        sandbox.product_refusal = product_check(Path::new("/bin/false")).await;
        let refused = sandbox.product_launch(root.path(), vec!["/bin/true".into()]);

        assert!(
            refused
                .unwrap_err()
                .to_string()
                .contains("Product tests cannot run on this machine")
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_product_that_never_started_is_an_error_and_not_its_exit_code() {
        let root = tempfile::tempdir().unwrap();
        let mut sandbox = product_sandbox(root.path()).await;
        let command: Vec<String> = ["/bin/sh", "-c", "echo said >&2; exit 1"]
            .map(str::to_owned)
            .to_vec();

        let started = sandbox
            .product_launch(root.path(), command.clone())
            .unwrap();
        let ran = run_product_command(started, 1024, SANDBOX_HANG_LIMIT)
            .await
            .unwrap();
        sandbox.memory_scope = Some("/bin/false".into());
        let never_started = sandbox.product_launch(root.path(), command).unwrap();
        let refused = run_product_command(never_started, 1024, SANDBOX_HANG_LIMIT).await;

        assert_eq!((ran.status, ran.stderr.as_slice()), (1, &b"said\n"[..]));
        assert!(
            refused
                .err()
                .unwrap()
                .to_string()
                .contains("the product did not run")
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_product_scope_is_described_by_its_own_name_and_not_by_the_command() {
        let root = tempfile::tempdir().unwrap();
        let mut sandbox = product_sandbox(root.path()).await;
        sandbox.memory_scope = Some("/usr/bin/systemd-run".into());

        let launch = sandbox
            .product_launch(root.path(), vec!["/bin/true".into()])
            .unwrap();

        let scope: Vec<&String> = launch.args.iter().take_while(|arg| *arg != "--").collect();
        assert!(
            scope
                .iter()
                .any(|arg| *arg == "--description=Goblins product run"),
            "{scope:?}"
        );
    }

    #[test]
    fn a_product_only_sandbox_is_read_only_and_names_plain_folders() {
        let cwd = Path::new("/srv/goblins/worktree");
        let policy = |mode, folders: &[&str]| SandboxPolicy {
            mode,
            product: Some(folders.iter().map(|folder| (*folder).into()).collect()),
            ..Default::default()
        };
        let many: Vec<String> = (0..=MAX_PRODUCT_FOLDERS)
            .map(|n| format!("out{n}"))
            .collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let cases = [
            (
                policy(SandboxMode::ProjectReadonly, &["dist", "target/release"]),
                true,
            ),
            (policy(SandboxMode::ProjectWrite, &["dist"]), false),
            (policy(SandboxMode::FullAccess, &["dist"]), false),
            (policy(SandboxMode::ProjectReadonly, &["../source"]), false),
            (policy(SandboxMode::ProjectReadonly, &["/etc"]), false),
            (policy(SandboxMode::ProjectReadonly, &["."]), false),
            (policy(SandboxMode::ProjectReadonly, &[""]), false),
            (policy(SandboxMode::ProjectReadonly, &[".git"]), false),
            (policy(SandboxMode::ProjectReadonly, &many), false),
        ];

        for (policy, is_valid) in cases {
            assert_eq!(
                validate(&policy, cwd).is_ok(),
                is_valid,
                "{:?} {:?}",
                policy.mode,
                policy.product
            );
        }
    }

    #[cfg(target_os = "linux")]
    async fn exit_in_sandbox(
        network: SandboxNetwork,
        screen: Option<(&Path, u16)>,
        script: &str,
    ) -> Option<i32> {
        let mut arguments = base_arguments(network, true);
        if let Some((sockets, display)) = screen {
            screen_arguments(&mut arguments, sockets, display);
        }
        arguments.extend([
            "--".into(),
            "/usr/bin/python3".into(),
            "-c".into(),
            script.into(),
        ]);
        tokio::time::timeout(
            SANDBOX_HANG_LIMIT,
            crate::agents::async_agent_process("bwrap")
                .args(arguments)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .unwrap()
        .unwrap()
        .status
        .code()
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_goblin_cannot_take_the_name_of_the_goblin_display() {
        use tokio::io::AsyncBufReadExt;
        let (display, free) = (4401, 4402);
        let held = crate::screens::DisplayName::hold(display);
        assert_eq!(held.refusal(), None);
        let root = tempfile::tempdir().unwrap();
        let sockets = root.path().join("x11");
        std::fs::create_dir(&sockets).unwrap();
        let mut server = base_arguments(SandboxNetwork::Disabled, true);
        bind(
            &mut server,
            &sockets,
            Path::new(crate::screens::SCREEN_SOCKETS),
            true,
        );
        server.extend(
            [
                "--",
                "/usr/bin/Xvfb",
                &format!(":{display}"),
                "-nolisten",
                "tcp",
                "-nolisten",
                "local",
                "-displayfd",
                "1",
            ]
            .map(str::to_owned),
        );
        let mut server = crate::agents::async_agent_process("bwrap")
            .args(server)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut ready = String::new();
        tokio::time::timeout(
            SANDBOX_HANG_LIMIT,
            tokio::io::BufReader::new(server.stdout.take().unwrap()).read_line(&mut ready),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(ready.trim(), display.to_string());
        let take = |number: u16| {
            format!(
                "import socket,sys\ns=socket.socket(socket.AF_UNIX)\ntry:\n    s.bind('\\0/tmp/.X11-unix/X{number}')\nexcept OSError:\n    sys.exit(0)\nsys.exit(1)"
            )
        };
        let connect = format!(
            "import ctypes,sys\nx=ctypes.CDLL('libxcb.so.1')\nx.xcb_connect.restype=ctypes.c_void_p\nx.xcb_connection_has_error.argtypes=[ctypes.c_void_p]\nsys.exit(x.xcb_connection_has_error(x.xcb_connect(b':{display}',None)))"
        );

        let taken_held = exit_in_sandbox(SandboxNetwork::Shared, None, &take(display)).await;
        let taken_free = exit_in_sandbox(SandboxNetwork::Shared, None, &take(free)).await;
        let reached =
            exit_in_sandbox(SandboxNetwork::Shared, Some((&sockets, display)), &connect).await;
        let reached_without_the_file =
            exit_in_sandbox(SandboxNetwork::Shared, None, &connect).await;

        assert_eq!(
            taken_held,
            Some(0),
            "a goblin bound the name the engine holds"
        );
        assert_eq!(
            taken_free,
            Some(1),
            "a name the engine does not hold should be free to bind"
        );
        assert_eq!(
            reached,
            Some(0),
            "an X client did not reach the quest's socket file"
        );
        assert_ne!(
            reached_without_the_file,
            Some(0),
            "an X client reached a display through the held name"
        );
    }

    #[test]
    fn a_project_inside_or_around_the_state_folder_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        for (project, admitted) in [
            (root.path().join("project"), true),
            (state.join("worktrees/project-a/task-1"), true),
            (root.path().to_owned(), false),
            (state.clone(), false),
            (state.join("secrets"), false),
            (state.join("agents/other-agent/home/default"), false),
            (state.join("worktrees/project-a"), false),
        ] {
            let found = admit_project(&state, &project);

            assert_eq!(found.is_ok(), admitted, "{project:?}: {found:?}");
        }
    }

    #[test]
    fn nothing_of_the_state_folder_is_mounted_but_the_engines_records() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        for (mount, admitted) in [
            (state.join("agents/fixture-agent/1.0.0"), true),
            (state.join("bridges/chat-one"), true),
            (state.join("worktrees/project-a/task-1"), true),
            (root.path().join("repository/.git"), true),
            (state.clone(), false),
            (state.join("secrets"), false),
            (state.join("secrets/file-key"), false),
            (state.join("secrets/secrets.json"), false),
            (state.join("secret-store.json"), false),
            (state.join("connection.json"), false),
            (state.join("agents"), false),
            (state.join("agents/other-agent/home/default"), false),
            (root.path().to_owned(), false),
            (PathBuf::from("/"), false),
        ] {
            let found = admit_mount(&state, &mount, Some("fixture-agent".as_ref()));

            assert_eq!(found.is_ok(), admitted, "{mount:?}: {found:?}");
        }
    }

    #[test]
    fn a_stored_request_forgets_caller_mounts_and_the_way_to_switch_the_sandbox_off() {
        let mut stored = serde_json::json!({
            "spec": {"options": {"sandbox": {"mode": "project_write", "network": "shared",
                "runtime_readonly_paths": ["/opt/tool"],
                "credential_mounts": [{"path": "/home/avery/.pi/agent", "writable": true}]}}},
            "actions": [
                {"request": {"options": {"sandbox": {"mode": "project_readonly",
                    "runtime_readonly_paths": []}}}},
                {"request": {"options": {"sandbox": {"mode": "disabled"}}}}
            ]
        });

        upgrade_sandboxes(&mut stored);

        assert_eq!(
            stored,
            serde_json::json!({
                "spec": {"options": {"sandbox": {"mode": "project_write", "network": "shared"}}},
                "actions": [
                    {"request": {"options": {"sandbox": {"mode": "project_readonly"}}}},
                    {"request": {"options": {"sandbox": {"mode": "project_write"}}}}
                ]
            })
        );
    }
}
