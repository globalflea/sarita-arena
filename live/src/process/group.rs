// Copyright (c) 2026 the Sarita project authors

//! What Arena stops a process it started with, and how a process ended, behind one small interface per platform:
//! [`KillTarget`] (created right after the spawn; asked to stop, killed, probed for liveness; filed with the interrupt
//! watcher under its key), [`terminate_blocking`], the labels of what a stop sent, and the exit description.
//!
//! - Unix (`group/unix.rs`): the process group (SIGTERM, SIGKILL, `kill(2)` probes, `/proc` on Linux).
//! - Windows (`group/windows.rs`): a Job Object holding the program and everything it starts, `CTRL_BREAK_EVENT` to
//!   its console process group, `TerminateJobObject`; liveness from the process and job handles.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use self::unix::{KillTarget, terminate_blocking};
#[cfg(unix)]
pub(crate) use self::unix::{
    SENT_ASK, SENT_ASK_THEN_KILL, SENT_KILL, SENT_KILL_UNASKED, exit_marker, exit_signal,
};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use self::windows::{KillTarget, terminate_blocking};
#[cfg(windows)]
pub(crate) use self::windows::{
    SENT_ASK, SENT_ASK_THEN_KILL, SENT_KILL, SENT_KILL_UNASKED, exit_marker, exit_signal,
};

/// The exit code Arena terminates a Windows program with (for the Windows tests).
#[cfg(all(test, windows))]
pub(crate) fn windows_terminated_exit_code() -> u32 {
    self::windows::TERMINATED_EXIT_CODE
}
