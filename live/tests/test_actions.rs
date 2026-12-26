// Copyright (c) 2026 the Sarita project authors

//! A scenario's `shell` actions against real processes: a script run at 3 s whose JSON a
//! later check reads; a script over its limit is a `hook` failure and its whole process group (a child included)
//! is ended; reading a result too early fails with the message; a run that ends while a command runs ends its group
//! and records `ACTION_STOPPED`; a non-zero exit is not a failure and the command runs in the scenario's folder; the
//! directory rule. Commands run only from files inside the current directory, so this binary moves into a folder
//! of its own once, before any test runs in it.

// Unix only: kills leftover processes with nix.
// To sort for the Windows test job.
#![cfg(unix)]
#![cfg(feature = "http")]

mod common;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use common::{environment, failures, millis, plan, running, temp_dir, write};
use sarita_arena::report::FailureKind;
use sarita_arena::run::RunOutcome;
use sarita_arena_live::{LiveRuntime, LiveSettings, ReservedPorts, run_live};

fn root() -> &'static PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = temp_dir("actions");
        std::env::set_current_dir(&root).unwrap();
        root
    })
}

/// A folder of its own under the root.
fn folder(label: &str) -> PathBuf {
    let dir = root().join(format!("{label}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const ENV: &str = r#"environment "actions" { }"#;

fn live(
    dir: &Path,
    scenario: &str,
    max_ms: u64,
) -> Result<RunOutcome, sarita_arena_live::LiveError> {
    let plan = plan(dir, scenario);
    let env = environment(dir, ENV);
    let reserved = ReservedPorts::reserve(&env).unwrap();
    let runtime = LiveRuntime::new().unwrap();
    let settings = LiveSettings {
        seed: 42,
        max_duration: millis(max_ms),
    };
    run_live(&runtime, &plan, &env, settings, None, &reserved, &mut |l| {
        eprintln!("{l}")
    })
}

fn frames(outcome: &RunOutcome, kind: &str) -> Vec<(String, String)> {
    outcome
        .frames
        .iter()
        .filter(|f| f.event_type == kind)
        .map(|f| (f.timestamp.clock_string(), f.payload.clone()))
        .collect()
}

/// The pid written to `dir/name`, waiting up to 2 s for it.
fn pid(dir: &Path, name: &str) -> i32 {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Ok(text) = std::fs::read_to_string(dir.join(name))
            && let Ok(pid) = text.trim().parse()
        {
            return pid;
        }
        assert!(Instant::now() < deadline, "no {name}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Whether `pid` is gone within 3 s; kills it if not, so that no test leaves a process behind.
fn gone(pid: i32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(3);
    while running(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let left = running(pid);
    if left {
        let _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid),
            nix::sys::signal::Signal::SIGKILL,
        );
    }
    !left
}

#[test]
fn a_script_run_at_3s_gives_json_that_a_later_check_reads() {
    let dir = folder("json");
    write(&dir, "rows.sh", "echo '{\"count\": 1}'\n");
    let scenario = r#"scenario "Rows" {
    topology { node Service: "server"; }
    rule Rows { at 3s then shell "sh rows.sh" timeout 5s as rows; }
    rule Check { at 4s then require that rows.exit == 0 && rows.json.count == 1; }
}"#;
    let outcome = live(&dir, scenario, 4500).unwrap();
    assert!(
        outcome.report.failures.is_empty(),
        "{:?}",
        failures(&outcome)
    );
    let started = frames(&outcome, "ACTION_STARTED");
    assert!(started[0].0.starts_with("00:00:03."), "{started:?}");
    let done = frames(&outcome, "ACTION_DONE");
    assert_eq!(done.len(), 1, "{done:?}");
    assert!(
        done[0].1.starts_with(
            r#"{"exit":0,"kind":"shell","name":"rows","output":"{\"count\": 1}\n","took":"#
        ),
        "{done:?}"
    );
}

#[test]
fn a_script_over_its_limit_fails_the_scenario_and_its_group_with_a_child_is_ended() {
    let dir = folder("overrun");
    write(
        &dir,
        "slow.sh",
        "sleep 30 &\necho $! > child.pid\necho $$ > parent.pid\nsleep 30\n",
    );
    let scenario = r#"scenario "Slow" {
    topology { node Service: "server"; }
    rule Slow { at 500ms then shell "sh slow.sh" timeout 1s as slow; }
}"#;
    let began = Instant::now();
    let outcome = live(&dir, scenario, 4000).unwrap();
    let (parent, child) = (pid(&dir, "parent.pid"), pid(&dir, "child.pid"));
    let (parent_gone, child_gone) = (gone(parent), gone(child));
    assert!(
        parent_gone && child_gone,
        "parent {parent} or child {child} left running"
    );
    assert!(began.elapsed() < Duration::from_secs(15));
    assert_eq!(outcome.report.failures.len(), 1, "{:?}", failures(&outcome));
    let failure = &outcome.report.failures[0];
    assert_eq!(failure.kind, FailureKind::Hook);
    assert_eq!(
        failure.message,
        "shell action 'slow' failed: still running after 00:00:01.000 (stopped)"
    );
    let done = frames(&outcome, "ACTION_DONE");
    assert!(
        done[0]
            .1
            .contains(r#""stopped":"still running after 00:00:01.000 (stopped)""#),
        "{done:?}"
    );
}

#[test]
fn reading_too_early_fails_and_a_command_still_running_at_the_end_is_stopped() {
    let dir = folder("early");
    write(&dir, "long.sh", "echo $$ > long.pid\nsleep 30\n");
    let scenario = r#"scenario "Long" {
    topology { node Service: "server"; }
    rule Long { at 200ms then shell "sh long.sh" timeout 20s as long; }
    rule Early { at 1s then expect that long.exit == 0; }
}"#;
    let began = Instant::now();
    let outcome = live(&dir, scenario, 2000).unwrap();
    let long = pid(&dir, "long.pid");
    assert!(gone(long), "{long} left running");
    assert!(began.elapsed() < Duration::from_secs(15));
    let messages: Vec<&str> = outcome
        .report
        .failures
        .iter()
        .map(|f| f.message.as_str())
        .collect();
    let at = dir.join("scenario.arena").display().to_string();
    assert_eq!(
        messages,
        [format!(
            "expect that (long.exit == 0): 'long' has no value yet: the shell action at {at}:3:31 has not finished"
        )]
    );
    assert_eq!(
        frames(&outcome, "ACTION_STOPPED")[0].1,
        r#"{"kind":"shell","name":"long","reason":"still running when the run ended: its process group is ended"}"#
    );
}

#[test]
fn a_non_zero_exit_is_not_a_failure_and_the_command_runs_in_the_scenarios_folder() {
    let dir = folder("exit");
    let scenario = r#"scenario "Exit" {
    topology { node Service: "server"; }
    rule Place { at 100ms then shell "pwd; exit 3" timeout 2s as place; }
    rule Check { at 1s then require that place.exit == 3 && place.truncated == false; }
}"#;
    let outcome = live(&dir, scenario, 1500).unwrap();
    assert!(
        outcome.report.failures.is_empty(),
        "{:?}",
        failures(&outcome)
    );
    let done = frames(&outcome, "ACTION_DONE");
    let name = dir.file_name().unwrap().to_string_lossy().into_owned();
    assert!(done[0].1.contains(&name), "{done:?}");
}

#[test]
fn a_scenario_outside_the_current_directory_cannot_run_shell_actions() {
    let _ = root();
    let outside = temp_dir("actions-outside");
    let scenario = r#"scenario "Out" {
    topology { node Service: "server"; }
    rule Run { at 100ms then shell "true" timeout 1s as run; }
}"#;
    let error = live(&outside, scenario, 500)
        .expect_err("refused")
        .to_string();
    let top = std::fs::canonicalize(root()).unwrap();
    assert_eq!(
        error,
        format!(
            "{}:3:30: shell action 'run': a shell action runs a command, so (as suite shell hooks) only from scenario \
             and environment files inside the current directory {}",
            outside.join("scenario.arena").display(),
            top.display()
        )
    );
    let _ = std::fs::remove_dir_all(outside);
}
