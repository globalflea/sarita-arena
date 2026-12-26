// Copyright (c) 2026 the Sarita project authors

//! What arrives from outside at the very end of a run: the run's last look at its inbox is at the
//! end time and takes everything still there, also what did not fit into one drain or arrived while the last instant
//! was being settled; it is recorded and delivered at the end time. The time source here hands out its inbox in
//! batches, one per drain, starting when the end time is reached: no timing is involved.

mod common;

use common::runs::{ms, of_type, options, plan, summaries};
use sarita_arena::VirtualTime;
use sarita_arena::plan::Plan;
use sarita_arena::run::{Inbound, Message, RunOutcome, Runner, TimeSource, Xoshiro256StarStar};
use sarita_arena::value::Value;

/// Virtual time whose inbox, once `end` is reached, gives one of `batches` per drain.
struct AtTheEnd {
    now: VirtualTime,
    end: VirtualTime,
    batches: Vec<Vec<Inbound>>,
}

impl TimeSource for AtTheEnd {
    fn now(&self) -> VirtualTime {
        self.now
    }
    fn advance_to(&mut self, target: VirtualTime) -> VirtualTime {
        self.now = target;
        self.now
    }
    fn drain_inbox(&mut self) -> Vec<Inbound> {
        if self.now < self.end || self.batches.is_empty() {
            return Vec::new();
        }
        self.batches.remove(0)
    }
    fn needs_ticks(&self) -> bool {
        true
    }
}

fn hello(n: i64) -> Inbound {
    Inbound::Message(Message {
        source: "Uut".into(),
        target: "Hub".into(),
        event_type: "HELLO".into(),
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

fn log(line: &str) -> Inbound {
    Inbound::Log {
        source: "Uut".into(),
        line: line.into(),
    }
}

fn run(plan: &Plan, batches: Vec<Vec<Inbound>>) -> RunOutcome {
    let end = ms(1000);
    Runner::new(plan, options(end))
        .with_time_source(AtTheEnd {
            now: VirtualTime::ZERO,
            end,
            batches,
        })
        .run(&mut Xoshiro256StarStar::new(42))
        .expect("run")
}

#[test]
fn everything_in_the_inbox_at_the_end_is_recorded_at_the_end_time() {
    let compiled = plan(r#"scenario "S" { topology { node Hub: "hub"; node Uut: "uut"; } }"#);
    let outcome = run(
        &compiled,
        vec![vec![log("first")], vec![log("second")], vec![log("third")]],
    );
    let logs = of_type(&outcome.frames, "UUT_LOG");
    let lines: Vec<&str> = logs.iter().map(|f| f.payload.as_str()).collect();
    assert_eq!(lines, ["first", "second", "third"]);
    assert!(logs.iter().all(|f| f.timestamp == ms(1000)), "{logs:?}");
    assert_eq!(outcome.report.end_time, ms(1000));
}

#[test]
fn a_message_still_in_the_inbox_at_the_end_meets_an_open_expectation() {
    let compiled = plan(
        r#"scenario "S" { topology { node Hub: "hub"; node Uut: "uut"; }
            rule Arm { at 0ms then expect delivery Uut -> Hub: "HELLO" times 2 within 5s; } }"#,
    );
    // The first drain at the end takes one; the second only the final look.
    let outcome = run(&compiled, vec![vec![hello(1)], vec![hello(2)]]);
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    let delivered = of_type(&outcome.frames, "DELIVERED");
    assert_eq!(delivered.len(), 2);
    assert!(delivered.iter().all(|f| f.timestamp == ms(1000)));
}

#[test]
fn a_virtual_run_is_unchanged() {
    let compiled = plan(
        r#"scenario "S" { topology { node Hub: "hub"; node Uut: "uut"; link Hub <-> Uut [latency: 10ms]; }
            rule Go { every 300ms then emit Uut -> Hub: "TICK"; } }"#,
    );
    let plain = Runner::new(&compiled, options(ms(1000)))
        .run(&mut Xoshiro256StarStar::new(7))
        .expect("run");
    let empty = run(&compiled, Vec::new());
    assert_eq!(plain.frames, empty.frames);
    assert_eq!(plain.report, empty.report);
}
