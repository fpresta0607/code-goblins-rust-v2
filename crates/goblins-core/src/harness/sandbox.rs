//! A required Bubblewrap filesystem profile, using the maintained bwrap binary.
//! No host root/home mount and no unsupported-platform or failed-launch fallback.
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
const INSTALL_STEP: &str =
    "Install Bubblewrap (on Ubuntu: sudo apt install bubblewrap), then restart Goblins";
const NAMESPACES_STEP: &str =
    "Allow unprivileged user namespaces, which Bubblewrap needs, then restart Goblins";
const ENGINE_FOLDERS: [&str; 4] = ["agents", "bridges", "gates", "worktrees"];
const SHIMS: &str = "/run/goblins";
const OPENER: &str = "/run/goblins/xdg-open";
const INSTALL_HOME: &str = "/tmp/home";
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

pub struct Sandbox {
    status: SandboxStatus,
    bwrap: Option<PathBuf>,
    owner_home: PathBuf,
}

fn platform_refusal(target: &str) -> Option<SandboxStatus> {
    match target {
        "linux" => None,
        "macos" => Some(unavailable(
            "The sandbox for macOS is not built yet, so Goblins on macOS launches an agent only under your full-access grant",
            "Grant the chat full access to run it with your account, or run Goblins on Linux or in WSL",
        )),
        _ => Some(unavailable(
            "This system has no sandbox Goblins supports",
            "Run Goblins on Linux or in WSL",
        )),
    }
}

impl Sandbox {
    pub async fn start(bwrap: &Path, owner_home: PathBuf) -> Arc<Self> {
        Self::start_on(std::env::consts::OS, bwrap, owner_home).await
    }

    pub async fn start_on(target: &str, bwrap: &Path, owner_home: PathBuf) -> Arc<Self> {
        let (status, bwrap) = match platform_refusal(target) {
            Some(refused) => (refused, None),
            None => {
                let session_bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
                let sockets = std::fs::read_to_string("/proc/net/unix");
                match check(bwrap, session_bus.as_deref(), sockets.as_deref().ok()).await {
                    Ok(program) => (SandboxStatus::Ready, Some(program)),
                    Err(status) => (status, None),
                }
            }
        };
        Arc::new(Self {
            status,
            bwrap,
            owner_home,
        })
    }

    pub fn status(&self) -> &SandboxStatus {
        &self.status
    }

    pub(super) fn owner_home(&self) -> &Path {
        &self.owner_home
    }

    pub(super) fn program(&self) -> Result<PathBuf> {
        match (&self.bwrap, &self.status) {
            (Some(program), SandboxStatus::Ready) => Ok(program.clone()),
            (_, SandboxStatus::Unavailable { reason, step }) => {
                Err(HarnessError::Invalid(format!("{reason}. {step}")))
            }
            (None, SandboxStatus::Ready) => Err(HarnessError::Invalid(
                "the sandbox is ready without a Bubblewrap program".into(),
            )),
        }
    }

    pub(crate) fn refusal(&self) -> Option<String> {
        match &self.status {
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

fn only_root_can_replace(program: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    program.ancestors().all(|path| {
        std::fs::metadata(path).is_ok_and(|found| found.uid() == 0 && found.mode() & 0o022 == 0)
    })
}

async fn check(
    bwrap: &Path,
    session_bus: Option<&str>,
    sockets: Option<&str>,
) -> std::result::Result<PathBuf, SandboxStatus> {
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
        cwd: &Path,
        argv: &[String],
        tools: &ToolMounts,
    ) -> Result<Vec<String>> {
        let program = self.program()?;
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
        let executable = self.program()?;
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

    pub(crate) fn install_launch(
        &self,
        staging: &Path,
        npm: &Path,
        arguments: Vec<String>,
        tools: &ToolMounts,
    ) -> Result<SandboxedCommand> {
        let executable = self.program()?;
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
    let program = sandbox.program()?;
    let state = state.canonicalize()?;
    let mut readable = project_records(projects, &state, cwd).await?;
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
    Ok(Containment::Bubblewrap {
        program,
        readable,
        home,
        tools,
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
    let (executable, readable, agent_home, tools) = match &d.containment {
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
        } => (program.clone(), readable, home, tools),
    };
    let policy = &d.options.sandbox;
    if policy.network == SandboxNetwork::Disabled && d.options.mcp_bridge.is_some() {
        return Err(HarnessError::Invalid("the local MCP bridge needs shared networking; a separate network proxy is required for a network-isolated provider".into()));
    }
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
    bind(
        &mut args,
        &d.cwd,
        &d.cwd,
        policy.mode == SandboxMode::ProjectWrite,
    );
    git_arguments(&mut args, &d.cwd)?;
    tool_arguments(&mut args, tools, &[]);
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
    if d.kind == HarnessKind::Pi {
        let sessions = d.pi_session_file.parent().ok_or_else(|| {
            HarnessError::Invalid("Pi session needs a dedicated directory".into())
        })?;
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

fn base_arguments(network: SandboxNetwork, is_own_session: bool) -> Vec<String> {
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
        "--tmpfs",
        "/tmp",
        "--tmpfs",
        "/run",
    ]
    .map(str::to_owned)
    .to_vec();
    if is_own_session {
        args.push("--new-session".into());
    }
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

fn bind(args: &mut Vec<String>, source: &Path, target: &Path, writable: bool) {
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

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn the_start_check_passes_where_the_profile_runs() {
        for session_bus in [None, Some("unix:path=/run/user/1000/bus")] {
            let found = check(Path::new("bwrap"), session_bus, Some("")).await;

            assert!(found.is_ok(), "{session_bus:?}: {found:?}");
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_failed_start_check_names_one_reason_and_one_step() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let refusing = folder.path().join("bwrap");
        std::fs::write(
            &refusing,
            "#!/bin/sh\necho 'bwrap: setting up uid map: Permission denied' >&2\nexit 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&refusing, std::fs::Permissions::from_mode(0o700)).unwrap();
        let replaceable = folder.path().join("own-bwrap");
        std::fs::write(&replaceable, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&replaceable, std::fs::Permissions::from_mode(0o700)).unwrap();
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
            let found = check(program, session_bus, sockets).await;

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
