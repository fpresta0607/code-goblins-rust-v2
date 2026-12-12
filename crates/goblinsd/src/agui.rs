//! Authenticated AG-UI execution and observation over durable chat turns.
use crate::control::{ApiResult, Control};
use axum::{
    Extension, Json,
    extract::{Path, State},
    http::HeaderMap,
    response::sse::{Event, KeepAlive, Sse},
};
use goblins_core::{
    decided_by::Client,
    harness::{ChatEvent, HarnessError, TurnRecord, TurnRequest, TurnState},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    convert::Infallible,
    sync::atomic::Ordering,
    time::Duration,
};

const PAGE: usize = 500;
const REPLAY_PAGE: usize = 1000;
const MAX_TEXT: usize = 1024 * 1024;
const MAX_MESSAGES: usize = 512;
const MAX_TELEMETRY: usize = 64 * 1024;
const JOURNAL_SOURCE: &str = "goblins.journal";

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

struct OpenText {
    id: String,
    source: Option<String>,
    text: String,
}

struct Projection {
    thread: String,
    run: String,
    cursor: u64,
    text: Option<OpenText>,
    last_text: Option<(String, String)>,
    calls: BTreeMap<String, bool>,
    permissions: BTreeMap<String, (String, u64)>,
    telemetry: Map<String, Value>,
    state: TurnState,
}

impl Projection {
    fn new(thread: String, turn: &TurnRecord) -> Self {
        Self {
            thread,
            run: turn.id.clone(),
            cursor: 0,
            text: None,
            last_text: None,
            calls: BTreeMap::new(),
            permissions: BTreeMap::new(),
            telemetry: Map::new(),
            state: turn.state,
        }
    }

    fn id(&self, part: &str) -> String {
        format!("{}:{}:{part}", self.thread, self.run)
    }

    fn apply(&mut self, row: &ChatEvent) -> anyhow::Result<Vec<Value>> {
        anyhow::ensure!(
            row.turn_id == self.run && row.seq == self.cursor + 1,
            "chat journal has a missing or mismatched event"
        );
        let mut events = self.project(row)?;
        self.cursor = row.seq;
        let raw = serde_json::to_value(row)?;
        match events.last_mut() {
            Some(last) => last["rawEvent"] = raw,
            None => events.push(json!({"type":"RAW","source":JOURNAL_SOURCE,"event":raw})),
        }
        Ok(events)
    }

    fn project(&mut self, row: &ChatEvent) -> anyhow::Result<Vec<Value>> {
        let mut out = Vec::new();
        let data = &row.data;
        match (row.kind.as_str(), row.text.as_deref()) {
            ("text_delta", Some(delta)) if !delta.is_empty() => {
                let source = data["message_id"].as_str();
                if self
                    .text
                    .as_ref()
                    .is_some_and(|open| open.source.as_deref() != source)
                {
                    self.close_text(&mut out);
                }
                if self.text.is_none() {
                    let id = self.id(&format!("text:{}", row.seq));
                    out.push(
                        json!({"type":"TEXT_MESSAGE_START","messageId":id,"role":"assistant"}),
                    );
                    self.text = Some(OpenText {
                        id,
                        source: source.map(str::to_owned),
                        text: String::new(),
                    });
                }
                let open = self.text.as_mut().unwrap();
                anyhow::ensure!(
                    open.text.len().saturating_add(delta.len()) <= MAX_TEXT,
                    "assistant output exceeds observation budget"
                );
                open.text.push_str(delta);
                out.push(json!({"type":"TEXT_MESSAGE_CONTENT","messageId":open.id,"delta":delta}));
            }
            ("message", Some(text)) if !text.is_empty() => {
                anyhow::ensure!(text.len() <= MAX_TEXT, "message exceeds observation budget");
                match self.text.take() {
                    // A final message that is not a continuation cannot take
                    // back streamed text; the row still carries it whole.
                    Some(open) => {
                        if let Some(rest) = text
                            .strip_prefix(open.text.as_str())
                            .filter(|rest| !rest.is_empty())
                        {
                            out.push(json!({"type":"TEXT_MESSAGE_CONTENT","messageId":open.id,"delta":rest}));
                        }
                        out.push(json!({"type":"TEXT_MESSAGE_END","messageId":open.id}));
                        self.last_text = Some((open.id, text.to_owned()));
                    }
                    None if self
                        .last_text
                        .as_ref()
                        .is_some_and(|(_, last)| last.trim() == text.trim()) => {}
                    None => {
                        let id = self.id(&format!("text:{}", row.seq));
                        out.extend([
                            json!({"type":"TEXT_MESSAGE_START","messageId":id,"role":"assistant"}),
                            json!({"type":"TEXT_MESSAGE_CONTENT","messageId":id,"delta":text}),
                            json!({"type":"TEXT_MESSAGE_END","messageId":id}),
                        ]);
                        self.last_text = Some((id, text.to_owned()));
                    }
                }
            }
            ("tool_start" | "tool_update" | "tool_end", _) => self.tool(row, &mut out),
            ("permission_requested", _) => {
                if let Some(id) = data["id"].as_str() {
                    let title = data["title"].as_str().unwrap_or_default().to_owned();
                    out.push(self.permission(id, &title, "open"));
                    self.permissions.insert(id.to_owned(), (title, row.seq));
                }
            }
            ("permission_response", _) => {
                if let Some(id) = data["id"].as_str()
                    && let Some((title, _)) = self.permissions.remove(id)
                {
                    let state = if data["disposition"] == "selection_prepared" {
                        "answered"
                    } else {
                        "cancelled"
                    };
                    out.push(self.permission(id, &title, state));
                }
            }
            ("subagent", _) => {
                if let Some(session) = data["session_id"].as_str()
                    && data.is_object()
                {
                    out.push(json!({
                        "type":"ACTIVITY_SNAPSHOT",
                        "messageId":self.id(&format!("subagent:{session}")),
                        "activityType":"subagent",
                        "subagentRunId":session,
                        "content":data
                    }));
                }
            }
            (kind, _) => {
                if let Some(key) = telemetry_key(kind) {
                    let value = json!({"seq": row.seq, "data": data});
                    if value.to_string().len() <= MAX_TELEMETRY {
                        out.push(json!({"type":"STATE_DELTA","delta":[
                            {"op":"add","path":format!("/telemetry/{key}"),"value":value}
                        ]}));
                        self.telemetry.insert(key.to_owned(), value);
                    }
                }
            }
        }
        Ok(out)
    }

    fn tool(&mut self, row: &ChatEvent, out: &mut Vec<Value>) {
        let data = &row.data;
        let call = match data["id"].as_str() {
            Some(id) => self.id(&format!("tool:{id}")),
            None => self.id(&format!("tool:{}", row.seq)),
        };
        if !self.calls.contains_key(&call) {
            self.close_text(out);
            let name = ["name", "tool", "kind"]
                .iter()
                .find_map(|key| data[*key].as_str().filter(|name| !name.is_empty()))
                .unwrap_or("tool");
            let arguments = data
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(key, _)| {
                    !matches!(key.as_str(), "id" | "status" | "content" | "is_error")
                })
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect::<Map<_, _>>();
            let mut start = json!({"type":"TOOL_CALL_START","toolCallId":call,"toolCallName":name});
            if let Some((parent, _)) = &self.last_text {
                start["parentMessageId"] = parent.clone().into();
            }
            out.extend([
                start,
                json!({"type":"TOOL_CALL_ARGS","toolCallId":call,"delta":Value::Object(arguments).to_string()}),
                json!({"type":"TOOL_CALL_END","toolCallId":call}),
            ]);
            self.calls.insert(call.clone(), false);
        }
        if row.kind == "tool_end" && self.calls.get(&call) == Some(&false) {
            self.close_text(out);
            out.push(json!({
                "type":"TOOL_CALL_RESULT",
                "messageId":self.id(&format!("result:{}", row.seq)),
                "toolCallId":call,
                "content":tool_result(data),
                "role":"tool"
            }));
            self.calls.insert(call, true);
        }
    }

    fn permission(&self, id: &str, title: &str, state: &str) -> Value {
        json!({
            "type":"ACTIVITY_SNAPSHOT",
            "messageId":self.id(&format!("permission:{id}")),
            "activityType":"permission",
            "content":{"id":id,"title":title,"state":state}
        })
    }

    fn close_text(&mut self, out: &mut Vec<Value>) {
        if let Some(open) = self.text.take() {
            out.push(json!({"type":"TEXT_MESSAGE_END","messageId":open.id}));
            self.last_text = Some((open.id, open.text));
        }
    }

    fn started(&self) -> Vec<Value> {
        let mut events = vec![
            json!({"type":"RUN_STARTED","threadId":self.thread,"runId":self.run}),
            json!({"type":"STATE_SNAPSHOT","snapshot":{"turnState":self.state,"telemetry":self.telemetry}}),
        ];
        // A message still open at the resume point is announced again under
        // its own ID, so the deltas that follow append to it.
        if let Some(open) = &self.text {
            events
                .push(json!({"type":"TEXT_MESSAGE_START","messageId":open.id,"role":"assistant"}));
        }
        events
    }

    fn state_change(&mut self, state: TurnState) -> Option<Value> {
        (self.state != state).then(|| {
            self.state = state;
            json!({"type":"STATE_DELTA","delta":[{"op":"replace","path":"/turnState","value":state}]})
        })
    }

    fn interrupts(&self, after: u64) -> Vec<Value> {
        self.permissions
            .iter()
            .filter(|(_, (_, seq))| *seq > after)
            .map(|(id, (title, _))| json!({"id":id,"reason":"tool_approval","message":title}))
            .collect()
    }

    fn finished(&self, outcome: Value) -> Value {
        json!({"type":"RUN_FINISHED","threadId":self.thread,"runId":self.run,"outcome":outcome})
    }
}

fn telemetry_key(kind: &str) -> Option<&'static str> {
    match kind {
        "agent_plan" => Some("agentPlan"),
        "context_usage" => Some("contextUsage"),
        "acp_capabilities" => Some("acpCapabilities"),
        "configuration" => Some("configuration"),
        "acp_config_options" => Some("acpConfigOptions"),
        _ => None,
    }
}

fn tool_result(data: &Value) -> String {
    let text = data["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if !text.is_empty() {
        text
    } else if data["is_error"] == true {
        "failed".into()
    } else {
        data["status"].as_str().unwrap_or("completed").into()
    }
}

fn observation_unavailable() -> Value {
    json!({"type":"RUN_ERROR","message":"Reconnect after reconciling controller state.","code":"observation_unavailable"})
}

struct Frame {
    id: Option<u64>,
    event: Value,
}

struct StreamState {
    controller: Control,
    projection: Projection,
    resumed_after: u64,
    pending: VecDeque<Frame>,
    done: bool,
}

impl StreamState {
    fn push(&mut self, events: Vec<Value>, row: Option<u64>) {
        let last = events.len().saturating_sub(1);
        self.pending
            .extend(events.into_iter().enumerate().map(|(index, event)| Frame {
                id: row.filter(|_| index == last),
                event,
            }));
    }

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
        for row in &rows {
            let events = self.projection.apply(row)?;
            self.push(events, Some(row.seq));
        }
        let p = &mut self.projection;
        let mut events = Vec::from_iter(p.state_change(turn.state));
        // A terminal receipt is authoritative only once all journal pages
        // have been read. An uncertain turn is not a successful run.
        if rows.len() < PAGE {
            let interrupts = p.interrupts(self.resumed_after);
            let finish = match turn.state {
                TurnState::Completed => Some(p.finished(json!({"type":"success"}))),
                TurnState::Cancelled => Some(p.finished(json!({"type":"cancelled"}))),
                TurnState::Failed => Some(
                    json!({"type":"RUN_ERROR","message":"Run failed; inspect its recorded result.","code":"failed"}),
                ),
                TurnState::Uncertain => Some(observation_unavailable()),
                _ if !interrupts.is_empty() => {
                    Some(p.finished(json!({"type":"interrupt","interrupts":interrupts})))
                }
                _ => None,
            };
            if let Some(finish) = finish {
                p.close_text(&mut events);
                events.push(finish);
                self.done = true;
            }
        }
        self.push(events, None);
        Ok(())
    }
}

pub(crate) async fn observe(
    State(controller): State<Control>,
    Extension(client): Extension<Client>,
    Path((thread, run)): Path<(String, String)>,
    headers: HeaderMap,
) -> ApiResult<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>> {
    controller.check_chat_access(&thread, &client).await?;
    let after = match headers.get("last-event-id") {
        Some(value) => value
            .to_str()
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .ok_or_else(|| HarnessError::Invalid("invalid Last-Event-ID".into()))?,
        None => 0,
    };
    let turn = controller
        .app
        .chats
        .status(&thread)
        .await?
        .turns
        .into_iter()
        .find(|turn| turn.id == run)
        .ok_or_else(|| anyhow::anyhow!("turn not found"))?;
    Ok(stream(controller, thread, turn, after).await?)
}

pub(crate) async fn run(
    State(controller): State<Control>,
    Extension(client): Extension<Client>,
    Json(input): Json<RunInput>,
) -> ApiResult<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>> {
    let (thread, request) = input.into_turn()?;
    controller.check_chat_access(&thread, &client).await?;
    let turn = controller.app.chats.turn(&thread, request).await?;
    Ok(stream(controller, thread, turn, 0).await?)
}

/// Replays the journal up to `after` without sending it, so a reconnect
/// continues with the next row under the identities it was first given.
async fn stream(
    controller: Control,
    thread: String,
    turn: TurnRecord,
    after: u64,
) -> anyhow::Result<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>> {
    let mut projection = Projection::new(thread, &turn);
    while projection.cursor < after {
        let limit = usize::try_from(after - projection.cursor)
            .map_or(REPLAY_PAGE, |left| left.min(REPLAY_PAGE));
        let rows = controller
            .app
            .chats
            .events(
                &projection.thread,
                &projection.run,
                projection.cursor,
                limit,
            )
            .await?;
        if rows.is_empty() {
            return Err(HarnessError::Invalid(
                "Last-Event-ID names an event this run has not sent".into(),
            )
            .into());
        }
        for row in &rows {
            projection.apply(row)?;
        }
    }
    let mut state = StreamState {
        controller,
        resumed_after: after,
        pending: VecDeque::new(),
        done: false,
        projection,
    };
    let started = state.projection.started();
    state.push(started, None);
    let stream = futures_util::stream::unfold(state, |mut state| async move {
        loop {
            if state.controller.stopping.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(frame) = state.pending.pop_front() {
                let mut event = Event::default().data(frame.event.to_string());
                if let Some(id) = frame.id {
                    event = event.id(id.to_string());
                }
                return Some((Ok(event), state));
            }
            if state.done {
                return None;
            }
            if state.read().await.is_err() {
                state.push(vec![observation_unavailable()], None);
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
            cursor: 0,
            text: None,
            last_text: None,
            calls: BTreeMap::new(),
            permissions: BTreeMap::new(),
            telemetry: Map::new(),
            state: TurnState::Running,
        }
    }

    fn row(seq: u64, kind: &str, text: Option<&str>, data: Value) -> ChatEvent {
        ChatEvent {
            seq,
            turn_id: "turn".into(),
            kind: kind.into(),
            text: text.map(str::to_owned),
            data,
            created_at_ms: 0,
        }
    }

    fn journal() -> Vec<ChatEvent> {
        vec![
            row(1, "text_delta", Some("Looking "), json!({})),
            row(
                2,
                "agent_plan",
                None,
                json!({"entries":[{"content":"inspect"}]}),
            ),
            row(3, "text_delta", Some("now."), json!({})),
            row(
                4,
                "tool_start",
                None,
                json!({"id":"t1","name":"Edit notes","kind":"edit","status":"in_progress"}),
            ),
            row(
                5,
                "tool_update",
                None,
                json!({"id":"t1","status":"in_progress"}),
            ),
            row(
                6,
                "tool_end",
                None,
                json!({"id":"t1","status":"completed","content":[{"type":"text","text":"saved"}]}),
            ),
            row(
                7,
                "subagent",
                None,
                json!({"session_id":"child","title":"Helper","state":"running"}),
            ),
            row(
                8,
                "permission_requested",
                None,
                json!({"id":"p1","title":"Run tests"}),
            ),
            row(
                9,
                "permission_response",
                None,
                json!({"id":"p1","option_index":0,"disposition":"selection_prepared"}),
            ),
            row(10, "text_delta", Some("Done"), json!({})),
            row(11, "message", Some("Done."), json!({})),
            row(12, "message", Some("Done."), json!({})),
            row(13, "usage", None, json!({"input_tokens":4})),
        ]
    }

    fn project(p: &mut Projection, rows: &[ChatEvent]) -> Vec<Value> {
        rows.iter().flat_map(|row| p.apply(row).unwrap()).collect()
    }

    fn carried(event: &Value) -> Option<u64> {
        if event["type"] == "RAW" {
            assert_eq!(event["source"], JOURNAL_SOURCE);
            return event["event"]["seq"].as_u64();
        }
        event["rawEvent"]["seq"].as_u64()
    }

    #[test]
    fn every_row_is_carried_once_in_order_by_the_last_event_of_its_group() {
        let rows = journal();
        let mut p = fixture();
        for row in &rows {
            let events = p.apply(row).unwrap();
            let (last, rest) = events.split_last().unwrap();
            assert_eq!(carried(last), Some(row.seq));
            assert!(rest.iter().all(|event| carried(event).is_none()));
        }
        assert!(p.apply(&rows[0]).is_err());
    }

    #[test]
    fn standard_events_give_each_message_and_tool_call_its_own_identity() {
        let events = project(&mut fixture(), &journal());
        let shape = events
            .iter()
            .map(|event| {
                let id = ["messageId", "toolCallId"]
                    .iter()
                    .find_map(|key| event[*key].as_str())
                    .unwrap_or_default();
                format!("{} {id}", event["type"].as_str().unwrap())
            })
            .collect::<Vec<_>>();
        assert_eq!(
            shape,
            [
                "TEXT_MESSAGE_START chat:turn:text:1",
                "TEXT_MESSAGE_CONTENT chat:turn:text:1",
                "STATE_DELTA ",
                "TEXT_MESSAGE_CONTENT chat:turn:text:1",
                "TEXT_MESSAGE_END chat:turn:text:1",
                "TOOL_CALL_START chat:turn:tool:t1",
                "TOOL_CALL_ARGS chat:turn:tool:t1",
                "TOOL_CALL_END chat:turn:tool:t1",
                "RAW ",
                "TOOL_CALL_RESULT chat:turn:result:6",
                "ACTIVITY_SNAPSHOT chat:turn:subagent:child",
                "ACTIVITY_SNAPSHOT chat:turn:permission:p1",
                "ACTIVITY_SNAPSHOT chat:turn:permission:p1",
                "TEXT_MESSAGE_START chat:turn:text:10",
                "TEXT_MESSAGE_CONTENT chat:turn:text:10",
                "TEXT_MESSAGE_CONTENT chat:turn:text:10",
                "TEXT_MESSAGE_END chat:turn:text:10",
                "RAW ",
                "RAW ",
            ]
        );
        assert_eq!(events[5]["toolCallName"], "Edit notes");
        assert_eq!(events[5]["parentMessageId"], "chat:turn:text:1");
        assert_eq!(
            serde_json::from_str::<Value>(events[6]["delta"].as_str().unwrap()).unwrap(),
            json!({"kind":"edit","name":"Edit notes"})
        );
        assert_eq!(events[9]["content"], "saved");
        assert_eq!(events[9]["toolCallId"], "chat:turn:tool:t1");
        assert_eq!(events[10]["subagentRunId"], "child");
        assert_eq!(events[10]["content"]["title"], "Helper");
        assert_eq!(events[11]["content"]["state"], "open");
        assert_eq!(events[12]["content"]["state"], "answered");
        assert_eq!(events[15]["delta"], ".");
        assert_eq!(
            events[2]["delta"][0]["path"], "/telemetry/agentPlan",
            "telemetry rides the shared state"
        );
    }

    #[test]
    fn a_projection_resumed_at_any_row_continues_with_the_same_events() {
        let rows = journal();
        let whole = project(&mut fixture(), &rows);
        for after in 0..rows.len() {
            let mut resumed = fixture();
            project(&mut resumed, &rows[..after]);
            let opening = resumed.started();
            let reopened = &opening[2..];
            let rest = project(&mut resumed, &rows[after..]);
            let first = whole
                .iter()
                .position(|event| carried(event) == Some(after as u64))
                .map_or(0, |index| index + 1);
            assert_eq!(rest, whole[first..], "resumed after row {after}");
            let open = after > 0 && [1, 2, 3, 10].contains(&(after as u64));
            assert_eq!(reopened.len(), usize::from(open), "row {after}");
            if open {
                assert_eq!(reopened[0]["type"], "TEXT_MESSAGE_START");
                let id = if after < 10 {
                    "chat:turn:text:1"
                } else {
                    "chat:turn:text:10"
                };
                assert_eq!(reopened[0]["messageId"], id);
            }
        }
    }

    #[test]
    fn tool_rows_without_a_start_or_after_a_result_stay_well_formed() {
        let mut p = fixture();
        let events = project(
            &mut p,
            &[
                row(1, "tool_end", None, json!({"id":"late","is_error":true})),
                row(2, "tool_end", None, json!({"id":"late"})),
                row(3, "tool_start", None, json!({"name":"unnamed"})),
            ],
        );
        let kinds = events
            .iter()
            .map(|event| event["type"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            kinds,
            [
                "TOOL_CALL_START",
                "TOOL_CALL_ARGS",
                "TOOL_CALL_END",
                "TOOL_CALL_RESULT",
                "RAW",
                "TOOL_CALL_START",
                "TOOL_CALL_ARGS",
                "TOOL_CALL_END",
            ]
        );
        assert_eq!(events[3]["content"], "failed");
        assert_eq!(events[5]["toolCallId"], "chat:turn:tool:3");
    }

    #[test]
    fn an_open_permission_interrupts_only_the_stream_that_delivered_it() {
        let mut p = fixture();
        project(&mut p, &journal()[..8]);
        assert_eq!(
            p.interrupts(0),
            [json!({"id":"p1","reason":"tool_approval","message":"Run tests"})]
        );
        assert!(
            p.interrupts(8).is_empty(),
            "a reconnect after the request waits instead"
        );
        project(&mut p, &journal()[8..9]);
        assert!(p.interrupts(0).is_empty());
    }

    #[test]
    fn state_starts_as_a_snapshot_and_changes_as_deltas() {
        let mut p = fixture();
        let mut large = row(
            1,
            "context_usage",
            None,
            json!({"blob":"x".repeat(MAX_TELEMETRY)}),
        );
        assert_eq!(p.apply(&large).unwrap()[0]["type"], "RAW");
        large.seq = 2;
        large.data = json!({"used":12,"size":100});
        p.apply(&large).unwrap();
        let opening = p.started();
        assert_eq!(opening[1]["snapshot"]["turnState"], "running");
        assert_eq!(
            opening[1]["snapshot"]["telemetry"]["contextUsage"]["seq"],
            2
        );
        assert!(p.state_change(TurnState::Running).is_none());
        assert_eq!(
            p.state_change(TurnState::Uncertain).unwrap()["delta"][0]["value"],
            "uncertain"
        );
        assert!(!TurnState::Uncertain.is_terminal());
    }
}
