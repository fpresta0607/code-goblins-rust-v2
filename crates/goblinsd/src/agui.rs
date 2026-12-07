//! Read-only AG-UI observation of an existing durable native chat turn.
//! A reconnect sends a fresh message snapshot; it never starts a new turn.
//! The scoped stream is not yet a RunAgentInput execution endpoint.

use crate::control::{ApiResult, Control};
use axum::{
    extract::{Path, State},
    response::sse::{Event, KeepAlive, Sse},
};
use goblins_core::harness::{ChatEvent, TurnRecord, TurnState};
use serde_json::{Value, json};
use std::{collections::VecDeque, convert::Infallible, sync::atomic::Ordering, time::Duration};

const PAGE: usize = 500;
const MAX_TEXT: usize = 1024 * 1024;

struct Projection {
    thread: String,
    run: String,
    prompt: String,
    text: String,
    cursor: u64,
    state: Option<TurnState>,
}

impl Projection {
    fn new(thread: String, turn: &TurnRecord) -> Self {
        Self {
            thread,
            run: turn.id.clone(),
            prompt: turn.text.clone(),
            text: String::new(),
            cursor: 0,
            state: None,
        }
    }

    fn messages(&self) -> Value {
        let mut messages = vec![json!({
            "id": format!("{}:{}:user", self.thread, self.run),
            "role": "user",
            "content": self.prompt,
        })];
        if !self.text.is_empty() {
            messages.push(json!({
                "id": format!("{}:{}:assistant", self.thread, self.run),
                "role": "assistant",
                "content": self.text,
            }));
        }
        json!({"type":"MESSAGES_SNAPSHOT","messages":messages})
    }

    fn apply(&mut self, rows: &[ChatEvent]) -> anyhow::Result<bool> {
        let mut changed = false;
        for event in rows {
            anyhow::ensure!(
                event.turn_id == self.run && event.seq == self.cursor + 1,
                "chat journal has a missing or mismatched event"
            );
            if let Some(text) = &event.text {
                match event.kind.as_str() {
                    "text_delta" => {
                        anyhow::ensure!(
                            self.text.len().saturating_add(text.len()) <= MAX_TEXT,
                            "assistant output exceeds observation budget"
                        );
                        self.text.push_str(text);
                        changed = true;
                    }
                    "message" => {
                        anyhow::ensure!(
                            text.len() <= MAX_TEXT,
                            "message exceeds observation budget"
                        );
                        self.text.clone_from(text);
                        changed = true;
                    }
                    _ => {}
                }
            }
            self.cursor = event.seq;
        }
        Ok(changed)
    }

    fn state_snapshot(&mut self, state: TurnState) -> Option<Value> {
        if self.state == Some(state) {
            return None;
        }
        self.state = Some(state);
        Some(json!({
            "type":"STATE_SNAPSHOT",
            "snapshot":{"turnState":state}
        }))
    }

    fn started(&self) -> Value {
        json!({"type":"RUN_STARTED","threadId":self.thread,"runId":format!("{}:{}",self.thread,self.run)})
    }

    fn finished(&self) -> Value {
        json!({"type":"RUN_FINISHED","threadId":self.thread,"runId":format!("{}:{}",self.thread,self.run)})
    }
}

fn failure(message: &str) -> Value {
    json!({"type":"RUN_ERROR","message":message})
}

struct StreamState {
    controller: Control,
    projection: Projection,
    pending: VecDeque<Value>,
    done: bool,
}

impl StreamState {
    async fn read(&mut self) -> anyhow::Result<()> {
        let p = &mut self.projection;
        let turn = self
            .controller
            .app
            .chats
            .status(&p.thread)
            .await?
            .turns
            .into_iter()
            .find(|turn| turn.id == p.run)
            .ok_or_else(|| anyhow::anyhow!("turn no longer available"))?;
        let rows = self
            .controller
            .app
            .chats
            .events(&p.thread, &p.run, p.cursor, PAGE)
            .await?;
        if p.apply(&rows)? {
            self.pending.push_back(p.messages());
        }
        if let Some(snapshot) = p.state_snapshot(turn.state) {
            self.pending.push_back(snapshot);
        }
        // A terminal receipt is authoritative only once all journal pages
        // have been read. An uncertain turn is not a successful run.
        if turn.state.is_terminal() && rows.len() < PAGE {
            self.pending.push_back(match turn.state {
                TurnState::Completed => p.finished(),
                TurnState::Cancelled => failure("Run cancelled."),
                _ => failure("Run failed; inspect its recorded result."),
            });
            self.done = true;
        }
        if turn.state == TurnState::Uncertain && rows.len() < PAGE {
            self.pending.push_back(observation_unavailable());
            self.done = true;
        }
        Ok(())
    }
}

fn observation_unavailable() -> Value {
    json!({"type":"CUSTOM","name":"goblins.observation_unavailable","value":{"message":"Reconnect after reconciling controller state."}})
}

pub(crate) async fn observe(
    State(controller): State<Control>,
    Path((thread, run)): Path<(String, String)>,
) -> ApiResult<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>> {
    let turn = controller
        .app
        .chats
        .status(&thread)
        .await?
        .turns
        .into_iter()
        .find(|turn| turn.id == run)
        .ok_or_else(|| anyhow::anyhow!("turn not found"))?;
    let projection = Projection::new(thread, &turn);
    let pending = VecDeque::from([projection.started(), projection.messages()]);
    let state = StreamState {
        controller,
        projection,
        pending,
        done: false,
    };
    let stream = futures_util::stream::unfold(state, |mut state| async move {
        loop {
            if state.controller.stopping.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(event) = state.pending.pop_front() {
                return Some((Ok(Event::default().data(event.to_string())), state));
            }
            if state.done {
                return None;
            }
            if state.read().await.is_err() {
                state.pending.push_back(observation_unavailable());
                state.done = true;
            }
            if state.pending.is_empty() {
                tokio::time::sleep(Duration::from_millis(800)).await;
            }
        }
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(10))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Projection {
        Projection {
            thread: "chat".into(),
            run: "turn".into(),
            prompt: "Build".into(),
            text: String::new(),
            cursor: 0,
            state: None,
        }
    }

    fn row(seq: u64, kind: &str, text: &str) -> ChatEvent {
        ChatEvent {
            seq,
            turn_id: "turn".into(),
            kind: kind.into(),
            text: Some(text.into()),
            data: json!({}),
            created_at_ms: 0,
        }
    }

    #[test]
    fn final_provider_message_replaces_deltas_and_replays() {
        let rows = [
            row(1, "text_delta", "Draft"),
            row(2, "tool_end", "Not assistant prose"),
            row(3, "message", "Final"),
            row(4, "text_delta", " answer"),
        ];
        let mut p = fixture();
        assert!(p.apply(&rows).unwrap());
        let expected = p.messages();
        assert_eq!(expected["messages"][1]["content"], "Final answer");
        let mut replay = fixture();
        replay.apply(&rows[..2]).unwrap();
        replay.apply(&rows[2..]).unwrap();
        assert_eq!(replay.messages(), expected);
        assert!(replay.apply(&rows[3..]).is_err());
    }

    #[test]
    fn uncertain_is_visible_but_not_completion() {
        let mut p = fixture();
        assert_eq!(p.started()["type"], "RUN_STARTED");
        assert_eq!(
            p.state_snapshot(TurnState::Uncertain).unwrap()["snapshot"]["turnState"],
            "uncertain"
        );
        assert!(p.state_snapshot(TurnState::Uncertain).is_none());
        assert!(!TurnState::Uncertain.is_terminal());
        assert_eq!(p.finished()["type"], "RUN_FINISHED");
    }
}
