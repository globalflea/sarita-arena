// Copyright (c) 2026 the Sarita project authors

//! One engine run of a mock: the data context (facts, `state`, `self`, `arena`, the input), Arena's functions, the
//! rule engine, and what is kept afterwards.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use sarita_stream::StreamError;
use sarita_stream::engine::RuleEngine;
use sarita_stream::model::{DataContext, FactValue};

use sarita_arena_js::ScriptModule;

use super::input::MockInput;
use super::lend::lend;
use super::sink::{MockEffect, Sink, with_sink};
use super::values::{MAX_FACT_DEPTH, fact, nests_deeper_than, value};
use super::{MAX_CYCLES, MockNode, Outcome, RESERVED_FACTS, builtins, functions, request, script};
use crate::run::NodeContext;
use crate::value::{Object, Value};

impl MockNode<'_> {
    /// One engine run in a fresh data context. On success the new state, facts and random stream are kept; on
    /// failure nothing changes and the message says why.
    pub(super) fn run_engine(
        &mut self,
        input: MockInput<'_>,
        at: &NodeContext<'_>,
    ) -> Result<Outcome, String> {
        let now_us = i64::try_from(at.now.as_micros()).unwrap_or(i64::MAX);
        // The template's module, shared by its instances in this run; nothing else holds it during this call.
        let mut script = self
            .script
            .slot()
            .ok_or_else(|| format!("{}: its JavaScript module is in use", self.name))?;
        if let Some(spec) = &self.template.script
            && script.is_none()
        {
            let module =
                ScriptModule::load(&spec.path).map_err(|e| format!("{}: {e}", self.name))?;
            *script = Some(module);
        }
        let mut ctx = DataContext::new();
        for (key, v) in &self.facts {
            ctx.insert(key.clone(), v.clone());
        }
        ctx.insert("state", FactValue::String(self.state.clone()));
        ctx.insert(
            "self",
            object([
                ("id", FactValue::String(self.name.clone())),
                (
                    "index",
                    FactValue::Integer(i64::try_from(self.index).unwrap_or(i64::MAX)),
                ),
                (
                    "template",
                    FactValue::String(self.template.declaration.name.clone()),
                ),
            ]),
        );
        ctx.insert(
            "arena",
            object([
                ("time", FactValue::Integer(now_us)),
                (
                    "seed",
                    FactValue::Integer(i64::from_ne_bytes(at.seed.to_ne_bytes())),
                ),
                ("scenario", FactValue::String(at.scenario.to_owned())),
                ("scene", FactValue::String(at.scene.to_owned())),
            ]),
        );
        ctx.insert(input.fact_name(), input.fact_value());
        let sink = Arc::new(Mutex::new(Sink {
            effects: Vec::new(),
            prng: self.prng.clone(),
            refusal: None,
        }));
        functions::register(
            &mut ctx,
            &sink,
            self.template.declaration.unhandled_status(),
        );
        request::register(&mut ctx, &sink);
        builtins::register(&mut ctx, &sink, now_us);
        if let Some(spec) = &self.template.script {
            let context = self.handler_context(&ctx, input.fact_name());
            script::register(&mut ctx, &spec.exports.functions, &sink, now_us, context);
        }
        let result = {
            // The module is lent to this thread's functions for this one call, and comes back after it.
            let _lease = lend(&mut script);
            RuleEngine::new()
                .with_max_cycles(MAX_CYCLES)
                .execute(&self.template.rules, &mut ctx)
        };
        drop(script);
        let after = ctx.all_facts();
        // The functions (and their handles on the sink) go with the context.
        drop(ctx);
        let (effects, prng, refusal) = with_sink(&sink, |s| {
            (
                std::mem::take(&mut s.effects),
                s.prng.clone(),
                s.refusal.take(),
            )
        });
        let name = &self.name;
        let report = result.map_err(|error| match (error, refusal) {
            (StreamError::MaxCycleExceeded(cycles), _) => format!(
                "{name}: rules did not finish within {cycles} cycles (end each rule with Complete())"
            ),
            (_, Some(refusal)) => format!("{name}: {refusal}"),
            (error, None) => format!("{name}: {error}"),
        })?;
        let mut facts = kept_facts(after);
        for effect in &effects {
            if let MockEffect::SetFact { name, value } = effect {
                facts.insert(name.clone(), fact(value));
            }
        }
        if let Some(key) = facts
            .iter()
            .find(|(_, v)| nests_deeper_than(v, MAX_FACT_DEPTH))
            .map(|(k, _)| k)
        {
            return Err(format!(
                "{name}: fact '{key}' is nested more than {MAX_FACT_DEPTH} levels deep"
            ));
        }
        if let Some(FactValue::String(state)) = facts.get("state") {
            self.state.clone_from(state);
        }
        self.facts = facts
            .into_iter()
            .filter(|(k, _)| !RESERVED_FACTS.contains(&k.as_str()))
            .collect();
        self.prng = prng;
        Ok(Outcome {
            fired: report.fired_rules,
            effects,
        })
    }
}

impl MockNode<'_> {
    /// What a handler is given (Swift's order of construction): the facts before the run, the state, and the
    /// `self`, `arena` and input facts as the rules see them.
    fn handler_context(&self, ctx: &DataContext, input: &str) -> Object {
        let facts: Object = self
            .facts
            .iter()
            .map(|(k, v)| (k.clone(), value(v)))
            .collect();
        let mut context = Object::from([
            ("facts".to_owned(), Value::Object(facts)),
            ("state".to_owned(), Value::String(self.state.clone())),
        ]);
        for key in ["self", "arena", input] {
            if let Some(fact) = ctx.get(key) {
                context.insert(key.to_owned(), value(fact));
            }
        }
        context
    }
}

/// Every fact after a run, keys sorted.
fn kept_facts(after: HashMap<String, FactValue>) -> BTreeMap<String, FactValue> {
    after.into_iter().collect()
}

fn object<const N: usize>(fields: [(&str, FactValue); N]) -> FactValue {
    FactValue::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}
