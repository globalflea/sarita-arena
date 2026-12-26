// Copyright (c) 2026 the Sarita project authors

//! A mock makes a request as written, and reacts to the answer: `Request` in GRL, the answer
//! as the `response` input with the request's tag, requests to mocks and to scenario nodes, an answer no rule wants,
//! and the refusals of bad arguments.

mod common;

use common::bench::Bench;
use common::runs::{ms, of_type, summaries};
use sarita_arena::run::RunOutcome;

/// `Caller` answers `POST /task` with 200 and asks `Service` `POST /api/report` 200 ms later, with two headers, a
/// JSON body and the tag `"report-1"`; its rule `Answered` records the answer. `Service` answers 201 with a header.
const CALLER: &str = r#"
rule Task "Answer a task, then report it" {
    when request.method == "POST" && request.path == "/task"
    then
        Respond(200, { "accepted": true });
        Request("Service", "POST", "/api/report", { "done": request.body.id }, { "x-one": "1", "x-two": "two" }, 200, "report-1");
        Complete();
}
rule Answered "The service answered the report" {
    when response.tag == "report-1"
    then
        Record("REPORT_ANSWERED", { "status": response.status, "body": response.body, "headers": response.headers,
            "source": response.source, "raw": response.rawBody });
        Complete();
}"#;

const SERVICE: &str = r#"
rule Report { when request.method == "POST" && request.path == "/api/report"
    then Record("SEEN", { "headers": request.headers, "body": request.body, "origin": request.origin, "method": request.method });
         RespondWith(201, { "ok": true }, { "x-reply": "yes" }); Complete(); }"#;

/// A scenario with `Panel`, `Caller` (`caller`) and `Service` (`service`), and `body` as its rules.
fn scenario(bench: &Bench, caller: &str, service: &str, body: &str) -> String {
    bench.write("caller.grl", caller);
    bench.write("service.grl", service);
    format!(
        r#"scenario "S" {{
    topology {{ node Panel: "client"; mock Caller: "caller.grl"; mock Service: "service.grl"; }}
    {body}
}}"#
    )
}

const TASK: &str = r#"rule Go { at 0ms then emit Panel -> Caller: "POST" path "/task" payload { "id": 7 } as task;
    expect response task within 10ms { status == 200; }; }"#;

fn run(bench: &Bench, script: &str) -> RunOutcome {
    bench.run(script, 42, ms(2000))
}

fn errors(outcome: &RunOutcome) -> Vec<String> {
    of_type(&outcome.frames, "MOCK_ERROR")
        .iter()
        .map(|f| f.payload.clone())
        .collect()
}

#[test]
fn a_mock_request_reaches_another_mock_as_written_and_the_answer_fires_a_rule_with_the_tag() {
    let bench = Bench::new();
    let outcome = run(&bench, &scenario(&bench, CALLER, SERVICE, TASK));
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    // The request leaves 200 ms after the task arrived (at 1 ms: the default link latency), as a frame named by
    // its method, and reaches Service as written.
    let sent = of_type(&outcome.frames, "POST");
    let mine: Vec<_> = sent.iter().filter(|f| f.source_node == "Caller").collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].timestamp, ms(201));
    assert_eq!(mine[0].payload, r#"{"done":7}"#);
    let seen = of_type(&outcome.frames, "SEEN");
    assert_eq!(
        seen[0].payload,
        r#"{"body":{"done":7},"headers":{"x-one":"1","x-two":"two"},"method":"POST","origin":"Caller"}"#
    );
    let answered = of_type(&outcome.frames, "REPORT_ANSWERED");
    assert_eq!(answered.len(), 1);
    assert_eq!(
        answered[0].payload,
        r#"{"body":{"ok":true},"headers":{"x-reply":"yes"},"raw":"{\"ok\":true}","source":"Service","status":201}"#
    );
    // Coverage counts the rule that fired on the answer.
    assert_eq!(outcome.coverage.mocks["Caller"].rules["Answered"], 1);
    assert_eq!(outcome.coverage.mocks["Caller"].unhandled, 0);
}

#[test]
fn the_tag_tells_answers_apart_and_a_missing_tag_is_null() {
    let bench = Bench::new();
    let caller = r#"
rule Task { when request.method == "POST"
    then Respond(200); Request("Service", "GET", "/a", nil, nil, 0, { "n": 1 }); Request("Service", "GET", "/b"); Complete(); }
rule Tagged { when response.tag.n == 1 then Record("TAGGED", response.body); Complete(); }
rule Untagged { when response.status == 200 && response.tag == nil then Record("UNTAGGED", response.body); Complete(); }"#;
    let service =
        r#"rule Any { when request.method == "GET" then Respond(200, request.path); Complete(); }"#;
    let outcome = run(&bench, &scenario(&bench, caller, service, TASK));
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    assert_eq!(of_type(&outcome.frames, "TAGGED")[0].payload, "/a");
    assert_eq!(of_type(&outcome.frames, "UNTAGGED")[0].payload, "/b");
}

#[test]
fn an_answer_no_rule_wants_is_ignored_without_a_failure_or_an_unhandled_input() {
    let bench = Bench::new();
    let caller = r#"rule Task { when request.method == "POST"
        then Respond(200); Request("Service", "POST", "/api/report", {}); Complete(); }"#;
    let outcome = run(&bench, &scenario(&bench, caller, SERVICE, TASK));
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    let delivered: Vec<_> = of_type(&outcome.frames, "DELIVERED")
        .into_iter()
        .filter(|f| f.source_node == "Caller" && f.payload.contains(r#""type":"RESPONSE""#))
        .collect();
    assert_eq!(delivered.len(), 1, "the report's answer reached Caller");
    assert!(of_type(&outcome.frames, "UNHANDLED_INPUT").is_empty());
    assert_eq!(outcome.coverage.mocks["Caller"].unhandled, 0);
}

#[test]
fn a_mock_request_to_a_scenario_node_is_delivered_as_a_request_and_expectations_match_it() {
    let bench = Bench::new();
    let caller = r#"rule Task { when request.method == "POST"
        then Respond(200); Request("Panel", "PUT", "/panel/lamp", { "lamp": true }, { "x-k": "v" }, 50); Complete(); }"#;
    let body = format!(
        r#"{TASK}
    rule Watch {{ at 0ms then expect delivery Caller -> Panel: PUT "/panel/lamp" where body.lamp == true within 100ms; }}
    rule Got {{ when Event.Type == "PUT" && Event.Source == "Caller" then log "lamp"; }}"#
    );
    let outcome = run(&bench, &scenario(&bench, caller, SERVICE, &body));
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    let delivered = of_type(&outcome.frames, "DELIVERED");
    let to_panel: Vec<_> = delivered
        .iter()
        .filter(|f| f.source_node == "Panel" && f.payload.contains(r#""type":"PUT""#))
        .collect();
    assert_eq!(to_panel.len(), 1);
    assert_eq!(to_panel[0].timestamp, ms(52));
    assert!(to_panel[0].payload.contains(r#""path":"/panel/lamp""#));
    assert_eq!(of_type(&outcome.frames, "LOG").len(), 1);
}

#[test]
fn a_request_to_an_unknown_target_is_a_mock_error_and_nothing_is_sent() {
    let bench = Bench::new();
    let caller = r#"rule Task { when request.method == "POST"
        then Respond(200); Request("Nobody", "POST", "/x", {}); Complete(); }"#;
    let outcome = run(&bench, &scenario(&bench, caller, SERVICE, TASK));
    assert!(!outcome.report.is_success);
    assert_eq!(errors(&outcome), ["Request: unknown target 'Nobody'"]);
    assert!(of_type(&outcome.frames, "PACKET_BLOCKED").is_empty());
}

#[test]
fn bad_arguments_are_refused_with_a_message_and_nothing_is_sent() {
    let cases = [
        (
            r#"Request("Service", "PO ST", "/x", {})"#,
            "Request: the method must be letters only (GET, POST, …), got 'PO ST'",
        ),
        (
            r#"Request("Service", "POST", "x", {})"#,
            "Request: the path must start with '/' and hold no spaces or control characters, got 'x'",
        ),
        (
            r#"Request("Service", "POST", "/a b", {})"#,
            "Request: the path must start with '/' and hold no spaces or control characters, got '/a b'",
        ),
        (
            r#"Request("Service", "POST", "/x", {}, { "bad name": "1" })"#,
            "Request: 'bad name' is not a header name",
        ),
        (
            r#"Request("Service", "POST", "/x", {}, {}, -1)"#,
            "Request: delay must be a non-negative number of milliseconds, at most 10000000000 (about 115 days), got -1",
        ),
        (
            r#"Request("Service", "POST")"#,
            "Caller: Invalid arguments for function 'Request': usage: Request(target, method, path, body?, headers?, delayMs?, tag?)",
        ),
        (
            r#"Request("", "POST", "/x")"#,
            "Caller: Invalid arguments for function 'Request': usage: Request(target, method, path, body?, headers?, delayMs?, tag?)",
        ),
        (
            r#"Request("Service", "POST", "/x", {}, "h")"#,
            "Caller: Invalid arguments for function 'Request': usage: Request(target, method, path, body?, headers?, delayMs?, tag?)",
        ),
        (
            r#"Request("Service", "POST", "/x", {}, {}, 0, nil, 1)"#,
            "Caller: Invalid arguments for function 'Request': usage: Request(target, method, path, body?, headers?, delayMs?, tag?)",
        ),
    ];
    for (call, message) in cases {
        let bench = Bench::new();
        let caller = format!(
            r#"rule Task {{ when request.method == "POST" then Respond(200); {call}; Complete(); }}"#
        );
        let outcome = run(&bench, &scenario(&bench, &caller, SERVICE, TASK));
        assert_eq!(errors(&outcome), [message], "{call}");
        assert!(
            of_type(&outcome.frames, "SEEN").is_empty(),
            "{call}: nothing is sent"
        );
    }
}

#[test]
fn a_method_in_small_letters_is_sent_in_capitals_and_respond_on_an_answer_is_refused() {
    let bench = Bench::new();
    let caller = r#"
rule Task { when request.method == "POST" then Respond(200); Request("Service", "post", "/api/report", {}); Complete(); }
rule Answered { when response.status == 201 then Respond(200); Complete(); }"#;
    let outcome = run(&bench, &scenario(&bench, caller, SERVICE, TASK));
    assert_eq!(of_type(&outcome.frames, "SEEN").len(), 1);
    assert_eq!(
        errors(&outcome),
        ["Respond: the current input (response) expects no reply"]
    );
}

#[test]
fn the_same_seed_gives_the_same_trace_and_send_keeps_its_meaning() {
    let bench = Bench::new();
    let caller = format!(
        "{CALLER}\nrule Tell {{ when event.type == \"PING\" then Send(\"Panel\", \"TOLD\", {{ \"n\": 1 }}); Complete(); }}"
    );
    let script = scenario(
        &bench,
        &caller,
        SERVICE,
        &format!(
            "{TASK}\n    rule Faults {{ at 0ms then chaos reorder from Caller window 50ms for 1s; emit Panel -> Caller: \"PING\"; }}"
        ),
    );
    let one = bench.run(&script, 7, ms(2000));
    let two = bench.run(&script, 7, ms(2000));
    let text = |o: &RunOutcome| sarita_arena::trace::json_lines(&o.frames);
    assert_eq!(
        of_type(&one.frames, "REPORT_ANSWERED").len(),
        1,
        "the request was answered"
    );
    assert_eq!(text(&one), text(&two));
    // `Send` is still an event, not a request: delivered without a path or an exchange number.
    let told: Vec<_> = of_type(&one.frames, "DELIVERED")
        .into_iter()
        .filter(|f| f.payload.contains(r#""type":"TOLD""#))
        .collect();
    assert_eq!(told.len(), 1);
    assert!(!told[0].payload.contains("exchange"));
}

#[test]
fn an_answer_is_an_input_of_its_own_and_is_gone_at_the_next_input() {
    let bench = Bench::new();
    let caller = r#"
rule Task { when request.method == "POST" then Respond(200); Request("Service", "POST", "/api/report", {}); StartTimer("later", 500); Complete(); }
rule Answered { when response.status > 0 then Record("ANSWER", response.status); Complete(); }
rule Later { when timer.name == "later" then Record("LATER", response); Complete(); }"#;
    let outcome = run(&bench, &scenario(&bench, caller, SERVICE, TASK));
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    assert_eq!(of_type(&outcome.frames, "ANSWER").len(), 1);
    // The answer is not kept as a fact: the timer's input sees no `response`.
    assert_eq!(of_type(&outcome.frames, "LATER")[0].payload, "null");
}
