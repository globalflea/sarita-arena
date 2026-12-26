// Copyright (c) 2026 the Sarita project authors

//! Named deliveries in virtual runs: `expect delivery … as first` gives the first matching
//! delivery a value (frame `NAME_BOUND`), later conditions read its fields; reading it before it has a value fails a
//! check with a message and makes a `where` or `when` false with a note; faults (a duplicated delivery, a dropped
//! one); rebinding; reproducible runs.

mod common;

use common::runs::{ms, of_type, run, summaries};
use sarita_arena::report::FailureKind;
use sarita_arena::trace::json_lines;

/// Panel sends `POST /task` with the same `id` twice (a second attempt), at 100 ms and 300 ms; `extra` adds rules.
fn scenario(extra: &str) -> String {
    format!(
        r#"scenario "Named" {{
    topology {{ node Panel: "client"; node Service: "server"; link Panel <-> Service [latency: 10ms]; }}
    rule Watch {{ at 0ms then expect delivery Panel -> Service: "POST" "/task" as first within 1s; }}
    rule First {{ at 100ms then emit Panel -> Service: "POST" path "/task" headers {{ "x-try": "1" }} payload {{ "id": 7, "try": 1 }}; }}
    rule Again {{ at 300ms then emit Panel -> Service: "POST" path "/task" payload {{ "id": 7, "try": 2 }}; }}
{extra}
}}"#
    )
}

#[test]
fn a_later_check_compares_a_delivery_with_the_named_first_one() {
    let (report, frames) = run(
        &scenario(
            r#"    rule Check { at 200ms then expect delivery Panel -> Service: "POST" "/task" where body.try == 2 && body.id == first.body.id within 1s; }"#,
        ),
        ms(2_000),
    );
    assert!(report.failures.is_empty(), "{:?}", summaries(&report));
    let bound = of_type(&frames, "NAME_BOUND");
    assert_eq!(bound.len(), 1);
    assert_eq!(bound[0].source_node, "Expect");
    assert_eq!(bound[0].timestamp.clock_string(), "00:00:00.110");
    let delivered = of_type(&frames, "DELIVERED");
    assert_eq!(
        bound[0].payload,
        format!(r#"{{"frame":{},"name":"first"}}"#, delivered[0].sequence_id)
    );
}

#[test]
fn every_field_of_a_named_request_delivery_is_readable() {
    let (report, _) = run(
        &scenario(
            r#"    rule Check { at 200ms then require that first.method == "POST" && first.type == "POST" && first["path"] == "/task"
        && first.source == "Panel" && first.target == "Service" && first["headers"]["x-try"] == "1" && first.body.try == 1
        && first.time == 110000 && first.frame is integer && first.tls == null; }"#,
        ),
        ms(500),
    );
    assert!(report.failures.is_empty(), "{:?}", summaries(&report));
}

#[test]
fn a_check_that_reads_a_name_before_it_has_a_value_fails_and_says_why() {
    let (report, frames) = run(
        &scenario(
            r#"    rule Early { at 50ms then expect that first.body.id == 7; }
    rule Assert { at 60ms then assert(first.body.id == 7, "id seen"); }"#,
        ),
        ms(500),
    );
    assert_eq!(
        summaries(&report),
        [
            "test.arena:6:31: expectation failed: expect that (first.body.id == 7): 'first' has no value yet: the expectation at test.arena:3:30 has not matched a delivery (expected (first.body.id == 7); actual 'first' has no value yet: the expectation at test.arena:3:30 has not matched a delivery)",
            "test.arena:7:32: assertion failed: id seen: 'first' has no value yet: the expectation at test.arena:3:30 has not matched a delivery (expected (first.body.id == 7); actual 'first' has no value yet: the expectation at test.arena:3:30 has not matched a delivery)",
        ]
    );
    assert_eq!(of_type(&frames, "NAME_BOUND").len(), 1);
}

#[test]
fn a_where_or_when_that_reads_a_name_too_early_is_false_and_noted_once() {
    let (report, frames) = run(
        &scenario(
            r#"    rule Check { at 0ms then expect no delivery Panel -> Service: "POST" "/task" where !(body.id == first.body.id) within 1s; }
    rule Seen { when first.body.try == 1 then log "first seen"; }"#,
        ),
        ms(500),
    );
    assert!(report.failures.is_empty(), "{:?}", summaries(&report));
    let notes: Vec<String> = of_type(&frames, "LOG")
        .iter()
        .filter(|f| f.source_node == "Arena")
        .map(|f| format!("{} {}", f.timestamp.clock_string(), f.payload))
        .collect();
    assert_eq!(
        notes,
        [
            "00:00:00.000 the condition at test.arena:7:5 is false: 'first' has no value yet: the expectation at test.arena:3:30 has not matched a delivery",
            "00:00:00.110 the where at test.arena:6:30 is false: 'first' has no value yet: the expectation at test.arena:3:30 has not matched a delivery",
        ]
    );
    let logged: Vec<String> = of_type(&frames, "LOG")
        .iter()
        .filter(|f| f.source_node == "Log")
        .map(|f| f.timestamp.clock_string())
        .collect();
    assert_eq!(logged, ["00:00:00.110"]);
}

#[test]
fn a_duplicated_delivery_does_not_rebind_and_a_dropped_one_never_binds() {
    let (report, frames) = run(
        &scenario(
            r#"    rule Twice { at 50ms then chaos duplicate from Panel rate 1.0 for 100ms; }
    rule Check { at 200ms then require that first.body.try == 1; }"#,
        ),
        ms(500),
    );
    assert!(report.failures.is_empty(), "{:?}", summaries(&report));
    assert_eq!(of_type(&frames, "NAME_BOUND").len(), 1);

    let (report, frames) = run(
        &scenario(
            r#"    rule Lose { at 50ms then chaos drop on Service rate 1.0 for 500ms; }
    rule Check { at 600ms then require that first.body.try == 1; }"#,
        ),
        ms(1_000),
    );
    assert!(of_type(&frames, "NAME_BOUND").is_empty());
    let messages: Vec<&str> = report.failures.iter().map(|f| f.message.as_str()).collect();
    assert!(
        messages.contains(&"require that (first.body.try == 1): 'first' has no value yet: the expectation at test.arena:3:30 has not matched a delivery"),
        "{messages:?}"
    );
}

#[test]
fn an_expectation_armed_again_rebinds_its_name_and_says_which_value_it_replaces() {
    let source = r#"scenario "Again" {
    topology { node Panel: "client"; node Service: "server"; link Panel <-> Service [latency: 10ms]; }
    rule Send { every 100ms then emit Panel -> Service: "TICK" payload { "sent": Arena.Time }; }
    rule Watch { every 250ms then expect delivery Panel -> Service: "TICK" as last within 1s; }
    rule Check { at 600ms then require that last.body.sent == 500000; }
}"#;
    let (report, frames) = run(source, ms(700));
    assert!(report.failures.is_empty(), "{:?}", summaries(&report));
    let bound: Vec<String> = of_type(&frames, "NAME_BOUND")
        .iter()
        .map(|f| f.payload.clone())
        .collect();
    assert_eq!(bound.len(), 2, "{bound:?}");
    assert!(bound[1].contains(r#""replaces":"#), "{bound:?}");
}

#[test]
fn an_emit_payload_that_reads_a_name_too_early_is_not_sent() {
    let (report, frames) = run(
        &scenario(
            r#"    rule Echo { at 50ms then emit Service -> Panel: "ECHO" payload { "id": first.body.id }; }"#,
        ),
        ms(500),
    );
    assert!(of_type(&frames, "ECHO").is_empty());
    let runtime: Vec<&str> = report
        .failures
        .iter()
        .filter(|f| f.kind == FailureKind::Runtime)
        .map(|f| f.message.as_str())
        .collect();
    assert_eq!(
        runtime,
        [
            "emit not carried out: 'first' has no value yet: the expectation at test.arena:3:30 has not matched a delivery"
        ]
    );
}

#[test]
fn runs_with_named_deliveries_are_reproducible() {
    let source = scenario(
        r#"    rule Check { at 200ms then expect delivery Panel -> Service: "POST" "/task" where body.id == first.body.id within 1s; }"#,
    );
    let (_, first) = run(&source, ms(1_000));
    let (_, second) = run(&source, ms(1_000));
    assert_eq!(json_lines(&first), json_lines(&second));
}
