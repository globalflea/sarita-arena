// Copyright (c) 2026 the Sarita project authors

//! The command line of builds without some Cargo features: a virtual-only build (no `live`) refuses `run --env`
//! and `suite`; a build without `http`, `mqtt` or `adapter` refuses an environment that needs it (and without
//! `adapter`, `--adapter-log`); a build without `serve` refuses `serve`. Always exit code 2, with a
//! message naming what is missing and the feature. Each test runs only in the builds it is about.

#![cfg_attr(
    all(feature = "http", feature = "mqtt", feature = "adapter"),
    allow(dead_code)
)]

use std::path::{Path, PathBuf};
use std::process::Command;

const PASS: &str =
    r#"scenario "P" { topology { node A: "a"; } rule Go { at 10ms then expect that 1 == 1; } }"#;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("arena-features-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("p.arena"), PASS).unwrap();
    dir
}

/// Exit code and standard output of the tool in `dir`.
fn tool(args: &[&str], dir: &Path) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    (output.status.code(), stdout)
}

/// `run p.arena --env env.arena` with `env_text`.
fn run_env(label: &str, env_text: &str) -> (Option<i32>, String) {
    let dir = scratch(label);
    std::fs::write(dir.join("env.arena"), env_text).unwrap();
    tool(&["run", "p.arena", "--env", "env.arena"], &dir)
}

#[test]
#[cfg(not(feature = "live"))]
fn a_virtual_only_build_refuses_live_runs_and_suites_with_exit_2() {
    let tail = "live runs, which are not in this build of sarita-arena-runner (built without the Cargo feature `live`)";
    let (code, stdout) = run_env("virtual", r#"environment "e" { }"#);
    assert_eq!(code, Some(2), "{stdout}");
    assert!(
        stdout.contains(&format!("❌ Scenario Execution Error: --env needs {tail}")),
        "{stdout}"
    );
    let dir = scratch("virtual-suite");
    std::fs::write(
        dir.join("s.arena"),
        r#"suite "S" { scenarios: "p.arena"; }"#,
    )
    .unwrap();
    let (code, stdout) = tool(&["suite", "s.arena"], &dir);
    assert_eq!(code, Some(2), "{stdout}");
    assert_eq!(stdout, format!("❌ Suite error: suites need {tail}\n"));
    // Virtual runs are unaffected.
    assert_eq!(tool(&["run", "p.arena"], &dir).0, Some(0));
}

#[test]
#[cfg(all(feature = "live", not(feature = "http")))]
fn a_build_without_http_refuses_an_http_mock_with_exit_2() {
    let (code, stdout) = run_env(
        "no-http",
        r#"environment "e" { mock Dev { protocol: "http"; listen: "127.0.0.1:0"; } }"#,
    );
    assert_eq!(code, Some(2), "{stdout}");
    assert!(stdout.contains("❌ Scenario Execution Error: "), "{stdout}");
    assert!(stdout.contains(
        ": mock Dev needs HTTP, which is not in this build of sarita-arena-runner (built without the Cargo feature `http`)"
    ), "{stdout}");
}

#[test]
#[cfg(all(feature = "live", not(feature = "mqtt")))]
fn a_build_without_mqtt_refuses_an_mqtt_mock_with_exit_2() {
    let (code, stdout) = run_env(
        "no-mqtt",
        r#"environment "e" { mock Dev { protocol: "mqtt"; url: "mqtt://127.0.0.1:1883"; } }"#,
    );
    assert_eq!(code, Some(2), "{stdout}");
    assert!(stdout.contains(
        ": mock Dev needs MQTT, which is not in this build of sarita-arena-runner (built without the Cargo feature `mqtt`)"
    ), "{stdout}");
}

#[test]
#[cfg(all(feature = "live", not(feature = "adapter")))]
fn a_build_without_adapter_refuses_an_adapter_block_a_node_bound_to_one_and_the_adapter_log_with_exit_2()
 {
    let tail = "needs adapter links, which is not in this build of sarita-arena-runner (built without the Cargo feature `adapter`)";
    for (env_text, subject) in [
        (
            r#"environment "e" { adapter Plc { start: "plc-adapter"; } }"#,
            "1:19: adapter Plc",
        ),
        (
            r#"environment "e" { uut A { protocol: "Plc"; } adapter Plc { start: "plc-adapter"; } }"#,
            "1:27: uut A (its `protocol`)",
        ),
    ] {
        let (code, stdout) = run_env("no-adapter", env_text);
        assert_eq!(code, Some(2), "{stdout}");
        assert!(
            stdout.contains(&format!("env.arena:{subject} {tail}")),
            "{stdout}"
        );
    }
    let dir = scratch("no-adapter-log");
    std::fs::write(dir.join("env.arena"), r#"environment "e" { }"#).unwrap();
    let (code, stdout) = tool(
        &[
            "run",
            "p.arena",
            "--env",
            "env.arena",
            "--adapter-log",
            "a.log",
        ],
        &dir,
    );
    assert_eq!(code, Some(2), "{stdout}");
    assert!(
        stdout.contains(&format!(
            "❌ Scenario Execution Error: --adapter-log {tail}"
        )),
        "{stdout}"
    );
    assert!(!dir.join("a.log").exists());
}

#[test]
#[cfg(not(all(feature = "http", feature = "mqtt")))]
fn protocols_lists_only_the_protocols_of_the_build() {
    let dir = scratch("protocols");
    let (code, stdout) = tool(&["protocols"], &dir);
    if cfg!(not(feature = "live")) {
        assert_eq!((code, stdout.as_str()), (Some(2), ""));
        return;
    }
    assert_eq!(code, Some(0), "{stdout}");
    for (name, built) in [
        ("http", cfg!(feature = "http")),
        ("mqtt", cfg!(feature = "mqtt")),
    ] {
        let listed = stdout.contains(&format!("{name}: built in"));
        assert_eq!(listed, built, "{name} in:\n{stdout}");
    }
}

#[test]
#[cfg(all(feature = "live", not(feature = "mqtt")))]
fn naming_a_protocol_that_the_build_lacks_is_refused_with_exit_2() {
    let (code, stdout) = run_env(
        "named-mqtt",
        r#"environment "e" { uut Dev { url: "http://127.0.0.1:9"; protocol: "mqtt"; } }"#,
    );
    assert_eq!(code, Some(2), "{stdout}");
    assert!(stdout.contains(
        "env.arena:1:56: uut Dev (its `protocol`) needs MQTT, which is not in this build of sarita-arena-runner (built without the Cargo feature `mqtt`)"
    ), "{stdout}");
}

#[test]
#[cfg(not(feature = "serve"))]
fn a_build_without_serve_refuses_serve_with_exit_2() {
    let dir = scratch("no-serve");
    let output = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
        .args(["serve", "--listen", "127.0.0.1:0"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert_eq!(
        stderr,
        "❌ serve needs serve mode, which is not in this build of sarita-arena-runner (built without the Cargo feature `serve`)\n"
    );
    // Unknown options are still usage errors.
    let output = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
        .args(["serve", "--nothing"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}
