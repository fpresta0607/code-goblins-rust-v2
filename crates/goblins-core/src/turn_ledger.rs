use crate::{
    agents::utc_time,
    decision_model::ModelCatalog,
    harness::{ChatEvent, HarnessError, HarnessKind, Result, TurnRecord, TurnState, UsageCost},
    state::{self, StateStore},
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const STALL_MS: i64 = 5 * 60_000;
const SLOW_MS: i64 = 2 * 60_000;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TurnAccounting {
    pub first_event_ms: Option<i64>,
    pub last_event_ms: Option<i64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cached_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    pub session_cost: Option<UsageCost>,
    pub tools: u64,
    pub tool_errors: u64,
    pub stop_reason: Option<String>,
    pub is_stalled: bool,
    pub was_stalled: bool,
    pub is_slow: bool,
    pub(crate) offset: u64,
    harness: Option<HarnessKind>,
    agent: Option<String>,
    model: Option<String>,
    previous_cost: Option<UsageCost>,
    resumed_session: Option<String>,
    seq: u64,
    running_since: Option<i64>,
    quiet_since: Option<i64>,
}

impl TurnAccounting {
    pub(crate) fn new(
        harness: HarnessKind,
        agent: Option<String>,
        model: Option<String>,
        resumed_session: Option<String>,
        previous_cost: Option<UsageCost>,
    ) -> Self {
        Self {
            harness: Some(harness),
            agent,
            model,
            resumed_session,
            previous_cost,
            ..Self::default()
        }
    }

    pub fn observe(&mut self, event: &ChatEvent) -> Result<()> {
        if event.seq <= self.seq {
            return Ok(());
        }
        if event.seq != self.seq + 1 {
            return Err(HarnessError::Invalid("missing turn journal event".into()));
        }
        let data = &event.data;
        match event.kind.as_str() {
            "usage" => {
                let number = |key: &str, alternate: &str| {
                    data[key].as_u64().or_else(|| data[alternate].as_u64())
                };
                let token_count = |previous: Option<u64>, value: Option<u64>| {
                    if self.harness == Some(HarnessKind::Pi) {
                        previous.unwrap_or(0).checked_add(value?)
                    } else {
                        value
                    }
                };
                self.input_tokens = token_count(self.input_tokens, number("input_tokens", "input"));
                self.output_tokens =
                    token_count(self.output_tokens, number("output_tokens", "output"));
                self.cached_tokens = token_count(
                    self.cached_tokens,
                    number("cached_input_tokens", "cache_read_input_tokens")
                        .or_else(|| data["cacheRead"].as_u64()),
                );
                self.cache_write_tokens = token_count(
                    self.cache_write_tokens,
                    number("cache_creation_input_tokens", "cacheWrite"),
                );
            }
            "context_usage" if !data["cost"].is_null() => {
                self.session_cost = Some(serde_json::from_value(data["cost"].clone())?);
            }
            "tool_end" => {
                self.tools += 1;
                self.tool_errors +=
                    u64::from(data["status"] == "failed" || data["is_error"] == true);
            }
            "completed" => {
                self.stop_reason = data["stop_reason"]
                    .as_str()
                    .or_else(|| data["state"].as_str())
                    .map(str::to_owned);
            }
            _ => {}
        }
        self.first_event_ms.get_or_insert(event.created_at_ms);
        self.last_event_ms = Some(event.created_at_ms);
        self.seq = event.seq;
        self.quiet_since = None;
        Ok(())
    }

    pub fn progress(&mut self, state: TurnState, waiting: bool, now: i64) {
        self.is_stalled = false;
        if state != TurnState::Running || waiting {
            self.quiet_since = None;
            self.running_since = None;
            return;
        }
        self.is_slow |= now.saturating_sub(*self.running_since.get_or_insert(now)) >= SLOW_MS;
        self.is_stalled = now.saturating_sub(*self.quiet_since.get_or_insert(now)) >= STALL_MS;
        self.was_stalled |= self.is_stalled;
    }

    pub fn delta_micros(&self, previous: Option<&UsageCost>) -> Option<u64> {
        let now = self.session_cost.as_ref()?;
        let before = previous?;
        let delta = (now.amount - before.amount) * 1_000_000.0;
        (before.currency == now.currency
            && now.currency.len() == 3
            && now.currency.bytes().all(|c| c.is_ascii_alphabetic())
            && before.amount >= 0.0
            && (0.0..i64::MAX as f64).contains(&delta))
        .then(|| delta.round() as u64)
    }

    pub(crate) fn save(&self, db: &Connection, chat: &str, turn: &TurnRecord) -> state::Result<()> {
        let mut amount = None;
        let mut currency = None;
        let mut dated_ms = None;
        let mut prices = None;
        let mut source = None;
        if turn.state.is_terminal() {
            if self.resumed_session.is_some()
                && self.resumed_session == turn.provider_session_id
                && let Some(delta) = self.delta_micros(self.previous_cost.as_ref())
            {
                amount = Some(delta);
                currency = self
                    .session_cost
                    .as_ref()
                    .map(|cost| cost.currency.to_ascii_uppercase());
                source = Some("reported_delta");
            } else if self.session_cost.is_none()
                && self.cached_tokens.unwrap_or(0) == 0
                && self.cache_write_tokens.unwrap_or(0) == 0
                && let (Some(input), Some(output), Some(model)) =
                    (self.input_tokens, self.output_tokens, self.model.as_deref())
                && let Some((provider, name)) = model.split_once('/')
                && let Some(provider) = ModelCatalog::embedded().provider(provider)
                && let Some(price) = provider.model(name)
                && let Some(unit) = provider.currency.as_deref()
                && let Some(cost) = price.cost_micros(input, output)
            {
                amount = Some(cost);
                currency = Some(unit.to_ascii_uppercase());
                dated_ms = Some(price.dated_ms);
                prices = Some(
                    serde_json::json!({"input":price.input_price,"output":price.output_price}),
                );
                source = Some("catalog");
            }
        }
        let reading = serde_json::json!({
            "agent":self.agent,"harness":self.harness,"chat_id":chat, "model":self.model, "state":turn.state,
            "first_event_ms":self.first_event_ms, "last_event_ms":self.last_event_ms,
            "input_tokens":self.input_tokens,"output_tokens":self.output_tokens,
            "cached_tokens":self.cached_tokens,"cache_write_tokens":self.cache_write_tokens,
            "session_cost":self.session_cost,"cost_micros":amount, "currency":currency,
            "price_dated_ms":dated_ms,"prices_per_million":prices,"cost_source":source,"tools":self.tools,
            "tool_errors":self.tool_errors,"stop_reason":self.stop_reason,
            "is_slow":self.is_slow,"is_stalled":self.is_stalled,"was_stalled":self.was_stalled,
        });
        db.execute(
            "INSERT INTO turn_ledger_v1(chat_id,turn_id,month,ended_at_ms,reading)
             VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(chat_id,turn_id) DO UPDATE SET reading=excluded.reading,
                ended_at_ms=excluded.ended_at_ms,month=excluded.month",
            params![
                chat,
                turn.id,
                &utc_time(turn.updated_at_ms)[..7],
                turn.state.is_terminal().then_some(turn.updated_at_ms),
                reading.to_string()
            ],
        )?;
        Ok(())
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Summary {
    pub turns: i64,
    pub stalled: i64,
    pub slow: i64,
    pub tools: i64,
    pub tool_errors: i64,
    pub unknown_costs: i64,
    pub costs_micros: BTreeMap<String, i64>,
}

pub async fn summary(store: &StateStore, month: String) -> state::Result<Summary> {
    store
        .call(move |db, _| {
            let mut statement = db.prepare(
                "SELECT json_extract(reading,'$.currency'),count(*),
             sum(json_extract(reading,'$.was_stalled')),sum(json_extract(reading,'$.is_slow')),
             sum(json_extract(reading,'$.tools')),sum(json_extract(reading,'$.tool_errors')),
             sum(json_extract(reading,'$.cost_micros')) FROM turn_ledger_v1
             WHERE month=?1 GROUP BY 1",
            )?;
            let mut rows = statement.query([month])?;
            let mut result = Summary::default();
            while let Some(row) = rows.next()? {
                let count = row.get::<_, i64>(1)?;
                result.turns += count;
                result.stalled += row.get::<_, i64>(2)?;
                result.slow += row.get::<_, i64>(3)?;
                result.tools += row.get::<_, i64>(4)?;
                result.tool_errors += row.get::<_, i64>(5)?;
                if let Some(currency) = row.get::<_, Option<String>>(0)? {
                    result.costs_micros.insert(currency, row.get(6)?);
                } else {
                    result.unknown_costs += count;
                }
            }
            Ok(result)
        })
        .await
}
