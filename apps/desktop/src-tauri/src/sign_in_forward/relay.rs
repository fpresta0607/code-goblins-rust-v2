use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    io,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpSocket, TcpStream},
    task::JoinSet,
    time::timeout,
};

const MAX_REQUEST: usize = 16 * 1024;
const MAX_RESPONSE: u64 = 1024 * 1024;
const MAX_CONNECTIONS: usize = 8;
const REFUSED: &[u8] = b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\nContent-Length: 0\r\n\r\n";

#[derive(Deserialize, Clone, Copy)]
struct Callback {
    address: SocketAddr,
    is_localhost: bool,
    via_ipv6: bool,
    request_digest: Option<[u8; 32]>,
}

pub struct Relay {
    listener: TcpListener,
    callback: Callback,
}

impl Callback {
    fn parse(line: &str, engine_port: u16) -> io::Result<Self> {
        let callback: Self =
            serde_json::from_str(line.strip_suffix('\n').ok_or(io::ErrorKind::InvalidData)?)?;
        if callback.address.ip() != Ipv4Addr::LOCALHOST
            || callback.address.port() < 1024
            || callback.address.port() == engine_port
            || ((callback.is_localhost || callback.via_ipv6) && callback.request_digest.is_none())
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(callback)
    }

    fn request(&self, bytes: &[u8]) -> Option<String> {
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut request = httparse::Request::new(&mut headers);
        if request.parse(bytes).ok()? != httparse::Status::Complete(bytes.len())
            || request.method != Some("GET")
            || request.version != Some(1)
        {
            return None;
        }
        let host = if self.is_localhost {
            format!("localhost:{}", self.address.port())
        } else {
            self.address.to_string()
        };
        let mut hosts = request
            .headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case("host"));
        if !hosts.next()?.value.eq_ignore_ascii_case(host.as_bytes())
            || hosts.next().is_some()
            || request.headers.iter().any(|h| {
                h.name.eq_ignore_ascii_case("transfer-encoding")
                    || h.name.eq_ignore_ascii_case("content-length")
            })
        {
            return None;
        }
        let target = request.path?;
        let (path, query) = target.split_once('?')?;
        if !path.starts_with('/') || target.contains(['#', '\\']) || !target.is_ascii() {
            return None;
        }
        let mut states =
            url::form_urlencoded::parse(query.as_bytes()).filter(|(key, _)| key == "state");
        let (_, state) = states.next()?;
        if states.next().is_some() || state.is_empty() || state.contains('\u{fffd}') {
            return None;
        }
        let digest: [u8; 32] = Sha256::new()
            .chain_update(path)
            .chain_update([0])
            .chain_update(state.as_bytes())
            .finalize()
            .into();
        if digest != self.request_digest? {
            return None;
        }
        Some(format!(
            "GET {target} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
        ))
    }

    fn destination(&self) -> SocketAddr {
        if self.via_ipv6 {
            (Ipv6Addr::LOCALHOST, self.address.port()).into()
        } else {
            self.address
        }
    }

    async fn connect(&self) -> io::Result<TcpStream> {
        let stream = TcpStream::connect(self.destination()).await?;
        #[cfg(windows)]
        windows::verify_peer(&stream)?;
        Ok(stream)
    }

    async fn serve(self, mut browser: TcpStream) -> io::Result<()> {
        let mut bytes = vec![0; MAX_REQUEST];
        let mut count = 0;
        while count < MAX_REQUEST {
            let size = browser.read(&mut bytes[count..]).await?;
            if size == 0 {
                return Ok(());
            }
            let start = count.saturating_sub(3);
            count += size;
            if bytes[start..count].windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        let Some(request) = self.request(&bytes[..count]) else {
            return browser.write_all(REFUSED).await;
        };
        let mut agent = self.connect().await?;
        agent.write_all(request.as_bytes()).await?;
        tokio::io::copy(&mut agent.take(MAX_RESPONSE), &mut browser).await?;
        Ok(())
    }
}

pub async fn listen(
    reader: &mut (impl AsyncBufRead + Unpin),
    engine_port: u16,
) -> io::Result<Option<Relay>> {
    let mut line = String::new();
    reader.take(512).read_line(&mut line).await?;
    let callback = Callback::parse(&line, engine_port)?;
    #[cfg(windows)]
    tokio::select! {
        biased;
        _ = reader.fill_buf() => return Err(io::ErrorKind::UnexpectedEof.into()),
        ready = windows::wait_for_listener(callback.destination()) => ready?,
    }
    if !callback.is_localhost && !callback.via_ipv6 {
        return Ok(None);
    }
    let (socket, bind) = if callback.via_ipv6 {
        (TcpSocket::new_v4()?, callback.address)
    } else {
        (
            TcpSocket::new_v6()?,
            (Ipv6Addr::LOCALHOST, callback.address.port()).into(),
        )
    };
    #[cfg(windows)]
    windows::exclusive(&socket)?;
    socket.bind(bind)?;
    let listener = socket.listen(MAX_CONNECTIONS as u32)?;
    Ok(Some(Relay { listener, callback }))
}

pub async fn forward(relay: Option<Relay>, mut lease: impl AsyncBufRead + Unpin) -> io::Result<()> {
    let Some(Relay { listener, callback }) = relay else {
        return lease.fill_buf().await.map(|_| ());
    };
    accept_until_end(callback, lease, || listener.accept()).await
}

async fn accept_until_end<F>(
    callback: Callback,
    mut lease: impl AsyncBufRead + Unpin,
    mut accept: impl FnMut() -> F,
) -> io::Result<()>
where
    F: Future<Output = io::Result<(TcpStream, SocketAddr)>>,
{
    let mut active = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            ended = lease.fill_buf() => {
                active.shutdown().await;
                return ended.map(|_| ());
            }
            _ = active.join_next(), if !active.is_empty() => {}
            accepted = accept(), if active.len() < MAX_CONNECTIONS => {
                if let Ok((browser,_)) = accepted {
                    active.spawn(timeout(Duration::from_secs(10),callback.serve(browser)));
                }
            }
        }
    }
}

#[cfg(windows)]
mod windows;

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{BufReader, duplex};

    fn announcement(port: u16, is_localhost: bool, state: &str) -> String {
        let digest: [u8; 32] = Sha256::digest(format!("/done\0{state}")).into();
        format!(
            "{}\n",
            serde_json::json!({"address":format!("127.0.0.1:{port}"),"is_localhost":is_localhost,"via_ipv6":false,"request_digest":digest})
        )
    }

    #[test]
    fn refuses_bad_lease_addresses_the_engine_port_and_missing_state() {
        for address in [
            "localhost:5555",
            "127.0.0.1:0",
            "127.0.0.1:80",
            "127.0.0.1:8888",
            "127.0.0.1:99999",
            "127.0.0.2:5555",
            "0.0.0.0:5555",
            "192.0.2.1:5555",
            "[::]:5555",
            "[::1]:5555",
            "bad",
        ] {
            let line = format!(
                "{}\n",
                serde_json::json!({"address":address,"is_localhost":false,"via_ipv6":false,"request_digest":null})
            );
            assert!(Callback::parse(&line, 8888).is_err(), "{address}");
        }
        let line = announcement(4567, true, "");
        assert!(Callback::parse(line.trim(), 8888).is_err());
        let line = format!(
            "{}\n",
            serde_json::json!({"address":"127.0.0.1:4567","is_localhost":true,"via_ipv6":false,"request_digest":null})
        );
        assert!(Callback::parse(&line, 8888).is_err());
    }

    #[test]
    fn only_the_expected_get_survives_and_browser_headers_are_removed() {
        let state = uuid::Uuid::from_u128(1).to_string();
        let callback = Callback::parse(&announcement(4567, true, &state), 8888).unwrap();
        let valid = format!("GET /done?state={state} HTTP/1.1\r\nHost: localhost:4567\r\n");
        for invalid in [
            valid.replace("GET", "POST"),
            valid.replace("/done", "/wrong"),
            valid.replace("state=", "other="),
            valid.replace("state=", "state=other&state="),
            valid.replace("state=", "state=x"),
            valid.replace("localhost", "127.0.0.1"),
            valid.replace("4567", "4568"),
            valid.replace("Host:", "Other:"),
            format!("{valid}Host: localhost:4567\r\n"),
            format!("{valid}Content-Length: 1\r\n"),
            format!("{valid}Transfer-Encoding: chunked\r\n"),
            format!("{valid}\r\n{valid}"),
        ] {
            assert!(
                callback
                    .request(format!("{invalid}\r\n").as_bytes())
                    .is_none()
            );
        }
        assert_eq!(
            callback.request(format!("{valid}X-Extra: value\r\n\r\n").as_bytes()),
            Some(format!("{valid}Connection: close\r\n\r\n"))
        );
    }

    #[tokio::test]
    async fn an_accept_error_keeps_the_lease_open_for_the_next_connection() {
        let (end, lease) = duplex(1);
        let mut end = Some(end);
        let callback = Callback::parse(&announcement(4567, true, ""), 1).unwrap();
        let mut attempts = 0;
        accept_until_end(callback, BufReader::new(lease), || {
            attempts += 1;
            if attempts == 2 {
                drop(end.take());
            }
            std::future::ready(Err(io::ErrorKind::ConnectionAborted.into()))
        })
        .await
        .unwrap();
        assert_eq!(attempts, 2);
    }

    #[cfg(not(windows))]
    #[tokio::test]
    async fn an_ipv6_only_wsl_publication_uses_the_same_port_and_the_advertised_host() {
        let agent = TcpListener::bind("[::1]:0").await.unwrap();
        let port = agent.local_addr().unwrap().port();
        let state = uuid::Uuid::from_u128(3).to_string();
        for is_localhost in [true, false] {
            let line = announcement(port, is_localhost, &state)
                .replace("\"via_ipv6\":false", "\"via_ipv6\":true");
            let relay = listen(&mut line.as_bytes(), 1).await.unwrap().unwrap();
            assert_eq!(
                relay.listener.local_addr().unwrap(),
                (Ipv4Addr::LOCALHOST, port).into()
            );
            assert_eq!(relay.callback.destination(), agent.local_addr().unwrap());
            let host = if is_localhost {
                "localhost"
            } else {
                "127.0.0.1"
            };
            let request =
                format!("GET /done?state={state} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n");
            assert!(relay.callback.request(request.as_bytes()).is_some());
        }
    }

    #[cfg(not(windows))]
    #[tokio::test]
    async fn setup_does_not_consume_a_one_shot_callback() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        for is_localhost in [true, false] {
            let line = announcement(port, is_localhost, "");
            let _relay = listen(&mut line.as_bytes(), 1).await.unwrap();
            assert_eq!(
                listener.accept().unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
        }
    }

    #[cfg(not(windows))]
    #[tokio::test]
    async fn ipv4_needs_no_relay_and_localhost_requires_an_exclusive_ipv6_address() {
        let agent = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = agent.local_addr().unwrap().port();
        let occupied = TcpListener::bind((Ipv6Addr::LOCALHOST, port))
            .await
            .unwrap();
        let direct = announcement(port, false, "");
        assert!(listen(&mut direct.as_bytes(), 1).await.unwrap().is_none());
        let local = announcement(port, true, "");
        assert!(listen(&mut local.as_bytes(), 1).await.is_err());
        drop(occupied);
        let relay = listen(&mut local.as_bytes(), 1).await.unwrap().unwrap();
        assert_eq!(
            relay.listener.local_addr().unwrap(),
            (Ipv6Addr::LOCALHOST, port).into()
        );
    }

    #[cfg(not(windows))]
    #[tokio::test]
    async fn idle_and_forged_requests_do_not_consume_the_callback_and_lease_end_cuts_off_clients() {
        let agent = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = agent.local_addr().unwrap().port();
        let state = uuid::Uuid::from_u128(2).to_string();
        let line = announcement(port, true, &state);
        let relay = listen(&mut line.as_bytes(), 1).await.unwrap();
        let (end, lease) = duplex(1);
        let task = tokio::spawn(forward(relay, BufReader::new(lease)));
        let address = (Ipv6Addr::LOCALHOST, port);
        let mut idle = TcpStream::connect(address).await.unwrap();
        let valid = format!("GET /done?state={state} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n");
        for invalid in [
            valid.replace("GET", "POST"),
            valid.replace("state=", "state=wrong"),
            "x".repeat(MAX_REQUEST),
        ] {
            let mut browser = TcpStream::connect(address).await.unwrap();
            browser.write_all(invalid.as_bytes()).await.unwrap();
            let mut reply = Vec::new();
            browser.read_to_end(&mut reply).await.unwrap();
            assert_eq!(reply, REFUSED);
        }
        for _ in 0..2 {
            let mut browser = TcpStream::connect(address).await.unwrap();
            browser.write_all(valid.as_bytes()).await.unwrap();
            let (connection, _) = agent.accept().await.unwrap();
            let mut connection = BufReader::new(connection);
            let mut line = String::new();
            connection.read_line(&mut line).await.unwrap();
            assert!(valid.starts_with(&line));
            connection.write_all(b"answer").await.unwrap();
            let mut response = [0; 6];
            browser.read_exact(&mut response).await.unwrap();
            assert_eq!(&response, b"answer");
        }
        drop(end);
        task.await.unwrap().unwrap();
        assert!(TcpStream::connect(address).await.is_err());
        assert_eq!(idle.read(&mut [0]).await.unwrap(), 0);
    }
}
