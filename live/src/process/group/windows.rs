// Copyright (c) 2026 the Sarita project authors

//! Windows: what Arena stops a process it started with. The program is spawned as the leader of a new console
//! process group (`CREATE_NEW_PROCESS_GROUP`) and, right after the spawn, put into a Job Object, so everything it
//! starts afterwards is in the job too. A polite stop is `CTRL_BREAK_EVENT` to its group; a kill is
//! `TerminateJobObject` (exit code [`TERMINATED_EXIT_CODE`]). Liveness comes from the job's accounting (how many of
//! its processes still run), not from `/proc`. Where the job cannot be made or the process cannot be put into it,
//! only the process itself is handled (as Unix falls back to the pid where the group is not its own).

use std::process::ExitStatus;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::win32::{Job, Process, ctrl_break};

/// What a stop sent, as `UUT_STOPPED`'s `sent` shows it: a crash (the job terminated at once).
pub(crate) const SENT_KILL: &str = "terminate";
/// A stop that ended on the polite request.
pub(crate) const SENT_ASK: &str = "CTRL_BREAK";
/// A stop that had to terminate the job after the grace period.
pub(crate) const SENT_ASK_THEN_KILL: &str = "CTRL_BREAK, then terminate";
/// A stop whose polite request could not be sent (no shared console, or the group's leader already gone): the job
/// was terminated at once.
pub(crate) const SENT_KILL_UNASKED: &str = "terminate (CTRL_BREAK could not be sent)";

/// The exit code Arena terminates a job with: an application-defined status (customer bit set), which ordinary
/// programs do not exit with, so an exit description can tell that the runner ended the program.
pub(crate) const TERMINATED_EXIT_CODE: u32 = 0xE0A7_0001;
/// What `exitSignal` shows for a program the runner terminated (Windows has no signals; no signal name is made up).
pub(crate) const TERMINATED_MARKER: &str = "terminated by runner";

/// The handles held for one started process.
#[derive(Debug)]
struct Held {
    /// The process (`None` when it could not be opened: it had already ended).
    process: Option<Process>,
    /// Its job (`None` when no job could be made or the process could not be put into it).
    job: Option<Job>,
}

/// What Arena stops one started process with: its job, or only the process.
#[derive(Debug, Clone)]
pub struct KillTarget {
    pid: u32,
    held: Arc<Held>,
}

impl KillTarget {
    /// The target for a process that was just started (a command or hook: what it leaves running outlives the
    /// handle, as on Unix).
    pub fn of(pid: i32) -> KillTarget {
        KillTarget::open(pid, false)
    }

    /// The target for a process whose life Arena owns (a UUT, an adapter): its job is killed when its last handle
    /// is closed, so nothing of it outlives Arena.
    pub fn of_owned(pid: i32) -> KillTarget {
        KillTarget::open(pid, true)
    }

    fn open(pid: i32, kill_on_close: bool) -> KillTarget {
        let pid = u32::try_from(pid).unwrap_or(0);
        let process = if pid == 0 {
            None
        } else {
            Process::open(pid).ok()
        };
        let job = process.as_ref().and_then(|process| {
            let job = Job::new(kill_on_close).ok()?;
            job.assign(process).ok()?;
            Some(job)
        });
        KillTarget {
            pid,
            held: Arc::new(Held { process, job }),
        }
    }

    /// Asks it to stop (`CTRL_BREAK_EVENT` to its group); whether the request could be sent. Nothing is sent once
    /// the group's leader has ended: its id then names no group (and may be reused).
    pub fn ask_to_stop(&self) -> bool {
        let leader_running = self.held.process.as_ref().is_some_and(Process::is_running);
        leader_running && ctrl_break(self.pid).is_ok()
    }

    /// Ends it and everything in its job at once.
    pub fn kill(&self) {
        let _ = match (&self.held.job, &self.held.process) {
            (Some(job), _) => job.terminate(TERMINATED_EXIT_CODE),
            (None, Some(process)) => process.terminate(TERMINATED_EXIT_CODE),
            (None, None) => Ok(()),
        };
    }

    /// Whether a process of the job (or the process) is still running; `true` when that cannot be learnt.
    pub fn is_alive(&self) -> bool {
        match (&self.held.job, &self.held.process) {
            (Some(job), _) => job.active_processes().map_or(true, |n| n > 0),
            (None, Some(process)) => process.is_running(),
            (None, None) => false,
        }
    }

    /// The key the interrupt watcher files it under.
    pub fn key(&self) -> i64 {
        i64::from(self.pid)
    }
}

/// Blocking stop of `targets` for paths that cannot wait asynchronously (an interrupt, a `Drop`): `CTRL_BREAK_EVENT`,
/// then termination of what is left after `grace`; a target that cannot be asked is terminated at once.
pub fn terminate_blocking(targets: &[KillTarget], grace: Duration) {
    for target in targets {
        if !target.ask_to_stop() {
            target.kill();
        }
    }
    let deadline = Instant::now() + grace;
    while targets.iter().any(KillTarget::is_alive) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    for target in targets.iter().filter(|t| t.is_alive()) {
        target.kill();
    }
}

/// Windows has no exit by signal.
pub(crate) fn exit_signal(_status: &ExitStatus) -> Option<i32> {
    None
}

/// [`TERMINATED_MARKER`] when the runner terminated the program (its exit code is [`TERMINATED_EXIT_CODE`]).
pub(crate) fn exit_marker(code: Option<i32>, _signal: Option<i32>) -> Option<String> {
    let terminated = i32::from_ne_bytes(TERMINATED_EXIT_CODE.to_ne_bytes());
    (code == Some(terminated)).then(|| TERMINATED_MARKER.to_owned())
}
