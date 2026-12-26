// Copyright (c) 2026 the Sarita project authors

//! Named values: one table in the run's state, written by the run loop only, read by
//! conditions and checks as top-level names. A delivery named by `expect delivery … as name` is written at its
//! first match (frame `NAME_BOUND`), a `shell` or `http` result when it arrives (frame `ACTION_DONE`), and an
//! emit's `as name` is its exchange: readable once the answer arrived. Reading a name that has no value yet is a
//! failed check that says why, and makes a `when` or `where` condition false (with a `LOG` note, once per place
//! and name): never a silent `null`.

use std::collections::{BTreeMap, BTreeSet};

use super::Message;
use super::engine::Engine;
use super::state::ActionCtx;
use crate::expr::{MESSAGE, forget_content, name_content};
use crate::lang::ast::Expr;
use crate::plan::{NameDecl, NameKind};
use crate::value::{Object, PathSegment, Value};

/// The names expressions already give a meaning to (the analyzer refuses them for deliveries and actions).
const ROOTS: &[&str] = &[
    "Shared", "Arena", "Event", "body", "status", "headers", "elapsed",
];

/// The table, and what the run loop needs to explain a missing value.
#[derive(Debug, Default)]
pub(super) struct Named {
    /// Name → its value and the frame that wrote it (latest wins).
    pub(super) values: BTreeMap<String, (Value, u64)>,
    /// Names whose action ended without a value, and how (`was stopped at its time limit`).
    pub(super) ended: BTreeMap<String, String>,
    /// Names whose action was started at least once.
    pub(super) started: BTreeSet<String>,
    /// (place, name) already noted as read too early.
    pub(super) noted: BTreeSet<(String, String)>,
}

impl Engine<'_, '_> {
    /// What expressions see: `Shared`, `Arena.Time`, for reactive actions `Event`, and the named values that have
    /// a value.
    pub(super) fn context(&self, ctx: &ActionCtx) -> Object {
        let mut context = self.st.blackboard.context();
        let micros = i64::try_from(self.st.now.as_micros()).unwrap_or(i64::MAX);
        context.insert(
            "Arena".into(),
            Value::Object([("Time".to_owned(), Value::Integer(micros))].into()),
        );
        if let Some(event) = &ctx.event {
            context.insert("Event".into(), Value::Object(event.clone()));
        }
        if !self.plan.names.is_empty() {
            for (name, (value, _)) in &self.st.named.values {
                context.insert(name.clone(), value.clone());
                if self
                    .plan
                    .names
                    .get(name)
                    .is_some_and(|decl| decl.kind != NameKind::Shell)
                {
                    name_content(&mut context, name);
                }
            }
            // An emit may be named like a root (`as Event`): the root keeps its meaning outside its response checks.
            for name in self.st.exchanges.keys() {
                if !context.contains_key(name)
                    && let Some(fields) = self.exchange_fields(name)
                {
                    context.insert(name.clone(), Value::Object(fields));
                    name_content(&mut context, name);
                }
            }
        }
        context
    }

    /// Gives the content of the answer or delivery being checked its two names, `body` and `message`. A value that
    /// the scenario itself calls `message` (`as message`) keeps that name.
    pub(super) fn bind_content(&self, context: &mut Object, content: Value) {
        forget_content(context, "body");
        if !self.plan.names.contains_key(MESSAGE) {
            context.insert(MESSAGE.into(), content.clone());
        }
        context.insert("body".into(), content);
    }

    /// An exchange's answer as a check sees it: `status`, `headers`, `body`, `elapsed` (microseconds), and
    /// `type` when it is a plain message.
    pub(super) fn exchange_fields(&self, name: &str) -> Option<Object> {
        let record = self.st.exchanges.get(name)?;
        let (Value::Object(response), at) = record.response.as_ref()? else {
            return None;
        };
        let elapsed = at.as_micros().saturating_sub(record.sent_at.as_micros());
        let field = |key: &str| response.get(key).cloned().unwrap_or_default();
        let headers = response
            .get("headers")
            .cloned()
            .unwrap_or(Value::Object(Object::new()));
        let mut fields = Object::from([
            ("status".to_owned(), field("status")),
            ("headers".to_owned(), headers),
            ("body".to_owned(), field("body")),
            (
                "elapsed".to_owned(),
                Value::Integer(i64::try_from(elapsed).unwrap_or(i64::MAX)),
            ),
        ]);
        // Only an answer that is a plain message has a type.
        if let Some(message) = response.get("type") {
            fields.insert("type".to_owned(), message.clone());
        }
        Some(fields)
    }

    /// Why `expr` cannot be evaluated yet: the first named value it reads that has none (`'rows' has no value
    /// yet: the shell action at s.arena:12:9 has not finished`). `None` when every name it reads has a value.
    pub(super) fn missing(&self, expr: &Expr) -> Option<String> {
        if self.plan.names.is_empty() {
            return None;
        }
        crate::expr::variables(expr).into_iter().find_map(|path| {
            let name = path.root();
            let decl = self.plan.names.get(name)?;
            // An emit named like a name expressions already use keeps its earlier meaning: never "no value".
            if decl.kind == NameKind::Exchange && ROOTS.contains(&name) {
                return None;
            }
            let at = self
                .location(&decl.path)
                .map_or_else(|| "?".to_owned(), |l| l.to_string());
            let value = match decl.kind {
                NameKind::Exchange => self.exchange_fields(name).map(Value::Object),
                _ => self.st.named.values.get(name).map(|(v, _)| v.clone()),
            };
            let Some(value) = value else {
                return Some(self.why_missing(name, decl, &at));
            };
            let reads_json =
                matches!(path.rest().first(), Some(PathSegment::Key(k)) if k == "json");
            (decl.kind == NameKind::Shell && reads_json && value.get("json").is_none()).then(|| {
                format!(
                    "'{name}.json' has no value: the output of the shell action at {at} is not JSON"
                )
            })
        })
    }

    fn why_missing(&self, name: &str, decl: &NameDecl, at: &str) -> String {
        let (word, what) = match decl.kind {
            NameKind::Exchange => ("request", "has had no response".to_owned()),
            NameKind::Delivery => ("expectation", "has not matched a delivery".to_owned()),
            NameKind::Shell | NameKind::Http => {
                let word = if decl.kind == NameKind::Shell {
                    "shell action"
                } else {
                    "http action"
                };
                if let Some(how) = self.st.named.ended.get(name) {
                    return format!("'{name}' has no value: the {word} at {at} {how}");
                }
                let what = if self.st.named.started.contains(name) {
                    "has not finished"
                } else {
                    "has not run"
                };
                (word, what.to_owned())
            }
        };
        format!("'{name}' has no value yet: the {word} at {at} {what}")
    }

    /// A `when` or `where` condition: false when it reads a name that has no value yet, which is noted once per
    /// place and name (frame `LOG` from `Arena`).
    pub(super) fn condition_holds(&mut self, expr: &Expr, context: &Object, place: &str) -> bool {
        if let Some(why) = self.missing(expr) {
            self.note_missing(place, &why);
            return false;
        }
        crate::expr::holds(expr, context)
    }

    /// Notes once per place and reason that a condition was false because it read a name too early (`place`: `the
    /// condition at s.arena:3:5`, `the where at s.arena:8:9`).
    pub(super) fn note_missing(&mut self, place: &str, why: &str) {
        if self
            .st
            .named
            .noted
            .insert((place.to_owned(), why.to_owned()))
        {
            let text = format!("{place} is false: {why}");
            self.st.record("Arena", "LOG", text);
        }
    }

    /// `expect delivery … as name` matched for the first time: the delivery becomes the name's value.
    pub(super) fn bind_delivery(&mut self, name: &str, message: &Message, frame: u64) {
        let mut value: Object = [
            ("type".to_owned(), Value::String(message.event_type.clone())),
            ("source".to_owned(), Value::String(message.source.clone())),
            ("target".to_owned(), Value::String(message.target.clone())),
            ("body".to_owned(), message.payload.clone()),
            (
                "time".to_owned(),
                Value::Integer(i64::try_from(self.st.now.as_micros()).unwrap_or(i64::MAX)),
            ),
            (
                "frame".to_owned(),
                Value::Integer(i64::try_from(frame).unwrap_or(i64::MAX)),
            ),
        ]
        .into();
        if let Some(request) = &message.request {
            let headers = request
                .headers
                .iter()
                .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                .collect();
            value.insert("body".into(), request.body.clone());
            value.insert("method".into(), Value::String(request.method.clone()));
            value.insert("path".into(), Value::String(request.path.clone()));
            value.insert("headers".into(), Value::Object(headers));
            value.insert("tls".into(), request.tls.clone());
        }
        let mut note: Object = [
            ("name".to_owned(), Value::String(name.to_owned())),
            (
                "frame".to_owned(),
                Value::Integer(i64::try_from(frame).unwrap_or(i64::MAX)),
            ),
        ]
        .into();
        if let Some((_, earlier)) = self.st.named.values.get(name) {
            let earlier = Value::Integer(i64::try_from(*earlier).unwrap_or(i64::MAX));
            note.insert("replaces".into(), earlier);
        }
        let text = Value::Object(note).canonical_json();
        let bound = self.st.record("Expect", "NAME_BOUND", text);
        self.st
            .named
            .values
            .insert(name.to_owned(), (Value::Object(value), bound));
    }
}
