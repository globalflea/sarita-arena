// Copyright (c) 2026 the Sarita project authors

//! A scenario with `shell` or `http` actions runs only against an environment: `run` without
//! `--env`, `sweep`, `explore` and `replay` refuse it with exit code 2 and a message naming the first such action;
//! `run <folder>` reports it as a failed scenario; `fmt` formats it. Builds without `live` or `http` refuse it with
//! the usual "not in this build" message.

use std::path::{Path, PathBuf};
use std::process::Command;

const ACTIONS: &str = r#"scenario "Act" {
    topology { node Service: "server"; }
    rule Rows { at 1s then shell "echo '{\"count\": 1}'" timeout 2s as rows; }
    rule Check { at 2s then require that rows.json.count == 1; }
}
"#;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("arena-live-only-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("act.arena"), ACTIONS).unwrap();
    dir
}

fn tool(args: &[&str], dir: &Path) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

const AT: &str = "act.arena:3:28: shell action 'rows' runs only in a live run (run --env); ";

#[test]
fn run_sweep_and_explore_refuse_a_scenario_with_actions_and_fmt_formats_it() {
    let dir = scratch("cmds");
    let (code, out) = tool(&["run", "act.arena"], &dir);
    assert_eq!(code, Some(2), "{out}");
    assert!(out.contains("❌ Scenario Execution Error: "), "{out}");
    assert!(
        out.contains(&format!("{AT}a run without --env cannot run it")),
        "{out}"
    );
    let (code, out) = tool(&["sweep", "act.arena", "--seeds", "1..3"], &dir);
    assert_eq!(code, Some(2), "{out}");
    assert!(out.contains(&format!("{AT}sweep cannot run it")), "{out}");
    let (code, out) = tool(&["explore", "act.arena"], &dir);
    assert_eq!(code, Some(2), "{out}");
    assert!(out.contains("❌ Exploration error: "), "{out}");
    assert!(
        out.contains(&format!("{AT}exploration and replay cannot run it")),
        "{out}"
    );
    let (code, out) = tool(&["fmt", "act.arena"], &dir);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains("shell \"echo '{\\\"count\\\": 1}'\" timeout 2s as rows;"),
        "{out}"
    );
}

#[test]
fn a_folder_run_reports_a_scenario_with_actions_as_failed() {
    let dir = scratch("folder");
    std::fs::write(
        dir.join("plain.arena"),
        r#"scenario "P" { topology { node A: "a"; } rule Go { at 10ms then expect that 1 == 1; } }"#,
    )
    .unwrap();
    let (code, out) = tool(&["run", "."], &dir);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("✅ plain.arena"), "{out}");
    assert!(
        out.contains("❌ act.arena: ") && out.contains("a virtual run cannot run it"),
        "{out}"
    );
}

#[test]
fn replay_refuses_a_counterexample_whose_scenario_now_has_actions() {
    let dir = scratch("replay");
    let lossy = r#"scenario "Loss" {
    topology { node A: "a"; node B: "b"; link A <-> B [latency: 5ms, loss: 0.01]; }
    rule Go { at 10ms then emit A -> B: "PING"; expect delivery A -> B: "PING" within 1s; }
}
"#;
    std::fs::write(dir.join("loss.arena"), lossy).unwrap();
    let (code, out) = tool(&["explore", "loss.arena", "--max-duration", "2s"], &dir);
    assert_eq!(code, Some(1), "{out}");
    let with_action = lossy.replace(
        "rule Go {",
        "rule Rows { at 1s then shell \"true\" timeout 1s as rows; }\n    rule Go {",
    );
    std::fs::write(dir.join("loss.arena"), with_action).unwrap();
    let (code, out) = tool(&["replay", "counterexample.json"], &dir);
    assert_eq!(code, Some(2), "{out}");
    assert!(
        out.contains("shell action 'rows' runs only in a live run (run --env); exploration and replay cannot run it"),
        "{out}"
    );
}

#[test]
#[cfg(not(feature = "live"))]
fn a_virtual_only_build_refuses_the_environment_a_scenario_with_actions_needs() {
    let dir = scratch("virtual");
    std::fs::write(dir.join("env.arena"), r#"environment "e" { }"#).unwrap();
    let (code, out) = tool(&["run", "act.arena", "--env", "env.arena"], &dir);
    assert_eq!(code, Some(2), "{out}");
    assert!(
        out.contains("--env needs live runs, which are not in this build of sarita-arena-runner (built without the Cargo feature `live`)"),
        "{out}"
    );
}

#[test]
#[cfg(all(feature = "live", not(feature = "http")))]
fn a_build_without_http_refuses_an_http_action() {
    let dir = scratch("no-http");
    std::fs::write(
        dir.join("call.arena"),
        r#"scenario "Call" { topology { node S: "s"; } rule C { at 1s then http GET "http://127.0.0.1:9/x" timeout 1s as call; } }"#,
    )
    .unwrap();
    std::fs::write(dir.join("env.arena"), r#"environment "e" { }"#).unwrap();
    let (code, out) = tool(&["run", "call.arena", "--env", "env.arena"], &dir);
    assert_eq!(code, Some(2), "{out}");
    assert!(
        out.contains(": http action 'call' needs HTTP, which is not in this build of sarita-arena-runner (built without the Cargo feature `http`)"),
        "{out}"
    );
}
