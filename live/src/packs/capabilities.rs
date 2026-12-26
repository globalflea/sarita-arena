// Copyright (c) 2026 the Sarita project authors

//! What a run asks of the pack that carries a node ([`Capabilities`]): the settings a component of it may have, how to
//! tell that a unit under test is up, how to reset it, and how messages nobody asked for arrive. The run's start-up
//! (`crate::uuts`) knows no protocol: it asks the pack named by the node's `protocol:`.

use std::fmt;
use std::pin::Pin;

use sarita_arena::lang::ast::ComponentKind;
use tokio::time::Instant;

use super::{BUILT_IN, Clients, Described};
use crate::LiveError;
use crate::env::UutSpec;
use crate::process::UutProcess;

/// A probe or a reset at work.
pub type Pending<'a> = Pin<Box<dyn Future<Output = Result<(), LiveError>> + Send + 'a>>;

/// The capabilities of a pack. A node behind an adapter has none of these: its adapter checks its settings, says when
/// it is up and resets it.
pub trait Capabilities: fmt::Debug + Send + Sync {
    /// The properties that are this pack's own on a component of `kind`, besides the neutral ones
    /// ([`NEUTRAL_PROPERTIES`](crate::env::NEUTRAL_PROPERTIES)).
    fn settings(&self, kind: ComponentKind) -> &'static [&'static str];

    /// How to tell that a unit under test is up; `None` when there is no way.
    fn probe(&self) -> Option<&dyn Probe>;

    /// How to reset a unit under test before a run; `None` when there is no way.
    fn reset(&self) -> Option<&dyn Reset>;

    /// How messages that nobody asked for arrive; `None` when the protocol has none.
    fn unsolicited(&self) -> Option<Unsolicited>;
}

/// A way to tell that a unit under test is up.
pub trait Probe: fmt::Debug + Send + Sync {
    /// The probe in words.
    fn text(&self) -> String;

    /// Waits until `uut` is up; an error when its process ends or `deadline` passes first. At once for a unit whose
    /// settings ask for no check.
    fn wait<'a>(
        &'a self,
        uut: &'a mut UutProcess,
        clients: &'a Clients,
        deadline: Instant,
    ) -> Pending<'a>;
}

/// A way to reset a unit under test.
pub trait Reset: fmt::Debug + Send + Sync {
    /// The reset in words.
    fn text(&self) -> String;

    /// Resets `uut`; does nothing for a unit whose settings ask for no reset.
    fn reset<'a>(&'a self, uut: &'a UutProcess, clients: &'a Clients) -> Pending<'a>;
}

/// How messages that nobody asked for arrive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsolicited {
    /// Posted to a path of the unit under test.
    Path {
        /// The setting that names the path.
        setting: &'static str,
        /// The path without that setting.
        default: &'static str,
    },
    /// Published on a topic of the mock.
    Topic {
        /// The setting that names the topic.
        setting: &'static str,
        /// The topic without that setting.
        default: &'static str,
    },
    /// The description's own message.
    Message {
        /// The message's type.
        name: String,
        /// Whether a datagram may hold several.
        repeated: bool,
    },
}

impl fmt::Display for Unsolicited {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unsolicited::Path { setting, .. } => write!(f, "a POST to the uut's `{setting}` path"),
            Unsolicited::Topic { setting, .. } => write!(f, "a message on the `{setting}` topic"),
            Unsolicited::Message { name, repeated } => {
                let several = if *repeated {
                    ", one or more in a datagram"
                } else {
                    ""
                };
                write!(f, "{name}{several}")
            }
        }
    }
}

/// The pack that carries a node, as far as a run asks it for anything.
pub(crate) enum Carrier {
    /// A built-in one.
    BuiltIn(&'static dyn Capabilities),
    /// A description.
    Described(Described),
}

impl Carrier {
    /// What it does.
    pub(crate) fn capabilities(&self) -> &dyn Capabilities {
        match self {
            Carrier::BuiltIn(capabilities) => *capabilities,
            Carrier::Described(described) => described,
        }
    }
}

/// The pack that carries `uut`; `None` for a node behind an adapter.
///
/// # Errors
/// A protocol that no pack of a run has (only specs built by hand: an environment that names one is refused).
pub(crate) fn of(uut: &UutSpec) -> Result<Option<Carrier>, LiveError> {
    if uut.via.is_some() {
        return Ok(None);
    }
    if let Some(described) = &uut.described {
        return Ok(Some(Carrier::Described(described.clone())));
    }
    match BUILT_IN.iter().find(|pack| pack.name == uut.protocol) {
        Some(pack) => Ok(Some(Carrier::BuiltIn(pack.capabilities))),
        None => Err(LiveError::Runtime(format!(
            "no protocol pack '{}' carries uut {}",
            uut.protocol, uut.name
        ))),
    }
}
