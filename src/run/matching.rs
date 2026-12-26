// Copyright (c) 2026 the Sarita project authors

//! What a watcher looks at: response checks, and whether a delivery matches a pattern.

use super::Message;
use super::actions::describe_actual;
use super::engine::Engine;
use super::state::{ActionCtx, Halt};
use super::watcher::Watcher;
use crate::lang::ast::{DeliveryPattern, Expectation, NodePattern};
use crate::lang::print_expression;
use crate::plan::COORDINATOR;
use crate::value::{Object, Value};

impl<'p> Engine<'p, '_> {
    pub(super) fn check_response(&mut self, watcher: &Watcher<'p>) -> Result<(), Halt> {
        let Expectation::Response {
            exchange, checks, ..
        } = watcher.expectation
        else {
            return self.fail(watcher, "no response", None, None);
        };
        let Some(fields) = self.exchange_fields(exchange) else {
            return self.fail(watcher, "no response", None, None);
        };
        let ctx = ActionCtx {
            actor: COORDINATOR.to_owned(),
            event: None,
            rule: watcher.rule,
        };
        let mut context = self.context(&ctx);
        context.extend(fields.clone());
        let content = fields.get("body").cloned().unwrap_or_default();
        self.bind_content(&mut context, content);
        context.insert(exchange.clone(), Value::Object(fields));
        crate::expr::name_content(&mut context, exchange);
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        for check in checks {
            if let Some(why) = self.missing(check) {
                expected.push(print_expression(check));
                actual.push(why);
                continue;
            }
            let value = crate::expr::evaluate(check, &context);
            if !value.is_true() {
                expected.push(print_expression(check));
                actual.push(describe_actual(check, &value, &context));
            }
        }
        if expected.is_empty() {
            self.met(watcher);
            return Ok(());
        }
        let reason = format!("{} check(s) failed", expected.len());
        self.fail(
            watcher,
            &reason,
            Some(expected.join("; ")),
            Some(actual.join("; ")),
        )
    }

    /// Whether `message` matches `pattern`; `Err` with the reason when its `where` reads a name that has no value
    /// yet (the delivery does not match).
    pub(super) fn matches(
        &self,
        pattern: &DeliveryPattern,
        message: &Message,
        event: &Object,
        watcher: &Watcher<'_>,
    ) -> Result<bool, String> {
        if !self.node_matches(&pattern.source, &message.source)
            || !self.node_matches(&pattern.target, &message.target)
        {
            return Ok(false);
        }
        if let Some(wanted) = &pattern.message {
            match &message.request {
                Some(request) => {
                    if request.method.to_lowercase() != wanted.to_lowercase() {
                        return Ok(false);
                    }
                    if pattern
                        .path
                        .as_ref()
                        .is_some_and(|t| !path_matches(&request.path, t))
                    {
                        return Ok(false);
                    }
                }
                None => {
                    if message.event_type != *wanted || pattern.path.is_some() {
                        return Ok(false);
                    }
                }
            }
        }
        if let Some(condition) = &pattern.condition {
            if let Some(why) = self.missing(condition) {
                return Err(why);
            }
            let ctx = ActionCtx {
                actor: COORDINATOR.to_owned(),
                event: Some(event.clone()),
                rule: watcher.rule,
            };
            let mut context = self.context(&ctx);
            let body = message
                .request
                .as_ref()
                .map_or(&message.payload, |r| &r.body);
            self.bind_content(&mut context, body.clone());
            return Ok(crate::expr::holds(condition, &context));
        }
        Ok(true)
    }

    fn node_matches(&self, pattern: &NodePattern, node: &str) -> bool {
        match pattern {
            NodePattern::Any => true,
            NodePattern::Endpoint(endpoint) => self.plan.mocks.matches(endpoint, node),
        }
    }
}

/// Whether a request path matches a template such as `/orders/{id}` (segment by segment; a query is ignored).
pub(crate) fn path_matches(path: &str, template: &str) -> bool {
    let path = path.split('?').next().unwrap_or(path);
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let pattern: Vec<&str> = template.split('/').filter(|s| !s.is_empty()).collect();
    parts.len() == pattern.len()
        && parts.iter().zip(&pattern).all(|(part, pat)| {
            let parameter = pat.starts_with('{') && pat.ends_with('}') && pat.chars().count() > 2;
            parameter || part == pat
        })
}
