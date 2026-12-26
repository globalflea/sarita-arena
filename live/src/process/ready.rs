// Copyright (c) 2026 the Sarita project authors

//! Waiting for a node's `ready` check and calling its `reset`.

use std::time::Duration;

use tokio::time::Instant;

use super::UutProcess;
use crate::LiveError;
use crate::env::swift_seconds;
use crate::http_out::{describe, read_body};

impl UutProcess {
    /// Polls `ready` until it answers 2xx, the process exits, or `readyTimeout` passes. `probe` must not reuse
    /// connections (`http_out::client(_, false)`): every attempt sees the node as it is now, never an old error.
    pub async fn wait_until_ready(&mut self, probe: &reqwest::Client) -> Result<(), LiveError> {
        let deadline = Instant::now() + self.spec.ready_timeout;
        self.wait_until_ready_by(probe, deadline).await
    }

    /// [`wait_until_ready`](Self::wait_until_ready) with the limit given as a time (a restart's readiness, which
    /// may be interrupted and taken up again).
    pub(crate) async fn wait_until_ready_by(
        &mut self,
        probe: &reqwest::Client,
        deadline: Instant,
    ) -> Result<(), LiveError> {
        let Some((method, path)) = self.spec.ready.clone() else {
            return Ok(());
        };
        let mut last = "no answer".to_owned();
        while Instant::now() < deadline {
            if let Some(status) = self.exit_status() {
                self.output_ended(Duration::from_secs(1)).await;
                return Err(self.exited(status));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let limit = remaining.min(Duration::from_secs(1));
            match self.call(probe, &method, &path, limit).await {
                Ok(status) if (200..300).contains(&status) => return Ok(()),
                Ok(status) => last = format!("status {status}"),
                Err(error) => last = error,
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(LiveError::NotReady(
            self.spec.name.clone(),
            format!(
                "{method} {}{path}: {last} after {}; {}",
                self.spec.url,
                swift_seconds(self.spec.ready_timeout),
                self.diagnosis()
            ),
        ))
    }

    /// Calls `reset` (before each scenario); anything but 2xx is an error.
    pub async fn reset(&self, http: &reqwest::Client) -> Result<(), LiveError> {
        let Some((method, path)) = &self.spec.reset else {
            return Ok(());
        };
        let failed = |why: String| LiveError::ResetFailed(self.spec.name.clone(), why);
        let status = self
            .call(http, method, path, Duration::from_secs(5))
            .await
            .map_err(failed)?;
        if !(200..300).contains(&status) {
            return Err(failed(format!("status {status}")));
        }
        Ok(())
    }

    async fn call(
        &self,
        http: &reqwest::Client,
        method: &str,
        path: &str,
        limit: Duration,
    ) -> Result<u16, String> {
        call(http, &self.spec.url, method, path, limit).await
    }
}

/// One `ready` or `reset` call: `method` `url``path` within `limit`, the body read; its status, or why there is none.
pub(crate) async fn call(
    http: &reqwest::Client,
    url: &str,
    method: &str,
    path: &str,
    limit: Duration,
) -> Result<u16, String> {
    let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| describe(&e))?;
    let url = format!("{url}{path}");
    let attempt = async {
        let response = http
            .request(method, &url)
            .send()
            .await
            .map_err(|e| describe(&e))?;
        let status = response.status().as_u16();
        read_body(response).await?;
        Ok(status)
    };
    match tokio::time::timeout(limit, attempt).await {
        Ok(result) => result,
        Err(_) => Err(format!("no answer within {}", swift_seconds(limit))),
    }
}
