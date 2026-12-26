// Copyright (c) 2026 the Sarita project authors

//! The channel to a local adapter's socket: a socket file that refuses connections (bound, not yet listening) is
//! tried again until it listens or the start limit passes.

use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::time::Instant;

use super::unix_channel;

/// A private folder for one test's socket (removed at the end).
fn folder() -> super::PrivateDir {
    super::PrivateDir::create(None).unwrap()
}

/// A socket file nobody listens on: bound by a listener that is gone (a connection to it is refused). No process is
/// started meanwhile (a child would inherit the listener for a moment).
fn refusing(path: &std::path::Path) {
    let _spawning = super::super::connect::SPAWNING
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    drop(std::os::unix::net::UnixListener::bind(path).unwrap());
    assert_eq!(
        std::os::unix::net::UnixStream::connect(path)
            .unwrap_err()
            .kind(),
        std::io::ErrorKind::ConnectionRefused
    );
}

#[tokio::test]
async fn a_socket_that_listens_after_its_file_appeared_is_reached() {
    let dir = folder();
    let path = dir.0.join("adapter.sock");
    refusing(&path);
    let late = path.clone();
    let server = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        std::fs::remove_file(&late).unwrap();
        let listener = tokio::net::UnixListener::bind(&late).unwrap();
        let (mut stream, _) = listener.accept().await.unwrap();
        // An empty HTTP/2 SETTINGS frame, then the connection stays open until the test ends.
        stream
            .write_all(&[0, 0, 0, 4, 0, 0, 0, 0, 0])
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_secs(10)).await;
    });
    let started = Instant::now();
    let channel = unix_channel(path, Instant::now() + Duration::from_secs(10)).await;
    assert!(channel.is_ok(), "{:?}", channel.err());
    assert!(started.elapsed() >= Duration::from_millis(300));
    server.abort();
}

#[tokio::test]
async fn a_socket_that_never_listens_fails_at_the_start_limit_saying_it_was_refused() {
    let dir = folder();
    let path = dir.0.join("adapter.sock");
    refusing(&path);
    let started = Instant::now();
    let limit = Duration::from_millis(400);
    let error = unix_channel(path, Instant::now() + limit)
        .await
        .unwrap_err();
    assert!(
        error.starts_with("cannot connect to its socket: "),
        "{error}"
    );
    assert!(error.contains("refused"), "{error}");
    // Tried again until the limit (less one pause), not given up at the first refusal.
    assert!(
        started.elapsed() >= limit - Duration::from_millis(40),
        "{:?}",
        started.elapsed()
    );
}
