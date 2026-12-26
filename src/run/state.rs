// Copyright (c) 2026 the Sarita project authors

//! The mutable state of one run, owned by the run loop.

use std::collections::BTreeMap;

use super::barriers::Barriers;
use super::queue::Queue;
use super::watcher::Watcher;
use crate::VirtualTime;
use crate::plan::RuleId;
use crate::report::{Coverage, Failure, MessageChoice};
use crate::trace::Recorder;
use crate::value::{Object, Value};

/// Who runs an action, the rule it belongs to, and the event that triggered it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ActionCtx {
    pub(super) actor: String,
    pub(super) event: Option<Object>,
    pub(super) rule: Option<RuleId>,
}

/// Where an action is written: its rule, then its index in `then` and in each enclosing `after`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ActionPath {
    pub(super) rule: RuleId,
    pub(super) indexes: Vec<usize>,
}

impl ActionPath {
    pub(super) fn child(&self, index: usize) -> ActionPath {
        let mut indexes = self.indexes.clone();
        indexes.push(index);
        ActionPath {
            rule: self.rule,
            indexes,
        }
    }
}

/// Why the run loop stops early.
#[derive(Debug)]
pub(super) enum Halt {
    /// A `require` failed (already recorded).
    Require,
    /// The stop check asked to stop.
    Stopped,
    /// More than the limit of events at one instant.
    Storm,
    /// The oracle failed (a replay diverged).
    Choice(sarita_sim::ChoiceError),
}

impl From<sarita_sim::ChoiceError> for Halt {
    fn from(error: sarita_sim::ChoiceError) -> Halt {
        Halt::Choice(error)
    }
}

/// A named request and, once it arrives, its response: the first response carrying the request's own exchange
/// number (a duplicated request's second answer, or a late answer to an earlier request of the same name, is not
/// recorded).
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Exchange {
    /// The exchange number of the request this name was last given to.
    pub(super) id: u64,
    pub(super) sent_at: VirtualTime,
    pub(super) response: Option<(Value, VirtualTime)>,
}

/// A request a node made (`Effect::Request`): who asked, and the tag its answer carries back to it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct NodeRequest {
    pub(super) origin: String,
    pub(super) tag: Value,
}

/// `Shared`: what each node shared, merged key by key.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Blackboard {
    nodes: BTreeMap<String, Object>,
}

impl Blackboard {
    pub(super) fn record(&mut self, source: &str, fields: Object) {
        self.nodes
            .entry(source.to_owned())
            .or_default()
            .extend(fields);
    }

    /// `{"Shared": {node: {…}}}`.
    pub(super) fn context(&self) -> Object {
        let shared: Object = self
            .nodes
            .iter()
            .map(|(node, fields)| (node.clone(), Value::Object(fields.clone())))
            .collect();
        [("Shared".to_owned(), Value::Object(shared))].into()
    }
}

/// Everything a run changes.
#[derive(Debug, Default)]
pub(super) struct RunState<'p> {
    pub(super) now: VirtualTime,
    pub(super) active_scene: String,
    pub(super) active_agenda: String,
    pub(super) event_count: u64,
    pub(super) queue: Queue<'p>,
    pub(super) recorder: Recorder,
    pub(super) blackboard: Blackboard,
    /// `Shared` after each change, keyed by the sequence number of the first frame recorded after it.
    pub(super) shared_snapshots: Vec<(u64, Object)>,
    pub(super) barriers: Barriers,
    pub(super) failures: Vec<Failure>,
    pub(super) assertion_failures: Vec<String>,
    pub(super) runtime_errors: Vec<String>,
    pub(super) barrier_failures: Vec<String>,
    /// Last truth of each condition rule (by position), for edge triggering; an inactive agenda counts as false.
    pub(super) last_truth: BTreeMap<usize, bool>,
    pub(super) checkpoints: u64,
    pub(super) interrupted: bool,
    pub(super) next_exchange: u64,
    pub(super) exchanges: BTreeMap<String, Exchange>,
    pub(super) exchange_names: BTreeMap<u64, String>,
    /// The requests nodes made with `Effect::Request`, by exchange number (kept to the end of the run, so every copy
    /// of an answer finds its request).
    pub(super) node_requests: BTreeMap<u64, NodeRequest>,
    /// Open expectations, in the order they were armed.
    pub(super) watchers: Vec<Watcher<'p>>,
    pub(super) next_watcher: u64,
    pub(super) message_choices: Vec<MessageChoice>,
    /// Node timers: (node, timer) → (generation, armed).
    pub(super) timers: BTreeMap<(String, String), (u64, bool)>,
    /// The rule fired last, for the location of an event storm.
    pub(super) last_rule: Option<RuleId>,
    /// What the mocks exercised.
    pub(super) coverage: Coverage,
    /// The contracts of mocks declared with `[contract: …]`, and the run's schema validator.
    pub(super) contracts: Option<super::contracts::ContractChecks<'p>>,
    /// Each node's latest `chaos crash|stop|start` (a counter): a virtual `UUT_READY` scheduled by an earlier one is
    /// dropped when a later one came.
    pub(super) process_generation: BTreeMap<String, u64>,
    /// Named values (`as name`).
    pub(super) named: super::named::Named,
    /// The `shell` and `http` actions still running, by number.
    pub(super) outside: BTreeMap<u64, super::outside::Running>,
    /// The number of the last `shell` or `http` action started.
    pub(super) next_outside: u64,
    /// The source's own time for the next frame recorded (taken by it): set just before the frame that an item
    /// from outside causes.
    pub(super) stamp: Option<VirtualTime>,
}

impl RunState<'_> {
    pub(super) fn new(now: VirtualTime) -> Self {
        RunState {
            now,
            active_scene: "Init".into(),
            active_agenda: "Init".into(),
            ..RunState::default()
        }
    }

    pub(super) fn record(
        &mut self,
        source: &str,
        event_type: &str,
        payload: impl Into<String>,
    ) -> u64 {
        let stamp = self.stamp.take();
        self.recorder
            .record_stamped(self.now, stamp, source, event_type, payload)
    }
}
