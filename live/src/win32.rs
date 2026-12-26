// Copyright (c) 2026 the Sarita project authors

//! Every Windows system call Arena makes for process control and console events, and the only `unsafe` code of the
//! crate. Handles are owned by [`OwnedHandle`]s, closed when dropped; every
//! return value is checked. Each `unsafe` block says why it is sound.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Console::{
    CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, GenerateConsoleCtrlEvent,
    SetConsoleCtrlHandler,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};
use windows_sys::core::BOOL;

/// The creation flag that makes a spawned program the leader of a new console process group.
pub(crate) const CREATE_NEW_PROCESS_GROUP: u32 =
    windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP;

/// The exit code of a process that ended on Ctrl-C (`STATUS_CONTROL_C_EXIT`), as Arena's own when interrupted.
pub(crate) const STATUS_CONTROL_C_EXIT: u32 = 0xC000_013A;

/// A `BOOL` result as `io::Result`: nonzero is success, zero means the reason is in `GetLastError`.
fn check(result: BOOL) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Takes ownership of a handle a call has just returned; null is the call's failure.
fn owned(raw: HANDLE) -> io::Result<OwnedHandle> {
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is non-null and was just returned by a call that gives its caller a new handle to own; nothing
    // else holds or closes it, so the `OwnedHandle` is its only owner and closes it exactly once.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

/// A handle to a process Arena started (terminate, set quota for job assignment, query, wait).
#[derive(Debug)]
pub(crate) struct Process(OwnedHandle);

impl Process {
    /// Opens the process `pid`. Called while Arena still holds the child's own handle, so the id cannot have been
    /// reused by another process.
    pub(crate) fn open(pid: u32) -> io::Result<Process> {
        let access = PROCESS_TERMINATE
            | PROCESS_SET_QUOTA
            | PROCESS_QUERY_LIMITED_INFORMATION
            | PROCESS_SYNCHRONIZE;
        // SAFETY: plain values in, a new handle or null out; no memory is passed.
        let raw = unsafe { OpenProcess(access, 0, pid) };
        owned(raw).map(Process)
    }

    /// Whether it is still running (`true` when that cannot be learnt, so it is not given up on too early).
    pub(crate) fn is_running(&self) -> bool {
        // SAFETY: the handle is open for as long as `self` lives and has SYNCHRONIZE access; a zero timeout never
        // blocks.
        let waited = unsafe { WaitForSingleObject(self.raw(), 0) };
        // Signalled: it has exited. WAIT_TIMEOUT: running; WAIT_FAILED: unknown, counted as running.
        waited != WAIT_OBJECT_0
    }

    /// Ends it with exit code `code`.
    pub(crate) fn terminate(&self, code: u32) -> io::Result<()> {
        // SAFETY: the handle is open and has PROCESS_TERMINATE access.
        check(unsafe { TerminateProcess(self.raw(), code) })
    }

    fn raw(&self) -> HANDLE {
        self.0.as_raw_handle()
    }
}

/// A Job Object: the program Arena started and every process it starts afterwards.
#[derive(Debug)]
pub(crate) struct Job(OwnedHandle);

impl Job {
    /// A new, unnamed job; with `kill_on_close`, its processes end when its last handle is closed (Arena ends, or
    /// drops the record of the program).
    pub(crate) fn new(kill_on_close: bool) -> io::Result<Job> {
        // SAFETY: null security attributes (the defaults) and a null name (unnamed) are documented as valid; the call
        // returns a new handle or null.
        let job = Job(owned(unsafe {
            CreateJobObjectW(std::ptr::null(), std::ptr::null())
        })?);
        if kill_on_close {
            // SAFETY: a plain C struct of integers, for which all-zero is a valid value ("no limits").
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                .unwrap_or(u32::MAX);
            // SAFETY: the pointer is to a live struct of the class named, and `size` is its size; the call only reads it.
            check(unsafe {
                SetInformationJobObject(
                    job.raw(),
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast::<c_void>(),
                    size,
                )
            })?;
        }
        Ok(job)
    }

    /// Puts `process` (and so everything it starts from now on) into the job.
    pub(crate) fn assign(&self, process: &Process) -> io::Result<()> {
        // SAFETY: both handles are open; the process handle has PROCESS_SET_QUOTA and PROCESS_TERMINATE access.
        check(unsafe { AssignProcessToJobObject(self.raw(), process.raw()) })
    }

    /// Ends every process of the job with exit code `code`.
    pub(crate) fn terminate(&self, code: u32) -> io::Result<()> {
        // SAFETY: the handle is open and was created by this process with all access.
        check(unsafe { TerminateJobObject(self.raw(), code) })
    }

    /// How many processes of the job are still running.
    pub(crate) fn active_processes(&self) -> io::Result<u32> {
        // SAFETY: a plain C struct of integers, for which all-zero is a valid value.
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        let size =
            u32::try_from(size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>()).unwrap_or(u32::MAX);
        // SAFETY: the pointer is to a live, writable struct of the class named and `size` is its size; the returned
        // length is not asked for (null is allowed).
        check(unsafe {
            QueryInformationJobObject(
                self.raw(),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast::<c_void>(),
                size,
                std::ptr::null_mut(),
            )
        })?;
        Ok(info.ActiveProcesses)
    }

    fn raw(&self) -> HANDLE {
        self.0.as_raw_handle()
    }
}

/// Sends `CTRL_BREAK_EVENT` to the console process group `group` (the id of its leader). Fails when Arena has no
/// console or does not share the group's console.
pub(crate) fn ctrl_break(group: u32) -> io::Result<()> {
    if group == 0 {
        // Group 0 would be every process on Arena's console, Arena included.
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    // SAFETY: plain values; no memory is passed.
    check(unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, group) })
}

/// The console event that arrived and was not yet taken, plus one (0: none).
static PENDING_EVENT: AtomicU32 = AtomicU32::new(0);

/// How long the handler holds a console close back, so the watcher can stop what Arena started (Windows ends the
/// process about 5 s after a close event regardless).
const CLOSE_HOLD: Duration = Duration::from_millis(4500);

/// The console control handler: runs on a thread Windows creates. Ctrl-C and Ctrl-Break are handled (Arena does not
/// end at once; the interrupt watcher stops what it started and exits); a console close is held back while the
/// watcher does that. Other events go to the next handler.
extern "system" fn on_console_event(event: u32) -> BOOL {
    match event {
        CTRL_C_EVENT | CTRL_BREAK_EVENT => {
            PENDING_EVENT.store(event.saturating_add(1), Ordering::SeqCst);
            1
        }
        CTRL_CLOSE_EVENT => {
            PENDING_EVENT.store(event.saturating_add(1), Ordering::SeqCst);
            std::thread::sleep(CLOSE_HOLD);
            1
        }
        _ => 0,
    }
}

/// Installs [`on_console_event`].
pub(crate) fn install_console_handler() -> io::Result<()> {
    PENDING_EVENT.store(0, Ordering::SeqCst);
    // SAFETY: the routine is a `'static` function with the documented handler signature, safe to call on any thread.
    check(unsafe { SetConsoleCtrlHandler(Some(on_console_event), 1) })
}

/// Removes [`on_console_event`].
pub(crate) fn remove_console_handler() -> io::Result<()> {
    // SAFETY: as for installing; removing a handler that is not installed fails with an error, not undefined behaviour.
    check(unsafe { SetConsoleCtrlHandler(Some(on_console_event), 0) })
}

/// The console event that arrived since the last call (`CTRL_C_EVENT`, `CTRL_BREAK_EVENT`, `CTRL_CLOSE_EVENT`).
pub(crate) fn take_console_event() -> Option<u32> {
    match PENDING_EVENT.swap(0, Ordering::SeqCst) {
        0 => None,
        event => Some(event.saturating_sub(1)),
    }
}
