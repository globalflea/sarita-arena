// Copyright (c) 2026 the Sarita project authors

//! The same node stopped and restarted many times in one run: every restart comes back,
//! and no process or file descriptor (output pipes, readers) is left over. Alone in its test binary, so the count of
//! open files is not disturbed by other tests running at the same time.

#![cfg(feature = "http")]

mod common;

use common::node_available;
use common::restart::{Bench, frames, open_files, payloads};

#[test]
fn the_same_node_stopped_and_restarted_many_times_leaves_nothing_behind() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let bench = Bench::new("loop", None);
    let env = bench.environment(&bench.uut("Service", bench.port, "", r#"BEAT_MS: "100";"#));
    let scenario = r#"scenario "Loop" {
    topology { node Service: "service"; mock Panel: "panel.grl"; }
    rule Loop { every 700ms when Arena.Time <= 5800ms then chaos crash Service restart after 100ms; }
}"#;
    let mut counts = vec![open_files()];
    for round in 0..2 {
        let outcome = bench.run(scenario, &env, 6200);
        counts.push(open_files());
        assert!(
            outcome.report.is_success,
            "{:?}",
            common::failures(&outcome)
        );
        assert_eq!(frames(&outcome, "UUT_STOPPED").len(), 8);
        assert_eq!(
            frames(&outcome, "UUT_READY").len(),
            8,
            "{:?}",
            payloads(&outcome, "LOG")
        );
        assert_eq!(bench.pids("start ").len(), 9 * (round + 1));
        assert!(bench.nothing_left());
    }
    eprintln!("open files: before, after the first run, after the second: {counts:?}");
    assert_eq!(
        counts[1], counts[2],
        "16 more restarts, no more open files: {counts:?}"
    );
}
