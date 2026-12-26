// Copyright (c) 2026 the Sarita project authors

//! Routing messages through the mesh and the fault hooks, and delivering them.

use sarita_sim::ChoicePoint;

use super::engine::{Engine, coordinator};
use super::state::{ActionCtx, Halt};
use super::{CheckpointKind, Message};
use crate::plan::RuleId;
use crate::report::{MessageChoice, MessageChoiceCause};
use crate::value::{Object, Value};

impl Engine<'_, '_> {
    /// Sends a message: schedules its delivery, or records it as blocked. Both drop decisions (the link's, then
    /// the faults') are asked of the oracle, in this order, for every message.
    pub(super) fn route(&mut self, message: Message) -> Result<(), Halt> {
        let now = self.st.now;
        let (source, target) = (message.source.as_str(), message.target.as_str());
        if self.refuses(&message) {
            self.refused(&message);
            return Ok(());
        }
        if let Some(reason) = self.ext.faults.blocked(source, target, now) {
            self.blocked(&message, &reason);
            return Ok(());
        }
        let link_choice = self.oracle.choice_index();
        let arrival = if self.ext.faults.partitioned(source, target, now) {
            None
        } else {
            self.plan.route(source, target, now, self.oracle)?.arrival()
        };
        self.note_choice(
            link_choice,
            MessageChoiceCause::Link,
            arrival.is_none(),
            &message,
        );
        let impairment = self.ext.faults.impairment(source, target, now);
        let chaos_choice = self.oracle.choice_index();
        let point = ChoicePoint::custom(format!("chaos:{source}->{target}"));
        let dropped_by_fault = self.oracle.choose_bernoulli(&point, impairment.drop_rate)?;
        self.note_choice(
            chaos_choice,
            MessageChoiceCause::Chaos,
            dropped_by_fault,
            &message,
        );
        let Some(arrival) = arrival else {
            self.blocked(&message, "partitioned or lost on link");
            return Ok(());
        };
        if dropped_by_fault {
            self.blocked(&message, "dropped by chaos");
            return Ok(());
        }
        let due = arrival.saturating_add(impairment.extra_delay);
        let routed = self.ext.faults.copies(&message, now, self.oracle)?;
        self.schedule_copies(&message, routed, due);
        Ok(())
    }

    /// Records a choice if the oracle counted one since `before` (the plain generator never counts).
    fn note_choice(
        &mut self,
        before: Option<usize>,
        cause: MessageChoiceCause,
        dropped: bool,
        message: &Message,
    ) {
        let (Some(before), Some(after)) = (before, self.oracle.choice_index()) else {
            return;
        };
        if after > before {
            self.st.message_choices.push(MessageChoice {
                index: before,
                cause,
                source: message.source.clone(),
                target: message.target.clone(),
                event_type: message.event_type.clone(),
                time: self.st.now,
                dropped,
                overtook: None,
            });
        }
    }

    pub(super) fn blocked(&mut self, message: &Message, reason: &str) {
        let payload = format!("to:{}|{}|{reason}", message.target, message.event_type);
        self.st.record(&message.source, "PACKET_BLOCKED", payload);
        self.answer_lost(message);
    }

    /// A message arrives: a `DELIVERED` frame; then the receiver (a node behaviour, or the rules of the role it
    /// plays); then the scenario's event rules; then the open expectations.
    pub(super) fn deliver(&mut self, message: Message) -> Result<(), Halt> {
        let plan = self.plan;
        let (source, target, kind) = (&message.source, &message.target, &message.event_type);
        self.checkpoint(CheckpointKind::Delivery, None, || {
            format!("delivery:{source}->{target}:{kind}")
        })?;
        self.st.event_count = self.st.event_count.saturating_add(1);
        if self.refuses(&message) {
            self.refused(&message);
            return Ok(());
        }
        if self.ext.faults.down_at_delivery(target, self.st.now) {
            self.blocked(&message, "node crashed before delivery");
            return Ok(());
        }
        let mut fields: Object = [
            ("from".to_owned(), Value::String(source.clone())),
            ("type".to_owned(), Value::String(kind.clone())),
            ("payload".to_owned(), message.payload.clone()),
        ]
        .into();
        if let Some(request) = &message.request {
            fields.insert("path".into(), Value::String(request.path.clone()));
            let exchange = i64::from_ne_bytes(request.exchange.to_ne_bytes());
            fields.insert("exchange".into(), Value::Integer(exchange));
            if let Some(topic) = request.headers.get("mqtt-topic") {
                fields.insert("topic".into(), Value::String(topic.clone()));
            }
        }
        if let Some(exchange) = message.exchange {
            let number = i64::from_ne_bytes(exchange.number().to_ne_bytes());
            fields.insert("exchange".into(), Value::Integer(number));
        }
        if !message.notes.is_empty() {
            fields.insert("notes".into(), Value::Array(message.notes.clone()));
        }
        if let Some(origin) = &message.origin {
            fields.insert("origin".into(), origin.clone());
        }
        if let Some(bytes) = &message.bytes {
            fields.insert("bytes".into(), bytes.clone());
        }
        self.st.stamp = message.source_time.map(|s| s.at);
        let frame = self
            .st
            .record(target, "DELIVERED", Value::Object(fields).canonical_json());
        let message = Message {
            frame: Some(frame),
            ..message
        };
        let (source, target, kind) = (&message.source, &message.target, &message.event_type);
        self.check_contracts(&message, frame);
        self.count_operations(&message);
        let event: Object = [
            ("Type".to_owned(), Value::String(kind.clone())),
            ("Source".to_owned(), Value::String(source.clone())),
            ("Destination".to_owned(), Value::String(target.clone())),
            (
                "Payload".to_owned(),
                Value::String(message.payload.payload_text()),
            ),
            ("Data".to_owned(), message.payload.clone()),
        ]
        .into();

        // 1. The receiver.
        if self.ext.behaviours.contains_key(target) {
            self.run_behaviour(&message)?;
        } else if let Some(&role) = plan.casts.get(target) {
            let order = plan
                .roles
                .get(role)
                .map(|r| r.order.as_slice())
                .unwrap_or_default();
            for &rule in order {
                let id = RuleId::Role { role, rule };
                let Some(definition) = plan.rule(id) else {
                    continue;
                };
                let ctx = ActionCtx {
                    actor: target.clone(),
                    event: Some(event.clone()),
                    rule: Some(id),
                };
                if self.rule_holds(definition, id, &ctx) {
                    self.fire_rule(id, &ctx)?;
                }
            }
        }
        // 2. Scenario rules reacting to events, on the active agenda (or MAIN).
        for &index in &plan.event_rules {
            let Some(rule) = plan.rules.get(index) else {
                continue;
            };
            if !self.is_active(rule) {
                continue;
            }
            let ctx = coordinator(Some(event.clone()), RuleId::Scenario(index));
            if self.rule_holds(rule, RuleId::Scenario(index), &ctx) {
                self.fire_rule(RuleId::Scenario(index), &ctx)?;
            }
        }
        // 3. Expectations, last.
        self.observe_delivery(&message, frame, &event)
    }
}
