// Copyright (c) 2026 the Sarita project authors

//! A mock's request and its answer under faults: every message fault kind, partitions and
//! crashes apply to both as to any message, and exploration treats the request like other sends (a loss on its
//! link is a choice point, its counterexample replays, and it takes part in tie breaks).

mod common;

use common::bench::Bench;
use common::explore::bounded;
use common::runs::{ms, of_type, summaries};
use sarita_arena::explore::{ExploreOptions, explore, replay};
use sarita_arena::lang::{ImportResolver, analyze};
use sarita_arena::report::MessageChoiceCause;
use sarita_arena::run::RunOutcome;
use sarita_arena::trace::{Frame, json_lines};

/// `Caller` answers `POST /task` and asks `Service` `POST /api/report` 200 ms later (tag `r`); `Answered` records
/// each answer. `Service` records each request and answers 201 after `answer_ms`.
fn script(bench: &Bench, answer_ms: u64, extra: &str) -> String {
    bench.write(
        "caller.grl",
        r#"rule Task { when request.method == "POST" && request.path == "/task"
    then Respond(200); Request("Service", "POST", "/api/report", { "done": 7, "items": [1, 2] }, { "x-one": "1" }, 200, "r"); Complete(); }
rule Answered { when response.tag == "r"
    then Record("ANSWERED", { "status": response.status, "body": response.body }); Complete(); }"#,
    );
    bench.write(
        "service.grl",
        &format!(
            r#"rule Report {{ when request.method == "POST" && request.path == "/api/report"
    then Record("SEEN", request.body); Respond(201, {{ "ok": true, "n": 3 }}, {answer_ms}); Complete(); }}"#
        ),
    );
    format!(
        r#"scenario "S" {{
    topology {{ node Panel: "client"; mock Caller: "caller.grl"; mock Service: "service.grl"; {extra} }}
    rule Go {{ at 0ms then emit Panel -> Caller: "POST" path "/task" payload {{ "id": 7 }}; }}
    rule Faults {{ at 100ms then FAULT }}
}}"#
    )
}

fn with_fault(answer_ms: u64, fault: &str) -> RunOutcome {
    let bench = Bench::new();
    let text = script(&bench, answer_ms, "").replace("FAULT", fault);
    bench.run(&text, 42, ms(2000))
}

fn times(frames: &[Frame], kind: &str) -> Vec<u64> {
    of_type(frames, kind)
        .iter()
        .map(|f| f.timestamp.as_micros() / 1000)
        .collect()
}

fn payloads(frames: &[Frame], kind: &str) -> Vec<String> {
    of_type(frames, kind)
        .iter()
        .map(|f| f.payload.clone())
        .collect()
}

fn blocked(frames: &[Frame]) -> Vec<String> {
    payloads(frames, "PACKET_BLOCKED")
}

#[test]
fn without_faults_the_request_arrives_at_202ms_and_its_answer_at_203ms() {
    let outcome = with_fault(0, "log \"none\";");
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    assert_eq!(times(&outcome.frames, "SEEN"), [202]);
    assert_eq!(times(&outcome.frames, "ANSWERED"), [203]);
}

#[test]
fn duplicate_from_the_mock_delivers_its_request_twice_and_both_answers_reach_it() {
    let outcome = with_fault(0, "chaos duplicate from Caller rate 1.0 for 1s;");
    assert_eq!(times(&outcome.frames, "SEEN"), [202, 202]);
    assert_eq!(times(&outcome.frames, "ANSWERED"), [203, 203]);
    let applied = payloads(&outcome.frames, "FAULT_APPLIED");
    assert_eq!(applied, ["duplicate|Caller->Service|POST|delivered twice"]);
}

#[test]
fn duplicate_from_the_answering_mock_delivers_the_answer_twice() {
    let outcome = with_fault(0, "chaos duplicate from Service rate 1.0 for 1s;");
    assert_eq!(times(&outcome.frames, "SEEN"), [202]);
    assert_eq!(times(&outcome.frames, "ANSWERED"), [203, 203]);
}

#[test]
fn drop_loses_the_request_or_the_answer() {
    let request = with_fault(0, "chaos drop from Caller rate 1.0 for 1s;");
    assert!(of_type(&request.frames, "SEEN").is_empty());
    assert_eq!(
        blocked(&request.frames),
        ["to:Service|POST|dropped by chaos drop"]
    );
    let answer = with_fault(0, "chaos drop to Caller rate 1.0 for 1s;");
    assert_eq!(times(&answer.frames, "SEEN"), [202]);
    assert!(of_type(&answer.frames, "ANSWERED").is_empty());
    assert_eq!(
        blocked(&answer.frames),
        ["to:Caller|RESPONSE|dropped by chaos drop"]
    );
}

#[test]
fn stall_holds_the_request_and_the_answer() {
    let request = with_fault(0, "chaos stall from Caller delay 300ms for 1s;");
    assert_eq!(times(&request.frames, "SEEN"), [502]);
    assert_eq!(times(&request.frames, "ANSWERED"), [503]);
    let answer = with_fault(0, "chaos stall from Service delay 300ms for 1s;");
    assert_eq!(times(&answer.frames, "SEEN"), [202]);
    assert_eq!(times(&answer.frames, "ANSWERED"), [503]);
}

#[test]
fn corrupt_alters_the_request_body_or_the_answer_body() {
    let request = with_fault(0, "chaos corrupt from Caller rate 1.0 for 1s;");
    assert_ne!(
        payloads(&request.frames, "SEEN"),
        [r#"{"done":7,"items":[1,2]}"#]
    );
    assert_eq!(of_type(&request.frames, "SEEN").len(), 1);
    let answer = with_fault(0, "chaos corrupt from Service rate 1.0 for 1s;");
    let answered = payloads(&answer.frames, "ANSWERED");
    assert_eq!(answered.len(), 1);
    assert_ne!(answered[0], r#"{"body":{"n":3,"ok":true},"status":201}"#);
    assert!(answered[0].contains(r#""status":201"#));
}

#[test]
fn status_changes_the_answer_the_mock_sees() {
    let outcome = with_fault(0, "chaos status from Service code 503 for 1s;");
    assert_eq!(
        payloads(&outcome.frames, "ANSWERED"),
        [r#"{"body":{"error":"injected status 503"},"status":503}"#]
    );
}

#[test]
fn a_partition_or_a_crashed_target_blocks_the_request() {
    let partition = with_fault(0, "chaos partition [Caller] from [Service] for 1s;");
    assert!(of_type(&partition.frames, "SEEN").is_empty());
    assert_eq!(
        blocked(&partition.frames),
        ["to:Service|POST|partitioned or lost on link"]
    );
    let crashed = with_fault(0, "chaos crash Service;");
    assert!(of_type(&crashed.frames, "SEEN").is_empty());
    assert_eq!(blocked(&crashed.frames).len(), 1);
}

#[test]
fn an_answer_to_a_mock_that_crashed_meanwhile_is_blocked() {
    // Service answers 100 ms after the request (it leaves at 302 ms); Caller is down from 250 ms, so the answer is
    // blocked as it leaves.
    let outcome = with_fault(100, "after 150ms { chaos crash Caller; }");
    assert_eq!(times(&outcome.frames, "SEEN"), [202]);
    assert!(of_type(&outcome.frames, "ANSWERED").is_empty());
    assert_eq!(
        blocked(&outcome.frames),
        ["to:Caller|RESPONSE|node crashed"]
    );
}

/// The scenario as an exploration input, with the mock files in `bench`.
fn scenario(bench: &Bench, text: &str) -> sarita_arena::lang::Scenario {
    let scenario = ImportResolver::new(vec![])
        .resolve_source(text, "test.arena", &bench.dir)
        .expect("resolve");
    analyze(&scenario).expect("analyze");
    scenario
}

#[test]
fn a_loss_of_the_mock_request_is_a_choice_exploration_finds_and_the_counterexample_replays() {
    let bench = Bench::new();
    let text = script(
        &bench,
        0,
        "link Caller <-> Service [latency: 1ms, loss: 0.01];",
    )
    .replace(
        "FAULT",
        "expect delivery Caller -> Service: POST \"/api/report\" within 500ms;",
    );
    let explored = scenario(&bench, &text);
    let options = ExploreOptions {
        max_duration: ms(2000),
        ..ExploreOptions::default()
    };
    let found = explore(
        &explored,
        "test.arena",
        &options,
        &bounded(1, false, None),
        &mut |_| false,
    )
    .expect("explore");
    let file = found.counterexample().expect("a counterexample");
    let summaries: Vec<String> = file.changed_messages.iter().map(|m| m.summary()).collect();
    assert_eq!(
        summaries,
        [r#"Caller -> Service: "POST" at 00:00:00.201 (link)"#]
    );
    let outcome = replay(file, &explored).expect("replay");
    assert!(!outcome.report.is_success);
    assert!(of_type(&outcome.frames, "SEEN").is_empty());
    let again = replay(file, &explored).expect("replay");
    assert_eq!(json_lines(&outcome.frames), json_lines(&again.frames));
}

#[test]
fn a_mock_request_due_with_other_work_takes_part_in_tie_breaks() {
    let bench = Bench::new();
    // Caller's request and its event NOTE leave at the same instant; Service answers 409 when the note came first.
    let text = script(&bench, 0, "").replace("FAULT", "log \"tie\";");
    bench.write(
        "caller.grl",
        r#"rule Task { when request.method == "POST" && request.path == "/task"
    then Respond(200); Request("Service", "POST", "/api/report", {}, nil, 200, "r"); Send("Service", "NOTE", {}, 200);
         Complete(); }
rule Answered { when response.tag == "r"
    then Record("ANSWERED", { "status": response.status, "body": response.body }); Complete(); }"#,
    );
    bench.write(
        "service.grl",
        r#"rule Late salience 10 { when noted == true && request.method == "POST" then Respond(409); Complete(); }
rule Report { when request.method == "POST" then Respond(201); Complete(); }
rule Note { when event.type == "NOTE" then noted = true; Complete(); }"#,
    );
    let text = text.replace(
        "rule Faults",
        "invariants { always not (Event.Type == \"ANSWERED\" && Event.Data.status == 409); }\n    rule Faults",
    );
    let explored = scenario(&bench, &text);
    let plain = ExploreOptions {
        max_duration: ms(2000),
        ..ExploreOptions::default()
    };
    let without = explore(
        &explored,
        "test.arena",
        &plain,
        &bounded(1, false, None),
        &mut |_| false,
    )
    .expect("explore");
    assert!(
        without.counterexample().is_none(),
        "without ties the order is fixed"
    );
    let options = ExploreOptions {
        explore_ties: true,
        ..plain
    };
    let found = explore(
        &explored,
        "test.arena",
        &options,
        &bounded(1, false, None),
        &mut |_| false,
    )
    .expect("explore");
    let file = found.counterexample().expect("a counterexample");
    assert!(
        file.changed_messages
            .iter()
            .any(|m| m.cause == MessageChoiceCause::Order),
        "{:?}",
        file.changed_messages
            .iter()
            .map(|m| m.summary())
            .collect::<Vec<_>>()
    );
    let outcome = replay(file, &explored).expect("replay");
    assert_eq!(
        payloads(&outcome.frames, "ANSWERED"),
        [r#"{"body":null,"status":409}"#]
    );
}
