// Copyright (c) 2026 the Sarita project authors

//! What a described protocol does for a run: over TCP a unit under test is up when it accepts a connection; over UDP
//! nothing tells; there is no reset. A run carries a `uut` and a `mock` with it (`crate::transport`); no `proxy` yet
//! (`crate::env`, `described.rs` there).

use std::sync::Arc;

use sarita_arena::lang::ast::ComponentKind;
use sarita_arena_wire::Protocol;
use sarita_arena_wire::model::{Exchange, Transport};
use tokio::time::Instant;

use super::{Capabilities, Clients, Pending, Probe, Reset, Unsolicited};
use crate::process::UutProcess;

/// The capabilities of a description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Described {
    protocol: Arc<Protocol>,
}

impl Described {
    /// Those of `protocol`.
    pub fn new(protocol: &Protocol) -> Described {
        Described {
            protocol: Arc::new(protocol.clone()),
        }
    }

    /// The description.
    pub fn protocol(&self) -> &Arc<Protocol> {
        &self.protocol
    }

    /// Whether its messages go over TCP.
    pub fn over_tcp(&self) -> bool {
        self.protocol.transport == Transport::Tcp
    }

    /// Whether this build of the runner can use it in a run, for a `uut` or a `mock`.
    pub fn carried(&self) -> bool {
        cfg!(feature = "wire")
    }

    /// Whether its messages are requests and answers.
    pub fn answers(&self) -> bool {
        matches!(self.protocol.exchange, Exchange::RequestResponse { .. })
    }
}

impl Capabilities for Described {
    fn settings(&self, kind: ComponentKind) -> &'static [&'static str] {
        match kind {
            ComponentKind::Uut => &["receiver", "bytes"],
            ComponentKind::Mock => &["bytes"],
            _ => &[],
        }
    }

    fn probe(&self) -> Option<&dyn Probe> {
        self.over_tcp().then_some(&Accepts as &dyn Probe)
    }

    fn reset(&self) -> Option<&dyn Reset> {
        None
    }

    fn unsolicited(&self) -> Option<Unsolicited> {
        match &self.protocol.exchange {
            Exchange::RequestResponse { .. } => None,
            Exchange::Message { message, repeated } => Some(Unsolicited::Message {
                name: message.clone(),
                repeated: *repeated,
            }),
        }
    }
}

/// Up when the address in `url` accepts a connection.
#[derive(Debug)]
struct Accepts;

impl Probe for Accepts {
    fn text(&self) -> String {
        "a connection accepted within `readyTimeout`".to_owned()
    }

    fn wait<'a>(
        &'a self,
        uut: &'a mut UutProcess,
        _clients: &'a Clients,
        deadline: Instant,
    ) -> Pending<'a> {
        Box::pin(uut.wait_until_accepting_by(deadline))
    }
}
