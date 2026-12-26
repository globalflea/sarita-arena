// Copyright (c) 2026 the Sarita project authors

//! Lending a run's real nodes to keepers, taking them back, and (in a suite) starting again before the next
//! scenario the nodes a scenario left down.

use sarita_arena::run::Inbound;
use tokio::sync::mpsc::UnboundedSender;

use super::{Context, Keepers};
use crate::LiveError;
use crate::bridge::Bridge;
use crate::runtime::LiveRuntime;
use crate::uuts::LiveUuts;

impl LiveUuts {
    /// Lends the nodes to keepers for one run: they carry out the scenario's `chaos
    /// crash|stop|start` and report their changes to `inbox`. Take them back with [`take_back`](Self::take_back).
    pub(crate) fn lend(
        &mut self,
        runtime: &LiveRuntime,
        inbox: UnboundedSender<Inbound>,
        bridge: Bridge,
    ) -> Keepers {
        let context = Context {
            inbox,
            checks: std::sync::Arc::clone(&self.checks),
            bridge,
        };
        Keepers::spawn(runtime, std::mem::take(&mut self.processes), context)
    }

    /// Takes the nodes back after the run, and remembers those the scenario left down.
    pub(crate) fn take_back(&mut self, runtime: &LiveRuntime, keepers: Keepers) {
        self.left_down.clear();
        for kept in keepers.finish(runtime) {
            if kept.left_down {
                self.left_down.push(kept.uut.spec().name.clone());
            }
            self.processes.push(kept.uut);
        }
    }

    /// Before a suite's next scenario: starts again the nodes the previous scenario left down and waits for them to
    /// be ready, as at the first start.
    pub(crate) fn restore(
        &mut self,
        runtime: &LiveRuntime,
        say: &mut dyn FnMut(&str),
    ) -> Result<(), LiveError> {
        let checks = &*self.checks;
        let names = std::mem::take(&mut self.left_down);
        for uut in self
            .processes
            .iter_mut()
            .filter(|u| names.contains(&u.spec().name))
        {
            let command = uut.spec().control.start_again.clone();
            runtime.block_on(async {
                if uut.is_held() {
                    uut.stop().await;
                }
                uut.start()?;
                if let Some(command) = command {
                    let limit = uut.spec().ready_timeout;
                    let log = uut.log_target();
                    let run = crate::process::command::run(
                        &command,
                        uut.spec(),
                        limit,
                        uut.interrupts(),
                        &log,
                    )
                    .await
                    .map_err(|why| LiveError::LaunchFailed(uut.spec().name.clone(), why))?;
                    if !run.succeeded() {
                        let why = format!("`startAgain`: {}", run.failure(limit));
                        return Err(LiveError::LaunchFailed(uut.spec().name.clone(), why));
                    }
                }
                checks.ready(uut).await
            })?;
            say(&format!(
                "   • UUT ready:       {} (started again: the previous scenario left it down)",
                uut.spec().name
            ));
        }
        Ok(())
    }
}
