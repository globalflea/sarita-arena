// Copyright (c) 2026 the Sarita project authors

//! Faults at the adapter: the same seeded scenario through the echo adapter with and
//! without `FAULTS`. Arena decides every fault in both runs, with the same draws in the same order, and records the
//! same fault frames; with `FAULTS` the stall of what the adapter sends is applied at the adapter (`Fault`, then
//! `held_us` on each held message), without it at the coordinator (said once). Either way each message is held once.

#![cfg(feature = "adapter")]

#[path = "common/adapters.rs"]
mod adapters;
mod common;

use sarita_arena_live::LiveRuntime;

use adapters::{Ran, has_frame, program, try_run_with};
use common::{environment, failures, millis, plan, temp_dir, write};

const DEV: &str =
    r#"rule Answer { when request.method == "POST" then Respond(201, {}); Complete(); }"#;

/// The run, and its adapter log.
fn run(flags: &str) -> (Ran, String) {
    let dir = temp_dir("adapter-fault-windows");
    let rules = write(&dir, "dev.grl", DEV);
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "Stall at the edge" {{
    topology {{ node Line: "uut"; mock Dev: "{}"; }}
    rule Go agenda "Init" {{ at 0ms then
        chaos stall to Dev delay 200ms for 3s;
        chaos duplicate to Dev rate 0.5 for 3s;
    }}
}}"#,
            rules.display()
        ),
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{ adapter Echo {{ start: "{}{flags}"; }} uut Line {{ protocol: "Echo"; }}
    mock Dev {{ protocol: "Echo"; config {{ events: 8; every: 100; }} }} }}"#,
            program("echo-adapter").display()
        ),
    );
    let log = dir.join("adapters.log");
    let runtime = LiveRuntime::new().unwrap().with_adapter_log(&log).unwrap();
    let ran = try_run_with(&plan, &env, millis(1600), runtime);
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    (ran, text)
}

/// The fault frames, in order: (type, payload).
fn fault_frames(ran: &Ran) -> Vec<(String, String)> {
    ran.outcome()
        .frames
        .iter()
        .filter(|f| f.event_type == "FAULT_APPLIED" || f.event_type == "PACKET_BLOCKED")
        .map(|f| (f.event_type.clone(), f.payload.clone()))
        .collect()
}

/// The `DELIVERED` frames of `Tick`s to Dev, and how long after reaching the adapter each was delivered (ms).
fn ticks(ran: &Ran) -> Vec<u64> {
    ran.outcome()
        .frames
        .iter()
        .filter(|f| f.event_type == "DELIVERED" && f.payload.contains(r#""type":"Tick""#))
        .map(|f| {
            let at = f.source_time.expect("a Tick from the adapter has its time");
            f.timestamp.as_micros().saturating_sub(at.as_micros()) / 1_000
        })
        .collect()
}

#[test]
fn a_stall_applied_at_the_adapter_makes_the_same_decisions_and_fault_frames_as_at_the_coordinator()
{
    let (at_adapter, adapter_log) = run(" --faults");
    let (at_coordinator, _) = run("");
    for ran in [&at_adapter, &at_coordinator] {
        assert!(
            ran.outcome().report.is_success,
            "{:?}",
            failures(ran.outcome())
        );
        assert!(!has_frame(ran, "LOG", "outside the stall the run decided"));
        ran.left_nothing();
    }
    // The same decisions: the same fault frames (every stall, every duplicate drawn), the same deliveries.
    let frames = fault_frames(&at_adapter);
    assert_eq!(frames, fault_frames(&at_coordinator));
    let stalls = frames
        .iter()
        .filter(|(_, p)| p.starts_with("stall|Line->Dev|Tick|held "))
        .count();
    let twice = frames
        .iter()
        .filter(|(_, p)| p.starts_with("duplicate|Line->Dev|Tick|"))
        .count();
    assert_eq!(stalls, 8, "{frames:?}");
    assert!(
        twice > 0 && twice < 8,
        "the seed draws some duplicates: {frames:?}"
    );
    let (adapter_ticks, coordinator_ticks) = (ticks(&at_adapter), ticks(&at_coordinator));
    assert_eq!(adapter_ticks.len(), 8 + twice);
    assert_eq!(coordinator_ticks.len(), 8 + twice);
    // Held once, by 200 ms, wherever it was applied.
    for held in adapter_ticks.iter().chain(&coordinator_ticks) {
        assert!(
            (180..300).contains(held),
            "{adapter_ticks:?} {coordinator_ticks:?}"
        );
    }
    // Where it was applied: the adapter got the window and reported each hold …
    assert!(has_frame(
        &at_adapter,
        "UUT_LOG",
        "fault stall Dev DIRECTION_INBOUND delay 200000 us for 3000000 us"
    ));
    assert_eq!(
        adapter_log.matches("held_us=200000 Event(").count(),
        8,
        "{adapter_log}"
    );
    // … the other adapter got nothing, and the run said once that faults are applied at the coordinator.
    assert!(!has_frame(&at_coordinator, "UUT_LOG", "fault stall"));
    let said = at_coordinator
        .frames("UUT_LOG")
        .iter()
        .filter(|f| f.payload == "adapter Echo did not declare FAULTS: faults on its traffic are applied at the coordinator only")
        .count();
    assert_eq!(said, 1);
}

/// A real node's answers through the echo adapter, with a stall on what the node sends (`chaos stall from Line`),
/// and the adapter log.
fn run_outbound(flags: &str) -> (Ran, String) {
    let dir = temp_dir("adapter-fault-outbound");
    let asks: String = (1..=5)
        .map(|i| {
            format!(
                r#"    rule Ask{i} {{ at {}ms then emit Tester -> Line: "POST" path "/a" payload {{ "n": {i} }} as a{i};
        expect response a{i} within 1s {{ status == 200; body.body.n == {i}; }}; }}
"#,
                i * 100
            )
        })
        .collect();
    let plan = plan(
        &dir,
        &format!(
            r#"scenario "Stall from a real node" {{
    topology {{ node Tester: "client"; node Line: "uut"; }}
    rule Go agenda "Init" {{ at 0ms then chaos stall from Line delay 200ms for 3s; }}
{asks}}}"#
        ),
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{ adapter Echo {{ start: "{}{flags}"; }} uut Line {{ protocol: "Echo"; }} }}"#,
            program("echo-adapter").display()
        ),
    );
    let log = dir.join("adapters.log");
    let runtime = LiveRuntime::new().unwrap().with_adapter_log(&log).unwrap();
    let ran = try_run_with(&plan, &env, millis(1200), runtime);
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    (ran, text)
}

/// How long after reaching the adapter each of Line's answers (the only adapter traffic of the run) was delivered (ms).
fn answers(ran: &Ran) -> Vec<u64> {
    ran.outcome()
        .frames
        .iter()
        .filter(|f| f.event_type == "DELIVERED" && f.payload.contains("RESPONSE"))
        .filter_map(|f| {
            let at = f.source_time?;
            Some(f.timestamp.as_micros().saturating_sub(at.as_micros()) / 1_000)
        })
        .collect()
}

#[test]
fn a_stall_from_a_real_node_holds_its_answers_at_the_adapter_or_at_the_coordinator_alike() {
    let (at_adapter, adapter_log) = run_outbound(" --faults");
    let (at_coordinator, _) = run_outbound("");
    for ran in [&at_adapter, &at_coordinator] {
        assert!(
            ran.outcome().report.is_success,
            "{:?}",
            failures(ran.outcome())
        );
        assert!(!has_frame(ran, "LOG", "outside the stall the run decided"));
        ran.left_nothing();
    }
    // The same decisions and fault frames: every answer of Line stalled once, by 200 ms, wherever applied.
    let frames = fault_frames(&at_adapter);
    assert_eq!(frames, fault_frames(&at_coordinator));
    let stalled = frames
        .iter()
        .filter(|(_, p)| p.starts_with("stall|Line->Tester|"))
        .count();
    let (adapter_answers, coordinator_answers) = (answers(&at_adapter), answers(&at_coordinator));
    assert_eq!(stalled, 5, "{frames:?}");
    assert_eq!(adapter_answers.len(), stalled, "{frames:?}");
    assert_eq!(coordinator_answers.len(), stalled, "{frames:?}");
    for held in adapter_answers.iter().chain(&coordinator_answers) {
        assert!(
            (180..300).contains(held),
            "{adapter_answers:?} {coordinator_answers:?}"
        );
    }
    // At the adapter: the window was sent as DIRECTION_OUTBOUND and every answer came back with held_us.
    assert!(has_frame(
        &at_adapter,
        "UUT_LOG",
        "fault stall Line DIRECTION_OUTBOUND delay 200000 us for 3000000 us"
    ));
    assert_eq!(
        adapter_log.matches("held_us=200000 Response(").count(),
        stalled,
        "{adapter_log}"
    );
    assert!(!has_frame(&at_coordinator, "UUT_LOG", "fault stall"));
}
