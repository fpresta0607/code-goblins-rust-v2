use anyhow::{Context, Result, bail, ensure};
use goblinsd::{control::ConnectionInfo, engine_challenge};
use reqwest::{Client, Method, RequestBuilder, header::CONTENT_TYPE, redirect::Policy};
use serde_json::{Value, json};
use std::{net::SocketAddr, time::Duration};

const PROVING: Duration = Duration::from_secs(10);
const MAX_PROOF_ANSWER_BYTES: usize = 4096;

pub struct ProvenEngine {
    info: ConnectionInfo,
}

fn origin(address: SocketAddr) -> String {
    format!("http://{address}")
}

fn loopback_client() -> reqwest::ClientBuilder {
    Client::builder().no_proxy().redirect(Policy::none())
}

impl ProvenEngine {
    pub async fn prove(info: ConnectionInfo) -> Result<Option<Self>> {
        let nonce = engine_challenge::fresh_nonce().context("no random challenge could be made")?;
        let origin = origin(info.address);
        let sent = loopback_client()
            .timeout(PROVING)
            .build()?
            .post(format!("{origin}{}", engine_challenge::PATH))
            .header("Origin", &origin)
            .header(CONTENT_TYPE, "application/json")
            .body(json!({"nonce": nonce}).to_string())
            .send()
            .await;
        let mut response = match sent {
            Ok(response) => response,
            Err(error) if error.is_connect() => return Ok(None),
            Err(error) => bail!("it did not answer the challenge: {error}"),
        };
        ensure!(
            response.status().is_success(),
            "it answered the challenge with {}",
            response.status()
        );
        let mut answer = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            answer.extend_from_slice(&chunk);
            ensure!(
                answer.len() <= MAX_PROOF_ANSWER_BYTES,
                "its answer to the challenge is too long"
            );
        }
        let answer: Value =
            serde_json::from_slice(&answer).context("its answer to the challenge is not JSON")?;
        let proof = answer["proof"]
            .as_str()
            .context("its answer to the challenge holds no proof")?;
        ensure!(
            engine_challenge::proves(&info.instance, &nonce, info.address, proof),
            "its answer does not prove it holds this installation's token at this address"
        );
        Ok(Some(Self { info }))
    }

    pub fn address(&self) -> SocketAddr {
        self.info.address
    }

    pub fn request(&self, method: Method, path: &str, limit: Duration) -> Result<RequestBuilder> {
        let client = loopback_client().timeout(limit).build()?;
        Ok(self.authenticated(&client, method, path))
    }

    pub fn stream(&self, path: &str, connecting: Duration) -> Result<RequestBuilder> {
        let client = loopback_client().connect_timeout(connecting).build()?;
        Ok(self.authenticated(&client, Method::GET, path))
    }

    fn authenticated(&self, client: &Client, method: Method, path: &str) -> RequestBuilder {
        let origin = origin(self.info.address);
        client
            .request(method, format!("{origin}{path}"))
            .header("X-Goblins-Token", &self.info.instance)
            .header("Origin", origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Json, Router,
        body::Bytes,
        http::{HeaderMap, Uri},
    };
    use std::{
        net::TcpListener,
        sync::{Arc, Mutex},
    };

    const INSTANCE: &str = "fixture-instance";

    #[derive(Clone, Copy)]
    enum Answer {
        Right,
        Wrong,
        ForAnotherAddress,
        ForAnOldNonce,
    }

    struct Listener {
        address: SocketAddr,
        tokens_seen: Arc<Mutex<usize>>,
    }

    async fn listening(answering: Answer) -> Listener {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let tokens_seen = Arc::new(Mutex::new(0));
        let counted = tokens_seen.clone();
        let old_nonce = engine_challenge::fresh_nonce().unwrap();
        let router = Router::new().fallback(move |uri: Uri, headers: HeaderMap, body: Bytes| {
            let counted = counted.clone();
            let old_nonce = old_nonce.clone();
            async move {
                if headers.contains_key("x-goblins-token") {
                    *counted.lock().unwrap() += 1;
                }
                let nonce = serde_json::from_slice::<Value>(&body)
                    .ok()
                    .and_then(|body| body["nonce"].as_str().map(str::to_owned))
                    .unwrap_or_default();
                let other: SocketAddr = "127.0.0.1:9".parse().unwrap();
                let proof = match (uri.path() == engine_challenge::PATH, answering) {
                    (false, _) => return Json(json!({"accepted": true})),
                    (true, Answer::Right) => engine_challenge::answer(INSTANCE, &nonce, address),
                    (true, Answer::Wrong) => "00".repeat(32),
                    (true, Answer::ForAnotherAddress) => {
                        engine_challenge::answer(INSTANCE, &nonce, other)
                    }
                    (true, Answer::ForAnOldNonce) => {
                        engine_challenge::answer(INSTANCE, &old_nonce, address)
                    }
                };
                Json(json!({"proof": proof}))
            }
        });
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Listener {
            address,
            tokens_seen,
        }
    }

    fn record(address: SocketAddr) -> ConnectionInfo {
        ConnectionInfo {
            protocol_version: 1,
            address,
            instance: INSTANCE.into(),
            pid: 1,
        }
    }

    fn state_naming(address: SocketAddr) -> tempfile::TempDir {
        let state = tempfile::tempdir().unwrap();
        std::fs::set_permissions(
            state.path(),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        goblins_core::controller::write_json(
            &state.path().join("connection.json"),
            &record(address),
        )
        .unwrap();
        state
    }

    #[tokio::test]
    async fn a_listener_that_cannot_prove_it_holds_the_token_is_never_sent_it() {
        for answering in [
            Answer::Wrong,
            Answer::ForAnotherAddress,
            Answer::ForAnOldNonce,
        ] {
            let listener = listening(answering).await;
            let state = state_naming(listener.address);

            let proven = ProvenEngine::prove(record(listener.address)).await;
            let called = crate::call(state.path(), "GET", "/v2/resources", None).await;

            assert!(proven.is_err());
            assert!(called.is_err());
            assert_eq!(*listener.tokens_seen.lock().unwrap(), 0);
        }
    }

    #[tokio::test]
    async fn a_listener_that_answers_nothing_is_never_sent_the_token() {
        let silent = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = silent.local_addr().unwrap();
        let state = state_naming(address);
        let closing = std::thread::spawn(move || {
            let (connection, _) = silent.accept().unwrap();
            drop(connection);
            silent
        });

        let called = crate::call(state.path(), "GET", "/v2/resources", None).await;
        let silent = closing.join().unwrap();
        silent.set_nonblocking(true).unwrap();

        assert!(called.is_err());
        assert_eq!(
            silent.accept().map(|_| ()).map_err(|error| error.kind()),
            Err(std::io::ErrorKind::WouldBlock)
        );
    }

    #[tokio::test]
    async fn the_engine_that_holds_the_token_is_proven_and_only_then_sent_it() {
        let listener = listening(Answer::Right).await;

        let proven = ProvenEngine::prove(record(listener.address))
            .await
            .unwrap()
            .unwrap();
        let seen_before = *listener.tokens_seen.lock().unwrap();
        proven
            .request(Method::GET, "/v2/resources", PROVING)
            .unwrap()
            .send()
            .await
            .unwrap();

        assert_eq!(seen_before, 0);
        assert_eq!(*listener.tokens_seen.lock().unwrap(), 1);
    }

    #[tokio::test]
    async fn nothing_listening_is_reported_as_no_engine() {
        let address = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();

        assert!(
            ProvenEngine::prove(record(address))
                .await
                .unwrap()
                .is_none()
        );
    }
}
