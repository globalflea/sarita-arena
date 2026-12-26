// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `ExplorationTests` and `RunnerChoiceTests`: the runner's drop
//! decisions as choice points, `--assume-loss`, the planted retry bug, refusals and the weak-check warning.

mod common;

use std::collections::BTreeMap;

use common::explore::{bounded, explore_file, fixture, fnv1a, load, options, parse, secs};
use sarita_arena::explore::{
    ArenaCounterexample, ExploreError, ExploreOptions, explore, replay, weak_check_warning,
};
use sarita_arena::plan::{CompileOptions, compile, compile_with};
use sarita_arena::report::MessageChoiceCause;
use sarita_arena::run::{RunOptions, Runner};
use sarita_arena::trace::json_lines;
use sarita_sim::{ChoiceKind, ChoicePoint, ExploringOracle, Xoshiro256StarStar};

fn run_options(seed: u64, seconds: u64) -> RunOptions {
    RunOptions {
        seed,
        max_duration: secs(seconds),
        ..RunOptions::default()
    }
}

#[test]
fn gate_1_a_lossy_jittered_run_with_chaos_drops_gives_the_trace_swift_recorded_byte_for_byte() {
    let plan = compile(&load(&fixture("gate1_lossy_chaos.arena"))).expect("compile");
    let outcome = Runner::new(&plan, run_options(42, 30))
        .run(&mut Xoshiro256StarStar::new(42))
        .expect("run");
    let trace = json_lines(&outcome.frames);
    // Recorded by the Swift tool (`run … --max-duration 30s --trace`, RunnerChoiceTests).
    assert_eq!(trace.len(), 3_157_388);
    assert_eq!(fnv1a(&trace), 0xab45_5fc5_d51b_79d6);
    assert!(outcome.report.is_success);
    assert!(
        outcome.report.message_choices.is_empty(),
        "the plain generator records no choices"
    );
}

#[test]
fn an_explored_run_without_deviations_is_the_plain_run_and_both_drop_decisions_are_choice_points() {
    let plan = compile(&load(&fixture("gate1_lossy_chaos.arena"))).expect("compile");
    let plain = Runner::new(&plan, run_options(42, 2))
        .run(&mut Xoshiro256StarStar::new(42))
        .expect("run");
    let mut oracle = ExploringOracle::natural(42);
    let explored = Runner::new(&plan, run_options(42, 2))
        .run(&mut oracle)
        .expect("run");
    assert_eq!(json_lines(&explored.frames), json_lines(&plain.frames));
    let sites: Vec<&ChoicePoint> = oracle.choices().iter().map(|c| &c.point).collect();
    assert!(sites.contains(&&ChoicePoint::new(ChoiceKind::MeshDrop, "A->B", 2)));
    assert!(sites.contains(&&ChoicePoint::custom("chaos:A->B")));
    assert!(
        !sites.iter().any(|p| p.site.ends_with("A->C")),
        "A <-> C has no loss"
    );
    let choices = &explored.report.message_choices;
    assert_eq!(choices.len(), oracle.choices().len());
    assert!(choices.iter().enumerate().all(|(i, c)| c.index == i));
    let chaos = choices
        .iter()
        .find(|c| c.cause == MessageChoiceCause::Chaos)
        .expect("a chaos choice");
    assert!(
        chaos.time >= secs(0).saturating_add(sarita_arena::VirtualTime::from_ticks(300_000_000))
    );
    assert!(chaos.time < sarita_arena::VirtualTime::from_ticks(700_000_000));
}

#[test]
fn assumed_loss_applies_to_links_without_loss_undeclared_pairs_and_meshes_and_loss_0_stays_reliable()
 {
    let scenario = parse(
        r#"scenario "S" {
            topology { node A: "a"; node B: "b"; node C: "c"; node D: "d";
                link A <-> B [latency: 5ms]; link B <-> C [loss: 0]; link C <-> D [loss: 0.3]; mesh [A, D] [latency: 2ms]; }
            rule Go { at 0ms then emit A -> B: "X"; emit B -> C: "X"; emit C -> D: "X"; emit A -> D: "X"; emit B -> D: "X"; }
        }"#,
    );
    let probabilities = |assumed: Option<f64>| {
        let compile_options = CompileOptions {
            assumed_loss: assumed,
            ..CompileOptions::default()
        };
        let plan = compile_with(&scenario, &compile_options).expect("compile");
        let mut oracle = ExploringOracle::natural(7);
        Runner::new(&plan, run_options(7, 1))
            .run(&mut oracle)
            .expect("run");
        let mut sites = BTreeMap::new();
        for choice in oracle.choices() {
            sites
                .entry(choice.point.site.clone())
                .or_insert(choice.probability);
        }
        sites
    };
    let assumed = probabilities(Some(0.05));
    assert_eq!(assumed.get("A->B"), Some(&Some(0.05)));
    assert_eq!(assumed.get("B->C"), None, "loss: 0 makes no choice");
    assert_eq!(assumed.get("C->D"), Some(&Some(0.3)));
    assert_eq!(assumed.get("A->D"), Some(&Some(0.05)), "mesh link");
    assert_eq!(assumed.get("B->D"), Some(&Some(0.05)), "undeclared pair");
    let plain: Vec<String> = probabilities(None).into_keys().collect();
    assert_eq!(
        plain,
        ["C->D"],
        "without --assume-loss only the written loss is a choice"
    );
}

#[test]
fn gate_2_one_loss_is_always_survived_complete_and_without_failure() {
    let found = explore_file(
        &fixture("planted_retry_bug.arena"),
        &options(5),
        &bounded(1, false, None),
    );
    assert!(found.report.completed);
    assert!(found.counterexample().is_none());
    assert_eq!(
        found.report.runs, 3,
        "natural run: REQ and ACK, so 1 + 2 schedules"
    );
    assert_eq!(found.exit_code(), 0);
    assert_eq!(
        found.lines.last().map(String::as_str),
        Some(
            "✅ every run with ≤ 1 lost message among the first 500 message choices: no failure (3 runs)"
        )
    );
}

#[test]
fn gate_2_two_losses_find_the_request_and_the_retry_lost_and_the_file_replays_it() {
    let path = fixture("planted_retry_bug.arena");
    let found = explore_file(&path, &options(5), &bounded(2, false, None));
    let file = found.counterexample().expect("a counterexample");
    let cx = &file.counterexample;
    assert_eq!(found.exit_code(), 1);
    assert_eq!(
        cx.deviations.iter().map(|d| d.index).collect::<Vec<_>>(),
        [0, 1]
    );
    assert!(
        cx.deviations.iter().all(
            |d| d.point == ChoicePoint::new(ChoiceKind::MeshDrop, "A->B", 2) && d.outcome == 1
        )
    );
    assert!((file.likelihood().expect("likelihood") - 1e-4).abs() < 1e-12);
    let summaries: Vec<String> = file.changed_messages.iter().map(|m| m.summary()).collect();
    assert_eq!(
        summaries,
        [
            r#"A -> B: "REQ" at 00:00:00.000 (link)"#,
            r#"A -> B: "REQ" at 00:00:01.000 (link)"#
        ]
    );
    assert_eq!(file.time(), secs(3), "the 3 s window closes without an ACK");
    assert!(file.property().starts_with("expectation "));
    assert!(
        file.property()
            .contains("planted_retry_bug.arena:13:13: B acknowledges A's request")
    );
    assert_eq!(
        found.failing_run.as_ref().map(|r| r.report.failures.len()),
        Some(1)
    );

    let decoded = ArenaCounterexample::decoded(&file.encoded()).expect("decode");
    assert_eq!(decoded.encoded(), file.encoded());
    let outcome = replay(&decoded, &load(&path)).expect("replay");
    assert_eq!(
        outcome.report.failures.first().map(|f| f.time),
        Some(secs(3))
    );
    let trace = json_lines(&outcome.frames);
    assert!(trace.matches("\"REQ\"").count() >= 2);
    assert!(
        !trace.contains("\"DELIVERED\""),
        "both requests lost: nothing is delivered"
    );
}

#[test]
fn replay_detects_a_changed_scenario() {
    let found = explore_file(
        &fixture("planted_retry_bug.arena"),
        &options(5),
        &bounded(2, false, None),
    );
    let file = found.counterexample().expect("a counterexample");
    let changed = parse(
        r#"scenario "Planted retry bug" {
            topology { node A: "client"; node B: "server"; link A <-> B [latency: 5ms, loss: 0.01]; }
            rule Request agenda "Init" { at 0ms then emit A -> B: "REQ"; emit B -> A: "REQ"; }
        }"#,
    );
    assert!(replay(file, &changed).is_err());
}

#[test]
fn gate_3_an_invalid_probability_and_a_failing_natural_run_are_refused() {
    let scenario = load(&fixture("planted_retry_bug.arena"));
    let bad = ExploreOptions {
        assumed_loss: Some(2.0),
        ..ExploreOptions::default()
    };
    let refused = explore(
        &scenario,
        "x.arena",
        &bad,
        &bounded(1, false, None),
        &mut |_| false,
    );
    assert_eq!(refused.err(), Some(ExploreError::InvalidProbability(2.0)));
    assert_eq!(
        ExploreError::InvalidProbability(2.0).to_string(),
        "a loss probability must be between 0 and 1, got 2.0"
    );
    let broken = parse(
        r#"scenario "Broken" {
            topology { node A: "a"; node B: "b"; link A <-> B [latency: 5ms, loss: 0.01]; }
            rule Go agenda "Init" { at 0ms then
                emit A -> B: "REQ";
                expect delivery B -> A: "ACK" within 1s else fail "nobody answers";
            }
        }"#,
    );
    match explore(
        &broken,
        "broken.arena",
        &options(5),
        &bounded(2, false, None),
        &mut |_| false,
    ) {
        Err(ExploreError::NaturalRunFails(failures)) => {
            assert_eq!(failures.len(), 1);
            assert!(failures[0].message.starts_with("nobody answers"));
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn gate_4_a_scenario_whose_only_check_is_a_success_path_assert_gets_the_weak_check_warning() {
    let weak = parse(
        r#"scenario "Weak" {
            topology { node A: "a"; node B: "b"; link A <-> B [latency: 5ms]; }
            rule Go agenda "Init" { at 0ms then emit A -> B: "REQ"; }
            rule Done { when Event.Type == "REQ" then assert(true, "got there"); }
        }"#,
    );
    assert!(weak_check_warning(&weak).is_some_and(|w| w.contains("no `expect … within`")));
    assert_eq!(
        weak_check_warning(&load(&fixture("planted_retry_bug.arena"))),
        None
    );
    let negated = parse(
        r#"scenario "Negated" {
            topology { node A: "a"; node B: "b"; }
            rule Go agenda "Init" { at 0ms then after 1s { expect no delivery A -> B: "X" within 1s; } }
        }"#,
    );
    assert!(
        weak_check_warning(&negated).is_some(),
        "`expect no` is not a liveness check"
    );
    let invariant = parse(
        r#"scenario "Inv" { topology { node A: "a"; } invariants { always not (Event.Type == "BAD"); } }"#,
    );
    assert_eq!(weak_check_warning(&invariant), None);
}

#[test]
fn gate_5_exploring_twice_gives_identical_output() {
    for k in [1, 2] {
        let path = fixture("planted_retry_bug.arena");
        let one = explore_file(&path, &options(5), &bounded(k, false, None));
        let two = explore_file(&path, &options(5), &bounded(k, false, None));
        assert_eq!(one.lines, two.lines);
        assert_eq!(one.report, two.report);
        assert_eq!(one.counterexamples, two.counterexamples);
    }
}
