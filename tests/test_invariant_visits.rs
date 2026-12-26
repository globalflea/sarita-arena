// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `InvariantVisitsAndDataTests`: scoped invariants judged per scene visit, `Event.Data` and
//! `Event.Delivery` in invariants, and failures that name their witness frame.

mod common;

use std::collections::BTreeSet;

use common::runs::{failures_of, ms, of_type, run, summaries};
use sarita_arena::check::event_contents;
use sarita_arena::report::FailureKind;
use sarita_arena::trace::Frame;
use sarita_arena::value::Value;

/// Scene "Busy" is active in [100 ms, 1 s) and again in [1.5 s, 2.5 s).
fn two_visits(rules: &str, invariant: &str) -> String {
    format!(
        r#"scenario "S" {{
            topology {{ node A: "a"; node B: "b"; }}
            rule Enter1 {{ at 100ms then scene "Busy"; }}
            rule Leave1 {{ at 1s then scene "Idle"; }}
            rule Enter2 {{ at 1500ms then scene "Busy"; }}
            rule Leave2 {{ at 2500ms then scene "Idle"; }}
            {rules}
            invariants {{ scoped (scene: "Busy") {{ {invariant} }} }}
        }}"#
    )
}

#[test]
fn a_response_deadline_after_a_scene_exit_is_pending_not_answered_by_the_next_visit() {
    let (report, frames) = run(
        &two_visits(
            r#"rule Ping { at 900ms then emit A -> B: "PING"; } rule Pong { at 1600ms then emit B -> A: "PONG"; }"#,
            r#"response trigger: (Event.Type == "PING"), response: (Event.Type == "PONG"), within: 1s;"#,
        ),
        ms(3000),
    );
    assert_eq!(
        of_type(&frames, "SCENE_CHANGE")
            .iter()
            .filter(|f| f.payload == "Busy")
            .count(),
        2
    );
    assert!(report.is_success, "{:?}", summaries(&report));
    assert!(report.ltl_violations.is_empty());
    assert_eq!(report.pending_checks.len(), 1);
    assert!(
        report.pending_checks[0].contains("in scene 'Busy' (visit 1 of 2"),
        "{:?}",
        report.pending_checks
    );
}

#[test]
fn eventually_must_hold_in_every_visit_from_that_visits_first_frame_and_the_failure_names_it() {
    let (report, frames) = run(
        &two_visits(
            r#"rule Ready { at 150ms then emit A -> B: "READY"; }"#,
            r#"eventually within 300ms: (Event.Type == "READY");"#,
        ),
        ms(3000),
    );
    assert!(!report.is_success);
    let failures = failures_of(&report, FailureKind::Invariant);
    assert_eq!(failures.len(), 1);
    let failure = failures[0];
    assert!(
        failure.message.contains("in scene 'Busy' (visit 2 of 2"),
        "{}",
        failure.message
    );
    assert!(
        failure.message.contains("no sample in ["),
        "{}",
        failure.message
    );
    let second_entry = frames
        .iter()
        .rev()
        .find(|f| f.event_type == "SCENE_CHANGE" && f.payload == "Busy")
        .expect("entry");
    assert_eq!(failure.frames, [second_entry.sequence_id]);
    assert_eq!(failure.time, ms(1500));
    assert_eq!(failure.scene.as_deref(), Some("Busy"));
}

#[test]
fn a_single_visit_is_one_check_without_a_visit_label() {
    let (report, _) = run(
        r#"scenario "S" {
            topology { node A: "a"; node B: "b"; }
            rule Enter { at 100ms then scene "Busy"; }
            rule Ping { at 900ms then emit A -> B: "PING"; }
            rule Leave { at 1s then scene "Idle"; }
            invariants { scoped (scene: "Busy") {
                response trigger: (Event.Type == "PING"), response: (Event.Type == "PONG"), within: 1s;
            } }
        }"#,
        ms(3000),
    );
    assert!(report.is_success);
    assert_eq!(report.pending_checks.len(), 1);
    assert!(
        report.pending_checks[0].starts_with("in scene 'Busy': ⏳ [PENDING]"),
        "{:?}",
        report.pending_checks
    );
}

fn orders(second_quantity: i64) -> String {
    format!(
        r#"scenario "S" {{
            topology {{ node A: "a"; node B: "b"; }}
            rule First {{ at 100ms then emit A -> B: "ORDER" payload {{ "qty": 3, "item": {{ "id": "x1" }} }}; }}
            rule Second {{ at 200ms then emit A -> B: "ORDER" payload {{ "qty": {second_quantity}, "item": {{ "id": "x2" }} }}; }}
            rule Plain {{ at 300ms then emit A -> B: "PING"; }}
            invariants {{
                always (Event.Type != "ORDER" || Event.Data.qty > 0);
                always (Event.Type != "DELIVERED" || Event.Delivery.type != "ORDER"
                        || (Event.Delivery["from"] == "A" && Event.Data.qty > 0 && Event.Data.item.id != null));
                always (Event.Type != "PING" || Event.Data == "PING");
                always (Event.Type != "DELIVERED" || Event.Delivery.type != "PING" || Event.Data == "PING");
            }}
        }}"#
    )
}

#[test]
fn invariants_read_message_contents_through_event_data_and_event_delivery() {
    let (good, _) = run(&orders(5), ms(1000));
    assert!(good.is_success, "{:?}", summaries(&good));

    let (bad, frames) = run(&orders(0), ms(1000));
    let failures = failures_of(&bad, FailureKind::Invariant);
    assert_eq!(failures.len(), 2, "{:?}", summaries(&bad));
    let sent = frames
        .iter()
        .find(|f| f.event_type == "ORDER" && f.payload.contains("x2"))
        .expect("sent");
    let delivered = frames
        .iter()
        .find(|f| f.event_type == "DELIVERED" && f.payload.contains("x2"))
        .expect("delivered");
    let named: BTreeSet<u64> = failures
        .iter()
        .flat_map(|f| f.frames.iter().copied())
        .collect();
    assert_eq!(
        named,
        BTreeSet::from([sent.sequence_id, delivered.sequence_id])
    );
}

#[test]
fn event_data_is_parsed_json_or_the_text_and_delivered_frames_unwrap_the_message_payload() {
    let contents = |event_type: &str, payload: &str| {
        event_contents(&Frame::new(1, ms(0), "N", event_type, payload))
    };
    let (data, delivery) = contents("X", r#"{"a":1}"#);
    assert_eq!(
        data,
        Value::Object([("a".to_owned(), Value::Integer(1))].into())
    );
    assert_eq!(delivery, Value::Null);
    assert_eq!(
        contents("X", "not json"),
        (Value::String("not json".into()), Value::Null)
    );
    let (data, delivery) = contents("DELIVERED", r#"{"from":"A","payload":{"q":2},"type":"T"}"#);
    assert_eq!(
        data,
        Value::Object([("q".to_owned(), Value::Integer(2))].into())
    );
    assert_eq!(delivery.get("from"), Some(&Value::String("A".into())));
}

#[test]
fn a_failed_response_names_the_unanswered_trigger_and_what_was_missing() {
    let (report, frames) = run(
        r#"scenario "S" {
            topology { node A: "a"; node B: "b"; }
            rule P0 { at 0ms then emit A -> B: "PING"; }
            rule Q0 { at 100ms then emit B -> A: "PONG"; }
            rule P1 { at 500ms then emit A -> B: "PING"; }
            invariants { response trigger: (Event.Type == "PING"), response: (Event.Type == "PONG"), within: 1s; }
        }"#,
        ms(2000),
    );
    let failure = failures_of(&report, FailureKind::Invariant)[0];
    let trigger = frames
        .iter()
        .rev()
        .find(|f| f.event_type == "PING")
        .expect("trigger");
    assert_eq!(failure.frames, [trigger.sequence_id]);
    assert_eq!(failure.time, ms(500));
    assert!(
        failure
            .message
            .contains("no sample in [00:00:00.500, 00:00:01.500]"),
        "{}",
        failure.message
    );
}
