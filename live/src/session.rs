// Copyright (c) 2026 the Sarita project authors

//! One scenario's live I/O: the run's transports (HTTP listeners and client, MQTT clients, adapter links) and the
//! dispatcher that owns them, all tasks of the live runtime owned here. Adapter links are started first
//! ([`Session::start_adapters`]), because `${Node.url}` of a node behind an adapter is only known from its `Ready`.
//! [`Session::finish`] answers every request still waiting, finishes the transports and closes them; dropping a
//! session that was not finished aborts its tasks and kills what it started, so nothing outlives it.

use std::collections::BTreeMap;
use std::time::Duration;

use sarita_arena::run::Inbound;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::LiveError;
use crate::bridge::{Bridge, Command};
use crate::clock::{RunEpoch, WallClock};
use crate::dispatch::{Dispatcher, Transports};
use crate::env::LivePlan;
use crate::runtime::LiveRuntime;
use crate::sockets::Sockets;

/// The live I/O of one run.
pub(crate) struct Session {
    commands: UnboundedSender<Command>,
    command_receiver: Option<UnboundedReceiver<Command>>,
    inbox: UnboundedSender<Inbound>,
    clock_inbox: Option<UnboundedReceiver<Inbound>>,
    stop: Option<oneshot::Sender<()>>,
    dispatcher: Option<JoinHandle<(Vec<String>, Transports)>>,
    /// Adapter links started before the dispatcher, until it takes them.
    adapters: Transports,
    /// The transports, back from the dispatcher once it stopped, until they are closed.
    finished: Transports,
    /// The run's time 0 (set by the clock's first reading), for adapter times.
    epoch: RunEpoch,
}

/// What the adapters are told about the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunInfo {
    /// The scenario's name.
    pub(crate) scenario: String,
    /// The run's seed.
    pub(crate) seed: u64,
    /// The environment's tolerance in microseconds.
    pub(crate) tolerance_us: u64,
}

impl Session {
    /// A session with nothing started yet.
    pub(crate) fn new() -> Session {
        let (commands, command_receiver) = unbounded_channel();
        let (inbox, clock_inbox) = unbounded_channel();
        Session {
            commands,
            command_receiver: Some(command_receiver),
            inbox,
            clock_inbox: Some(clock_inbox),
            stop: None,
            dispatcher: None,
            adapters: Vec::new(),
            finished: Vec::new(),
            epoch: RunEpoch::default(),
        }
    }

    /// Starts the adapter links of `plan`, one after another, up to `Ready` (and `ResetDone`). Returns each node's
    /// first address. On an error, the links already started are finished and closed.
    pub(crate) fn start_adapters(
        &mut self,
        runtime: &LiveRuntime,
        plan: &LivePlan,
        run: &RunInfo,
        say: &mut dyn FnMut(&str),
    ) -> Result<BTreeMap<String, String>, LiveError> {
        #[cfg_attr(not(feature = "adapter"), allow(unused_mut))]
        let mut addresses = BTreeMap::new();
        #[cfg(feature = "adapter")]
        if !plan.adapters.is_empty() {
            let context = crate::transport::LinkContext {
                run: crate::transport::adapter_run(run),
                tolerance_us: run.tolerance_us,
                inbox: self.inbox.clone(),
                commands: self.commands.clone(),
                interrupts: runtime.interrupts(),
                log: runtime.adapter_log(),
                default_source: plan
                    .uuts
                    .first()
                    .map_or_else(|| "External".to_owned(), |u| u.name.clone()),
                seed: run.seed,
                epoch: self.epoch.clone(),
            };
            for spec in &plan.adapters {
                match runtime.block_on(crate::transport::start_link(spec, &context, say)) {
                    Ok((transport, given)) => {
                        self.adapters.push(Box::new(transport));
                        addresses.extend(given);
                    }
                    Err(error) => {
                        self.finish(runtime, say);
                        return Err(error);
                    }
                }
            }
        }
        #[cfg(not(feature = "adapter"))]
        let _ = (runtime, plan, run, &say);
        Ok(addresses)
    }

    /// Starts the other transports `plan` needs (`sockets` are bound for it) and the
    /// dispatcher, which takes the adapter links too. On an error, what was already started is finished and closed.
    pub(crate) fn start(
        &mut self,
        runtime: &LiveRuntime,
        plan: &LivePlan,
        sockets: Sockets,
        seed: u64,
        say: &mut dyn FnMut(&str),
    ) -> Result<(), LiveError> {
        let session = self;
        let Some(command_receiver) = session.command_receiver.take() else {
            return Err(LiveError::Runtime("the session was already started".into()));
        };
        let mut transports = Transports::new();
        let started = runtime.block_on(start_transports(
            plan,
            sockets,
            &session.commands,
            &session.inbox,
            seed,
            say,
            &mut transports,
        ));
        transports.append(&mut session.adapters);
        if let Err(error) = started {
            runtime.block_on(async {
                for transport in &mut transports {
                    let _ = transport.finish().await;
                }
                for transport in &mut transports {
                    transport.close().await;
                }
            });
            return Err(error);
        }
        let dispatcher = Dispatcher::new(session.inbox.clone(), transports);
        let (stop, stopped) = oneshot::channel();
        let handle = runtime.handle();
        session.dispatcher = Some(handle.spawn(dispatcher.run(command_receiver, stopped)));
        session.stop = Some(stop);
        Ok(())
    }

    /// Where output lines and errors for this run go.
    pub(crate) fn inbox(&self) -> UnboundedSender<Inbound> {
        self.inbox.clone()
    }

    /// The run loop's handle on the dispatcher.
    pub(crate) fn bridge(&self) -> Bridge {
        Bridge {
            commands: self.commands.clone(),
        }
    }

    /// The run loop's clock, reading this run's inbox (once).
    pub(crate) fn clock(&mut self, runtime: &LiveRuntime) -> Option<WallClock> {
        self.clock_inbox
            .take()
            .map(|inbox| WallClock::new(inbox, runtime.handle(), self.epoch.clone()))
    }

    /// End of run, first part: answers every request still waiting and finishes the transports (MQTT clients
    /// disconnect, reporting problems of a clean disconnect).
    pub(crate) fn finish_exchanges(&mut self, runtime: &LiveRuntime, say: &mut dyn FnMut(&str)) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(mut dispatcher) = self.dispatcher.take() {
            let (problems, transports) = runtime.block_on(async {
                match tokio::time::timeout(Duration::from_secs(30), &mut dispatcher).await {
                    Ok(Ok(done)) => done,
                    Ok(Err(_)) => (Vec::new(), Vec::new()),
                    Err(_) => {
                        dispatcher.abort();
                        let problem = "the live dispatcher did not stop within 30 s".to_owned();
                        (vec![problem], Vec::new())
                    }
                }
            });
            self.finished.extend(transports);
            for problem in problems {
                say(&format!("   ⚠️ {problem}"));
            }
        }
    }

    /// End of run: [`finish_exchanges`](Self::finish_exchanges), then the transports close (listeners: at most
    /// 2 s each), so the next scenario of a suite can bind their ports again.
    pub(crate) fn finish(&mut self, runtime: &LiveRuntime, say: &mut dyn FnMut(&str)) {
        self.finish_exchanges(runtime, say);
        let mut transports = std::mem::take(&mut self.finished);
        // Adapter links the dispatcher never took (the run did not start): finished and closed too.
        let mut adapters = std::mem::take(&mut self.adapters);
        if !adapters.is_empty() {
            let problems = runtime.block_on(async {
                let mut problems = Vec::new();
                for adapter in &mut adapters {
                    problems.extend(adapter.finish().await);
                }
                problems
            });
            for problem in problems {
                say(&format!("   ⚠️ {problem}"));
            }
            transports.append(&mut adapters);
        }
        runtime.block_on(async {
            for transport in &mut transports {
                transport.close().await;
            }
        });
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(dispatcher) = self.dispatcher.take() {
            dispatcher.abort();
        }
        // Transports abort their servers when dropped.
    }
}

/// Starts each transport the build has, in a fixed order (HTTP listeners, then MQTT clients), into `transports`.
/// Where the build lacks HTTP, its stand-in reports messages to real nodes; anything else that needed a missing
/// protocol was refused when the environment was resolved.
async fn start_transports(
    plan: &LivePlan,
    sockets: Sockets,
    commands: &UnboundedSender<Command>,
    inbox: &UnboundedSender<Inbound>,
    seed: u64,
    say: &mut dyn FnMut(&str),
    transports: &mut Transports,
) -> Result<(), LiveError> {
    #[cfg(feature = "http")]
    transports.push(Box::new(
        crate::transport::HttpTransport::start(plan, sockets.listeners, commands, seed, say)
            .await?,
    ));
    #[cfg(not(feature = "http"))]
    {
        let _ = (seed, commands);
        if let Some(spec) = plan
            .listeners
            .first()
            .filter(|_| !sockets.listeners.is_empty())
        {
            return Err(LiveError::NotInBuild {
                subject: spec.key.clone(),
                protocol: "HTTP",
                feature: "http",
            });
        }
        transports.push(Box::new(crate::transport::Unbuilt {
            protocol: "HTTP",
            feature: "http",
            nodes: plan.base_urls().into_keys().collect(),
        }));
    }
    #[cfg(feature = "wire")]
    if plan.uuts.iter().any(|u| u.described.is_some()) || !plan.described_mocks.is_empty() {
        let sockets = sockets.described;
        let transport = crate::transport::WireTransport::start(plan, sockets, inbox, say).await?;
        transports.push(Box::new(transport));
    }
    #[cfg(feature = "mqtt")]
    transports.push(Box::new(
        crate::transport::MqttTransport::connect(plan, commands, inbox, say).await?,
    ));
    #[cfg(not(feature = "mqtt"))]
    {
        let _ = (inbox, &say);
        if let Some(binding) = plan.mqtt.first() {
            return Err(LiveError::NotInBuild {
                subject: format!("mock {}", binding.instance),
                protocol: "MQTT",
                feature: "mqtt",
            });
        }
    }
    Ok(())
}
