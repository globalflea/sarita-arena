// Copyright (c) 2026 the Sarita project authors

//! One keeper: the state machine of one node during a run (see `mod.rs`).

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::watch;
use tokio::time::Instant;

use super::{Context, Kept, Op, frames, steps};
use crate::LiveError;
use crate::bridge::Command;
use crate::process::{Ended, UutProcess};

/// Where a node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    /// Running (and ready), or a node Arena did not start.
    Up,
    /// Down: by the scenario (`by_scenario`) or by itself; back at `restart_at` when set.
    Down {
        by_scenario: bool,
        restart_at: Option<Instant>,
    },
    /// Started again at `began`; ready by `deadline` or reported as not ready.
    Starting { began: Instant, deadline: Instant },
}

/// What woke the keeper.
enum Event {
    Finish,
    Op(Op),
    Exited(Option<Ended>),
    RestartDue,
    Ready(Result<(), LiveError>),
}

/// Keeps `uut` until the run ends; hands it back with whether the scenario left it down.
pub(super) async fn keep(
    mut uut: UutProcess,
    mut ops: UnboundedReceiver<Op>,
    mut finish: watch::Receiver<bool>,
    context: Arc<Context>,
) -> Kept {
    let mut state = State::Up;
    loop {
        if *finish.borrow() {
            break;
        }
        let event = match state {
            State::Up => {
                let exit = uut.exit_watch();
                tokio::select! {
                    _ = finish.changed() => Event::Finish,
                    op = ops.recv() => op.map_or(Event::Finish, Event::Op),
                    ended = exited(exit) => Event::Exited(ended),
                }
            }
            State::Down { restart_at, .. } => tokio::select! {
                _ = finish.changed() => Event::Finish,
                op = ops.recv() => op.map_or(Event::Finish, Event::Op),
                () = due(restart_at) => Event::RestartDue,
            },
            State::Starting { deadline, .. } => tokio::select! {
                _ = finish.changed() => Event::Finish,
                op = ops.recv() => op.map_or(Event::Finish, Event::Op),
                ready = become_ready(&mut uut, &context, deadline) => Event::Ready(ready),
            },
        };
        state = match event {
            Event::Finish => break,
            Event::Op(op) => act(op, state, &mut uut, &context).await,
            Event::Exited(ended) => {
                report_exit(&uut, ended, &context);
                State::Down {
                    by_scenario: false,
                    restart_at: None,
                }
            }
            Event::RestartDue => steps::begin_start(&mut uut, &context).await,
            Event::Ready(result) => ready(result, state, &uut, &context),
        };
    }
    let left_down = matches!(
        state,
        State::Down {
            by_scenario: true,
            ..
        } | State::Starting { .. }
    );
    Kept { uut, left_down }
}

/// Resolves when the process behind `exit` ends (never when there is none).
async fn exited(exit: Option<watch::Receiver<Option<Ended>>>) -> Option<Ended> {
    let Some(mut exit) = exit else {
        return std::future::pending().await;
    };
    let ended = exit.wait_for(Option::is_some).await.map(|ended| *ended);
    match ended {
        Ok(ended) => ended,
        Err(_) => std::future::pending().await,
    }
}

/// Resolves at `at` (never when it is `None`).
async fn due(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

pub(super) fn send(context: &Context, item: sarita_arena::run::Inbound) {
    let _ = context.inbox.send(item);
}

/// The scenario's action in `state`.
async fn act(op: Op, state: State, uut: &mut UutProcess, context: &Context) -> State {
    let name = uut.spec().name.clone();
    match op {
        Op::Stop {
            kill,
            restart_after,
        } => {
            let running =
                !matches!(state, State::Down { .. }) || (uut.is_held() && uut.ended().is_none());
            if running {
                steps::stop(kill, uut, context).await;
            } else {
                send(
                    context,
                    frames::note(&name, format!("{name} is already down")),
                );
            }
            State::Down {
                by_scenario: true,
                restart_at: restart_after.map(|d| Instant::now() + d),
            }
        }
        Op::Start if matches!(state, State::Down { .. }) => steps::begin_start(uut, context).await,
        Op::Start => {
            send(
                context,
                frames::note(&name, format!("{name} is already running")),
            );
            state
        }
    }
}

/// Waits until the node is ready again: its `ready` check, or for a node behind an adapter that Arena starts, the
/// adapter's `AwaitNode`; without either, at once.
async fn become_ready(
    uut: &mut UutProcess,
    context: &Context,
    deadline: Instant,
) -> Result<(), LiveError> {
    context.checks.ready_by(uut, deadline).await?;
    if let (Some(adapter), Some(_)) = (uut.spec().via.clone(), uut.spec().start.as_ref()) {
        let (answer, answered) = tokio::sync::oneshot::channel();
        context
            .bridge
            .send(Command::Await(uut.spec().name.clone(), answer));
        uut.wait_until_reachable(&adapter, answered).await?;
    }
    Ok(())
}

/// The end of a readiness wait.
fn ready(
    result: Result<(), LiveError>,
    state: State,
    uut: &UutProcess,
    context: &Context,
) -> State {
    let name = uut.spec().name.clone();
    let State::Starting { began, .. } = state else {
        return state;
    };
    match result {
        Ok(()) => {
            send(
                context,
                frames::ready(&name, uut.pid().filter(|_| uut.is_held()), began.elapsed()),
            );
            State::Up
        }
        Err(error) => {
            send(context, frames::error(&name, error.to_string()));
            if let Some(ended) = uut.ended() {
                report_exit(uut, Some(ended), context);
                return State::Down {
                    by_scenario: false,
                    restart_at: None,
                };
            }
            State::Down {
                by_scenario: true,
                restart_at: None,
            }
        }
    }
}

/// A process that ended by itself: `UUT_EXITED`, and with `exit: fail` a runtime failure.
fn report_exit(uut: &UutProcess, ended: Option<Ended>, context: &Context) {
    let name = uut.spec().name.clone();
    let ran = uut.started_at().map_or(Duration::ZERO, |t| t.elapsed());
    send(context, frames::exited(&name, uut.pid(), ended, ran));
    if uut.spec().control.exit_fails {
        let message = format!(
            "{name} exited by itself ({}) after {}",
            frames::how(ended),
            frames::clock(ran)
        );
        send(context, frames::error(&name, message));
    }
}
