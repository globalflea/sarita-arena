// Copyright (c) 2026 the Sarita project authors

//! Stopping what Arena started when Arena itself is interrupted (SIGINT, SIGTERM, SIGHUP), and removing the socket
//! folders of local adapters. Each UUT, hook and local adapter runs in its own process group, so a Ctrl-C in the terminal reaches only Arena; on one of these signals Arena stops
//! every registered group (SIGTERM, then SIGKILL after 3 s; Swift sent SIGTERM only) and then dies of the signal
//! as it would have (exit status 128 + signal in a shell). SIGKILL of Arena cannot be handled.
//!
//! On Windows (`interrupts/windows.rs`), Ctrl-C, Ctrl-Break and closing the console take the same path: every
//! registered program is stopped (`CTRL_BREAK_EVENT`, then its Job Object terminated after 3 s) and Arena exits with
//! `STATUS_CONTROL_C_EXIT`, as a program ended by Ctrl-C does.
//!
//! One watcher thread owns the set of groups; processes register and unregister over a channel, so nothing is
//! shared behind a lock. [`Interrupts`] owns the thread: dropping it closes the signal handle and joins it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::process::group::{KillTarget, terminate_blocking};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use self::unix as os;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows as os;

use self::os::{Closer, Signals};

enum Registration {
    Add(KillTarget),
    Remove(i64),
    AddFolder(PathBuf),
    RemoveFolder(PathBuf),
}

/// A handle that registers started process groups with the watcher.
#[derive(Debug, Clone)]
pub struct InterruptHandle {
    registry: Sender<Registration>,
}

impl InterruptHandle {
    /// Stop `target` if Arena is interrupted.
    pub fn register(&self, target: &KillTarget) {
        let _ = self.registry.send(Registration::Add(target.to_owned()));
    }

    /// `target` was stopped (or left alone on purpose).
    pub fn unregister(&self, target: &KillTarget) {
        let _ = self.registry.send(Registration::Remove(target.key()));
    }

    /// Remove `folder` (an adapter's socket folder) if Arena is interrupted, after stopping the groups.
    pub fn register_folder(&self, folder: PathBuf) {
        let _ = self.registry.send(Registration::AddFolder(folder));
    }

    /// `folder` was removed.
    pub fn unregister_folder(&self, folder: PathBuf) {
        let _ = self.registry.send(Registration::RemoveFolder(folder));
    }
}

/// The interrupt watcher: installed by the command-line tool for live runs and suites.
pub struct Interrupts {
    handle: Closer,
    registry: Sender<Registration>,
    thread: Option<JoinHandle<()>>,
}

impl Interrupts {
    /// Installs the handlers for SIGINT, SIGTERM and SIGHUP (Windows: Ctrl-C, Ctrl-Break, console close) and starts
    /// the watcher thread.
    pub fn install() -> std::io::Result<Interrupts> {
        let (signals, handle) = Signals::install()?;
        let (registry, registrations) = channel();
        let thread = std::thread::Builder::new()
            .name("arena-interrupts".into())
            .spawn(move || watch(signals, registrations))?;
        Ok(Interrupts {
            handle,
            registry,
            thread: Some(thread),
        })
    }

    /// A handle for registering process groups.
    pub fn handle(&self) -> InterruptHandle {
        InterruptHandle {
            registry: self.registry.clone(),
        }
    }
}

impl Drop for Interrupts {
    fn drop(&mut self) {
        self.handle.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn watch(mut signals: Signals, registrations: Receiver<Registration>) {
    let mut groups = BTreeMap::new();
    let mut folders = BTreeSet::new();
    loop {
        match registrations.recv_timeout(Duration::from_millis(25)) {
            Ok(Registration::Add(target)) => {
                groups.insert(target.key(), target);
            }
            Ok(Registration::Remove(key)) => {
                groups.remove(&key);
            }
            Ok(Registration::AddFolder(folder)) => {
                folders.insert(folder);
            }
            Ok(Registration::RemoveFolder(folder)) => {
                folders.remove(&folder);
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {}
        }
        if let Some(signal) = signals.pending() {
            let targets: Vec<KillTarget> = groups.values().cloned().collect();
            terminate_blocking(&targets, Duration::from_secs(3));
            for folder in &folders {
                let _ = std::fs::remove_dir_all(folder);
            }
            os::die(signal);
        }
        if signals.is_closed() {
            return;
        }
    }
}
