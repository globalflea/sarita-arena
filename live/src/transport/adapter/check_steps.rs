// Copyright (c) 2026 the Sarita project authors

//! The steps of `adapter check` around the session start: `Describe`, the `Ping` burst, `Reset` and `AwaitNode` per
//! real node, a quiet stretch, and `Finish` → `Bye`. Each reads the adapter's messages up to its own limit
//! (`check_session.rs`); anything out of place fails the step.

use std::time::Duration;

use tokio::time::Instant;

use super::check_report::{CheckOutcome, CheckReport};
use super::check_session::{Read, Session, capability_names, seconds};
use super::clock::{BURST, BURST_EVERY, BURST_LIMIT};
use super::handshake::name;
use super::proto::adapter_client::AdapterClient;
use super::proto::{self, DescribeRequest, from_adapter, from_arena};
use crate::env::{AdapterNode, Secret};

/// How long `Bye` may take after `Finish` (as in a run).
const BYE_LIMIT: Duration = Duration::from_secs(5);

/// The `Ping` burst of a run's start; false when the session broke.
pub(super) async fn pings(report: &mut CheckReport, session: &mut Session) -> bool {
    for _ in 0..BURST {
        let id = session.clock.ping(std::time::Instant::now());
        if let Err(problem) = session.send(from_arena::Message::Ping(proto::Ping { id })) {
            report.step("Clock", CheckOutcome::Failed, problem);
            return false;
        }
        tokio::time::sleep(BURST_EVERY).await;
    }
    let deadline = Instant::now() + BURST_LIMIT;
    while session.clock.estimate().answered < BURST {
        match session.read(deadline, true).await {
            Read::Pong => {}
            Read::Late => break,
            Read::Message(other) => {
                let text = format!("sent {} where Pong was due", name(&other));
                report.step("Clock", CheckOutcome::Failed, text);
                return true;
            }
            Read::Broken(problem) => {
                report.step("Clock", CheckOutcome::Failed, problem);
                return false;
            }
        }
    }
    let estimate = session.clock.estimate();
    match estimate.round_trip {
        Some(round_trip) => {
            let detail = format!(
                "round trip {:.2} ms (best of {} of {BURST} pings answered)",
                round_trip.as_secs_f64() * 1_000.0,
                estimate.answered
            );
            report.step("Clock", CheckOutcome::Passed, detail);
        }
        None => report.step(
            "Clock",
            CheckOutcome::Failed,
            format!("no Pong for {BURST} pings within {} ms: frames from it would carry no adapter time", BURST_LIMIT.as_millis()),
        ),
    }
    true
}

/// `Reset` or `AwaitNode` for each of `reals`, when `declared`; false when the session broke.
pub(super) async fn ask_each(
    report: &mut CheckReport,
    session: &mut Session,
    reals: &[&AdapterNode],
    declared: bool,
    what: &'static str,
    limit: Duration,
) -> bool {
    let capability = if what == "Reset" { "RESET" } else { "AWAIT" };
    if !declared {
        report.step(
            what,
            CheckOutcome::Skipped,
            format!("{capability} not declared"),
        );
        return true;
    }
    if reals.is_empty() {
        report.step(
            what,
            CheckOutcome::Skipped,
            "no real node (name one with --config)",
        );
        return true;
    }
    let mut done = Vec::new();
    for node in reals {
        let id = session.id();
        let ask = if what == "Reset" {
            from_arena::Message::Reset(proto::Reset {
                id,
                node: node.name.clone(),
            })
        } else {
            from_arena::Message::AwaitNode(proto::AwaitNode {
                id,
                node: node.name.clone(),
            })
        };
        if let Err(problem) = session.send(ask) {
            report.step(what, CheckOutcome::Failed, problem);
            return false;
        }
        let failed = |text: String| format!("{}: {text}", node.name);
        match session.read(Instant::now() + limit, false).await {
            Read::Message(from_adapter::Message::ResetDone(d)) if d.id == id && what == "Reset" => {
            }
            Read::Message(from_adapter::Message::Reachable(r))
                if r.id == id && what == "AwaitNode" => {}
            Read::Message(from_adapter::Message::Failed(f)) if f.id == id => {
                report.step(
                    what,
                    CheckOutcome::Failed,
                    failed(format!("Failed: {}", f.reason)),
                );
                return true;
            }
            Read::Message(other) => {
                let due = if what == "Reset" {
                    "ResetDone"
                } else {
                    "Reachable"
                };
                report.step(
                    what,
                    CheckOutcome::Failed,
                    failed(format!(
                        "sent {} where {due} or Failed with id {id} was due",
                        name(&other)
                    )),
                );
                return true;
            }
            Read::Late | Read::Pong => {
                report.step(
                    what,
                    CheckOutcome::Failed,
                    failed(format!("no answer within {}", seconds(limit))),
                );
                return true;
            }
            Read::Broken(problem) => {
                report.step(what, CheckOutcome::Failed, failed(problem));
                return false;
            }
        }
        done.push(node.name.clone());
    }
    let answer = if what == "Reset" {
        "ResetDone"
    } else {
        "Reachable"
    };
    report.step(
        what,
        CheckOutcome::Passed,
        format!("{answer} for {}", done.join(", ")),
    );
    true
}

/// `Finish`, then `Bye` within its limit.
pub(super) async fn finish(report: &mut CheckReport, session: &mut Session) {
    if let Err(problem) = session.send(from_arena::Message::Finish(proto::Finish {})) {
        report.step("Finish", CheckOutcome::Failed, problem);
        return;
    }
    match session.read(Instant::now() + BYE_LIMIT, false).await {
        Read::Message(from_adapter::Message::Bye(_)) => {
            report.step("Finish", CheckOutcome::Passed, "Bye")
        }
        Read::Message(other) => report.step(
            "Finish",
            CheckOutcome::Failed,
            format!("sent {} where Bye was due", name(&other)),
        ),
        Read::Late | Read::Pong => report.step(
            "Finish",
            CheckOutcome::Failed,
            format!("no Bye within {} s", BYE_LIMIT.as_secs()),
        ),
        Read::Broken(problem) => {
            report.step("Finish", CheckOutcome::Failed, format!("no Bye: {problem}"))
        }
    }
}

/// How long `Describe` may take.
const DESCRIBE_LIMIT: Duration = Duration::from_secs(5);

/// `Describe`; what it declared, if it answered.
pub(super) async fn describe(
    report: &mut CheckReport,
    channel: tonic::transport::Channel,
    token: &Secret,
) -> Option<Vec<i32>> {
    let mut client = AdapterClient::new(channel);
    let request = DescribeRequest {
        protocol_minor: 0,
        token: token.reveal().to_owned(),
    };
    match tokio::time::timeout(DESCRIBE_LIMIT, client.describe(request)).await {
        Ok(Ok(answer)) => {
            let d = answer.into_inner();
            let about = format!("{} {}", d.name, d.version).trim().to_owned();
            let detail = format!(
                "{}, protocol v1.{}, capabilities: {}",
                if about.is_empty() {
                    "(no name)"
                } else {
                    &about
                },
                d.protocol_minor,
                capability_names(&d.capabilities)
            );
            report.step("Describe", CheckOutcome::Passed, detail);
            Some(d.capabilities)
        }
        Ok(Err(status)) => {
            report.step(
                "Describe",
                CheckOutcome::Failed,
                token.redact(status.message()),
            );
            None
        }
        Err(_) => {
            report.step(
                "Describe",
                CheckOutcome::Failed,
                format!("no answer within {} s", DESCRIBE_LIMIT.as_secs()),
            );
            None
        }
    }
}
