// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `MockRuntimeTests`: the mock runtime in virtual time.

mod common;

use common::bench::Bench;
use common::runs::{ms, of_type, summaries};
use sarita_arena::report::FailureKind;
use sarita_arena::run::RunOutcome;

/// One mock `D` behind node `Hub`; `rules` is the GRL, `body` the scenario rules, `decl` the mock's properties.
fn single(bench: &Bench, rules: &str, body: &str, decl: &str) -> String {
    bench.write("d.grl", rules);
    format!(
        "scenario \"S\" {{\n    topology {{\n        node Hub: \"uut\";\n        mock D: \"d.grl\"{decl};\n        link Hub <-> D [latency: 1ms];\n    }}\n    {body}\n}}"
    )
}

fn run(bench: &Bench, script: &str) -> RunOutcome {
    bench.run(script, 42, ms(2000))
}

#[test]
fn a_request_is_answered_with_respond_and_the_response_reaches_the_requester() {
    let bench = Bench::new();
    let script = single(
        &bench,
        r#"rule Ok { when request.method == "GET" && MatchPath(request.path, "/items/{id}") then
            Respond(200, { "id": PathParam(request.path, "/items/{id}", "id"), "q": request.query.x }); Complete(); }"#,
        r#"rule Ask { at 10ms then emit Hub -> D: "GET" path "/items/7?x=1"; }
        rule Got { when Event.Type == "RESPONSE" && Event.Data.status == 200 && Event.Data.body.id == "7" then log "ok"; }"#,
        "",
    );
    let outcome = run(&bench, &script);
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    let response = of_type(&outcome.frames, "RESPONSE")[0];
    assert_eq!(response.source_node, "D");
    assert_eq!(response.timestamp, ms(11));
    assert!(response.payload.contains(r#""q":"1""#));
    assert!(
        of_type(&outcome.frames, "LOG")
            .iter()
            .any(|f| f.timestamp == ms(12))
    );
}

#[test]
fn an_unanswered_request_gets_the_unhandled_status_and_an_unhandled_event_is_recorded() {
    let bench = Bench::new();
    let script = single(
        &bench,
        r#"rule Never { when request.method == "DELETE" then Respond(204); Complete(); }"#,
        r#"rule Ask { at 10ms then emit Hub -> D: "POST" path "/x"; emit Hub -> D: "PING"; }"#,
        " [unhandledStatus: 503]",
    );
    let outcome = run(&bench, &script);
    assert_eq!(of_type(&outcome.frames, "UNHANDLED_INPUT").len(), 2);
    let response = of_type(&outcome.frames, "RESPONSE")[0];
    assert!(response.payload.contains(r#""status":503"#));
    assert!(response.payload.contains(r#""error":"unhandled""#));
}

#[test]
fn state_changes_rule_firings_and_facts_persist_between_inputs() {
    let bench = Bench::new();
    bench.write("d.json", r#"{ "count": 0 }"#);
    let script = single(
        &bench,
        r#"rule Bump { when event.type == "BUMP" then count = count + 1; state = "Busy"; Record("COUNT", count); Complete(); }"#,
        r#"rule Go { at 10ms then emit Hub -> D: "BUMP"; emit Hub -> D: "BUMP"; }"#,
        r#" [initialState: "Idle", facts: "d.json"]"#,
    );
    let outcome = run(&bench, &script);
    assert!(outcome.report.is_success);
    let counts: Vec<&str> = of_type(&outcome.frames, "COUNT")
        .iter()
        .map(|f| f.payload.as_str())
        .collect();
    assert_eq!(counts, ["1", "2"]);
    let changes: Vec<&str> = of_type(&outcome.frames, "STATE_CHANGE")
        .iter()
        .map(|f| f.payload.as_str())
        .collect();
    assert_eq!(changes, [r#"{"from":"Idle","to":"Busy"}"#]);
    assert_eq!(of_type(&outcome.frames, "RULE_FIRED").len(), 2);
}

#[test]
fn timers_fire_in_virtual_time_and_a_restart_replaces_and_a_cancel_removes() {
    let bench = Bench::new();
    let script = single(
        &bench,
        r#"rule Begin { when start == true then StartTimer("a", 100); StartTimer("a", 300); StartTimer("b", 50); CancelTimer("b"); Complete(); }
        rule Fired { when timer.name != nil then Record("FIRED", timer.name); Complete(); }"#,
        "",
        "",
    );
    let outcome = run(&bench, &script);
    let fired = of_type(&outcome.frames, "FIRED");
    assert_eq!(
        fired.iter().map(|f| f.payload.as_str()).collect::<Vec<_>>(),
        ["a"]
    );
    assert_eq!(fired[0].timestamp, ms(300));
}

#[test]
fn now_is_virtual_time_and_to_json_is_canonical() {
    let bench = Bench::new();
    let script = single(
        &bench,
        r#"rule Begin { when start == true then StartTimer("t", 1500); Complete(); }
        rule Tick { when timer.name == "t" then
            Record("NOW", Now()); Record("PAST", IsPast(Now())); Record("JSON", ToJSON({ "b": 1, "a": [true, "x"] })); Complete(); }"#,
        "",
        "",
    );
    let outcome = run(&bench, &script);
    let payload = |t: &str| of_type(&outcome.frames, t)[0].payload.clone();
    assert_eq!(payload("NOW"), "1970-01-01T00:00:01.500Z");
    assert_eq!(payload("PAST"), "false");
    assert_eq!(payload("JSON"), r#"{"a":[true,"x"],"b":1}"#);
}

#[test]
fn each_mock_draws_from_its_own_stream_so_adding_a_mock_does_not_change_the_others() {
    let bench = Bench::new();
    bench.write(
        "d.grl",
        r#"rule Begin { when start == true then StartTimer("t", Uniform(100, 900)); Complete(); }
        rule Done { when timer.name == "t" then Record("DONE", self.id); Complete(); }"#,
    );
    let done_time = |count: usize| {
        let outcome = run(
            &bench,
            &format!(
                r#"scenario "S" {{ topology {{ node Hub: "x"; mock D[1..{count}]: "d.grl"; }} }}"#
            ),
        );
        assert!(
            outcome.report.failures.is_empty(),
            "{:?}",
            summaries(&outcome.report)
        );
        outcome
            .frames
            .iter()
            .find(|f| f.event_type == "DONE" && f.source_node == "D1")
            .map(|f| f.timestamp)
            .expect("D1 is done")
    };
    let with_two = done_time(2);
    assert_eq!(done_time(5), with_two);
    assert!(with_two >= ms(100) && with_two <= ms(900));
}

#[test]
fn a_second_respond_a_send_to_an_unknown_node_and_a_runaway_rule_fail_at_the_mock_declaration() {
    let bench = Bench::new();
    bench.write("d.json", r#"{ "n": 0 }"#);
    // Runaway's condition reads n and its action changes n, so the engine fires it again and again.
    let script = single(
        &bench,
        r#"rule Twice { when request.method == "GET" then Respond(200); Respond(201); Send("Nobody", "X"); Complete(); }
        rule Runaway { when event.type == "LOOP" && n >= 0 then n = n + 1; }"#,
        r#"rule Go { at 10ms then emit Hub -> D: "GET" path "/"; emit Hub -> D: "LOOP"; }"#,
        r#" [facts: "d.json"]"#,
    );
    let outcome = run(&bench, &script);
    let report = &outcome.report;
    assert!(!report.is_success);
    let messages: Vec<&str> = report.failures.iter().map(|f| f.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "Respond: request #1 answered more than once",
            "Send: unknown target 'Nobody'",
            "D: rules did not finish within 5000 cycles (end each rule with Complete())",
        ]
    );
    assert!(
        report
            .failures
            .iter()
            .all(|f| f.kind == FailureKind::Runtime
                && f.location.as_ref().map(|l| l.line) == Some(4)
                && f.rule.as_deref() == Some("mock D"))
    );
    assert_eq!(of_type(&outcome.frames, "RESPONSE").len(), 1);
    assert_eq!(of_type(&outcome.frames, "MOCK_ERROR").len(), 3);
}

#[test]
fn a_mock_whose_rules_cannot_be_loaded_is_a_failure_at_its_declaration_and_the_run_continues() {
    let bench = Bench::new();
    let outcome = run(
        &bench,
        "scenario \"S\" {\n    topology { node Hub: \"x\"; mock Gone: \"missing.grl\"; }\n    rule R { at 10ms then log \"still running\"; }\n}",
    );
    let failure = &outcome.report.failures[0];
    assert_eq!(failure.location.as_ref().map(|l| l.line), Some(2));
    assert!(
        failure.message.contains("missing.grl"),
        "{}",
        failure.message
    );
    assert_eq!(failure.rule.as_deref(), Some("mock Gone"));
    assert_eq!(
        of_type(&outcome.frames, "MOCK_ERROR")[0].source_node,
        "Gone"
    );
    assert_eq!(of_type(&outcome.frames, "LOG").len(), 1);
}
