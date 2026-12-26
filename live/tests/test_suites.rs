// Copyright (c) 2026 the Sarita project authors

//! Suites (Swift `SuiteTests`): parsing, patterns, retries and flaky runs, a failing `beforeAll`, the shell-hook
//! rule, `http` hooks without an environment, hooks stopped as a group at their time limit.

// Unix only: signals through nix and kill(2) checks.
// To sort for the Windows test job.
#![cfg(unix)]
// Some tests need a protocol; in builds without it their helpers and imports go unused.
#![cfg_attr(
    not(all(feature = "http", feature = "mqtt")),
    allow(unused_imports, dead_code)
)]

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use sarita_arena::lang::ast::{Hook, HookPhase};
use sarita_arena_live::LiveRuntime;
use sarita_arena_live::suite::files::expand;
use sarita_arena_live::suite::{SuiteError, SuiteFile, SuiteOptions, SuiteResult, run_suite};

use common::{temp_dir, write};

const PASS: &str =
    r#"scenario "Flip" { topology { node A: "a"; } rule Go { at 10ms then expect that 1 == 1; } }"#;
const FAIL: &str =
    r#"scenario "Flip" { topology { node A: "a"; } rule Go { at 10ms then expect that 1 == 2; } }"#;

fn options(root: &Path, retries: Option<u32>, fail_on_flaky: bool) -> SuiteOptions {
    SuiteOptions {
        retries,
        fail_on_flaky,
        project_root: root.to_path_buf(),
        ..SuiteOptions::default()
    }
}

fn run(dir: &Path, options: &SuiteOptions) -> Result<SuiteResult, SuiteError> {
    let suite = SuiteFile::load(&dir.join("suite.arena"))?;
    let runtime = LiveRuntime::new().unwrap();
    run_suite(&suite, options, &runtime, &mut |_| {})
}

#[test]
fn a_suite_file_parses_environment_scenarios_limits_and_hooks() {
    let dir = temp_dir("suite-parse");
    write(
        &dir,
        "suite.arena",
        r#"suite "Orders" {
    environment: "envs/local.arena";
    scenarios: ["live_*.arena", "smoke/basic.arena"];
    timeout: 30s; hookTimeout: 5s; retries: 2; seed: 7;
    beforeAll { shell "./start.sh"; }
    beforeEach { http Service: post "/test/reset" payload { "deep": true } expect 204; http Service: GET "/health"; }
    afterAll { shell "./stop.sh"; }
}"#,
    );
    let suite = SuiteFile::load(&dir.join("suite.arena")).unwrap().suite;
    assert_eq!(suite.name, "Orders");
    assert_eq!(suite.environment.as_deref(), Some("envs/local.arena"));
    assert_eq!(suite.retries, Some(2));
    assert!(suite.has_shell_hooks());
    let each = suite.hooks(HookPhase::BeforeEach);
    assert!(
        matches!(&each[0], Hook::Http { method, status: Some(204), location, .. } if method == "POST" && location.line == 6)
    );
    assert!(suite.hooks(HookPhase::AfterEach).is_empty());
}

#[test]
fn patterns_expand_in_order_with_matches_sorted_and_suites_and_environments_skipped() {
    let dir = temp_dir("suite-expand");
    for (name, text) in [
        ("b.arena", PASS),
        ("a.arena", PASS),
        ("sub/c.arena", PASS),
        ("suite.arena", r#"suite "S" { }"#),
        ("envs/e.arena", r#"environment "e" { }"#),
        ("notes.txt", ""),
    ] {
        write(&dir, name, text);
    }
    let names = |patterns: &[&str]| -> Vec<String> {
        let patterns: Vec<String> = patterns.iter().map(|p| p.to_string()).collect();
        expand(&patterns, &dir)
            .unwrap()
            .iter()
            .map(|p| p.strip_prefix(&dir).unwrap().display().to_string())
            .collect()
    };
    assert_eq!(names(&["*.arena"]), ["a.arena", "b.arena"]);
    assert_eq!(
        names(&["**/*.arena"]),
        ["a.arena", "b.arena", "sub/c.arena"]
    );
    assert_eq!(
        names(&["sub/c.arena", "?.arena"]),
        ["sub/c.arena", "a.arena", "b.arena"]
    );
    assert_eq!(
        expand(&["nope.arena".into()], &dir),
        Err(SuiteError::Missing("nope.arena".into()))
    );
    assert_eq!(
        expand(&["x*.arena".into()], &dir),
        Err(SuiteError::NoMatch("x*.arena".into()))
    );
}

#[test]
fn a_scenario_that_fails_then_passes_on_a_retry_is_flaky_and_passes_unless_fail_on_flaky() {
    let dir = temp_dir("suite-flaky");
    write(&dir, "flip.arena", PASS);
    write(&dir, "pass.txt", PASS);
    write(&dir, "fail.txt", FAIL);
    write(
        &dir,
        "suite.arena",
        r#"suite "Flaky" {
    scenarios: "flip.arena";
    beforeEach { shell "if [ -f tried ]; then cp pass.txt flip.arena; else touch tried; cp fail.txt flip.arena; fi"; }
}"#,
    );
    let once = run(&dir, &options(&dir, None, false)).unwrap();
    assert!(once.entries.len() == 1 && !once.entries[0].report.is_success);
    assert_eq!(once.exit_code(), 1);
    std::fs::remove_file(dir.join("tried")).unwrap();
    let retried = run(&dir, &options(&dir, Some(1), false)).unwrap();
    assert_eq!(
        retried
            .entries
            .iter()
            .map(|e| e.is_flaky())
            .collect::<Vec<_>>(),
        [true]
    );
    assert_eq!(retried.exit_code(), 0);
    assert!(retried.junit().contains("<flakyFailure"));
    assert!(retried.junit().contains("failures=\"0\""));
    std::fs::remove_file(dir.join("tried")).unwrap();
    let strict = run(&dir, &options(&dir, Some(1), true)).unwrap();
    assert_eq!(strict.exit_code(), 1);
    assert!(
        strict
            .junit()
            .contains("<failure message=\"flaky: passed on attempt 2")
    );
}

#[test]
fn a_failing_before_all_runs_no_scenario_still_runs_after_all_and_exits_2() {
    let dir = temp_dir("suite-before-all");
    write(&dir, "a.arena", PASS);
    write(
        &dir,
        "suite.arena",
        r#"suite "Broken" {
    scenarios: "a.arena";
    beforeAll { shell "echo cannot start >&2; exit 3"; }
    afterAll { shell "touch cleaned"; }
}"#,
    );
    let result = run(&dir, &options(&dir, None, false)).unwrap();
    assert_eq!(result.exit_code(), 2);
    assert_eq!(result.setup_failures.len(), 1);
    assert!(
        result.setup_failures[0].contains("exit status 3")
            && result.setup_failures[0].contains("cannot start")
    );
    assert!(
        result.entries[0]
            .report
            .failure_reason
            .as_deref()
            .unwrap_or("")
            .starts_with("not run:")
    );
    assert!(dir.join("cleaned").exists());
}

#[test]
fn shell_hooks_run_only_from_suites_inside_the_project_and_http_hooks_need_an_environment() {
    let dir = temp_dir("suite-guards");
    write(&dir, "a.arena", PASS);
    write(
        &dir,
        "suite.arena",
        r#"suite "S" { scenarios: "a.arena"; afterAll { shell "true"; } }"#,
    );
    let elsewhere = temp_dir("suite-elsewhere");
    assert!(matches!(
        run(&dir, &options(&elsewhere, None, false)),
        Err(SuiteError::ShellOutsideProject { .. })
    ));
    if !cfg!(feature = "http") {
        // A build without HTTP refuses the suite before it starts (test_build_features.rs).
        return;
    }
    let http = temp_dir("suite-http");
    write(&http, "a.arena", PASS);
    write(
        &http,
        "suite.arena",
        r#"suite "S" { scenarios: "a.arena"; beforeEach { http Service: GET "/x"; } }"#,
    );
    let result = run(&http, &options(&http, None, false)).unwrap();
    assert_eq!(result.exit_code(), 1);
    assert!(
        result.entries[0]
            .report
            .failure_reason
            .as_deref()
            .unwrap_or("")
            .contains("http hooks need an environment")
    );
}

#[test]
fn a_hook_still_running_at_its_time_limit_is_stopped_with_its_whole_group() {
    let dir = temp_dir("suite-hook-timeout");
    write(&dir, "a.arena", PASS);
    write(
        &dir,
        "suite.arena",
        r#"suite "Slow" {
    scenarios: "a.arena"; hookTimeout: 500ms;
    beforeAll { shell "sleep 300 & echo $! > child.pid; wait"; }
}"#,
    );
    let started = Instant::now();
    let result = run(&dir, &options(&dir, None, false)).unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(result.exit_code(), 2);
    assert!(
        result.setup_failures[0].contains("still running after 00:00:00.500 (stopped)"),
        "{:?}",
        result.setup_failures
    );
    let child: i32 = std::fs::read_to_string(dir.join("child.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let alive = common::running(child);
    if alive {
        let _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(child),
            nix::sys::signal::Signal::SIGKILL,
        );
    }
    assert!(!alive, "the hook's background child was left running");
}
