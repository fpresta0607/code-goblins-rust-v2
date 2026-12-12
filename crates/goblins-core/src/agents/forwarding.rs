use super::{AgentError, AgentService, Result};
use serde::Serialize;
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex, PoisonError},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Clone)]
pub enum SignInHost {
    Desktop,
    Headless(String),
    Wsl(String),
}

impl SignInHost {
    pub(super) fn detect() -> Self {
        if !cfg!(target_os = "linux") {
            return Self::Desktop;
        }
        let present = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        let is_wsl = present("WSL_DISTRO_NAME")
            || std::fs::read_to_string("/proc/sys/kernel/osrelease")
                .is_ok_and(|release| release.to_ascii_lowercase().contains("microsoft"));
        if !is_wsl && (present("DISPLAY") || present("WAYLAND_DISPLAY")) {
            return Self::Desktop;
        }
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname")
            .unwrap_or_default()
            .trim()
            .to_owned();
        if is_wsl {
            Self::Wsl(host)
        } else {
            Self::Headless(host)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Forward {
    attempt: Uuid,
    host: String,
    loopback: IpAddr,
    port: u16,
    is_wsl: bool,
}

pub(super) struct Attempt {
    pub agent: String,
    pub account: String,
    host: SignInHost,
    current: Mutex<Option<(Forward, CancellationToken)>>,
}

fn invalid() -> AgentError {
    AgentError::Invalid(
        "the sign-in callback needs a loopback address and a port from 1024 to 65535".into(),
    )
}

fn callback(link: &str) -> Result<Option<SocketAddr>> {
    let link = url::Url::parse(link).map_err(|_| invalid())?;
    let mut redirects = link.query_pairs().filter(|(key, _)| key == "redirect_uri");
    let Some((_, redirect)) = redirects.next() else {
        return Ok(None);
    };
    if redirects.next().is_some()
        || redirect.contains(['\\', '#', '\u{fffd}'])
        || redirect
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(invalid());
    }
    let url = url::Url::parse(&redirect).map_err(|_| invalid())?;
    let port = url
        .port()
        .filter(|port| *port >= 1024)
        .ok_or_else(invalid)?;
    let host = url.host_str().ok_or_else(invalid)?;
    let ip = match host {
        "localhost" | "127.0.0.1" => Ipv4Addr::LOCALHOST.into(),
        "[::1]" => Ipv6Addr::LOCALHOST.into(),
        _ => return Err(invalid()),
    };
    let origin = redirect
        .split_once("://")
        .map(|(_, rest)| rest.split(['/', '?']).next().unwrap_or_default());
    if !matches!(url.scheme(), "http" | "https")
        || !origin.is_some_and(|raw| raw.eq_ignore_ascii_case(&format!("{host}:{port}")))
    {
        return Err(invalid());
    }
    Ok(Some(SocketAddr::new(ip, port)))
}

impl Attempt {
    pub(super) fn new(agent: &str, account: &str, host: SignInHost) -> Self {
        Self {
            agent: agent.into(),
            account: account.into(),
            host,
            current: Mutex::default(),
        }
    }

    pub(super) fn forward(&self, link: &str) -> Result<Option<Forward>> {
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let address = callback(link);
        if let Some((existing, ended)) = current.as_ref() {
            if matches!(address, Ok(Some(addr)) if addr == SocketAddr::new(existing.loopback, existing.port))
            {
                return Ok(Some(existing.clone()));
            }
            ended.cancel();
            *current = None;
        }
        let Some(address) = address? else {
            return Ok(None);
        };
        let (host, is_wsl) = match &self.host {
            SignInHost::Desktop => return Ok(None),
            SignInHost::Headless(host) => (host, false),
            SignInHost::Wsl(host) => (host, true),
        };
        if host.len() > 253
            || !host.split('.').all(|label| {
                (1..=63).contains(&label.len())
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })
        {
            return Err(AgentError::Invalid(
                "the engine has no usable host name for forwarding".into(),
            ));
        }
        let forward = Forward {
            host: host.clone(),
            attempt: Uuid::new_v4(),
            loopback: address.ip(),
            port: address.port(),
            is_wsl,
        };
        *current = Some((forward.clone(), CancellationToken::new()));
        Ok(Some(forward))
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        if let Some((_, ended)) = self
            .current
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
        {
            ended.cancel();
        }
    }
}

impl AgentService {
    pub(super) fn active_sign_in(&self) -> Option<Arc<Attempt>> {
        self.signing_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .upgrade()
    }

    pub fn sign_in_forward(&self, attempt: Uuid) -> Result<(SocketAddr, CancellationToken)> {
        let missing = || AgentError::Conflict("no matching Windows sign-in is waiting".into());
        let active = self.active_sign_in().ok_or_else(missing)?;
        let current = active
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (forward, ended) = current
            .as_ref()
            .filter(|(forward, _)| forward.is_wsl && forward.attempt == attempt)
            .ok_or_else(missing)?;
        Ok((
            SocketAddr::new(forward.loopback, forward.port),
            ended.clone(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(address: &str) -> String {
        let mut link = url::Url::parse("https://login.example/authorize").unwrap();
        link.query_pairs_mut().append_pair("redirect_uri", address);
        link.into()
    }

    #[test]
    fn only_a_remote_browser_and_an_explicit_loopback_redirect_need_a_forward() {
        for host in [
            SignInHost::Headless("engine.example".into()),
            SignInHost::Wsl("engine.example".into()),
            SignInHost::Desktop,
        ] {
            let local = matches!(host, SignInHost::Desktop);
            let attempt = Attempt::new("agent", "work", host);
            assert!(
                attempt
                    .forward("https://login.example/device?hint=localhost:4567")
                    .unwrap()
                    .is_none()
            );
            for origin in [
                "http://localhost:4567",
                "http://127.0.0.1:1024",
                "https://[::1]:65535",
            ] {
                let link = login(&format!("{origin}/return"));
                let forward = attempt.forward(&link).unwrap();
                assert_eq!(forward.is_none(), local);
                assert_eq!(forward, attempt.forward(&link).unwrap());
            }
        }
    }

    #[test]
    fn refuses_ambiguous_or_unusable_destinations() {
        for address in [
            "http://127.1:3456",
            "http://localhost:65536",
            "http://localhost:0",
            "http://localhost:22",
            "http://localhost",
            "http://localhost.example:4567",
            "http://user@localhost:4567",
            "http://localhost:4567@remote.example",
            "http://localhost:4567\\@remote.example",
            "http://192.0.2.1:4567",
            "file://localhost:4567",
            "http://[::]:4567",
            "http://localhost:4\n567",
            "http://localhost:1234/#fragment",
            "not a url",
        ] {
            assert!(callback(&login(address)).is_err(), "{address}");
        }
        let link = login("http://localhost:3456");
        assert!(callback(&format!("{link}&redirect_uri=http://localhost:7890")).is_err());
        for host in ["", "-option", "host;cmd", "a..b", "a b"] {
            assert!(
                Attempt::new("agent", "work", SignInHost::Headless(host.into()))
                    .forward(&link)
                    .is_err()
            );
        }
    }

    #[test]
    fn changing_the_callback_or_dropping_the_sign_in_ends_the_forward() {
        let attempt = Attempt::new("agent", "work", SignInHost::Wsl("engine".into()));
        for port in [3456, 4567] {
            attempt
                .forward(&login(&format!("http://localhost:{port}")))
                .unwrap();
            let ended = attempt.current.lock().unwrap().as_ref().unwrap().1.clone();
            assert!(!ended.is_cancelled());
            attempt.forward("https://login.example/device").unwrap();
            assert!(ended.is_cancelled());
        }
        attempt.forward(&login("http://localhost:3456")).unwrap();
        let ended = attempt.current.lock().unwrap().as_ref().unwrap().1.clone();
        drop(attempt);
        assert!(ended.is_cancelled());
    }
}
