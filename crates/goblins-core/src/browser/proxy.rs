use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream},
    task::{JoinHandle, JoinSet},
};

use super::Leases;

const MAX_CONNECTIONS: usize = 128;
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(5);

pub(super) struct LocalProxy {
    pub(super) port: u16,
    task: JoinHandle<()>,
}

impl Drop for LocalProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl LocalProxy {
    pub(super) async fn start(leases: Arc<Mutex<Leases>>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let task = tokio::spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                tokio::select! {
                    accepted = listener.accept(), if connections.len() < MAX_CONNECTIONS => {
                        let Ok((mut client, _)) = accepted else { break };
                        let leases = leases.clone();
                        connections.spawn(async move {
                            if let Ok(Ok(Some(mut site))) =
                                tokio::time::timeout(HANDSHAKE_LIMIT, connect(&mut client, &leases)).await
                            {
                                let _ = copy_bidirectional(&mut client, &mut site).await;
                            }
                        });
                    }
                    _ = connections.join_next(), if !connections.is_empty() => {}
                }
            }
        });
        Ok(Self { port, task })
    }
}

async fn target(client: &mut TcpStream) -> io::Result<Option<(Option<IpAddr>, u16)>> {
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

async fn reply(client: &mut TcpStream, code: u8) -> io::Result<()> {
    client.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]).await
}

async fn connect(client: &mut TcpStream, leases: &Mutex<Leases>) -> io::Result<Option<TcpStream>> {
    let Some((ip, port)) = target(client).await? else {
        return Ok(None);
    };
    let address = {
        let leases = leases.lock().unwrap_or_else(PoisonError::into_inner);
        leases.destinations.keys().copied().find(|address| {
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

    async fn request(proxy: &LocalProxy, address: [u8; 4], port: u16) -> (u8, TcpStream) {
        let mut connection = TcpStream::connect((Ipv4Addr::LOCALHOST, proxy.port))
            .await
            .unwrap();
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
        let leases = Arc::new(Mutex::new(Leases::default()));
        let proxy = LocalProxy::start(leases.clone()).await.unwrap();

        assert_eq!(request(&proxy, [127, 0, 0, 1], address.port()).await.0, 2);
        leases.lock().unwrap().destinations.insert(address, 1);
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
        leases.lock().unwrap().destinations.clear();
        assert_eq!(request(&proxy, [127, 0, 0, 1], address.port()).await.0, 2);
    }
}
