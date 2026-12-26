// Copyright (c) 2026 the Sarita project authors

//! The virtual-time run loop: rules and actions, the blackboard, scenes and agendas, barriers, role rules,
//! expectations, and the report.
//!
//! One [`Runner`] owns one run's state and passes it by `&mut` to each step: no async, no threads, no locks. The
//! plan is borrowed, so a plan can run again with identical results. Every random decision goes through the
//! [`ChoiceOracle`] given to [`Runner::run`]; with the plain seeded generator a run is exactly reproducible. The
//! library never reads the wall clock: a caller stops a run through the stop check.

mod actions;
mod assert;
mod barriers;
mod behaviour;
mod chaos;
mod contracts;
mod effects;
mod engine;
mod exchange;
mod expect;
mod finish;
mod hooks;
mod matching;
mod message;
mod message_faults;
mod named;
mod nodes;
mod operations;
mod outside;
mod outside_done;
mod process;
mod queue;
mod requests;
mod route;
mod state;
mod ties;
mod watcher;
mod withheld;

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use thiserror::Error;

pub use barriers::BarrierError;
pub use behaviour::{Effect, Input, NodeBehaviour, NodeContext};
pub use chaos::Chaos;
pub use exchange::InExchange;
pub use hooks::{
    FaultHooks, FaultNote, Impairment, Inbound, MessageCopy, NoFaults, Routed, TimeSource,
    VirtualTimeSource,
};
pub use message::{Message, Request, SourceTime};
pub use outside::{
    ActionOutcome, ActionResult, ActionRunner, FRAME_EXCERPT, NoActions, OutsideAction,
    OutsideRequest,
};
pub use process::{PROCESS_TARGET, STOPPED};
/// What a run draws its random decisions from ([`Runner::run`]), and the generator the command line uses for it.
pub use sarita_sim::{ChoiceError, ChoiceOracle, Xoshiro256StarStar};
pub use withheld::CLOSED as CONNECTION_CLOSED;

use crate::VirtualTime;
use crate::contract::ApiContract;
use crate::lang::SourceLocation;
use crate::mock::{MockNode, SharedScript};
use crate::plan::Plan;
use crate::report::{Coverage, Report};
use crate::trace::Frame;

/// Settings of one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunOptions {
    /// Labels failures (the oracle's generator should start from it).
    pub seed: u64,
    /// The run ends when virtual time reaches this (absolute) time.
    pub max_duration: VirtualTime,
    /// How often time-dependent conditions are evaluated when nothing else happens.
    pub tick: VirtualTime,
    /// Work items (or settle rounds) allowed at one instant before the run ends with an event-storm failure.
    pub max_events_per_instant: usize,
    /// Added to every expectation window (a live environment's tolerance); zero in virtual time.
    pub deadline_tolerance: VirtualTime,
    /// Explore ties (`explore --ties`): the order of reorderable work due at the same instant is a `tieBreak`
    /// choice point. The plain generator always takes the first in, so a plain run is unchanged.
    pub explore_ties: bool,
}

impl Default for RunOptions {
    /// Seed 42, 30 s, ticks of 50 ms, 10 000 events per instant, no tolerance, ties not explored. The 30 s are the
    /// library's default, as the Swift tool's `ArenaScriptRunner` had it; the command line's `run` defaults to 10 s
    /// (`--max-duration`) and sets `max_duration` itself.
    fn default() -> Self {
        RunOptions {
            seed: 42,
            max_duration: VirtualTime::from_ticks(30_000_000_000),
            tick: VirtualTime::from_ticks(50_000_000),
            max_events_per_instant: 10_000,
            deadline_tolerance: VirtualTime::ZERO,
            explore_ties: false,
        }
    }
}

/// What the run is about to do at a checkpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckpointKind {
    /// A rule fires.
    Rule,
    /// An action runs.
    Action,
    /// A message is delivered.
    Delivery,
    /// A node's timer fires.
    Trigger,
}

/// The run's position at a checkpoint, given to the stop check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    /// Checkpoint number, from 1; the same scenario and seed give the same numbers.
    pub sequence: u64,
    /// What is about to happen.
    pub kind: CheckpointKind,
    /// The current time.
    pub time: VirtualTime,
    /// Source path of the element about to run (`rule:R`, `rule:R/then/0`, `delivery:A->B:PING`).
    pub path: String,
    /// Where that element is written, if known.
    pub location: Option<SourceLocation>,
    /// The active scene.
    pub scene: String,
    /// Work items scheduled.
    pub pending_work: usize,
}

/// A run's result: the report, the recorded trace and the mocks' coverage.
#[derive(Debug, Clone, PartialEq)]
pub struct RunOutcome {
    /// The report.
    pub report: Report,
    /// Every frame, in order.
    pub frames: Vec<Frame>,
    /// What the mocks' runs exercised (rules, states, transitions, unhandled inputs), per template.
    pub coverage: Coverage,
}

/// A run that could not produce a report.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RunError {
    /// The oracle failed, e.g. a replayed run diverged from its log.
    #[error("choice oracle: {0}")]
    Choice(#[from] ChoiceError),
}

/// The caller's stop check: [`ControlFlow::Break`] stops the run (the report then says interrupted).
pub type StopCheck<'p> = Box<dyn FnMut(&Checkpoint) -> ControlFlow<()> + 'p>;

/// Pluggable parts of a run.
pub(crate) struct Extensions<'p> {
    pub(crate) time: Box<dyn TimeSource + 'p>,
    pub(crate) faults: Box<dyn FaultHooks + 'p>,
    pub(crate) actions: Box<dyn ActionRunner + 'p>,
    pub(crate) behaviours: BTreeMap<String, Box<dyn NodeBehaviour + 'p>>,
    pub(crate) stop: Option<StopCheck<'p>>,
    /// Contracts of nodes that are not mocks (a live run's real nodes, conformance mode).
    pub(crate) contracts: BTreeMap<String, &'p ApiContract>,
}

/// Runs a plan once. Build it, attach what the run needs, then call [`run`](Runner::run).
pub struct Runner<'p> {
    plan: &'p Plan,
    options: RunOptions,
    extensions: Extensions<'p>,
}

impl<'p> Runner<'p> {
    /// A virtual-time run of `plan`: its `chaos` faults act through [`Chaos`], and each instance of a loaded mock
    /// template is played by a fresh [`MockNode`] (state, facts and random stream of its own).
    pub fn new(plan: &'p Plan, options: RunOptions) -> Runner<'p> {
        let mut behaviours: BTreeMap<String, Box<dyn NodeBehaviour + 'p>> = BTreeMap::new();
        // One JavaScript module per template and run, shared by the template's instances (as in Swift).
        let mut scripts: BTreeMap<&str, SharedScript> = BTreeMap::new();
        for instance in plan.mocks.instances.values() {
            if let Some(template) = plan.mocks.templates.get(&instance.template) {
                let script = scripts
                    .entry(instance.template.as_str())
                    .or_default()
                    .clone();
                let node = MockNode::new(
                    &instance.name,
                    instance.index,
                    template,
                    options.seed,
                    script,
                );
                behaviours.insert(instance.name.clone(), Box::new(node));
            }
        }
        Runner {
            plan,
            options,
            extensions: Extensions {
                time: Box::new(VirtualTimeSource::new()),
                faults: Box::new(Chaos::new(&plan.mocks)),
                actions: Box::new(NoActions),
                behaviours,
                stop: None,
                contracts: BTreeMap::new(),
            },
        }
    }

    /// Checks at every checkpoint whether to go on.
    pub fn with_stop_check(
        mut self,
        stop: impl FnMut(&Checkpoint) -> ControlFlow<()> + 'p,
    ) -> Self {
        self.extensions.stop = Some(Box::new(stop));
        self
    }

    /// Uses another time source (a live run's).
    pub fn with_time_source(mut self, time: impl TimeSource + 'p) -> Self {
        self.extensions.time = Box::new(time);
        self
    }

    /// Uses other fault hooks instead of the scenario's `chaos` faults ([`NoFaults`] turns faults off).
    pub fn with_fault_hooks(mut self, faults: impl FaultHooks + 'p) -> Self {
        self.extensions.faults = Box::new(faults);
        self
    }

    /// Carries out `shell` and `http` actions with `actions` (a live run's).
    pub fn with_action_runner(mut self, actions: impl ActionRunner + 'p) -> Self {
        self.extensions.actions = Box::new(actions);
        self
    }

    /// Lets `behaviour` play `node`: it receives the node's deliveries and timers (instead of a role's rules or a
    /// mock).
    pub fn with_behaviour(
        mut self,
        node: impl Into<String>,
        behaviour: impl NodeBehaviour + 'p,
    ) -> Self {
        self.extensions
            .behaviours
            .insert(node.into(), Box::new(behaviour));
        self
    }

    /// Checks every request delivered to `node`, and every answer and message it sends, against `contract`
    /// (conformance mode, guide 15.6: a real node of a live run). Violations are failures without a location; a
    /// contract given here replaces a mock's own.
    pub fn with_contract(mut self, node: impl Into<String>, contract: &'p ApiContract) -> Self {
        self.extensions.contracts.insert(node.into(), contract);
        self
    }

    /// Runs the scenario until `max_duration`, a failed `require`, an event storm or the stop check, then decides
    /// open expectations, barriers and invariants.
    pub fn run(self, oracle: &mut dyn ChoiceOracle) -> Result<RunOutcome, RunError> {
        engine::Engine::new(self.plan, &self.options, self.extensions, oracle).run()
    }
}
