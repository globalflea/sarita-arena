// Copyright (c) 2026 the Sarita project authors

//! Starting and stopping a UUT process (Swift `UUTProcessTests`). No ports: `ready` is unset or points at a closed
//! port.

// Unix only: signals and process groups through nix.
// To sort for the Windows test job.
#![cfg(unix)]
// Some tests need a protocol; in builds without it their helpers and imports go unused.
#![cfg_attr(
    not(all(feature = "http", feature = "mqtt")),
    allow(unused_imports, dead_code)
)]

mod common;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use sarita_arena_live::process::UutProcess;
use sarita_arena_live::{LiveError, LiveRuntime, UutSpec};

fn spec(start: &str, ready: Option<(&str, &str)>) -> UutSpec {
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
        ready: ready.map(|(m, p)| (m.into(), p.into())),
        ready_timeout: Duration::from_secs(5),
        reset: None,
        events_path: "/events".into(),
        capture_logs: false,
        tls: None,
        control: Default::default(),
    }
}

fn alive(pid: i32) -> bool {
    common::running(pid)
}

/// Whether `pid` is gone (exited), polling up to 3 s.
fn gone(pid: i32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn child_pid(uut: &UutProcess) -> i32 {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        for line in uut.last_output() {
            if let Some(pid) = line.strip_prefix("child ").and_then(|p| p.parse().ok()) {
                return pid;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("the command did not print its child's pid");
}

#[test]
fn stop_ends_the_uuts_children_too_whether_the_uut_waits_for_them_or_has_already_exited() {
    for script in [
        "sleep 300 & echo child $!; wait",
        "sleep 300 & echo child $!",
    ] {
        let runtime = LiveRuntime::new().unwrap();
        let mut uut = UutProcess::new(spec(&format!("/bin/sh -c '{script}'"), None), None);
        runtime.block_on(async { uut.start() }).unwrap();
        let parent = uut.pid().unwrap();
        let child = child_pid(&uut);
        assert!(alive(child), "{script}: the child runs before stop");
        runtime.block_on(uut.stop());
        let (parent_gone, child_gone) = (gone(parent), gone(child));
        if !child_gone {
            let _ = kill(Pid::from_raw(child), Signal::SIGKILL);
        }
        assert!(parent_gone && child_gone, "{script}");
        assert!(!uut.is_reading_output());
    }
}

#[test]
fn a_uut_that_exits_at_once_keeps_its_last_lines_and_is_reaped() {
    let runtime = LiveRuntime::new().unwrap();
    let mut uut = UutProcess::new(
        spec(
            r#"/bin/sh -c "printf 'one\ntwo\nlast without newline'; exit 3""#,
            None,
        ),
        None,
    );
    runtime.block_on(async { uut.start() }).unwrap();
    let pid = uut.pid().unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while uut.is_reading_output() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        !uut.is_reading_output(),
        "the reader ends at end of file, without stop"
    );
    assert_eq!(uut.last_output(), ["one", "two", "last without newline"]);
    assert!(gone(pid));
    assert_eq!(uut.exit_status(), Some(3));
    runtime.block_on(uut.stop());
    runtime.block_on(uut.stop());
    assert_eq!(uut.last_output(), ["one", "two", "last without newline"]);
}

#[test]
#[cfg(feature = "http")]
fn waiting_for_a_uut_that_exited_reports_its_status_and_last_output() {
    let runtime = LiveRuntime::new().unwrap();
    let mut uut = UutProcess::new(
        spec(
            "/bin/sh -c 'echo cannot bind; exit 7'",
            Some(("GET", "/health")),
        ),
        None,
    );
    let probe = reqwest_probe();
    let result = runtime.block_on(async {
        uut.start()?;
        uut.wait_until_ready(&probe).await
    });
    let Err(error @ LiveError::NotReady(..)) = result else {
        panic!("expected not ready, got {result:?}");
    };
    let text = error.to_string();
    assert!(text.contains("exited with status 7"), "{text}");
    assert!(text.contains("cannot bind"), "{text}");
    runtime.block_on(uut.stop());
}

#[test]
#[cfg(feature = "http")]
fn a_command_that_does_not_exist_is_reported_as_an_exit_with_its_shell_message() {
    let runtime = LiveRuntime::new().unwrap();
    let mut uut = UutProcess::new(
        spec("no-such-command-arena-test", Some(("GET", "/health"))),
        None,
    );
    let probe = reqwest_probe();
    let started = Instant::now();
    let result = runtime.block_on(async {
        uut.start()?;
        uut.wait_until_ready(&probe).await
    });
    let text = result.unwrap_err().to_string();
    assert!(text.contains("exited with status 127"), "{text}");
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[test]
fn stop_can_be_called_twice_and_drop_kills_a_process_that_was_not_stopped() {
    let runtime = LiveRuntime::new().unwrap();
    let mut uut = UutProcess::new(spec("sleep 300", None), None);
    runtime.block_on(async { uut.start() }).unwrap();
    let pid = uut.pid().unwrap();
    runtime.block_on(uut.stop());
    runtime.block_on(uut.stop());
    assert!(gone(pid));
    let mut dropped = UutProcess::new(spec("sleep 300", None), None);
    runtime.block_on(async { dropped.start() }).unwrap();
    let pid = dropped.pid().unwrap();
    drop(dropped);
    assert!(gone(pid));
}

/// `sleep` does not touch its signal mask and is `exec`ed by the shell, so it ends at once only if the SIGTERM
/// reaches it unblocked; otherwise only the SIGKILL 5 s later ends it (the Swift tool's Linux defect).
#[test]
fn stops_sigterm_reaches_the_uut_itself_before_the_sigkill_5_s_later() {
    let runtime = LiveRuntime::new().unwrap();
    let mut uut = UutProcess::new(spec("sleep 300", None), None);
    runtime.block_on(async { uut.start() }).unwrap();
    let pid = uut.pid().unwrap();
    let started = Instant::now();
    runtime.block_on(uut.stop());
    let took = started.elapsed();
    assert!(took < Duration::from_secs(4), "stop took {took:?}");
    assert!(gone(pid));
}

#[test]
fn a_never_started_uut_can_be_stopped() {
    let runtime = LiveRuntime::new().unwrap();
    let mut uut = UutProcess::new(spec("sleep 300", None), None);
    runtime.block_on(uut.stop());
    assert_eq!(uut.pid(), None);
}

#[test]
fn a_uut_printing_megabytes_and_binary_output_is_read_to_the_end() {
    let runtime = LiveRuntime::new().unwrap();
    let script = "head -c 3000000 /dev/urandom; yes line | head -n 200000; printf 'done'";
    let mut uut = UutProcess::new(spec(&format!("/bin/sh -c \"{script}\""), None), None);
    runtime.block_on(async { uut.start() }).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while uut.is_reading_output() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!uut.is_reading_output());
    assert_eq!(uut.last_output().last().map(String::as_str), Some("done"));
    runtime.block_on(uut.stop());
}

#[cfg(feature = "http")]
fn reqwest_probe() -> reqwest::Client {
    reqwest::Client::builder()
        .pool_max_idle_per_host(0)
        .no_proxy()
        .build()
        .unwrap()
}
