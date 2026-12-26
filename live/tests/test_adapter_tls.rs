// Copyright (c) 2026 the Sarita project authors

//! Remote adapters: the echo adapter started by the test (not by Arena) on a loopback port, with TLS (a test
//! certificate authority made at its start, trusted through `ca:`) and a token, or plain `tcp://` to loopback.

#![cfg(feature = "adapter")]

#[path = "common/adapters.rs"]
mod adapters;
mod common;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use adapters::{program, try_run};
use common::{environment, failures, millis, plan, temp_dir};

/// An echo adapter the test started; killed when dropped.
struct Remote {
    child: Child,
    address: String,
    dir: PathBuf,
}

impl Remote {
    fn start(mode: &str, token: &str) -> Remote {
        let dir = temp_dir("adapter-remote");
        let child = Command::new(program("echo-adapter"))
            .args([mode, dir.to_str().unwrap(), "--token", token])
            .stdin(Stdio::null())
            .spawn()
            .unwrap();
        let file = dir.join("address");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !file.exists() {
            assert!(
                Instant::now() < deadline,
                "the remote echo adapter did not start"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let address = std::fs::read_to_string(&file).unwrap();
        Remote {
            child,
            address,
            dir,
        }
    }

    fn ca(&self) -> String {
        self.dir.join("ca.pem").display().to_string()
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const SCENARIO: &str = r#"scenario "Remote" {
    topology { node Tester: "client"; node Line: "uut"; mock Dev: "dev.grl"; }
    rule Go agenda "Init" { at 0ms then
        emit Tester -> Line: "POST" path "/far" payload { "n": 3 } as far;
        expect response far within 2s { status == 200; body.body.n == 3; };
        expect delivery Line -> Dev: "Tick" times 2 within 2s;
    }
}"#;

fn run(dir: &Path, adapter: &str) -> adapters::Ran {
    common::write(
        dir,
        "dev.grl",
        r#"rule R { when request.method == "GET" then Respond(200, {}); Complete(); }"#,
    );
    let plan = plan(dir, SCENARIO);
    let env = environment(
        dir,
        &format!(
            r#"environment "t" {{ {adapter} uut Line {{ protocol: "Far"; }} mock Dev {{ protocol: "Far"; config {{ events: 2; every: 50; startAfter: "deliver"; }} }} }}"#
        ),
    );
    try_run(&plan, &env, millis(800))
}

#[test]
fn a_remote_adapter_over_tls_with_a_private_ca_and_a_token_carries_the_run() {
    let remote = Remote::start("--tls", "secret-7");
    let dir = temp_dir("adapter-tls");
    let adapter = format!(
        r#"adapter Far {{ connect: "tls://{}"; token: "secret-7"; ca: "{}"; }}"#,
        remote.address,
        remote.ca()
    );
    let ran = run(&dir, &adapter);
    let outcome = ran.outcome();
    assert!(
        outcome.report.is_success,
        "{:?}\n{}",
        failures(outcome),
        ran.said.join("\n")
    );
    assert!(
        ran.said
            .iter()
            .any(|l| l.contains(&format!("tls://{}", remote.address))),
        "{:?}",
        ran.said
    );
}

#[test]
fn a_wrong_token_is_refused_and_never_shown() {
    let remote = Remote::start("--tls", "secret-7");
    let dir = temp_dir("adapter-tls-token");
    let adapter = format!(
        r#"adapter Far {{ connect: "tls://{}"; token: "not-the-secret"; ca: "{}"; }}"#,
        remote.address,
        remote.ca()
    );
    let ran = run(&dir, &adapter);
    assert_eq!(ran.error(), "adapter Far: refused the session: wrong token");
    assert!(!ran.said.join("\n").contains("not-the-secret"));
}

#[test]
fn a_certificate_from_an_unknown_authority_is_refused_at_connect() {
    let remote = Remote::start("--tls", "");
    let dir = temp_dir("adapter-tls-ca");
    let ran = run(
        &dir,
        &format!(r#"adapter Far {{ connect: "tls://{}"; }}"#, remote.address),
    );
    let error = ran.error();
    assert!(error.starts_with("adapter Far: "), "{error}");
    assert!(
        error.contains("UnknownIssuer") || error.contains("certificate"),
        "{error}"
    );
    assert!(ran.took < Duration::from_secs(11), "{:?}", ran.took);
}

#[test]
fn plain_tcp_to_loopback_works_and_an_address_nobody_listens_on_is_a_load_error() {
    let remote = Remote::start("--tcp", "");
    let dir = temp_dir("adapter-tcp");
    let ran = run(
        &dir,
        &format!(r#"adapter Far {{ connect: "tcp://{}"; }}"#, remote.address),
    );
    assert!(
        ran.outcome().report.is_success,
        "{:?}",
        failures(ran.outcome())
    );
    let ran = run(
        &dir,
        r#"adapter Far { connect: "tcp://127.0.0.1:1"; startTimeout: 2s; }"#,
    );
    let error = ran.error();
    assert!(
        error.starts_with("adapter Far: cannot connect to tcp://127.0.0.1:1"),
        "{error}"
    );
}
