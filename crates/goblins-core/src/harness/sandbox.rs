//! A required Bubblewrap filesystem profile, using the maintained bwrap binary.
//! No host root/home mount and no unsupported-platform or failed-launch fallback.
use super::types::*;
use crate::controller::executable_path;
use serde::Serialize;
use std::{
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SandboxStatus {
    Ready,
    NotSandboxedYet { reason: String },
    Unavailable { reason: String, step: String },
}

pub struct Sandbox {
    status: SandboxStatus,
}

impl Sandbox {
    pub async fn start(bwrap: &Path) -> Arc<Self> {
        let status = if cfg!(target_os = "macos") {
            SandboxStatus::NotSandboxedYet {
                reason: "Sessions on macOS are not sandboxed yet: agents run with your account's access to its files".into(),
            }
        } else if cfg!(target_os = "linux") {
            check(
                bwrap,
                std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().as_deref(),
            )
            .await
        } else {
            unavailable(
                "This system has no sandbox Goblins supports",
                "Run Goblins on Linux, in WSL or on macOS",
            )
        };
        Arc::new(Self { status })
    }

    pub fn status(&self) -> &SandboxStatus {
        &self.status
    }

    pub(crate) fn refusal(&self) -> Option<String> {
        match &self.status {
            SandboxStatus::Unavailable { reason, step } => Some(format!("{reason}. {step}")),
            SandboxStatus::Ready | SandboxStatus::NotSandboxedYet { .. } => None,
        }
    }
}

fn unavailable(reason: &str, step: &str) -> SandboxStatus {
    SandboxStatus::Unavailable {
        reason: reason.into(),
        step: step.into(),
    }
}

fn bus_is_reachable(address: &str) -> bool {
    address
        .split(';')
        .any(|one| !one.trim().is_empty() && !one.starts_with("unix:path="))
}

async fn check(bwrap: &Path, session_bus: Option<&str>) -> SandboxStatus {
    if session_bus.is_some_and(bus_is_reachable) {
        return unavailable(
            "The session bus listens where a sandboxed agent could reach it, which would open the system keyring to agents",
            "Run the session bus on a socket file, as a systemd user session does, then restart Goblins",
        );
    }
    let Ok(program) = executable_path(bwrap, Path::new("/")) else {
        return unavailable(
            "Bubblewrap is not installed, so no agent can run in its sandbox",
            INSTALL_STEP,
        );
    };
    let mut arguments = base_arguments(SandboxNetwork::Shared);
    arguments.extend(["--".into(), "/bin/true".into()]);
    let run = crate::agents::async_agent_process(&program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(START_CHECK_TIMEOUT, run).await {
        Ok(Ok(output)) if output.status.success() => SandboxStatus::Ready,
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
    }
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

pub(super) struct SandboxedCommand {
    pub executable: PathBuf,
    pub args: Vec<String>,
}

pub(super) fn validate(policy: &SandboxPolicy, cwd: &Path) -> Result<()> {
    if policy.mode == SandboxMode::Disabled {
        return Ok(());
    }
    if !cfg!(target_os = "linux") {
        return Err(HarnessError::Invalid("required Bubblewrap isolation needs Linux or a Linux guest; this host is admission-only".into()));
    }
    executable_path(Path::new("bwrap"), cwd).map_err(|_| {
        HarnessError::Invalid(
            "required Bubblewrap binary is unavailable; install bwrap before enabling this profile"
                .into(),
        )
    })?;
    if policy.runtime_readonly_paths.len() + policy.credential_mounts.len() > 64 {
        return Err(HarnessError::Invalid(
            "sandbox accepts at most 64 explicit mounts".into(),
        ));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    validate_path(cwd, home.as_deref())?;
    for path in policy
        .runtime_readonly_paths
        .iter()
        .chain(policy.credential_mounts.iter().map(|m| &m.path))
    {
        let path = path.canonicalize()?;
        validate_path(&path, home.as_deref())?;
    }
    for mount in &policy.credential_mounts {
        let path = mount.path.canonicalize()?;
        if mount.writable && (cwd.starts_with(&path) || path.starts_with(cwd)) {
            return Err(HarnessError::Invalid(
                "credential mounts cannot make a project or its parent writable".into(),
            ));
        }
    }
    Ok(())
}

fn validate_path(path: &Path, home: Option<&Path>) -> Result<()> {
    if !path.is_absolute()
        || path.to_str().is_none()
        || path.components().count() < 3
        || home.is_some_and(|home| home.starts_with(path))
    {
        return Err(HarnessError::Invalid("sandbox mounts must name a specific project, runtime, or credential path; root and whole-home mounts are forbidden".into()));
    }
    Ok(())
}

pub(super) fn prepare(
    d: &LaunchDescriptor,
    provider_args: Vec<String>,
    readonly_generated: &[PathBuf],
    turn_directory: &Path,
) -> Result<SandboxedCommand> {
    let policy = &d.options.sandbox;
    if policy.mode == SandboxMode::Disabled {
        return Ok(SandboxedCommand {
            executable: d.executable.clone(),
            args: provider_args,
        });
    }
    validate(policy, &d.cwd)?;
    if policy.network == SandboxNetwork::Disabled && d.options.mcp_bridge.is_some() {
        return Err(HarnessError::Invalid("the local MCP bridge needs shared networking; a separate network proxy is required for a network-isolated provider".into()));
    }
    let executable = executable_path(Path::new("bwrap"), &d.cwd)?;
    let mut args = base_arguments(policy.network);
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
    args.extend([
        "--dir".into(),
        home.to_string_lossy().into_owned(),
        "--setenv".into(),
        "HOME".into(),
        home.to_string_lossy().into_owned(),
        "--setenv".into(),
        "TMPDIR".into(),
        "/tmp".into(),
    ]);
    let protected_state = turn_directory.ancestors().nth(3);
    // A contained ACP child must not be able to read or forge its private
    // invocation's permission records through an explicitly mounted path.
    let overlaps_turn = |source: &Path| {
        d.kind == HarnessKind::Acp
            && (source.starts_with(turn_directory) || turn_directory.starts_with(source))
    };
    if overlaps_turn(&d.cwd) || protected_state.is_some_and(|root| root.starts_with(&d.cwd)) {
        return Err(HarnessError::Invalid(
            "sandbox project cannot contain the Goblins controller state directory".into(),
        ));
    }
    bind(
        &mut args,
        &d.cwd,
        &d.cwd,
        policy.mode == SandboxMode::ProjectWrite,
    );
    // Binary/config files are individual mounts; never bind the descriptor's
    // parent or the controller state just to make a program accessible.
    for file in std::iter::once(&d.executable)
        .chain(readonly_generated)
        .chain(d.options.mcp_bridge.iter().map(|m| &m.command))
    {
        if !file.starts_with("/usr") && !file.starts_with("/bin") {
            bind(&mut args, file, file, false);
        }
    }
    if let Some(config) = &d.options.claude_mcp_config {
        bind(&mut args, config, config, false);
    }
    for path in &policy.runtime_readonly_paths {
        let source = path.canonicalize()?;
        if overlaps_turn(&source) || protected_state.is_some_and(|root| root.starts_with(&source)) {
            return Err(HarnessError::Invalid(
                "the Goblins controller state directory cannot be mounted into a provider".into(),
            ));
        }
        bind(&mut args, &source, path, false);
    }
    for mount in &policy.credential_mounts {
        let source = mount.path.canonicalize()?;
        if overlaps_turn(&source) || protected_state.is_some_and(|root| root.starts_with(&source)) {
            return Err(HarnessError::Invalid(
                "the Goblins controller state directory is not a provider credential mount".into(),
            ));
        }
        bind(&mut args, &source, &mount.path, mount.writable);
    }
    if d.kind == HarnessKind::Pi {
        let sessions = d.pi_session_file.parent().ok_or_else(|| {
            HarnessError::Invalid("Pi session needs a dedicated directory".into())
        })?;
        bind(&mut args, sessions, sessions, true);
    }
    args.extend([
        "--chdir".into(),
        d.cwd.to_string_lossy().into_owned(),
        "--".into(),
        d.executable.to_string_lossy().into_owned(),
    ]);
    args.extend(provider_args);
    Ok(SandboxedCommand { executable, args })
}

fn base_arguments(network: SandboxNetwork) -> Vec<String> {
    let mut args = [
        "--die-with-parent",
        "--new-session",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn the_start_check_passes_where_the_profile_runs() {
        for session_bus in [None, Some("unix:path=/run/user/1000/bus")] {
            assert_eq!(
                check(Path::new("bwrap"), session_bus).await,
                SandboxStatus::Ready,
                "{session_bus:?}"
            );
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
        let missing = folder.path().join("absent");
        for (program, session_bus, reason, step) in [
            (
                missing.as_path(),
                None,
                "not installed",
                "apt install bubblewrap",
            ),
            (
                refusing.as_path(),
                None,
                "uid map: Permission denied",
                "user namespaces",
            ),
            (
                Path::new("bwrap"),
                Some("unix:abstract=/tmp/dbus-Avery"),
                "session bus",
                "socket file",
            ),
            (
                Path::new("bwrap"),
                Some("unix:path=/run/user/1000/bus;tcp:host=localhost,port=4000"),
                "session bus",
                "socket file",
            ),
        ] {
            let status = check(program, session_bus).await;

            let SandboxStatus::Unavailable {
                reason: said,
                step: next,
            } = status
            else {
                panic!("{program:?} {session_bus:?} passed the start check");
            };
            assert!(said.contains(reason), "{said}");
            assert!(next.contains(step), "{next}");
        }
    }

    #[test]
    fn broad_mounts_are_rejected() {
        for path in ["/", "/home", "/home/me"] {
            assert!(validate_path(Path::new(path), Some(Path::new("/home/me"))).is_err());
        }
        assert!(validate_path(Path::new("/home/me/project"), Some(Path::new("/home/me"))).is_ok());
    }
}
