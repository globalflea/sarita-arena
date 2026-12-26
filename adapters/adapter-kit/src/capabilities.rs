// Copyright (c) 2026 the Sarita project authors

//! The capabilities an adapter declares.

use crate::proto::Capability;

/// A set of [`Capability`] values.
///
/// ```
/// use sarita_arena_adapter::Capabilities;
/// use sarita_arena_adapter::proto::Capability;
///
/// let declared = Capabilities::default().with(Capability::Reset).without(Capability::Events);
/// assert!(declared.has(Capability::Reset) && declared.has(Capability::Faults));
/// assert!(!declared.has(Capability::Events));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities(u32);

impl Capabilities {
    /// No capability at all.
    pub const NONE: Capabilities = Capabilities(0);

    fn bit(capability: Capability) -> u32 {
        1u32.checked_shl(capability as u32).unwrap_or(0)
    }

    /// With `capability` too.
    #[must_use]
    pub fn with(self, capability: Capability) -> Capabilities {
        Capabilities(self.0 | Capabilities::bit(capability))
    }

    /// Without `capability`.
    #[must_use]
    pub fn without(self, capability: Capability) -> Capabilities {
        Capabilities(self.0 & !Capabilities::bit(capability))
    }

    /// Whether `capability` is in the set.
    pub fn has(self, capability: Capability) -> bool {
        self.0 & Capabilities::bit(capability) != 0 && capability != Capability::Unspecified
    }

    /// The set as the protocol sends it, in the schema's order.
    pub fn to_wire(self) -> Vec<i32> {
        ALL.into_iter()
            .filter(|c| self.has(*c))
            .map(|c| c as i32)
            .collect()
    }
}

const ALL: [Capability; 8] = [
    Capability::Requests,
    Capability::Events,
    Capability::Faults,
    Capability::Disconnect,
    Capability::Binary,
    Capability::Reset,
    Capability::Await,
    Capability::Close,
];

/// `REQUESTS`, `EVENTS` and `FAULTS` (applied by the library).
impl Default for Capabilities {
    fn default() -> Capabilities {
        Capabilities::NONE
            .with(Capability::Requests)
            .with(Capability::Events)
            .with(Capability::Faults)
    }
}
