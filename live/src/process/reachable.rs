// Copyright (c) 2026 the Sarita project authors

//! Readiness that does not need HTTP: a node behind an adapter confirmed reachable by its adapter (`AwaitNode`),
//! and the descriptions of a process for readiness errors (shared with `ready.rs`).

use std::time::Duration;

use tokio::time::Instant;

use super::UutProcess;
use crate::LiveError;
use crate::bridge::Awaited;
use crate::env::swift_seconds;

impl UutProcess {
    /// Waits for the adapter `adapter` to confirm the node reachable (`answer`, after Arena sent `AwaitNode`), until
    /// the process exits or `readyTimeout` passes; reported as a `ready` check that never succeeds is. True when the
    /// adapter confirmed it, false when it cannot be asked.
    pub(crate) async fn wait_until_reachable(
        &mut self,
        adapter: &str,
        mut answer: tokio::sync::oneshot::Receiver<Awaited>,
    ) -> Result<bool, LiveError> {
        let deadline = Instant::now() + self.spec.ready_timeout;
        let not_ready = |uut: &Self, why: String| {
            LiveError::NotReady(
                uut.spec.name.clone(),
                format!(
                    "AwaitNode through adapter {adapter}: {why}; {}",
                    uut.diagnosis()
                ),
            )
        };
        loop {
            if let Some(status) = self.exit_status() {
                self.output_ended(Duration::from_secs(1)).await;
                return Err(self.exited(status));
            }
            let tick = Instant::now() + Duration::from_millis(100);
            tokio::select! {
                answered = &mut answer => return match answered {
                    Ok(Awaited::Reachable) => Ok(true),
                    Ok(Awaited::NotAsked) => Ok(false),
                    Ok(Awaited::Failed(why)) => Err(not_ready(self, why)),
                    Ok(Awaited::ResetFailed(why)) => {
                        Err(LiveError::ResetFailed(self.spec.name.clone(), why))
                    }
                    Err(_) => Err(not_ready(self, "the run ended".into())),
                },
                () = tokio::time::sleep_until(tick.min(deadline)) => {}
            }
            if Instant::now() >= deadline {
                let why = format!("no answer after {}", swift_seconds(self.spec.ready_timeout));
                return Err(not_ready(self, why));
            }
        }
    }

    /// The error of a process that exited before it was ready.
    pub(super) fn exited(&self, status: i32) -> LiveError {
        let mut why = format!("the process exited with status {status}");
        let output = self.last_output();
        if !output.is_empty() {
            why.push_str("; last output:\n  ");
            why.push_str(&output.join("\n  "));
        }
        LiveError::NotReady(self.spec.name.clone(), why)
    }

    /// What the process was doing, for errors: started or not, running or not, its last output lines.
    pub(super) fn diagnosis(&self) -> String {
        let Some(pid) = self.pid else {
            return match &self.spec.start {
                None => format!(
                    "Arena did not start it (no `start`): is it running at {}?",
                    self.spec.url
                ),
                Some(_) => "it was not started".to_owned(),
            };
        };
        let state = match self.exit_status() {
            None => format!("running as pid {pid}"),
            Some(status) => format!("exited with status {status}"),
        };
        let output = self.last_output();
        let cwd = self
            .spec
            .cwd
            .as_ref()
            .map_or_else(|| ".".to_owned(), |p| p.display().to_string());
        let shown = if output.is_empty() {
            "no output".to_owned()
        } else {
            format!("last output:\n  {}", output.join("\n  "))
        };
        format!(
            "`{}` in {cwd}: {state}; {shown}",
            self.spec.start.as_deref().unwrap_or_default()
        )
    }
}
