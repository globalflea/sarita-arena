// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `LTLEvaluationTests`: safety, liveness, until, bounded response, pending deadlines, frame
//! order and witness frames.

mod common;

use common::runs::ms;
use sarita_arena::check::{LtlFormula, LtlVerdict, Predicate, verify_frames};
use sarita_arena::trace::Frame;

fn frame(sequence: u64, millis: u64, node: &str, event_type: &str) -> Frame {
    Frame::new(sequence, ms(millis), node, event_type, "")
}

fn trace(events: &[(u64, &str)]) -> Vec<Frame> {
    events
        .iter()
        .zip(1..)
        .map(|(&(t, e), seq)| frame(seq, t, "N", e))
        .collect()
}

fn is(event_type: &str) -> LtlFormula {
    LtlFormula::Atom(Predicate::event_type(event_type))
}

fn not_corrupted() -> LtlFormula {
    LtlFormula::always(Predicate::new("notCorrupted", |f| {
        f.event_type != "CORRUPTED"
    }))
}

#[test]
fn always_not_corrupted_holds_on_a_clean_trace_and_fails_on_the_corrupted_frame() {
    let clean = verify_frames(
        &not_corrupted(),
        &trace(&[(10, "START"), (20, "PING"), (30, "END")]),
        "NO_CORRUPTION",
        None,
    );
    assert!(clean.is_satisfied());
    assert_eq!(clean.violation_index, None);

    let failed = verify_frames(
        &not_corrupted(),
        &trace(&[(10, "START"), (20, "CORRUPTED"), (30, "END")]),
        "NO_CORRUPTION",
        None,
    );
    assert!(!failed.is_satisfied());
    assert_eq!(failed.violation_index, Some(1));
    assert_eq!(failed.violation_time, Some(ms(20)));
    assert_eq!(
        failed.violation_frame.map(|f| f.event_type),
        Some("CORRUPTED".to_owned())
    );
}

#[test]
fn eventually_holds_when_the_task_finishes_and_is_pending_while_it_has_not() {
    let done = LtlFormula::eventually(Predicate::event_type("TASK_COMPLETE"));
    let complete = trace(&[(10, "INIT"), (50, "PROCESSING"), (100, "TASK_COMPLETE")]);
    assert!(verify_frames(&done, &complete, "TASK_MUST_FINISH", None).is_satisfied());

    let open = verify_frames(
        &done,
        &trace(&[(10, "INIT"), (50, "PROCESSING")]),
        "TASK_MUST_FINISH",
        None,
    );
    assert_eq!(open.verdict, LtlVerdict::Inconclusive);
    assert_eq!(open.violation_index, None);
    assert!(
        open.pending_explanation
            .as_deref()
            .is_some_and(|p| p.contains("not observed by the end of the trace"))
    );
    assert!(
        open.description()
            .starts_with("⏳ [PENDING] Rule 'TASK_MUST_FINISH'")
    );
}

#[test]
fn until_requires_the_sync_state_before_completion() {
    let until = LtlFormula::Until(Box::new(is("SYNCING")), Box::new(is("SYNC_DONE")));
    let valid = trace(&[
        (10, "SYNCING"),
        (20, "SYNCING"),
        (30, "SYNC_DONE"),
        (40, "RUNNING"),
    ]);
    assert!(verify_frames(&until, &valid, "SYNC_PRECEDENCE", None).is_satisfied());
    let invalid = trace(&[(10, "SYNCING"), (20, "IDLE"), (30, "SYNC_DONE")]);
    assert!(!verify_frames(&until, &invalid, "SYNC_PRECEDENCE", None).is_satisfied());
}

fn bounded() -> LtlFormula {
    LtlFormula::response(
        Predicate::event_type("REQUEST"),
        Predicate::event_type("RESPONSE"),
        Some(ms(50)),
    )
}

#[test]
fn a_request_must_be_answered_within_its_bound() {
    let fast = trace(&[(10, "REQUEST"), (30, "HEARTBEAT"), (40, "RESPONSE")]);
    assert!(verify_frames(&bounded(), &fast, "BOUNDED_RESPONSE", None).is_satisfied());
    let slow = verify_frames(
        &bounded(),
        &trace(&[(10, "REQUEST"), (50, "HEARTBEAT"), (80, "RESPONSE")]),
        "B",
        None,
    );
    assert!(!slow.is_satisfied());
    assert_eq!(slow.violation_index, Some(0));
}

#[test]
fn several_specifications_hold_on_one_trace() {
    let frames = trace(&[
        (10, "LOGIN_ATTEMPT"),
        (20, "CREDENTIAL_OK"),
        (30, "SESSION_ESTABLISHED"),
    ]);
    let specs = [
        LtlFormula::eventually(Predicate::event_type("SESSION_ESTABLISHED")),
        LtlFormula::always(Predicate::new("noAuthFail", |f| {
            f.event_type != "AUTH_FAILED"
        })),
        LtlFormula::response(
            Predicate::event_type("LOGIN_ATTEMPT"),
            Predicate::event_type("SESSION_ESTABLISHED"),
            Some(ms(50)),
        ),
    ];
    assert!(
        specs
            .iter()
            .all(|spec| verify_frames(spec, &frames, "SPEC", None).is_satisfied())
    );
}

#[test]
fn a_deadline_past_the_recording_is_pending_and_observing_past_it_decides() {
    let frames = trace(&[
        (10, "REQUEST"),
        (30, "RESPONSE"),
        (90, "REQUEST"),
        (100, "HEARTBEAT"),
    ]);
    let open = verify_frames(&bounded(), &frames, "SLA", None);
    assert_eq!(open.verdict, LtlVerdict::Inconclusive);
    assert!(
        open.pending_explanation
            .as_deref()
            .is_some_and(|p| p.contains("deadline 00:00:00.050 after t=00:00:00.090"))
    );
    let closed = verify_frames(&bounded(), &frames, "SLA", Some(ms(200)));
    assert_eq!(closed.verdict, LtlVerdict::Violated);
    assert_eq!(closed.violation_index, Some(2));
    assert_eq!(closed.violation_time, Some(ms(90)));
}

#[test]
fn an_empty_trace_is_pending_and_frames_are_checked_in_time_order_with_indexes_as_given() {
    let empty = verify_frames(
        &LtlFormula::always(Predicate::new("true", |_| true)),
        &[],
        "EMPTY",
        None,
    );
    assert_eq!(empty.verdict, LtlVerdict::Inconclusive);
    assert!(
        empty
            .pending_explanation
            .as_deref()
            .is_some_and(|p| p.contains("empty trace"))
    );

    let unordered = vec![
        frame(2, 20, "A", "CORRUPTED"),
        frame(1, 10, "A", "START"),
        frame(3, 30, "A", "END"),
    ];
    let starts_first = LtlFormula::Until(Box::new(is("START")), Box::new(is("CORRUPTED")));
    assert!(verify_frames(&starts_first, &unordered, "ORDER", None).is_satisfied());
    let report = verify_frames(&not_corrupted(), &unordered, "NO_CORRUPTION", None);
    assert_eq!(report.violation_index, Some(0));
    assert_eq!(report.violation_frame.map(|f| f.sequence_id), Some(2));
}

#[test]
fn a_failed_formula_other_than_always_names_the_witness_frame_and_why() {
    let interrupted = trace(&[(10, "SYNCING"), (20, "IDLE"), (30, "SYNC_DONE")]);
    let until = verify_frames(
        &LtlFormula::Until(Box::new(is("SYNCING")), Box::new(is("SYNC_DONE"))),
        &interrupted,
        "SYNC",
        None,
    );
    assert_eq!(until.verdict, LtlVerdict::Violated);
    assert_eq!(until.violation_index, Some(1));
    assert_eq!(
        until
            .violation_frame
            .as_ref()
            .map(|f| f.event_type.as_str()),
        Some("IDLE")
    );
    assert!(
        until
            .failure_explanation
            .as_deref()
            .is_some_and(|e| e.contains("fails at sample 1")),
        "{}",
        until.description()
    );

    let within = LtlFormula::EventuallyWithin(ms(50), Box::new(is("DONE")));
    let late = verify_frames(&within, &interrupted, "DONE", Some(ms(200)));
    assert_eq!(late.verdict, LtlVerdict::Violated);
    assert_eq!(late.violation_index, Some(0));
    assert!(
        late.failure_explanation
            .as_deref()
            .is_some_and(|e| e.contains("no sample in [00:00:00.010, 00:00:00.060]"))
    );

    let frames = trace(&[(10, "REQUEST"), (30, "RESPONSE"), (90, "REQUEST")]);
    let response = verify_frames(&bounded(), &frames, "SLA", Some(ms(200)));
    assert_eq!(response.violation_index, Some(2));
    let explanation = response.failure_explanation.unwrap_or_default();
    assert!(
        explanation.contains("failed at frame 2 (REQUEST)"),
        "{explanation}"
    );
    assert!(explanation.contains("no sample in [00:00:00.090, 00:00:00.140]"));
}

#[test]
fn formulas_are_written_as_swift_writes_them() {
    assert_eq!(
        bounded().to_string(),
        "◻((eventType == 'REQUEST' → ◇[≤ 00:00:00.050](eventType == 'RESPONSE')))"
    );
    let other = LtlFormula::GloballyWithin(
        ms(5),
        Box::new(LtlFormula::Not(Box::new(LtlFormula::Next(Box::new(is(
            "X",
        )))))),
    );
    assert_eq!(
        other.to_string(),
        "◻[≤ 00:00:00.005](¬(◯(eventType == 'X')))"
    );
}
