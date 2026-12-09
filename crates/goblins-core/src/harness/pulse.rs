use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

pub(crate) const PULSE_FILE: &str = "pulse.json";
const QUIET_REPORT_EVERY_MS: i64 = 30_000;
const MAX_FAILED_CALLS_KEPT: usize = 1024;
const MAX_CALL_ID_BYTES: usize = 128;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TurnPulse {
    pub turn_id: String,
    pub tool_calls: u64,
    pub tool_failures: u64,
    pub reported_at_ms: i64,
}

pub(crate) struct Pulse {
    report: TurnPulse,
    failed: BTreeSet<String>,
    is_reported: bool,
}

impl Pulse {
    pub(crate) fn new(turn_id: String) -> Self {
        Self {
            report: TurnPulse {
                turn_id,
                tool_calls: 0,
                tool_failures: 0,
                reported_at_ms: 0,
            },
            failed: BTreeSet::new(),
            is_reported: false,
        }
    }

    pub(crate) fn observe(&mut self, update: &Value, now: i64) -> Option<&TurnPulse> {
        let kind = update["sessionUpdate"].as_str();
        let is_call = kind == Some("tool_call");
        let has_failed = (is_call || kind == Some("tool_call_update"))
            && update["status"] == "failed"
            && self.is_first_failure_of(update["toolCallId"].as_str());
        self.report.tool_calls += u64::from(is_call);
        self.report.tool_failures += u64::from(has_failed);
        let is_due = now.saturating_sub(self.report.reported_at_ms) >= QUIET_REPORT_EVERY_MS;
        if self.is_reported && !is_call && !has_failed && !is_due {
            return None;
        }
        self.report.reported_at_ms = now;
        self.is_reported = true;
        Some(&self.report)
    }

    fn is_first_failure_of(&mut self, call: Option<&str>) -> bool {
        let Some(call) = call.filter(|call| call.len() <= MAX_CALL_ID_BYTES) else {
            return true;
        };
        if self.failed.contains(call) {
            return false;
        }
        if self.failed.len() < MAX_FAILED_CALLS_KEPT {
            self.failed.insert(call.to_owned());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn counts(pulse: &mut Pulse, update: Value, now: i64) -> Option<(u64, u64, i64)> {
        pulse.observe(&update, now).map(|report| {
            (
                report.tool_calls,
                report.tool_failures,
                report.reported_at_ms,
            )
        })
    }

    #[test]
    fn each_tool_call_and_each_failed_call_is_counted_once() {
        let mut pulse = Pulse::new("turn".into());
        let call = |id: &str| json!({"sessionUpdate":"tool_call","toolCallId":id,"title":"Run"});
        let ends = |id: &str, status: &str| json!({"sessionUpdate":"tool_call_update","toolCallId":id,"status":status});

        let reports = [
            counts(&mut pulse, call("one"), 1_000),
            counts(&mut pulse, ends("one", "completed"), 1_001),
            counts(&mut pulse, call("two"), 1_002),
            counts(&mut pulse, ends("two", "failed"), 1_003),
            counts(&mut pulse, ends("two", "failed"), 1_004),
            counts(
                &mut pulse,
                json!({"sessionUpdate":"tool_call","toolCallId":"three","status":"failed"}),
                1_005,
            ),
        ];

        assert_eq!(
            reports,
            [
                Some((1, 0, 1_000)),
                None,
                Some((2, 0, 1_002)),
                Some((2, 1, 1_003)),
                None,
                Some((3, 2, 1_005)),
            ]
        );
    }

    #[test]
    fn a_stretch_without_tools_is_reported_at_most_once_per_interval() {
        let mut pulse = Pulse::new("turn".into());
        let words = json!({"sessionUpdate":"agent_message_chunk"});

        let reports = [
            counts(&mut pulse, words.clone(), 50_000),
            counts(&mut pulse, words.clone(), 50_001),
            counts(&mut pulse, Value::Null, 79_999),
            counts(&mut pulse, words.clone(), 80_000),
            counts(&mut pulse, words, 80_001),
        ];

        assert_eq!(
            reports,
            [Some((0, 0, 50_000)), None, None, Some((0, 0, 80_000)), None]
        );
    }
}
