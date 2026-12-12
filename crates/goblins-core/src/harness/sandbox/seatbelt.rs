use super::*;

pub(crate) const PROGRAM: &str = "/usr/bin/sandbox-exec";
const BASE: &str = r#"(version 1)
(deny default)
(allow process-fork sysctl-read)
(allow signal (target same-sandbox))
(allow file-read-metadata (vnode-type DIRECTORY))
(allow file-read* (literal "/"))
(allow file-read* file-map-executable process-exec
    (subpath "/bin") (subpath "/sbin") (subpath "/usr/bin") (subpath "/usr/sbin")
    (subpath "/usr/lib") (subpath "/usr/libexec") (subpath "/usr/share")
    (subpath "/System/Library") (subpath "/Library/Apple")
    (subpath "/System/Cryptexes/OS") (subpath "/System/Volumes/Preboot/Cryptexes/OS")
    (subpath "/private/var/db/dyld"))
(allow file-read* (literal "/dev/null") (literal "/dev/random") (literal "/dev/urandom")
    (literal "/dev/zero") (literal "/private/etc/passwd") (literal "/private/etc/hosts")
    (literal "/private/etc/resolv.conf") (subpath "/private/var/db/timezone"))
(allow file-write-data (literal "/dev/null"))
(deny file-ioctl (ioctl-command #x80017472))
"#;

pub(super) fn trusted_program(path: &Path) -> Result<PathBuf> {
    if !cfg!(target_os = "macos")
        || path != Path::new(PROGRAM)
        || path.canonicalize()? != path
        || !only_root_can_replace(path)
    {
        return Err(HarnessError::Invalid(
            "macOS requires the system sandbox-exec executable".into(),
        ));
    }
    Ok(path.to_owned())
}

async fn probe(path: &Path) -> Result<()> {
    let program = trusted_program(path)?;
    let folder = tempfile::tempdir()?;
    let canary = folder.path().canonicalize()?.join("canary");
    std::fs::write(&canary, "private\n")?;
    let run = crate::agents::async_agent_process(program)
        .env_clear()
        .args([
            "-p",
            BASE,
            "/bin/sh",
            "-c",
            r#"/usr/bin/true || exit 1; if read -r line < "$1"; then exit 2; fi; exit 0"#,
            "probe",
        ])
        .arg(canary)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(START_CHECK_TIMEOUT, run)
        .await
        .map_err(|_| HarnessError::Invalid("sandbox check timed out".into()))??;
    if !output.status.success() {
        return Err(HarnessError::Invalid(format!(
            "sandbox check exited with {}: {}",
            output.status,
            said(&output.stderr)
        )));
    }
    Ok(())
}

pub(super) async fn check(path: &Path) -> std::result::Result<(), SandboxStatus> {
    probe(path).await.map_err(|error| {
        unavailable(
            &format!("The macOS sandbox is unavailable: {error}"),
            "Restore the system sandbox and restart Goblins. Only an explicit full access grant permits running outside the sandbox",
        )
    })
}

struct Profile {
    text: String,
    args: Vec<String>,
}

impl Profile {
    fn new(network: SandboxNetwork) -> Self {
        let mut text = BASE.to_owned();
        if network == SandboxNetwork::Shared {
            text.push_str(r#"(allow network-outbound (remote ip))
(allow network-bind network-inbound (local ip))
(allow mach-lookup (global-name "com.apple.trustd") (global-name "com.apple.trustd.agent") (global-name "com.apple.system.opendirectoryd.libinfo"))
"#);
        }
        Self {
            text,
            args: Vec::new(),
        }
    }

    fn rule(&mut self, action: &str, filter: &str, path: &Path) -> Result<()> {
        let path = path
            .to_str()
            .ok_or_else(|| HarnessError::Invalid("macOS sandbox paths must be UTF-8".into()))?;
        let name = format!("PATH_{}", self.args.len() / 2);
        self.args.extend(["-D".into(), format!("{name}={path}")]);
        self.text
            .push_str(&format!("({action} ({filter} (param \"{name}\")))\n"));
        Ok(())
    }

    fn writable(&mut self, path: &Path) -> Result<()> {
        self.rule("allow file-read* file-write*", "subpath", path)?;
        self.rule("deny file-write-unlink", "literal", path)
    }

    fn project(&mut self, cwd: &Path, is_writable: bool) -> Result<()> {
        if cwd.canonicalize()? != cwd {
            return Err(HarnessError::Invalid(
                "the project path changed before launch".into(),
            ));
        }
        self.rule(
            "allow file-read* file-map-executable process-exec",
            "subpath",
            cwd,
        )?;
        if is_writable {
            self.writable(cwd)?;
        }
        let git = cwd.join(".git");
        if git.is_symlink() {
            return Err(HarnessError::Invalid(
                "a project whose .git is a link cannot run in the sandbox".into(),
            ));
        }
        self.rule("deny file-write*", "subpath", &git)
    }
}

pub(super) fn prepare(
    d: &LaunchDescriptor,
    provider_args: Vec<String>,
    generated: &[PathBuf],
    readable: &[PathBuf],
    home: Option<&Path>,
    tools: &ToolMounts,
    writable_sessions: Option<&Path>,
) -> Result<SandboxedCommand> {
    let executable = trusted_program(Path::new(PROGRAM))?;
    let mut profile = Profile::new(d.options.sandbox.network);
    profile.project(
        &d.cwd,
        d.options.sandbox.mode == SandboxMode::ProjectWrite && !d.options.restricted_review,
    )?;
    let sessions = d
        .pi_session_file
        .parent()
        .ok_or_else(|| HarnessError::Invalid("the chat needs a state folder".into()))?;
    if let Some(sessions) = writable_sessions {
        profile.writable(&sessions.canonicalize()?)?;
    }
    let home = match home {
        Some(path) => path.to_owned(),
        None => sessions.with_file_name("home"),
    };
    crate::controller::private_dir(&home)?;
    let home = home.canonicalize()?;
    profile.writable(&home)?;
    let temp = home.join("tmp");
    crate::controller::private_dir(&temp)?;
    for path in readable.iter().chain(&tools.folders) {
        profile.rule(
            "allow file-read* file-map-executable process-exec",
            "subpath",
            path,
        )?;
    }
    for path in &tools.hidden {
        profile.rule(
            "deny file-read* file-map-executable process-exec",
            "subpath",
            path,
        )?;
    }
    for path in std::iter::once(&d.executable)
        .chain(d.options.mcp_bridge.iter().map(|bridge| &bridge.command))
    {
        profile.rule(
            "allow file-read* file-map-executable process-exec",
            "literal",
            path,
        )?;
    }
    for path in generated
        .iter()
        .chain(&d.options.claude_mcp_config)
        .chain(d.attachments.iter().map(|file| &file.source))
    {
        let file = path.canonicalize()?;
        profile.rule("allow file-read*", "literal", &file)?;
        profile.rule("deny file-write*", "literal", &file)?;
    }
    let mut environment = BTreeMap::new();
    let inherited: &[&str] = &crate::child_process::BASE_ENVIRONMENT;
    let names: Vec<_> = match d.environment.mode {
        EnvironmentMode::InheritCore => inherited.to_vec(),
        EnvironmentMode::Allowlist => d.environment.inherit.iter().map(String::as_str).collect(),
    };
    for name in names {
        if let Ok(value) = std::env::var(name) {
            environment.insert(name.to_owned(), value);
        }
    }
    environment.extend(d.environment.set.clone());
    for name in &d.environment.unset {
        environment.remove(name);
    }
    for name in OWNER_VARIABLES.into_iter().chain(SANDBOX_OWNED_VARIABLES) {
        environment.remove(name);
    }
    for (name, path) in &tools.variables {
        environment.insert(name.clone(), path.to_string_lossy().into_owned());
    }
    let path = tools
        .bins
        .iter()
        .map(|folder| folder.to_string_lossy().into_owned())
        .chain(std::iter::once("/usr/bin:/bin:/usr/sbin:/sbin".into()))
        .collect::<Vec<_>>()
        .join(":");
    environment.insert("PATH".into(), path);
    for name in ["HOME", "CFFIXED_USER_HOME"] {
        environment.insert(name.into(), home.to_string_lossy().into_owned());
    }
    environment.insert("TMPDIR".into(), temp.to_string_lossy().into_owned());
    profile.args.extend([
        "-p".into(),
        profile.text,
        d.executable.to_string_lossy().into_owned(),
    ]);
    profile.args.extend(provider_args);
    Ok(SandboxedCommand {
        executable,
        args: profile.args,
        is_contained: true,
        is_terminal: d.interactive,
        options_end: 0,
        environment,
    })
}

#[cfg(target_os = "macos")]
impl SandboxedCommand {
    pub(crate) fn launcher(&self, variables: &[(&str, &str)]) -> Result<std::process::Command> {
        let mut command = crate::agents::agent_process(trusted_program(&self.executable)?);
        command.env_clear().args(&self.args);
        for (name, value) in &self.environment {
            if crate::child_process::steers_the_loader(name) {
                return Err(HarnessError::Invalid(format!(
                    "invalid sandbox variable {name}"
                )));
            }
            command.env(name, value);
        }
        for &(name, value) in variables {
            if crate::child_process::steers_the_loader(name)
                || SANDBOX_OWNED_VARIABLES.contains(&name)
                || name == "CFFIXED_USER_HOME"
            {
                return Err(HarnessError::Invalid(format!(
                    "invalid sandbox variable {name}"
                )));
            }
            command.env(name, value);
        }
        Ok(command)
    }
}
