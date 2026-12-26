// Copyright (c) 2026 the Sarita project authors

//! Frame classes: every frame type the tool records, sorted into a few kinds for filtering and display
//! (`class = faults`). [`FRAME_TYPES`] is the authoritative list of the types the tool records under fixed names;
//! `tests/test_frame_classes.rs` fails when the code records a type that is not in it. That list is closed, so every
//! other type is something a scenario or mock sent (a message type such as `PING`, a mock's `Record` type) and
//! counts as `messages`.

/// The class of a frame type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FrameClass {
    /// Requests, answers and deliveries, and every type the tool does not record under a fixed name (what scenarios
    /// and mocks send).
    Messages,
    /// Faults: drops, delays, blocks, unanswered requests, a client that gave up, disconnections, chaos.
    Faults,
    /// The units under test and the run: started, ready, stopped, exited, their output, their
    /// connections and those of mocks, scene changes.
    Lifecycle,
    /// Mock rules: firings, state changes, inputs no rule handled.
    Rules,
    /// Check results and failures: expectations, assertions, invariants, contracts, barriers, errors.
    Checks,
    /// Actions: `shell` and `http` actions, named values bound, `log`.
    Actions,
    /// The tool's own bookkeeping.
    Internal,
}

impl FrameClass {
    /// Every class, in display order.
    pub const ALL: [FrameClass; 7] = [
        FrameClass::Messages,
        FrameClass::Faults,
        FrameClass::Lifecycle,
        FrameClass::Rules,
        FrameClass::Checks,
        FrameClass::Actions,
        FrameClass::Internal,
    ];

    /// The class's name (`messages`, `faults`, …).
    pub fn as_str(self) -> &'static str {
        match self {
            FrameClass::Messages => "messages",
            FrameClass::Faults => "faults",
            FrameClass::Lifecycle => "lifecycle",
            FrameClass::Rules => "rules",
            FrameClass::Checks => "checks",
            FrameClass::Actions => "actions",
            FrameClass::Internal => "internal",
        }
    }

    /// The class named `name` (exactly as [`FrameClass::as_str`] writes it), if there is one.
    pub fn from_name(name: &str) -> Option<FrameClass> {
        FrameClass::ALL.into_iter().find(|c| c.as_str() == name)
    }
}

/// Every frame type the tool records under a fixed name, with its class.
pub const FRAME_TYPES: &[(&str, FrameClass)] = &[
    ("DELIVERED", FrameClass::Messages),
    ("RESPONSE", FrameClass::Messages),
    ("SHARE", FrameClass::Messages),
    ("GET", FrameClass::Messages),
    ("HEAD", FrameClass::Messages),
    ("POST", FrameClass::Messages),
    ("PUT", FrameClass::Messages),
    ("PATCH", FrameClass::Messages),
    ("DELETE", FrameClass::Messages),
    ("OPTIONS", FrameClass::Messages),
    ("PACKET_BLOCKED", FrameClass::Faults),
    ("FAULT_APPLIED", FrameClass::Faults),
    ("FAULT_INJECTED", FrameClass::Faults),
    ("FAULT", FrameClass::Faults),
    ("FAULT_CLEARED", FrameClass::Faults),
    ("DISCONNECTED", FrameClass::Faults),
    ("RECONNECTED", FrameClass::Faults),
    ("NO_ANSWER", FrameClass::Faults),
    ("CLIENT_GAVE_UP", FrameClass::Faults),
    ("MALFORMED", FrameClass::Faults),
    ("UUT_READY", FrameClass::Lifecycle),
    ("UUT_STOPPED", FrameClass::Lifecycle),
    ("UUT_EXITED", FrameClass::Lifecycle),
    ("UUT_LOG", FrameClass::Lifecycle),
    ("UUT_CONNECTED", FrameClass::Lifecycle),
    ("UUT_DISCONNECTED", FrameClass::Lifecycle),
    ("UUT_LISTEN", FrameClass::Lifecycle),
    ("MOCK_CONNECTED", FrameClass::Lifecycle),
    ("MOCK_DISCONNECTED", FrameClass::Lifecycle),
    ("MOCK_LISTEN", FrameClass::Lifecycle),
    ("SCENE_CHANGE", FrameClass::Lifecycle),
    ("RULE_FIRED", FrameClass::Rules),
    ("STATE_CHANGE", FrameClass::Rules),
    ("UNHANDLED_INPUT", FrameClass::Rules),
    ("RECORD", FrameClass::Rules),
    ("EXPECTATION_MET", FrameClass::Checks),
    ("EXPECTATION_FAILED", FrameClass::Checks),
    ("ASSERTION_FAILED", FrameClass::Checks),
    ("NO_VALUE", FrameClass::Checks),
    ("CONTRACT_VIOLATION", FrameClass::Checks),
    ("BARRIER_TIMEOUT", FrameClass::Checks),
    ("BARRIER_ERROR", FrameClass::Checks),
    ("EVENT_STORM", FrameClass::Checks),
    ("MOCK_ERROR", FrameClass::Checks),
    ("NODE_ERROR", FrameClass::Checks),
    ("REAL_ERROR", FrameClass::Checks),
    ("LIVE_ERROR", FrameClass::Checks),
    ("ACTION_STARTED", FrameClass::Actions),
    ("ACTION_DONE", FrameClass::Actions),
    ("ACTION_STOPPED", FrameClass::Actions),
    ("NAME_BOUND", FrameClass::Actions),
    ("LOG", FrameClass::Actions),
    ("BARRIER_ARRIVAL", FrameClass::Internal),
];

/// The class of frames of type `event_type` (`messages` for a type the tool does not record under a fixed name).
pub fn class_of(event_type: &str) -> FrameClass {
    FRAME_TYPES
        .iter()
        .find(|(name, _)| *name == event_type)
        .map_or(FrameClass::Messages, |(_, class)| *class)
}
