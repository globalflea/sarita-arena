// Copyright (c) 2026 the Sarita project authors

//! `serve` from the command line (builds with the Cargo feature `serve`): it prints its URL, answers
//! `/api/v1/info`, and exits 0 on SIGINT; a non-loopback address without a token is refused at start with exit 2.

#![cfg(all(feature = "serve", unix))]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn tool() -> Command {
    Command::new(env!("CARGO_BIN_EXE_sarita-arena-runner"))
}

/// Waits at most `limit` for `child` to exit; kills it (and fails) otherwise.
fn wait(child: &mut Child, limit: Duration) -> Option<i32> {
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status.code();
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the server did not exit within {limit:?}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn serve_prints_its_url_answers_and_exits_0_on_sigint() {
    let root = std::env::temp_dir().join(format!("arena-serve-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut child = tool()
        .args(["serve", "--listen", "127.0.0.1:0", "--root"])
        .arg(&root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let url = line
        .split_whitespace()
        .find(|word| word.starts_with("http://"))
        .unwrap_or_else(|| {
            let _ = child.kill();
            panic!("no URL in {line:?}")
        })
        .to_owned();
    let address = url
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_owned();
    let mut stream = TcpStream::connect(&address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        stream,
        "GET /api/v1/info HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    let read = stream.read_to_string(&mut answer);
    // Stop the server before asserting, so a failure never leaves it running.
    let killed = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    let code = wait(&mut child, Duration::from_secs(10));
    read.unwrap();
    assert!(killed.success());
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.contains(r#""api":"v1""#), "{answer}");
    assert!(answer.contains(r#""serve""#), "{answer}");
    assert!(
        line.contains(&*std::fs::canonicalize(&root).unwrap().to_string_lossy()),
        "{line}"
    );
    assert_eq!(code, Some(0));
    assert!(
        TcpStream::connect(&address).is_err(),
        "still listening after exit"
    );
}

#[test]
fn a_non_loopback_address_without_a_token_is_refused_with_exit_2() {
    let output = tool()
        .args(["serve", "--listen", "0.0.0.0:0"])
        .env_remove("ARENA_SERVE_TEST_TOKEN")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains("not a loopback address) needs a token"),
        "{stderr}"
    );
    let output = tool()
        .args([
            "serve",
            "--listen",
            "0.0.0.0:0",
            "--token-env",
            "ARENA_SERVE_TEST_TOKEN",
        ])
        .env_remove("ARENA_SERVE_TEST_TOKEN")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains("ARENA_SERVE_TEST_TOKEN is not set or is empty"),
        "{stderr}"
    );
    for args in [
        &["serve", "--listen", "nowhere"][..],
        &["serve", "extra"],
        &["serve", "--port", "1"],
    ] {
        assert_eq!(
            tool().args(args).output().unwrap().status.code(),
            Some(2),
            "{args:?}"
        );
    }
}

#[test]
fn no_token_serves_all_addresses_without_a_token_and_prints_one_warning() {
    let root = std::env::temp_dir().join(format!("arena-serve-cli-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let mut child = tool()
        .args(["serve", "--listen", "0.0.0.0:0", "--no-token", "--root"])
        .arg(&root)
        .env_remove("ARENA_SERVE_TEST_TOKEN")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let mut warning = String::new();
    BufReader::new(child.stderr.take().unwrap())
        .read_line(&mut warning)
        .unwrap();
    let port = line
        .split_whitespace()
        .find_map(|word| word.strip_prefix("http://0.0.0.0:"))
        .and_then(|rest| rest.trim_end_matches('/').parse::<u16>().ok());
    let answers: Vec<String> = port
        .map(|port| {
            ["/api/v1/info", "/"]
                .iter()
                .map(|path| {
                    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(5)))
                        .unwrap();
                    write!(
                        stream,
                        "GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                    let mut answer = String::new();
                    let _ = stream.read_to_string(&mut answer);
                    answer
                })
                .collect()
        })
        .unwrap_or_default();
    // Stop the server before asserting, so a failure never leaves it running.
    let _ = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status();
    let code = wait(&mut child, Duration::from_secs(10));
    assert!(port.is_some(), "no 0.0.0.0 URL in {line:?}");
    assert_eq!(answers.len(), 2);
    assert!(answers[0].starts_with("HTTP/1.1 200"), "{}", answers[0]);
    assert!(answers[0].contains(r#""api":"v1""#), "{}", answers[0]);
    assert!(answers[1].starts_with("HTTP/1.1 200"), "{}", answers[1]);
    assert!(answers[1].contains("<html"), "{}", answers[1]);
    assert!(
        warning.contains("without a token")
            && warning.contains("anyone who can reach this port")
            && warning.contains("-p 127.0.0.1:"),
        "{warning}"
    );
    assert_eq!(code, Some(0));
}

#[test]
fn no_token_and_token_env_exclude_each_other() {
    let output = tool()
        .args([
            "serve",
            "--listen",
            "0.0.0.0:0",
            "--no-token",
            "--token-env",
            "X",
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("exclude each other"), "{stderr}");
}
