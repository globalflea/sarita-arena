// Copyright (c) 2026 the Sarita project authors

//! `sarita-arena-runner adapter check`: an adapter checked without a run. It is started
//! (or reached) as a run would, asked `Describe`, then given a short session: the session start of `handshake.rs`
//! with the nodes given, the `Ping` burst of the clock estimate (`clock.rs`), `Reset` and `AwaitNode` for each real
//! node when declared, a quiet stretch with a `Ping` every 250 ms (what an adapter does on its own shows there), and
//! `Finish` → `Bye`. Every step has a limit, so no adapter can make the check hang.

use std::time::Duration;

use sarita_arena::lang::SourceLocation;
use sarita_arena::run::Inbound as RunInbound;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::check_idle::idle;
use super::check_report::{CheckOutcome, CheckReport, CheckSettings};
use super::check_session::{Session, capability_names};
use super::check_steps::{ask_each, describe, finish, pings};
use super::connect::open;
use super::handshake::{Start, handshake};
use super::proto::{self, Capability};
use super::wire::Outbound;
use crate::LiveRuntime;
use crate::env::{AdapterNode, AdapterPlace, AdapterSpec, NodeRole, Secret, parse_remote};

/// Checks the adapter of `settings` on `runtime`. An `Err` is a target that cannot be used (exit code 2).
pub fn check_adapter(
    runtime: &LiveRuntime,
    settings: &CheckSettings,
) -> Result<CheckReport, String> {
    let place = if settings.target.starts_with("tls://") || settings.target.starts_with("tcp://") {
        let address = parse_remote(&settings.target, settings.ca.is_some())?;
        AdapterPlace::Remote {
            address,
            token: settings.token.clone(),
            ca: settings.ca.clone(),
        }
    } else {
        if settings.ca.is_some() || !settings.token.reveal().is_empty() {
            return Err("--token and --ca are for a tls:// or tcp:// address".into());
        }
        AdapterPlace::Local {
            command: settings.target.clone(),
            cwd: None,
            env: Default::default(),
        }
    };
    let spec = AdapterSpec {
        name: "adapter".into(),
        location: SourceLocation::default(),
        place,
        nodes: settings.nodes.clone(),
        start_timeout: settings.timeout,
        ready_timeout: settings.timeout,
        max_rate: crate::env::DEFAULT_MAX_RATE,
    };
    let interrupts = runtime.interrupts();
    Ok(runtime.block_on(check(
        spec,
        settings.token.clone(),
        interrupts,
        settings.idle,
    )))
}

async fn check(
    spec: AdapterSpec,
    token: Secret,
    interrupts: Option<crate::interrupts::InterruptHandle>,
    idle_for: Duration,
) -> CheckReport {
    let mut report = CheckReport::default();
    let (inbox, mut logs) = mpsc::unbounded_channel();
    let deadline = Instant::now() + spec.start_timeout;
    let (channel, local) = open(&spec, interrupts, &inbox, deadline).await;
    let start_step = if matches!(spec.place, AdapterPlace::Local { .. }) {
        "Start"
    } else {
        "Connect"
    };
    match channel {
        Err(problem) => report.step(start_step, CheckOutcome::Failed, problem),
        Ok(channel) => {
            report.reached = true;
            let place = match (&spec.place, &local) {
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
            report.step(start_step, CheckOutcome::Passed, place);
            let declared = describe(&mut report, channel.clone(), &token).await;
            session(
                &mut report,
                &spec,
                channel,
                token.clone(),
                &inbox,
                deadline,
                declared,
                idle_for,
            )
            .await;
        }
    }
    if let Some(local) = local {
        let ended_on_term = local.stop().await;
        if !report.reached {
            // Nothing to judge: the start step says why.
        } else if ended_on_term {
            report.step("Stop", CheckOutcome::Passed, "ended on SIGTERM");
        } else {
            report.step(
                "Stop",
                CheckOutcome::Failed,
                "did not end within 5 s of SIGTERM: killed",
            );
        }
    }
    drop(inbox);
    while let Ok(item) = logs.try_recv() {
        match item {
            RunInbound::Log { line, .. } => report.log.push(token.redact(&line)),
            RunInbound::Error { message, .. } => report
                .log
                .push(format!("error: {}", token.redact(&message))),
            _ => {}
        }
    }
    report
}

#[allow(clippy::too_many_arguments)]
async fn session(
    report: &mut CheckReport,
    spec: &AdapterSpec,
    channel: tonic::transport::Channel,
    token: Secret,
    inbox: &mpsc::UnboundedSender<RunInbound>,
    deadline: Instant,
    declared: Option<Vec<i32>>,
    idle_for: Duration,
) {
    let (outbound, stream, _failures) = Outbound::new(&spec.name, None, token.clone());
    let pid = std::process::id();
    let start = Start {
        spec,
        run: proto::Run {
            id: format!("check-{pid}"),
            scenario: "adapter check".into(),
            seed: 0,
        },
        token,
        tolerance_us: 0,
        inbox,
    };
    let (inbound, welcomed) = match handshake(&start, channel, &outbound, stream, deadline).await {
        Ok(started) => started,
        Err(problem) => {
            report.step("Session start", CheckOutcome::Failed, problem);
            return;
        }
    };
    let mut welcome: Vec<i32> = welcomed.capabilities.iter().copied().collect();
    welcome.sort_unstable();
    let ready: Vec<String> = spec
        .nodes
        .iter()
        .map(|n| match welcomed.addresses.get(&n.name) {
            Some(address) => format!("{} at {address}", n.name),
            None => n.name.clone(),
        })
        .collect();
    let mut detail = format!(
        "Welcome from {}, Ready for {} node{}{}",
        if welcomed.about.is_empty() {
            "(no name)"
        } else {
            &welcomed.about
        },
        ready.len(),
        if ready.len() == 1 { "" } else { "s" },
        if ready.is_empty() {
            String::new()
        } else {
            format!(" ({})", ready.join(", "))
        }
    );
    let mut outcome = CheckOutcome::Passed;
    if let Some(mut described) = declared {
        described.sort_unstable();
        if described != welcome {
            outcome = CheckOutcome::Failed;
            detail.push_str(&format!(
                "; Welcome declared {} but Describe {}",
                capability_names(&welcome),
                capability_names(&described)
            ));
        }
    }
    report.step("Session start", outcome, detail);
    let mut session = Session::new(inbound, outbound, inbox.clone(), spec.name.clone());
    if !pings(report, &mut session).await {
        return;
    }
    let reals: Vec<&AdapterNode> = spec
        .nodes
        .iter()
        .filter(|n| n.role == NodeRole::Real)
        .collect();
    let can = |c: Capability| welcomed.can(c);
    if !ask_each(
        report,
        &mut session,
        &reals,
        can(Capability::Reset),
        "Reset",
        Duration::from_secs(5),
    )
    .await
    {
        return;
    }
    if !ask_each(
        report,
        &mut session,
        &reals,
        can(Capability::Await),
        "AwaitNode",
        spec.ready_timeout,
    )
    .await
    {
        return;
    }
    if !idle(report, &mut session, idle_for).await {
        return;
    }
    finish(report, &mut session).await;
}
