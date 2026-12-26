// Copyright (c) 2026 the Sarita project authors

//! Unix: SIGINT, SIGTERM and SIGHUP through `signal-hook`'s iterator; Arena then dies of the signal.

use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::iterator::Handle;

/// The signals the watcher waits for.
pub(super) struct Signals(signal_hook::iterator::Signals);

/// Closes [`Signals`] from another thread (the watcher then returns).
pub(super) struct Closer(Handle);

impl Signals {
    /// Installs the handlers for SIGINT, SIGTERM and SIGHUP.
    pub(super) fn install() -> std::io::Result<(Signals, Closer)> {
        let signals = signal_hook::iterator::Signals::new([SIGINT, SIGTERM, SIGHUP])?;
        let handle = signals.handle();
        Ok((Signals(signals), Closer(handle)))
    }

    /// A signal that arrived, if one did.
    pub(super) fn pending(&mut self) -> Option<i32> {
        self.0.pending().next()
    }

    /// Whether [`Closer::close`] was called.
    pub(super) fn is_closed(&self) -> bool {
        self.0.handle().is_closed()
    }
}

impl Closer {
    /// Closes the signal handle.
    pub(super) fn close(&self) {
        self.0.close();
    }
}

/// Dies of the signal as without a handler (the handler is reset to the default, then raised).
pub(super) fn die(signal: i32) -> ! {
    let _ = signal_hook::low_level::emulate_default_handler(signal);
    std::process::exit(128_i32.saturating_add(signal));
}
