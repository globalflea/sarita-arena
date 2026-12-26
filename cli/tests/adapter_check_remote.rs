// Copyright (c) 2026 the Sarita project authors

//! `sarita-arena-runner adapter check` against a remote adapter: over TLS with a private certificate authority and
//! a token taken from the environment (never shown) it passes; with a wrong token it fails (exit 1); a certificate
//! from an unknown authority cannot be reached (exit 2).

#![cfg(feature = "adapter")]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "arena-adapter-check-remote-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A test adapter program next to the tool (built by `cargo test --workspace`).
fn program(name: &str) -> String {
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_sarita-arena-runner"));
    exe.parent().unwrap().join(name).display().to_string()
}

/// Exit code, everything printed, and how long it took.
fn tool(args: &[&str], token: Option<&str>) -> (Option<i32>, String, Duration) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"));
    command.args(args).env_remove("ARENA_ADAPTER_TOKEN");
    if let Some(token) = token {
        command.env("ARENA_ADAPTER_TOKEN", token);
    }
    let started = Instant::now();
    let output = command.output().unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    (output.status.code(), text, started.elapsed())
}

/// The echo adapter on a loopback port with TLS and a token, started by the test; killed when dropped.
struct Remote(Child, PathBuf);

impl Remote {
    fn start(dir: &Path) -> Remote {
        let child = Command::new(program("echo-adapter"))
            .args(["--tls", dir.to_str().unwrap(), "--token", "secret-9"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !dir.join("address").exists() {
            assert!(
                Instant::now() < deadline,
                "the remote echo adapter did not start"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        Remote(child, dir.to_path_buf())
    }

    fn address(&self) -> String {
        format!(
            "tls://{}",
            std::fs::read_to_string(self.1.join("address")).unwrap()
        )
    }

    fn ca(&self) -> String {
        self.1.join("ca.pem").display().to_string()
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_remote_adapter_passes_with_its_token_from_the_environment_and_fails_with_a_wrong_one() {
    let remote = Remote::start(&scratch("tls"));
    let (address, ca) = (remote.address(), remote.ca());
    let (code, text, _) = tool(
        &["adapter", "check", &address, "--ca", &ca],
        Some("secret-9"),
    );
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains(&format!("✅ Connect:       {address}")),
        "{text}"
    );
    assert!(
        !text.contains("✅ Stop:"),
        "a remote adapter is not stopped: {text}"
    );
    let (code, text, _) = tool(&["adapter", "check", &address, "--ca", &ca], Some("not-it"));
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("❌ Describe:      wrong token"), "{text}");
    assert!(
        text.contains("❌ Session start: refused the session: wrong token"),
        "{text}"
    );
    assert!(
        !text.contains("not-it") && !text.contains("secret-9"),
        "{text}"
    );
}

#[test]
fn a_certificate_from_an_unknown_authority_cannot_be_reached() {
    let remote = Remote::start(&scratch("tls-ca"));
    let (code, text, took) = tool(
        &["adapter", "check", &remote.address(), "--timeout", "2s"],
        Some("secret-9"),
    );
    assert_eq!(code, Some(2), "{text}");
    assert!(
        text.contains("❌ Connect:       cannot connect to tls://"),
        "{text}"
    );
    assert!(
        text.contains("UnknownIssuer") || text.contains("certificate"),
        "{text}"
    );
    assert!(
        text.contains("❌ The adapter could not be started or reached."),
        "{text}"
    );
    // Refused at once on an idle machine; the bound only catches a hang (a busy machine may take seconds).
    assert!(took < Duration::from_secs(15), "{took:?}");
}
