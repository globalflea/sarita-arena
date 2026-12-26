// Copyright (c) 2026 the Sarita project authors

//! A local adapter over loopback TCP (Windows' local endpoint), run on every platform: a free port, a listener that
//! comes late, one that never comes, an adapter that exits first, and the echo adapter (the adapter library's
//! `Listen::from_env`) started on `127.0.0.1:<port>` and answering `Describe` over the channel.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::time::Instant;

use super::super::proto::DescribeRequest;
use super::super::proto::adapter_client::AdapterClient;
use super::{channel, free_port};
use crate::env::UutSpec;
use crate::process::UutProcess;

/// A process started as a local adapter is: `command` with `ARENA_ADAPTER_SOCKET` set to `endpoint`.
fn adapter(command: String, endpoint: String) -> UutProcess {
    let mut env = BTreeMap::new();
    env.insert("ARENA_ADAPTER_SOCKET".to_owned(), endpoint);
    let spec = UutSpec {
        name: "Probe".into(),
        url: String::new(),
        protocol: String::new(),
        via: None,
        described: None,
        listen: None,
        receiver: None,
        capture_bytes: false,
        start: Some(command),
        cwd: None,
        env,
        ready: None,
        ready_timeout: Duration::ZERO,
        reset: None,
        events_path: String::new(),
        capture_logs: true,
        tls: None,
        control: Default::default(),
    };
    UutProcess::new(spec, None)
}

/// Starts `process` while no socket test holds a listener it means to close (`connect::SPAWNING`).
fn start(process: &mut UutProcess) {
    let _spawning = super::super::connect::SPAWNING
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    process.start().unwrap();
}

/// A port that nothing listens on. It is found by listening for a moment, and a child that another test starts in that
/// moment would keep the listener open until it execs: connections would be accepted, then reset. So none is started
/// meanwhile. (A socket bound to the port without listening would not do: macOS does not refuse connections to it.)
fn unused_port() -> SocketAddr {
    let _spawning = super::super::connect::SPAWNING
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    free_port().unwrap()
}

/// The test adapter program next to this test's build (`cargo test --workspace` builds it).
fn program(name: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let path = exe
        .ancestors()
        .skip(1)
        .map(|folder| folder.join(&file))
        .find(|candidate| candidate.is_file());
    path.unwrap_or_else(|| {
        panic!("{file} is missing: build it with `cargo build -p sarita-arena-test-adapters` (`cargo test --workspace` does)")
    })
}

#[test]
fn a_free_port_is_on_loopback_and_can_be_bound_again() {
    let address = unused_port();
    assert!(address.ip().is_loopback());
    assert_ne!(address.port(), 0);
    drop(std::net::TcpListener::bind(address).unwrap());
}

#[tokio::test]
async fn a_port_that_listens_late_is_reached() {
    let address = unused_port();
    let server = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let listener = tokio::net::TcpListener::bind(address).await.unwrap();
        let (mut stream, _) = listener.accept().await.unwrap();
        // An empty HTTP/2 SETTINGS frame, then the connection stays open until the test ends.
        stream
            .write_all(&[0, 0, 0, 4, 0, 0, 0, 0, 0])
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_secs(10)).await;
    });
    let started = Instant::now();
    let reached = channel(address, None, Instant::now() + Duration::from_secs(10)).await;
    assert!(reached.is_ok(), "{:?}", reached.err());
    assert!(started.elapsed() >= Duration::from_millis(300));
    server.abort();
}

#[tokio::test]
async fn a_port_that_never_listens_fails_at_the_start_limit_saying_it_was_refused() {
    let address = unused_port();
    let started = Instant::now();
    let limit = Duration::from_millis(400);
    let error = channel(address, None, Instant::now() + limit)
        .await
        .unwrap_err();
    assert!(
        error.starts_with(&format!("cannot connect to {address}: ")),
        "{error}"
    );
    assert!(error.contains("refused"), "{error}");
    assert!(
        started.elapsed() >= limit - Duration::from_millis(40),
        "{:?}",
        started.elapsed()
    );
}

/// Limits a quarter of a millisecond apart: some pass during the pause between two tries.
#[tokio::test]
async fn a_limit_that_passes_between_two_tries_still_says_the_connection_was_refused() {
    let address = unused_port();
    let tries = tokio::task::LocalSet::new();
    let started = Instant::now() + Duration::from_millis(100);
    let tries = tries.run_until(async move {
        let one = |step| channel(address, None, started + Duration::from_micros(250) * step);
        let all: Vec<_> = (0..100)
            .map(|step| tokio::task::spawn_local(one(step)))
            .collect();
        for one in all {
            let error = one.await.unwrap().unwrap_err();
            assert!(error.contains("refused"), "{error}");
        }
    });
    tries.await;
}

#[tokio::test]
async fn an_adapter_that_exits_before_listening_fails_the_start_with_its_status() {
    let address = unused_port();
    // A UUT's command runs as `exec command` on Unix (so through a second shell there), plainly under cmd.
    let exits = if cfg!(windows) {
        "exit 3"
    } else {
        "sh -c 'exit 3'"
    };
    let mut process = adapter(exits.into(), address.to_string());
    start(&mut process);
    let error = channel(
        address,
        Some(&process),
        Instant::now() + Duration::from_secs(10),
    )
    .await
    .unwrap_err();
    assert!(
        error.starts_with(&format!("exited (status 3) before listening on {address}")),
        "{error}"
    );
}

#[tokio::test]
async fn the_echo_adapter_listens_on_the_loopback_endpoint_it_is_given_and_answers_describe() {
    let address = unused_port();
    let command = format!("\"{}\"", program("echo-adapter").display());
    let mut process = adapter(command, address.to_string());
    start(&mut process);
    let reached = channel(
        address,
        Some(&process),
        Instant::now() + Duration::from_secs(20),
    )
    .await;
    let described = match reached {
        Ok(channel) => {
            let request = DescribeRequest {
                protocol_minor: 0,
                token: String::new(),
            };
            AdapterClient::new(channel)
                .describe(request)
                .await
                .map(|answer| answer.into_inner().name)
                .map_err(|status| status.to_string())
        }
        Err(error) => Err(error),
    };
    let ended_on_request = process.stop().await;
    assert_eq!(described, Ok("echo-adapter".to_owned()));
    assert!(ended_on_request, "{:?}", process.last_output());
    assert!(
        process
            .last_output()
            .iter()
            .any(|line| line.contains(&format!("listening on {address}"))),
        "{:?}",
        process.last_output()
    );
}

/// Windows' local endpoint: `ARENA_ADAPTER_SOCKET` is `127.0.0.1:<port>`.
#[cfg(windows)]
#[test]
fn on_windows_a_local_adapter_is_given_a_loopback_address() {
    let end = super::super::connect::windows_end_for_tests();
    assert!(end.starts_with("127.0.0.1:"), "{end}");
    assert!(end.parse::<std::net::SocketAddr>().is_ok(), "{end}");
}
