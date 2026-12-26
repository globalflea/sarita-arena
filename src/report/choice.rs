// Copyright (c) 2026 the Sarita project authors

//! The choice points an exploring oracle counted in a run: messages that may be lost, and (with ties explored) the
//! order of work due at the same instant.

use serde::{Deserialize, Serialize};

use crate::VirtualTime;

/// Why a choice point was a choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageChoiceCause {
    /// The link's `loss` (choice point `meshDrop`, site `"<source>-><target>"`).
    Link,
    /// An active chaos `drop` at the source or target (choice point `custom`, site `"chaos:<source>-><target>"`).
    Chaos,
    /// The order of work due at the same time (ties explored; choice point `tieBreak`, site `"t=<µs>µs/n=<count>"`):
    /// the work taken, ahead of `overtook`.
    Order,
}

impl MessageChoiceCause {
    /// The name Swift writes (`link`, `chaos`, `order`).
    pub fn as_str(self) -> &'static str {
        match self {
            MessageChoiceCause::Link => "link",
            MessageChoiceCause::Chaos => "chaos",
            MessageChoiceCause::Order => "order",
        }
    }
}

/// One choice point of a run, recorded only when the oracle counts its choices (exploration and replay), so an
/// exploration report can say which messages a counterexample changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageChoice {
    /// The choice's position in the run's choice log.
    pub index: usize,
    /// What made it a choice.
    pub cause: MessageChoiceCause,
    /// The sender (empty for work that is not a message: a timed rule, an `after` block).
    pub source: String,
    /// The receiver.
    pub target: String,
    /// The message type, or the work's description.
    pub event_type: String,
    /// When it was sent (a reordering: the instant of the tie).
    pub time: VirtualTime,
    /// Whether it was lost.
    pub dropped: bool,
    /// `Order` choices: the work this one was taken ahead of (empty for the natural, first-in-first-out outcome);
    /// `None` for losses.
    pub overtook: Option<Vec<String>>,
}

impl MessageChoice {
    /// `A -> B: "REQ" at 00:00:01.000 (link)`, or for a reordering `B -> C: "CLOSE" at 00:00:00.005, ahead of
    /// A -> C: OPEN (order)`.
    pub fn summary(&self) -> String {
        let time = self.time.clock_string();
        match self.cause {
            MessageChoiceCause::Order => {
                format!(
                    "{} at {time}, ahead of {} (order)",
                    self.what(),
                    self.overtaken()
                )
            }
            MessageChoiceCause::Link | MessageChoiceCause::Chaos => format!(
                "{} -> {}: \"{}\" at {time} ({})",
                self.source,
                self.target,
                self.event_type,
                self.cause.as_str()
            ),
        }
    }

    /// `A -> B: REQ @ 00:00:01.000`, with ` (chaos)` for a chaos drop; a reordering ends `ahead of …`.
    pub fn compact(&self) -> String {
        let time = self.time.clock_string();
        match self.cause {
            MessageChoiceCause::Order => {
                let label = if self.source.is_empty() {
                    self.event_type.clone()
                } else {
                    format!("{} -> {}: {}", self.source, self.target, self.event_type)
                };
                format!("{label} @ {time} ahead of {}", self.overtaken())
            }
            MessageChoiceCause::Link | MessageChoiceCause::Chaos => {
                let chaos = if self.cause == MessageChoiceCause::Chaos {
                    " (chaos)"
                } else {
                    ""
                };
                format!(
                    "{} -> {}: {} @ {time}{chaos}",
                    self.source, self.target, self.event_type
                )
            }
        }
    }

    fn what(&self) -> String {
        if self.source.is_empty() {
            self.event_type.clone()
        } else {
            format!(
                "{} -> {}: \"{}\"",
                self.source, self.target, self.event_type
            )
        }
    }

    fn overtaken(&self) -> String {
        match self.overtook.as_deref() {
            None | Some([]) => "nothing".to_owned(),
            Some(list) => list.join(", "),
        }
    }
}
