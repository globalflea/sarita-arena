// Copyright (c) 2026 the Sarita project authors

//! Windows: Ctrl-C, Ctrl-Break and closing the console, through a console control handler (`crate::win32`); Arena
//! then exits with `STATUS_CONTROL_C_EXIT`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::win32;

/// The console events the watcher waits for.
pub(super) struct Signals(Arc<AtomicBool>);

/// Closes [`Signals`] from another thread (the watcher then returns) and removes the handler.
pub(super) struct Closer(Arc<AtomicBool>);

impl Signals {
    /// Installs the console control handler.
    pub(super) fn install() -> std::io::Result<(Signals, Closer)> {
        win32::install_console_handler()?;
        let closed = Arc::new(AtomicBool::new(false));
        Ok((Signals(Arc::clone(&closed)), Closer(closed)))
    }

    /// A console event that arrived, if one did (its number: `CTRL_C_EVENT`, `CTRL_BREAK_EVENT`, `CTRL_CLOSE_EVENT`).
    pub(super) fn pending(&mut self) -> Option<i32> {
        win32::take_console_event().map(|event| i32::try_from(event).unwrap_or(i32::MAX))
    }

    /// Whether [`Closer::close`] was called.
    pub(super) fn is_closed(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

impl Closer {
    /// Removes the handler and tells the watcher to return.
    pub(super) fn close(&self) {
        let _ = win32::remove_console_handler();
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Exits as a program ended by Ctrl-C does.
pub(super) fn die(_event: i32) -> ! {
    std::process::exit(i32::from_ne_bytes(
        win32::STATUS_CONTROL_C_EXIT.to_ne_bytes(),
    ));
}
