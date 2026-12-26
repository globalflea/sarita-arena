// Copyright (c) 2026 the Sarita project authors

//! Executing one action.

use super::engine::Engine;
use super::queue::Work;
use super::state::{ActionCtx, ActionPath, Halt};
use super::{CheckpointKind, Message, Request};
use crate::lang::ast::{Action, ChaosFault, DeviceTarget, Emit, Expr};
use crate::lang::{print_action, print_expression};
use crate::report::{Failure, FailureKind};
use crate::value::{Object, Value};

impl<'p> Engine<'p, '_> {
    /// Executes one action of a rule (or of an `after` block). `path` is its position, for checkpoints and
    /// failure locations.
    pub(super) fn execute(
        &mut self,
        action: &'p Action,
        ctx: &ActionCtx,
        path: ActionPath,
    ) -> Result<(), Halt> {
        let source = self.action_source(&path);
        self.checkpoint(CheckpointKind::Action, Some(&source), String::new)?;
        self.st.event_count = self.st.event_count.saturating_add(1);
        match action {
            Action::Scene(scene) => {
                self.st.active_scene.clone_from(scene);
                self.st.active_agenda.clone_from(scene);
                self.st.record("Arena", "SCENE_CHANGE", scene.clone());
                Ok(())
            }
            Action::Emit(emit) => self.emit(emit, ctx, &path),
            Action::Share {
                payload,
                destinations,
            } => {
                if self.payload_missing(payload, "share", ctx, &path) {
                    return Ok(());
                }
                let value = crate::expr::evaluate(payload, &self.context(ctx));
                let fields = match &value {
                    Value::Object(fields) => fields.clone(),
                    other => [("value".to_owned(), other.clone())].into(),
                };
                // Visible to every rule as Shared.<actor> at once; invariants see it from the next frame on.
                self.st.blackboard.record(&ctx.actor, fields);
                let next = self.st.recorder.next_sequence();
                let snapshot = self.st.blackboard.context();
                self.st.shared_snapshots.push((next, snapshot));
                let text = value.payload_text();
                for destination in destinations {
                    self.st
                        .record(&ctx.actor, "SHARE", format!("{destination}: {text}"));
                }
                Ok(())
            }
            Action::Arrive { actor, barrier } => {
                match self.st.barriers.arrive(self.plan, barrier, actor) {
                    Ok(_) => {
                        self.st.record(actor, "BARRIER_ARRIVAL", barrier.clone());
                    }
                    Err(error) => {
                        let message =
                            format!("{actor} could not arrive at barrier '{barrier}': {error}");
                        self.runtime_failure(
                            message,
                            actor,
                            "BARRIER_ERROR",
                            barrier.clone(),
                            ctx,
                            Some(&path),
                        );
                    }
                }
                Ok(())
            }
            Action::Assert {
                condition, message, ..
            } => {
                self.assert_action(condition, message.as_deref(), ctx, &source);
                Ok(())
            }
            Action::Chaos(fault) => {
                self.chaos(fault);
                self.st
                    .record("Chaos", "FAULT_INJECTED", print_action(action));
                Ok(())
            }
            Action::After { delay, actions } => {
                let due = self.st.now.saturating_add(delay.to_virtual_time());
                let work = Work::Actions {
                    actions,
                    ctx: ctx.clone(),
                    base: path,
                };
                self.st.queue.schedule(due, work);
                Ok(())
            }
            Action::Log(text) => {
                self.st.record("Log", "LOG", text.clone());
                Ok(())
            }
            Action::Expect {
                expectation,
                hard,
                label,
                ..
            } => self.arm(expectation, *hard, label.as_deref(), ctx, path),
            Action::Shell(_) | Action::Http(_) => {
                self.start_outside(action, ctx, &path);
                Ok(())
            }
        }
    }

    fn emit(&mut self, emit: &Emit, ctx: &ActionCtx, path: &ActionPath) -> Result<(), Halt> {
        if let Some(payload) = &emit.payload
            && self.payload_missing(payload, "emit", ctx, path)
        {
            return Ok(());
        }
        let value = match &emit.payload {
            Some(expr) => crate::expr::evaluate(expr, &self.context(ctx)),
            None => Value::String(emit.message.clone()),
        };
        self.st
            .record(&emit.source, &emit.message, value.payload_text());
        let request = match &emit.path {
            Some(path) => {
                let exchange = self.open_exchange(emit);
                Some(Request {
                    method: emit.message.clone(),
                    path: path.clone(),
                    headers: emit.headers.clone().unwrap_or_default(),
                    body: if emit.payload.is_some() {
                        value.clone()
                    } else {
                        Value::Null
                    },
                    origin: emit.source.clone(),
                    exchange,
                    tls: Value::Null,
                })
            }
            None => None,
        };
        let exchange = self.asks(emit);
        self.route(Message {
            source: emit.source.clone(),
            target: emit.target.clone(),
            event_type: emit.message.clone(),
            payload: value,
            request,
            source_time: None,
            exchange,
            notes: Vec::new(),
            origin: None,
            bytes: None,
            frame: None,
        })
    }

    /// Starts a fault: the fault hooks keep what stays active; a disconnect records `DISCONNECTED` for each node it
    /// names (in name order) and schedules `RECONNECTED`; a device fault sends `FAULT` now and `FAULT_CLEARED` when
    /// it ends to each mock it names (in name order).
    fn chaos(&mut self, fault: &ChaosFault) {
        let plan = self.plan;
        let now = self.st.now;
        let was_down = self.process_target(fault).map(|node| self.is_down(node));
        self.ext.faults.inject(fault, now);
        if let Some(was_down) = was_down {
            self.process_action(fault, was_down);
        }
        match fault {
            ChaosFault::Disconnect { target, duration } => {
                let duration = duration.to_virtual_time();
                for node in plan
                    .node_names
                    .iter()
                    .filter(|n| plan.mocks.matches(target, n))
                {
                    let text = format!("for {}", duration.clock_string());
                    self.st.record(node, "DISCONNECTED", text);
                    self.ext.faults.connection_changed(node, false, now);
                    let work = Work::Reconnect(node.clone());
                    self.st.queue.schedule(now.saturating_add(duration), work);
                }
            }
            ChaosFault::Device {
                target,
                code,
                duration,
            } => {
                let end = now.saturating_add(duration.to_virtual_time());
                for instance in plan.mocks.instances.values() {
                    let named = match target {
                        DeviceTarget::Node(endpoint) => {
                            plan.mocks.matches(endpoint, &instance.name)
                        }
                        DeviceTarget::Tagged { key, value } => plan
                            .mocks
                            .templates
                            .get(&instance.template)
                            .is_some_and(|t| t.tags.get(key) == Some(value)),
                    };
                    if !named {
                        continue;
                    }
                    for (event_type, active, at) in
                        [("FAULT", true, now), ("FAULT_CLEARED", false, end)]
                    {
                        let payload = Object::from([
                            ("code".to_owned(), Value::String(code.clone())),
                            ("active".to_owned(), Value::Boolean(active)),
                        ]);
                        let message = Message {
                            source: "Chaos".into(),
                            target: instance.name.clone(),
                            event_type: event_type.into(),
                            payload: Value::Object(payload),
                            request: None,
                            source_time: None,
                            exchange: None,
                            notes: Vec::new(),
                            origin: None,
                            bytes: None,
                            frame: None,
                        };
                        self.st.queue.schedule(at, Work::Delivery(message));
                    }
                }
            }
            ChaosFault::Partition { .. }
            | ChaosFault::Drop { .. }
            | ChaosFault::Crash { .. }
            | ChaosFault::Stop { .. }
            | ChaosFault::Start { .. }
            | ChaosFault::Latency { .. }
            | ChaosFault::HealAll
            | ChaosFault::Message(_) => {}
        }
    }

    /// A disconnect ends: frame `RECONNECTED`, and the hooks are told.
    pub(super) fn reconnect(&mut self, node: &str) -> Result<(), Halt> {
        self.st.record(node, "RECONNECTED", "");
        self.ext.faults.connection_changed(node, true, self.st.now);
        Ok(())
    }

    /// Records a runtime failure with an evidence frame: `time: message` in the runtime errors, frame
    /// `event_type` from `node`.
    pub(super) fn runtime_failure(
        &mut self,
        message: String,
        node: &str,
        event_type: &str,
        payload: String,
        ctx: &ActionCtx,
        path: Option<&ActionPath>,
    ) {
        self.st
            .runtime_errors
            .push(format!("{}: {message}", self.st.now.clock_string()));
        let frame = self.st.record(node, event_type, payload);
        let location = path.and_then(|p| self.location(&self.action_source(p)));
        let failure = Failure {
            location,
            rule: ctx.rule.map(|r| self.plan.rule_label(r)),
            scene: Some(self.st.active_scene.clone()),
            frames: vec![frame],
            ..Failure::new(
                FailureKind::Runtime,
                message,
                self.st.now,
                self.options.seed,
            )
        };
        self.st.failures.push(failure);
    }
}

/// For a comparison, the value of each side; otherwise what the condition evaluated to.
pub(super) fn describe_actual(condition: &Expr, value: &Value, context: &Object) -> String {
    if let Expr::Binary { left, right, .. } = condition {
        let l = crate::expr::evaluate(left, context).canonical_json();
        let r = crate::expr::evaluate(right, context).canonical_json();
        return format!(
            "{} = {l}, {} = {r}",
            print_expression(left),
            print_expression(right)
        );
    }
    format!("evaluated to {}", value.canonical_json())
}
