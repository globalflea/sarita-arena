// Copyright (c) 2026 the Sarita project authors

//! A stand-in for a live run's actions in virtual time: a time source whose inbox delivers each action's result at
//! the time the test chose, and an action runner that schedules those results.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use sarita_arena::VirtualTime;
use sarita_arena::plan::Plan;
use sarita_arena::run::{
    ActionOutcome, ActionResult, ActionRunner, Inbound, OutsideAction, RunOptions, RunOutcome,
    Runner, TimeSource,
};
use sarita_sim::Xoshiro256StarStar;

type Queue = Rc<RefCell<Vec<(VirtualTime, Inbound)>>>;

/// When and how each action ends (`None`: it never does).
type Script = Box<dyn Fn(&OutsideAction) -> Option<(u64, ActionOutcome)>>;

/// Virtual time that stops at each scheduled result.
pub struct ScriptedClock {
    now: Rc<Cell<VirtualTime>>,
    queue: Queue,
}

impl TimeSource for ScriptedClock {
    fn now(&self) -> VirtualTime {
        self.now.get()
    }
    fn advance_to(&mut self, target: VirtualTime) -> VirtualTime {
        let now = self.now.get();
        let next = self
            .queue
            .borrow()
            .iter()
            .map(|(due, _)| *due)
            .filter(|due| *due > now)
            .min();
        let reached = next.map_or(target, |due| due.min(target)).max(now);
        self.now.set(reached);
        reached
    }
    fn drain_inbox(&mut self) -> Vec<Inbound> {
        let now = self.now.get();
        let mut queue = self.queue.borrow_mut();
        let (due, later): (Vec<_>, Vec<_>) = queue.drain(..).partition(|(at, _)| *at <= now);
        *queue = later;
        due.into_iter().map(|(_, item)| item).collect()
    }
}

/// Answers each action after the delay and with the outcome `script` gives (`None`: never).
pub struct ScriptedActions {
    now: Rc<Cell<VirtualTime>>,
    queue: Queue,
    script: Script,
    /// Every action handed over.
    pub started: Rc<RefCell<Vec<OutsideAction>>>,
}

impl ActionRunner for ScriptedActions {
    fn start(&mut self, action: OutsideAction) -> Result<(), String> {
        if let Some((delay_ms, outcome)) = (self.script)(&action) {
            let due = self
                .now
                .get()
                .saturating_add(VirtualTime::from_ticks(delay_ms * 1_000_000));
            let result = ActionResult {
                id: action.id,
                outcome,
                took_micros: delay_ms * 1_000,
            };
            self.queue
                .borrow_mut()
                .push((due, Inbound::ActionDone(result)));
        }
        self.started.borrow_mut().push(action);
        Ok(())
    }
}

/// Runs `plan` for `duration` with actions answered by `script`; returns the outcome and the actions handed over.
pub fn run_scripted(
    plan: &Plan,
    duration: VirtualTime,
    script: impl Fn(&OutsideAction) -> Option<(u64, ActionOutcome)> + 'static,
) -> (RunOutcome, Vec<OutsideAction>) {
    let now = Rc::new(Cell::new(VirtualTime::ZERO));
    let queue: Queue = Rc::default();
    let started = Rc::new(RefCell::new(Vec::new()));
    let clock = ScriptedClock {
        now: now.clone(),
        queue: queue.clone(),
    };
    let actions = ScriptedActions {
        now,
        queue,
        script: Box::new(script),
        started: started.clone(),
    };
    let options = RunOptions {
        max_duration: duration,
        ..RunOptions::default()
    };
    let outcome = Runner::new(plan, options)
        .with_time_source(clock)
        .with_action_runner(actions)
        .run(&mut Xoshiro256StarStar::new(42))
        .expect("run");
    let started = started.borrow().clone();
    (outcome, started)
}
