// Copyright (c) 2026 the Sarita project authors

//! The live runtime: one multi-threaded Tokio runtime per live command (a run with `--env`, or a suite), owned
//! here and shut down when dropped, so no task outlives it. The run loop and the suite runner stay on the
//! caller's thread and enter the runtime only through [`LiveRuntime::block_on`].

use std::future::Future;
use std::time::Duration;

use tokio::runtime::{Builder, Handle, Runtime};

use crate::LiveError;
use crate::interrupts::{InterruptHandle, Interrupts};

/// The runtime of live runs, and optionally the interrupt watcher and the adapter log.
pub struct LiveRuntime {
    runtime: Option<Runtime>,
    interrupts: Option<Interrupts>,
    #[cfg(feature = "adapter")]
    adapter_log: Option<crate::transport::AdapterLogFile>,
}

impl LiveRuntime {
    /// A runtime without interrupt handling (tests, programs that handle signals themselves).
    pub fn new() -> Result<LiveRuntime, LiveError> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("arena-live")
            .enable_all()
            .build()
            .map_err(|e| LiveError::Runtime(e.to_string()))?;
        Ok(LiveRuntime {
            runtime: Some(runtime),
            interrupts: None,
            #[cfg(feature = "adapter")]
            adapter_log: None,
        })
    }

    /// Writes every message of every adapter session to `path` (`--adapter-log`; created or emptied now). The
    /// format is described in the adapter transport's `log.rs`: one line per message, with time, adapter and
    /// direction; tokens redacted.
    #[cfg(feature = "adapter")]
    pub fn with_adapter_log(mut self, path: &std::path::Path) -> Result<LiveRuntime, LiveError> {
        let file = crate::transport::AdapterLogFile::create(path).map_err(|e| {
            LiveError::Runtime(format!(
                "cannot write the adapter log {}: {e}",
                path.display()
            ))
        })?;
        self.adapter_log = Some(file);
        Ok(self)
    }

    /// The adapter log's handle, when there is one.
    #[cfg(feature = "adapter")]
    pub(crate) fn adapter_log(&self) -> Option<crate::transport::AdapterLog> {
        self.adapter_log
            .as_ref()
            .map(crate::transport::AdapterLogFile::handle)
    }

    /// Also stops every started UUT and hook if Arena gets SIGINT, SIGTERM or SIGHUP, then exits as the signal
    /// would have.
    pub fn with_interrupts(mut self) -> Result<LiveRuntime, LiveError> {
        let interrupts = Interrupts::install().map_err(|e| LiveError::Runtime(e.to_string()))?;
        self.interrupts = Some(interrupts);
        Ok(self)
    }

    /// The handle for registering started processes, when interrupts are handled.
    pub fn interrupts(&self) -> Option<InterruptHandle> {
        self.interrupts.as_ref().map(Interrupts::handle)
    }

    /// The runtime's handle.
    pub(crate) fn handle(&self) -> Handle {
        match &self.runtime {
            Some(runtime) => runtime.handle().clone(),
            // Only reached during drop, when nothing runs any more.
            None => Handle::current(),
        }
    }

    /// Runs `future` to completion on the runtime, blocking the calling thread (never a runtime thread).
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        self.handle().block_on(future)
    }
}

impl Drop for LiveRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_secs(2));
        }
        // After the runtime, so every line its tasks wrote is in the file.
        #[cfg(feature = "adapter")]
        drop(self.adapter_log.take());
    }
}
