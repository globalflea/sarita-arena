// Copyright (c) 2026 the Sarita project authors

//! `adapter check`'s quiet stretch before `Finish`: what an adapter does on its own (dies, floods, sends garbage or
//! answers nobody asked for) shows here, and a frozen adapter stops answering `Ping`.

use std::time::Duration;

use tokio::time::Instant;

use super::check_report::{CheckOutcome, CheckReport};
use super::check_session::{Read, Session, seconds};
use super::handshake::name;
use super::proto::{self, from_adapter, from_arena};

/// The spacing of `Ping`s while idle.
const IDLE_PING: Duration = Duration::from_millis(250);

/// A quiet stretch of `length` like a run without traffic from Arena: a `Ping` every 250 ms (each must be answered,
/// the last one may still be on its way), events and requests from outside counted (a request is answered
/// `unanswered`), anything else is out of place. False when the session broke.
pub(super) async fn idle(
    report: &mut CheckReport,
    session: &mut Session,
    length: Duration,
) -> bool {
    if length.is_zero() {
        report.step("Idle", CheckOutcome::Skipped, "--idle 0s");
        return true;
    }
    let end = Instant::now() + length;
    let before = session.clock.estimate().answered;
    let (mut sent, mut events, mut requests) = (0u64, 0u64, 0u64);
    let mut next_ping = Instant::now();
    while Instant::now() < end {
        if Instant::now() >= next_ping {
            let id = session.clock.ping(std::time::Instant::now());
            if let Err(problem) = session.send(from_arena::Message::Ping(proto::Ping { id })) {
                report.step("Idle", CheckOutcome::Failed, problem);
                return false;
            }
            sent = sent.saturating_add(1);
            next_ping += IDLE_PING;
        }
        match session.read(end.min(next_ping), true).await {
            Read::Pong | Read::Late => {}
            Read::Message(from_adapter::Message::Event(_)) => events = events.saturating_add(1),
            Read::Message(from_adapter::Message::Incoming(incoming)) => {
                requests = requests.saturating_add(1);
                let reply = proto::Reply {
                    id: incoming.id,
                    status: 503,
                    unanswered: true,
                    ..proto::Reply::default()
                };
                let _ = session.send(from_arena::Message::Reply(reply));
            }
            Read::Message(other) => {
                let text = format!("sent {} where nothing was due", name(&other));
                report.step("Idle", CheckOutcome::Failed, text);
                return true;
            }
            Read::Broken(problem) => {
                report.step("Idle", CheckOutcome::Failed, problem);
                return false;
            }
        }
    }
    let answered = session.clock.estimate().answered.saturating_sub(before);
    let detail = format!(
        "{} quiet: {answered} of {sent} pings answered, {events} events and {requests} requests from outside",
        seconds(length)
    );
    let outcome = if sent.saturating_sub(answered) > 1 {
        CheckOutcome::Failed
    } else {
        CheckOutcome::Passed
    };
    report.step("Idle", outcome, detail);
    true
}
