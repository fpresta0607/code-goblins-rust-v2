use std::{
    collections::BTreeMap,
    fs, io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, split},
    net::{TcpStream, UnixListener},
    sync::watch,
    task::{JoinHandle, JoinSet},
    time::Instant,
};

use crate::{controller::ensure_private_dir, sites::kernel};

const MAX_CONNECTIONS: usize = 128;
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(5);
pub(super) const IDLE_LIMIT: Duration = Duration::from_secs(300);

struct Grant {
    listeners: Vec<u64>,
    permits: usize,
    revoked: watch::Sender<()>,
}

struct Grants {
    sites: Mutex<BTreeMap<SocketAddr, Grant>>,
    changed: watch::Sender<()>,
}

pub(super) struct Proxy {
    _directory: tempfile::TempDir,
    pub(super) path: PathBuf,
    grants: Arc<Grants>,
    task: JoinHandle<()>,
}

impl Proxy {
    pub(super) fn new(idle: Duration) -> anyhow::Result<Self> {
        let directory = tempfile::Builder::new()
            .prefix("goblins-proxy-")
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()?;
        ensure_private_dir(directory.path())?;
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700))?;
        let path = directory.path().join("proxy.sock");
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        let grants = Arc::new(Grants {
            sites: Mutex::default(),
            changed: watch::channel(()).0,
        });
        let served = grants.clone();
        let task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                tokio::select! {
                    accepted = listener.accept(), if connections.len() < MAX_CONNECTIONS => {
                        let Ok((client, _)) = accepted else { break };
                        let grants = served.clone();
                        let pending = grants.changed.subscribe();
                        connections.spawn(serve(client, grants, pending, idle));
                    }
                    _ = connections.join_next(), if !connections.is_empty() => {}
                }
            }
        });
        Ok(Self {
            _directory: directory,
            path,
            grants,
            task,
        })
    }

    pub(super) fn allow(&self, address: SocketAddr, listeners: &[u64]) -> anyhow::Result<Permit> {
        let mut sites = self
            .grants
            .sites
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let grant = sites.entry(address).or_insert_with(|| Grant {
            listeners: listeners.to_vec(),
            permits: 0,
            revoked: watch::channel(()).0,
        });
        anyhow::ensure!(grant.listeners == listeners, "the local site changed");
        grant.permits += 1;
        Ok(Permit {
            grants: self.grants.clone(),
            address,
        })
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub struct Permit {
    grants: Arc<Grants>,
    address: SocketAddr,
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut sites = self
            .grants
            .sites
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let grant = sites
            .get_mut(&self.address)
            .expect("a live permit has a grant");
        grant.permits -= 1;
        if grant.permits == 0 {
            sites.remove(&self.address);
            self.grants.changed.send_replace(());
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

async fn listeners(address: SocketAddr) -> io::Result<Vec<u64>> {
    let path = if address.is_ipv6() {
        "/proc/net/tcp6"
    } else {
        "/proc/net/tcp"
    };
    let table = tokio::fs::read_to_string(path).await?;
    Ok(kernel::listeners(&table, address.is_ipv6())
        .into_iter()
        .filter(|(_, listener)| {
            listener.port == address.port() && kernel::dialed(listener.ip) == Some(address.ip())
        })
        .map(|(inode, _)| inode)
        .collect())
}

async fn serve(
    mut client: tokio::net::UnixStream,
    grants: Arc<Grants>,
    mut pending: watch::Receiver<()>,
    idle: Duration,
) -> io::Result<()> {
    let deadline = Instant::now() + HANDSHAKE_LIMIT;
    let requested = tokio::select! {
        biased;
        _ = pending.changed() => return Ok(()),
        result = tokio::time::timeout_at(deadline, target(&mut client)) => result??,
    };
    let Some((ip, port)) = requested else {
        return Ok(());
    };
    let granted = {
        let sites = grants.sites.lock().unwrap_or_else(PoisonError::into_inner);
        sites
            .iter()
            .find(|(address, _)| {
                address.port() == port
                    && address.ip().is_loopback()
                    && ip.is_none_or(|ip| ip == address.ip())
            })
            .map(|(&address, grant)| (address, grant.listeners.clone(), grant.revoked.subscribe()))
    };
    let Some((address, expected, mut revoked)) = granted else {
        return reply(&mut client, 2).await;
    };
    tokio::select! {
        biased;
        _ = revoked.changed() => Ok(()),
        result = async {
            let connected = tokio::time::timeout_at(deadline, connect(&mut client, address, &expected)).await??;
            if let Some(site) = connected {
                relay(client, site, idle).await;
            }
            Ok(())
        } => result,
    }
}

async fn connect(
    client: &mut tokio::net::UnixStream,
    address: SocketAddr,
    expected: &[u64],
) -> io::Result<Option<TcpStream>> {
    if listeners(address).await? != expected {
        reply(client, 2).await?;
        return Ok(None);
    }
    let Ok(site) = TcpStream::connect(address).await else {
        reply(client, 5).await?;
        return Ok(None);
    };
    if listeners(address).await? != expected {
        reply(client, 2).await?;
        return Ok(None);
    }
    reply(client, 0).await?;
    Ok(Some(site))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::{TcpListener, UnixStream};

    const DEADLINE: Duration = Duration::from_secs(10);

    async fn request(proxy: &Proxy, address: [u8; 4], port: u16) -> (u8, UnixStream) {
        let mut connection = UnixStream::connect(&proxy.path).await.unwrap();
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
    async fn private_proxy_files_ignore_a_permissive_umask() {
        use std::os::unix::fs::MetadataExt;
        const CHILD: &str = "TEST_PROXY_UMASK";
        if std::env::var_os(CHILD).is_none() {
            let mut child = crate::agents::async_agent_process(std::env::current_exe().unwrap());
            child
                .args([
                    "--exact",
                    "browser::proxy::tests::private_proxy_files_ignore_a_permissive_umask",
                ])
                .env(CHILD, "1")
                .kill_on_drop(true);
            let result = tokio::time::timeout(DEADLINE, child.output())
                .await
                .unwrap()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
            return;
        }
        unsafe { libc::umask(0) };
        let proxy = Proxy::new(IDLE_LIMIT).unwrap();

        for (path, mode) in [
            (proxy._directory.path(), 0o700),
            (proxy.path.as_path(), 0o600),
        ] {
            let metadata = path.symlink_metadata().unwrap();
            assert_eq!(metadata.uid(), unsafe { libc::geteuid() });
            assert_eq!(metadata.mode() & 0o777, mode);
        }
    }

    #[tokio::test]
    async fn the_last_permit_closes_open_and_pending_connections() {
        let site = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = site.local_addr().unwrap();
        let proxy = Proxy::new(IDLE_LIMIT).unwrap();
        let permit = proxy
            .allow(address, &listeners(address).await.unwrap())
            .unwrap();
        let (status, mut browser) = request(&proxy, [127, 0, 0, 1], address.port()).await;
        assert_eq!(status, 0);
        let (mut server, _) = tokio::time::timeout(DEADLINE, site.accept())
            .await
            .unwrap()
            .unwrap();
        let mut pending = UnixStream::connect(&proxy.path).await.unwrap();
        pending.write_all(&[5, 1, 0]).await.unwrap();
        let mut choice = [0; 2];
        tokio::time::timeout(DEADLINE, pending.read_exact(&mut choice))
            .await
            .unwrap()
            .unwrap();

        drop(permit);

        tokio::time::timeout(DEADLINE, async {
            assert_eq!(server.read(&mut choice).await.unwrap(), 0);
            assert_eq!(browser.read(&mut choice).await.unwrap(), 0);
            assert_eq!(pending.read(&mut choice).await.unwrap(), 0);
        })
        .await
        .expect("connections survived revocation");
    }

    #[tokio::test]
    async fn a_new_listener_cannot_inherit_a_live_grant() {
        let site = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = site.local_addr().unwrap();
        let proxy = Proxy::new(IDLE_LIMIT).unwrap();
        let _permit = proxy
            .allow(address, &listeners(address).await.unwrap())
            .unwrap();

        drop(site);
        let mut replacement = crate::agents::async_agent_process("/usr/bin/python3")
            .args([
                "-u",
                "-m",
                "http.server",
                &address.port().to_string(),
                "--bind",
                "127.0.0.1",
            ])
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut ready = [0; 7];
        tokio::time::timeout(
            DEADLINE,
            replacement.stdout.take().unwrap().read_exact(&mut ready),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(&ready, b"Serving");
        let (status, _) = request(&proxy, [127, 0, 0, 1], address.port()).await;

        assert_eq!(status, 2);
    }

    #[tokio::test]
    async fn the_proxy_forwards_only_a_granted_loopback_address() {
        let site = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = site.local_addr().unwrap();
        let proxy = Proxy::new(IDLE_LIMIT).unwrap();

        assert_eq!(request(&proxy, [127, 0, 0, 1], address.port()).await.0, 2);
        let permit = proxy
            .allow(address, &listeners(address).await.unwrap())
            .unwrap();
        assert_eq!(
            request(&proxy, [169, 254, 169, 254], address.port())
                .await
                .0,
            2
        );
        let (status, mut browser) = request(&proxy, [127, 0, 0, 1], address.port()).await;
        assert_eq!(status, 0);

        let (mut server, _) = site.accept().await.unwrap();
        server.write_all(b"site").await.unwrap();
        let mut payload = [0; 4];
        browser.read_exact(&mut payload).await.unwrap();
        assert_eq!(&payload, b"site");
        drop(permit);
        assert_eq!(request(&proxy, [127, 0, 0, 1], address.port()).await.0, 2);
    }

    #[tokio::test]
    async fn a_grant_to_one_project_never_opens_another_projects_proxy() {
        let site = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = site.local_addr().unwrap();
        let owner = Proxy::new(IDLE_LIMIT).unwrap();
        let other = Proxy::new(IDLE_LIMIT).unwrap();
        let _permit = owner
            .allow(address, &listeners(address).await.unwrap())
            .unwrap();

        let (owner_status, _owner_connection) =
            request(&owner, [127, 0, 0, 1], address.port()).await;
        let (other_status, _other_connection) =
            request(&other, [127, 0, 0, 1], address.port()).await;

        assert_eq!(owner_status, 0);
        assert_eq!(other_status, 2);
        assert_ne!(owner.path, other.path);
    }

    #[tokio::test]
    async fn two_grants_for_one_address_stay_open_until_both_are_released() {
        let site = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = site.local_addr().unwrap();
        let proxy = Proxy::new(IDLE_LIMIT).unwrap();
        let first = proxy
            .allow(address, &listeners(address).await.unwrap())
            .unwrap();
        let second = proxy
            .allow(address, &listeners(address).await.unwrap())
            .unwrap();

        drop(first);
        let (while_held, _connection) = request(&proxy, [127, 0, 0, 1], address.port()).await;
        drop(second);
        let (after_both, _closed) = request(&proxy, [127, 0, 0, 1], address.port()).await;

        assert_eq!((while_held, after_both), (0, 2));
    }

    #[tokio::test]
    async fn a_closed_project_removes_its_socket() {
        let proxy = Proxy::new(IDLE_LIMIT).unwrap();
        let path = proxy.path.clone();

        drop(proxy);

        assert!(!path.exists());
    }

    #[tokio::test]
    async fn a_connection_with_no_traffic_is_closed_after_the_idle_limit() {
        let site = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = site.local_addr().unwrap();
        let proxy = Proxy::new(Duration::from_millis(100)).unwrap();
        let _permit = proxy
            .allow(address, &listeners(address).await.unwrap())
            .unwrap();
        let (status, mut browser) = request(&proxy, [127, 0, 0, 1], address.port()).await;
        let (_server, _) = site.accept().await.unwrap();
        assert_eq!(status, 0);

        let mut byte = [0; 1];
        let closed = tokio::time::timeout(DEADLINE, browser.read(&mut byte))
            .await
            .expect("the idle connection was never closed");

        assert_eq!(closed.unwrap(), 0);
    }
}
