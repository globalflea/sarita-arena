// Copyright (c) 2026 the Sarita project authors

//! A real node's `ready` check and `reset` call, as the built-in ones make them (`process/ready.rs`), for a program
//! that has no process to watch: polled with a fresh connection per attempt, at most 1 s per attempt, 100 ms apart;
//! a reset within 5 s, anything but 2xx an error.

use std::time::Duration;

use tokio::time::Instant;

use crate::env::swift_seconds;
use crate::http_out;
use crate::process::http_call;

/// The limit of a `reset` call (the built-in one's).
pub const RESET_LIMIT: Duration = Duration::from_secs(5);

/// Polls `method` `url``path` until it answers 2xx, or fails after `timeout` with the built-in check's text
/// (`GET http://127.0.0.1:3931/health: status 503 after 30.0 seconds`).
pub async fn wait_until_ready(
    url: &str,
    method: &str,
    path: &str,
    timeout: Duration,
) -> Result<(), String> {
    wait_until_ready_with(url, method, path, timeout, None).await
}

/// [`wait_until_ready`] over HTTPS with a node's TLS settings (`tls`), as a built-in `uut` with `tls { }`.
pub async fn wait_until_ready_with(
    url: &str,
    method: &str,
    path: &str,
    timeout: Duration,
    tls: Option<&crate::env::ClientTls>,
) -> Result<(), String> {
    let probe = http_out::client_with(Duration::from_secs(5), false, tls)?;
    let deadline = Instant::now() + timeout;
    let mut last = "no answer".to_owned();
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let limit = remaining.min(Duration::from_secs(1));
        match http_call(&probe, url, method, path, limit).await {
            Ok(status) if (200..300).contains(&status) => return Ok(()),
            Ok(status) => last = format!("status {status}"),
            Err(error) => last = error,
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err(format!(
        "{method} {url}{path}: {last} after {}",
        swift_seconds(timeout)
    ))
}

/// Calls `method` `url``path` once within [`RESET_LIMIT`]; anything but 2xx is an error (`status 500`).
pub async fn reset(url: &str, method: &str, path: &str) -> Result<(), String> {
    reset_with(url, method, path, None).await
}

/// [`reset`] with a node's TLS settings.
pub async fn reset_with(
    url: &str,
    method: &str,
    path: &str,
    tls: Option<&crate::env::ClientTls>,
) -> Result<(), String> {
    let http = http_out::client_with(Duration::from_secs(5), true, tls)?;
    let status = http_call(&http, url, method, path, RESET_LIMIT).await?;
    if !(200..300).contains(&status) {
        return Err(format!("status {status}"));
    }
    Ok(())
}
