// Copyright (c) 2026 the Sarita project authors

//! A frozen adapter (its process stopped with SIGSTOP 300 ms into the run: the socket stays open, nothing answers)
//! is found by gRPC keep-alive alone (a ping after 10 s of quiet, 20 s for its answer) and handled as a dropped link.
//! About 35 s, so it is `#[ignore]`d in plain `cargo test` and run by
//! `Tools/ci.sh` (step `keepalive`) with `--ignored`.

#![cfg(feature = "adapter")]

#[path = "common/adapters.rs"]
mod adapters;
mod common;

use std::time::Duration;

use adapters::{program, try_run};
use common::{environment, millis, plan, temp_dir};

#[test]
#[ignore = "about 35 s (gRPC keep-alive limits); run by Tools/ci.sh with --ignored"]
fn a_frozen_adapter_is_found_by_keep_alive_and_handled_as_a_dropped_link() {
    let dir = temp_dir("adapter-freeze");
    let plan = plan(
        &dir,
        r#"scenario "Frozen" { topology { node Tester: "client"; node Line: "uut"; }
    rule Late { at 33s then emit Tester -> Line: "POST" path "/b" as late;
        expect response late within 500ms { status == 599; }; } }"#,
    );
    let env = environment(
        &dir,
        &format!(
            r#"environment "t" {{ adapter Bad {{ start: "{} --mode freeze"; }} uut Line {{ protocol: "Bad"; }} }}"#,
            program("misbehaving-adapter").display()
        ),
    );
    let ran = try_run(&plan, &env, millis(34_000));
    let outcome = ran.outcome();
    let errors: Vec<_> = ran
        .frames("LIVE_ERROR")
        .into_iter()
        .filter(|f| f.payload.contains("adapter Bad: "))
        .collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    let error = errors[0];
    assert!(
        error.payload.contains("adapter Bad: the link failed: "),
        "{error:?}"
    );
    assert!(
        error.payload.contains("its nodes count as disconnected"),
        "{error:?}"
    );
    // Within the keep-alive limits: a ping after at most 10 s of quiet, dropped after 20 s without its answer.
    let found = Duration::from_micros(error.timestamp.as_micros());
    assert!(
        found >= Duration::from_secs(10) && found <= Duration::from_secs(32),
        "{found:?}"
    );
    // The request after the drop got the 599 of an unreachable node (its expectation holds).
    assert!(
        !outcome
            .report
            .failures
            .iter()
            .any(|f| f.compiler_style().contains("late")),
        "{:?}",
        outcome.report.failures
    );
    eprintln!(
        "MEASURED keep-alive found the frozen adapter at {found:?}; run took {:?}",
        ran.took
    );
    // The frozen process ignores TERM until it is killed (TERM, then KILL after 5 s).
    assert!(ran.took < Duration::from_secs(45), "{:?}", ran.took);
    ran.left_nothing();
}
