// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `ExpectationTests`, with Swift's echo mock `D` (a GRL file): it answers requests with 200 and
//! the request body, and echoes other messages back as `ECHO`.

mod common;

use std::collections::BTreeMap;

use common::bench::Bench;
use common::runs::{ms, of_type, options, plan, summaries};
use sarita_arena::VirtualTime;
use sarita_arena::report::{FailureKind, Report};
use sarita_arena::run::{Effect, Input, NodeBehaviour, NodeContext, Runner};
use sarita_arena::trace::Frame;
use sarita_sim::Xoshiro256StarStar;

/// Hub talks to the echo mock `D` over a 5 ms link.
fn run(body: &str) -> (Report, Vec<Frame>) {
    let bench = Bench::new();
    bench.write(
        "d.grl",
        r#"rule Answer { when request.method != nil then Respond(200, request.body, 0); Complete(); }
rule Echo { when event.type != nil && event.type != "RESPONSE" then Send(event.source, "ECHO", event.data); Complete(); }"#,
    );
    let source = format!(
        "scenario \"S\" {{\n    topology {{ node Hub: \"uut\"; mock D: \"d.grl\"; link Hub <-> D [latency: 5ms]; }}\n{body}\n}}"
    );
    let outcome = bench.run(&source, 42, ms(2000));
    (outcome.report, outcome.frames)
}

#[test]
fn delivery_counts_times_at_least_and_at_most_and_a_failure_points_at_the_expect_line() {
    let (report, _) = run("rule Go { at 10ms then
            emit Hub -> D: \"PING\"; emit Hub -> D: \"PING\";
            expect delivery Hub -> D: \"PING\" times 2 within 100ms;
            expect delivery D -> Hub: \"ECHO\" atLeast 2 within 100ms;
            expect delivery Hub -> D: \"PING\" atMost 1 within 100ms;
        }");
    assert_eq!(report.failures.len(), 1, "{:?}", summaries(&report));
    let failure = &report.failures[0];
    assert_eq!(failure.kind, FailureKind::Expectation);
    assert_eq!(failure.location.as_ref().map(|l| l.line), Some(7));
    assert!(failure.message.contains("at most 1"));
    assert_eq!(
        failure.frames.len(),
        3,
        "two matched deliveries and the failure frame"
    );
}

#[test]
fn then_orders_steps_where_filters_and_expect_no_fails_on_a_match() {
    let (report, _) = run(
        "rule Go { at 10ms then
            emit Hub -> D: \"A\" payload { \"n\": 1 };
            emit Hub -> D: \"B\" payload { \"n\": 2 };
            expect delivery D -> Hub: \"ECHO\" where body.n == 1 then D -> Hub: \"ECHO\" where body.n == 2 within 1s;
            expect delivery D -> Hub: \"ECHO\" where body.n == 2 then D -> Hub: \"ECHO\" where body.n == 1 within 1s;
            expect no delivery * -> Hub: \"ECHO\" where body.n == 2;
            expect no delivery Hub -> D: \"C\";
        }",
    );
    let messages: Vec<&str> = report.failures.iter().map(|f| f.message.as_str()).collect();
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("only 1 of 2 steps")));
    assert!(
        messages
            .iter()
            .any(|m| m.contains("expect no delivery") && m.contains("it happened"))
    );
}

#[test]
fn response_checks_see_status_body_and_elapsed_and_the_short_form_works_too() {
    let (report, _) = run(
        "rule Go { at 10ms then
            emit Hub -> D: \"POST\" path \"/orders\" payload { \"id\": \"X1\", \"items\": [1, 2] } as order;
            expect response order within 1s { status == 200; body.id is string; body contains { \"items\": [2] }; elapsed == 10ms; };
            expect response order.body.id matches \"^X[0-9]+$\";
            expect response order { status == 201; } else fail \"created\";
        }",
    );
    assert_eq!(report.failures.len(), 1, "{:?}", summaries(&report));
    let failure = &report.failures[0];
    assert_eq!(failure.message, "created: 1 check(s) failed");
    assert_eq!(failure.expected.as_deref(), Some("(status == 201)"));
    assert!(
        failure
            .actual
            .as_deref()
            .is_some_and(|a| a.contains("status = 200"))
    );
    assert_eq!(failure.time, ms(20));
}

#[test]
fn require_stops_the_run_at_its_failure_and_invariants_are_still_checked() {
    let (report, frames) = run("rule Go { at 10ms then
            emit Hub -> D: \"GET\" path \"/x\" as probe;
            require response probe.status == 404;
        }
        rule Later { at 500ms then log \"too late\"; }
        invariants { always not (Event.Type == \"EXPECTATION_FAILED\"); }");
    assert!(!report.is_success);
    assert!(
        report
            .failures
            .iter()
            .any(|f| f.kind == FailureKind::Require)
    );
    assert!(
        report
            .failures
            .iter()
            .any(|f| f.kind == FailureKind::Invariant)
    );
    assert!(!report.interrupted);
    assert!(of_type(&frames, "LOG").is_empty());
}

#[test]
fn expect_that_is_immediate_and_a_watcher_still_open_at_the_end_of_the_run_fails() {
    let (report, frames) = run("rule Go { at 10ms then
            share { \"count\": 3 } to [Coordinator];
            expect that Shared.Coordinator.count == 3;
            expect that Shared.Coordinator.count > 5;
            expect delivery Hub -> D: \"NEVER\";
        }");
    let messages: Vec<&str> = report.failures.iter().map(|f| f.message.as_str()).collect();
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(messages.iter().any(|m| m.contains("count > 5")));
    assert!(
        messages
            .iter()
            .any(|m| m.contains("still open when the run ended"))
    );
    assert_eq!(of_type(&frames, "EXPECTATION_MET").len(), 1);
}

#[test]
fn a_behaviour_answering_twice_or_sending_to_an_unknown_node_is_a_located_runtime_failure() {
    struct Bad;
    impl NodeBehaviour for Bad {
        fn on_message(&mut self, _input: Input<'_>, _at: &NodeContext<'_>) -> Vec<Effect> {
            let respond = Effect::Respond {
                status: 200,
                headers: BTreeMap::new(),
                body: Default::default(),
                delay: VirtualTime::ZERO,
            };
            let send = Effect::Send {
                target: "Ghost".into(),
                event_type: "X".into(),
                payload: Default::default(),
                delay: VirtualTime::ZERO,
            };
            vec![respond.clone(), respond, send]
        }
    }
    let compiled = plan(
        r#"scenario "S" { topology { node Hub: "h"; node D: "d"; } rule Go { at 0ms then emit Hub -> D: "GET" path "/x"; emit Hub -> D: "PING"; } }"#,
    );
    let outcome = Runner::new(&compiled, options(ms(100)))
        .with_behaviour("D", Bad)
        .run(&mut Xoshiro256StarStar::new(42))
        .expect("run");
    let messages: Vec<&str> = outcome
        .report
        .failures
        .iter()
        .map(|f| f.message.as_str())
        .collect();
    assert_eq!(
        messages,
        [
            "Respond: request #1 answered more than once",
            "Send: unknown target 'Ghost'",
            "Respond: the current input expects no reply",
            "Respond: the current input expects no reply",
            "Send: unknown target 'Ghost'",
        ]
    );
    assert!(
        outcome
            .report
            .failures
            .iter()
            .all(|f| f.kind == FailureKind::Runtime && f.rule.as_deref() == Some("node D"))
    );
    assert_eq!(of_type(&outcome.frames, "NODE_ERROR").len(), 5);
    assert_eq!(of_type(&outcome.frames, "RESPONSE").len(), 1);
}
