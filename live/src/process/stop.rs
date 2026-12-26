// Copyright (c) 2026 the Sarita project authors

//! Stopping a process Arena started: gracefully (SIGTERM to its group, SIGKILL after 5 s: the end of a run and
//! `chaos stop`) or at once (SIGKILL to its group: `chaos crash`), and how it ended. On Windows: `CTRL_BREAK_EVENT`
//! to its group and termination of its Job Object instead of the signals ([`super::group`]).

use std::time::Duration;

use super::group::{SENT_ASK, SENT_ASK_THEN_KILL, SENT_KILL, SENT_KILL_UNASKED, exit_marker};
use tokio::time::Instant;

use super::{Running, UutProcess};

/// How a process ended: its exit code, or the signal that ended it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    /// The exit code, when it exited.
    pub code: Option<i32>,
    /// The signal that ended it, when one did.
    pub signal: Option<i32>,
}

impl Ended {
    /// The code, or the signal's number (-1 when neither is known).
    pub fn status(self) -> i32 {
        self.code.or(self.signal).unwrap_or(-1)
    }

    /// The signal's name (`SIGKILL`), when a signal ended it. Windows has no signals: there it is `terminated by
    /// runner` when Arena terminated the program, and `None` otherwise.
    pub fn signal_name(self) -> Option<String> {
        exit_marker(self.code, self.signal)
    }
}

/// What a stop did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stopped {
    /// The process's id (`None`: nothing was running).
    pub pid: Option<i32>,
    /// What Arena sent: `SIGKILL`, `SIGTERM`, `SIGTERM, then SIGKILL`, or nothing (it had already ended). On
    /// Windows: `terminate`, `CTRL_BREAK`, `CTRL_BREAK, then terminate`, `terminate (CTRL_BREAK could not be sent)`.
    pub sent: &'static str,
    /// How it ended (`None` when that could not be learnt within the limits).
    pub ended: Option<Ended>,
    /// From the first signal to the process being gone.
    pub took: Duration,
}

impl UutProcess {
    /// Stops a node Arena started and every process of its group: SIGTERM, then SIGKILL after 5 s. The group is
    /// signalled even when the node itself has exited, in case its children still run. Then the output is read
    /// to its end (at most 1 s), so the last lines are kept, and the reader ends. Calling it again does nothing.
    /// Returns whether it ended on SIGTERM (false: it had to be killed).
    pub async fn stop(&mut self) -> bool {
        let sent = self.stop_with(false).await.sent;
        sent != SENT_ASK_THEN_KILL && sent != SENT_KILL_UNASKED
    }

    /// [`stop`](Self::stop), or with `kill` SIGKILL to the whole group at once; what was done and how it ended.
    pub async fn stop_with(&mut self, kill: bool) -> Stopped {
        let pid = self.pid;
        let Some(mut running) = self.running.take() else {
            return Stopped {
                pid: None,
                sent: "",
                ended: None,
                took: Duration::ZERO,
            };
        };
        let began = Instant::now();
        let gone =
            |running: &Running| running.exit.borrow().is_some() && !running.target.is_alive();
        let mut sent = "";
        if !gone(&running) {
            if kill {
                sent = SENT_KILL;
                running.target.kill();
                wait_until(&mut running, Duration::from_secs(2), gone).await;
            } else if !running.target.ask_to_stop() {
                sent = SENT_KILL_UNASKED;
                running.target.kill();
                wait_until(&mut running, Duration::from_secs(2), gone).await;
            } else {
                sent = SENT_ASK;
                if !wait_until(&mut running, Duration::from_secs(5), gone).await {
                    sent = SENT_ASK_THEN_KILL;
                    running.target.kill();
                    wait_until(&mut running, Duration::from_secs(2), gone).await;
                }
            }
        }
        let took = began.elapsed();
        running.join_reader(Duration::from_secs(1)).await;
        // A process that left the group (setsid) may still hold the pipe: stop reading anyway.
        running.abort();
        if let Some(interrupts) = &self.interrupts {
            interrupts.unregister(&running.target);
        }
        let ended = *running.exit.borrow();
        self.started_at = None;
        Stopped {
            pid,
            sent,
            ended,
            took,
        }
    }
}

/// Polls `done` every 20 ms for at most `limit`; whether it became true.
async fn wait_until(
    running: &mut Running,
    limit: Duration,
    done: impl Fn(&Running) -> bool,
) -> bool {
    let deadline = Instant::now() + limit;
    while !done(running) {
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    true
}
