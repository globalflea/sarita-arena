// Copyright (c) 2026 the Sarita project authors

//! `run --env` and `suite` at the command line: strict options, exit codes, output and JUnit of a virtual suite.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn tool(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("arena-live-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const PASS: &str =
    r#"scenario "P" { topology { node A: "a"; } rule Go { at 10ms then expect that 1 == 1; } }"#;
#[cfg(feature = "live")]
const FAIL: &str =
    r#"scenario "F" { topology { node A: "a"; } rule Go { at 10ms then expect that 1 == 2; } }"#;

#[test]
fn suite_and_run_env_reject_unknown_options_and_bad_values() {
    let dir = scratch("options");
    std::fs::write(dir.join("p.arena"), PASS).unwrap();
    std::fs::write(
        dir.join("suite.arena"),
        r#"suite "S" { scenarios: "p.arena"; }"#,
    )
    .unwrap();
    for args in [
        vec!["suite", "suite.arena", "--bogus"],
        vec!["suite", "suite.arena", "--retries", "x"],
        vec!["suite", "suite.arena", "--seed"],
        vec!["suite", "suite.arena", "--max-duration", "forever"],
        vec!["suite"],
        vec!["run", "p.arena", "--env", "missing.arena"],
        vec!["demo"],
    ] {
        assert_eq!(tool(&args, &dir).status.code(), Some(2), "{args:?}");
    }
}

#[test]
#[cfg(feature = "live")]
fn a_virtual_suite_reports_its_scenarios_and_writes_junit_with_exit_1_on_a_failure() {
    let dir = scratch("virtual");
    std::fs::write(dir.join("a.arena"), PASS).unwrap();
    std::fs::write(dir.join("b.arena"), FAIL).unwrap();
    std::fs::write(
        dir.join("suite.arena"),
        r#"suite "Both" { scenarios: "*.arena"; afterAll { shell "echo bye"; } }"#,
    )
    .unwrap();
    let output = tool(&["suite", "suite.arena", "--junit", "out.xml"], &dir);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.starts_with("🏟️ Sarita Arena suite 'Both'\n"),
        "{stdout}"
    );
    assert!(
        stdout.contains("▶ a.arena\n   ✅ passed\n▶ b.arena\n"),
        "{stdout}"
    );
    assert!(stdout.contains("     │ bye"), "{stdout}");
    assert!(
        stdout.contains("📊 2 scenarios: 1 passed, 0 flaky, 1 failed"),
        "{stdout}"
    );
    let junit = std::fs::read_to_string(dir.join("out.xml")).unwrap();
    assert!(
        junit.contains("<testsuites name=\"Both\" tests=\"2\" failures=\"1\">"),
        "{junit}"
    );
}

#[test]
fn explore_refuses_an_environment_that_binds_live_nodes() {
    let dir = scratch("explore");
    std::fs::write(dir.join("p.arena"), PASS).unwrap();
    std::fs::write(
        dir.join("env.arena"),
        r#"environment "e" { uut A { protocol: "http"; url: "http://127.0.0.1:1"; } }"#,
    )
    .unwrap();
    let output = tool(&["explore", "p.arena", "--env", "env.arena"], &dir);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stdout).contains(
        "exploration runs in virtual time only; the environment binds live nodes: uut A"
    ));
}
