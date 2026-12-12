use super::{AgentError, AgentService, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex, OnceLock, PoisonError},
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
    is_localhost: bool,
    is_blocked: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Callback {
    pub address: SocketAddr,
    is_localhost: bool,
    request_digest: Option<[u8; 32]>,
}

impl Callback {
    pub fn validate_windows(&self, engine_port: u16) -> Result<()> {
        if self.address.ip() != Ipv4Addr::LOCALHOST
            || self.address.port() < 1024
            || self.address.port() == engine_port
            || (self.is_localhost && self.request_digest.is_none())
        {
            return Err(AgentError::Invalid(
                "cannot verify the sign-in callback".into(),
            ));
        }
        Ok(())
    }
}

struct Pending {
    forward: Forward,
    callback: Callback,
    ended: CancellationToken,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.ended.cancel();
    }
}

pub(super) struct Attempt {
    pub agent: String,
    pub account: String,
    pub pid: OnceLock<u32>,
    host: SignInHost,
    engine_port: Option<u16>,
    current: Mutex<Option<Pending>>,
}

fn callback(link: &str) -> Option<Callback> {
    let link = url::Url::parse(link).ok()?;
    let mut redirects = link.query_pairs().filter(|(key, _)| key == "redirect_uri");
    let (_, redirect) = redirects.next()?;
    if redirects.next().is_some()
        || redirect.contains(['\\', '#', '\u{fffd}'])
        || redirect
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let url = url::Url::parse(&redirect).ok()?;
    let port = url.port().filter(|port| *port >= 1024)?;
    let host = url.host_str()?;
    let ip = match host {
        "localhost" | "127.0.0.1" => Ipv4Addr::LOCALHOST.into(),
        "[::1]" => Ipv6Addr::LOCALHOST.into(),
        _ => return None,
    };
    let origin = redirect.split_once("://")?.1.split(['/', '?']).next()?;
    if !matches!(url.scheme(), "http" | "https")
        || !origin.eq_ignore_ascii_case(&format!("{host}:{port}"))
    {
        return None;
    }
    let mut states = link.query_pairs().filter(|(key, _)| key == "state");
    let request_digest = states.next().and_then(|(_, state)| {
        (url.scheme() == "http"
            && !state.is_empty()
            && !state.contains('\u{fffd}')
            && states.next().is_none())
        .then(|| {
            Sha256::new()
                .chain_update(url.path())
                .chain_update([0])
                .chain_update(state.as_bytes())
                .finalize()
                .into()
        })
    });
    Some(Callback {
        address: SocketAddr::new(ip, port),
        is_localhost: host == "localhost",
        request_digest,
    })
}

fn owns_listener(root: u32, callback: &Callback) -> bool {
    use std::{collections::HashSet, fs};

    let mut sockets = HashSet::new();
    let mut processes = vec![root];
    let mut visited = HashSet::new();
    while let Some(pid) = processes.pop() {
        if !visited.insert(pid) {
            continue;
        }
        for fd in fs::read_dir(format!("/proc/{pid}/fd"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if let Ok(target) = fs::read_link(fd.path())
                && let Some(inode) = target
                    .to_str()
                    .and_then(|s| s.strip_prefix("socket:[")?.strip_suffix(']'))
            {
                sockets.insert(inode.to_owned());
            }
        }
        for task in fs::read_dir(format!("/proc/{pid}/task"))
            .into_iter()
            .flatten()
            .flatten()
        {
            if let Ok(children) = fs::read_to_string(task.path().join("children")) {
                processes.extend(
                    children
                        .split_whitespace()
                        .filter_map(|child| child.parse::<u32>().ok()),
                );
            }
        }
    }
    let mut found = false;
    for (table, ip, loopback) in [
        ("/proc/net/tcp", IpAddr::V4(Ipv4Addr::LOCALHOST), "0100007F"),
        (
            "/proc/net/tcp6",
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            "00000000000000000000000001000000",
        ),
    ] {
        if callback.address.ip() != ip && !callback.is_localhost {
            continue;
        }
        let Ok(rows) = fs::read_to_string(table) else {
            return false;
        };
        for row in rows.lines().skip(1) {
            let mut fields = row.split_whitespace();
            let Some((host, port)) = fields.nth(1).and_then(|local| local.split_once(':')) else {
                continue;
            };
            if u16::from_str_radix(port, 16) != Ok(callback.address.port())
                || fields.nth(1) != Some("0A")
            {
                continue;
            }
            if host != loopback && !host.bytes().all(|b| b == b'0') {
                continue;
            }
            if host != loopback || !fields.nth(5).is_some_and(|inode| sockets.contains(inode)) {
                return false;
            }
            found |= callback.address.ip() == ip;
        }
    }
    found
}

impl Attempt {
    pub(super) fn new(
        agent: &str,
        account: &str,
        host: SignInHost,
        engine_port: Option<u16>,
    ) -> Self {
        Self {
            agent: agent.into(),
            account: account.into(),
            host,
            engine_port,
            pid: OnceLock::new(),
            current: Mutex::default(),
        }
    }

    fn owns(&self, callback: &Callback) -> bool {
        self.engine_port != Some(callback.address.port())
            && self
                .pid
                .get()
                .is_some_and(|pid| owns_listener(*pid, callback))
    }

    pub(super) fn forward(&self, link: &str) -> Result<Option<Forward>> {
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
            return Ok(None);
        }
        let Some(callback) = callback(link) else {
            return Ok(None);
        };
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let is_blocked = !self.owns(&callback);
        if let Some(pending) = current.as_ref()
            && pending.callback == callback
        {
            if !is_blocked {
                return Ok(Some(pending.forward.clone()));
            }
            *current = None;
        }
        let forward = Forward {
            host: host.clone(),
            attempt: Uuid::new_v4(),
            loopback: callback.address.ip(),
            port: callback.address.port(),
            is_wsl,
            is_localhost: callback.is_localhost,
            is_blocked,
        };
        if !is_blocked {
            *current = Some(Pending {
                forward: forward.clone(),
                callback,
                ended: CancellationToken::new(),
            });
        }
        Ok(Some(forward))
    }
}

impl AgentService {
    pub(super) fn active_sign_in(&self) -> Option<Arc<Attempt>> {
        self.signing_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .upgrade()
    }

    pub fn sign_in_forward(&self, attempt: Uuid) -> Result<(Callback, CancellationToken)> {
        let missing = || AgentError::Conflict("no matching Windows sign-in is waiting".into());
        let active = self.active_sign_in().ok_or_else(missing)?;
        let current = active
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let pending = current
            .as_ref()
            .filter(|p| {
                p.forward.is_wsl && p.forward.attempt == attempt && active.owns(&p.callback)
            })
            .ok_or_else(missing)?;
        Ok((pending.callback.clone(), pending.ended.clone()))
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
            let attempt = Attempt::new("agent", "work", host, None);
            attempt.pid.set(std::process::id()).unwrap();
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
                assert!(callback(&link).is_some());
                assert_eq!(attempt.forward(&link).unwrap().is_none(), local);
            }
        }
    }

    #[test]
    fn refuses_ambiguous_or_unusable_destinations() {
        for address in [
            "https://console.example.com/oauth/callback",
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
            assert!(callback(&login(address)).is_none(), "{address}");
        }
        let link = login("http://localhost:3456");
        assert!(callback(&format!("{link}&redirect_uri=http://localhost:7890")).is_none());
        for host in ["", "-option", "host;cmd", "a..b", "a b"] {
            assert!(
                Attempt::new("agent", "work", SignInHost::Headless(host.into()), None)
                    .forward(&link)
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_owned_listeners_other_than_the_engine_can_be_forwarded() {
        for ip in ["127.0.0.1", "[::1]"] {
            let listener = std::net::TcpListener::bind(format!("{ip}:0")).unwrap();
            let address = listener.local_addr().unwrap();
            let link = login(&format!("http://{address}/return"));
            for host in [
                SignInHost::Headless("engine".into()),
                SignInHost::Wsl("engine".into()),
            ] {
                for (pid, engine, blocked) in [
                    (u32::MAX, None, true),
                    (std::process::id(), Some(address.port()), true),
                    (std::process::id(), None, false),
                ] {
                    let attempt = Attempt::new("agent", "work", host.clone(), engine);
                    attempt.pid.set(pid).unwrap();
                    let forward = attempt.forward(&link).unwrap().unwrap();
                    assert_eq!(forward.is_blocked, blocked);
                    assert_eq!(attempt.current.lock().unwrap().is_none(), blocked);
                }
            }
            drop(listener);
            assert!(!owns_listener(
                std::process::id(),
                &callback(&link).unwrap()
            ));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn polling_an_unrelated_link_preserves_the_card_until_replacement_or_drop() {
        let attempt = Attempt::new("agent", "work", SignInHost::Wsl("engine".into()), None);
        attempt.pid.set(std::process::id()).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let link = login(&format!("http://localhost:{port}/return"));
        let first = attempt.forward(&link).unwrap().unwrap();
        let ended = || {
            attempt
                .current
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .ended
                .clone()
        };
        let initial = ended();
        for other in [
            "https://login.example/device",
            "https://login.example/?redirect_uri=https://console.example/done",
        ] {
            assert!(attempt.forward(other).unwrap().is_none());
            assert!(!initial.is_cancelled());
            assert_eq!(attempt.forward(&link).unwrap().unwrap(), first);
        }
        attempt
            .forward(&format!("{link}&state={}", Uuid::new_v4()))
            .unwrap();
        assert!(initial.is_cancelled());
        let final_lease = ended();
        drop(attempt);
        assert!(final_lease.is_cancelled());
    }
}
