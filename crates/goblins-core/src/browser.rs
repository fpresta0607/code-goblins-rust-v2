pub mod cdp;
mod install;
mod proxy;
#[cfg(target_os = "linux")]
mod relay;
#[cfg(target_os = "linux")]
mod sandbox;
#[cfg(target_os = "linux")]
mod seccomp;
#[cfg(not(target_os = "linux"))]
mod unavailable;

pub use cdp::{Cdp, Event};
pub use install::{ChromiumRelease, InstallStatus, PINNED_CHROMIUM};
pub use proxy::Permit;
#[cfg(target_os = "linux")]
pub use relay::{Relay, run as run_relay};
#[cfg(not(target_os = "linux"))]
pub use unavailable::{Relay, run_relay};

use crate::agents::{Fetch, HttpsFetch};
use install::{Install, PROGRAM, Problem};
use proxy::{IDLE_LIMIT, Proxy};
#[cfg(target_os = "linux")]
use sandbox::BrowserSandbox;
#[cfg(not(target_os = "linux"))]
use unavailable::BrowserSandbox;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr},
    os::fd::OwnedFd,
    path::Path,
    sync::{Arc, Mutex, PoisonError, Weak},
    time::Duration,
};
use tokio::net::unix::pipe;

pub const INTERNAL_COMMAND: &str = "internal-browser-relay";
const RELAY_PORT: u16 = 1080;
const MAX_PROJECTS: usize = 4;
const START_LIMIT: Duration = Duration::from_secs(20);

struct ProjectBrowser {
    running: Weak<Running>,
    stopped: tokio::sync::watch::Receiver<bool>,
}

struct Running {
    _lifetime: tokio::sync::oneshot::Sender<()>,
    cdp: Arc<Cdp>,
    proxy: Proxy,
}

pub struct Chromium {
    install: Install,
    sandbox: BrowserSandbox,
    relay: Relay,
    install_gate: tokio::sync::RwLock<()>,
    last_failure: Mutex<Option<InstallStatus>>,
    running: tokio::sync::Mutex<BTreeMap<String, ProjectBrowser>>,
}

pub struct Lease {
    running: Arc<Running>,
}

impl Lease {
    pub fn context_parameters(&self) -> Value {
        json!({
            "disposeOnDetach": true,
            "proxyServer": format!("socks5://127.0.0.1:{RELAY_PORT}"),
            "proxyBypassList": "<-loopback>",
        })
    }

    pub(crate) fn allow_site(&self, address: &str, listeners: &[u64]) -> Result<Permit> {
        let url = crate::sites::loopback_address(address)?;
        let ip = match url.host() {
            Some(url::Host::Ipv4(ip)) => IpAddr::V4(ip),
            Some(url::Host::Ipv6(ip)) => IpAddr::V6(ip),
            _ => bail!("a discovered site must have a numeric address"),
        };
        let address = SocketAddr::new(ip, url.port().context("a discovered site has no port")?);
        anyhow::ensure!(!listeners.is_empty(), "the local site stopped");
        self.running.proxy.allow(address, listeners)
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
        if cfg!(target_os = "linux")
            && let Err(error) = proxy::remove_abandoned()
        {
            eprintln!("clean up browser proxy folders: {error}");
        }
        Arc::new(Self {
            install: Install::new(state_dir, release, fetch),
            sandbox: BrowserSandbox::default(),
            relay,
            install_gate: tokio::sync::RwLock::new(()),
            last_failure: Mutex::new(None),
            running: tokio::sync::Mutex::default(),
        })
    }

    #[cfg(feature = "test-support")]
    pub fn install_gate(&self) -> &tokio::sync::RwLock<()> {
        &self.install_gate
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
        let _guard = self.install_gate.write().await;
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

    pub async fn lease(&self, project: &str) -> Result<(Arc<Cdp>, Lease)> {
        let mut projects = self.running.lock().await;
        for (name, browser) in projects.iter_mut() {
            if let Some(running) = browser.running.upgrade()
                && !running.cdp.is_closed()
            {
                if name == project {
                    return Ok((running.cdp.clone(), Lease { running }));
                }
                continue;
            }
            browser
                .stopped
                .wait_for(|stopped| *stopped)
                .await
                .context("the browser sandbox did not stop")?;
        }
        projects.retain(|_, browser| !*browser.stopped.borrow());
        if projects.len() >= MAX_PROJECTS {
            bail!("Close a project browser first. Four are open.");
        }
        let (running, browser) = self.start().await?;
        projects.insert(project.to_owned(), browser);
        Ok((running.cdp.clone(), Lease { running }))
    }

    async fn start(&self) -> Result<(Arc<Running>, ProjectBrowser)> {
        let _guard = self
            .install_gate
            .try_read()
            .map_err(|_| anyhow::anyhow!(InstallStatus::Installing.detail()))?;
        let sandbox = self
            .sandbox
            .ready()
            .await
            .context(InstallStatus::SandboxUnavailable.detail())?;
        let status = self.installed_status().await;
        if status != InstallStatus::Ready {
            bail!(status.detail().to_owned());
        }
        let proxy = Proxy::new(IDLE_LIMIT)?;
        let (browser_reads, engine_writes) = std::io::pipe()?;
        let (engine_reads, browser_writes) = std::io::pipe()?;
        let child_in = OwnedFd::from(browser_reads);
        let child_out = OwnedFd::from(browser_writes);
        let mut child = sandbox
            .launch(
                &self.install.folder(),
                &proxy.path,
                &self.relay,
                [&child_in, &child_out],
            )
            .context("start the sandboxed browser")?;
        drop((child_in, child_out));
        let cdp = Cdp::new(
            pipe::Receiver::from_owned_fd(OwnedFd::from(engine_reads))?,
            pipe::Sender::from_owned_fd(OwnedFd::from(engine_writes))?,
        );
        let ready = tokio::time::timeout(START_LIMIT, async {
            cdp.call("Browser.getVersion", json!({}), None).await?;
            cdp.call("Target.setDiscoverTargets", json!({"discover": true}), None)
                .await
        })
        .await;
        match ready {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                child.kill().await?;
                return Err(error).context("the browser did not start");
            }
            Err(_) => {
                child.kill().await?;
                bail!("the browser did not start in time")
            }
        }
        let (lifetime, released) = tokio::sync::oneshot::channel();
        let (finished, stopped) = tokio::sync::watch::channel(false);
        let running = Arc::new(Running {
            _lifetime: lifetime,
            cdp: cdp.clone(),
            proxy,
        });
        tokio::spawn(async move {
            tokio::select! {
                _ = released => {}
                _ = cdp.closed() => {}
            }
            let signal = child.start_kill();
            wait_for_exit(&mut child, signal, finished).await;
        });
        let browser = ProjectBrowser {
            running: Arc::downgrade(&running),
            stopped,
        };
        Ok((running, browser))
    }
}

async fn wait_for_exit(
    child: &mut tokio::process::Child,
    signal: std::io::Result<()>,
    finished: tokio::sync::watch::Sender<bool>,
) {
    if let Err(error) = signal {
        eprintln!("stop browser sandbox: {error}");
    }
    match child.wait().await {
        Ok(_) => {
            finished.send_replace(true);
        }
        Err(error) => eprintln!("wait for browser sandbox: {error}"),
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
    async fn a_missing_sandbox_refuses_a_lease_even_before_installation() {
        let directory = tempfile::tempdir().unwrap();
        let mut chromium = Chromium::new(directory.path());
        Arc::get_mut(&mut chromium).unwrap().sandbox.bwrap = directory.path().join("missing");

        let Err(error) = chromium.lease("atlas").await else {
            panic!("a preview started without a sandbox");
        };

        assert_eq!(
            error.to_string(),
            InstallStatus::SandboxUnavailable.detail()
        );
        assert_eq!(chromium.status().await, InstallStatus::SandboxUnavailable);
        assert_eq!(chromium.install().await, InstallStatus::SandboxUnavailable);
    }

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
        let Err(error) = chromium.lease("atlas").await else {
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
