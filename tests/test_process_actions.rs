// Copyright (c) 2026 the Sarita project authors

//! `chaos crash|stop|start` in a virtual run: the grammar and its printed form; `stop` records
//! `UUT_STOPPED` and, at the restart time, `UUT_READY` (both delivered to `Arena`, so `expect delivery X -> *`
//! sees them); a message to a stopped node is blocked (`node stopped by the scenario`) and a request is answered
//! 599 at once without a failure; `crash` keeps its earlier meaning exactly (no frames, no answer); `heal all` ends a
//! crash but not a stop; the latest action decides when a node comes back; `start`; reproducible runs; exploration
//! and replay of a scenario that uses the new forms.

mod common;

use common::bench::Bench;
use common::explore::{bounded, options, parse};
use common::runs::{ms, of_type, plan, run, summaries};
use sarita_arena::explore::{ArenaCounterexample, explore, replay};
use sarita_arena::lang::{analyze, parse_scenario, print_scenario};
use sarita_arena::trace::json_lines;

/// Client polls Server every 100 ms; `extra` adds rules.
fn scenario(extra: &str) -> String {
    format!(
        r#"scenario "S" {{
    topology {{ node Client: "client"; node Server: "server"; link Client <-> Server [latency: 10ms]; }}
    rule Poll {{ every 100ms then emit Client -> Server: "POLL"; }}
{extra}
}}"#
    )
}

fn frames_at(frames: &[sarita_arena::trace::Frame], kind: &str) -> Vec<(String, String)> {
    of_type(frames, kind)
        .iter()
        .map(|f| (f.timestamp.clock_string(), f.payload.clone()))
        .collect()
}

#[test]
fn the_new_forms_parse_print_and_name_declared_nodes() {
    let text = scenario(
        "    rule A { at 1s then chaos stop Server restart after 2s; chaos stop Server; chaos start Server; chaos crash Server restart after 1s; }",
    );
    let parsed = parse_scenario(&text, "t.arena").expect("parse");
    let printed = print_scenario(&parsed);
    for form in [
        "chaos stop Server restart after 2s;",
        "chaos stop Server;",
        "chaos start Server;",
        "chaos crash Server restart after 1s;",
    ] {
        assert!(printed.contains(form), "{form} in {printed}");
    }
    assert_eq!(
        parse_scenario(&printed, "t.arena").expect("reparse"),
        parsed
    );
    let unknown = parse_scenario(
        &scenario("    rule A { at 1s then chaos stop Nobody; }"),
        "t.arena",
    )
    .expect("parse");
    let error = analyze(&unknown).expect_err("unknown node").to_string();
    assert!(error.contains("undefinedNode: 'Nobody'"), "{error}");
    let missing = parse_scenario(
        &scenario("    rule A { at 1s then chaos stop; }"),
        "t.arena",
    )
    .expect_err("no target")
    .to_string();
    assert!(missing.contains("stop, start"), "{missing}");
    let restart = parse_scenario(
        &scenario("    rule A { at 1s then chaos stop Server restart 2s; }"),
        "t.arena",
    )
    .expect_err("no after")
    .to_string();
    assert!(restart.contains("'after' after 'restart'"), "{restart}");
}

#[test]
fn stop_records_stopped_and_ready_blocks_traffic_and_lets_it_through_after_the_restart() {
    let (report, frames) = run(
        &scenario(
            r#"    rule Stop { at 250ms then chaos stop Server restart after 300ms;
        expect delivery Server -> *: "UUT_STOPPED" within 1ms;
        expect no delivery Client -> Server within 290ms;
        expect delivery Server -> *: "UUT_READY" within 301ms; }
    rule Back { at 550ms then expect delivery Client -> Server: "POLL" within 70ms; }"#,
        ),
        ms(800),
    );
    assert!(report.failures.is_empty(), "{:?}", summaries(&report));
    let stopped = r#"{"action":"stop","took":"00:00:00.000","tookMs":0}"#;
    let ready = r#"{"took":"00:00:00.000","tookMs":0}"#;
    assert_eq!(
        frames_at(&frames, "UUT_STOPPED"),
        [("00:00:00.250".to_owned(), stopped.to_owned())]
    );
    assert_eq!(
        frames_at(&frames, "UUT_READY"),
        [("00:00:00.550".to_owned(), ready.to_owned())]
    );
    let blocked = frames_at(&frames, "PACKET_BLOCKED");
    assert_eq!(
        blocked.len(),
        3,
        "polls at 300, 400 and 500 ms: {blocked:?}"
    );
    assert!(
        blocked
            .iter()
            .all(|(_, p)| p == "to:Server|POLL|node stopped by the scenario")
    );
    let arena: Vec<_> = of_type(&frames, "DELIVERED")
        .into_iter()
        .filter(|f| f.source_node == "Arena")
        .map(|f| f.payload.clone())
        .collect();
    assert_eq!(arena.len(), 2);
    assert!(
        arena[0].contains(r#""from":"Server","payload":{"action":"stop""#),
        "{arena:?}"
    );
}

#[test]
fn a_request_to_a_stopped_node_is_answered_599_without_a_failure_and_a_crashed_one_is_not() {
    let rules = |word: &str| {
        scenario(&format!(
            r#"    rule Stop {{ at 50ms then chaos {word} Server restart after 500ms; }}
    rule Ask {{ at 100ms then emit Client -> Server: "GET" path "/state" as ask;
        expect response ask within 100ms {{ status == 599; body.error == "node stopped by the scenario"; }}; }}"#
        ))
    };
    let (report, frames) = run(&rules("stop"), ms(400));
    assert!(report.failures.is_empty(), "{:?}", summaries(&report));
    let answers = frames_at(&frames, "DELIVERED");
    let answer = answers
        .iter()
        .find(|(_, p)| p.contains("RESPONSE"))
        .expect("an answer");
    assert_eq!(answer.0, "00:00:00.100", "answered at once");
    assert!(answer.1.contains(r#""stopped":true"#), "{answer:?}");
    // A crash keeps its earlier meaning: blocked as "node crashed", and no answer comes.
    let (report, frames) = run(&rules("crash"), ms(400));
    assert_eq!(report.failures.len(), 1, "{:?}", summaries(&report));
    assert!(of_type(&frames, "UUT_STOPPED").is_empty() && of_type(&frames, "UUT_READY").is_empty());
    assert!(
        frames_at(&frames, "PACKET_BLOCKED")
            .iter()
            .any(|(_, p)| p == "to:Server|GET|node crashed")
    );
}

#[test]
fn heal_all_ends_a_crash_but_not_a_stop() {
    let heal = |word: &str| {
        let (_, frames) = run(
            &scenario(&format!(
                "    rule Down {{ at 50ms then chaos {word} Server; }}\n    rule Heal {{ at 150ms then chaos heal all; }}"
            )),
            ms(500),
        );
        of_type(&frames, "DELIVERED")
            .iter()
            .filter(|f| f.source_node == "Server")
            .count()
    };
    assert_eq!(heal("stop"), 0, "a stopped node stays down");
    assert_eq!(
        heal("crash"),
        3,
        "polls at 200, 300 and 400 ms arrive after heal all"
    );
}

#[test]
fn the_latest_action_decides_when_a_node_comes_back_and_start_brings_it_back_now() {
    let (report, frames) = run(
        &scenario(
            r#"    rule First { at 50ms then chaos stop Server restart after 100ms; }
    rule Again { at 100ms then chaos stop Server restart after 400ms; }
    rule Early { at 300ms then chaos start Server; }
    rule Twice { at 350ms then chaos start Server; }"#,
        ),
        ms(800),
    );
    assert!(report.failures.is_empty(), "{:?}", summaries(&report));
    assert_eq!(frames_at(&frames, "UUT_STOPPED").len(), 1);
    let ready: Vec<String> = frames_at(&frames, "UUT_READY")
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert_eq!(
        ready,
        ["00:00:00.300"],
        "not at 150 ms (replaced), not at 500 ms (started at 300 ms)"
    );
    let notes: Vec<String> = frames_at(&frames, "LOG")
        .into_iter()
        .map(|(t, p)| format!("{t} {p}"))
        .collect();
    assert_eq!(
        notes,
        [
            "00:00:00.100 Server is already down",
            "00:00:00.350 Server is already running"
        ]
    );
    let polls: Vec<String> = of_type(&frames, "DELIVERED")
        .iter()
        .filter(|f| f.source_node == "Server")
        .map(|f| f.timestamp.clock_string())
        .collect();
    assert_eq!(
        polls.first().map(String::as_str),
        Some("00:00:00.310"),
        "{polls:?}"
    );
}

#[test]
fn a_mocks_request_to_a_stopped_mock_is_answered_599_and_a_stopped_mocks_timers_do_not_fire() {
    let bench = Bench::new();
    bench.write(
        "asker.grl",
        r#"rule Ask { when start == true then Request("Peer", "GET", "/x", nil, nil, 100, "t"); Complete(); }
rule Got { when response.status == 599 then Record("GOT", response.body.error); Complete(); }"#,
    );
    bench.write(
        "peer.grl",
        r#"rule Begin { when start == true then StartTimer("t", 50); Complete(); }
rule Fire { when timer.name == "t" then Record("TICK", "x"); Complete(); }"#,
    );
    let outcome = bench.run(
        r#"scenario "S" {
    topology { mock Asker: "asker.grl"; mock Peer: "peer.grl"; }
    rule Stop { at 10ms then chaos stop Peer restart after 200ms; }
}"#,
        42,
        ms(300),
    );
    assert!(
        outcome.report.failures.is_empty(),
        "{:?}",
        summaries(&outcome.report)
    );
    let got = frames_at(&outcome.frames, "GOT");
    assert_eq!(
        got,
        [(
            "00:00:00.100".to_owned(),
            "node stopped by the scenario".to_owned()
        )]
    );
    assert!(
        of_type(&outcome.frames, "TICK").is_empty(),
        "the timer due at 50 ms was dropped"
    );
    assert!(of_type(&outcome.frames, "LIVE_ERROR").is_empty());
}

#[test]
fn virtual_runs_with_the_new_forms_are_reproducible() {
    let text = scenario(
        "    rule Stop { at 250ms then chaos stop Server restart after 300ms; chaos stop Client; }\n    rule Go { at 700ms then chaos start Client; }",
    );
    let compiled = plan(&text);
    let first = common::runs::run_plan(&compiled, ms(1000));
    let second = common::runs::run_plan(&compiled, ms(1000));
    assert_eq!(json_lines(&first.frames), json_lines(&second.frames));
}

#[test]
fn a_scenario_with_the_new_forms_explores_and_its_counterexample_replays() {
    let source = r#"scenario "Restart" {
    topology { node A: "client"; node B: "server"; link A <-> B [latency: 5ms, loss: 0.01]; }
    rule Stop { at 100ms then chaos stop B restart after 200ms; }
    rule Ask { at 400ms then emit A -> B: "REQ"; expect delivery A -> B: "REQ" within 1s else fail "B gets the request"; }
}"#;
    let scenario = parse(source);
    let found = explore(
        &scenario,
        "restart.arena",
        &options(3),
        &bounded(1, false, None),
        &mut |_| false,
    )
    .expect("explore");
    let file = found
        .counterexample()
        .expect("one loss is a counterexample");
    let decoded = ArenaCounterexample::decoded(&file.encoded()).expect("decode");
    let outcome = replay(&decoded, &scenario).expect("replay");
    assert_eq!(outcome.report.failures.len(), 1);
    let trace = json_lines(&outcome.frames);
    assert!(
        trace.contains("UUT_STOPPED") && trace.contains("UUT_READY"),
        "{trace}"
    );
}
