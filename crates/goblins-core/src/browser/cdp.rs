use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{
        AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
        BufReader,
    },
    sync::{broadcast, oneshot, watch},
};

pub const MAX_MESSAGE_BYTES: usize = 8 * 1024 * 1024;
const CALL_LIMIT: Duration = Duration::from_secs(30);
const HEARD_EVENTS: usize = 512;

#[derive(Debug, Clone)]
pub struct Event {
    pub method: String,
    pub params: Value,
    pub session_id: Option<String>,
}

type Waiting = Mutex<BTreeMap<u64, oneshot::Sender<Result<Value>>>>;

pub struct Cdp {
    next: AtomicU64,
    waiting: Arc<Waiting>,
    events: broadcast::Sender<Event>,
    outgoing: tokio::sync::Mutex<Box<dyn AsyncWrite + Send + Unpin>>,
    closed: watch::Receiver<()>,
}

impl Cdp {
    pub(super) fn new(
        reader: impl AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + Unpin + 'static,
        tasks: &tokio_util::task::TaskTracker,
    ) -> Arc<Self> {
        let waiting: Arc<Waiting> = Arc::default();
        let (events, _) = broadcast::channel(HEARD_EVENTS);
        let (close, closed) = watch::channel(());
        tasks.spawn(listen(reader, waiting.clone(), events.clone(), close));
        Arc::new(Self {
            next: AtomicU64::new(1),
            waiting,
            events,
            outgoing: tokio::sync::Mutex::new(Box::new(writer)),
            closed,
        })
    }

    pub fn is_closed(&self) -> bool {
        self.closed.has_changed().is_err()
    }

    pub(crate) async fn closed(&self) {
        let _ = self.closed.clone().changed().await;
    }

    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    pub async fn call(&self, method: &str, params: Value, session: Option<&str>) -> Result<Value> {
        if self.is_closed() {
            bail!("the browser closed its connection");
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        let (answer, answered) = oneshot::channel();
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, answer);
        let mut bytes = serde_json::to_vec(&message)?;
        bytes.push(0);
        let written = {
            let mut outgoing = self.outgoing.lock().await;
            match outgoing.write_all(&bytes).await {
                Ok(()) => outgoing.flush().await,
                Err(error) => Err(error),
            }
        };
        if let Err(error) = written {
            self.waiting
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&id);
            return Err(error).context("the browser stopped reading");
        }
        let answer = tokio::time::timeout(CALL_LIMIT, async {
            tokio::select! {
                biased;
                answer = answered => answer.map_err(|_| anyhow!("the browser closed its connection"))?,
                _ = self.closed() => bail!("the browser closed its connection"),
            }
        })
        .await;
        match answer {
            Ok(answer) => answer,
            Err(_) => {
                self.waiting
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&id);
                bail!("the browser did not answer {method} in time")
            }
        }
    }
}

async fn listen(
    reader: impl AsyncRead + Send + Unpin,
    waiting: Arc<Waiting>,
    events: broadcast::Sender<Event>,
    close: watch::Sender<()>,
) {
    let mut reader = BufReader::new(reader);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let read = (&mut reader)
            .take(MAX_MESSAGE_BYTES as u64 + 1)
            .read_until(0, &mut buffer)
            .await;
        match read {
            Ok(0) | Err(_) => break,
            Ok(_) if buffer.last() == Some(&0) => {}
            Ok(read) if read > MAX_MESSAGE_BYTES => {
                if !skip_past_end(&mut reader).await {
                    break;
                }
                eprintln!(
                    "the browser sent a message over {} MiB; it was dropped",
                    MAX_MESSAGE_BYTES / 1024 / 1024
                );
                continue;
            }
            Ok(_) => break,
        }
        buffer.pop();
        let Ok(message) = serde_json::from_slice::<Value>(&buffer) else {
            break;
        };
        if let Some(id) = message.get("id").and_then(Value::as_u64) {
            let answer = waiting
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&id);
            if let Some(answer) = answer {
                let result = match message.get("error") {
                    Some(error) => Err(anyhow!(
                        "{}",
                        error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("the browser refused the call")
                    )),
                    None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
                };
                let _ = answer.send(result);
            }
        } else if let Some(method) = message.get("method").and_then(Value::as_str) {
            let _ = events.send(Event {
                method: method.into(),
                params: message.get("params").cloned().unwrap_or(Value::Null),
                session_id: message
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .map(Into::into),
            });
        }
    }
    drop(close);
    waiting
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
}

async fn skip_past_end(reader: &mut (impl AsyncBufRead + Unpin)) -> bool {
    loop {
        let chunk = match reader.fill_buf().await {
            Ok(chunk) if !chunk.is_empty() => chunk,
            _ => return false,
        };
        if let Some(end) = chunk.iter().position(|byte| *byte == 0) {
            reader.consume(end + 1);
            return true;
        }
        let length = chunk.len();
        reader.consume(length);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_call_gets_its_own_answer_and_events_are_heard() {
        let (engine, browser) = tokio::io::duplex(1 << 16);
        let (engine_read, engine_write) = tokio::io::split(engine);
        let cdp = Cdp::new(engine_read, engine_write, &Default::default());
        let mut heard = cdp.events();
        let (mut browser_read, mut browser_write) = tokio::io::split(browser);
        tokio::spawn(async move {
            let mut bytes = Vec::new();
            loop {
                let mut byte = [0u8];
                browser_read.read_exact(&mut byte).await.unwrap();
                if byte[0] == 0 {
                    break;
                }
                bytes.push(byte[0]);
            }
            let asked: Value = serde_json::from_slice(&bytes).unwrap();
            let event = json!({"method": "Page.loadEventFired", "params": {}, "sessionId": "s1"});
            let answer = json!({"id": asked["id"], "result": {"echo": asked["method"]}});
            for message in [event, answer] {
                let mut written = serde_json::to_vec(&message).unwrap();
                written.push(0);
                browser_write.write_all(&written).await.unwrap();
            }
        });

        let answer = cdp
            .call("Browser.getVersion", json!({}), None)
            .await
            .unwrap();

        assert_eq!(answer["echo"], "Browser.getVersion");
        let event = heard.recv().await.unwrap();
        assert_eq!(event.method, "Page.loadEventFired");
        assert_eq!(event.session_id.as_deref(), Some("s1"));
    }

    #[tokio::test]
    async fn an_oversize_message_is_dropped_and_the_pipe_stays_open() {
        let (engine, browser) = tokio::io::duplex(1 << 16);
        let (engine_read, engine_write) = tokio::io::split(engine);
        let cdp = Cdp::new(engine_read, engine_write, &Default::default());
        let (mut browser_read, mut browser_write) = tokio::io::split(browser);
        tokio::spawn(async move {
            let mut asked = Vec::new();
            loop {
                let mut byte = [0u8];
                browser_read.read_exact(&mut byte).await.unwrap();
                if byte[0] == 0 {
                    break;
                }
                asked.push(byte[0]);
            }
            let asked: Value = serde_json::from_slice(&asked).unwrap();
            let mut oversize =
                br#"{"method":"Network.requestWillBeSent","params":{"postData":""#.to_vec();
            oversize.resize(MAX_MESSAGE_BYTES + 1024, b'x');
            oversize.extend(b"\"}}\0");
            browser_write.write_all(&oversize).await.unwrap();
            let mut answer =
                serde_json::to_vec(&json!({"id": asked["id"], "result": {"still": "open"}}))
                    .unwrap();
            answer.push(0);
            browser_write.write_all(&answer).await.unwrap();
            let mut rest = Vec::new();
            browser_read.read_to_end(&mut rest).await.unwrap();
        });

        let answer = cdp
            .call("Browser.getVersion", json!({}), None)
            .await
            .unwrap();

        assert_eq!(answer["still"], "open");
        assert!(!cdp.is_closed());
    }

    #[tokio::test]
    async fn a_closed_browser_fails_waiting_calls() {
        let (engine, browser) = tokio::io::duplex(1 << 16);
        let (engine_read, engine_write) = tokio::io::split(engine);
        let cdp = Cdp::new(engine_read, engine_write, &Default::default());
        drop(browser);

        let failed = cdp.call("Browser.getVersion", json!({}), None).await;

        assert!(failed.is_err());
    }
}
