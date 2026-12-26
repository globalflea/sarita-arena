// Copyright (c) 2026 the Sarita project authors

//! What the built-in `mqtt` pack does for a run: its topics (read in `env/mqtt.rs`). It carries only mocks, so there is
//! nothing to probe or reset.

use sarita_arena::lang::ast::ComponentKind;

use super::{Capabilities, Probe, Reset, Unsolicited};

/// The topic of a mock's own messages when it has no `events`.
pub(crate) const EVENTS: &str = "arena/{name}/evt";

/// The capabilities of `mqtt`.
#[derive(Debug)]
pub(super) struct Mqtt;

impl Capabilities for Mqtt {
    fn settings(&self, kind: ComponentKind) -> &'static [&'static str] {
        match kind {
            ComponentKind::Mock => &["version", "commands", "events", "replies", "qos"],
            _ => &[],
        }
    }

    fn probe(&self) -> Option<&dyn Probe> {
        None
    }

    fn reset(&self) -> Option<&dyn Reset> {
        None
    }

    fn unsolicited(&self) -> Option<Unsolicited> {
        Some(Unsolicited::Topic {
            setting: "events",
            default: EVENTS,
        })
    }
}
