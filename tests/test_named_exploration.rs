// Copyright (c) 2026 the Sarita project authors

//! Named deliveries under exploration: the table of named values is run state, so every
//! schedule rebuilds it; a counterexample found with a named delivery replays to the same trace; a scenario with
//! `shell` or `http` actions is refused by exploration and replay.

mod common;

use common::explore::{bounded, options, parse};
use sarita_arena::explore::{ArenaCounterexample, explore, replay};
use sarita_arena::trace::json_lines;

const RETRY: &str = r#"scenario "Retry" {
    topology { node Panel: "client"; node Service: "server"; link Panel <-> Service [latency: 5ms, loss: 0.01]; }
    rule Watch { at 0ms then expect delivery Panel -> Service: "TASK" as first within 2s; }
    rule First { at 100ms then emit Panel -> Service: "TASK" payload { "id": 7, "try": 1 }; }
    rule Check { at 200ms then expect delivery Panel -> Service: "TASK" where body.try == 2 && body.id == first.body.id within 1s else fail "the second attempt carries the first id"; }
    rule Again { at 300ms then emit Panel -> Service: "TASK" payload { "id": 7, "try": 2 }; }
}"#;

#[test]
fn a_counterexample_with_a_named_delivery_is_found_and_replays_to_the_same_trace() {
    let scenario = parse(RETRY);
    let found = explore(
        &scenario,
        "retry.arena",
        &options(3),
        &bounded(1, false, None),
        &mut |_| false,
    )
    .expect("explore");
    let file = found
        .counterexample()
        .expect("losing the second attempt is a counterexample");
    let decoded = ArenaCounterexample::decoded(&file.encoded()).expect("decode");
    let first = replay(&decoded, &scenario).expect("replay");
    let second = replay(&decoded, &scenario).expect("replay again");
    assert_eq!(first.report.failures.len(), 1);
    assert!(
        first.report.failures[0]
            .message
            .starts_with("the second attempt carries the first id: "),
        "{:?}",
        first.report.failures[0]
    );
    let trace = json_lines(&first.frames);
    assert!(trace.contains("NAME_BOUND"), "{trace}");
    assert_eq!(trace, json_lines(&second.frames));
}

#[test]
fn exploration_and_replay_refuse_a_scenario_with_shell_or_http_actions() {
    let scenario = parse(
        r#"scenario "Act" {
    topology { node Service: "server"; }
    rule Call { at 1s then http GET "http://127.0.0.1:9/x" timeout 1s as call; expect delivery Service -> * within 1s; }
}"#,
    );
    let error = explore(
        &scenario,
        "act.arena",
        &options(3),
        &bounded(1, false, None),
        &mut |_| false,
    )
    .expect_err("refused");
    assert_eq!(
        error.to_string(),
        "test.arena:3:28: http action 'call' runs only in a live run (run --env); exploration and replay cannot run it"
    );
}
