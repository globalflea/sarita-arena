// Copyright (c) 2026 the Sarita project authors

//! Helpers for the live tests: scenarios and environments from text, live runs on a thread of their own, a tiny
//! blocking HTTP client, and checks for the optional dependencies (an MQTT broker, Node).

#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sarita_arena::VirtualTime;
use sarita_arena::lang::{ImportResolver, analyze, parse_environment};
use sarita_arena::plan::{Plan, compile};
use sarita_arena::run::RunOutcome;
use sarita_arena_live::{EnvironmentFile, LiveRuntime, LiveSettings, ReservedPorts, run_live};

#[path = "../../../tests/common/needs.rs"]
pub mod needs;
pub mod restart;

/// A fresh folder under the system's temporary folder.
pub fn temp_dir(label: &str) -> PathBuf {
    use std::hash::{BuildHasher, Hasher};
    let random = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    let dir = std::env::temp_dir().join(format!("arena-{label}-{random:016x}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes `text` to `dir/name` and returns the path.
pub fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&path, text).unwrap();
    path
}

/// Compiles scenario text (written to `dir/scenario.arena`).
pub fn plan(dir: &Path, text: &str) -> Plan {
    let file = write(dir, "scenario.arena", text);
    let ast = ImportResolver::new(vec![dir.to_path_buf()])
        .resolve_file(&file)
        .unwrap();
    analyze(&ast).unwrap();
    compile(&ast).unwrap()
}

/// An environment from text, as if read from `dir/env.arena`.
pub fn environment(dir: &Path, text: &str) -> EnvironmentFile {
    let path = dir.join("env.arena");
    EnvironmentFile::new(parse_environment(text, "env.arena").unwrap(), &path)
}

/// Milliseconds as virtual time.
pub fn millis(ms: u64) -> VirtualTime {
    VirtualTime::from_ticks(ms * 1_000_000)
}

/// A live run of `plan` for `max`, on its own runtime.
pub fn run(
    plan: &Plan,
    env: &EnvironmentFile,
    max: VirtualTime,
    reserved: &ReservedPorts,
) -> RunOutcome {
    let runtime = LiveRuntime::new().unwrap();
    let settings = LiveSettings {
        seed: 42,
        max_duration: max,
    };
    run_live(&runtime, plan, env, settings, None, reserved, &mut |_| {}).unwrap()
}

/// [`run`] on a thread of its own, returned once the run serves its mock listeners (it has said so for each),
/// and 300 ms more for its run loop to start (a request that comes before is delivered at time 0, before `at 0ms`
/// rules arm their checks). Waiting for the listeners, not a fixed time, keeps a slow start on a busy machine from
/// leaving a client's request unread in the listen queue while the client's own clock runs.
pub fn run_serving(
    plan: Plan,
    env: EnvironmentFile,
    max: VirtualTime,
    reserved: ReservedPorts,
    listeners: usize,
) -> std::thread::JoinHandle<RunOutcome> {
    let (said, serving) = std::sync::mpsc::channel();
    let live = std::thread::spawn(move || {
        let runtime = LiveRuntime::new().unwrap();
        let settings = LiveSettings {
            seed: 42,
            max_duration: max,
        };
        let mut say = |line: &str| {
            if line.contains("• Mock listener:") {
                let _ = said.send(());
            }
        };
        run_live(&runtime, &plan, &env, settings, None, &reserved, &mut say).unwrap()
    });
    for _ in 0..listeners {
        serving
            .recv_timeout(Duration::from_secs(30))
            .expect("the run serves its mock listeners within 30 s");
    }
    std::thread::sleep(Duration::from_millis(300));
    live
}

/// The port a reserved listener got.
pub fn port(reserved: &ReservedPorts, key: &str) -> u16 {
    *reserved.ports().0.get(key).unwrap()
}

/// One HTTP/1.1 request with `Connection: close`; (status, body). `None` when nothing answered.
pub fn http(
    method: &str,
    port: u16,
    path: &str,
    body: Option<&str>,
    headers: &[(&str, &str)],
) -> Option<(u16, String)> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let body = body.unwrap_or("");
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    if !body.is_empty() {
        request.push_str("Content-Type: application/json\r\n");
    }
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    request.push_str(body);
    stream.write_all(request.as_bytes()).ok()?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).ok()?;
    let text = String::from_utf8_lossy(&answer).into_owned();
    let status = text.split(' ').nth(1)?.parse().ok()?;
    let (head, rest) = text.split_once("\r\n\r\n")?;
    let rest = if head.to_lowercase().contains("transfer-encoding: chunked") {
        dechunk(rest)
    } else {
        rest.to_owned()
    };
    Some((status, rest))
}

fn dechunk(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((size, after)) = rest.split_once("\r\n") {
        let Ok(n) = usize::from_str_radix(size.trim(), 16) else {
            break;
        };
        if n == 0 {
            break;
        }
        out.push_str(after.get(..n).unwrap_or(after));
        rest = after.get(n + 2..).unwrap_or("");
    }
    out
}

/// Whether an MQTT broker listens on 127.0.0.1:1883.
pub fn broker_available() -> bool {
    let address = SocketAddr::from(([127, 0, 0, 1], 1883));
    TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok()
}

/// Whether `node` is on the PATH.
pub fn node_available() -> bool {
    std::env::var("PATH")
        .unwrap_or_default()
        .split(':')
        .any(|dir| Path::new(dir).join("node").is_file())
}

/// The workspace folder (`Examples/`, the User Guide).
pub fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The failures of a run in compiler style, for assertion messages.
pub fn failures(outcome: &RunOutcome) -> Vec<String> {
    outcome
        .report
        .failures
        .iter()
        .map(|f| f.compiler_style())
        .collect()
}

#[cfg(unix)]
/// Whether `pid` is running: kill(2) finds it and, on Linux, it is not a zombie. An orphaned child of a UUT or a
/// hook is collected by PID 1; where PID 1 does not reap (GitHub's job containers run `tail -f /dev/null`) it stays
/// a zombie that kill(2) still finds, though it has exited.
pub fn running(pid: i32) -> bool {
    nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None).is_ok() && !zombie(pid)
}

/// Whether `pid` is running (Windows): `tasklist` lists it. Not yet run on Windows.
#[cfg(windows)]
pub fn running(pid: i32) -> bool {
    let filter = format!("PID eq {pid}");
    std::process::Command::new("tasklist")
        .args(["/FI", &filter, "/NH", "/FO", "CSV"])
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\"")))
}

#[cfg(unix)]
fn zombie(pid: i32) -> bool {
    if !cfg!(target_os = "linux") {
        return false;
    }
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => {
            stat.rsplit_once(')')
                .and_then(|(_, rest)| rest.split_whitespace().next())
                == Some("Z")
        }
        Err(_) => false, // reaped meanwhile: kill(2) reports it gone
    }
}
