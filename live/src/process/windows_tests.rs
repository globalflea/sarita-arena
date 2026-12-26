// Copyright (c) 2026 the Sarita project authors

//! The Windows process layer: the shell, the exit code, the Job Object, the stop
//! paths and the output pipe. Windows only; they type-check on every `--all-targets` build for Windows and run in a
//! Windows test job.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use super::group::{
    KillTarget, SENT_ASK_THEN_KILL, SENT_KILL, SENT_KILL_UNASKED, exit_marker, exit_signal,
};
use super::{UutProcess, spawn};
use crate::{LiveRuntime, UutSpec};

/// The exit code of a program the runner terminated, as `ExitStatus::code` gives it.
fn terminated_code() -> i32 {
    i32::from_ne_bytes(super::group::windows_terminated_exit_code().to_ne_bytes())
}

fn spec(start: &str) -> UutSpec {
    UutSpec {
        name: "Probe".into(),
        url: "http://127.0.0.1:9".into(),
        protocol: "http".into(),
        via: None,
        described: None,
        listen: None,
        receiver: None,
        capture_bytes: false,
        start: Some(start.into()),
        cwd: None,
        env: BTreeMap::new(),
        ready: None,
        ready_timeout: Duration::from_secs(5),
        reset: None,
        events_path: "/events".into(),
        capture_logs: false,
        tls: None,
        control: Default::default(),
    }
}

/// Polls `done` every 20 ms for at most `limit`.
fn within(limit: Duration, done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    done()
}

#[test]
fn a_command_runs_through_cmd_and_its_exit_code_is_read() {
    let status = spawn::shell("exit 3", false).status().unwrap();
    assert_eq!(status.code(), Some(3));
    assert_eq!(exit_signal(&status), None);
    // A command line with quotes and spaces is passed to cmd as written.
    let status = spawn::shell("if \"a b\"==\"a b\" (exit 0) else (exit 1)", false)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(0));
}

#[test]
fn a_killed_job_ends_at_once_with_the_runners_exit_code_and_marker() {
    let mut child = spawn::shell("ping -n 30 127.0.0.1", false)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let target = KillTarget::of_owned(i32::try_from(child.id()).unwrap());
    assert!(target.is_alive());
    target.kill();
    assert!(within(Duration::from_secs(2), || !target.is_alive()));
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(terminated_code()));
    assert_eq!(
        exit_marker(status.code(), exit_signal(&status)).as_deref(),
        Some("terminated by runner")
    );
    assert_eq!(exit_marker(Some(0), None), None);
}

#[test]
fn a_crash_terminates_the_uut_and_everything_in_its_job() {
    let runtime = LiveRuntime::new().unwrap();
    let mut uut = UutProcess::new(spec("ping -n 30 127.0.0.1"), None);
    runtime.block_on(async { uut.start() }).unwrap();
    assert!(uut.pid().is_some());
    let stopped = runtime.block_on(uut.stop_with(true));
    assert_eq!(stopped.sent, SENT_KILL);
    let ended = stopped.ended.expect("the crash is seen within its limit");
    assert_eq!(ended.code, Some(terminated_code()));
    assert_eq!(ended.signal, None);
    assert_eq!(ended.signal_name().as_deref(), Some("terminated by runner"));
    assert!(!uut.is_held());
}

#[test]
fn a_graceful_stop_of_a_program_that_ignores_ctrl_break_ends_in_termination() {
    // ping prints its statistics on Ctrl-Break and goes on; without a shared console nothing can be sent at all.
    let runtime = LiveRuntime::new().unwrap();
    let mut uut = UutProcess::new(spec("ping -n 30 127.0.0.1"), None);
    runtime.block_on(async { uut.start() }).unwrap();
    let stopped = runtime.block_on(uut.stop_with(false));
    assert!(
        stopped.sent == SENT_ASK_THEN_KILL || stopped.sent == SENT_KILL_UNASKED,
        "{}",
        stopped.sent
    );
    let ended = stopped
        .ended
        .expect("the termination is seen within its limit");
    assert_eq!(ended.code, Some(terminated_code()));
    assert!(stopped.took < Duration::from_secs(8));
}

#[test]
fn a_uuts_output_is_read_through_the_pipe_thread_to_its_end() {
    let runtime = LiveRuntime::new().unwrap();
    let mut uut = UutProcess::new(spec("echo first & echo last"), None);
    runtime.block_on(async { uut.start() }).unwrap();
    assert!(within(Duration::from_secs(5), || uut.ended().is_some()));
    runtime.block_on(uut.output_ended(Duration::from_secs(2)));
    let lines: Vec<String> = uut
        .last_output()
        .iter()
        .map(|l| l.trim_end().to_owned())
        .collect();
    assert_eq!(lines, ["first", "last"]);
    assert_eq!(uut.exit_status(), Some(0));
    runtime.block_on(uut.stop());
}
