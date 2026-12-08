//! Authenticated AG-UI execution and observation over durable chat turns.
use crate::control::{ApiResult, Control};
use axum::{
    Json,
    extract::{Path, Query, State},
    response::sse::{Event, KeepAlive, Sse},
};
use goblins_core::harness::{ChatEvent, HarnessError, TurnRecord, TurnRequest, TurnState};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::VecDeque, convert::Infallible, sync::atomic::Ordering, time::Duration};

const PAGE: usize = 500;
const MAX_TEXT: usize = 1024 * 1024;
const MAX_MESSAGES: usize = 512;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RunInput {
    thread_id: String,
    run_id: String,
    protocol_version: Option<String>,
    parent_run_id: Option<String>,
    state: Option<Value>,
    messages: Vec<Value>,
    #[serde(default)]
    tools: Vec<Value>,
    #[serde(default)]
    context: Vec<Value>,
    forwarded_props: Option<Value>,
    #[serde(default)]
    resume: Vec<Value>,
}

impl RunInput {
    fn into_turn(self) -> Result<(String, TurnRequest), HarnessError> {
        if self
            .protocol_version
            .as_deref()
            .is_some_and(|version| version != "1.0")
            || self.parent_run_id.is_some()
            || self.state.is_some_and(|state| state != json!({}))
            || !self.tools.is_empty()
            || !self.context.is_empty()
            || self.forwarded_props.is_some_and(|props| props != json!({}))
            || !self.resume.is_empty()
        {
            return Err(HarnessError::Invalid(
                "this AG-UI endpoint accepts a user turn in an existing conversation; tools and history are configured on the controller".into(),
            ));
        }
        if self.messages.is_empty() || self.messages.len() > MAX_MESSAGES {
            return Err(HarnessError::Invalid("invalid AG-UI message count".into()));
        }
        // Earlier messages may be supplied by the client SDK, but continuing
        // the saved provider session owns history. Accept only the last user
        // text as the new effect.
        let message = self.messages.last().unwrap();
        if message["role"] != "user" || message["id"].as_str().is_none_or(str::is_empty) {
            return Err(HarnessError::Invalid(
                "final AG-UI message must be a user message with an ID".into(),
            ));
        }
        let text = message["content"]
            .as_str()
            .ok_or_else(|| HarnessError::Invalid("AG-UI user message must contain text".into()))?;
        Ok((
            self.thread_id,
            TurnRequest {
                id: self.run_id,
                text: text.to_owned(),
            },
        ))
    }
}

struct Projection {
    thread: String,
    run: String,
    prompt: String,
    text: String,
    cursor: u64,
    state: Option<TurnState>,
    telemetry: serde_json::Map<String, Value>,
    telemetry_dirty: bool,
    streaming_text: bool,
    snapshot_only: bool,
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
            telemetry: Default::default(),
            telemetry_dirty: false,
            streaming_text: false,
            snapshot_only: false,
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
                "id": self.assistant_id(),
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
            // The shared journal has already scoped and redacted these
            // observations. Keep only the latest bounded snapshot per kind.
            let key = match event.kind.as_str() {
                "agent_plan" => Some("agentPlan"),
                "context_usage" => Some("contextUsage"),
                "acp_capabilities" => Some("acpCapabilities"),
                "configuration" => Some("configuration"),
                "acp_config_options" => Some("acpConfigOptions"),
                _ => None,
            };
            if let Some(key) = key {
                let value = json!({"seq": event.seq, "data": event.data});
                if value.to_string().len() <= 64 * 1024 {
                    self.telemetry.insert(key.to_owned(), value);
                    self.telemetry_dirty = true;
                }
            }
            self.cursor = event.seq;
        }
        Ok(changed)
    }

    fn assistant_id(&self) -> String {
        format!("{}:{}:assistant", self.thread, self.run)
    }

    fn emit_changes(
        &mut self,
        old_length: usize,
        old_text_unchanged: bool,
        out: &mut VecDeque<Value>,
    ) {
        if !old_text_unchanged {
            self.end_text(out);
            self.snapshot_only = true;
        }
        if self.snapshot_only {
            out.push_back(self.messages());
            return;
        }
        let Some(delta) = self
            .text
            .get(old_length..)
            .filter(|delta| !delta.is_empty())
        else {
            return;
        };
        let id = self.assistant_id();
        if !self.streaming_text {
            out.push_back(json!({"type":"TEXT_MESSAGE_START","messageId":id,"role":"assistant"}));
            self.streaming_text = true;
        }
        out.push_back(json!({"type":"TEXT_MESSAGE_CONTENT","messageId":id,"delta":delta}));
    }

    fn end_text(&mut self, out: &mut VecDeque<Value>) {
        if self.streaming_text {
            out.push_back(json!({"type":"TEXT_MESSAGE_END","messageId":self.assistant_id()}));
            self.streaming_text = false;
        }
    }

    fn state_snapshot(&mut self, state: TurnState) -> Option<Value> {
        if self.state == Some(state) && !self.telemetry_dirty {
            return None;
        }
        self.state = Some(state);
        self.telemetry_dirty = false;
        Some(json!({
            "type":"STATE_SNAPSHOT",
            "snapshot":{"turnState":state, "telemetry":self.telemetry}
        }))
    }

    fn started(&self) -> Value {
        json!({"type":"RUN_STARTED","threadId":self.thread,"runId":self.run})
    }

    fn finished(&self) -> Value {
        json!({"type":"RUN_FINISHED","threadId":self.thread,"runId":self.run})
    }
}

fn failure(message: &str) -> Value {
    json!({"type":"RUN_ERROR","message":message})
}

struct StreamState {
    controller: Control,
    projection: Projection,
    pending: VecDeque<Value>,
    journal_after: Option<u64>,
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
        let old_text = p.text.clone();
        if p.apply(&rows)? {
            p.emit_changes(
                old_text.len(),
                p.text.starts_with(&old_text),
                &mut self.pending,
            );
        }
        if let Some(after) = self.journal_after {
            append_journal_pages(&p.thread, &p.run, after, &rows, &mut self.pending)?;
        }
        if let Some(snapshot) = p.state_snapshot(turn.state) {
            self.pending.push_back(snapshot);
        }
        // A terminal receipt is authoritative only once all journal pages
        // have been read. An uncertain turn is not a successful run.
        if turn.state.is_terminal() && rows.len() < PAGE {
            p.end_text(&mut self.pending);
            self.pending.push_back(match turn.state {
                TurnState::Completed => p.finished(),
                TurnState::Cancelled => failure("Run cancelled."),
                _ => failure("Run failed; inspect its recorded result."),
            });
            self.done = true;
        }
        if turn.state == TurnState::Uncertain && rows.len() < PAGE {
            p.end_text(&mut self.pending);
            self.pending.push_back(observation_unavailable());
            self.done = true;
        }
        Ok(())
    }
}

fn observation_unavailable() -> Value {
    json!({"type":"CUSTOM","name":"goblins.observation_unavailable","value":{"message":"Reconnect after reconciling controller state."}})
}

// Opt-in extension for the native Modern Chat renderer. Standard AG-UI
// clients continue receiving the same text/state/lifecycle events. The
// extension transports only the already-scoped and redacted journal rows;
// no tool execution, new run, or permission operation is implied.
#[derive(Deserialize)]
pub(crate) struct ObserveQuery {
    journal_after: Option<u64>,
}

fn append_journal_pages(
    thread: &str,
    run: &str,
    after: u64,
    rows: &[ChatEvent],
    pending: &mut VecDeque<Value>,
) -> anyhow::Result<()> {
    let mut page = Vec::new();
    let mut bytes = 0usize;
    for row in rows.iter().filter(|row| row.seq > after) {
        let size = serde_json::to_vec(row)?.len();
        if !page.is_empty() && (page.len() >= 32 || bytes.saturating_add(size) > 512 * 1024) {
            pending.push_back(journal_page(thread, run, &page));
            page.clear();
            bytes = 0;
        }
        page.push(row);
        bytes = bytes.saturating_add(size);
    }
    if !page.is_empty() {
        pending.push_back(journal_page(thread, run, &page));
    }
    Ok(())
}

fn journal_page(thread: &str, run: &str, rows: &[&ChatEvent]) -> Value {
    json!({
        "type": "CUSTOM",
        "name": "goblins.journal_page",
        "value": {"threadId": thread, "runId": run, "rows": rows}
    })
}

pub(crate) async fn observe(
    State(controller): State<Control>,
    Path((thread, run)): Path<(String, String)>,
    Query(query): Query<ObserveQuery>,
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
    Ok(stream(controller, thread, turn, query.journal_after))
}

pub(crate) async fn run(
    State(controller): State<Control>,
    Json(input): Json<RunInput>,
) -> ApiResult<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>> {
    let (thread, request) = input.into_turn()?;
    let turn = controller.app.chats.turn(&thread, request).await?;
    Ok(stream(controller, thread, turn, None))
}

fn stream(
    controller: Control,
    thread: String,
    turn: TurnRecord,
    journal_after: Option<u64>,
) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let projection = Projection::new(thread, &turn);
    let mut pending = VecDeque::from([projection.started()]);
    if let Some(after) = journal_after {
        pending.push_back(json!({
            "type":"CUSTOM",
            "name":"goblins.journal_ready",
            "value":{"version":1,"threadId":projection.thread,"runId":projection.run,"after":after}
        }));
    }
    pending.push_back(projection.messages());
    let state = StreamState {
        controller,
        projection,
        pending,
        journal_after,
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
                state.projection.end_text(&mut state.pending);
                state.pending.push_back(observation_unavailable());
                state.done = true;
            }
            if state.pending.is_empty() {
                tokio::time::sleep(Duration::from_millis(800)).await;
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(10)))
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
            telemetry: Default::default(),
            telemetry_dirty: false,
            streaming_text: false,
            snapshot_only: false,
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
    fn standard_text_events_and_authoritative_replacements_keep_one_message_id() {
        let mut p = fixture();
        let mut events = VecDeque::new();
        p.apply(&[row(1, "text_delta", "Draft")]).unwrap();
        p.emit_changes(0, true, &mut events);
        assert_eq!(events[0]["type"], "TEXT_MESSAGE_START");
        assert_eq!(events[0]["messageId"], "chat:turn:assistant");
        assert_eq!(events[1]["delta"], "Draft");
        events.clear();

        p.apply(&[row(2, "message", "Final")]).unwrap();
        p.emit_changes("Draft".len(), false, &mut events);
        assert_eq!(events[0]["type"], "TEXT_MESSAGE_END");
        assert_eq!(events[1]["type"], "MESSAGES_SNAPSHOT");
        assert_eq!(events[1]["messages"][1]["id"], "chat:turn:assistant");
        assert_eq!(events[1]["messages"][1]["content"], "Final");
    }

    #[test]
    fn telemetry_snapshots_replace_and_replay_without_changing_turn_state() {
        let mut first = row(1, "agent_plan", "");
        first.data = json!({"entries":[{"content":"inspect","status":"pending"}]});
        let mut second = row(2, "agent_plan", "");
        second.data = json!({"entries":[{"content":"inspect","status":"completed"}]});
        let mut usage = row(3, "context_usage", "");
        usage.data = json!({"used":12,"size":100});
        let mut p = fixture();
        let rows = [first, second, usage];
        p.apply(&rows[..1]).unwrap();
        let initial = p.state_snapshot(TurnState::Running).unwrap();
        assert_eq!(initial["snapshot"]["telemetry"]["agentPlan"]["seq"], 1);
        p.apply(&rows[1..]).unwrap();
        let latest = p.state_snapshot(TurnState::Running).unwrap();
        assert_eq!(latest["snapshot"]["telemetry"]["agentPlan"]["seq"], 2);
        assert_eq!(latest["snapshot"]["telemetry"]["contextUsage"]["seq"], 3);
        assert!(p.state_snapshot(TurnState::Running).is_none());

        let mut replay = fixture();
        replay.apply(&rows).unwrap();
        assert_eq!(replay.state_snapshot(TurnState::Running).unwrap(), latest);
    }

    #[test]
    fn provider_config_replaces_previous_snapshot() {
        let mut first = row(1, "acp_config_options", "");
        first.data =
            json!({"version":1,"source":"setup","options":[{"category":"model","selected":"one"}]});
        let mut next = row(2, "acp_config_options", "");
        next.data = json!({"version":1,"source":"update","options":[{"category":"model","selected":"two"}]});
        let mut p = fixture();
        p.apply(&[first, next]).unwrap();
        let snapshot = p.state_snapshot(TurnState::Running).unwrap();
        assert_eq!(
            snapshot["snapshot"]["telemetry"]["acpConfigOptions"]["seq"],
            2
        );
        assert_eq!(
            snapshot["snapshot"]["telemetry"]["acpConfigOptions"]["data"]["options"][0]["selected"],
            "two"
        );
    }

    #[test]
    fn journal_extension_filters_resume_cursor_and_bounds_pages() {
        let rows = (1..=70)
            .map(|seq| row(seq, "text_delta", "x"))
            .collect::<Vec<_>>();
        let mut pending = VecDeque::new();
        append_journal_pages("chat", "turn", 5, &rows, &mut pending).unwrap();
        assert_eq!(pending.len(), 3);
        assert_eq!(pending[0]["name"], "goblins.journal_page");
        assert_eq!(pending[0]["value"]["threadId"], "chat");
        assert_eq!(pending[0]["value"]["runId"], "turn");
        assert_eq!(pending[0]["value"]["rows"][0]["seq"], 6);
        assert_eq!(pending[0]["value"]["rows"].as_array().unwrap().len(), 32);
        assert_eq!(pending[2]["value"]["rows"][0]["seq"], 70);
        let mut pending = VecDeque::new();
        append_journal_pages("chat", "turn", 70, &rows, &mut pending).unwrap();
        assert!(pending.is_empty());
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
