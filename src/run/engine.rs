// Copyright (c) 2026 the Sarita project authors

//! The run loop: settle the current instant, advance to the next due time, repeat until the end.

use sarita_sim::ChoiceOracle;

use super::queue::Work;
use super::state::{ActionCtx, ActionPath, Halt, RunState};
use super::{Checkpoint, CheckpointKind, Extensions, RunOptions};
use crate::VirtualTime;
use crate::lang::ast::{DEFAULT_AGENDA, Rule, Trigger};
use crate::lang::{SourceLocation, SourcePath};
use crate::plan::{COORDINATOR, Plan, RuleId, rule_condition};
use crate::value::Object;

/// One run in progress: the borrowed plan, the run's own state and its pluggable parts.
pub(super) struct Engine<'p, 'o> {
    pub(super) plan: &'p Plan,
    pub(super) options: &'o RunOptions,
    pub(super) ext: Extensions<'p>,
    pub(super) oracle: &'o mut dyn ChoiceOracle,
    pub(super) st: RunState<'p>,
}

impl<'p, 'o> Engine<'p, 'o> {
    pub(super) fn new(
        plan: &'p Plan,
        options: &'o RunOptions,
        ext: Extensions<'p>,
        oracle: &'o mut dyn ChoiceOracle,
    ) -> Self {
        let now = ext.time.now();
        let mut st = RunState::new(now);
        st.coverage = crate::report::Coverage::initial(&plan.mocks);
        Engine {
            plan,
            options,
            ext,
            oracle,
            st,
        }
    }

    /// Runs until the end of the run (or an early stop) and returns the time reached.
    pub(super) fn run_loop(&mut self) -> Result<VirtualTime, Halt> {
        let end = self.options.max_duration;
        let tick = self.options.tick.max(VirtualTime::from_ticks(1_000));
        let ticking = self.plan.time_conditions || self.ext.time.needs_ticks();
        self.prepare_contracts();
        self.start_behaviours()?;
        // Time 0 of the scenario first (rules at 0 ms, the `Init` agenda, what they set up), then what arrived from
        // outside before the start, at time 0 in arrival order.
        // A virtual run's inbox is empty, so its order is unchanged.
        self.schedule_timed_rules();
        self.settle()?;
        if self.drain_inbox()? {
            self.settle()?;
        }
        self.check_barrier_timeouts();
        let mut next_tick = self.st.now.saturating_add(tick);
        while self.st.now < end {
            let now = self.st.now;
            let mut target = if ticking { next_tick.min(end) } else { end };
            if let Some(due) = self.st.queue.next_due() {
                target = target.min(due);
            }
            if let Some(timeout) = self.next_barrier_timeout(now) {
                target = target.min(timeout);
            }
            let reached = self.ext.time.advance_to(target).max(now);
            self.st.now = reached;
            let arrived = self.drain_inbox()?;
            // A paused or capped clock with nothing arriving from outside: nothing more can happen.
            if reached <= now && !arrived {
                break;
            }
            self.settle()?;
            if next_tick <= reached {
                // The first tick after `reached`, on the grid that started with the run.
                let behind =
                    reached.ticks().saturating_sub(next_tick.ticks()) / tick.ticks().max(1);
                let steps = behind.saturating_add(1).saturating_mul(tick.ticks());
                next_tick = next_tick.saturating_add(VirtualTime::from_ticks(steps));
            }
            self.check_barrier_timeouts();
        }
        Ok(self.st.now)
    }

    /// Processes everything due now, re-evaluating condition rules after each round, until nothing is due. More
    /// than the limit of work items, or of rounds, at one instant is an event storm.
    pub(super) fn settle(&mut self) -> Result<(), Halt> {
        let limit = self.options.max_events_per_instant;
        let mut processed = 0usize;
        let mut rounds = 0usize;
        loop {
            while let Some(work) = self.next_work()? {
                processed = processed.saturating_add(1);
                if processed > limit {
                    return Err(Halt::Storm);
                }
                self.perform(work)?;
            }
            self.evaluate_condition_rules()?;
            rounds = rounds.saturating_add(1);
            if rounds > limit {
                return Err(Halt::Storm);
            }
            if !self.st.queue.has_due(self.st.now) {
                return Ok(());
            }
        }
    }

    fn perform(&mut self, work: Work<'p>) -> Result<(), Halt> {
        match work {
            Work::Actions { actions, ctx, base } => {
                for (j, action) in actions.iter().enumerate() {
                    self.execute(action, &ctx, base.child(j))?;
                }
                Ok(())
            }
            Work::Delivery(message) => self.deliver(message),
            Work::Output(message) => {
                self.st.record(
                    &message.source,
                    &message.event_type,
                    message.payload.payload_text(),
                );
                self.route(message)
            }
            Work::Timer {
                node,
                name,
                generation,
            } => self.fire_timer(&node, &name, generation),
            Work::WatcherDeadline(id) => self.close_watcher(id),
            Work::Trigger(index) => self.fire_timed_rule(index),
            Work::Reconnect(node) => self.reconnect(&node),
            Work::Process {
                message,
                generation,
            } => self.process_due(message, generation),
        }
    }

    pub(super) fn is_active(&self, rule: &Rule) -> bool {
        rule.agenda == self.st.active_agenda || rule.agenda == DEFAULT_AGENDA
    }

    /// `when` rules without `Event` fire when their condition goes from false to true.
    fn evaluate_condition_rules(&mut self) -> Result<(), Halt> {
        let plan = self.plan;
        for &index in &plan.condition_rules {
            let Some(rule) = plan.rules.get(index) else {
                continue;
            };
            if !self.is_active(rule) {
                self.st.last_truth.insert(index, false);
                continue;
            }
            let ctx = coordinator(None, RuleId::Scenario(index));
            let holds = self.rule_holds(rule, RuleId::Scenario(index), &ctx);
            let was = self.st.last_truth.insert(index, holds).unwrap_or(false);
            if holds && !was {
                self.fire_rule(RuleId::Scenario(index), &ctx)?;
            }
        }
        Ok(())
    }

    fn schedule_timed_rules(&mut self) {
        let plan = self.plan;
        let now = self.st.now;
        for &index in &plan.timed_rules {
            match plan.rules.get(index).map(|r| &r.trigger) {
                Some(Trigger::At { time, .. }) => {
                    let at = time.to_virtual_time();
                    if at >= now {
                        self.st.queue.schedule(at, Work::Trigger(index));
                    }
                }
                Some(Trigger::Every { period, .. }) => {
                    self.st.queue.schedule(
                        now.saturating_add(period.to_virtual_time()),
                        Work::Trigger(index),
                    );
                }
                Some(Trigger::When(_)) | None => {}
            }
        }
    }

    fn fire_timed_rule(&mut self, index: usize) -> Result<(), Halt> {
        let plan = self.plan;
        let Some(rule) = plan.rules.get(index) else {
            return Ok(());
        };
        if let Trigger::Every { period, .. } = &rule.trigger {
            let next = self.st.now.saturating_add(period.to_virtual_time());
            self.st.queue.schedule(next, Work::Trigger(index));
        }
        if !self.is_active(rule) {
            return Ok(());
        }
        let ctx = coordinator(None, RuleId::Scenario(index));
        if self.rule_holds(rule, RuleId::Scenario(index), &ctx) {
            self.fire_rule(RuleId::Scenario(index), &ctx)?;
        }
        Ok(())
    }

    /// Whether rule `id`'s condition holds (false while it reads a name that has no value yet).
    pub(super) fn rule_holds(&mut self, rule: &Rule, id: RuleId, ctx: &ActionCtx) -> bool {
        let condition = rule_condition(rule);
        if self.plan.names.is_empty() {
            return crate::expr::holds(condition, &self.context(ctx));
        }
        let place = self.plan.rule_path(id).and_then(|p| self.location(&p));
        let place = place.map_or_else(|| self.plan.rule_label(id), |l| l.to_string());
        let place = format!("the condition at {place}");
        let context = self.context(ctx);
        self.condition_holds(condition, &context, &place)
    }

    /// Runs a rule's actions in order.
    pub(super) fn fire_rule(&mut self, id: RuleId, ctx: &ActionCtx) -> Result<(), Halt> {
        let plan = self.plan;
        let (Some(rule), Some(path)) = (plan.rule(id), plan.rule_path(id)) else {
            return Ok(());
        };
        self.checkpoint(CheckpointKind::Rule, Some(&path), String::new)?;
        self.st.last_rule = Some(id);
        let base = ActionPath {
            rule: id,
            indexes: Vec::new(),
        };
        for (i, action) in rule.actions.iter().enumerate() {
            self.execute(action, ctx, base.child(i))?;
        }
        Ok(())
    }

    /// The source path of an action.
    pub(super) fn action_source(&self, path: &ActionPath) -> SourcePath {
        match self.plan.rule_path(path.rule) {
            Some(SourcePath::Rule { role, name }) => {
                SourcePath::action(role.as_deref(), &name, path.indexes.clone())
            }
            _ => SourcePath::action(None, "", path.indexes.clone()),
        }
    }

    pub(super) fn location(&self, path: &SourcePath) -> Option<SourceLocation> {
        self.plan.source_map.get(path).cloned()
    }

    /// Counts a checkpoint and asks the stop check whether to go on. `source` is the element's source path;
    /// without one, `describe` names it (`delivery:A->B:PING`).
    pub(super) fn checkpoint(
        &mut self,
        kind: CheckpointKind,
        source: Option<&SourcePath>,
        describe: impl FnOnce() -> String,
    ) -> Result<(), Halt> {
        self.st.checkpoints = self.st.checkpoints.saturating_add(1);
        if self.ext.stop.is_none() {
            return Ok(());
        }
        let (path, location) = match source {
            Some(source) => (source.to_string(), self.location(source)),
            None => (describe(), None),
        };
        let checkpoint = Checkpoint {
            sequence: self.st.checkpoints,
            kind,
            time: self.st.now,
            path,
            location,
            scene: self.st.active_scene.clone(),
            pending_work: self.st.queue.len(),
        };
        let stopped = self
            .ext
            .stop
            .as_mut()
            .is_some_and(|stop| stop(&checkpoint).is_break());
        if stopped { Err(Halt::Stopped) } else { Ok(()) }
    }
}

/// The context of a scenario rule: it runs as `Coordinator`.
pub(super) fn coordinator(event: Option<Object>, rule: RuleId) -> ActionCtx {
    ActionCtx {
        actor: COORDINATOR.to_owned(),
        event,
        rule: Some(rule),
    }
}
