// Copyright (c) 2026 the Sarita project authors

//! Bad mocks are reported, never a crash or a hang: facts files, delays, answers, unknown nodes, the cycle limit,
//! argument errors, deep facts, query strings, fake responses (ported in part from Swift `RobustnessTests`).

mod common;

use common::bench::Bench;
use common::runs::{ms, of_type, summaries};
use sarita_arena::mock::{MAX_DELAY_MS, is_valid_delay, millis};
use sarita_arena::run::RunOutcome;

fn scenario(mock: &str, body: &str) -> String {
    format!(
        "scenario \"S\" {{\n    topology {{ node Hub: \"uut\"; mock D: {mock}; link Hub <-> D [latency: 1ms]; }}\n    {body}\n}}"
    )
}

fn messages(outcome: &RunOutcome) -> Vec<String> {
    outcome
        .report
        .failures
        .iter()
        .map(|f| f.message.clone())
        .collect()
}

#[test]
fn a_delay_too_long_to_schedule_is_an_invalid_effect_and_respond_still_answers() {
    let bench = Bench::new();
    bench.write("d.json", r#"{ "big": 1e20, "edge": 10000000000 }"#);
    bench.write(
        "d.grl",
        r#"rule Get { when request.method == "GET" then Respond(200, {}, big); Complete(); }
        rule Go { when event.type == "GO" then Send("Hub", "LATE", {}, big); StartTimer("t", big); StartTimer("ok", edge); Complete(); }"#,
    );
    let outcome = bench.run(
        &scenario(
            r#""d.grl" [facts: "d.json"]"#,
            r#"rule R { at 10ms then emit Hub -> D: "GET" path "/" as a; emit Hub -> D: "GO"; expect response a within 100ms { status == 501; }; }"#,
        ),
        42,
        ms(2000),
    );
    let messages = messages(&outcome);
    for function in ["Respond", "Send", "StartTimer"] {
        assert!(
            messages
                .iter()
                .any(|m| m.starts_with(&format!("{function}: delay must be"))
                    && m.contains("at most")),
            "{function}: {messages:?}"
        );
    }
    assert_eq!(
        messages.len(),
        3,
        "the delay at the bound is accepted: {messages:?}"
    );
    assert!(!of_type(&outcome.frames, "RESPONSE").is_empty());
}

#[test]
fn delays_have_a_bound_and_millis_never_overflows() {
    assert!(is_valid_delay(0.0) && is_valid_delay(MAX_DELAY_MS));
    assert!(!is_valid_delay(1e10 + 1.0) && !is_valid_delay(-1.0) && !is_valid_delay(f64::NAN));
    assert!(!is_valid_delay(f64::INFINITY));
    assert_eq!(
        millis(1.5),
        sarita_arena::VirtualTime::from_ticks(1_500_000)
    );
    assert_eq!(millis(f64::NAN), sarita_arena::VirtualTime::ZERO);
    assert_eq!(millis(-5.0), sarita_arena::VirtualTime::ZERO);
    assert_eq!(millis(1e300).as_micros(), 10_000_000_000_000);
}

#[test]
fn a_response_message_with_a_negative_or_fractional_exchange_id_is_ignored() {
    let bench = Bench::new();
    bench.write(
        "d.grl",
        r#"rule Fake { when start == true then Send("Hub", "RESPONSE", { "exchange": -1, "status": 200 }); Send("Hub", "RESPONSE", { "exchange": 1.5 }); Complete(); }
        rule Get { when request.method == "GET" then Respond(200); Complete(); }"#,
    );
    let outcome = bench.run(
        &scenario(
            r#""d.grl""#,
            r#"rule R { at 10ms then emit Hub -> D: "GET" path "/" as a; expect response a within 100ms { status == 200; }; }"#,
        ),
        42,
        ms(2000),
    );
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
}

/// Runs `D` with `facts` as its facts file (or none) and returns the failure messages.
fn with_facts(facts: Option<&str>) -> Vec<String> {
    let bench = Bench::new();
    bench.write("d.grl", "rule A { when start == true then Complete(); }");
    let declaration = match facts {
        Some(text) => {
            bench.write("d.json", text);
            r#""d.grl" [facts: "d.json"]"#
        }
        None => r#""d.grl" [facts: "absent.json"]"#,
    };
    let outcome = bench.run(
        &scenario(declaration, r#"rule R { at 5ms then log "on"; }"#),
        42,
        ms(100),
    );
    assert_eq!(
        of_type(&outcome.frames, "LOG").len(),
        1,
        "the rest of the scenario runs"
    );
    assert!(
        outcome
            .report
            .failures
            .iter()
            .all(|f| f.rule.as_deref() == Some("mock D")
                && f.location.as_ref().map(|l| l.line) == Some(2))
    );
    messages(&outcome)
}

#[test]
fn a_facts_file_that_is_missing_not_json_not_an_object_or_sets_a_reserved_fact_fails_at_the_declaration()
 {
    let missing = with_facts(None);
    assert!(
        missing[0].starts_with("cannot read the facts file ") && missing[0].contains("absent.json")
    );
    let broken = with_facts(Some("{ not json"));
    assert!(broken[0].contains("is not valid JSON"), "{broken:?}");
    let array = with_facts(Some("[1, 2]"));
    assert!(array[0].ends_with("must hold a JSON object"), "{array:?}");
    let reserved = with_facts(Some(r#"{ "timer": 1, "state": "X" }"#));
    assert!(
        reserved[0].ends_with("may not set 'state' (reserved)"),
        "the guide's order: {reserved:?}"
    );
    assert!(with_facts(Some(r#"{ "ok": 1 }"#)).is_empty());
}

#[test]
fn rules_that_do_not_compile_fail_at_the_declaration() {
    let bench = Bench::new();
    bench.write("d.grl", "rule Broken { when then }");
    let outcome = bench.run(&scenario(r#""d.grl""#, ""), 42, ms(100));
    assert!(
        messages(&outcome)[0].contains("do not compile"),
        "{:?}",
        messages(&outcome)
    );
}

#[test]
fn a_mock_that_never_answers_answers_a_non_request_or_calls_a_function_wrongly_is_reported() {
    let bench = Bench::new();
    bench.write(
        "d.grl",
        r#"rule Quiet { when request.method == "GET" then Record("SEEN", request.path); Complete(); }
        rule Wrong { when event.type == "WRONG" then Respond(200); Complete(); }
        rule Args { when event.type == "ARGS" then Send("Hub"); Complete(); }
        rule Status { when request.method == "PUT" then Respond(42); Complete(); }"#,
    );
    let outcome = bench.run(
        &scenario(
            r#""d.grl""#,
            r#"rule R { at 10ms then
                emit Hub -> D: "GET" path "/q" as q; emit Hub -> D: "WRONG"; emit Hub -> D: "ARGS";
                emit Hub -> D: "PUT" path "/p" as p;
                expect response q within 50ms { status == 501; body.error == "unhandled"; };
                expect response p within 50ms { status == 501; body.error == "error"; };
            }"#,
        ),
        42,
        ms(500),
    );
    let messages = messages(&outcome);
    assert_eq!(
        messages,
        [
            "Respond: the current input (event) expects no reply",
            "D: Invalid arguments for function 'Send': usage: Send(target, type, payload?, delayMs?)",
            "D: Invalid arguments for function 'Respond': usage: Respond(status 100–599, body?, …)",
        ]
    );
}

#[test]
fn a_fact_nested_too_deep_is_a_mock_error_and_the_input_is_discarded() {
    let bench = Bench::new();
    bench.write("d.json", r#"{ "x": {} }"#);
    bench.write(
        "d.grl",
        r#"rule Deeper { when event.type == "DEEPER" then x = { "a": x }; Complete(); }
        rule Show { when event.type == "SHOW" then Record("X", ToJSON(x) != ""); Complete(); }"#,
    );
    let pushes = "emit Hub -> D: \"DEEPER\"; ".repeat(140);
    let outcome = bench.run(
        &scenario(
            r#""d.grl" [facts: "d.json"]"#,
            &format!("rule R {{ at 10ms then {pushes} emit Hub -> D: \"SHOW\"; }}"),
        ),
        42,
        ms(500),
    );
    let messages = messages(&outcome);
    assert!(!messages.is_empty());
    assert!(
        messages
            .iter()
            .all(|m| m == "D: fact 'x' is nested more than 128 levels deep"),
        "{messages:?}"
    );
    assert_eq!(of_type(&outcome.frames, "X").len(), 1);
}

#[test]
fn query_strings_never_trap() {
    let bench = Bench::new();
    bench.write(
        "d.grl",
        r#"rule Q { when request.method == "GET" then Respond(200, request.query); Complete(); }"#,
    );
    let outcome = bench.run(
        &scenario(
            r#""d.grl""#,
            r#"rule R { at 10ms then emit Hub -> D: "GET" path "/x?=&&a=1=2&=v&k" as a;
                expect response a within 50ms { body.a == "1=2"; body.k == ""; }; }"#,
        ),
        42,
        ms(100),
    );
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
}
