// Copyright (c) 2026 the Sarita project authors

//! `--adapter-log` at the command line: every message of every adapter session, one line each, with time,
//! adapter and direction, and never the token (here, a remote echo adapter on a loopback port with a token).

#![cfg(feature = "adapter")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("arena-adapter-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A test adapter program next to the tool (built by `cargo test --workspace`).
fn program(name: &str) -> PathBuf {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_sarita-arena-runner"));
    let path = exe.parent().unwrap().join(name);
    assert!(
        path.is_file(),
        "{} is missing: cargo build -p sarita-arena-test-adapters",
        path.display()
    );
    path
}

fn tool(args: &[&str], dir: &Path) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    (output.status.code(), text)
}

const SCENARIO: &str = r#"scenario "Logged" {
    topology { node Tester: "client"; node Line: "uut"; }
    rule Go agenda "Init" { at 0ms then
        emit Tester -> Line: "POST" path "/x" payload { "n": 1 } as x;
        expect response x within 1s { status == 200; };
    }
}"#;

#[test]
fn the_adapter_log_has_every_message_with_direction_and_never_the_token() {
    let dir = scratch("log");
    let remote_dir = dir.join("remote");
    std::fs::create_dir_all(&remote_dir).unwrap();
    let mut remote = Command::new(program("echo-adapter"))
        .args([
            "--tcp",
            remote_dir.to_str().unwrap(),
            "--token",
            "tok-5f2a91",
        ])
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !remote_dir.join("address").exists() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    let address = std::fs::read_to_string(remote_dir.join("address")).unwrap();
    std::fs::write(
        dir.join("env.arena"),
        format!(
            r#"environment "e" {{ adapter Far {{ connect: "tcp://{address}"; token: "tok-5f2a91"; }} uut Line {{ protocol: "Far"; }}
    adapter Near {{ start: "{}"; }} mock Dev {{ protocol: "Near"; }} }}"#,
            program("echo-adapter").display()
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("dev.grl"),
        r#"rule R { when request.method == "GET" then Respond(200, {}); Complete(); }"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("s.arena"),
        SCENARIO.replace(
            r#"node Line: "uut"; }"#,
            r#"node Line: "uut"; mock Dev: "dev.grl"; }"#,
        ),
    )
    .unwrap();
    let (code, output) = tool(
        &[
            "run",
            "s.arena",
            "--env",
            "env.arena",
            "--max-duration",
            "500ms",
            "--adapter-log",
            "adapters.log",
            "--trace",
            "t.jsonl",
        ],
        &dir,
    );
    let _ = remote.kill();
    let _ = remote.wait();
    assert_eq!(code, Some(0), "{output}");
    let log = std::fs::read_to_string(dir.join("adapters.log")).unwrap();
    for wanted in [
        " Far → Hello(Hello { protocol_minor: 0, run: Some(Run { id: ",
        r#"token: "<redacted>" })"#,
        " Far ← seq=1 at_us=",
        " Welcome(Welcome { name: \"echo-adapter\"",
        " Far → Configure(Configure { nodes: [Node { name: \"Line\", role: Real, config: Some(Value { kind: Some(Object(ObjectValue { fields: {} })) }), awaited: false }], tolerance_us: 0 })",
        " Far → Deliver(Deliver { id: ",
        " Far ← seq=3 at_us=",
        " Response(Response { id: ",
        " Far → Finish(Finish)",
        " Bye(Bye)",
        " Near → Hello(",
        r#"token: "" })"#,
    ] {
        assert!(log.contains(wanted), "missing {wanted:?} in\n{log}");
    }
    for line in log.lines() {
        let mut parts = line.splitn(4, ' ');
        let seconds = parts.next().unwrap();
        assert!(
            seconds.parse::<f64>().is_ok() && seconds.split('.').nth(1).map(str::len) == Some(6),
            "{line}"
        );
        assert!(matches!(parts.next(), Some("Far" | "Near")), "{line}");
        assert!(matches!(parts.next(), Some("→" | "←" | "·")), "{line}");
    }
    let trace = std::fs::read_to_string(dir.join("t.jsonl")).unwrap();
    for text in [&log, &output, &trace] {
        assert!(!text.contains("tok-5f2a91"), "the token leaked");
    }
}

#[test]
fn the_adapter_log_needs_a_live_run_and_a_writable_file() {
    let dir = scratch("log-errors");
    std::fs::write(dir.join("s.arena"), SCENARIO).unwrap();
    let (code, output) = tool(&["run", "s.arena", "--adapter-log", "a.log"], &dir);
    assert_eq!(code, Some(2), "{output}");
    assert!(
        output.contains("❌ Scenario Execution Error: --adapter-log needs a live run (--env)"),
        "{output}"
    );
    std::fs::write(dir.join("env.arena"), r#"environment "e" { }"#).unwrap();
    let (code, output) = tool(
        &[
            "run",
            "s.arena",
            "--env",
            "env.arena",
            "--adapter-log",
            "missing/dir/a.log",
        ],
        &dir,
    );
    assert_eq!(code, Some(2), "{output}");
    assert!(output.contains("cannot write the adapter log "), "{output}");
}

/// The pids of processes whose command line contains `marker` (/proc on Linux, `ps` elsewhere).
fn processes_with(marker: &str) -> Vec<i32> {
    if cfg!(target_os = "linux") {
        let mut found = Vec::new();
        for entry in std::fs::read_dir("/proc").unwrap().flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
                continue;
            };
            let cmdline = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
            let stat = std::fs::read_to_string(entry.path().join("stat")).unwrap_or_default();
            let zombie = stat
                .rsplit_once(')')
                .and_then(|(_, r)| r.split_whitespace().next())
                == Some("Z");
            if !zombie && String::from_utf8_lossy(&cmdline).contains(marker) {
                found.push(pid);
            }
        }
        return found;
    }
    let output = Command::new("ps")
        .args(["-axo", "pid=,stat=,command="])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|l| {
            l.contains(marker) && !l.split_whitespace().nth(1).unwrap_or("").starts_with('Z')
        })
        .filter_map(|l| l.split_whitespace().next()?.parse().ok())
        .collect()
}

#[test]
fn an_interrupted_run_stops_its_local_adapter_and_removes_its_socket_folder() {
    let dir = scratch("interrupt");
    let marker = format!("arena-interrupt-marker-{}", std::process::id());
    std::fs::write(dir.join("s.arena"), SCENARIO).unwrap();
    std::fs::write(
        dir.join("env.arena"),
        format!(r#"environment "e" {{ adapter Near {{ start: "{} --marker {marker}"; }} uut Line {{ protocol: "Near"; }} }}"#, program("echo-adapter").display()),
    )
    .unwrap();
    let mut arena = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
        .args([
            "run",
            "s.arena",
            "--env",
            "env.arena",
            "--max-duration",
            "30s",
        ])
        .current_dir(&dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while processes_with(&marker).is_empty() {
        assert!(Instant::now() < deadline, "the adapter did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(500));
    let stopped = Instant::now();
    Command::new("kill")
        .args(["-TERM", &arena.id().to_string()])
        .status()
        .unwrap();
    let status = arena.wait().unwrap();
    assert!(!status.success());
    assert!(
        stopped.elapsed() < Duration::from_secs(6),
        "{:?}",
        stopped.elapsed()
    );
    let mut said = String::new();
    std::io::Read::read_to_string(arena.stdout.as_mut().unwrap(), &mut said).unwrap();
    std::io::Read::read_to_string(arena.stderr.as_mut().unwrap(), &mut said).unwrap();
    let folder = said
        .split("socket in ")
        .nth(1)
        .and_then(|r| r.split(';').next())
        .unwrap()
        .to_owned();
    assert!(
        processes_with(&marker).is_empty(),
        "the adapter outlived Arena"
    );
    assert!(!Path::new(&folder).exists(), "{folder} was left behind");
}
