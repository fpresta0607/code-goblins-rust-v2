pub mod cdp;

pub use cdp::{Cdp, Event};

use anyhow::{Context, Result, bail};
use serde_json::json;
use std::{
    os::fd::{AsRawFd, OwnedFd},
    path::PathBuf,
    process::Stdio,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::net::unix::pipe;

pub const CHROMIUM_VARIABLE: &str = "GOBLINS_CHROMIUM";
pub const NOT_INSTALLED: &str =
    "no browser is set up for Goblins; set GOBLINS_CHROMIUM to a Chromium headless shell";
const IDLE_STOP: Duration = Duration::from_secs(60);
const START_LIMIT: Duration = Duration::from_secs(20);
const UNREACHABLE_PROXY: &str = "--proxy-server=http://127.0.0.1:9";
// Chromium sends loopback and link-local addresses around any proxy unless
// told otherwise; only this machine's loopback may skip the unreachable one.
const ONLY_LOOPBACK_DIRECT: &str = "--proxy-bypass-list=<-loopback>;127.0.0.1;[::1]";
const PIPE_IN: i32 = 3;
const PIPE_OUT: i32 = 4;

struct Running {
    child: tokio::process::Child,
    cdp: Arc<Cdp>,
    _profile: tempfile::TempDir,
}

pub struct Chromium {
    executable: Option<PathBuf>,
    running: tokio::sync::Mutex<Option<Running>>,
    leases: Mutex<Leases>,
    leased: tokio::sync::Notify,
}

#[derive(Default)]
struct Leases {
    held: usize,
    generation: u64,
}

pub struct Lease {
    chromium: Arc<Chromium>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        let generation = {
            let mut leases = self
                .chromium
                .leases
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            leases.held -= 1;
            leases.generation += 1;
            if leases.held > 0 {
                return;
            }
            leases.generation
        };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let chromium = self.chromium.clone();
        runtime.spawn(async move {
            let _ = tokio::time::timeout(IDLE_STOP, chromium.leased.notified()).await;
            chromium.stop_if_idle(generation).await;
        });
    }
}

static STARTS: AtomicU64 = AtomicU64::new(0);

impl Chromium {
    pub fn new(executable: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            executable,
            running: tokio::sync::Mutex::new(None),
            leases: Mutex::new(Leases::default()),
            leased: tokio::sync::Notify::new(),
        })
    }

    pub fn from_environment() -> Arc<Self> {
        Self::new(std::env::var_os(CHROMIUM_VARIABLE).map(PathBuf::from))
    }

    pub fn is_installed(&self) -> bool {
        self.executable.is_some()
    }

    pub async fn lease(self: &Arc<Self>) -> Result<(Arc<Cdp>, Lease)> {
        {
            let mut leases = self.leases.lock().unwrap_or_else(PoisonError::into_inner);
            leases.held += 1;
            leases.generation += 1;
        }
        self.leased.notify_waiters();
        let lease = Lease {
            chromium: self.clone(),
        };
        let mut running = self.running.lock().await;
        if let Some(current) = running.as_mut()
            && !current.cdp.is_closed()
            && current.child.try_wait()?.is_none()
        {
            return Ok((current.cdp.clone(), lease));
        }
        *running = None;
        let started = self.start().await?;
        let cdp = started.cdp.clone();
        *running = Some(started);
        Ok((cdp, lease))
    }

    async fn stop_if_idle(&self, generation: u64) {
        let is_idle = {
            let leases = self.leases.lock().unwrap_or_else(PoisonError::into_inner);
            leases.held == 0 && leases.generation == generation
        };
        if is_idle && let Some(mut stopped) = self.running.lock().await.take() {
            let _ = stopped.child.kill().await;
        }
    }

    async fn start(&self) -> Result<Running> {
        let Some(executable) = &self.executable else {
            bail!(NOT_INSTALLED);
        };
        let profile = tempfile::Builder::new()
            .prefix(&format!(
                "goblins-browser-{}-",
                STARTS.fetch_add(1, Ordering::Relaxed)
            ))
            .tempdir()?;
        let (browser_reads, engine_writes) = std::io::pipe()?;
        let (engine_reads, browser_writes) = std::io::pipe()?;
        let child_in = OwnedFd::from(browser_reads);
        let child_out = OwnedFd::from(browser_writes);
        let mut command = crate::agents::async_agent_process(executable);
        command
            .args([
                "--headless",
                "--remote-debugging-pipe",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-default-apps",
                "--disable-extensions",
                "--disable-sync",
                "--hide-scrollbars",
                "--mute-audio",
                "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
                UNREACHABLE_PROXY,
                ONLY_LOOPBACK_DIRECT,
            ])
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let (read_end, write_end) = (child_in.as_raw_fd(), child_out.as_raw_fd());
        unsafe {
            command.pre_exec(move || {
                let read_copy = libc::fcntl(read_end, libc::F_DUPFD, 10);
                let write_copy = libc::fcntl(write_end, libc::F_DUPFD, 10);
                if read_copy < 0
                    || write_copy < 0
                    || libc::dup2(read_copy, PIPE_IN) < 0
                    || libc::dup2(write_copy, PIPE_OUT) < 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                libc::close(read_copy);
                libc::close(write_copy);
                Ok(())
            });
        }
        let child = command
            .spawn()
            .with_context(|| format!("start the browser at {}", executable.display()))?;
        drop((child_in, child_out));
        let cdp = Cdp::new(
            pipe::Receiver::from_owned_fd(OwnedFd::from(engine_reads))?,
            pipe::Sender::from_owned_fd(OwnedFd::from(engine_writes))?,
        );
        let mut running = Running {
            child,
            cdp,
            _profile: profile,
        };
        let ready = tokio::time::timeout(START_LIMIT, async {
            running
                .cdp
                .call("Browser.getVersion", json!({}), None)
                .await?;
            running
                .cdp
                .call("Target.setDiscoverTargets", json!({"discover": true}), None)
                .await
        })
        .await;
        match ready {
            Ok(Ok(_)) => Ok(running),
            Ok(Err(error)) => {
                let _ = running.child.kill().await;
                Err(error).context("the browser did not start")
            }
            Err(_) => {
                let _ = running.child.kill().await;
                bail!("the browser did not start in time")
            }
        }
    }
}
