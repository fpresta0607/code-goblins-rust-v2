use anyhow::{Context, Result};
use std::{
    net::Ipv4Addr,
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, UnixStream},
    task::JoinSet,
};

use super::{
    install::PROGRAM,
    sandbox::{CHROMIUM, PROFILE},
};
use crate::agents::async_agent_process;

pub const INTERNAL_COMMAND: &str = "internal-browser-relay";
pub(super) const RELAY_PORT: u16 = 1080;
pub(super) const PROXY_SOCKET: &str = "/proxy.sock";
const MAX_CONNECTIONS: usize = 256;

#[derive(Clone, Debug)]
pub struct Relay {
    pub(super) program: PathBuf,
    pub(super) arguments: Vec<String>,
}

impl Relay {
    pub fn of_this_program() -> Self {
        Self {
            program: std::env::current_exe().unwrap_or_default(),
            arguments: vec![INTERNAL_COMMAND.into()],
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn new(program: impl Into<PathBuf>, arguments: Vec<String>) -> Self {
        Self {
            program: program.into(),
            arguments,
        }
    }
}

fn inherited_pipe(descriptor: i32, access: i32) -> bool {
    let flags = unsafe { libc::fcntl(descriptor, libc::F_GETFL) };
    flags >= 0
        && flags & libc::O_ACCMODE == access
        && std::fs::metadata(format!("/proc/self/fd/{descriptor}"))
            .is_ok_and(|metadata| metadata.file_type().is_fifo())
}

pub async fn run() -> Result<i32> {
    anyhow::ensure!(
        inherited_pipe(3, libc::O_RDONLY)
            && inherited_pipe(4, libc::O_WRONLY)
            && std::fs::symlink_metadata(PROXY_SOCKET)
                .is_ok_and(|metadata| metadata.file_type().is_socket())
            && unsafe { libc::prctl(libc::PR_GET_NO_NEW_PRIVS, 0, 0, 0, 0) } == 1,
        "the browser relay requires its sandbox"
    );
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, RELAY_PORT)).await?;
    let mut browser = async_agent_process(Path::new(CHROMIUM).join(PROGRAM));
    browser
        .args([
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
        ])
        .args([
            format!("--proxy-server=socks5://127.0.0.254:{RELAY_PORT}"),
            format!("--user-data-dir={PROFILE}"),
        ])
        .env_clear()
        .env("HOME", PROFILE)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let mut browser = browser.spawn().context("start the browser")?;
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            status = browser.wait() => {
                return Ok(status?.code().unwrap_or(1));
            }
            accepted = listener.accept(), if connections.len() < MAX_CONNECTIONS => {
                let Ok((mut browser_side, _)) = accepted else { continue };
                connections.spawn(async move {
                    if let Ok(mut engine_side) = UnixStream::connect(PROXY_SOCKET).await {
                        let _ = copy_bidirectional(&mut browser_side, &mut engine_side).await;
                    }
                });
            }
            _ = connections.join_next(), if !connections.is_empty() => {}
        }
    }
}
