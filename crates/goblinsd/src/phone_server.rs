use axum::{
    Router,
    body::Body,
    extract::Request,
    middleware::{self, Next},
    response::Response,
};
use futures_util::{Stream, StreamExt};
use hyper_util::{
    rt::{TokioIo, TokioTimer},
    service::TowerToHyperService,
};
use std::{
    io,
    net::Shutdown,
    os::fd::OwnedFd,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    sync::{OwnedSemaphorePermit, Semaphore},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

pub(crate) const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const BODY_READ_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const MAX_OPEN_CONNECTIONS: usize = 64;

struct Counted {
    stream: TcpStream,
    _permit: OwnedSemaphorePermit,
}

impl AsyncRead for Counted {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl AsyncWrite for Counted {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(context, buffer)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

pub(crate) async fn serve(
    listener: TcpListener,
    router: Router,
    connections: usize,
    stop: CancellationToken,
    tasks: TaskTracker,
) {
    accept(&listener, router, connections, stop, tasks).await;
    if let Err(error) = release(listener)
        && error.kind() != io::ErrorKind::NotConnected
    {
        eprintln!("phone listener: {error}");
    }
}

fn release(listener: TcpListener) -> io::Result<()> {
    let socket = OwnedFd::from(listener.into_std()?);
    std::net::TcpStream::from(socket).shutdown(Shutdown::Both)
}

async fn accept(
    listener: &TcpListener,
    router: Router,
    connections: usize,
    stop: CancellationToken,
    tasks: TaskTracker,
) {
    let router = router.layer(middleware::from_fn(bounded_body));
    let open = Arc::new(Semaphore::new(connections));
    loop {
        let permit = tokio::select! {
            biased;
            () = stop.cancelled() => return,
            permit = open.clone().acquire_owned() => match permit {
                Ok(permit) => permit,
                Err(_) => return,
            },
        };
        let accepted = tokio::select! {
            biased;
            () = stop.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        let stream = match accepted {
            Ok((stream, _)) => stream,
            Err(error) if is_connection_error(&error) => continue,
            Err(error) => {
                eprintln!("phone listener: {error}");
                return;
            }
        };
        let service = TowerToHyperService::new(router.clone());
        let stop = stop.clone();
        tasks.spawn(async move {
            let connection = hyper::server::conn::http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_READ_TIMEOUT)
                .serve_connection(
                    TokioIo::new(Counted {
                        stream,
                        _permit: permit,
                    }),
                    service,
                )
                .with_upgrades();
            tokio::pin!(connection);
            let served = tokio::select! {
                () = stop.cancelled() => {
                    connection.as_mut().graceful_shutdown();
                    connection.await
                }
                result = &mut connection => result,
            };
            if let Err(error) = served {
                eprintln!("phone connection: {error}");
            }
        });
    }
}

fn is_connection_error(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    )
}

fn stall_bounded<S>(chunks: S) -> impl Stream<Item = Result<axum::body::Bytes, io::Error>>
where
    S: Stream<Item = Result<axum::body::Bytes, axum::Error>> + Unpin,
{
    futures_util::stream::unfold(Some(chunks), |chunks| async move {
        let mut chunks = chunks?;
        match tokio::time::timeout(BODY_READ_TIMEOUT, chunks.next()).await {
            Ok(Some(Ok(chunk))) => Some((Ok(chunk), Some(chunks))),
            Ok(Some(Err(error))) => Some((Err(io::Error::other(error)), None)),
            Ok(None) => None,
            Err(_) => Some((
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the request body stalled",
                )),
                None,
            )),
        }
    })
}

async fn bounded_body(request: Request, next: Next) -> Response {
    let (parts, body) = request.into_parts();
    let body = Body::from_stream(stall_bounded(body.into_data_stream()));
    next.run(Request::from_parts(parts, body)).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        extract::ws::WebSocketUpgrade,
        routing::{get, post},
    };
    use std::os::fd::AsFd;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpStream,
    };

    async fn listening(connections: usize) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let router = Router::new()
            .route("/", get(|| async { "ok" }))
            .route("/echo", post(|body: String| async move { body }))
            .route(
                "/ws",
                get(|upgrade: WebSocketUpgrade| async move {
                    upgrade.on_upgrade(|mut socket| async move {
                        while let Some(Ok(_)) = socket.recv().await {}
                    })
                }),
            );
        tokio::spawn(serve(
            listener,
            router,
            connections,
            CancellationToken::new(),
            TaskTracker::new(),
        ));
        port
    }

    async fn reply(stream: &mut TcpStream, within: Duration) -> Option<String> {
        let mut answer = Vec::new();
        tokio::time::timeout(within, stream.read_to_end(&mut answer))
            .await
            .ok()
            .map(|_| String::from_utf8_lossy(&answer).into_owned())
    }

    #[tokio::test]
    async fn a_stopped_listener_frees_its_port_while_a_starting_process_holds_its_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let _inherited = listener.as_fd().try_clone_to_owned().unwrap();
        let stop = CancellationToken::new();
        stop.cancel();

        serve(listener, Router::new(), 1, stop, TaskTracker::new()).await;

        TcpListener::bind(address).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_that_never_finishes_its_headers_is_closed() {
        let port = listening(4).await;
        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: phone\r\n")
            .await
            .unwrap();

        let mut answer = Vec::new();
        client.read_to_end(&mut answer).await.unwrap();

        assert!(!String::from_utf8_lossy(&answer).contains(" 200 "));
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_body_that_stalls_is_cut_off() {
        let port = listening(4).await;
        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        client
            .write_all(
                b"POST /echo HTTP/1.1\r\nHost: phone\r\nConnection: close\r\nContent-Length: 100\r\n\r\nten bytes.",
            )
            .await
            .unwrap();

        let mut answer = Vec::new();
        client.read_to_end(&mut answer).await.unwrap();

        assert!(!String::from_utf8_lossy(&answer).contains(" 200 "));
    }

    #[tokio::test]
    async fn connections_beyond_the_bound_wait_until_one_closes() {
        let port = listening(2).await;
        let first = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let _second = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let mut third = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        third
            .write_all(b"GET / HTTP/1.1\r\nHost: phone\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();

        let while_full = reply(&mut third, Duration::from_secs(1)).await;
        drop(first);
        let once_one_closed = reply(&mut third, Duration::from_secs(1)).await;

        assert!(while_full.is_none());
        assert!(once_one_closed.is_some_and(|answer| answer.starts_with("HTTP/1.1 200")));
    }

    #[tokio::test]
    async fn an_upgraded_socket_still_counts_against_the_bound() {
        let port = listening(1).await;
        let nonce = format!("{}==", &uuid::Uuid::new_v4().simple().to_string()[..22]);
        let mut socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        socket
            .write_all(
                format!(
                    "GET /ws HTTP/1.1\r\nHost: phone\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
                     Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {nonce}\r\n\r\n"
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        let mut head = [0_u8; 12];
        socket.read_exact(&mut head).await.unwrap();
        let mut waiting = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        waiting
            .write_all(b"GET / HTTP/1.1\r\nHost: phone\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();

        let while_upgraded = reply(&mut waiting, Duration::from_secs(1)).await;
        drop(socket);
        let once_closed = reply(&mut waiting, Duration::from_secs(1)).await;

        assert_eq!(&head, b"HTTP/1.1 101");
        assert!(while_upgraded.is_none());
        assert!(once_closed.is_some_and(|answer| answer.starts_with("HTTP/1.1 200")));
    }
}
