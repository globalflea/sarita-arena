// Copyright (c) 2026 the Sarita project authors

//! `assert(…)`, and the rule that an action whose expression reads a name with no value yet is not carried out.

use super::actions::describe_actual;
use super::engine::Engine;
use super::state::{ActionCtx, ActionPath};
use crate::lang::ast::Expr;
use crate::lang::{SourcePath, print_expression};
use crate::report::{Failure, FailureKind};

impl Engine<'_, '_> {
    /// `assert(condition, "message")`: a false condition, or one that reads a name with no value yet, is an
    /// assertion failure (`ASSERTION_FAILED`).
    pub(super) fn assert_action(
        &mut self,
        condition: &Expr,
        message: Option<&str>,
        ctx: &ActionCtx,
        source: &SourcePath,
    ) {
        let context = self.context(ctx);
        let missing = self.missing(condition);
        let value = crate::expr::evaluate(condition, &context);
        if missing.is_none() && value.is_true() {
            return;
        }
        let mut text = message.map_or_else(
            || format!("assert({})", print_expression(condition)),
            str::to_owned,
        );
        if let Some(why) = &missing {
            text = format!("{text}: {why}");
        }
        self.st
            .assertion_failures
            .push(format!("{}: {text}", self.st.now.clock_string()));
        let frame = self.st.record("Assert", "ASSERTION_FAILED", text.clone());
        let actual = missing.unwrap_or_else(|| describe_actual(condition, &value, &context));
        let failure = Failure {
            location: self.location(source),
            rule: ctx.rule.map(|r| self.plan.rule_label(r)),
            scene: Some(self.st.active_scene.clone()),
            expected: Some(print_expression(condition)),
            actual: Some(actual),
            frames: vec![frame],
            documentation: self.plan.check_documentation(source),
            ..Failure::new(FailureKind::Assertion, text, self.st.now, self.options.seed)
        };
        self.st.failures.push(failure);
    }

    /// Whether `payload` reads a name that has no value yet; if so the action (`emit`, `share`, `http`) is not
    /// carried out and a runtime failure says why (frame `NO_VALUE` from the actor).
    pub(super) fn payload_missing(
        &mut self,
        payload: &Expr,
        word: &str,
        ctx: &ActionCtx,
        path: &ActionPath,
    ) -> bool {
        let Some(why) = self.missing(payload) else {
            return false;
        };
        let message = format!("{word} not carried out: {why}");
        let actor = ctx.actor.clone();
        self.runtime_failure(
            message.clone(),
            &actor,
            "NO_VALUE",
            message,
            ctx,
            Some(path),
        );
        true
    }
}
