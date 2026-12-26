// Copyright (c) 2026 the Sarita project authors

//! In a suite the real nodes are started once and shared: a node one scenario left down
//! (`chaos crash` without `restart after`) is started again, and awaited, before the next scenario.

#![cfg(feature = "http")]

mod common;

use common::node_available;
use common::restart::Bench;
use sarita_arena_live::LiveRuntime;
use sarita_arena_live::suite::{SuiteFile, SuiteOptions, run_suite};

#[test]
fn a_node_a_scenario_left_down_is_started_again_before_the_next_scenario() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("suite", None);
    common::write(
        &bench.dir,
        "env.arena",
        &bench.environment(&bench.uut("Service", bench.port, "", "")),
    );
    common::write(
        &bench.dir,
        "a_down.arena",
        r#"scenario "Down" { topology { node Service: "service"; mock Panel: "panel.grl"; }
    rule Kill { at 200ms then chaos crash Service; } }"#,
    );
    common::write(
        &bench.dir,
        "b_up.arena",
        r#"scenario "Up" { topology { node Tester: "client"; node Service: "service"; mock Panel: "panel.grl"; }
    rule Ask { at 100ms then emit Tester -> Service: "GET" path "/state" as up; expect response up within 1s { status == 200; }; } }"#,
    );
    common::write(
        &bench.dir,
        "suite.arena",
        r#"suite "Restore" { environment: "env.arena"; scenarios: ["a_down.arena", "b_up.arena"]; timeout: 1s; }"#,
    );
    let file = SuiteFile::load(&bench.dir.join("suite.arena")).unwrap();
    let options = SuiteOptions {
        project_root: bench.dir.clone(),
        ..SuiteOptions::default()
    };
    let runtime = LiveRuntime::new().unwrap();
    let mut said = Vec::new();
    let result = run_suite(&file, &options, &runtime, &mut |l| said.push(l.to_owned())).unwrap();
    drop(runtime);
    assert_eq!(result.exit_code(), 0, "{said:#?}");
    assert!(
        said.iter()
            .any(|l| l.contains("Service (started again: the previous scenario left it down)")),
        "{said:#?}"
    );
    assert_eq!(bench.pids("start ").len(), 2, "{:?}", bench.lines());
    assert!(bench.nothing_left());
}
