// Copyright (c) 2026 the Sarita project authors

//! A keeper's two long steps: stopping a node and starting it again.

use tokio::time::Instant;

use super::task::{State, send};
use super::{Context, frames};
use crate::process::UutProcess;

/// Stops the node: its process group (a crash: SIGKILL at once), or its `stop` command.
pub(super) async fn stop(kill: bool, uut: &mut UutProcess, context: &Context) {
    let name = uut.spec().name.clone();
    let action = if kill { "crash" } else { "stop" };
    if uut.spec().start.is_some() {
        let stopped = uut.stop_with(kill).await;
        let item = frames::stopped(
            &name,
            action,
            stopped.pid,
            Some(stopped.sent),
            stopped.ended,
            stopped.took,
        );
        send(context, item);
        return;
    }
    let Some(command) = uut.spec().control.stop.clone() else {
        return;
    };
    let limit = uut.spec().ready_timeout;
    let log = uut.log_target();
    match crate::process::command::run(&command, uut.spec(), limit, uut.interrupts(), &log).await {
        Ok(run) => {
            send(
                context,
                frames::stopped(&name, action, None, None, run.ended, run.took),
            );
            if !run.succeeded() {
                let why = run.failure(limit);
                send(
                    context,
                    frames::error(&name, format!("the `stop` command of {name} failed: {why}")),
                );
            }
        }
        Err(why) => send(
            context,
            frames::error(
                &name,
                format!("the `stop` command of {name} could not run: {why}"),
            ),
        ),
    }
}

/// Starts the node again: the same `start` command (after collecting what is left of the old process), or its
/// `startAgain` command; readiness is then awaited in the background.
pub(super) async fn begin_start(uut: &mut UutProcess, context: &Context) -> State {
    let name = uut.spec().name.clone();
    let down = State::Down {
        by_scenario: true,
        restart_at: None,
    };
    let began = Instant::now();
    if uut.spec().start.is_some() {
        if uut.is_held() {
            uut.stop_with(false).await;
        }
        if let Err(error) = uut.start() {
            send(
                context,
                frames::error(&name, format!("{name} could not be started again: {error}")),
            );
            return down;
        }
    } else if let Some(command) = uut.spec().control.start_again.clone() {
        let limit = uut.spec().ready_timeout;
        let log = uut.log_target();
        match crate::process::command::run(&command, uut.spec(), limit, uut.interrupts(), &log)
            .await
        {
            Ok(run) if run.succeeded() => {}
            Ok(run) => {
                let why = run.failure(limit);
                send(
                    context,
                    frames::error(
                        &name,
                        format!("the `startAgain` command of {name} failed: {why}"),
                    ),
                );
                return down;
            }
            Err(why) => {
                send(
                    context,
                    frames::error(
                        &name,
                        format!("the `startAgain` command of {name} could not run: {why}"),
                    ),
                );
                return down;
            }
        }
    }
    State::Starting {
        began,
        deadline: began + uut.spec().ready_timeout,
    }
}
