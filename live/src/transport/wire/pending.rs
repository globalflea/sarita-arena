// Copyright (c) 2026 the Sarita project authors

//! The requests in flight on one connection, and which one an answer belongs to: the one with the same value in the
//! pairing field, or without such a field the oldest. Arena fills the field in when the scenario leaves it out.

use std::collections::VecDeque;

use sarita_arena_wire::model::{Field, Type};
use serde_json::{Map, Value as Json};

/// The most requests kept waiting on one connection; the oldest is given up for a new one.
const WAITING: usize = 4096;

/// A request that waits for its answer.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Asked {
    /// What the pairing field holds; `None` without one.
    pub(super) value: Option<Json>,
    /// The run's exchange number; `None` when the run did not open one (a mock's own message).
    pub(super) exchange: Option<u64>,
    /// Who asked.
    pub(super) origin: String,
}

/// The requests in flight, oldest first.
#[derive(Debug, Default)]
pub(super) struct Pending {
    waiting: VecDeque<Asked>,
    /// The last pairing value given out.
    last: u64,
}

impl Pending {
    pub(super) fn push(&mut self, asked: Asked) {
        if self.waiting.len() >= WAITING {
            self.waiting.pop_front();
        }
        self.waiting.push_back(asked);
    }

    /// Takes back the request pushed last: it could not be sent.
    pub(super) fn unsent(&mut self) {
        self.waiting.pop_back();
    }

    /// The request that an answer with `value` in its pairing field belongs to, taken out.
    pub(super) fn answered(&mut self, value: Option<&Json>) -> Option<Asked> {
        let at = self
            .waiting
            .iter()
            .position(|a| a.value.as_ref() == value)?;
        self.waiting.remove(at)
    }

    /// Forgets every request; how many there were.
    pub(super) fn clear(&mut self) -> usize {
        let count = self.waiting.len();
        self.waiting.clear();
        count
    }

    /// A value for the pairing `field` that no request in flight has: 1, 2, … up to what fits, then again from 1. A
    /// description allows only a plain unsigned integer there.
    pub(super) fn next(&mut self, field: &Field) -> Json {
        let Type::Unsigned(bits) = field.ty else {
            return Json::from(0);
        };
        // Below 2^63, so that the run's integers hold it.
        let most = (1_u64 << bits.min(63)).saturating_sub(1).max(1);
        // With all of them in flight, the one after the last is used again.
        for _ in 0..=self.waiting.len() {
            self.last = if self.last >= most {
                1
            } else {
                self.last.saturating_add(1)
            };
            let value = Json::from(self.last);
            if self
                .waiting
                .iter()
                .all(|a| a.value.as_ref() != Some(&value))
            {
                return value;
            }
        }
        Json::from(self.last)
    }
}

/// The value that `path` leads to.
pub(super) fn at<'a>(value: &'a Json, path: &[String]) -> Option<&'a Json> {
    path.iter().try_fold(value, |value, name| value.get(name))
}

/// Puts `new` where `path` leads, with the objects on the way; does nothing when something else is in the way.
pub(super) fn put(value: &mut Json, path: &[String], new: Json) {
    let Some((name, rest)) = path.split_first() else {
        *value = new;
        return;
    };
    if let Json::Object(fields) = value {
        let inner = fields.entry(name.clone());
        let inner = inner.or_insert_with(|| Json::Object(Map::new()));
        put(inner, rest, new);
    }
}

#[cfg(test)]
mod tests {
    use sarita_arena_wire::parse;
    use serde_json::json;

    use super::*;

    fn field(ty: &str) -> Field {
        let text = format!(
            "protocol \"p\" {{ endian: big; bits: msb_first; transport: tcp; request: M; response: M; pair by id; }}
             message M {{ id: {ty} }}"
        );
        let protocol = parse("t.awire", &text).unwrap();
        protocol.pairing("M").unwrap().field.clone()
    }

    fn asked(value: Option<Json>, exchange: u64) -> Asked {
        Asked {
            value,
            exchange: Some(exchange),
            origin: "Tester".into(),
        }
    }

    #[test]
    fn values_are_given_out_in_turn_and_never_twice_at_once() {
        let mut pending = Pending::default();
        let id = field("u8 @pairs");
        pending.push(asked(Some(json!(2)), 1));
        assert_eq!(pending.next(&id), json!(1));
        assert_eq!(pending.next(&id), json!(3));
        pending.last = 255;
        assert_eq!(pending.next(&id), json!(1));
    }

    #[test]
    fn an_answer_finds_its_request_by_value_or_else_the_oldest() {
        let mut pending = Pending::default();
        for (value, exchange) in [(7, 1), (8, 2), (7, 3)] {
            pending.push(asked(Some(json!(value)), exchange));
        }
        let mut next = |value: i32| {
            pending
                .answered(Some(&json!(value)))
                .and_then(|a| a.exchange)
        };
        assert_eq!(
            [next(8), next(7), next(9), next(7), next(7)],
            [Some(2), Some(1), None, Some(3), None]
        );
        pending.push(asked(None, 4));
        pending.push(asked(None, 5));
        assert_eq!(pending.answered(None).and_then(|a| a.exchange), Some(4));
        assert_eq!(pending.clear(), 1);
    }

    #[test]
    fn the_requests_kept_are_bounded() {
        let mut pending = Pending::default();
        for exchange in 0..=WAITING as u64 {
            pending.push(asked(None, exchange));
        }
        assert_eq!(pending.answered(None).and_then(|a| a.exchange), Some(1));
        assert_eq!(pending.clear(), WAITING - 1);
    }

    #[test]
    fn a_value_is_put_where_the_path_leads() {
        let path = ["header".to_owned(), "id".to_owned()];
        let mut value = json!({ "x": 1 });
        put(&mut value, &path, json!(5));
        assert_eq!(value, json!({ "x": 1, "header": { "id": 5 } }));
        assert_eq!(at(&value, &path), Some(&json!(5)));
        let mut other = json!("text");
        put(&mut other, &path, json!(5));
        assert_eq!(other, json!("text"));
    }
}
