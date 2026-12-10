use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::{Path, PathBuf},
};

pub const MAX_PROCESSES: usize = 1024;
pub const MAX_DESCRIPTORS: usize = 32_768;
const LISTEN: &str = "0A";

pub trait Kernel: Send + Sync {
    fn read(&self, path: &Path) -> io::Result<String>;
    fn entries(&self, path: &Path) -> io::Result<Vec<String>>;
    fn link(&self, path: &Path) -> io::Result<PathBuf>;
}

pub struct Proc;

impl Kernel for Proc {
    fn read(&self, path: &Path) -> io::Result<String> {
        std::fs::read_to_string(path)
    }
    fn entries(&self, path: &Path) -> io::Result<Vec<String>> {
        std::fs::read_dir(path)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    }
    fn link(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::read_link(path)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Listener {
    pub ip: IpAddr,
    pub port: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Owned {
    pub root: usize,
    pub listener: Listener,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverCap {
    Processes,
    Descriptors,
}

pub fn listeners(text: &str, is_v6: bool) -> BTreeMap<u64, Listener> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.get(3) != Some(&LISTEN) {
                return None;
            }
            let (address, port) = fields.get(1)?.split_once(':')?;
            let ip = if is_v6 { v6(address)? } else { v4(address)? };
            let inode = fields.get(9)?.parse().ok().filter(|inode| *inode != 0)?;
            dialed(ip).is_some().then_some((
                inode,
                Listener {
                    ip,
                    port: u16::from_str_radix(port, 16).ok()?,
                },
            ))
        })
        .collect()
}

fn v4(hex: &str) -> Option<IpAddr> {
    (hex.len() == 8).then_some(())?;
    let word = u32::from_str_radix(hex, 16).ok()?;
    Some(IpAddr::V4(Ipv4Addr::from(word.to_le_bytes())))
}

fn v6(hex: &str) -> Option<IpAddr> {
    (hex.len() == 32).then_some(())?;
    let mut bytes = [0u8; 16];
    for (index, chunk) in bytes.chunks_mut(4).enumerate() {
        let word = u32::from_str_radix(&hex[index * 8..index * 8 + 8], 16).ok()?;
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    Some(IpAddr::V6(Ipv6Addr::from(bytes)))
}

/// The loopback address the browser dials to reach a listener on `ip`, for
/// the only four addresses a site may listen on; each wildcard is reached on
/// its own family's loopback.
pub fn dialed(ip: IpAddr) -> Option<IpAddr> {
    match ip {
        IpAddr::V4(ip) if ip == Ipv4Addr::LOCALHOST || ip.is_unspecified() => {
            Some(Ipv4Addr::LOCALHOST.into())
        }
        IpAddr::V6(ip) if ip == Ipv6Addr::LOCALHOST || ip.is_unspecified() => {
            Some(Ipv6Addr::LOCALHOST.into())
        }
        _ => None,
    }
}

fn parent(stat: &str) -> Option<u32> {
    let (_, after) = stat.rsplit_once(')')?;
    after.split_whitespace().nth(1)?.parse().ok()
}

fn socket_inode(link: &Path) -> Option<u64> {
    link.to_str()?
        .strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

fn sockets(kernel: &dyn Kernel, folder: &Path) -> impl Iterator<Item = Option<u64>> {
    kernel
        .entries(folder)
        .unwrap_or_default()
        .into_iter()
        .map(move |descriptor| {
            kernel
                .link(&folder.join(descriptor))
                .ok()
                .and_then(|link| socket_inode(&link))
        })
}

pub fn scan(kernel: &dyn Kernel, roots: &[u32], engine: u32) -> Result<Vec<Owned>, OverCap> {
    let proc = Path::new("/proc");
    let mut listening = BTreeMap::new();
    for (name, is_v6) in [("net/tcp", false), ("net/tcp6", true)] {
        if let Ok(text) = kernel.read(&proc.join(name)) {
            listening.extend(listeners(&text, is_v6));
        }
    }
    let engine_folder = proc.join(engine.to_string()).join("fd");
    let engine: BTreeSet<u64> = sockets(kernel, &engine_folder)
        .take(MAX_DESCRIPTORS)
        .flatten()
        .collect();
    if listening.is_empty() || roots.is_empty() {
        return Ok(Vec::new());
    }
    let mut children: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for pid in kernel
        .entries(proc)
        .unwrap_or_default()
        .iter()
        .filter_map(|name| name.parse::<u32>().ok())
    {
        if let Some(parent) = kernel
            .read(&proc.join(pid.to_string()).join("stat"))
            .ok()
            .as_deref()
            .and_then(parent)
        {
            children.entry(parent).or_default().push(pid);
        }
    }
    let mut owners: BTreeMap<u64, usize> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut processes = 0;
    let mut descriptors = 0;
    for (root, &pid) in roots.iter().enumerate() {
        let mut waiting = VecDeque::from([pid]);
        while let Some(pid) = waiting.pop_front() {
            if !seen.insert(pid) {
                continue;
            }
            processes += 1;
            if processes > MAX_PROCESSES {
                return Err(OverCap::Processes);
            }
            waiting.extend(children.get(&pid).into_iter().flatten());
            let folder = proc.join(pid.to_string()).join("fd");
            for inode in sockets(kernel, &folder) {
                descriptors += 1;
                if descriptors > MAX_DESCRIPTORS {
                    return Err(OverCap::Descriptors);
                }
                if let Some(inode) =
                    inode.filter(|inode| listening.contains_key(inode) && !engine.contains(inode))
                {
                    owners.entry(inode).or_insert(root);
                }
            }
        }
    }
    Ok(owners
        .iter()
        .map(|(inode, &root)| {
            (
                inode,
                Owned {
                    root,
                    listener: listening[inode],
                },
            )
        })
        .filter(|(inode, owned)| {
            !listening.iter().any(|(other, heard)| {
                other != *inode
                    && heard.port == owned.listener.port
                    && dialed(heard.ip) == dialed(owned.listener.ip)
                    && owners.get(other) != Some(&owned.root)
            })
        })
        .map(|(_, owned)| owned)
        .collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    pub(crate) struct Recorded {
        files: Mutex<BTreeMap<PathBuf, String>>,
        links: Mutex<BTreeMap<PathBuf, PathBuf>>,
    }

    impl Recorded {
        pub(crate) fn file(&self, path: &str, text: &str) {
            self.files
                .lock()
                .unwrap()
                .insert(PathBuf::from(path), text.into());
        }
        pub(crate) fn process(&self, pid: u32, parent: u32, sockets: &[u64]) {
            self.file(
                &format!("/proc/{pid}/stat"),
                &format!("{pid} (node) S {parent} 1 1 0 -1"),
            );
            let mut links = self.links.lock().unwrap();
            links.insert(
                PathBuf::from(format!("/proc/{pid}/fd/0")),
                PathBuf::from("/dev/null"),
            );
            for (index, inode) in sockets.iter().enumerate() {
                links.insert(
                    PathBuf::from(format!("/proc/{pid}/fd/{}", index + 3)),
                    PathBuf::from(format!("socket:[{inode}]")),
                );
            }
        }
    }

    impl Kernel for Recorded {
        fn read(&self, path: &Path) -> io::Result<String> {
            self.files
                .lock()
                .unwrap()
                .get(path)
                .cloned()
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
        }
        fn entries(&self, path: &Path) -> io::Result<Vec<String>> {
            let files = self.files.lock().unwrap();
            let links = self.links.lock().unwrap();
            let names: BTreeSet<String> = files
                .keys()
                .chain(links.keys())
                .filter_map(|known| known.strip_prefix(path).ok())
                .filter_map(|rest| rest.components().next())
                .map(|first| first.as_os_str().to_string_lossy().into_owned())
                .collect();
            Ok(names.into_iter().collect())
        }
        fn link(&self, path: &Path) -> io::Result<PathBuf> {
            self.links
                .lock()
                .unwrap()
                .get(path)
                .cloned()
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
        }
    }

    const TCP_HEADER: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";

    pub(crate) fn tcp(rows: &[(&str, &str, u64)]) -> String {
        let mut text = TCP_HEADER.to_string();
        for (index, (local, state, inode)) in rows.iter().enumerate() {
            text.push_str(&format!(
                "   {index}: {local} 00000000:0000 {state} 00000000:00000000 00:00000000 00000000  1000        0 {inode} 1 0000000000000000 100 0 0 10 0\n"
            ));
        }
        text
    }

    #[test]
    fn listeners_keep_loopback_and_wildcard_sockets_that_listen() {
        let text = tcp(&[
            ("0100007F:1435", "0A", 11),
            ("00000000:1F90", "0A", 12),
            ("0101A8C0:0050", "0A", 13),
            ("0100007F:A000", "01", 14),
        ]);

        let found = listeners(&text, false);

        assert_eq!(
            found,
            BTreeMap::from([
                (
                    11,
                    Listener {
                        ip: "127.0.0.1".parse().unwrap(),
                        port: 5173
                    }
                ),
                (
                    12,
                    Listener {
                        ip: "0.0.0.0".parse().unwrap(),
                        port: 8080
                    }
                ),
            ])
        );
    }

    #[test]
    fn listeners_read_ipv6_loopback() {
        let text = tcp(&[
            ("00000000000000000000000001000000:1435", "0A", 21),
            ("0000000000000000FFFF00000100007F:1436", "0A", 22),
            ("B80D0120000000000000000001000000:1437", "0A", 23),
        ]);

        let found = listeners(&text, true);

        assert_eq!(found[&21].ip, "::1".parse::<IpAddr>().unwrap());
        assert!(
            !found.contains_key(&22),
            "a mapped address is not one the browser dials"
        );
        assert!(!found.contains_key(&23), "a global address is never local");
    }

    pub(crate) const ENGINE: u32 = 50;

    fn machine() -> Recorded {
        let kernel = Recorded::default();
        kernel.file(
            "/proc/net/tcp",
            &tcp(&[
                ("0100007F:1435", "0A", 100),
                ("0100007F:0BB8", "0A", 200),
                ("0100007F:9C40", "0A", 300),
            ]),
        );
        kernel.process(10, 1, &[]);
        kernel.process(11, 10, &[]);
        kernel.process(12, 11, &[100]);
        kernel.process(20, 1, &[200]);
        kernel.process(30, 1, &[300]);
        kernel
    }

    #[test]
    fn a_listener_under_a_root_is_owned_by_that_root() {
        let kernel = machine();

        let owned = scan(&kernel, &[10, 20], ENGINE).unwrap();

        assert_eq!(
            owned,
            vec![
                Owned {
                    root: 0,
                    listener: Listener {
                        ip: "127.0.0.1".parse().unwrap(),
                        port: 5173
                    }
                },
                Owned {
                    root: 1,
                    listener: Listener {
                        ip: "127.0.0.1".parse().unwrap(),
                        port: 3000
                    }
                },
            ]
        );
    }

    #[test]
    fn listener_outside_project_sessions_is_not_listed() {
        let kernel = machine();

        let owned = scan(&kernel, &[10], ENGINE).unwrap();

        assert!(owned.iter().all(|owned| owned.listener.port == 5173));
    }

    #[test]
    fn closed_socket_leaves_next_scan() {
        let kernel = machine();
        assert_eq!(scan(&kernel, &[10], ENGINE).unwrap().len(), 1);
        kernel.file("/proc/net/tcp", &tcp(&[("0100007F:0BB8", "0A", 200)]));

        let owned = scan(&kernel, &[10], ENGINE).unwrap();

        assert!(owned.is_empty());
    }

    #[test]
    fn engine_listener_never_listed() {
        let kernel = machine();
        kernel.process(ENGINE, 11, &[100]);

        let owned = scan(&kernel, &[10], ENGINE).unwrap();

        assert!(
            owned.is_empty(),
            "a listener the engine holds is the engine's even under a session"
        );
    }

    #[test]
    fn listener_on_another_loopback_address_is_not_listed() {
        let kernel = Recorded::default();
        kernel.file(
            "/proc/net/tcp",
            &tcp(&[("0100007F:1F90", "0A", 100), ("0200007F:1F90", "0A", 200)]),
        );
        kernel.process(ENGINE, 1, &[100]);
        kernel.process(10, 1, &[200]);

        let owned = scan(&kernel, &[10], ENGINE).unwrap();

        assert!(
            owned.is_empty(),
            "127.0.0.2 is not where the browser dials, and 127.0.0.1 is the engine's"
        );
    }

    #[test]
    fn a_port_another_process_answers_on_where_the_browser_dials_is_not_listed() {
        for (holder, holder_parent) in [(ENGINE, 1), (30, 1)] {
            let kernel = Recorded::default();
            kernel.file(
                "/proc/net/tcp",
                &tcp(&[("00000000:1F90", "0A", 100), ("0100007F:1F90", "0A", 200)]),
            );
            kernel.process(10, 1, &[100]);
            kernel.process(holder, holder_parent, &[200]);

            let owned = scan(&kernel, &[10], ENGINE).unwrap();

            assert!(owned.is_empty(), "127.0.0.1 is held by {holder}");
        }
    }

    #[test]
    fn scan_over_the_process_cap_says_so() {
        let kernel = machine();
        for pid in 1000..1000 + MAX_PROCESSES as u32 {
            kernel.process(pid, 10, &[]);
        }

        assert_eq!(scan(&kernel, &[10], ENGINE), Err(OverCap::Processes));
    }
}
