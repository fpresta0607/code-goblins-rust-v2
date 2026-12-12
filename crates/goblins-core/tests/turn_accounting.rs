use goblins_core::{
    harness::{ChatEvent, TurnState, UsageCost},
    turn_ledger::TurnAccounting,
};
use serde_json::{Value, json};

fn event(seq: u64, kind: &str, data: Value) -> ChatEvent {
    ChatEvent {
        seq,
        turn_id: "turn".into(),
        kind: kind.into(),
        text: None,
        data,
        created_at_ms: seq as i64 * 1000,
    }
}

#[test]
fn replay_after_restart_cannot_count_a_tool_or_its_error_twice() {
    let mut turn = TurnAccounting::default();
    let start = event(1, "tool_start", json!({"id":"one"}));
    let end = event(2, "tool_end", json!({"id":"one","status":"failed"}));
    turn.observe(&start).unwrap();
    let saved = serde_json::to_vec(&turn).unwrap();
    let mut restored: TurnAccounting = serde_json::from_slice(&saved).unwrap();
    restored.observe(&start).unwrap();
    restored.observe(&end).unwrap();
    restored.observe(&end).unwrap();

    assert_eq!((restored.tools, restored.tool_errors), (1, 1));
    assert_eq!(
        (restored.first_event_ms, restored.last_event_ms),
        (Some(1000), Some(2000))
    );
    assert!(restored.observe(&event(4, "message", json!({}))).is_err());
}

#[test]
fn a_session_total_needs_a_matching_previous_reading_and_a_reset_is_unknown() {
    let previous = UsageCost {
        amount: 3.25,
        currency: "USD".into(),
    };
    for (currency, amount, expected) in [
        ("USD", 4.0, Some(750000)),
        ("USD", 3.25, Some(0)),
        ("USD", 1.0, None),
        ("EUR", 4.0, None),
    ] {
        let mut turn = TurnAccounting::default();
        turn.observe(&event(
            1,
            "context_usage",
            json!({"used":200,"size":400,"cost":{"amount":amount,"currency":currency}}),
        ))
        .unwrap();

        assert_eq!(turn.delta_micros(None), None);
        assert_eq!(turn.delta_micros(Some(&previous)), expected);
        assert_eq!(turn.input_tokens, None);
    }
}

#[test]
fn waiting_for_capacity_or_permission_never_counts_as_silence() {
    let mut turn = TurnAccounting::default();
    turn.progress(TurnState::Queued, false, 0);
    turn.progress(TurnState::Running, false, 900_000);
    turn.progress(TurnState::Running, true, 1_300_000);
    turn.progress(TurnState::Running, false, 2_000_000);
    assert!(!turn.is_stalled);
    turn.progress(TurnState::Running, false, 2_300_000);
    assert!(turn.is_stalled);
    turn.observe(&event(
        1,
        "usage",
        json!({"input_tokens":12,"output_tokens":4,"cached_input_tokens":3}),
    ))
    .unwrap();
    turn.progress(TurnState::Running, false, 2_301_000);
    assert!(!turn.is_stalled);
    assert_eq!(
        (turn.input_tokens, turn.output_tokens, turn.cached_tokens),
        (Some(12), Some(4), Some(3))
    );
}
