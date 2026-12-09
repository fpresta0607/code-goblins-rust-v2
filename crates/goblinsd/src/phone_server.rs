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
use std::{io, sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::Semaphore};
use tokio_util::sync::CancellationToken;

pub(crate) const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const BODY_READ_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const MAX_OPEN_CONNECTIONS: usize = 64;

pub(crate) async fn serve(
    listener: TcpListener,
    router: Router,
    connections: usize,
    stop: CancellationToken,
) {
    let router = router.layer(middleware::from_fn(bounded_body));
    let open = Arc::new(Semaphore::new(connections));
    loop {
        let permit = tokio::select! {
            () = stop.cancelled() => return,
            permit = open.clone().acquire_owned() => match permit {
                Ok(permit) => permit,
                Err(_) => return,
            },
        };
        let accepted = tokio::select! {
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
        tokio::spawn(async move {
            let _permit = permit;
            let connection = hyper::server::conn::http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_READ_TIMEOUT)
                .serve_connection(TokioIo::new(stream), service)
                .with_upgrades();
            tokio::select! {
                () = stop.cancelled() => {}
                served = connection => if let Err(error) = served {
                    eprintln!("phone connection: {error}");
                },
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
    use axum::routing::{get, post};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpStream,
    };

    async fn listening(connections: usize) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let router = Router::new()
            .route("/", get(|| async { "ok" }))
            .route("/echo", post(|body: String| async move { body }));
        tokio::spawn(serve(listener, router, connections, CancellationToken::new()));
        port
    }

    async fn reply(stream: &mut TcpStream, within: Duration) -> Option<String> {
        let mut answer = Vec::new();
        tokio::time::timeout(within, stream.read_to_end(&mut answer))
            .await
            .ok()
            .map(|_| String::from_utf8_lossy(&answer).into_owned())
    }

    #[tokio::test(start_paused = true)]
    async fn a_connection_that_never_finishes_its_headers_is_closed() {
        let port = listening(4).await;
        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: phone\r\n")
            .await
            .unwrap();

        let answer = reply(&mut client, HEADER_READ_TIMEOUT * 2).await;

        assert!(answer.is_some(), "the connection stayed open");
        assert!(!answer.unwrap().contains(" 200 "));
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

        let answer = reply(&mut client, BODY_READ_TIMEOUT * 2).await;

        assert!(answer.is_some(), "the stalled request was never answered");
        assert!(!answer.unwrap().contains(" 200 "));
    }

    #[tokio::test(start_paused = true)]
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
}
