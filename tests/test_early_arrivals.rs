// Copyright (c) 2026 the Sarita project authors

//! What arrives from outside before a run's time 0 (a live run's real nodes, between "ready" and the start): it is
//! delivered at time 0 in arrival order, after everything the scenario does at time 0 (rules at 0 ms, the `Init`
//! agenda, the expectations and faults they set up), as if it had arrived just after the start.
//! The time source here hands its whole inbox to the first drain, as a live clock does with traffic from before the
//! start: no timing is involved.

mod common;

use std::collections::BTreeMap;

use common::bench::Bench;
use common::runs::{ms, of_type, options, plan, summaries};
use sarita_arena::VirtualTime;
use sarita_arena::plan::Plan;
use sarita_arena::run::{Inbound, Message, Request, RunOutcome, Runner, TimeSource};
use sarita_arena::value::Value;
use sarita_sim::Xoshiro256StarStar;

/// Virtual time whose inbox already holds `early` when the run starts.
struct Early {
    now: VirtualTime,
    early: Vec<Inbound>,
}

impl TimeSource for Early {
    fn now(&self) -> VirtualTime {
        self.now
    }
    fn advance_to(&mut self, target: VirtualTime) -> VirtualTime {
        self.now = target;
        self.now
    }
    fn drain_inbox(&mut self) -> Vec<Inbound> {
        std::mem::take(&mut self.early)
    }
    fn needs_ticks(&self) -> bool {
        true
    }
}

fn message(source: &str, target: &str, event_type: &str, n: i64) -> Inbound {
    Inbound::Message(Message {
        source: source.into(),
        target: target.into(),
        event_type: event_type.into(),
        payload: Value::Object([("n".to_owned(), Value::Integer(n))].into()),
        request: None,
        source_time: None,
        exchange: None,
        notes: Vec::new(),
        origin: None,
        bytes: None,
        frame: None,
    })
}

fn request(source: &str, target: &str, path: &str, exchange: u64) -> Inbound {
    Inbound::Message(Message {
        source: source.into(),
        target: target.into(),
        event_type: "POST".into(),
        payload: Value::Null,
        request: Some(Request {
            method: "POST".into(),
            path: path.into(),
            headers: BTreeMap::new(),
            body: Value::Null,
            origin: source.into(),
            exchange,
            tls: sarita_arena::value::Value::Null,
        }),
        source_time: None,
        exchange: None,
        notes: Vec::new(),
        origin: None,
        bytes: None,
        frame: None,
    })
}

fn run_early(plan: &Plan, early: Vec<Inbound>, seed: u64) -> RunOutcome {
    Runner::new(plan, options(ms(1000)))
        .with_time_source(Early {
            now: VirtualTime::ZERO,
            early,
        })
        .run(&mut Xoshiro256StarStar::new(seed))
        .expect("run")
}

fn hellos() -> Vec<Inbound> {
    (1..=3).map(|n| message("Uut", "Hub", "HELLO", n)).collect()
}

#[test]
fn messages_from_before_the_start_meet_the_expectations_a_rule_at_0ms_sets_up() {
    let compiled = plan(
        r#"scenario "S" { topology { node Hub: "hub"; node Uut: "uut"; }
            rule Arm { at 0ms then expect delivery Uut -> Hub: "HELLO" times 3 within 500ms; } }"#,
    );
    let outcome = run_early(&compiled, hellos(), 42);
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    let delivered = of_type(&outcome.frames, "DELIVERED");
    assert_eq!(delivered.len(), 3);
    assert!(delivered.iter().all(|f| f.timestamp == VirtualTime::ZERO));
    // In arrival order.
    let order: Vec<&str> = delivered.iter().map(|f| f.payload.as_str()).collect();
    for (i, payload) in order.iter().enumerate() {
        assert!(payload.contains(&format!("\"n\":{}", i + 1)), "{order:?}");
    }
}

#[test]
fn the_init_agenda_and_condition_rules_also_come_first() {
    let compiled = plan(
        r#"scenario "S" { topology { node Hub: "hub"; node Uut: "uut"; }
            rule Arm agenda "Init" { when Arena.Time >= 0 then
                expect delivery Uut -> Hub: "HELLO" times 3 within 500ms; } }"#,
    );
    let outcome = run_early(&compiled, hellos(), 42);
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
}

#[test]
fn a_chaos_fault_set_at_0ms_applies_to_messages_from_before_the_start() {
    let compiled = plan(
        r#"scenario "S" { topology { node Hub: "hub"; node Uut: "uut"; }
            rule Cut { at 0ms then chaos drop to Hub rate 1 for 100ms; expect no delivery Uut -> Hub: "HELLO"; } }"#,
    );
    let outcome = run_early(&compiled, hellos(), 42);
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    assert!(of_type(&outcome.frames, "DELIVERED").is_empty());
    assert_eq!(of_type(&outcome.frames, "PACKET_BLOCKED").len(), 3);
}

#[test]
fn an_early_request_to_a_mock_is_answered_once_after_the_rules() {
    let bench = Bench::new();
    bench.write(
        "shop.grl",
        r#"rule Hello { when request.method == "POST" then Respond(200, { "hello": true }); Complete(); }"#,
    );
    let compiled = bench.plan(
        r#"scenario "S" { topology { node Uut: "uut"; mock Shop: "shop.grl"; }
            rule Arm { at 0ms then expect delivery Uut -> Shop: POST "/hello" times 1 within 500ms;
                expect delivery Shop -> Uut: "RESPONSE" where body.status == 200 times 1 within 500ms; } }"#,
    );
    let outcome = run_early(&compiled, vec![request("Uut", "Shop", "/hello", 1)], 42);
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    let answers: Vec<_> = of_type(&outcome.frames, "DELIVERED")
        .into_iter()
        .filter(|f| f.source_node == "Uut")
        .collect();
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert!(answers[0].payload.contains("\"hello\":true"));
}

#[test]
fn early_logs_and_errors_are_recorded_at_time_0_after_the_first_rules() {
    let compiled = plan(
        r#"scenario "S" { topology { node Hub: "hub"; node Uut: "uut"; } rule First { at 0ms then log "first"; } }"#,
    );
    let early = vec![
        Inbound::Log {
            source: "Uut".into(),
            line: "starting".into(),
        },
        Inbound::Error {
            source: "Uut".into(),
            message: "socket closed".into(),
        },
    ];
    let outcome = run_early(&compiled, early, 42);
    let seen: Vec<(&str, VirtualTime)> = outcome
        .frames
        .iter()
        .filter(|f| ["LOG", "UUT_LOG", "LIVE_ERROR"].contains(&f.event_type.as_str()))
        .map(|f| (f.event_type.as_str(), f.timestamp))
        .collect();
    let zero = VirtualTime::ZERO;
    assert_eq!(
        seen,
        [("LOG", zero), ("UUT_LOG", zero), ("LIVE_ERROR", zero)]
    );
}

#[test]
fn a_seed_gives_the_same_run_for_the_same_arrivals() {
    let compiled = plan(
        r#"scenario "S" { topology { node Hub: "hub"; node Uut: "uut"; link Uut <-> Hub [loss: 0.5]; }
            rule Arm { at 0ms then emit Hub -> Uut: "PING"; } }"#,
    );
    let first = run_early(&compiled, hellos(), 7);
    let again = run_early(&compiled, hellos(), 7);
    assert_eq!(first.frames, again.frames);
    assert_eq!(first.report.message_choices, again.report.message_choices);
}
