// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `DeviceFleetExampleTests` and the non-exploration part of `CheckoutExampleTests`; every shipped
//! scenario with mocks or faults replays byte for byte; a large template and `T[*] <-> T[*]` stay cheap.

mod common;

use std::path::Path;

use common::bench::{Bench, run_plan};
use common::needs::{WORKED_EXAMPLE, needs, whole_corpus};
use common::runs::{ms, of_type, summaries};
use sarita_arena::lang::{ImportResolver, analyze};
use sarita_arena::plan::{Plan, compile};
use sarita_arena::trace::json_lines;

fn load(relative: &str) -> Plan {
    let file = common::corpus_root().join(relative);
    let folder = file.parent().map(Path::to_path_buf).unwrap_or_default();
    let scenario = ImportResolver::new(vec![folder])
        .resolve_file(&file)
        .expect("load");
    analyze(&scenario).expect("analyze");
    compile(&scenario).expect("compile")
}

const FLEET: &str = "Examples/WorkedExample/Scenarios/device_fleet.arena";

#[test]
fn the_worked_examples_six_instances_report_back_meet_at_the_barrier_and_a_busy_one_answers_409() {
    if !needs(WORKED_EXAMPLE) {
        return;
    }
    let outcome = run_plan(&load(FLEET), 42, ms(21_000));
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    assert!(outcome.report.all_barriers_satisfied);
    let responses: Vec<&str> = of_type(&outcome.frames, "RESPONSE")
        .iter()
        .map(|f| f.payload.as_str())
        .collect();
    assert_eq!(
        responses
            .iter()
            .filter(|p| p.contains(r#""status":202"#))
            .count(),
        6
    );
    assert_eq!(
        responses
            .iter()
            .filter(|p| p.contains(r#""status":409"#))
            .count(),
        1
    );
    let mut moving: Vec<&str> = of_type(&outcome.frames, "STATE_CHANGE")
        .iter()
        .filter(|f| f.payload.contains(r#""to":"Moving""#))
        .map(|f| f.source_node.as_str())
        .collect();
    moving.sort_unstable();
    moving.dedup();
    assert_eq!(
        moving,
        [
            "Device1", "Device2", "Device3", "Device4", "Device5", "Device6"
        ]
    );
    let done: Vec<u64> = of_type(&outcome.frames, "DELIVERED")
        .iter()
        .filter(|f| f.source_node == "Service" && f.payload.contains(r#""type":"JOB_DONE""#))
        .map(|f| f.timestamp.as_micros() / 1000)
        .collect();
    assert_eq!(done.len(), 6);
    // Travel times are Uniform(4000, 8000) ms from each instance's own stream, after the 100 ms dispatch.
    assert!(done.iter().all(|t| (4100..=8200).contains(t)), "{done:?}");
    assert!(done.iter().any(|t| *t != done[0]));
    // Heartbeats every 5 s from every instance: at 5, 10, 15 and 20 s.
    assert_eq!(of_type(&outcome.frames, "STATUS").len(), 24);
}

#[test]
fn the_same_seed_replays_byte_for_byte_and_another_seed_changes_the_travel_times() {
    if !needs(WORKED_EXAMPLE) {
        return;
    }
    let plan = load(FLEET);
    let first = json_lines(&run_plan(&plan, 7, ms(21_000)).frames);
    let second = json_lines(&run_plan(&plan, 7, ms(21_000)).frames);
    let other = json_lines(&run_plan(&plan, 8, ms(21_000)).frames);
    assert!(!first.is_empty());
    assert_eq!(first, second);
    assert_ne!(first, other);
}

#[test]
fn the_checkout_scenarios_pass_without_losses() {
    for name in [
        "explore_charge_retry_naive",
        "explore_charge_retry_idempotent",
        "explore_cancel_race_naive",
        "explore_cancel_race_fixed",
    ] {
        let plan = load(&format!("Examples/CheckoutExample/Scenarios/{name}.arena"));
        let outcome = run_plan(&plan, 42, ms(12_000));
        assert!(
            outcome.report.is_success,
            "{name}: {:?}",
            summaries(&outcome.report)
        );
        assert!(
            of_type(&outcome.frames, "DOUBLE_CHARGE").is_empty(),
            "{name}"
        );
    }
}

#[test]
fn every_shipped_scenario_with_mocks_or_faults_gives_identical_traces_reports_and_coverage_twice() {
    let mut checked = 0;
    for relative in common::corpus() {
        let text = common::read(&relative);
        if !text.contains("scenario \"") || !(text.contains("mock ") || text.contains("chaos ")) {
            continue;
        }
        let file = common::corpus_root().join(&relative);
        let folder = file.parent().map(Path::to_path_buf).unwrap_or_default();
        let Ok(scenario) = ImportResolver::new(vec![folder]).resolve_file(&file) else {
            continue;
        };
        if scenario.is_fragment() || analyze(&scenario).is_err() {
            continue;
        }
        let Ok(plan) = compile(&scenario);
        let first = run_plan(&plan, 42, ms(10_000));
        let second = run_plan(&plan, 42, ms(10_000));
        assert_eq!(
            json_lines(&first.frames),
            json_lines(&second.frames),
            "{}",
            relative.display()
        );
        assert_eq!(
            first.report.to_json_text(),
            second.report.to_json_text(),
            "{}",
            relative.display()
        );
        assert_eq!(first.coverage, second.coverage, "{}", relative.display());
        checked += 1;
    }
    let least = if whole_corpus() { 15 } else { 1 };
    assert!(checked >= least, "{checked}");
}

#[test]
fn a_template_with_ten_thousand_instances_and_a_template_to_template_link_is_cheap() {
    let bench = Bench::new();
    bench.write(
        "t.grl",
        r#"rule Ping { when event.type == "PING" then Send(event.source, "PONG"); Complete(); }"#,
    );
    let plan = bench.plan(
        r#"scenario "S" {
            topology {
                node Hub: "uut";
                mock T[1..10000]: "t.grl";
                link T[*] <-> T[*] [latency: 2ms];
                link Hub <-> T[*] [latency: 3ms];
                link Hub <-> T77 [latency: 9ms];
            }
            rule Go { at 1ms then emit T1 -> T9999: "PING"; emit Hub -> T5000: "PING"; emit Hub -> T77: "PING"; }
        }"#,
    );
    // Three declared links, not 10^8 pairs.
    assert_eq!(plan.links.declared.len(), 3);
    assert_eq!(plan.mocks.instances.len(), 10_000);
    let pong = |from: &str, outcome: &sarita_arena::run::RunOutcome| {
        outcome
            .frames
            .iter()
            .find(|f| {
                f.event_type == "DELIVERED"
                    && f.payload.contains(&format!("\"from\":\"{from}\""))
                    && f.payload.contains("PONG")
            })
            .map(|f| f.timestamp.as_micros() / 1000)
    };
    let outcome = run_plan(&plan, 42, ms(100));
    assert!(
        outcome.report.is_success,
        "{:?}",
        summaries(&outcome.report)
    );
    assert_eq!(pong("T9999", &outcome), Some(5));
    assert_eq!(pong("T5000", &outcome), Some(7));
    assert_eq!(pong("T77", &outcome), Some(19));
}
