// Copyright (c) 2026 the Sarita project authors

//! The equivalence harness: the same scenario (or suite) against the same sample service twice, once with the
//! built-in transports and once through `sarita-arena-net-adapter`, and what a user checks compared after
//! normalising only what must differ (`normalise.rs`). Live runs use fixed ports: one run at a time ([`serial`]).

#![allow(dead_code)]

#[path = "../../../../tests/common/needs.rs"]
pub mod needs;
pub mod normalise;
pub mod numbers;
pub mod remote;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, PoisonError};

static SERIAL: Mutex<()> = Mutex::new(());

/// Holds the fixed ports of live runs for one test at a time.
pub fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The adapter program under test.
pub fn adapter() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_sarita-arena-net-adapter"))
}

/// The runner, next to it (built by `cargo build --workspace`, as the other adapter tests expect).
pub fn runner() -> PathBuf {
    let path = adapter().parent().unwrap().join("sarita-arena-runner");
    assert!(
        path.is_file(),
        "no {} (cargo build --workspace)",
        path.display()
    );
    path
}

/// The workspace folder (Sarita Arena).
pub fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// The folder the guide's examples and the sample services are in (the workspace).
pub fn package() -> PathBuf {
    workspace()
}

/// The guide's examples folder.
pub fn guide() -> PathBuf {
    package().join(needs::GUIDE).join("examples")
}

/// This step's fixtures (`tests/scenarios/live/net`).
pub fn fixtures() -> PathBuf {
    workspace().join("tests/scenarios/live/net")
}

/// Whether `program` is on the PATH.
pub fn on_path(program: &str) -> bool {
    std::env::var("PATH")
        .unwrap_or_default()
        .split(':')
        .any(|d| Path::new(d).join(program).is_file())
}

/// Whether the live runs can run here (Node); a test skips (saying so) when not, unless `ARENA_CI_STRICT=1`.
pub fn can_run(what: &str, ok: bool) -> bool {
    if !ok {
        assert!(
            std::env::var("ARENA_CI_STRICT").as_deref() != Ok("1"),
            "ARENA_CI_STRICT=1 and {what} is missing"
        );
        eprintln!("skipped: needs {what}");
    }
    ok
}

/// Whether an MQTT broker listens on 127.0.0.1:1883.
pub fn broker() -> bool {
    std::net::TcpStream::connect_timeout(
        &"127.0.0.1:1883".parse().unwrap(),
        std::time::Duration::from_secs(1),
    )
    .is_ok()
}

/// What one invocation left: exit code, console output, report, trace and JUnit file.
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub trace: String,
    pub junit: String,
}

/// A scratch folder for one comparison.
pub fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("arena-net-eq-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `sarita-arena-runner run scenario --env env` (JSON report, trace, JUnit), from the Swift package's folder.
pub fn run(scenario: &Path, env: &Path, max: &str, out: &Path, extra: &[&str]) -> Outcome {
    let (trace, junit) = (out.join("trace.jsonl"), out.join("junit.xml"));
    let mut args: Vec<String> = [
        "run",
        path(scenario),
        "--env",
        path(env),
        "--max-duration",
        max,
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    for more in [
        "--report",
        "json",
        "--trace",
        path(&trace),
        "--junit",
        path(&junit),
    ] {
        args.push(more.to_owned());
    }
    args.extend(extra.iter().map(|s| (*s).to_owned()));
    invoke(&args, &package(), &trace, &junit)
}

/// `sarita-arena-runner suite file` (JUnit), from `cwd`.
pub fn suite(file: &Path, cwd: &Path, out: &Path) -> Outcome {
    let junit = out.join("junit.xml");
    let args = vec![
        "suite".to_owned(),
        path(file).to_owned(),
        "--junit".into(),
        path(&junit).to_owned(),
    ];
    invoke(&args, cwd, &out.join("none"), &junit)
}

fn path(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// The runner with `args` in `cwd`; `trace` and `junit` are read back afterwards (missing: empty).
pub fn invoke(args: &[String], cwd: &Path, trace: &Path, junit: &Path) -> Outcome {
    let output = Command::new(runner())
        .args(args)
        .current_dir(cwd)
        .env("ARENA_ADAPTERS", adapter().parent().unwrap())
        .env("NET_TOKEN", remote::TOKEN)
        .env("ARENA_ADAPTER_TOKEN", remote::TOKEN)
        .output()
        .unwrap();
    // A run's processes are stopped by the runner; give ports a moment to be released before the next run.
    std::thread::sleep(std::time::Duration::from_millis(300));
    Outcome {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        trace: std::fs::read_to_string(trace).unwrap_or_default(),
        junit: std::fs::read_to_string(junit).unwrap_or_default(),
    }
}

/// Runs `scenario` with `builtin` and with `net` (the same scenario, the same service) and returns every difference
/// left after normalising (empty: equivalent). `adapter` is the adapter block's name in `net`.
pub fn compare_run(
    name: &str,
    scenario: &Path,
    builtin: &Path,
    net: &Path,
    max: &str,
) -> Vec<String> {
    let out = scratch(name);
    let (a, b) = (out.join("builtin"), out.join("net"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let x = run(scenario, builtin, max, &a, &[]);
    let y = run(scenario, net, max, &b, &[]);
    let diffs = normalise::differences(&x, &y, "Net");
    if diffs.is_empty() {
        let _ = std::fs::remove_dir_all(&out);
    } else {
        eprintln!("{name}: outputs kept in {}", out.display());
    }
    diffs
}

/// Runs suite `builtin` and suite `net` (from `cwd`) and returns every difference left after normalising.
pub fn compare_suite(name: &str, builtin: &Path, net: &Path, cwd: &Path) -> Vec<String> {
    let out = scratch(name);
    let (a, b) = (out.join("builtin"), out.join("net"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let x = suite(builtin, cwd, &a);
    let y = suite(net, cwd, &b);
    let diffs = normalise::suite_differences(&x, &y);
    if diffs.is_empty() {
        let _ = std::fs::remove_dir_all(&out);
    } else {
        eprintln!("{name}: outputs kept in {}", out.display());
    }
    diffs
}

/// Fails with every difference, if there is one.
pub fn assert_same(name: &str, diffs: &[String]) {
    assert!(
        diffs.is_empty(),
        "{name}: built-in and net adapter differ:\n{}",
        diffs.join("\n")
    );
}
