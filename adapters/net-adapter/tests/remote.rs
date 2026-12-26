// Copyright (c) 2026 the Sarita project authors

//! The net adapter as a long-lived remote service (step 5, E3): over TLS on loopback with a test certificate
//! authority and a token from the environment, it serves runs one after another without a restart, a suite, and
//! `adapter check`; refuses a wrong token and a second session while one runs; and after an interrupted coordinator
//! or a link that drops mid-run it has released its ports and serves the next session. Needs Node; skipped without,
//! unless `ARENA_CI_STRICT=1`.

mod common;

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::needs::{GUIDE, needs};
use common::remote::{Relay, Remote, shop_env};
use common::{
    Outcome, assert_same, can_run, fixtures, guide, normalise, on_path, run, scratch, serial,
};

fn node() -> bool {
    can_run("node", on_path("node"))
}

/// The round trip the run reported (`• Adapter clock:   Net round trip 0.21 ms …`).
fn round_trip(out: &Outcome) -> String {
    format!("{}{}", out.stdout, out.stderr)
        .lines()
        .find(|l| l.contains("Adapter clock:"))
        .map(|l| l.trim().to_owned())
        .unwrap_or_else(|| format!("no clock line in:\n{}{}", out.stdout, out.stderr))
}

#[test]
fn runs_one_after_another_and_a_suite_are_served_by_one_remote_adapter() {
    let _ports = serial();
    if !needs(GUIDE) {
        return;
    }
    if !node() {
        return;
    }
    let dir = scratch("remote-runs");
    let mut remote = Remote::start(&dir);
    let env = shop_env(&dir, remote.port, false);
    let builtin = guide().join("service/envs/local.arena");
    for (i, t) in ["t1_order_paid", "t3_payments_down", "t1_order_paid"]
        .iter()
        .enumerate()
    {
        let scenario = guide().join(format!("service/{t}.arena"));
        let (a, b) = (
            dir.join(format!("{i}-builtin")),
            dir.join(format!("{i}-remote")),
        );
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let x = run(&scenario, &builtin, "3s", &a, &[]);
        let y = run(&scenario, &env, "3s", &b, &[]);
        eprintln!("{t} remote: {}", round_trip(&y));
        let said = format!("{}{}", y.stdout, y.stderr);
        assert!(
            said.contains("• Adapter:         Net (sarita-arena-net-adapter 0.1.0"),
            "{said}"
        );
        assert_same(t, &normalise::differences(&x, &y, "Net"));
    }
    let suite = dir.join("suite.arena");
    let service = guide().join("service");
    let scenarios: Vec<String> = ["t1_order_paid", "t3_payments_down"]
        .iter()
        .map(|t| format!("\"{}\"", service.join(format!("{t}.arena")).display()))
        .collect();
    let env = shop_env(&dir, remote.port, true);
    std::fs::write(
        &suite,
        format!(
            "suite \"Shop (remote)\" {{ environment: \"{}\"; scenarios: [{}]; timeout: 4s; }}\n",
            env.display(),
            scenarios.join(", ")
        ),
    )
    .unwrap();
    let out = common::suite(&suite, &dir, &dir);
    assert_eq!(out.code, Some(0), "{}{}", out.stdout, out.stderr);
    assert!(
        out.stdout.contains("2 scenarios: 2 passed"),
        "{}",
        out.stdout
    );
    assert!(remote.running(), "{}", remote.printed());
    assert_eq!(
        remote.printed().matches("session ended").count(),
        5,
        "{}",
        remote.printed()
    );
    drop(remote);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_wrong_token_and_a_second_session_are_refused_and_adapter_check_passes() {
    let _ports = serial();
    if !node() {
        return;
    }
    let dir = scratch("remote-refusals");
    let remote = Remote::start(&dir);
    let address = format!("tls://127.0.0.1:{}", remote.port);
    let ca = dir.join("ca.pem").display().to_string();
    let nodes = dir.join("nodes.json");
    std::fs::write(
        &nodes,
        r#"{ "Payments": { "role": "mock", "config": { "listen": "127.0.0.1:0" } } }"#,
    )
    .unwrap();
    let check = |token: &str| {
        Command::new(common::runner())
            .args(["adapter", "check", &address, "--ca", &ca, "--config"])
            .arg(&nodes)
            .env("ARENA_ADAPTER_TOKEN", token)
            .output()
            .unwrap()
    };
    let passed = check(common::remote::TOKEN);
    let text = String::from_utf8_lossy(&passed.stdout).into_owned();
    assert_eq!(passed.status.code(), Some(0), "{text}");
    eprintln!("adapter check (remote):\n{text}");
    let refused = check("not-the-token");
    let text = String::from_utf8_lossy(&refused.stdout).into_owned();
    assert_eq!(refused.status.code(), Some(1), "{text}");
    assert!(text.contains("refused the session: wrong token"), "{text}");
    // A second session while a run (of the guide's service) holds the adapter.
    if !needs(GUIDE) {
        drop(remote);
        let _ = std::fs::remove_dir_all(dir);
        return;
    }
    let env = shop_env(&dir, remote.port, false);
    let scenario = fixtures().join("n05_long.arena");
    let first = Command::new(common::runner())
        .args([
            "run",
            scenario.to_str().unwrap(),
            "--env",
            env.to_str().unwrap(),
            "--max-duration",
            "4s",
        ])
        .env("NET_TOKEN", common::remote::TOKEN)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = remote.printed().matches("session: run").count();
    wait_for(
        &remote,
        "session: run",
        started + 1,
        Duration::from_secs(10),
    );
    let second = run(
        &guide().join("service/t1_order_paid.arena"),
        &env,
        "5s",
        &dir,
        &[],
    );
    assert_eq!(second.code, Some(2), "{}{}", second.stdout, second.stderr);
    let said = format!("{}{}", second.stdout, second.stderr);
    assert!(
        said.contains(
            "refused the session: busy: this adapter serves one session at a time, and run "
        ),
        "{said}"
    );
    let first = first.wait_with_output().unwrap();
    assert_eq!(
        first.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&first.stdout)
    );
    drop(remote);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn after_an_interrupted_coordinator_or_a_dropped_link_the_next_session_is_served() {
    let _ports = serial();
    if !needs(GUIDE) {
        return;
    }
    if !node() {
        return;
    }
    let dir = scratch("remote-breaks");
    let mut remote = Remote::start(&dir);
    let env = shop_env(&dir, remote.port, false);
    let long = fixtures().join("n05_long.arena");
    let t1 = guide().join("service/t1_order_paid.arena");
    // The coordinator interrupted (SIGINT) mid-run.
    let child = Command::new(common::runner())
        .args([
            "run",
            long.to_str().unwrap(),
            "--env",
            env.to_str().unwrap(),
            "--max-duration",
            "6s",
        ])
        .env("NET_TOKEN", common::remote::TOKEN)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_for(&remote, "session: run", 1, Duration::from_secs(10));
    std::thread::sleep(Duration::from_millis(800));
    let killed = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
    let interrupted = child.wait_with_output().unwrap();
    assert_ne!(interrupted.status.code(), Some(0));
    wait_for(&remote, "session ended", 1, Duration::from_secs(10));
    let next = run(&t1, &env, "2s", &dir, &[]);
    assert_eq!(
        next.code,
        Some(0),
        "after an interrupt:\n{}{}\n{}",
        next.stdout,
        next.stderr,
        remote.printed()
    );
    // The link drops mid-run: the run fails naming the adapter; the adapter serves the next session.
    let relay = Relay::start(remote.port);
    let relayed = shop_env(&dir, relay.port, false);
    let child = Command::new(common::runner())
        .args([
            "run",
            long.to_str().unwrap(),
            "--env",
            relayed.to_str().unwrap(),
            "--max-duration",
            "4s",
        ])
        .args(["--report", "json"])
        .env("NET_TOKEN", common::remote::TOKEN)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let sessions = remote.printed().matches("session ended").count();
    wait_for(
        &remote,
        "session: run",
        sessions + 1,
        Duration::from_secs(10),
    );
    std::thread::sleep(Duration::from_millis(1200));
    relay.cut();
    let dropped = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&dropped.stdout).into_owned();
    assert_eq!(dropped.status.code(), Some(1), "{text}");
    assert!(text.contains("its nodes count as disconnected"), "{text}");
    let deadline = Instant::now() + Duration::from_secs(10);
    while remote.printed().matches("session ended").count() <= sessions {
        assert!(
            Instant::now() < deadline,
            "the session did not end: {}",
            remote.printed()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let next = run(&t1, &env, "2s", &dir, &[]);
    assert_eq!(
        next.code,
        Some(0),
        "after a dropped link:\n{}{}\n{}",
        next.stdout,
        next.stderr,
        remote.printed()
    );
    assert!(remote.running());
    drop(remote);
    let _ = std::fs::remove_dir_all(dir);
}

/// Waits until the remote adapter printed `text` (a session started, or ended) `times` times in all.
fn wait_for(remote: &Remote, text: &str, times: usize, limit: Duration) {
    let deadline = Instant::now() + limit;
    while remote.printed().matches(text).count() < times {
        assert!(
            Instant::now() < deadline,
            "no '{text}' from the adapter: {}",
            remote.printed()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
