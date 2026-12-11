pub mod cdp;
mod install;
mod proxy;
mod sandbox;

pub use cdp::{Cdp, Event};
pub use install::{ChromiumRelease, InstallStatus, PINNED_CHROMIUM};

use crate::agents::{Fetch, HttpsFetch, plain_words};
use install::{Install, PROGRAM};
use proxy::LocalProxy;
use sandbox::{BrowserSandbox, CHROMIUM, PROFILE};

use anyhow::{Context, Result, bail};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    net::{IpAddr, SocketAddr},
    os::fd::{AsRawFd, OwnedFd},
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tokio::net::unix::pipe;

const IDLE_STOP: Duration = Duration::from_secs(60);
const START_LIMIT: Duration = Duration::from_secs(20);
const PIPE_IN: i32 = 3;
const PIPE_OUT: i32 = 4;

struct Running {
    child: tokio::process::Child,
    cdp: Arc<Cdp>,
    _profile: tempfile::TempDir,
    _proxy: LocalProxy,
}

pub struct Chromium {
    install: Install,
    sandbox: BrowserSandbox,
    install_gate: tokio::sync::RwLock<()>,
    last_failure: Mutex<Option<InstallStatus>>,
    running: tokio::sync::Mutex<Option<Running>>,
    leases: Arc<Mutex<Leases>>,
    leased: tokio::sync::Notify,
}

#[derive(Default)]
struct Leases {
    held: usize,
    generation: u64,
    destinations: BTreeMap<SocketAddr, usize>,
}

pub struct Lease {
    chromium: Arc<Chromium>,
    addresses: Mutex<BTreeSet<SocketAddr>>,
}

impl Lease {
    pub(crate) fn allow_site(&self, address: &str) -> Result<()> {
        let url = crate::sites::loopback_address(address)?;
        let ip = match url.host() {
            Some(url::Host::Ipv4(ip)) => IpAddr::V4(ip),
            Some(url::Host::Ipv6(ip)) => IpAddr::V6(ip),
            _ => bail!("a discovered site must have a numeric address"),
        };
        let address = SocketAddr::new(ip, url.port().context("a discovered site has no port")?);
        let mut addresses = self
            .addresses
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if addresses.insert(address) {
            let mut leases = self
                .chromium
                .leases
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *leases.destinations.entry(address).or_default() += 1;
        }
        Ok(())
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let generation = {
            let mut leases = self
                .chromium
                .leases
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            for address in self
                .addresses
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
            {
                if let std::collections::btree_map::Entry::Occupied(mut entry) =
                    leases.destinations.entry(*address)
                {
                    *entry.get_mut() -= 1;
                    if *entry.get() == 0 {
                        entry.remove();
                    }
                }
            }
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

impl Chromium {
    pub fn new(state_dir: &Path) -> Arc<Self> {
        Self::with_source(state_dir, PINNED_CHROMIUM, Arc::new(HttpsFetch))
    }

    pub fn with_source(
        state_dir: &Path,
        release: ChromiumRelease,
        fetch: Arc<dyn Fetch>,
    ) -> Arc<Self> {
        Arc::new(Self {
            install: Install::new(state_dir, release, fetch),
            sandbox: BrowserSandbox::default(),
            install_gate: tokio::sync::RwLock::new(()),
            last_failure: Mutex::new(None),
            running: tokio::sync::Mutex::new(None),
            leases: Arc::default(),
            leased: tokio::sync::Notify::new(),
        })
    }

    pub fn version(&self) -> &'static str {
        self.install.release.version
    }

    pub fn is_installed(&self) -> bool {
        self.install.folder().join(PROGRAM).is_file()
    }

    pub async fn status(&self) -> InstallStatus {
        let Ok(_guard) = self.install_gate.try_read() else {
            return InstallStatus::Installing;
        };
        if self.sandbox.ready().await.is_none() {
            return InstallStatus::SandboxUnavailable;
        }
        self.installed_status().await
    }

    async fn installed_status(&self) -> InstallStatus {
        match self.install.verify().await {
            Ok(InstallStatus::Missing) => self
                .last_failure
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
                .unwrap_or(InstallStatus::Missing),
            Ok(status) => status,
            Err(error) => failed(error),
        }
    }

    pub async fn install(&self) -> InstallStatus {
        let Ok(_guard) = self.install_gate.try_write() else {
            return InstallStatus::Installing;
        };
        if self.sandbox.ready().await.is_none() {
            return InstallStatus::SandboxUnavailable;
        }
        self.install_if_needed().await
    }

    async fn install_if_needed(&self) -> InstallStatus {
        let status = match self.install.verify().await {
            Ok(InstallStatus::Ready) => InstallStatus::Ready,
            Ok(_) => self.install.download().await.unwrap_or_else(failed),
            Err(error) => failed(error),
        };
        let mut failure = self
            .last_failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *failure = (status != InstallStatus::Ready).then(|| status.clone());
        status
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
            addresses: Mutex::default(),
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
        let _guard = self
            .install_gate
            .try_read()
            .map_err(|_| anyhow::anyhow!(InstallStatus::Installing.detail()))?;
        let status = self.installed_status().await;
        if status != InstallStatus::Ready {
            bail!(status.detail().to_owned());
        }
        let sandbox = self
            .sandbox
            .ready()
            .await
            .context(InstallStatus::SandboxUnavailable.detail())?;
        let profile = tempfile::Builder::new()
            .prefix("profile-")
            .tempdir_in(&self.install.root)?;
        let proxy = LocalProxy::start(self.leases.clone()).await?;
        let (browser_reads, engine_writes) = std::io::pipe()?;
        let (engine_reads, browser_writes) = std::io::pipe()?;
        let child_in = OwnedFd::from(browser_reads);
        let child_out = OwnedFd::from(browser_writes);
        let mut command = sandbox.browser(
            &self.install.folder(),
            profile.path(),
            proxy.port,
            &Path::new(CHROMIUM).join(PROGRAM),
            &[
                "--headless",
                "--no-sandbox",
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
                "--proxy-bypass-list=<-loopback>",
                &format!("--proxy-server=socks5://127.0.0.1:{}", proxy.port),
                &format!("--user-data-dir={PROFILE}"),
            ],
        );
        command.stdout(Stdio::null()).stderr(Stdio::null());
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
        let child = command.spawn().context("start the sandboxed browser")?;
        drop((child_in, child_out));
        let cdp = Cdp::new(
            pipe::Receiver::from_owned_fd(OwnedFd::from(engine_reads))?,
            pipe::Sender::from_owned_fd(OwnedFd::from(engine_writes))?,
        );
        let mut running = Running {
            child,
            cdp,
            _profile: profile,
            _proxy: proxy,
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

fn failed(error: anyhow::Error) -> InstallStatus {
    InstallStatus::Failed(plain_words(&format!("{error:#}")))
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn a_verified_install_never_runs_without_bubblewrap() {
        let directory = tempfile::tempdir().unwrap();
        let installed = directory
            .path()
            .join("browser")
            .join(PINNED_CHROMIUM.version);
        let executable = installed.join(PROGRAM);
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::copy("/usr/bin/dash", &executable).unwrap();
        let digest = crate::agents::tree_digest(&installed).unwrap();
        let mut chromium = Chromium::with_source(
            directory.path(),
            ChromiumRelease {
                install_sha256: digest.leak(),
                ..PINNED_CHROMIUM
            },
            Arc::new(HttpsFetch),
        );
        Arc::get_mut(&mut chromium).unwrap().sandbox.bwrap = directory.path().join("missing");
        assert_eq!(
            chromium.install.verify().await.unwrap(),
            InstallStatus::Ready
        );

        assert_eq!(chromium.status().await, InstallStatus::SandboxUnavailable);
        let Err(error) = chromium.lease().await else {
            panic!("a browser started with no sandbox");
        };
        assert_eq!(
            error.to_string(),
            InstallStatus::SandboxUnavailable.detail()
        );
        assert_eq!(
            fs::read_dir(directory.path().join("browser"))
                .unwrap()
                .count(),
            1
        );
    }
}
