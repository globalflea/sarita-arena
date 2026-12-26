// Copyright (c) 2026 the Sarita project authors

//! Session start: `Hello` → `Welcome` (or `Refuse`) within the start limit, `Configure` → `Ready` (or `Failed`)
//! within the ready limit, then `Reset` → `ResetDone` (or `Failed`) for each `reset: true` node, 5 s each. `Log` and
//! `Error` may come at any point after `Welcome`; anything else out of place is a protocol error. Every failure here
//! is a load error (exit code 2) with the adapter's reason.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use sarita_arena::run::Inbound as RunInbound;
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::Instant;
use tonic::transport::Channel;

use super::proto::adapter_client::AdapterClient;
use super::proto::{self, Capability, from_adapter, from_arena};
use super::value::to_proto;
use super::wire::{Inbound, MAX_MESSAGE, Outbound};
use crate::env::{AdapterSpec, NodeRole, Secret};

/// The limit of one `Reset` (as an HTTP reset's).
const RESET_LIMIT: Duration = Duration::from_secs(5);

/// What the adapter declared, and where its nodes are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Welcomed {
    /// The adapter's name and version, for the console.
    pub(crate) about: String,
    /// Its capabilities.
    pub(crate) capabilities: BTreeSet<i32>,
    /// Node → its first address in `Ready`.
    pub(crate) addresses: BTreeMap<String, String>,
}

impl Welcomed {
    /// Whether the adapter declared `capability`.
    pub(crate) fn can(&self, capability: Capability) -> bool {
        self.capabilities.contains(&(capability as i32))
    }
}

/// The run and its settings, as the session start needs them.
pub(crate) struct Start<'a> {
    /// The adapter and its nodes.
    pub(crate) spec: &'a AdapterSpec,
    /// The run, for `Hello`.
    pub(crate) run: proto::Run,
    /// The token for `Hello` (empty for a local adapter).
    pub(crate) token: Secret,
    /// The environment's tolerance, for `Configure`.
    pub(crate) tolerance_us: u64,
    /// Where `Log` and `Error` go.
    pub(crate) inbox: &'a UnboundedSender<RunInbound>,
}

/// Opens the session on `channel` and runs its start. On success, the reading end for the run.
pub(crate) async fn handshake(
    start: &Start<'_>,
    channel: Channel,
    outbound: &Outbound,
    stream: tokio::sync::mpsc::Receiver<proto::FromArena>,
    deadline: Instant,
) -> Result<(Inbound, Welcomed), String> {
    let spec = start.spec;
    let mut client = AdapterClient::new(channel)
        .max_decoding_message_size(MAX_MESSAGE)
        .max_encoding_message_size(MAX_MESSAGE);
    let hello = proto::Hello {
        protocol_minor: 0,
        run: Some(start.run.clone()),
        token: start.token.reveal().to_owned(),
    };
    outbound.send(from_arena::Message::Hello(hello))?;
    let call = client.session(tokio_stream::wrappers::ReceiverStream::new(stream));
    let response = match tokio::time::timeout_at(deadline, call).await {
        Ok(Ok(response)) => response,
        Ok(Err(status)) => {
            return Err(format!(
                "the session could not be opened: {}",
                status.message()
            ));
        }
        Err(_) => return Err("no answer to Hello in time (startTimeout)".into()),
    };
    let mut inbound = Inbound::new(outbound, response.into_inner(), start.spec.max_rate);
    let mut welcomed = Welcomed::default();
    match next(&mut inbound, start, deadline, "Hello", false).await? {
        from_adapter::Message::Welcome(welcome) => {
            welcomed.about = format!("{} {}", welcome.name, welcome.version)
                .trim()
                .to_owned();
            welcomed.capabilities = welcome.capabilities.into_iter().collect();
        }
        from_adapter::Message::Refuse(refuse) => {
            return Err(format!(
                "refused the session: {}",
                outbound.token().redact(&refuse.reason)
            ));
        }
        other => return Err(out_of_place(&other, "Welcome or Refuse")),
    }
    if let Some(node) = spec.nodes.iter().find(|n| n.reset)
        && !welcomed.can(Capability::Reset)
    {
        return Err(format!(
            "{} has `reset: true`, but the adapter did not declare the capability RESET",
            node.name
        ));
    }
    let nodes = spec
        .nodes
        .iter()
        .map(|node| proto::Node {
            name: node.name.clone(),
            role: match node.role {
                NodeRole::Mock => proto::Role::Mock,
                NodeRole::Real => proto::Role::Real,
            } as i32,
            config: Some(to_proto(&node.config, welcomed.can(Capability::Binary))),
            awaited: node.awaited,
        })
        .collect();
    let configure = proto::Configure {
        nodes,
        tolerance_us: start.tolerance_us,
    };
    outbound.send(from_arena::Message::Configure(configure))?;
    let ready_by = Instant::now() + spec.ready_timeout;
    match next(&mut inbound, start, ready_by, "Configure", true).await? {
        from_adapter::Message::Ready(ready) => {
            for node in ready.nodes {
                if let Some(first) = node.addresses.into_iter().next() {
                    welcomed.addresses.insert(node.name, first);
                }
            }
        }
        from_adapter::Message::Failed(failed) => return Err(failure(&failed, outbound)),
        other => return Err(out_of_place(&other, "Ready or Failed")),
    }
    // A node whose process starts after `Ready` is reset once it is reachable (`awaiting.rs`), not here.
    for (index, node) in spec
        .nodes
        .iter()
        .filter(|n| n.reset && !n.awaited)
        .enumerate()
    {
        let id = u64::try_from(index).unwrap_or(u64::MAX).saturating_add(1);
        let reset = proto::Reset {
            id,
            node: node.name.clone(),
        };
        outbound.send(from_arena::Message::Reset(reset))?;
        let by = Instant::now() + RESET_LIMIT;
        match next(&mut inbound, start, by, "Reset", true).await? {
            from_adapter::Message::ResetDone(done) if done.id == id => {}
            from_adapter::Message::Failed(failed) if failed.id == id => {
                return Err(format!(
                    "reset of {} failed: {}",
                    node.name,
                    outbound.token().redact(&failed.reason)
                ));
            }
            other => {
                return Err(out_of_place(
                    &other,
                    &format!("ResetDone or Failed with id {id}"),
                ));
            }
        }
    }
    Ok((inbound, welcomed))
}

/// The next message that is not a `Log`, `Error` or `Ping` (those are passed on or ignored once `logs` is set).
async fn next(
    inbound: &mut Inbound,
    start: &Start<'_>,
    deadline: Instant,
    after: &str,
    logs: bool,
) -> Result<from_adapter::Message, String> {
    loop {
        let read = match tokio::time::timeout_at(deadline, inbound.next()).await {
            Ok(read) => read,
            Err(_) => {
                let limit = if after == "Configure" {
                    "readyTimeout"
                } else if after == "Hello" {
                    "startTimeout"
                } else {
                    "5 s"
                };
                return Err(format!("no answer to {after} in time ({limit})"));
            }
        };
        let message = read
            .map_err(|e| e.describe())?
            .message
            .ok_or_else(|| "sent an empty message".to_owned())?;
        let source = |node: &str| {
            if node.is_empty() {
                start.spec.name.clone()
            } else {
                node.to_owned()
            }
        };
        match message {
            from_adapter::Message::Log(log) if logs => {
                let line = start.token.redact(&log.line);
                let _ = start.inbox.send(RunInbound::Log {
                    source: source(&log.node),
                    line,
                });
            }
            from_adapter::Message::Error(error) if logs => {
                let message = start.token.redact(&error.message);
                let _ = start.inbox.send(RunInbound::Error {
                    source: source(&error.node),
                    message,
                });
            }
            from_adapter::Message::Ping(_) | from_adapter::Message::Pong(_) if logs => {}
            other => return Ok(other),
        }
    }
}

fn failure(failed: &proto::Failed, outbound: &Outbound) -> String {
    let reason = outbound.token().redact(&failed.reason);
    match failed.node.as_str() {
        "" => format!("failed: {reason}"),
        node => format!("failed: {node}: {reason}"),
    }
}

/// `sent Incoming before Ready (expected Ready or Failed)`.
pub(crate) fn out_of_place(message: &from_adapter::Message, expected: &str) -> String {
    format!(
        "broke the protocol: sent {} where {expected} was due",
        name(message)
    )
}

/// The message's name.
pub(crate) fn name(message: &from_adapter::Message) -> &'static str {
    use from_adapter::Message as M;
    match message {
        M::Welcome(_) => "Welcome",
        M::Refuse(_) => "Refuse",
        M::Ready(_) => "Ready",
        M::Failed(_) => "Failed",
        M::Incoming(_) => "Incoming",
        M::Event(_) => "Event",
        M::Response(_) => "Response",
        M::Log(_) => "Log",
        M::Error(_) => "Error",
        M::Ping(_) => "Ping",
        M::Pong(_) => "Pong",
        M::ResetDone(_) => "ResetDone",
        M::Bye(_) => "Bye",
        M::Reachable(_) => "Reachable",
        M::GaveUp(_) => "GaveUp",
    }
}
