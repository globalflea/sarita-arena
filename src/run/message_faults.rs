// Copyright (c) 2026 the Sarita project authors

//! Connection and message faults acting on one routed message (guide 10.3 and 10.4): disconnect, then the active
//! message faults in the order they were injected. Frames: `PACKET_BLOCKED` for a disconnected end or a dropped
//! message, `FAULT_APPLIED` for what was done.

use sarita_sim::{ChoiceError, ChoiceOracle, ChoicePoint, Xoshiro256StarStar};

use super::chaos::Chaos;
use super::hooks::{FaultNote, MessageCopy, Routed};
use super::message::Message;
use crate::VirtualTime;
use crate::lang::ast::MessageFaultKind;
use crate::value::{Object, Value};

/// The deliveries of `message` under the faults active at `now`: none (disconnected or dropped), one, or two
/// (duplicated), with an extra delay and possibly a changed payload. Draws only while a matching fault is active.
pub(super) fn apply(
    chaos: &Chaos<'_>,
    message: &Message,
    now: VirtualTime,
    oracle: &mut dyn ChoiceOracle,
) -> Result<Routed, ChoiceError> {
    let (source, target, event_type) = (&message.source, &message.target, &message.event_type);
    let mut notes = Vec::new();
    let blocked = |reason: &str| FaultNote {
        source: source.clone(),
        event_type: "PACKET_BLOCKED".into(),
        payload: format!("to:{target}|{event_type}|{reason}"),
    };
    for node in [source, target] {
        if chaos.is_disconnected(node, now) {
            notes.push(blocked(&format!("{node} disconnected")));
            return Ok(Routed {
                copies: Vec::new(),
                notes,
            });
        }
    }
    let faults = chaos.message_faults(source, target, now);
    if faults.is_empty() {
        return Ok(Routed::unchanged(message));
    }
    let mut payload = message.payload.clone();
    let mut delay = VirtualTime::ZERO;
    let mut copies = 1usize;
    let response = event_type == "RESPONSE";
    for fault in faults {
        let name = fault.kind.name();
        let point = ChoicePoint::custom(format!("fault:{name}:{source}->{target}"));
        let applied = |detail: &str| FaultNote {
            source: "Chaos".into(),
            event_type: "FAULT_APPLIED".into(),
            payload: format!("{name}|{source}->{target}|{event_type}|{detail}"),
        };
        match &fault.kind {
            MessageFaultKind::Drop { rate } => {
                if oracle.choose_bernoulli(&point, *rate)? {
                    notes.push(blocked("dropped by chaos drop"));
                    return Ok(Routed {
                        copies: Vec::new(),
                        notes,
                    });
                }
            }
            MessageFaultKind::Duplicate { rate } => {
                if oracle.choose_bernoulli(&point, *rate)? {
                    copies = copies.saturating_add(1);
                    notes.push(applied("delivered twice"));
                }
            }
            MessageFaultKind::Reorder { window } => {
                let span = window.as_micros().saturating_add(1);
                let extra = oracle.generator().next_u64() % span;
                delay = delay.saturating_add(VirtualTime::from_ticks(extra.saturating_mul(1_000)));
            }
            MessageFaultKind::Stall { delay: stall } => {
                let stall = stall.to_virtual_time();
                delay = delay.saturating_add(stall);
                notes.push(applied(&format!("held {}", stall.clock_string())));
            }
            MessageFaultKind::Status { code, rate } => {
                // Only answers; anything else is untouched and draws nothing.
                let Value::Object(fields) = &payload else {
                    continue;
                };
                if !response {
                    continue;
                }
                if oracle.choose_bernoulli(&point, *rate)? {
                    let mut fields = fields.clone();
                    fields.insert("status".into(), Value::Integer(i64::from(*code)));
                    let body = Object::from([(
                        "error".to_owned(),
                        Value::String(format!("injected status {code}")),
                    )]);
                    fields.insert("body".into(), Value::Object(body));
                    payload = Value::Object(fields);
                    notes.push(applied(&format!("status {code}")));
                }
            }
            MessageFaultKind::Corrupt { rate } => {
                if oracle.choose_bernoulli(&point, *rate)? {
                    let (corrupted, how) = corrupt(&payload, response, oracle.generator());
                    payload = corrupted;
                    notes.push(applied(&how));
                }
            }
        }
    }
    let copy = MessageCopy { delay, payload };
    Ok(Routed {
        copies: vec![copy; copies],
        notes,
    })
}

/// Truncated text, a field with the wrong type, or a missing field; for an answer, its body is corrupted, not the
/// answer itself.
pub(super) fn corrupt(
    payload: &Value,
    response: bool,
    generator: &mut Xoshiro256StarStar,
) -> (Value, String) {
    if let (true, Value::Object(fields)) = (response, payload) {
        let body = fields.get("body").cloned().unwrap_or(Value::Null);
        let (body, how) = corrupt(&body, false, generator);
        let mut fields = fields.clone();
        fields.insert("body".into(), body);
        return (Value::Object(fields), how);
    }
    let truncated = || {
        let text = payload.canonical_json();
        let half = text.chars().count() / 2;
        (
            Value::String(text.chars().take(half).collect()),
            "truncated".to_owned(),
        )
    };
    let Value::Object(fields) = payload else {
        return truncated();
    };
    let count = u64::try_from(fields.len()).unwrap_or(u64::MAX);
    if count == 0 {
        return truncated();
    }
    let position = usize::try_from(generator.next_u64() % count).unwrap_or(0);
    let Some(key) = fields.keys().nth(position).cloned() else {
        return truncated();
    };
    let mut fields = fields.clone();
    match generator.next_u64() % 3 {
        0 => truncated(),
        1 => {
            let wrong = match fields.get(&key) {
                Some(Value::String(_)) => Value::Integer(0),
                _ => Value::from("corrupted"),
            };
            fields.insert(key.clone(), wrong);
            (Value::Object(fields), format!("wrong type: {key}"))
        }
        _ => {
            fields.remove(&key);
            (Value::Object(fields), format!("missing field: {key}"))
        }
    }
}
