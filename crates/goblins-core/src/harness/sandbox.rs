//! A required Bubblewrap filesystem profile, using the maintained bwrap binary.
//! No host root/home mount and no unsupported-platform or failed-launch fallback.
use super::types::*;
use crate::controller::executable_path;
use std::path::{Path, PathBuf};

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
    if policy.network == SandboxNetwork::Disabled {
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
    let worktree_pointer = d.cwd.join(".git");
    if std::fs::symlink_metadata(&worktree_pointer).is_ok_and(|metadata| metadata.is_file()) {
        bind(&mut args, &worktree_pointer, &worktree_pointer, false);
    }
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
    #[test]
    fn broad_mounts_are_rejected() {
        for path in ["/", "/home", "/home/me"] {
            assert!(validate_path(Path::new(path), Some(Path::new("/home/me"))).is_err());
        }
        assert!(validate_path(Path::new("/home/me/project"), Some(Path::new("/home/me"))).is_ok());
    }
}
