use std::{io, net::SocketAddr};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
};

#[cfg(windows)]
pub const CLIENT: &str = r#"import json, os, pathlib, sys
root, state, engine, attempt = sys.argv[1:]
commit = json.loads((pathlib.Path(root) / "selection.json").read_text())["selected"]
if len(commit) not in (40, 64) or any(c not in "0123456789abcdef" for c in commit):
    sys.exit(1)
binary = pathlib.Path(root) / "versions" / commit / "bin/goblinsd"
os.execv(binary, [binary, "--state-dir", state, "agent", "forward-sign-in", engine, attempt])"#;

async fn listen(
    reader: &mut (impl AsyncBufRead + Unpin),
    engine_port: u16,
) -> io::Result<TcpListener> {
    let mut line = String::new();
    reader.take(64).read_line(&mut line).await?;
    let address = line
        .strip_suffix('\n')
        .and_then(|text| text.parse::<SocketAddr>().ok())
        .filter(|address| {
            address.ip().is_loopback() && address.port() >= 1024 && address.port() != engine_port
        })
        .ok_or(io::ErrorKind::InvalidData)?;
    TcpListener::bind(address).await
}

async fn forward(
    listener: TcpListener,
    mut reader: impl AsyncBufRead + Unpin,
    mut writer: impl AsyncWrite + Unpin,
) -> io::Result<()> {
    let mut browser = tokio::select! {
        biased;
        ended = reader.fill_buf() => return ended.map(|_| ()),
        accepted = listener.accept() => accepted?.0,
    };
    drop(listener);
    let (mut input, mut output) = browser.split();
    let send = async {
        tokio::io::copy(&mut input, &mut writer).await?;
        writer.shutdown().await
    };
    tokio::select! {
        result = tokio::io::copy(&mut reader, &mut output) => result.map(|_| ()),
        sent = send => {
            sent?;
            tokio::io::copy(&mut reader, &mut output).await.map(|_| ())
        },
    }
}

#[cfg(windows)]
#[tauri::command]
pub async fn forward_sign_in(
    window: tauri::WebviewWindow,
    scope: tauri::ipc::CommandScope<String>,
    shell: tauri::State<'_, crate::Shell>,
    attempt: String,
) -> Result<(), &'static str> {
    use std::{process::Stdio, time::Duration};
    use tokio::{io::BufReader, process::Command, sync::Mutex};

    static ACTIVE: Mutex<Option<String>> = Mutex::const_new(None);
    const FAILED: &str = "Sign-in could not be forwarded";
    let page = window.url().map_err(|_| FAILED)?;
    let connected = shell.origin.lock().map_err(|_| FAILED)?.clone();
    let origin = page.origin().ascii_serialization();
    if window.label() != "workshop"
        || !crate::connection::is_engine_page(&page, connected.as_ref())
        || !scope.allows().iter().any(|allowed| **allowed == origin)
        || attempt.len() != 36
        || !attempt
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
    {
        return Err(FAILED);
    }

    let mut active = ACTIVE.lock().await;
    if active.as_ref() == Some(&attempt) {
        return Ok(());
    }
    let engine_port = page.port().ok_or(FAILED)?;
    let engine = shell.engine.clone();
    let requested = attempt.clone();
    let command =
        tauri::async_runtime::spawn_blocking(move || engine.sign_in_client(&page, &requested))
            .await
            .map_err(|_| FAILED)?
            .ok_or(FAILED)?;
    let mut child = Command::from(command)
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| FAILED)?;
    let mut reader = BufReader::new(child.stdout.take().ok_or(FAILED)?);
    let writer = child.stdin.take().ok_or(FAILED)?;
    let listener = tokio::time::timeout(Duration::from_secs(15), listen(&mut reader, engine_port))
        .await
        .map_err(|_| FAILED)?
        .map_err(|_| FAILED)?;
    *active = Some(attempt.clone());
    tauri::async_runtime::spawn(async move {
        let _ = forward(listener, reader, writer).await;
        let _ = child.kill().await;
        let mut active = ACTIVE.lock().await;
        if active.as_ref() == Some(&attempt) {
            *active = None;
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{BufReader, duplex},
        net::TcpStream,
    };

    #[tokio::test]
    async fn only_a_reported_unprivileged_loopback_port_can_be_bound() {
        for address in [
            "localhost:5555\n",
            "127.0.0.1:0\n",
            "127.0.0.1:80\n",
            "127.0.0.1:8888\n",
            "127.0.0.1:99999\n",
            "127.0.0.1:5555",
            "0.0.0.0:5555\n",
            "192.0.2.1:5555\n",
            "[::]:5555\n",
            "bad\n",
        ] {
            assert!(
                listen(&mut address.as_bytes(), 8888).await.is_err(),
                "{address}"
            );
        }
    }

    #[tokio::test]
    async fn a_callback_crosses_the_reported_port_in_both_directions_and_the_listener_closes() {
        let address = TcpListener::bind("127.0.0.1:0")
            .await
            .unwrap()
            .local_addr()
            .unwrap();
        let (mut engine, pipe) = duplex(128);
        engine
            .write_all(format!("{address}\n").as_bytes())
            .await
            .unwrap();
        let (read, write) = tokio::io::split(pipe);
        let mut reader = BufReader::new(read);
        let listener = listen(&mut reader, 1).await.unwrap();
        assert_eq!(listener.local_addr().unwrap(), address);
        let task = tokio::spawn(forward(listener, reader, write));
        let mut browser = TcpStream::connect(address).await.unwrap();
        browser.write_all(b"request").await.unwrap();
        let mut request = [0; 7];
        engine.read_exact(&mut request).await.unwrap();
        assert_eq!(&request, b"request");
        engine.write_all(b"response").await.unwrap();
        drop(engine);
        task.await.unwrap().unwrap();
        let mut received = Vec::new();
        browser.read_to_end(&mut received).await.unwrap();
        assert_eq!(received, b"response");
        assert!(TcpStream::connect(address).await.is_err());
    }

    #[tokio::test]
    async fn ending_an_attempt_closes_an_unused_listener_and_cuts_off_an_active_browser() {
        for connected in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let (mut engine, pipe) = duplex(128);
            let (read, write) = tokio::io::split(pipe);
            let task = tokio::spawn(forward(listener, BufReader::new(read), write));
            let mut browser = if connected {
                let mut browser = TcpStream::connect(address).await.unwrap();
                browser.write_all(b"x").await.unwrap();
                assert_eq!(engine.read_u8().await.unwrap(), b'x');
                Some(browser)
            } else {
                None
            };
            drop(engine);
            task.await.unwrap().unwrap();
            assert!(TcpStream::connect(address).await.is_err());
            if let Some(browser) = &mut browser {
                assert_eq!(browser.read(&mut [0]).await.unwrap(), 0);
            }
        }
    }
}
