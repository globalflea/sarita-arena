// Copyright (c) 2026 the Sarita project authors

//! A command run on a node's behalf: `stop:` and `startAgain:` of a `uut` Arena did not start. The suite hooks'
//! rules: `/bin/sh -c command` (Windows: `cmd /C`, [`super::spawn`]) in the node's `cwd` (or the current directory) with its `env`, stdin closed, as the
//! leader of a new process group registered for interruption while it runs, its output in a temporary file (a
//! command that leaves a service running must not keep a pipe open), and a time limit after which the whole group
//! gets SIGTERM, then SIGKILL after 2 s. The output's lines go to the run as `UUT_LOG` frames of the node.
//! [`run_group`] is the same runner for a scenario's `shell` action.

use std::collections::BTreeMap;
use std::hash::{BuildHasher, Hasher};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use sarita_arena::run::Inbound;
use tokio::sync::watch;
use tokio::time::Instant;

use super::Ended;
use super::group::{KillTarget, exit_signal};
use super::output::LogTarget;
use crate::env::UutSpec;
use crate::interrupts::InterruptHandle;

/// How a command ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandRun {
    /// Its exit code or signal (`None` when it was stopped at its limit).
    pub(crate) ended: Option<Ended>,
    /// How long it ran.
    pub(crate) took: Duration,
}

impl CommandRun {
    /// Whether it exited with status 0.
    pub(crate) fn succeeded(&self) -> bool {
        self.ended.is_some_and(|e| e.code == Some(0))
    }

    /// Why it failed, for messages (`exit status 3`, `still running after 00:00:05.000 (stopped)`).
    pub(crate) fn failure(&self, limit: Duration) -> String {
        match self.ended {
            Some(ended) => format!("exit status {}", ended.status()),
            None => format!(
                "still running after {} (stopped)",
                crate::keeper::clock(limit)
            ),
        }
    }
}

/// Runs `command` for `spec`'s node within `limit`; its output lines go to `log`. An error when it cannot be run.
pub(crate) async fn run(
    command: &str,
    spec: &UutSpec,
    limit: Duration,
    interrupts: Option<&InterruptHandle>,
    log: &LogTarget,
) -> Result<CommandRun, String> {
    let random = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    let file = std::env::temp_dir().join(format!(
        "arena-uut-{}-{random:016x}.log",
        std::process::id()
    ));
    let place = Place {
        cwd: spec.cwd.as_deref(),
        env: &spec.env,
    };
    let result = run_group(command, &place, limit, interrupts, &file, None).await;
    let text = std::fs::read(&file).unwrap_or_default();
    let _ = std::fs::remove_file(&file);
    let inbox = log.borrow().clone();
    if let Some(inbox) = inbox {
        for line in String::from_utf8_lossy(&text)
            .lines()
            .filter(|l| !l.is_empty())
        {
            let _ = inbox.send(Inbound::Log {
                source: spec.name.clone(),
                line: line.to_owned(),
            });
        }
    }
    result
}

/// Where and with what environment a command runs.
pub(crate) struct Place<'a> {
    /// Its working directory (`None`: the current directory).
    pub(crate) cwd: Option<&'a Path>,
    /// Variables added to the process environment.
    pub(crate) env: &'a BTreeMap<String, String>,
}

/// Runs `command` by `/bin/sh -c` as the leader of a new process group, its output (both streams) in `file`. At
/// `limit`, or when `stop` turns true, the group gets SIGTERM, then (2 s later at most) SIGKILL, so that nothing it
/// started is left; `ended` is then `None`.
pub(crate) async fn run_group(
    command: &str,
    place: &Place<'_>,
    limit: Duration,
    interrupts: Option<&InterruptHandle>,
    file: &Path,
    stop: Option<watch::Receiver<bool>>,
) -> Result<CommandRun, String> {
    let output = std::fs::File::create(file)
        .map_err(|e| format!("cannot create {}: {e}", file.display()))?;
    let copy = output
        .try_clone()
        .map_err(|e| format!("could not run: {e}"))?;
    let mut shell = tokio::process::Command::from(super::spawn::shell(command, false));
    shell
        .envs(place.env)
        .stdin(Stdio::null())
        .stdout(copy)
        .stderr(output)
        .kill_on_drop(false);
    if let Some(cwd) = place.cwd {
        shell.current_dir(cwd);
    }
    let began = Instant::now();
    let mut child = shell.spawn().map_err(|e| format!("could not run: {e}"))?;
    drop(shell);
    let pid = child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .unwrap_or(0);
    let target = KillTarget::of(pid);
    if let Some(interrupts) = interrupts {
        interrupts.register(&target);
    }
    let stopped = async {
        match stop {
            Some(mut stop) => {
                while !*stop.borrow_and_update() {
                    if stop.changed().await.is_err() {
                        std::future::pending::<()>().await;
                    }
                }
            }
            None => std::future::pending::<()>().await,
        }
    };
    let waited = tokio::select! {
        waited = tokio::time::timeout(limit, child.wait()) => waited.ok(),
        () = stopped => None,
    };
    let ended = match waited {
        Some(Ok(status)) => Some(Ended {
            code: status.code(),
            signal: exit_signal(&status),
        }),
        Some(Err(_)) => Some(Ended {
            code: Some(-1),
            signal: None,
        }),
        None => {
            target.ask_to_stop();
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            // Whatever is left of the group (a child that ignores SIGTERM) is killed too.
            target.kill();
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            None
        }
    };
    if let Some(interrupts) = interrupts {
        interrupts.unregister(&target);
    }
    Ok(CommandRun {
        ended,
        took: began.elapsed(),
    })
}
