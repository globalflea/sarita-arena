// Copyright (c) 2026 the Sarita project authors

//! Faults injected by `chaos`.

use super::Endpoint;
use crate::lang::Duration;

/// A fault injected by `chaos`.
#[derive(Debug, Clone, PartialEq)]
pub enum ChaosFault {
    /// `partition [A] from [B] for d`
    Partition {
        /// One side.
        group_a: Vec<String>,
        /// The other side.
        group_b: Vec<String>,
        /// How long.
        duration: Duration,
    },
    /// `drop on X rate r for d` (the older form: both directions).
    Drop {
        /// The node.
        target: String,
        /// Drop probability, 0 to 1.
        rate: f64,
        /// How long.
        duration: Duration,
    },
    /// `crash X [restart after d]`
    Crash {
        /// The node.
        target: String,
        /// When it comes back.
        restart_after: Option<Duration>,
    },
    /// `stop X [restart after d]`: a graceful stop (a live run's process gets SIGTERM, then SIGKILL after 5 s); in a
    /// virtual run a crash that records `UUT_STOPPED` and `UUT_READY` and answers requests to the node 599.
    Stop {
        /// The node.
        target: String,
        /// When it comes back.
        restart_after: Option<Duration>,
    },
    /// `start X`: a node the scenario stopped (or a process that ended) starts again.
    Start {
        /// The node.
        target: String,
    },
    /// `latency on X delay d for d`
    Latency {
        /// The node.
        target: String,
        /// The extra delay.
        delay: Duration,
        /// How long.
        duration: Duration,
    },
    /// `heal all`
    HealAll,
    /// `drop|duplicate|reorder|status|stall|corrupt to|from X … for d`
    Message(MessageFault),
    /// `disconnect X for d`
    Disconnect {
        /// The node or template.
        target: Endpoint,
        /// How long.
        duration: Duration,
    },
    /// `fault X|tagged k: "v" code "C" for d`
    Device {
        /// Who receives the fault.
        target: DeviceTarget,
        /// The fault code.
        code: String,
        /// How long.
        duration: Duration,
    },
}

/// A fault acting on the traffic to or from a node.
#[derive(Debug, Clone, PartialEq)]
pub struct MessageFault {
    /// What happens to each message.
    pub kind: MessageFaultKind,
    /// Traffic to the target or from it.
    pub direction: Direction,
    /// The node or template.
    pub target: Endpoint,
    /// How long.
    pub duration: Duration,
}

/// What a message fault does.
#[derive(Debug, Clone, PartialEq)]
pub enum MessageFaultKind {
    /// `drop … rate r`
    Drop {
        /// Probability per message.
        rate: f64,
    },
    /// `duplicate … rate r`
    Duplicate {
        /// Probability per message.
        rate: f64,
    },
    /// `reorder … window d`
    Reorder {
        /// The largest extra delay.
        window: Duration,
    },
    /// `status … code N [rate r]`
    Status {
        /// The HTTP status, 100 to 599.
        code: u16,
        /// Probability per message (1 when not written).
        rate: f64,
    },
    /// `stall … delay d`
    Stall {
        /// The delay of each message.
        delay: Duration,
    },
    /// `corrupt … rate r`
    Corrupt {
        /// Probability per message.
        rate: f64,
    },
}

impl MessageFaultKind {
    /// The fault's word.
    pub const fn name(&self) -> &'static str {
        match self {
            MessageFaultKind::Drop { .. } => "drop",
            MessageFaultKind::Duplicate { .. } => "duplicate",
            MessageFaultKind::Reorder { .. } => "reorder",
            MessageFaultKind::Status { .. } => "status",
            MessageFaultKind::Stall { .. } => "stall",
            MessageFaultKind::Corrupt { .. } => "corrupt",
        }
    }
}

/// `to` or `from`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Messages sent to the target.
    To,
    /// Messages sent by the target.
    From,
}

impl Direction {
    /// The word as written.
    pub const fn as_str(self) -> &'static str {
        match self {
            Direction::To => "to",
            Direction::From => "from",
        }
    }
}

/// Who a device fault goes to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DeviceTarget {
    /// One node or every instance of a template.
    Node(Endpoint),
    /// Every mock whose `tags` property has `key=value`.
    Tagged {
        /// The tag name.
        key: String,
        /// The tag value.
        value: String,
    },
}
