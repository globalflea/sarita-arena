// Copyright (c) 2026 the Sarita project authors

//! The run loop's extension points, each with the implementation virtual runs use now:
//!
//! - [`TimeSource`]: what "now" is and how time advances, plus an inbox of work arriving from outside (live runs,
//!   stage 14). [`VirtualTimeSource`] jumps the clock and has an empty inbox.
//! - [`FaultHooks`]: what happens to a message about to be routed: block, partition, drop, delay, duplicate or
//!   alter it. Runs use the `chaos` faults of the scenario ([`Chaos`](super::Chaos)); [`NoFaults`] changes nothing
//!   and draws nothing.
//!
//! The third extension point, what plays a node, is in `behaviour.rs`.

use sarita_sim::{ChoiceError, ChoiceOracle, SimulationClock};

use super::{Message, SourceTime};
use crate::VirtualTime;
use crate::lang::ast::ChaosFault;
use crate::value::Value;

// MARK: - Time

/// Something that arrived from outside the run (a live run's real nodes).
#[derive(Debug, Clone, PartialEq)]
pub enum Inbound {
    /// A message to deliver now, after the message faults (a request a real node sent to a mock).
    Message(Message),
    /// A real node's answer to a request the run sent it (a scenario's request, a request passed on by a proxy):
    /// delivered now, after the message faults, like [`Message`](Self::Message).
    Response(Message),
    /// A log line of an outside process (frame `UUT_LOG`).
    Log {
        /// The node it belongs to.
        source: String,
        /// The line.
        line: String,
    },
    /// An outside error (frame `LIVE_ERROR` and a runtime failure).
    Error {
        /// The node it belongs to.
        source: String,
        /// What went wrong.
        message: String,
    },
    /// Something that happened outside, told to a node of the run as a message (`CLIENT_GAVE_UP`, `MALFORMED`): recorded
    /// as a frame named by its type from its source, then delivered at once (no fault applies: nothing travelled).
    Event(Message),
    /// A process of the run changed state (a live run's `UUT_STOPPED`, `UUT_READY`, `UUT_EXITED` from the node): the
    /// fault hooks are told ([`FaultHooks::process_changed`]), then it is recorded as a frame named by its type from
    /// its source and delivered at once to [`PROCESS_TARGET`](super::PROCESS_TARGET) (no fault applies).
    Process(Message),
    /// A remark about outside traffic (frame `LOG` from `source`; no failure).
    Note {
        /// The node it concerns.
        source: String,
        /// The remark.
        line: String,
    },
    /// The bytes that left for the message of `DELIVERED` frame `frame`: they become the member `bytes` of that frame (no
    /// frame of their own). Nothing happens when there is no such frame.
    Written {
        /// The frame's number ([`Message::frame`]).
        frame: u64,
        /// As frames show them.
        bytes: Value,
    },
    /// A `shell` or `http` action ended (frame `ACTION_DONE`, and its named value).
    ActionDone(super::ActionResult),
    /// An item with its source's own time, recorded on the frame it causes (`DELIVERED`, `UUT_LOG`, `LIVE_ERROR`).
    Stamped(SourceTime, Box<Inbound>),
}

/// Where the run loop gets its time.
pub trait TimeSource {
    /// The current time.
    fn now(&self) -> VirtualTime;
    /// Moves time towards `target` and returns the time reached (a live source may return earlier when outside
    /// work arrives).
    fn advance_to(&mut self, target: VirtualTime) -> VirtualTime;
    /// Everything that arrived from outside since the last call.
    fn drain_inbox(&mut self) -> Vec<Inbound> {
        Vec::new()
    }
    /// Whether the loop must wake every tick even when nothing reads the time (a live source polling its inbox).
    fn needs_ticks(&self) -> bool {
        false
    }
}

/// A time source lent to a run ([`Runner::with_time_source`](super::Runner::with_time_source) with `&mut source`):
/// the caller keeps it, and its inbox, after the run.
impl<T: TimeSource + ?Sized> TimeSource for &mut T {
    fn now(&self) -> VirtualTime {
        (**self).now()
    }
    fn advance_to(&mut self, target: VirtualTime) -> VirtualTime {
        (**self).advance_to(target)
    }
    fn drain_inbox(&mut self) -> Vec<Inbound> {
        (**self).drain_inbox()
    }
    fn needs_ticks(&self) -> bool {
        (**self).needs_ticks()
    }
}

/// Virtual time: jumps straight to the target; nothing arrives from outside.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VirtualTimeSource {
    clock: SimulationClock,
}

impl VirtualTimeSource {
    /// A source at time zero.
    pub fn new() -> VirtualTimeSource {
        VirtualTimeSource::default()
    }
}

impl TimeSource for VirtualTimeSource {
    fn now(&self) -> VirtualTime {
        self.clock.now()
    }

    fn advance_to(&mut self, target: VirtualTime) -> VirtualTime {
        // Moving backwards is refused by the clock; the time then stays where it is.
        self.clock
            .advance_to(target)
            .unwrap_or_else(|_| self.clock.now())
    }
}

// MARK: - Faults

/// What faults do to messages at one end: a drop probability and an extra delay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Impairment {
    /// The probability that the message is dropped (combined for both ends).
    pub drop_rate: f64,
    /// Added to the link's delay.
    pub extra_delay: VirtualTime,
}

impl Impairment {
    /// No drop, no delay.
    pub const NONE: Impairment = Impairment {
        drop_rate: 0.0,
        extra_delay: VirtualTime::ZERO,
    };
}

/// One copy of a routed message to deliver: after `delay` more, with `payload`.
#[derive(Debug, Clone, PartialEq)]
pub struct MessageCopy {
    /// Added to the arrival time.
    pub delay: VirtualTime,
    /// The payload delivered (a fault may alter it).
    pub payload: Value,
}

/// A frame a fault records while a message is routed (`FAULT_APPLIED`, `PACKET_BLOCKED`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaultNote {
    /// The frame's source node.
    pub source: String,
    /// The frame's event type.
    pub event_type: String,
    /// The frame's payload.
    pub payload: String,
}

/// What the faults made of one routed message: its copies, and the frames to record first.
#[derive(Debug, Clone, PartialEq)]
pub struct Routed {
    /// The copies to deliver (none: dropped).
    pub copies: Vec<MessageCopy>,
    /// Frames, in order.
    pub notes: Vec<FaultNote>,
}

impl Routed {
    /// One copy, unchanged, no frames.
    pub fn unchanged(message: &Message) -> Routed {
        Routed {
            copies: vec![MessageCopy {
                delay: VirtualTime::ZERO,
                payload: message.payload.clone(),
            }],
            notes: Vec::new(),
        }
    }
}

/// Faults acting on messages about to be routed. The run loop asks, in this order: [`blocked`](Self::blocked)
/// (no draws), [`partitioned`](Self::partitioned), the link's own decision, [`impairment`](Self::impairment) (its
/// drop decision is always asked of the oracle, so a rate of 0 draws nothing), then [`copies`](Self::copies).
/// Faults that draw must do so through the oracle given, so a seed or a choice log decides them.
pub trait FaultHooks {
    /// Why the message cannot leave or arrive at all (`node crashed`), if it cannot.
    fn blocked(&mut self, _source: &str, _target: &str, _now: VirtualTime) -> Option<String> {
        None
    }
    /// Whether an active partition separates the two nodes.
    fn partitioned(&mut self, _source: &str, _target: &str, _now: VirtualTime) -> bool {
        false
    }
    /// Drop rate and extra delay for a message between the two nodes.
    fn impairment(&mut self, _source: &str, _target: &str, _now: VirtualTime) -> Impairment {
        Impairment::NONE
    }
    /// The copies of a message that survived routing: none (dropped), one (default), several (duplicated), each
    /// with its extra delay and possibly altered payload, and the frames recording what the faults did.
    fn copies(
        &mut self,
        message: &Message,
        _now: VirtualTime,
        _oracle: &mut dyn ChoiceOracle,
    ) -> Result<Routed, ChoiceError> {
        Ok(Routed::unchanged(message))
    }
    /// Whether `target` is down when a message arrives (it is then blocked, not delivered), or when one of its
    /// timers is due (the timer is then dropped).
    fn down_at_delivery(&mut self, _target: &str, _now: VirtualTime) -> bool {
        false
    }
    /// A `chaos` action ran at `now`: start the faults it describes (`heal all` ends every fault).
    fn inject(&mut self, _fault: &ChaosFault, _now: VirtualTime) {}
    /// A `chaos disconnect` took `node`'s transport down (`connected` false, after its `DISCONNECTED` frame) or the
    /// disconnect ended (true, after `RECONNECTED`). Virtual runs need nothing; a live run closes or reopens the
    /// mock's listener or broker connection.
    fn connection_changed(&mut self, _node: &str, _connected: bool, _now: VirtualTime) {}
    /// Whether messages to `node` are refused because the scenario stopped it (`chaos stop`, or in a live run `chaos
    /// crash|stop` of a process, until it is ready again): checked before [`blocked`](Self::blocked) and at
    /// delivery; such a message is recorded as blocked (`node stopped by the scenario`) and a request is answered
    /// 599 at once, with no failure (guide 10.2).
    fn stopped(&mut self, _node: &str, _now: VirtualTime) -> bool {
        false
    }
    /// Whether `chaos crash|stop|start` of `node` acts on a process these hooks control, which then reports
    /// `UUT_STOPPED`, `UUT_READY` and `UUT_EXITED` itself ([`Inbound::Process`]). When false, the run loop records
    /// a virtual run's frames for `chaos stop|start` itself.
    fn controls_process(&self, _node: &str) -> bool {
        false
    }
    /// A process event (`UUT_STOPPED`, `UUT_READY`, `UUT_EXITED`) of `node` arrived from outside, just before it is
    /// recorded.
    fn process_changed(&mut self, _node: &str, _event_type: &str, _now: VirtualTime) {}
}

/// No faults.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoFaults;

impl FaultHooks for NoFaults {}
