// Copyright (c) 2026 the Sarita project authors

//! A UUT Arena starts itself (Swift `UUTProcess`, as fixed on 2026-11-12): `start` runs through
//! `/bin/sh -c "exec …"` (Windows: `cmd /C`, [`spawn`]) in `cwd`, with the environment's `env` added and stdin closed, as the leader of a new
//! process group. Its output is read line by line (the last 20 lines kept for errors; with `logs: capture` each
//! line also goes to the attached run). A waiter task reaps it the moment it exits. Stopping signals the whole
//! group (SIGTERM, SIGKILL after 5 s), reads the output to its end (at most 1 s more) and ends the reader; it can
//! be called any number of times, and dropping a process that was not stopped kills its group. A stopped node can
//! be started again (`chaos crash|stop … restart after`, `chaos start`): the same command, directory and
//! environment, a new process group, and its output goes on into the same tail and the same run.
//!
//! Platform code sits behind small interfaces: [`spawn`] (the shell, the new group, the output pipe) and [`group`]
//! (stopping, killing, liveness, the exit description).

pub(crate) mod command;
pub mod group;
pub mod output;
pub(crate) mod spawn;
mod stop;

use std::collections::VecDeque;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use sarita_arena::run::Inbound;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use self::group::{KillTarget, exit_signal, terminate_blocking};
pub use self::stop::{Ended, Stopped};
use crate::LiveError;
use crate::env::UutSpec;
use crate::interrupts::InterruptHandle;

mod accepting;
mod reachable;
#[cfg(feature = "http")]
mod ready;
#[cfg(feature = "http")]
pub(crate) use self::ready::call as http_call;
#[cfg(all(test, windows))]
mod windows_tests;

struct Running {
    target: KillTarget,
    /// How the process ended, once it has.
    exit: watch::Receiver<Option<Ended>>,
    waiter: JoinHandle<()>,
    /// The output reader, until it has been joined (a finished handle must not be polled again).
    reader: Option<JoinHandle<()>>,
}

impl Running {
    /// Waits (at most `limit`) until the output reader has seen end of file.
    async fn join_reader(&mut self, limit: Duration) {
        if let Some(reader) = self.reader.as_mut()
            && tokio::time::timeout(limit, reader).await.is_ok()
        {
            self.reader = None;
        }
    }

    /// Ends the reader (a process that left the group may still hold the pipe) and the waiter.
    fn abort(&mut self) {
        if let Some(reader) = self.reader.take() {
            reader.abort();
        }
        self.waiter.abort();
    }
}

/// One real node Arena may start, check, reset and stop.
pub struct UutProcess {
    spec: UutSpec,
    tail: watch::Receiver<VecDeque<String>>,
    tail_sender: Arc<watch::Sender<VecDeque<String>>>,
    log_target: watch::Sender<Option<UnboundedSender<Inbound>>>,
    running: Option<Running>,
    pid: Option<i32>,
    /// When the running process was started.
    started_at: Option<std::time::Instant>,
    interrupts: Option<InterruptHandle>,
}

impl UutProcess {
    /// A node that is not started yet; with `interrupts`, it is stopped if Arena is interrupted.
    pub fn new(spec: UutSpec, interrupts: Option<InterruptHandle>) -> UutProcess {
        let (tail_sender, tail) = watch::channel(VecDeque::new());
        let (log_target, _) = watch::channel(None);
        UutProcess {
            spec,
            tail,
            tail_sender: Arc::new(tail_sender),
            log_target,
            running: None,
            pid: None,
            started_at: None,
            interrupts,
        }
    }

    /// The node's settings.
    pub fn spec(&self) -> &UutSpec {
        &self.spec
    }

    /// The run that receives output lines from now on (`None` between scenarios).
    pub fn attach(&self, inbox: Option<UnboundedSender<Inbound>>) {
        self.log_target.send_replace(inbox);
    }

    /// Starts the node if it has a `start` command and is not running (not started yet, or stopped). Call inside
    /// the live runtime.
    pub fn start(&mut self) -> Result<(), LiveError> {
        let Some(command) = self.spec.start.clone() else {
            return Ok(());
        };
        if self.running.is_some() {
            return Ok(());
        }
        let tail_sender = Arc::clone(&self.tail_sender);
        let failed =
            |e: std::io::Error| LiveError::LaunchFailed(self.spec.name.clone(), e.to_string());
        let (reader, writer) = std::io::pipe().map_err(failed)?;
        // `exec` replaces the shell, so the node keeps the pid it was started with: the id of its new group.
        let mut shell = tokio::process::Command::from(spawn::shell(&command, true));
        shell
            .envs(&self.spec.env)
            .stdin(Stdio::null())
            .stdout(writer.try_clone().map_err(failed)?)
            .stderr(writer)
            .kill_on_drop(false);
        if let Some(cwd) = &self.spec.cwd {
            shell.current_dir(cwd);
        }
        let spawned = shell.spawn();
        // Our copies of the pipe's writing end go with the command, so end of file comes when the node's do.
        drop(shell);
        let mut child = spawned.map_err(failed)?;
        let pipe = spawn::output_pipe(reader).map_err(failed)?;
        let pid = child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .unwrap_or(0);
        let target = KillTarget::of_owned(pid);
        if let Some(interrupts) = &self.interrupts {
            interrupts.register(&target);
        }
        let (exit_sender, exit) = watch::channel(None);
        let waiter = tokio::spawn(async move {
            let ended = match child.wait().await {
                Ok(status) => Ended {
                    code: status.code(),
                    signal: exit_signal(&status),
                },
                Err(_) => Ended {
                    code: Some(-1),
                    signal: None,
                },
            };
            let _ = exit_sender.send(Some(ended));
        });
        let (node, capture) = (self.spec.name.clone(), self.spec.capture_logs);
        let target_lines = self.log_target.subscribe();
        let reader = tokio::spawn(output::read_lines(
            pipe,
            node,
            capture,
            tail_sender,
            target_lines,
        ));
        self.pid = Some(pid);
        self.started_at = Some(std::time::Instant::now());
        self.running = Some(Running {
            target,
            exit,
            waiter,
            reader: Some(reader),
        });
        Ok(())
    }

    /// The exit status (its code, or the signal that ended it), once the started process has exited.
    pub fn exit_status(&self) -> Option<i32> {
        self.ended().map(Ended::status)
    }

    /// How the started process ended, once it has.
    pub fn ended(&self) -> Option<Ended> {
        self.running.as_ref().and_then(|r| *r.exit.borrow())
    }

    /// Whether a process Arena started is held (running, or ended but not yet collected by `stop`).
    pub fn is_held(&self) -> bool {
        self.running.is_some()
    }

    /// When the running process was started.
    pub(crate) fn started_at(&self) -> Option<std::time::Instant> {
        self.started_at
    }

    /// A receiver that sees the running process end (`None` when there is none).
    pub(crate) fn exit_watch(&self) -> Option<watch::Receiver<Option<Ended>>> {
        self.running.as_ref().map(|r| r.exit.clone())
    }

    /// The interrupt watcher's handle, for commands run on the node's behalf.
    pub(crate) fn interrupts(&self) -> Option<&InterruptHandle> {
        self.interrupts.as_ref()
    }

    /// The run attached now (where output lines go), for commands run on the node's behalf.
    pub(crate) fn log_target(&self) -> output::LogTarget {
        self.log_target.subscribe()
    }

    /// The pid of the started process.
    pub fn pid(&self) -> Option<i32> {
        self.pid
    }

    /// The last lines of output.
    pub fn last_output(&self) -> Vec<String> {
        self.tail.borrow().iter().cloned().collect()
    }

    /// Whether the output reader is still running.
    pub fn is_reading_output(&self) -> bool {
        self.running
            .as_ref()
            .and_then(|r| r.reader.as_ref())
            .is_some_and(|reader| !reader.is_finished())
    }

    /// Waits (at most `limit`) until the output reader has seen end of file.
    async fn output_ended(&mut self, limit: Duration) {
        if let Some(running) = self.running.as_mut() {
            running.join_reader(limit).await;
        }
    }
}

impl Drop for UutProcess {
    fn drop(&mut self) {
        // Never left running: a process that was not stopped (an error path) is killed with its group here.
        if let Some(mut running) = self.running.take() {
            if running.exit.borrow().is_none() || running.target.is_alive() {
                terminate_blocking(
                    std::slice::from_ref(&running.target),
                    Duration::from_secs(2),
                );
            }
            running.abort();
            if let Some(interrupts) = &self.interrupts {
                interrupts.unregister(&running.target);
            }
        }
    }
}
