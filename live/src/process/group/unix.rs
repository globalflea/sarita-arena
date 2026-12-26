// Copyright (c) 2026 the Sarita project authors

//! Unix: what Arena signals to stop a process it started: its process group, so children it spawned (`npm start`, a
//! wrapper script, workers) stop with it; or only its pid where it is not a group leader. Processes are started as
//! leaders of a new group (`process_group(0)`), which is checked, not assumed.

use std::process::ExitStatus;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::{Pid, getpgid};

/// What a stop sent, as `UUT_STOPPED`'s `sent` shows it: a crash.
pub(crate) const SENT_KILL: &str = "SIGKILL";
/// A stop that ended on the polite request.
pub(crate) const SENT_ASK: &str = "SIGTERM";
/// A stop that had to kill after the grace period.
pub(crate) const SENT_ASK_THEN_KILL: &str = "SIGTERM, then SIGKILL";
/// A stop whose polite request could not be sent (never on Unix: a signal can always be sent).
pub(crate) const SENT_KILL_UNASKED: &str = "SIGKILL";

/// The target of `kill(2)` for one started process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KillTarget {
    /// Its process group (id = its pid).
    Group(i32),
    /// Only the process.
    Process(i32),
}

impl KillTarget {
    /// The target for a process that was just started.
    pub fn of(pid: i32) -> KillTarget {
        match getpgid(Some(Pid::from_raw(pid))) {
            Ok(group) if group.as_raw() == pid => KillTarget::Group(pid),
            _ => KillTarget::Process(pid),
        }
    }

    /// The target for a process whose life Arena owns (a UUT, an adapter): on Unix the same as [`of`](Self::of).
    pub fn of_owned(pid: i32) -> KillTarget {
        KillTarget::of(pid)
    }

    /// Asks it to stop (SIGTERM); whether the request could be sent (always on Unix).
    pub fn ask_to_stop(self) -> bool {
        self.send(Signal::SIGTERM);
        true
    }

    /// Ends it at once (SIGKILL).
    pub fn kill(self) {
        self.send(Signal::SIGKILL);
    }

    /// The key the interrupt watcher files it under.
    pub fn key(self) -> i64 {
        i64::from(self.raw())
    }

    /// Sends `signal`; "nothing left to signal" is the expected outcome once the process has gone.
    pub fn send(self, signal: Signal) {
        let _ = match self {
            KillTarget::Group(id) => killpg(Pid::from_raw(id), signal),
            KillTarget::Process(pid) => kill(Pid::from_raw(pid), signal),
        };
    }

    /// Whether a process of the group (or the process) is still running. A group outlives its leader when the
    /// leader's children keep running after it exits. A zombie does not count: it has ended and only waits for its
    /// parent to collect it. Where that parent is a PID 1 that does not reap orphans (a container started with
    /// `tail -f /dev/null`, as GitHub's job containers are), a child of the UUT stays a zombie for good, and kill(2)
    /// still finds it.
    pub fn is_alive(self) -> bool {
        let probe = match self {
            KillTarget::Group(id) => killpg(Pid::from_raw(id), None),
            KillTarget::Process(pid) => kill(Pid::from_raw(pid), None),
        };
        matches!(probe, Ok(()) | Err(Errno::EPERM)) && self.has_running_member().unwrap_or(true)
    }

    /// On Linux, from /proc: whether a process of the target is in any state but zombie or dead; `None` where that
    /// cannot be read (and on other systems, where orphans are reaped by launchd).
    fn has_running_member(self) -> Option<bool> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let entries = std::fs::read_dir("/proc").ok()?;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(pid) = name.to_str().and_then(|n| n.parse::<i32>().ok()) else {
                continue;
            };
            // Gone meanwhile: skip it.
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            let Some((state, group)) = parse_stat(&stat) else {
                continue;
            };
            let member = match self {
                KillTarget::Group(id) => group == id,
                KillTarget::Process(id) => pid == id,
            };
            if member && state != 'Z' && state != 'X' {
                return Some(true);
            }
        }
        Some(false)
    }

    /// The group id to register for interruption (`-pid` for a single process, as kill(2) takes groups).
    pub fn raw(self) -> i32 {
        match self {
            KillTarget::Group(id) => id.saturating_neg(),
            KillTarget::Process(pid) => pid,
        }
    }

    /// The target registered as [`raw`](Self::raw).
    pub fn from_raw(raw: i32) -> KillTarget {
        if raw < 0 {
            KillTarget::Group(raw.saturating_neg())
        } else {
            KillTarget::Process(raw)
        }
    }
}

/// The state and process group from a `/proc/<pid>/stat` line: `pid (comm) state ppid pgrp …`, where `comm` may
/// hold spaces and parentheses, so the fields are read after the last `)`.
fn parse_stat(stat: &str) -> Option<(char, i32)> {
    let (_, rest) = stat.rsplit_once(')')?;
    let mut fields = rest.split_whitespace();
    let state = fields.next()?.chars().next()?;
    let group = fields.nth(1)?.parse().ok()?;
    Some((state, group))
}

/// Blocking stop of `targets` for paths that cannot wait asynchronously (an interrupt, a `Drop`): SIGTERM, then
/// SIGKILL to what is left after `grace`.
pub fn terminate_blocking(targets: &[KillTarget], grace: Duration) {
    for target in targets {
        target.send(Signal::SIGTERM);
    }
    let deadline = Instant::now() + grace;
    while targets.iter().any(|t| t.is_alive()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    for target in targets.iter().filter(|t| t.is_alive()) {
        target.send(Signal::SIGKILL);
    }
}

/// The signal that ended a process, if one did.
pub(crate) fn exit_signal(status: &ExitStatus) -> Option<i32> {
    std::os::unix::process::ExitStatusExt::signal(status)
}

/// The signal's name (`SIGKILL`), when a signal ended it.
pub(crate) fn exit_marker(_code: Option<i32>, signal: Option<i32>) -> Option<String> {
    let signal = signal?;
    Some(
        Signal::try_from(signal)
            .map_or_else(|_| format!("signal {signal}"), |s| s.as_str().to_owned()),
    )
}

#[cfg(test)]
mod tests {
    use super::parse_stat;

    #[test]
    fn stat_lines_are_read_after_the_last_parenthesis() {
        assert_eq!(parse_stat("42 (sleep) Z 1 40 2 0"), Some(('Z', 40)));
        assert_eq!(parse_stat("7 (a) b (c)) S 1 7 7"), Some(('S', 7)));
        assert_eq!(parse_stat("garbage"), None);
    }
}
