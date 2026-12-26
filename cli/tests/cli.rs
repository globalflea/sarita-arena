// Copyright (c) 2026 the Sarita project authors

//! The command-line tool as a user runs it: exit codes of the guide (chapter 16), strict options, JSON-only stdout,
//! atomic and checked file output, `fmt`'s refusal to drop comments, sweeps that do not depend on the worker count.
//! Ported in part from Swift `RobustnessTests` (durations, CLI options).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

fn tool(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
        .args(args)
        .output()
        .expect("start the tool")
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn scratch(name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let folder = std::env::temp_dir().join(format!("arena-cli-{}-{name}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("scratch folder");
    folder
}

fn write(folder: &Path, name: &str, contents: &str) -> String {
    let path = folder.join(name);
    std::fs::write(&path, contents).expect("write");
    path.display().to_string()
}

const PASSING: &str = r#"scenario "P" { topology { node A: "a"; node B: "b"; } rule R { at 0ms then emit A -> B: "X"; } }"#;
const FAILING: &str = r#"scenario "F" { rule R { at 0ms then assert(false, "boom"); } }"#;

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tests/fixtures")
        .join(name)
        .display()
        .to_string()
}

#[test]
fn help_and_version_exit_0() {
    let help = tool(&["--help"]);
    assert_eq!(code(&help), 0);
    assert!(text(&help.stdout).contains("Exit codes for 'explore'"));
    assert!(text(&help.stdout).contains("'adapter check <command | address>'"));
    let version = tool(&["--version"]);
    assert_eq!(code(&version), 0);
    assert!(text(&version.stdout).starts_with("sarita-arena-runner "));
}

#[test]
fn run_exits_0_passed_1_failed_2_not_loaded() {
    let dir = scratch("codes");
    assert_eq!(code(&tool(&["run", &write(&dir, "p.arena", PASSING)])), 0);
    let failed = tool(&["run", &write(&dir, "f.arena", FAILING), "--seed", "7"]);
    assert_eq!(code(&failed), 1);
    assert!(text(&failed.stdout).contains("Rerun: sarita-arena-runner run "));
    assert!(text(&failed.stdout).trim_end().ends_with("--seed 7"));
    assert_eq!(
        code(&tool(&[
            "run",
            &dir.join("missing.arena").display().to_string()
        ])),
        2
    );
    assert_eq!(
        code(&tool(&["run", &write(&dir, "bad.arena", "scenario {")])),
        2
    );
    // A first argument that is a scenario file means `run`.
    assert_eq!(
        code(&tool(&[&dir.join("p.arena").display().to_string()])),
        0
    );
}

#[test]
fn every_command_rejects_unknown_options_and_missing_values_with_exit_2_naming_the_option() {
    let dir = scratch("options");
    let file = write(&dir, "p.arena", PASSING);
    for (args, option) in [
        (
            vec!["run", file.as_str(), "--max-durration", "5s"],
            "--max-durration",
        ),
        (vec!["explore", file.as_str(), "--bogus"], "--bogus"),
        (
            vec!["sweep", file.as_str(), "--seeds", "1..2", "--filter", "x"],
            "--filter",
        ),
        (vec!["fmt", file.as_str(), "--inplace"], "--inplace"),
        (vec!["replay", file.as_str(), "--out", "x"], "--out"),
    ] {
        let output = tool(&args);
        assert_eq!(code(&output), 2, "{args:?}");
        assert!(text(&output.stderr).contains(option), "{args:?}");
    }
    let missing = tool(&["run", file.as_str(), "--junit", "--seed", "3"]);
    assert_eq!(code(&missing), 2);
    assert!(text(&missing.stderr).contains("--junit"));
    for (option, value) in [
        ("--seed", "abc"),
        ("--max-duration", "1e20s"),
        ("--max-duration", "30"),
        ("--report", "xml"),
    ] {
        let output = tool(&["run", file.as_str(), option, value]);
        assert_eq!(code(&output), 2, "{option} {value}");
        assert!(text(&output.stderr).contains(option));
    }
}

#[test]
fn json_mode_writes_only_the_json_document_on_stdout() {
    let dir = scratch("json");
    let output = tool(&["run", &write(&dir, "f.arena", FAILING), "--report", "json"]);
    assert_eq!(code(&output), 1);
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is one JSON document");
    assert_eq!(value["status"], "FAILED");
    assert!(text(&output.stderr).contains("1. Resolving scenario"));
    let error = tool(&[
        "run",
        &write(&dir, "bad.arena", "scenario {"),
        "--report",
        "json",
    ]);
    assert_eq!(code(&error), 2);
    let value: serde_json::Value =
        serde_json::from_slice(&error.stdout).expect("an error document");
    assert_eq!(value["status"], "ERROR");
}

#[test]
fn an_output_file_that_cannot_be_written_is_exit_2_after_the_report() {
    let dir = scratch("unwritable");
    let file = write(&dir, "p.arena", PASSING);
    let target = dir.join("no/such/folder/trace.jsonl").display().to_string();
    let output = tool(&["run", &file, "--trace", &target]);
    assert_eq!(code(&output), 2);
    assert!(text(&output.stdout).contains("Could not write the trace"));
    let out = dir.join("no/such/cx.json").display().to_string();
    let explore = tool(&[
        "explore",
        &fixture("planted_retry_bug.arena"),
        "--max-duration",
        "5s",
        "--out",
        &out,
    ]);
    assert_eq!(code(&explore), 2);
}

#[test]
fn fmt_refuses_to_rewrite_a_file_with_comments_and_rewrites_one_without() {
    let dir = scratch("fmt");
    let commented = write(
        &dir,
        "c.arena",
        "// keep me\nscenario \"S\" { topology { node A: \"a\"; } }\n",
    );
    let refused = tool(&["fmt", &commented, "--write"]);
    assert_eq!(code(&refused), 1);
    assert!(text(&refused.stdout).contains("Refusing to format"));
    assert!(
        std::fs::read_to_string(&commented)
            .expect("read")
            .starts_with("// keep me")
    );
    let plain = write(&dir, "p.arena", "scenario \"S\" {topology{node A:\"a\";}}");
    let printed = tool(&["fmt", &plain]);
    assert_eq!(code(&printed), 0);
    assert_eq!(code(&tool(&["fmt", &plain, "-w"])), 0);
    let rewritten = std::fs::read_to_string(&plain).expect("read");
    assert_eq!(format!("{rewritten}\n"), text(&printed.stdout));
    // A file that is not there cannot be read: an I/O error.
    assert_eq!(
        code(&tool(&[
            "fmt",
            &dir.join("none.arena").display().to_string()
        ])),
        2
    );
}

#[test]
fn sweeps_check_their_seeds_and_do_not_depend_on_the_worker_count() {
    let dir = scratch("sweep");
    let file = fixture("planted_retry_bug.arena");
    for seeds in ["50..1", "1..18446744073709551615", ",", "a,b"] {
        assert_eq!(
            code(&tool(&["sweep", &file, "--seeds", seeds])),
            2,
            "{seeds}"
        );
    }
    assert_eq!(code(&tool(&["sweep", &file])), 2, "--seeds is required");
    assert_eq!(
        code(&tool(&[
            "sweep",
            &file,
            "--seeds",
            "1..3",
            "--workers",
            "0"
        ])),
        2
    );
    let junit = |n: &str| dir.join(format!("j{n}.xml")).display().to_string();
    let one = tool(&[
        "sweep",
        &file,
        "--seeds",
        "1..12",
        "--workers",
        "1",
        "--junit",
        &junit("1"),
    ]);
    let four = tool(&[
        "sweep",
        &file,
        "--seeds",
        "1..12",
        "--workers",
        "4",
        "--junit",
        &junit("4"),
    ]);
    assert_eq!(code(&one), code(&four));
    let body = |o: &Output| {
        text(&o.stdout)
            .lines()
            .skip(1)
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(body(&one), body(&four));
    assert_eq!(
        std::fs::read(junit("1")).expect("junit"),
        std::fs::read(junit("4")).expect("junit")
    );
}

#[test]
fn folder_runs_without_scenarios_and_bad_counterexamples_are_exit_2() {
    let dir = scratch("folder");
    assert_eq!(code(&tool(&["run", &dir.display().to_string()])), 2);
    let corrupt = write(&dir, "cx.json", "{\"version\": 1");
    assert_eq!(code(&tool(&["replay", &corrupt])), 2);
    let foreign = write(&dir, "v9.json", "{\"version\": 9}");
    let output = tool(&["replay", &foreign]);
    assert_eq!(code(&output), 2);
    assert!(text(&output.stdout).contains("version 9 is not supported"));
    for unsupported in [
        vec!["suite", "x.arena"],
        vec!["contract", "show", "x"],
        vec!["demo"],
    ] {
        assert_eq!(code(&tool(&unsupported)), 2);
    }
    assert_eq!(
        code(&tool(&[
            "explore",
            &fixture("planted_retry_bug.arena"),
            "--max-runs",
            "0"
        ])),
        2
    );
}
