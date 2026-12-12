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
            || (callback.is_localhost && callback.request_digest.is_none())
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
        let host = format!("localhost:{}", self.address.port());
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

    async fn connect(&self) -> io::Result<TcpStream> {
        let stream = TcpStream::connect(self.address).await?;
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
    let _probe = callback.connect().await?;
    if !callback.is_localhost {
        return Ok(None);
    }
    let socket = TcpSocket::new_v6()?;
    #[cfg(windows)]
    windows::exclusive(&socket)?;
    socket.bind((Ipv6Addr::LOCALHOST, callback.address.port()).into())?;
    let listener = socket.listen(MAX_CONNECTIONS as u32)?;
    Ok(Some(Relay { listener, callback }))
}

pub async fn forward(relay: Option<Relay>, mut lease: impl AsyncBufRead + Unpin) -> io::Result<()> {
    let Some(Relay { listener, callback }) = relay else {
        return lease.fill_buf().await.map(|_| ());
    };
    let mut active = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            ended = lease.fill_buf() => {
                active.shutdown().await;
                return ended.map(|_| ());
            }
            _ = active.join_next(), if !active.is_empty() => {}
            accepted = listener.accept(), if active.len() < MAX_CONNECTIONS => {
                let (browser,_) = accepted?;
                active.spawn(timeout(Duration::from_secs(10),callback.serve(browser)));
            }
        }
    }
}

#[cfg(windows)]
mod windows;

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(windows))]
    use tokio::io::{BufReader, duplex};

    fn announcement(port: u16, is_localhost: bool, state: &str) -> String {
        let digest: [u8; 32] = Sha256::digest(format!("/done\0{state}")).into();
        format!(
            "{}\n",
            serde_json::json!({"address":format!("127.0.0.1:{port}"),"is_localhost":is_localhost,"request_digest":digest})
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
                serde_json::json!({"address":address,"is_localhost":false,"request_digest":null})
            );
            assert!(Callback::parse(&line, 8888).is_err(), "{address}");
        }
        let line = announcement(4567, true, "");
        assert!(Callback::parse(line.trim(), 8888).is_err());
        let line = format!(
            "{}\n",
            serde_json::json!({"address":"127.0.0.1:4567","is_localhost":true,"request_digest":null})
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

    #[cfg(windows)]
    #[tokio::test]
    async fn an_unrelated_windows_listener_cannot_stand_in_for_wsl() {
        let other = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = other.local_addr().unwrap().port();
        let line = announcement(port, false, "");
        assert!(listen(&mut line.as_bytes(), 1).await.is_err());
    }

    #[cfg(not(windows))]
    #[tokio::test]
    async fn nat_and_mirrored_ipv4_need_no_relay_and_localhost_requires_both_addresses() {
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
        drop(relay);
        drop(agent);
        assert!(listen(&mut local.as_bytes(), 1).await.is_err());
    }

    #[cfg(not(windows))]
    #[tokio::test]
    async fn idle_and_forged_requests_do_not_consume_the_callback_and_lease_end_cuts_off_clients() {
        let agent = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = agent.local_addr().unwrap().port();
        let state = uuid::Uuid::from_u128(2).to_string();
        let line = announcement(port, true, &state);
        let relay = listen(&mut line.as_bytes(), 1).await.unwrap();
        let (mut probe, _) = agent.accept().await.unwrap();
        assert_eq!(probe.read(&mut [0]).await.unwrap(), 0);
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
