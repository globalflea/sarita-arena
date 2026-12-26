// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `ExplorationAllTests`: `explore --all` keeps going after the first
//! counterexample and groups every failing schedule into minimal sets of changed messages.

mod common;

use common::explore::{bounded, explore_file, fixture, load, options, secs};
use sarita_arena::explore::{ArenaCounterexample, Exploration, relative_paths, replay};
use sarita_arena::report::MessageChoice;

fn explore_all(max_runs: Option<usize>) -> Exploration {
    explore_file(
        &fixture("planted_retry_three_messages.arena"),
        &options(5),
        &bounded(2, true, max_runs),
    )
}

#[test]
fn at_most_two_losses_give_the_note_and_four_distinct_pairs_and_req_with_note_joins_the_note() {
    let found = explore_all(None);
    assert!(found.report.completed);
    assert_eq!(found.exit_code(), 1);
    // Natural run: REQ, NOTE, ACK. Level 1: 3 runs. Level 2: from {REQ} 3 children, from {ACK} 2; {NOTE} fails.
    assert_eq!(found.report.runs, 9);
    let schedules: Vec<usize> = found
        .counterexamples
        .iter()
        .map(|c| c.counterexample.schedule)
        .collect();
    assert_eq!(schedules, [2, 4, 5, 6, 7, 8]);
    let sets: Vec<Vec<String>> = found
        .failure_sets
        .iter()
        .map(|set| set.messages.iter().map(MessageChoice::compact).collect())
        .collect();
    assert_eq!(
        sets,
        [
            vec!["A -> B: NOTE @ 00:00:00.000"],
            vec!["A -> B: REQ @ 00:00:00.000", "A -> B: REQ @ 00:00:01.000"],
            vec!["A -> B: REQ @ 00:00:00.000", "B -> A: ACK @ 00:00:01.005"],
            vec!["B -> A: ACK @ 00:00:00.005", "A -> B: REQ @ 00:00:01.000"],
            vec!["B -> A: ACK @ 00:00:00.005", "B -> A: ACK @ 00:00:01.005"],
        ]
    );
    let grouped: Vec<Vec<usize>> = found
        .failure_sets
        .iter()
        .map(|s| s.schedules.clone())
        .collect();
    assert_eq!(grouped, [vec![2, 4], vec![5], vec![6], vec![7], vec![8]]);
    let note = &found.failure_sets[0].counterexample;
    assert_eq!(note.time(), secs(2));
    assert!(note.property().contains("B gets the note"));
    assert!((note.likelihood().expect("likelihood") - 1e-2).abs() < 1e-12);
    for set in &found.failure_sets[1..] {
        assert_eq!(set.counterexample.time(), secs(3));
        assert!(
            set.counterexample
                .property()
                .contains("B acknowledges A's request")
        );
        assert!((set.counterexample.likelihood().expect("likelihood") - 1e-4).abs() < 1e-12);
    }
    // Schedule 4 ({REQ, NOTE}) was shrunk to the NOTE alone and keeps its number.
    let four = found
        .counterexamples
        .iter()
        .find(|c| c.counterexample.schedule == 4)
        .expect("schedule 4");
    let compact: Vec<String> = four
        .changed_messages
        .iter()
        .map(MessageChoice::compact)
        .collect();
    assert_eq!(compact, ["A -> B: NOTE @ 00:00:00.000"]);
    assert!(
        found
            .lines
            .iter()
            .any(|l| l == "   set 1: 1 message, schedules 2, 4")
    );
    assert!(
        found
            .lines
            .iter()
            .any(|l| l == "     - lost: B -> A: ACK @ 00:00:00.005")
    );
}

#[test]
fn every_counterexample_file_replays() {
    let found = explore_all(None);
    let scenario = load(&fixture("planted_retry_three_messages.arena"));
    for file in &found.counterexamples {
        let decoded = ArenaCounterexample::decoded(&file.encoded()).expect("decode");
        let outcome = replay(&decoded, &scenario).expect("replay");
        assert_eq!(
            outcome.report.failures.first().map(|f| f.time),
            Some(file.time())
        );
    }
}

#[test]
fn max_runs_still_stops_the_search_and_the_report_says_so() {
    let found = explore_all(Some(6));
    assert!(!found.report.completed);
    let schedules: Vec<usize> = found
        .counterexamples
        .iter()
        .map(|c| c.counterexample.schedule)
        .collect();
    assert_eq!(schedules, [2, 4, 5]);
    let last = found.lines.last().expect("lines");
    assert!(last.starts_with("⚠️ not complete: "));
    assert!(last.contains("maxRuns 6 reached"));
}

#[test]
fn exploring_twice_gives_identical_output() {
    let one = explore_all(None);
    let two = explore_all(None);
    assert_eq!(one.lines, two.lines);
    assert_eq!(one.counterexamples, two.counterexamples);
    assert_eq!(one.failure_sets, two.failure_sets);
}

#[test]
fn printed_lines_show_paths_under_the_working_directory_relative_to_it_and_other_paths_stay() {
    let line = "fails at t=1s: /Users/user/Arena/Examples/s.arena:12:5: barrier failed (also /tmp/other.json)";
    assert_eq!(
        relative_paths(line, "/Users/user/Arena"),
        "fails at t=1s: Examples/s.arena:12:5: barrier failed (also /tmp/other.json)"
    );
    assert_eq!(
        relative_paths(line, "/Users/user/Arena/"),
        relative_paths(line, "/Users/user/Arena")
    );
    assert_eq!(relative_paths(line, "/"), line);
}

#[test]
fn stop_at_first_is_unchanged_one_counterexample_and_no_sets() {
    let found = explore_file(
        &fixture("planted_retry_three_messages.arena"),
        &options(5),
        &bounded(2, false, None),
    );
    assert_eq!(found.counterexamples.len(), 1);
    assert_eq!(
        found.counterexample().map(|c| c.counterexample.schedule),
        Some(2)
    );
    assert!(found.failure_sets.is_empty());
}
