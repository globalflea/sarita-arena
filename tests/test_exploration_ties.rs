// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `ExplorationTiesTests`, the exploration part of `CheckoutExampleTests` and
//! `ExplorationRegressionTests`.

mod common;

use common::explore::{bounded, example, explore_file, fixture, load, secs};
use common::needs::{WORKED_EXAMPLE, needs};
use sarita_arena::explore::{ArenaCounterexample, Exploration, ExploreOptions, replay};
use sarita_arena::lang::Invariant;
use sarita_arena::lang::parse_expression;
use sarita_arena::plan::compile;
use sarita_arena::report::{FailureKind, MessageChoice};
use sarita_arena::run::{RunOptions, Runner};
use sarita_arena::trace::json_lines;
use sarita_sim::{ChoiceKind, ChoicePoint, Xoshiro256StarStar};

fn order_bug(ties: bool) -> Exploration {
    let options = ExploreOptions {
        max_duration: secs(2),
        explore_ties: ties,
        ..ExploreOptions::default()
    };
    explore_file(
        &fixture("planted_order_bug.arena"),
        &options,
        &bounded(1, false, None),
    )
}

#[test]
fn without_ties_the_order_bug_is_invisible_no_choice_points_no_failure() {
    let found = order_bug(false);
    assert_eq!(found.exit_code(), 0);
    assert_eq!(found.report.runs, 1);
    assert!(
        found
            .lines
            .iter()
            .any(|l| l == "   natural run: passes, 0 message choice points")
    );
}

#[test]
fn with_ties_one_choice_point_at_5_ms_and_taking_close_first_fails() {
    let found = order_bug(true);
    assert_eq!(found.exit_code(), 1);
    assert_eq!(found.report.runs, 2);
    let file = found.counterexample().expect("a counterexample");
    let deviations = &file.counterexample.deviations;
    assert_eq!(deviations.len(), 1);
    assert_eq!(
        deviations[0].point,
        ChoicePoint::new(ChoiceKind::TieBreak, "t=5000µs/n=2", 2)
    );
    assert_eq!(deviations[0].outcome, 1);
    assert_eq!(file.likelihood(), None);
    assert!(file.property().contains("C ends closed"));
    let compact: Vec<String> = file
        .changed_messages
        .iter()
        .map(MessageChoice::compact)
        .collect();
    assert_eq!(
        compact,
        ["B -> C: CLOSE @ 00:00:00.005 ahead of A -> C: OPEN"]
    );
    let reordered =
        "   - reordered: B -> C: \"CLOSE\" at 00:00:00.005, ahead of A -> C: OPEN (order)";
    assert!(found.lines.iter().any(|l| l == reordered));
    assert!(found.lines[0].ends_with(", ties explored"));
}

#[test]
fn a_ties_counterexample_file_keeps_the_option_and_replays() {
    let found = order_bug(true);
    let file = found.counterexample().expect("a counterexample");
    let decoded = ArenaCounterexample::decoded(&file.encoded()).expect("decode");
    assert!(decoded.options.explore_ties);
    assert!(decoded.encoded().contains("\"exploreTies\" : true"));
    let outcome = replay(&decoded, &load(&fixture("planted_order_bug.arena"))).expect("replay");
    assert_eq!(
        outcome.report.failures.first().map(|f| f.time),
        Some(secs(1))
    );
}

#[test]
fn ties_change_nothing_for_the_plain_generator_same_trace_with_and_without() {
    let plan = compile(&load(&fixture("planted_order_bug.arena"))).expect("compile");
    let trace = |ties: bool| {
        let options = RunOptions {
            max_duration: secs(2),
            explore_ties: ties,
            ..RunOptions::default()
        };
        let outcome = Runner::new(&plan, options)
            .run(&mut Xoshiro256StarStar::new(42))
            .expect("run");
        assert!(outcome.report.is_success);
        json_lines(&outcome.frames)
    };
    assert_eq!(trace(true), trace(false));
}

fn checkout(name: &str, k: usize, ties: bool) -> Exploration {
    let options = ExploreOptions {
        max_duration: secs(12),
        explore_ties: ties,
        ..ExploreOptions::default()
    };
    explore_file(
        &example(&format!("CheckoutExample/Scenarios/{name}")),
        &options,
        &bounded(k, false, None),
    )
}

#[test]
fn checkout_naive_retry_losing_the_answer_to_the_first_charge_charges_twice() {
    let found = checkout("explore_charge_retry_naive.arena", 1, false);
    let file = found.counterexample().expect("a counterexample");
    let compact: Vec<String> = file
        .changed_messages
        .iter()
        .map(MessageChoice::compact)
        .collect();
    assert_eq!(compact, ["Payments -> Shop: RESPONSE @ 00:00:00.040"]);
    assert!(file.property().contains("DOUBLE_CHARGE"));
}

#[test]
fn checkout_idempotency_key_survives_two_lost_messages() {
    let found = checkout("explore_charge_retry_idempotent.arena", 2, false);
    assert!(found.report.completed);
    assert!(
        found.counterexamples.is_empty(),
        "{}",
        found.lines.join("\n")
    );
}

#[test]
fn checkout_cancel_race_is_invisible_to_loss_exploration_and_found_with_ties() {
    assert_eq!(
        checkout("explore_cancel_race_naive.arena", 1, false).exit_code(),
        0
    );
    let found = checkout("explore_cancel_race_naive.arena", 1, true);
    let file = found.counterexample().expect("a counterexample");
    let compact: Vec<String> = file
        .changed_messages
        .iter()
        .map(MessageChoice::compact)
        .collect();
    assert_eq!(
        compact,
        ["Psp -> Shop: PAYMENT_SUCCEEDED @ 00:00:00.120 ahead of Customer -> Shop: CANCEL"]
    );
}

#[test]
fn checkout_cancel_race_fixed_has_no_failing_order() {
    let found = checkout("explore_cancel_race_fixed.arena", 2, true);
    assert!(found.report.completed);
    assert!(
        found.counterexamples.is_empty(),
        "{}",
        found.lines.join("\n")
    );
}

fn recommended() -> std::path::PathBuf {
    example("WorkedExample/Scenarios/explore_jam_recommended.arena")
}

#[test]
fn regression_the_worked_examples_recommended_scenario_has_no_failing_schedule_with_two_losses() {
    if !needs(WORKED_EXAMPLE) {
        return;
    }
    let options = ExploreOptions {
        max_duration: secs(40),
        assumed_loss: Some(0.01),
        ..ExploreOptions::default()
    };
    let found = explore_file(&recommended(), &options, &bounded(2, true, None));
    assert!(found.report.completed);
    assert!(
        found.counterexamples.is_empty(),
        "{}",
        found.lines.join("\n")
    );
    assert!(found.natural.all_barriers_satisfied);
    assert_eq!(
        found.report.runs, 76,
        "recorded by the Swift tool on 2026-11-09"
    );
    assert_eq!(found.exit_code(), 0);
}

#[test]
fn regression_the_outcome_checks_are_live_an_unreachable_device_state_fails_the_natural_run() {
    if !needs(WORKED_EXAMPLE) {
        return;
    }
    let mut scenario = load(&recommended());
    let index = scenario
        .invariants
        .iter()
        .position(|i| sarita_arena::lang::invariant_text(i).contains("storeDone"))
        .expect("the storeDone check");
    let unreachable = parse_expression(r#"Shared["Device1"].storeDone == "never""#, "test.arena")
        .expect("expression");
    scenario.invariants[index] = Invariant::Eventually {
        within: sarita_arena::lang::Duration::from_secs(30).expect("30 s"),
        condition: unreachable,
    };
    let plan = compile(&scenario).expect("compile");
    let options = RunOptions {
        max_duration: secs(40),
        ..RunOptions::default()
    };
    let outcome = Runner::new(&plan, options)
        .run(&mut Xoshiro256StarStar::new(42))
        .expect("run");
    assert!(
        outcome
            .report
            .failures
            .iter()
            .any(|f| f.kind == FailureKind::Invariant && f.message.contains("storeDone"))
    );
}
