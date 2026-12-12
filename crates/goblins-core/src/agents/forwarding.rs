use super::{AgentError, AgentService, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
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
    via_ipv6: bool,
    request_digest: Option<[u8; 32]>,
}

impl Callback {
    fn supports_windows(&self) -> bool {
        self.address.ip() == Ipv4Addr::LOCALHOST
            && (!(self.is_localhost || self.via_ipv6) || self.request_digest.is_some())
    }

    pub fn validate_windows(&self, engine_port: u16) -> Result<()> {
        if !self.supports_windows()
            || self.address.port() < 1024
            || self.address.port() == engine_port
        {
            return Err(AgentError::Invalid(
                "cannot verify the sign-in callback".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Source {
    Card,
    Browser,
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
    current: Mutex<BTreeMap<Source, Arc<Pending>>>,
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
        via_ipv6: false,
        request_digest,
    })
}

fn owned_listener(root: u32, callback: &Callback) -> Option<IpAddr> {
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
    let mut found = None;
    for (table, ip, loopback) in [
        ("/proc/net/tcp", IpAddr::V4(Ipv4Addr::LOCALHOST), "0100007F"),
        (
            "/proc/net/tcp6",
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            "00000000000000000000000001000000",
        ),
    ] {
        if callback.address.is_ipv6() && ip.is_ipv4() {
            continue;
        }
        let Ok(rows) = fs::read_to_string(table) else {
            return None;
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
            let wildcard = host.bytes().all(|b| b == b'0');
            if !wildcard
                && (host != loopback || (callback.address.ip() != ip && !callback.is_localhost))
            {
                continue;
            }
            if !fields.nth(5).is_some_and(|inode| sockets.contains(inode)) {
                return None;
            }
            found.get_or_insert(ip);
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

    fn listener(&self, callback: &Callback) -> Option<IpAddr> {
        if self.engine_port == Some(callback.address.port()) {
            return None;
        }
        owned_listener(*self.pid.get()?, callback)
    }

    pub(super) fn forward(&self, source: Source, link: &str) -> Result<Option<Forward>> {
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
        let Some(mut callback) = callback(link) else {
            return Ok(None);
        };
        let mut current = self.current.lock().unwrap_or_else(PoisonError::into_inner);
        let listener = self.listener(&callback);
        let is_blocked = listener.is_none();
        callback.via_ipv6 = listener.is_some_and(|ip| ip.is_ipv6());
        if is_blocked {
            current.retain(|_, pending| pending.callback.address != callback.address);
        } else if is_wsl && !callback.supports_windows() {
            return Ok(None);
        } else if let Some(pending) = current
            .values()
            .find(|pending| pending.callback == callback)
            .cloned()
        {
            let forward = pending.forward.clone();
            current.insert(source, pending);
            return Ok(Some(forward));
        }
        let forward = Forward {
            host: host.clone(),
            attempt: Uuid::new_v4(),
            loopback: listener.unwrap_or(callback.address.ip()),
            port: callback.address.port(),
            is_wsl,
            is_localhost: callback.is_localhost,
            is_blocked,
        };
        if !is_blocked {
            current.insert(
                source,
                Arc::new(Pending {
                    forward: forward.clone(),
                    callback,
                    ended: CancellationToken::new(),
                }),
            );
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
            .values()
            .find(|p| {
                p.forward.is_wsl
                    && p.forward.attempt == attempt
                    && active.listener(&p.callback) == Some(p.forward.loopback)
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
                    .forward(
                        Source::Card,
                        "https://login.example/device?hint=localhost:4567"
                    )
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
                if local {
                    assert!(attempt.forward(Source::Card, &link).unwrap().is_none());
                }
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
                    .forward(Source::Card, &link)
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wildcard_listeners_must_belong_to_the_signing_in_process_tree() {
        for bind in ["0.0.0.0:0", "[::]:0"] {
            let listener = std::net::TcpListener::bind(bind).unwrap();
            let port = listener.local_addr().unwrap().port();
            for host in ["127.0.0.1", "localhost"] {
                let link = login(&format!("http://{host}:{port}/callback"));
                let address = callback(&link).unwrap();
                assert!(owned_listener(u32::MAX, &address).is_none());
                let listener_ip = owned_listener(std::process::id(), &address).unwrap();
                assert_eq!(listener_ip.is_ipv6(), bind == "[::]:0");
                let attempt = Attempt::new("agent", "work", SignInHost::Wsl("engine".into()), None);
                attempt.pid.set(std::process::id()).unwrap();
                let forward = attempt
                    .forward(Source::Card, &format!("{link}&state={}", Uuid::new_v4()))
                    .unwrap()
                    .unwrap();
                assert!(!forward.is_blocked);
                assert_eq!(forward.loopback, listener_ip);
            }
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn wsl_offers_links_that_the_windows_http_relay_cannot_handle_without_a_forward() {
        let attempt = Attempt::new("agent", "work", SignInHost::Wsl("engine".into()), None);
        attempt.pid.set(std::process::id()).unwrap();
        for (bind, origin) in [
            ("127.0.0.1:0", "https://localhost"),
            ("127.0.0.1:0", "http://localhost"),
            ("[::1]:0", "http://[::1]"),
        ] {
            let listener = std::net::TcpListener::bind(bind).unwrap();
            let port = listener.local_addr().unwrap().port();
            let mut link = login(&format!("{origin}:{port}/return"));
            if origin != "http://localhost" {
                link.push_str(&format!("&state={}", Uuid::new_v4()));
            }
            assert!(
                attempt.forward(Source::Card, &link).unwrap().is_none(),
                "{origin}"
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
                    let forward = attempt.forward(Source::Card, &link).unwrap();
                    if !blocked && address.is_ipv6() && matches!(host, SignInHost::Wsl(_)) {
                        assert!(forward.is_none());
                        continue;
                    }
                    let forward = forward.unwrap();
                    assert_eq!(forward.is_blocked, blocked);
                    assert_eq!(attempt.current.lock().unwrap().is_empty(), blocked);
                }
            }
            drop(listener);
            assert!(owned_listener(std::process::id(), &callback(&link).unwrap()).is_none());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn polling_an_unrelated_link_preserves_the_card_until_replacement_or_drop() {
        let attempt = Attempt::new("agent", "work", SignInHost::Wsl("engine".into()), None);
        attempt.pid.set(std::process::id()).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let link = format!(
            "{}&state={}",
            login(&format!("http://localhost:{port}/return")),
            Uuid::new_v4()
        );
        let first = attempt.forward(Source::Card, &link).unwrap().unwrap();
        let ended = || {
            attempt
                .current
                .lock()
                .unwrap()
                .get(&Source::Card)
                .unwrap()
                .ended
                .clone()
        };
        let initial = ended();
        for other in [
            "https://login.example/device",
            "https://login.example/?redirect_uri=https://console.example/done",
        ] {
            assert!(attempt.forward(Source::Browser, other).unwrap().is_none());
            assert!(!initial.is_cancelled());
            assert_eq!(
                attempt.forward(Source::Card, &link).unwrap().unwrap(),
                first
            );
        }
        attempt
            .forward(Source::Card, &link.replace("return", "replacement"))
            .unwrap();
        assert!(initial.is_cancelled());
        let final_lease = ended();
        drop(attempt);
        assert!(final_lease.is_cancelled());
    }
}
