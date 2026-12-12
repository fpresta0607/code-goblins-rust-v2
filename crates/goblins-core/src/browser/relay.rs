use crate::agents::async_agent_process;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use std::{
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, UnixStream},
    task::JoinSet,
};

pub const INTERNAL_COMMAND: &str = "internal-browser-relay";
pub(super) const RELAY_PORT: u16 = 1080;
pub(super) const NO_LEASE_SLOT: u8 = 254;
pub(super) const PROXY_DIRECTORY: &str = "/proxy";
pub(super) const RELAY_VARIABLE: &str = "GOBLINS_BROWSER_RELAY";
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

#[derive(Serialize, Deserialize)]
pub(super) struct Launch {
    pub(super) program: String,
    pub(super) arguments: Vec<String>,
}

pub async fn run() -> Result<i32> {
    let launch: Launch = serde_json::from_str(
        &std::env::var(RELAY_VARIABLE)
            .context("the browser relay was started without its launch")?,
    )?;
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, RELAY_PORT)).await?;
    let mut browser = async_agent_process(&launch.program);
    browser
        .args(&launch.arguments)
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
                let Ok(IpAddr::V4(destination)) = browser_side.local_addr().map(|local| local.ip()) else {
                    continue;
                };
                let socket = Path::new(PROXY_DIRECTORY).join(format!("{}.sock", destination.octets()[3]));
                connections.spawn(async move {
                    if let Ok(mut engine_side) = UnixStream::connect(socket).await {
                        let _ = copy_bidirectional(&mut browser_side, &mut engine_side).await;
                    }
                });
            }
            _ = connections.join_next(), if !connections.is_empty() => {}
        }
    }
}
