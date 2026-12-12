pub mod cdp;
mod install;
mod proxy;
mod relay;
mod sandbox;
mod seccomp;

pub use cdp::{Cdp, Event};
pub use install::{ChromiumRelease, InstallStatus, PINNED_CHROMIUM};
pub use proxy::Permit;
pub use relay::{INTERNAL_COMMAND, Relay, run as run_relay};

use crate::agents::{Fetch, HttpsFetch};
use install::{Install, PROGRAM, Problem};
use proxy::{IDLE_LIMIT, Proxy, Slot};
use relay::{NO_LEASE_SLOT, RELAY_PORT};
use sandbox::{BrowserSandbox, CHROMIUM, PROFILE};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    net::{IpAddr, SocketAddr},
    os::fd::OwnedFd,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tokio::net::unix::pipe;

const IDLE_STOP: Duration = Duration::from_secs(60);
const START_LIMIT: Duration = Duration::from_secs(20);

struct Running {
    child: tokio::process::Child,
    cdp: Arc<Cdp>,
    proxy: Arc<Proxy>,
}

pub struct Chromium {
    install: Install,
    sandbox: BrowserSandbox,
    relay: Relay,
    install_gate: tokio::sync::RwLock<()>,
    last_failure: Mutex<Option<InstallStatus>>,
    running: tokio::sync::Mutex<Option<Running>>,
    leases: Mutex<Leases>,
    leased: tokio::sync::Notify,
}

#[derive(Default)]
struct Leases {
    held: usize,
    generation: u64,
}

struct Hold {
    chromium: Arc<Chromium>,
}

impl Hold {
    fn new(chromium: &Arc<Chromium>) -> Self {
        {
            let mut leases = chromium
                .leases
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            leases.held += 1;
            leases.generation += 1;
        }
        chromium.leased.notify_waiters();
        Self {
            chromium: chromium.clone(),
        }
    }
}

impl Drop for Hold {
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

pub struct Lease {
    slot: Slot,
    _hold: Hold,
}

impl Lease {
    pub fn context_parameters(&self) -> Value {
        json!({
            "disposeOnDetach": true,
            "proxyServer": self.slot.server(),
            "proxyBypassList": "<-loopback>",
        })
    }

    pub(crate) fn allow_site(&self, address: &str) -> Result<Permit> {
        let url = crate::sites::loopback_address(address)?;
        let ip = match url.host() {
            Some(url::Host::Ipv4(ip)) => IpAddr::V4(ip),
            Some(url::Host::Ipv6(ip)) => IpAddr::V6(ip),
            _ => bail!("a discovered site must have a numeric address"),
        };
        let address = SocketAddr::new(ip, url.port().context("a discovered site has no port")?);
        Ok(self.slot.allow(address))
    }
}

impl Chromium {
    pub fn new(state_dir: &Path) -> Arc<Self> {
        Self::open(
            state_dir,
            PINNED_CHROMIUM,
            Arc::new(HttpsFetch),
            Relay::of_this_program(),
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_source(
        state_dir: &Path,
        release: ChromiumRelease,
        fetch: Arc<dyn Fetch>,
        relay: Relay,
    ) -> Arc<Self> {
        Self::open(state_dir, release, fetch, relay)
    }

    fn open(
        state_dir: &Path,
        release: ChromiumRelease,
        fetch: Arc<dyn Fetch>,
        relay: Relay,
    ) -> Arc<Self> {
        Arc::new(Self {
            install: Install::new(state_dir, release, fetch),
            sandbox: BrowserSandbox::default(),
            relay,
            install_gate: tokio::sync::RwLock::new(()),
            last_failure: Mutex::new(None),
            running: tokio::sync::Mutex::new(None),
            leases: Mutex::default(),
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
        *failure = (!matches!(status, InstallStatus::Ready | InstallStatus::Installing))
            .then(|| status.clone());
        status
    }

    pub async fn lease(self: &Arc<Self>) -> Result<(Arc<Cdp>, Lease)> {
        let hold = Hold::new(self);
        let mut running = self.running.lock().await;
        let alive = match running.as_mut() {
            Some(current) => !current.cdp.is_closed() && current.child.try_wait()?.is_none(),
            None => false,
        };
        if !alive {
            *running = None;
            *running = Some(self.start().await?);
        }
        let current = running.as_ref().context("the browser is not running")?;
        let slot = current.proxy.open()?;
        Ok((current.cdp.clone(), Lease { slot, _hold: hold }))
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
        let proxy = Proxy::new(IDLE_LIMIT)?;
        let (browser_reads, engine_writes) = std::io::pipe()?;
        let (engine_reads, browser_writes) = std::io::pipe()?;
        let child_in = OwnedFd::from(browser_reads);
        let child_out = OwnedFd::from(browser_writes);
        let browser_arguments: Vec<String> = [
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
        ]
        .into_iter()
        .map(str::to_owned)
        .chain([
            format!("--proxy-server=socks5://127.0.0.{NO_LEASE_SLOT}:{RELAY_PORT}"),
            format!("--user-data-dir={PROFILE}"),
        ])
        .collect();
        let child = sandbox
            .launch(
                &self.install.folder(),
                proxy.directory(),
                &self.relay,
                &Path::new(CHROMIUM).join(PROGRAM),
                &browser_arguments,
                [&child_in, &child_out],
            )
            .context("start the sandboxed browser")?;
        drop((child_in, child_out));
        let cdp = Cdp::new(
            pipe::Receiver::from_owned_fd(OwnedFd::from(engine_reads))?,
            pipe::Sender::from_owned_fd(OwnedFd::from(engine_writes))?,
        );
        let mut running = Running { child, cdp, proxy };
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
    InstallStatus::Failed(
        error
            .downcast::<Problem>()
            .unwrap_or(Problem::Other)
            .to_string(),
    )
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
        fs::set_permissions(
            directory.path().join("browser"),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        let digest = crate::agents::tree_digest(&installed).unwrap();
        let mut chromium = Chromium::with_source(
            directory.path(),
            ChromiumRelease {
                install_sha256: digest.leak(),
                ..PINNED_CHROMIUM
            },
            Arc::new(HttpsFetch),
            Relay::new("/nonexistent", Vec::new()),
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
