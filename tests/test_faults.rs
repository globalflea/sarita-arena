// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `FaultTests` and `ChaosInjectorTests`: message, connection, device and network faults in
//! virtual time, with half-open windows, through the run's fault hooks.

mod common;

use common::bench::Bench;
use common::runs::{ms, of_type, summaries};
use sarita_arena::VirtualTime;
use sarita_arena::lang::Duration;
use sarita_arena::lang::ast::ChaosFault;
use sarita_arena::mock::MockPlan;
use sarita_arena::run::{Chaos, FaultHooks, RunOutcome};
use sarita_arena::trace::Frame;

const ECHO: &str = r#"rule Answer { when request.method != nil then Respond(200, { "a": 1, "b": "x" }, 0); Complete(); }
rule Echo { when event.type != nil && event.type != "RESPONSE" then Send(event.source, "ECHO", event.data); Complete(); }"#;

/// Hub and an echo mock `D` (requests: 200 + `{ "a": 1, "b": "x" }`; events: echoed back as `ECHO`).
fn run(body: &str, seed: u64, duration: VirtualTime) -> RunOutcome {
    let bench = Bench::new();
    bench.write("d.grl", ECHO);
    bench.run(
        &format!(
            "scenario \"S\" {{\n    topology {{ node Hub: \"uut\"; mock D: \"d.grl\"; link Hub <-> D [latency: 5ms]; }}\n    {body}\n}}"
        ),
        seed,
        duration,
    )
}

fn has(frames: &[Frame], event_type: &str, text: &str) -> bool {
    of_type(frames, event_type)
        .iter()
        .any(|f| f.payload.contains(text))
}

#[test]
fn drop_to_duplicate_from_and_stall_act_in_one_direction_only() {
    let outcome = run(
        r#"rule Go { at 10ms then
            chaos drop to D rate 1 for 100ms;
            emit Hub -> D: "LOST";
            expect no delivery Hub -> D: "LOST";
        }
        rule Twice { at 200ms then
            chaos duplicate from D rate 1 for 100ms;
            emit Hub -> D: "PING";
            expect delivery Hub -> D: "PING" times 1 within 50ms;
            expect delivery D -> Hub: "ECHO" times 2 within 100ms;
        }
        rule Slow { at 400ms then
            chaos stall to D delay 300ms for 100ms;
            emit Hub -> D: "SLOW";
            expect no delivery Hub -> D: "SLOW" within 250ms;
            expect delivery Hub -> D: "SLOW" within 400ms;
        }"#,
        42,
        ms(2000),
    );
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    assert!(has(
        &outcome.frames,
        "PACKET_BLOCKED",
        "dropped by chaos drop"
    ));
    assert!(
        of_type(&outcome.frames, "FAULT_APPLIED")
            .iter()
            .any(|f| f.payload.starts_with("duplicate|D->Hub|ECHO"))
    );
}

#[test]
fn status_and_corrupt_change_a_mock_response_and_the_request_is_untouched() {
    let outcome = run(
        r#"rule Fail { at 10ms then
            chaos status from D code 503 for 50ms;
            emit Hub -> D: "POST" path "/x" as r;
            expect response r within 1s { status == 503; body.error == "injected status 503"; };
        }
        rule Garble { at 200ms then
            chaos corrupt from D rate 1 for 50ms;
            emit Hub -> D: "POST" path "/x" as g;
            expect response g within 1s { status == 200; };
        }"#,
        42,
        ms(2000),
    );
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    let corrupted = of_type(&outcome.frames, "FAULT_APPLIED")
        .into_iter()
        .find(|f| f.payload.starts_with("corrupt|D->Hub|RESPONSE"))
        .expect("a corrupted response");
    assert!(
        ["truncated", "wrong type", "missing field"]
            .iter()
            .any(|w| corrupted.payload.contains(w))
    );
}

#[test]
fn reorder_lets_a_later_message_overtake_an_earlier_one_the_same_way_for_the_same_seed() {
    let order = |seed: u64| -> Vec<String> {
        let outcome = run(
            r#"rule Go { at 10ms then
                chaos reorder to D window 50ms for 100ms;
                emit Hub -> D: "A"; emit Hub -> D: "B";
            }"#,
            seed,
            ms(200),
        );
        of_type(&outcome.frames, "DELIVERED")
            .iter()
            .filter(|f| f.source_node == "D")
            .filter_map(|f| {
                ["A", "B"]
                    .into_iter()
                    .find(|t| f.payload.contains(&format!("\"type\":\"{t}\"")))
            })
            .map(str::to_owned)
            .collect()
    };
    assert!((1..=20).any(|seed| order(seed) == ["B", "A"]));
    assert_eq!(order(7), order(7));
}

#[test]
fn disconnect_blocks_traffic_both_ways_until_it_ends() {
    let outcome = run(
        r#"rule Go { at 10ms then
            chaos disconnect D for 200ms;
            emit Hub -> D: "EARLY";
            expect no delivery Hub -> D: "EARLY";
        }
        rule Later { at 300ms then
            emit Hub -> D: "LATE";
            expect delivery D -> Hub: "ECHO" within 100ms;
        }"#,
        42,
        ms(2000),
    );
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    assert!(has(&outcome.frames, "PACKET_BLOCKED", "D disconnected"));
    let down = of_type(&outcome.frames, "DISCONNECTED")[0];
    let up = of_type(&outcome.frames, "RECONNECTED")[0];
    assert_eq!(down.payload, "for 00:00:00.200");
    assert_eq!(
        up.timestamp.as_micros() - down.timestamp.as_micros(),
        200_000
    );
}

#[test]
fn a_device_fault_goes_to_one_mock_or_to_every_mock_with_a_tag() {
    let bench = Bench::new();
    bench.write(
        "m.grl",
        r#"rule Fault { when event.type == "FAULT" then state = "Faulted"; Send("Hub", "ALARM", { "code": event.data.code }); Complete(); }
        rule Clear { when event.type == "FAULT_CLEARED" then state = "Idle"; Send("Hub", "CLEARED", { "code": event.data.code }); Complete(); }"#,
    );
    let outcome = bench.run(
        r#"scenario "S" {
            topology {
                node Hub: "uut";
                mock A[1..2]: "m.grl" [tags: "area=Aisle3, line=1"];
                mock B: "m.grl" [tags: "area=Aisle4"];
            }
            rule Go { at 10ms then
                chaos fault tagged area: "Aisle3" code "ESTOP" for 100ms;
                expect delivery A1 -> Hub: "ALARM" where body.code == "ESTOP" within 50ms;
                expect delivery A2 -> Hub: "ALARM" within 50ms;
                expect no delivery B -> Hub: "ALARM" within 300ms;
                expect no delivery A1 -> Hub: "CLEARED" within 90ms;
                expect delivery A1 -> Hub: "CLEARED" within 200ms;
            }
            rule One { at 400ms then
                chaos fault B code "JAM" for 50ms;
                expect delivery B -> Hub: "ALARM" where body.code == "JAM" within 50ms;
            }
        }"#,
        42,
        ms(1000),
    );
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
}

#[test]
fn a_crashed_mock_neither_receives_nor_fires_its_timers_and_keeps_its_state() {
    let bench = Bench::new();
    bench.write(
        "t.grl",
        r#"rule Boot { when start == true then StartTimer("beat", 100); Complete(); }
        rule Beat { when timer.name == "beat" then beats = beats + 1; Record("BEAT", beats); StartTimer("beat", 100); Complete(); }"#,
    );
    bench.write("t.json", r#"{ "beats": 0 }"#);
    let outcome = bench.run(
        r#"scenario "S" {
            topology { node Hub: "uut"; mock T: "t.grl" [facts: "t.json"]; }
            rule Crash { at 150ms then chaos crash T restart after 200ms; emit Hub -> T: "PING"; }
        }"#,
        42,
        ms(600),
    );
    let beats: Vec<(u64, &str)> = of_type(&outcome.frames, "BEAT")
        .iter()
        .map(|f| (f.timestamp.as_micros() / 1000, f.payload.as_str()))
        .collect();
    // The timer due at 200 ms is dropped while crashed; nothing restarts it, so the mock stays quiet afterwards.
    assert_eq!(beats, [(100, "1")]);
    assert!(has(
        &outcome.frames,
        "PACKET_BLOCKED",
        "to:T|PING|node crashed"
    ));
}

fn duration(ms: u64) -> Duration {
    Duration::from_micros(ms * 1000).expect("duration")
}

#[test]
fn a_scheduled_fault_is_active_in_its_half_open_window_and_heal_all_ends_it() {
    let mocks = MockPlan::default();
    let mut chaos = Chaos::new(&mocks);
    let crash = ChaosFault::Crash {
        target: "Worker".into(),
        restart_after: Some(duration(5000)),
    };
    chaos.inject(&crash, ms(10_000));
    assert!(!chaos.is_crashed("Worker", ms(9_999)));
    assert!(chaos.is_crashed("Worker", ms(10_000)));
    assert!(chaos.is_crashed("Worker", ms(14_999)));
    assert!(!chaos.is_crashed("Worker", ms(15_000)));
    chaos.inject(
        &ChaosFault::Crash {
            target: "Db".into(),
            restart_after: None,
        },
        ms(0),
    );
    assert!(chaos.is_crashed("Db", ms(100_000_000)));
    chaos.inject(&ChaosFault::HealAll, ms(1));
    assert!(!chaos.is_crashed("Db", ms(2)));
}

#[test]
fn a_partition_separates_its_groups_both_ways_only_while_active() {
    let mocks = MockPlan::default();
    let mut chaos = Chaos::new(&mocks);
    let partition = ChaosFault::Partition {
        group_a: vec!["East".into()],
        group_b: vec!["West".into()],
        duration: duration(10_000),
    };
    chaos.inject(&partition, ms(5_000));
    assert!(!chaos.partitioned("East", "West", ms(2_000)));
    assert!(chaos.partitioned("East", "West", ms(7_000)));
    assert!(chaos.partitioned("West", "East", ms(7_000)));
    assert!(!chaos.partitioned("East", "North", ms(7_000)));
    assert!(!chaos.partitioned("East", "West", ms(16_000)));
}
