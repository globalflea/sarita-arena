// Copyright (c) 2026 the Sarita project authors

//! The run loop's extension points with test implementations: a time source with an inbox, fault hooks, and
//! node behaviours with timers.

mod common;

use common::runs::{ms, of_type, options, plan, summaries};
use sarita_arena::VirtualTime;
use sarita_arena::report::FailureKind;
use sarita_arena::run::{
    Effect, FaultHooks, Impairment, Inbound, Input, Message, MessageCopy, NodeBehaviour,
    NodeContext, Routed, Runner, TimeSource,
};
use sarita_arena::value::Value;
use sarita_sim::{ChoiceError, ChoiceOracle, Xoshiro256StarStar};

/// Virtual time with one batch of outside input delivered when time first reaches 100 ms.
struct Outside {
    now: VirtualTime,
    inbox: Vec<Inbound>,
}

impl TimeSource for Outside {
    fn now(&self) -> VirtualTime {
        self.now
    }
    fn advance_to(&mut self, target: VirtualTime) -> VirtualTime {
        self.now = target;
        self.now
    }
    fn drain_inbox(&mut self) -> Vec<Inbound> {
        if self.now >= ms(100) {
            std::mem::take(&mut self.inbox)
        } else {
            Vec::new()
        }
    }
    fn needs_ticks(&self) -> bool {
        true
    }
}

#[test]
fn work_from_outside_enters_the_run_through_the_time_source() {
    let compiled = plan(
        r#"scenario "S" { topology { node A: "a"; node Uut: "u"; } rule Seen { when Event.Type == "HELLO" then log "seen"; } }"#,
    );
    let inbox = vec![
        Inbound::Message(Message {
            source: "Uut".into(),
            target: "A".into(),
            event_type: "HELLO".into(),
            payload: Value::Null,
            request: None,
            source_time: None,
            exchange: None,
            notes: Vec::new(),
            origin: None,
            bytes: None,
            frame: None,
        }),
        Inbound::Log {
            source: "Uut".into(),
            line: "started".into(),
        },
        Inbound::Error {
            source: "Uut".into(),
            message: "socket closed".into(),
        },
    ];
    let outcome = Runner::new(&compiled, options(ms(500)))
        .with_time_source(Outside {
            now: VirtualTime::ZERO,
            inbox,
        })
        .run(&mut Xoshiro256StarStar::new(42))
        .expect("run");
    let delivered = of_type(&outcome.frames, "DELIVERED");
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].timestamp, ms(100));
    assert_eq!(of_type(&outcome.frames, "LOG").len(), 1);
    assert_eq!(of_type(&outcome.frames, "UUT_LOG").len(), 1);
    let failure = &outcome.report.failures[0];
    assert_eq!(
        (failure.kind, failure.message.as_str()),
        (FailureKind::Runtime, "socket closed")
    );
    assert_eq!(failure.rule.as_deref(), Some("Uut"));
}

/// Blocks messages to C, cuts A from B, delays and doubles everything else (altering the copy).
struct Faults;

impl FaultHooks for Faults {
    fn blocked(&mut self, _source: &str, target: &str, _now: VirtualTime) -> Option<String> {
        (target == "C").then(|| "node crashed".to_owned())
    }
    fn partitioned(&mut self, source: &str, target: &str, _now: VirtualTime) -> bool {
        (source, target) == ("A", "B")
    }
    fn impairment(&mut self, _source: &str, target: &str, _now: VirtualTime) -> Impairment {
        let drop_rate = if target == "Z" { 1.0 } else { 0.0 };
        Impairment {
            drop_rate,
            extra_delay: ms(5),
        }
    }
    fn copies(
        &mut self,
        message: &Message,
        _now: VirtualTime,
        oracle: &mut dyn ChoiceOracle,
    ) -> Result<Routed, ChoiceError> {
        let draw = oracle.generator().next_f64();
        let altered = Value::String(format!("copy {}", draw < 1.0));
        Ok(Routed {
            copies: vec![
                MessageCopy {
                    delay: VirtualTime::ZERO,
                    payload: message.payload.clone(),
                },
                MessageCopy {
                    delay: ms(1),
                    payload: altered,
                },
            ],
            notes: Vec::new(),
        })
    }
}

#[test]
fn fault_hooks_block_partition_drop_delay_and_duplicate_messages() {
    let compiled = plan(
        r#"scenario "S" {
            topology { node A: "a"; node B: "b"; node C: "c"; node Z: "z"; }
            rule R { at 0ms then emit A -> C: "X"; emit A -> B: "X"; emit A -> Z: "X"; emit B -> A: "X"; }
        }"#,
    );
    let outcome = Runner::new(&compiled, options(ms(100)))
        .with_fault_hooks(Faults)
        .run(&mut Xoshiro256StarStar::new(42))
        .expect("run");
    let blocked: Vec<&str> = of_type(&outcome.frames, "PACKET_BLOCKED")
        .iter()
        .map(|f| f.payload.as_str())
        .collect();
    assert_eq!(
        blocked,
        [
            "to:C|X|node crashed",
            "to:B|X|partitioned or lost on link",
            "to:Z|X|dropped by chaos"
        ]
    );
    let delivered = of_type(&outcome.frames, "DELIVERED");
    assert_eq!(delivered.len(), 2);
    assert_eq!(
        (delivered[0].timestamp, delivered[1].timestamp),
        (ms(6), ms(7))
    );
    assert!(delivered[1].payload.contains("copy true"));
}

/// Starts a timer on start; restarting cancels the earlier firing; each firing logs and sends.
struct Ticker {
    fired: u32,
}

impl NodeBehaviour for Ticker {
    fn start(&mut self, _at: &NodeContext<'_>) -> Vec<Effect> {
        vec![
            Effect::StartTimer {
                name: "t".into(),
                delay: ms(10),
            },
            Effect::StartTimer {
                name: "t".into(),
                delay: ms(20),
            },
            Effect::StartTimer {
                name: "gone".into(),
                delay: ms(5),
            },
            Effect::CancelTimer("gone".into()),
        ]
    }
    fn on_message(&mut self, _input: Input<'_>, _at: &NodeContext<'_>) -> Vec<Effect> {
        vec![
            Effect::Arrive("ready".into()),
            Effect::Record {
                event_type: "GOT".into(),
                payload: "x".into(),
            },
        ]
    }
    fn on_timer(&mut self, name: &str, _at: &NodeContext<'_>) -> Vec<Effect> {
        self.fired += 1;
        vec![
            Effect::Log(format!("{name} {}", self.fired)),
            Effect::Send {
                target: "Hub".into(),
                event_type: "TICK".into(),
                payload: Value::Null,
                delay: ms(1),
            },
        ]
    }
}

#[test]
fn node_timers_fire_once_per_start_and_cancelled_or_restarted_timers_do_not_fire() {
    let compiled = plan(
        r#"scenario "S" {
            topology { node Hub: "h"; node T: "t"; }
            barrier "ready" requires [T] timeout 1s;
            rule Echo { when Event.Type == "TICK" then emit Hub -> T: "ACK"; }
        }"#,
    );
    let outcome = Runner::new(&compiled, options(ms(100)))
        .with_behaviour("T", Ticker { fired: 0 })
        .run(&mut Xoshiro256StarStar::new(42))
        .expect("run");
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    let logs = of_type(&outcome.frames, "LOG");
    assert_eq!(logs.len(), 1);
    assert_eq!(
        (logs[0].payload.as_str(), logs[0].timestamp),
        ("t 1", ms(20))
    );
    let ticks = of_type(&outcome.frames, "TICK");
    assert_eq!(
        (ticks[0].source_node.as_str(), ticks[0].timestamp),
        ("T", ms(21))
    );
    assert_eq!(of_type(&outcome.frames, "GOT").len(), 1);
    assert_eq!(of_type(&outcome.frames, "BARRIER_ARRIVAL").len(), 1);
}
