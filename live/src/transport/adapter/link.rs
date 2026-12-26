// Copyright (c) 2026 the Sarita project authors

//! Starting one adapter link for a run: reach the adapter, run the session start, then hand the session to an
//! [`AdapterTransport`] and its reader task. Whatever fails is a load error (exit code 2) and leaves nothing behind:
//! a local adapter that was started is stopped and its socket folder removed.

use std::collections::{BTreeMap, BTreeSet};

use sarita_arena::run::Inbound;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use super::awaiting::{Asking, Waiters};
use super::clock::{AdapterClock, BURST, BURST_LIMIT, Estimate};
use super::connect::{LocalAdapter, open};
use super::faults::Faults;
use super::handshake::{Start, handshake};
use super::log::AdapterLog;
use super::proto::{self, Capability};
use super::reader::Reader;
use super::wire::Outbound;
use super::{AdapterTransport, has};
use crate::LiveError;
use crate::body::TraceContext;
use crate::bridge::Command;
use crate::env::{AdapterPlace, AdapterSpec, NodeRole, Secret};
use crate::interrupts::InterruptHandle;

/// A round trip below this is never worth a warning, whatever the tolerance.
const ROUND_TRIP_NOTICE: std::time::Duration = std::time::Duration::from_millis(1);

/// What every link of a run shares.
pub(crate) struct LinkContext {
    /// The run, for `Hello`.
    pub(crate) run: proto::Run,
    /// The environment's tolerance in microseconds, for `Configure`.
    pub(crate) tolerance_us: u64,
    /// The run's inbox.
    pub(crate) inbox: UnboundedSender<Inbound>,
    /// The dispatcher's commands.
    pub(crate) commands: UnboundedSender<Command>,
    /// Where a local adapter's process group and socket folder are registered for interruption.
    pub(crate) interrupts: Option<InterruptHandle>,
    /// The adapter log, with `--adapter-log`.
    pub(crate) log: Option<AdapterLog>,
    /// The sender of requests and events whose `from` is empty (the environment's first uut, or `External`).
    pub(crate) default_source: String,
    /// The run's seed (the trace context of `traceparent`).
    pub(crate) seed: u64,
    /// The run's time 0, for the adapters' times on frames.
    pub(crate) epoch: crate::clock::RunEpoch,
}

/// Starts the link to `spec`'s adapter and brings it to `Ready`. Returns the transport and each node's first
/// address.
pub(crate) async fn start(
    spec: &AdapterSpec,
    context: &LinkContext,
    say: &mut dyn FnMut(&str),
) -> Result<(AdapterTransport, BTreeMap<String, String>), LiveError> {
    let failed = |problem: String| LiveError::AdapterLink {
        adapter: spec.name.clone(),
        problem,
    };
    let deadline = Instant::now() + spec.start_timeout;
    let (channel, local) = open(spec, context.interrupts.clone(), &context.inbox, deadline).await;
    let token = match &spec.place {
        AdapterPlace::Remote { token, .. } => token.clone(),
        AdapterPlace::Local { .. } => Secret::default(),
    };
    let (outbound, stream, failures) =
        Outbound::new(&spec.name, context.log.clone(), token.clone());
    let started = match channel {
        Ok(channel) => {
            let start = Start {
                spec,
                run: context.run.clone(),
                token,
                tolerance_us: context.tolerance_us,
                inbox: &context.inbox,
            };
            handshake(&start, channel, &outbound, stream, deadline).await
        }
        Err(problem) => Err(problem),
    };
    let (inbound, welcomed) = match started {
        Ok(done) => done,
        Err(problem) => {
            outbound.note(&problem);
            stop(local).await;
            return Err(failed(problem));
        }
    };
    let where_ = match (&spec.place, &local) {
        (AdapterPlace::Local { .. }, Some(local)) => local.place(),
        (AdapterPlace::Remote { address, .. }, _) => {
            format!(
                "{}://{}:{}",
                if address.tls { "tls" } else { "tcp" },
                address.host,
                address.port
            )
        }
        _ => String::new(),
    };
    let about = if welcomed.about.is_empty() {
        String::new()
    } else {
        format!("{}, ", welcomed.about)
    };
    say(&format!(
        "   • Adapter:         {} ({about}{where_}; {} nodes)",
        spec.name,
        spec.nodes.len()
    ));
    let names = |role: NodeRole| -> BTreeSet<String> {
        spec.nodes
            .iter()
            .filter(|n| n.role == role)
            .map(|n| n.name.clone())
            .collect()
    };
    let (expected_tx, expected) = mpsc::unbounded_channel();
    let (finishing, finishing_rx) = watch::channel(false);
    let (down_tx, down) = watch::channel(None);
    let (ending_tx, ending) = oneshot::channel();
    let (estimate_tx, mut estimate) = watch::channel(Estimate::default());
    let (waiters_tx, waiters) = mpsc::unbounded_channel();
    let reader = Reader {
        adapter: spec.name.clone(),
        inbound,
        outbound: outbound.clone(),
        inbox: context.inbox.clone(),
        commands: context.commands.clone(),
        expected,
        mocks: names(NodeRole::Mock),
        default_source: context.default_source.clone(),
        finishing: finishing_rx,
        failures,
        down: down_tx,
        ending: Some(ending_tx),
        clock: AdapterClock::new(context.epoch.clone()),
        waiters: Waiters::new(waiters),
        estimate: estimate_tx,
    };
    let transport = AdapterTransport {
        name: spec.name.clone(),
        mocks: names(NodeRole::Mock),
        reals: names(NodeRole::Real),
        binary: has(&welcomed.capabilities, Capability::Binary),
        disconnect: has(&welcomed.capabilities, Capability::Disconnect),
        close: has(&welcomed.capabilities, Capability::Close),
        told_no_close: false,
        told_no_disconnect: false,
        outbound: Some(outbound),
        expected: expected_tx,
        down,
        finishing,
        failed: false,
        asking: Asking::new(
            has(&welcomed.capabilities, Capability::Await),
            spec.nodes
                .iter()
                .filter(|n| n.reset && n.awaited)
                .map(|n| n.name.clone())
                .collect(),
            waiters_tx,
        ),
        faults: Faults::new(
            has(&welcomed.capabilities, Capability::Faults),
            estimate.clone(),
        ),
        ending: Some(ending),
        reader: Some(tokio::spawn(reader.run())),
        local,
        trace: TraceContext::new(context.seed),
        inbox: context.inbox.clone(),
    };
    // The first estimate of the adapter's clock, before the scenario starts (bounded: an adapter that does not
    // answer Ping only loses the adapter times on its frames).
    let first = tokio::time::timeout(BURST_LIMIT, estimate.wait_for(|e| e.answered >= BURST))
        .await
        .ok()
        .and_then(Result::ok)
        .map(|e| *e)
        .unwrap_or_else(|| *estimate.borrow());
    report_clock(&spec.name, first, context, say);
    Ok((transport, welcomed.addresses))
}

/// Says the estimated round trip once, on the console and in the trace (a `UUT_LOG` of the adapter), with a
/// warning when it is large beside the environment's tolerance; or that the adapter did not answer `Ping`.
fn report_clock(name: &str, estimate: Estimate, context: &LinkContext, say: &mut dyn FnMut(&str)) {
    let ms = |d: std::time::Duration| format!("{:.2} ms", d.as_secs_f64() * 1_000.0);
    let line = match estimate.round_trip {
        Some(round_trip) => {
            say(&format!(
                "   • Adapter clock:   {name} round trip {} (best of {} pings)",
                ms(round_trip),
                estimate.answered
            ));
            let tolerance = std::time::Duration::from_micros(context.tolerance_us);
            if round_trip >= ROUND_TRIP_NOTICE && round_trip.saturating_mul(2) > tolerance {
                say(&format!(
                    "   ⚠️ adapter {name}: the round trip ({}) is more than half the environment's tolerance ({}): \
                     durations measured through it can be off by up to the round trip; raise `tolerance`",
                    ms(round_trip),
                    ms(tolerance)
                ));
            }
            format!(
                "round trip {} (best of {} pings): frames from adapter {name} carry its time, corrected by the estimated clock offset",
                ms(round_trip),
                estimate.answered
            )
        }
        None => {
            let text = format!(
                "adapter {name} did not answer Ping: its frames carry no adapter time (gRPC keep-alive still checks the link)"
            );
            say(&format!("   ⚠️ {text}"));
            text
        }
    };
    let _ = context.inbox.send(Inbound::Log {
        source: name.to_owned(),
        line,
    });
}

async fn stop(local: Option<LocalAdapter>) {
    if let Some(local) = local {
        local.stop().await;
    }
}
