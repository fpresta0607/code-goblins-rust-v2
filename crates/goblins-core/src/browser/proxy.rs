use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, split},
    net::{TcpStream, UnixListener},
    task::{JoinHandle, JoinSet},
    time::Instant,
};

use super::relay::{NO_LEASE_SLOT, RELAY_PORT};

const MAX_CONNECTIONS: usize = 128;
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(5);
pub(super) const IDLE_LIMIT: Duration = Duration::from_secs(300);

type Grants = Arc<Mutex<BTreeMap<SocketAddr, usize>>>;

pub(super) struct Proxy {
    directory: tempfile::TempDir,
    taken: Mutex<BTreeSet<u8>>,
    idle: Duration,
}

impl Proxy {
    pub(super) fn new(idle: Duration) -> io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            directory: tempfile::Builder::new()
                .prefix("goblins-proxy-")
                .tempdir()?,
            taken: Mutex::default(),
            idle,
        }))
    }

    pub(super) fn directory(&self) -> &Path {
        self.directory.path()
    }

    pub(super) fn open(self: &Arc<Self>) -> io::Result<Slot> {
        let index = {
            let mut taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
            let index = (1..NO_LEASE_SLOT)
                .find(|index| !taken.contains(index))
                .ok_or_else(|| io::Error::other("too many browser views are open"))?;
            taken.insert(index);
            index
        };
        let slot = Slot::listen(self, index);
        if slot.is_err() {
            self.taken
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&index);
        }
        slot
    }
}

pub(super) struct Slot {
    proxy: Arc<Proxy>,
    index: u8,
    path: PathBuf,
    grants: Grants,
    task: JoinHandle<()>,
}

impl Slot {
    fn listen(proxy: &Arc<Proxy>, index: u8) -> io::Result<Self> {
        let path = proxy.directory().join(format!("{index}.sock"));
        let listener = UnixListener::bind(&path)?;
        let grants = Grants::default();
        let served = grants.clone();
        let idle = proxy.idle;
        let task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                tokio::select! {
                    accepted = listener.accept(), if connections.len() < MAX_CONNECTIONS => {
                        let Ok((mut client, _)) = accepted else { break };
                        let grants = served.clone();
                        connections.spawn(async move {
                            if let Ok(Ok(Some(site))) =
                                tokio::time::timeout(HANDSHAKE_LIMIT, connect(&mut client, &grants)).await
                            {
                                relay(client, site, idle).await;
                            }
                        });
                    }
                    _ = connections.join_next(), if !connections.is_empty() => {}
                }
            }
        });
        Ok(Self {
            proxy: proxy.clone(),
            index,
            path,
            grants,
            task,
        })
    }

    pub(super) fn server(&self) -> String {
        format!("socks5://127.0.0.{}:{RELAY_PORT}", self.index)
    }

    pub(super) fn allow(&self, address: SocketAddr) -> Permit {
        *self
            .grants
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(address)
            .or_default() += 1;
        Permit {
            grants: self.grants.clone(),
            address,
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_file(&self.path);
        self.proxy
            .taken
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.index);
    }
}

pub struct Permit {
    grants: Grants,
    address: SocketAddr,
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut grants = self.grants.lock().unwrap_or_else(PoisonError::into_inner);
        if let std::collections::btree_map::Entry::Occupied(mut entry) = grants.entry(self.address)
        {
            *entry.get_mut() -= 1;
            if *entry.get() == 0 {
                entry.remove();
            }
        }
    }
}

async fn relay(client: impl AsyncRead + AsyncWrite + Unpin, site: TcpStream, idle: Duration) {
    let started = Instant::now();
    let last_seen = AtomicU64::new(0);
    let (client_reader, client_writer) = split(client);
    let (site_reader, site_writer) = split(site);
    tokio::select! {
        _ = async {
            tokio::join!(
                forward(client_reader, site_writer, &last_seen, started),
                forward(site_reader, client_writer, &last_seen, started),
            )
        } => {}
        _ = quiet(&last_seen, started, idle) => {}
    }
}

async fn forward(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    last_seen: &AtomicU64,
    started: Instant,
) {
    let mut buffer = vec![0; 16 * 1024];
    while let Ok(size) = from.read(&mut buffer).await {
        if size == 0 {
            break;
        }
        last_seen.store(
            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
        if to.write_all(&buffer[..size]).await.is_err() {
            break;
        }
    }
    let _ = to.shutdown().await;
}

async fn quiet(last_seen: &AtomicU64, started: Instant, idle: Duration) {
    loop {
        let deadline = started + Duration::from_millis(last_seen.load(Ordering::Relaxed)) + idle;
        if Instant::now() >= deadline {
            return;
        }
        tokio::time::sleep_until(deadline).await;
    }
}

async fn target(
    client: &mut (impl AsyncRead + AsyncWrite + Unpin),
) -> io::Result<Option<(Option<IpAddr>, u16)>> {
    let mut greeting = [0; 2];
    client.read_exact(&mut greeting).await?;
    if greeting[0] != 5 {
        return Ok(None);
    }
    let mut methods = [0; 255];
    let methods = &mut methods[..usize::from(greeting[1])];
    client.read_exact(methods).await?;
    if !methods.contains(&0) {
        client.write_all(&[5, 255]).await?;
        return Ok(None);
    }
    client.write_all(&[5, 0]).await?;

    let mut request = [0; 4];
    client.read_exact(&mut request).await?;
    if request[..3] != [5, 1, 0] {
        reply(client, 7).await?;
        return Ok(None);
    }
    let ip = match request[3] {
        1 => {
            let mut bytes = [0; 4];
            client.read_exact(&mut bytes).await?;
            Some(Ipv4Addr::from(bytes).into())
        }
        4 => {
            let mut bytes = [0; 16];
            client.read_exact(&mut bytes).await?;
            Some(Ipv6Addr::from(bytes).into())
        }
        3 => {
            let mut name = [0; 255];
            let size = usize::from(client.read_u8().await?);
            client.read_exact(&mut name[..size]).await?;
            let name = &name[..size];
            if name.eq_ignore_ascii_case(b"localhost") {
                None
            } else if let Some(ip) = std::str::from_utf8(name)
                .ok()
                .and_then(|name| name.trim_matches(['[', ']']).parse().ok())
            {
                Some(ip)
            } else {
                reply(client, 2).await?;
                return Ok(None);
            }
        }
        _ => {
            reply(client, 8).await?;
            return Ok(None);
        }
    };
    Ok(Some((ip, client.read_u16().await?)))
}

async fn reply(client: &mut (impl AsyncWrite + Unpin), code: u8) -> io::Result<()> {
    client.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]).await
}

async fn connect(
    client: &mut (impl AsyncRead + AsyncWrite + Unpin),
    grants: &Mutex<BTreeMap<SocketAddr, usize>>,
) -> io::Result<Option<TcpStream>> {
    let Some((ip, port)) = target(client).await? else {
        return Ok(None);
    };
    let address = {
        let grants = grants.lock().unwrap_or_else(PoisonError::into_inner);
        grants.keys().copied().find(|address| {
            address.port() == port
                && address.ip().is_loopback()
                && ip.is_none_or(|ip| ip == address.ip())
        })
    };
    let Some(address) = address else {
        reply(client, 2).await?;
        return Ok(None);
    };
    match TcpStream::connect(address).await {
        Ok(site) => {
            reply(client, 0).await?;
            Ok(Some(site))
        }
        Err(_) => {
            reply(client, 5).await?;
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::{TcpListener, UnixStream};

    const DEADLINE: Duration = Duration::from_secs(10);

    async fn request(slot: &Slot, address: [u8; 4], port: u16) -> (u8, UnixStream) {
        let mut connection = UnixStream::connect(&slot.path).await.unwrap();
        connection.write_all(&[5, 1, 0]).await.unwrap();
        let mut choice = [0; 2];
        connection.read_exact(&mut choice).await.unwrap();
        assert_eq!(choice, [5, 0]);
        let mut request = vec![5, 1, 0, 1];
        request.extend(address);
        request.extend(port.to_be_bytes());
        connection.write_all(&request).await.unwrap();
        let mut reply = [0; 10];
        connection.read_exact(&mut reply).await.unwrap();
        (reply[1], connection)
    }

    #[tokio::test]
    async fn the_proxy_forwards_only_a_granted_loopback_address() {
        let site = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = site.local_addr().unwrap();
        let proxy = Proxy::new(IDLE_LIMIT).unwrap();
        let slot = proxy.open().unwrap();

        assert_eq!(request(&slot, [127, 0, 0, 1], address.port()).await.0, 2);
        let permit = slot.allow(address);
        assert_eq!(
            request(&slot, [169, 254, 169, 254], address.port()).await.0,
            2
        );
        let (status, mut browser) = request(&slot, [127, 0, 0, 1], address.port()).await;
        assert_eq!(status, 0);

        let (mut server, _) = site.accept().await.unwrap();
        server.write_all(b"site").await.unwrap();
        let mut payload = [0; 4];
        browser.read_exact(&mut payload).await.unwrap();
        assert_eq!(&payload, b"site");
        drop(permit);
        assert_eq!(request(&slot, [127, 0, 0, 1], address.port()).await.0, 2);
    }

    #[tokio::test]
    async fn a_grant_to_one_view_never_opens_another_views_proxy() {
        let site = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = site.local_addr().unwrap();
        let proxy = Proxy::new(IDLE_LIMIT).unwrap();
        let owner = proxy.open().unwrap();
        let other = proxy.open().unwrap();
        let _permit = owner.allow(address);

        let (owner_status, _owner_connection) =
            request(&owner, [127, 0, 0, 1], address.port()).await;
        let (other_status, _other_connection) =
            request(&other, [127, 0, 0, 1], address.port()).await;

        assert_eq!(owner_status, 0);
        assert_eq!(other_status, 2);
        assert_ne!(owner.server(), other.server());
    }

    #[tokio::test]
    async fn two_grants_for_one_address_stay_open_until_both_are_released() {
        let site = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = site.local_addr().unwrap();
        let proxy = Proxy::new(IDLE_LIMIT).unwrap();
        let slot = proxy.open().unwrap();
        let first = slot.allow(address);
        let second = slot.allow(address);

        drop(first);
        let (while_held, _connection) = request(&slot, [127, 0, 0, 1], address.port()).await;
        drop(second);
        let (after_both, _closed) = request(&slot, [127, 0, 0, 1], address.port()).await;

        assert_eq!((while_held, after_both), (0, 2));
    }

    #[tokio::test]
    async fn a_closed_slot_frees_its_number_and_its_socket() {
        let proxy = Proxy::new(IDLE_LIMIT).unwrap();
        let first = proxy.open().unwrap();
        let path = first.path.clone();
        let server = first.server();

        drop(first);
        let second = proxy.open().unwrap();

        assert!(!path.exists() || second.path == path);
        assert_eq!(second.server(), server);
    }

    #[tokio::test]
    async fn a_connection_with_no_traffic_is_closed_after_the_idle_limit() {
        let site = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = site.local_addr().unwrap();
        let proxy = Proxy::new(Duration::from_millis(100)).unwrap();
        let slot = proxy.open().unwrap();
        let _permit = slot.allow(address);
        let (status, mut browser) = request(&slot, [127, 0, 0, 1], address.port()).await;
        let (_server, _) = site.accept().await.unwrap();
        assert_eq!(status, 0);

        let mut byte = [0; 1];
        let closed = tokio::time::timeout(DEADLINE, browser.read(&mut byte))
            .await
            .expect("the idle connection was never closed");

        assert_eq!(closed.unwrap(), 0);
    }
}
