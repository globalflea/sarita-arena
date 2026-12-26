// Copyright (c) 2026 the Sarita project authors

//! Waiting until a node accepts a TCP connection: the readiness probe of a described protocol over TCP.

use std::time::Duration;

use tokio::net::TcpStream;
use tokio::time::Instant;

use super::UutProcess;
use crate::LiveError;
use crate::env::swift_seconds;

impl UutProcess {
    /// Tries to connect to `url` (`tcp://host:port`) until it accepts, the process exits, or `deadline` passes; at most
    /// 1 s per attempt, 100 ms apart, as a `ready` check over HTTP. The connection is closed at once.
    pub(crate) async fn wait_until_accepting_by(
        &mut self,
        deadline: Instant,
    ) -> Result<(), LiveError> {
        let url = self.spec.url.clone();
        let address = url.strip_prefix("tcp://").unwrap_or(&url);
        let mut last = "no answer".to_owned();
        while Instant::now() < deadline {
            if let Some(status) = self.exit_status() {
                self.output_ended(Duration::from_secs(1)).await;
                return Err(self.exited(status));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let limit = remaining.min(Duration::from_secs(1));
            match tokio::time::timeout(limit, TcpStream::connect(address)).await {
                Ok(Ok(_)) => return Ok(()),
                Ok(Err(error)) => last = error.to_string(),
                Err(_) => last = format!("no answer within {}", swift_seconds(limit)),
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(LiveError::NotReady(
            self.spec.name.clone(),
            format!(
                "connecting to {url}: {last} after {}; {}",
                swift_seconds(self.spec.ready_timeout),
                self.diagnosis()
            ),
        ))
    }
}
