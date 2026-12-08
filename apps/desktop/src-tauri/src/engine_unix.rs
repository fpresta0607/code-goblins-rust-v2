//! Linux and macOS: the engine is a bundled native binary on this machine.
use crate::{connection, record};
use std::{
    env,
    fs::{self, OpenOptions},
    os::unix::{fs::{MetadataExt, OpenOptionsExt, PermissionsExt}, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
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
    let home = env::var_os("HOME").map(PathBuf::from).ok_or("HOME is missing")?;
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

fn herdr() -> connection::Result<PathBuf> {
    if let Some(path) = env::var_os("GOBLINS_HC") {
        return executable(Path::new(&path));
    }
    let home = home_dir()?;
    for path in [
        home.join(".local/bin/hc"),
        home.join(".cargo/bin/hc"),
        PathBuf::from("/opt/homebrew/bin/hc"),
        PathBuf::from("/usr/local/bin/hc"),
        PathBuf::from("/usr/bin/hc"),
    ] {
        if let Ok(path) = executable(&path) {
            return Ok(path);
        }
    }
    Err("install pinned Herdr Core 0.1.23 or set GOBLINS_HC".into())
}

impl Engine {
    pub fn locate(resources: PathBuf) -> connection::Result<Self> {
        let home = home_dir()?;
        let state = env::var_os("GOBLINS_STATE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/state/goblins-v2"));
        Ok(Self { state, resources })
    }

    pub fn start_or_connect(&self, start: bool) -> connection::Result<Url> {
        let (state, resources) = (self.state.as_path(), self.resources.as_path());
        if let Ok(url) = record::connect(state) {
            return Ok(url);
        }
        if !start {
            return Err("controller not connected; use Workshop > Start local engine or Reconnect".into());
        }
        record::private_state(state, true)?;
        // A stale or ambiguous instance is not authority to launch another one.
        if fs::symlink_metadata(state.join("connection.json")).is_ok() {
            return Err("existing controller record could not be verified; inspect with the CLI before retrying".into());
        }
        let binary = executable(&resources.join("runtime/goblinsd"))?;
        let ui = resources.join("runtime/web").canonicalize()?;
        if !ui.join("index.html").is_file() {
            return Err("installed Home assets are missing".into());
        }
        let hc = herdr()?;
        let log = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(state.join("desktop-engine.log"))?;
        let metadata = log.metadata()?;
        // SAFETY: geteuid has no arguments.
        if !metadata.is_file() || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.mode() & 0o077 != 0
        {
            return Err("engine log is not a private regular file".into());
        }
        let stderr = log.try_clone()?;
        let mut child = Command::new(binary)
            .arg("--state-dir").arg(state)
            .arg("serve")
            .arg("--hc").arg(hc)
            .arg("--ui-dist").arg(ui)
            .arg("--listen").arg("127.0.0.1:0")
            .stdin(Stdio::null()).stdout(Stdio::from(log)).stderr(Stdio::from(stderr))
            .process_group(0)
            .spawn()?;
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if child.try_wait()?.is_some() {
                return Err("engine exited; inspect the private desktop-engine.log".into());
            }
            if let Ok(url) = record::connect(state) {
                thread::spawn(move || { let _ = child.wait(); });
                return Ok(url);
            }
            thread::sleep(Duration::from_millis(200));
        }
        // Never kill or relaunch on timeout. Reconcile the possible live child.
        thread::spawn(move || { let _ = child.wait(); });
        Err("engine startup not confirmed; reconnect or inspect private diagnostics before trying again".into())
    }

    /// The controller is this user's own process here and outlives the shell.
    pub fn shell_exited(&self) {}
}
