// Copyright (c) 2026 the Sarita project authors

//! Arena interrupted (SIGINT) while a process the scenario restarted is still becoming ready: the runner dies of the
//! signal and neither the first process nor the restarted one is left running.

#![cfg(feature = "http")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("arena-restart-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn node_available() -> bool {
    std::env::var("PATH")
        .unwrap_or_default()
        .split(':')
        .any(|dir| Path::new(dir).join("node").is_file())
}

/// Whether `pid` runs (on Linux a zombie does not count: where PID 1 does not reap, an orphan stays one).
fn running(pid: &str) -> bool {
    if cfg!(target_os = "linux") {
        return std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| s.rsplit_once(')').map(|(_, r)| r.trim_start().to_owned()))
            .is_some_and(|rest| !rest.starts_with('Z') && !rest.starts_with('X'));
    }
    Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn starts(state: &Path) -> Vec<String> {
    std::fs::read_to_string(state)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.strip_prefix("start ").map(str::to_owned))
        .collect()
}

#[test]
fn an_interrupt_during_a_restart_leaves_no_process_behind() {
    if !node_available() {
        eprintln!("skipped: node is not installed");
        return;
    }
    let dir = scratch("interrupt");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/scenarios/live/restart");
    for file in ["service.mjs", "panel.grl"] {
        std::fs::copy(source.join(file), dir.join(file)).unwrap();
    }
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let state = dir.join("state.txt");
    std::fs::write(
        dir.join("env.arena"),
        format!(
            r#"environment "e" {{
    uut Service {{ protocol: "http"; url: "http://127.0.0.1:{port}"; start: "node service.mjs"; cwd: "."; env {{ PORT: "{port}"; PANEL_URL: "${{Panel.url}}"; STATE_FILE: "{}"; READY_DELAY_AGAIN: "20000"; }} ready: "GET /health"; readyTimeout: 30s; }}
    mock Panel {{ protocol: "http"; listen: "127.0.0.1:0"; }}
}}"#,
            state.display()
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("s.arena"),
        r#"scenario "S" {
    topology { node Service: "service"; mock Panel: "panel.grl"; }
    rule Kill { at 300ms then chaos crash Service restart after 100ms; }
}"#,
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
        .args([
            "run",
            "s.arena",
            "--env",
            "env.arena",
            "--max-duration",
            "20s",
        ])
        .current_dir(&dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while starts(&state).len() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let pids = starts(&state);
    if pids.len() < 2 {
        // No restart: end the run the way Arena stops what it started, then fail.
        let _ = Command::new("kill")
            .args(["-INT", &child.id().to_string()])
            .status();
        let _ = child.wait();
    }
    assert_eq!(pids.len(), 2, "the restart began");
    std::thread::sleep(Duration::from_millis(300));
    assert!(running(&pids[1]), "the restarted process is becoming ready");
    let sent = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    let status = child.wait().unwrap();
    assert_ne!(status.code(), Some(0), "{status:?}");
    let deadline = Instant::now() + Duration::from_secs(5);
    while pids.iter().any(|p| running(p)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    let left: Vec<&String> = pids.iter().filter(|p| running(p)).collect();
    assert!(left.is_empty(), "left running: {left:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
