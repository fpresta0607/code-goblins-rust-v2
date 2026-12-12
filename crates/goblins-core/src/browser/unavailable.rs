use std::{io, os::fd::OwnedFd, path::Path};

use super::InstallStatus;

pub struct Relay;

impl Relay {
    pub fn of_this_program() -> Self {
        Self
    }
}

pub async fn run_relay() -> anyhow::Result<i32> {
    anyhow::bail!("{}", InstallStatus::SandboxUnavailable.detail())
}

#[derive(Default)]
pub(super) struct BrowserSandbox;

impl BrowserSandbox {
    pub(super) async fn ready(&self) -> Option<Self> {
        None
    }

    pub(super) fn launch(
        &self,
        _folder: &Path,
        _proxy_socket: &Path,
        _relay: &Relay,
        _pipes: [&OwnedFd; 2],
    ) -> io::Result<tokio::process::Child> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            InstallStatus::SandboxUnavailable.detail().to_owned(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::Chromium;

    #[tokio::test]
    async fn previews_and_the_relay_are_unavailable_outside_linux() {
        let directory = tempfile::tempdir().unwrap();
        let chromium = Chromium::new(directory.path());

        let Err(error) = chromium.lease("atlas").await else {
            panic!("a browser started without a sandbox");
        };

        assert_eq!(
            error.to_string(),
            InstallStatus::SandboxUnavailable.detail()
        );
        assert_eq!(chromium.status().await, InstallStatus::SandboxUnavailable);
        assert_eq!(chromium.install().await, InstallStatus::SandboxUnavailable);
        assert_eq!(
            run_relay().await.unwrap_err().to_string(),
            InstallStatus::SandboxUnavailable.detail()
        );
    }
}
