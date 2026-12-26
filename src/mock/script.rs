// Copyright (c) 2026 the Sarita project authors

//! A mock's JavaScript module in its GRL rules (Swift `ScriptBridge`, guide 14.1): each exported function under its
//! own name, and `Handle("name", args…)`, which calls a handler with a context (`facts`, `state`, `self`, `arena`,
//! the input, `args`) and applies the effects it returns. Values cross as JSON; `Date` is virtual time and
//! `Math.random` the mock's own stream. Handlers cannot change `state`: transitions stay in the rules.

use std::sync::Arc;

use sarita_arena_js::{ScriptError, ScriptModule};
use sarita_stream::StreamError;
use sarita_stream::model::{DataContext, FactValue};

use super::RESERVED_FACTS;
use super::functions::refuse;
use super::lend::with_lent;
use super::sink::{MAX_DELAY_TEXT, MockEffect, SharedSink, is_valid_delay, with_sink};
use super::values::{fact, value};
use crate::value::{Object, Value, decode_json, real_text};

/// Registers the module's functions and `Handle` for one engine run at `now_us` (virtual microseconds).
pub(crate) fn register(
    ctx: &mut DataContext,
    functions: &[String],
    sink: &SharedSink,
    now_us: i64,
    handler_context: Object,
) {
    // Virtual milliseconds, as Swift: Double(now) / 1000.
    #[allow(clippy::cast_precision_loss)]
    let now_ms = now_us as f64 / 1000.0;
    for name in functions {
        let (sink, name) = (Arc::clone(sink), name.clone());
        ctx.register_function(name.clone(), move |args: &[FactValue]| {
            let json = Value::Array(args.iter().map(value).collect()).canonical_json();
            let result = call(&sink, |module, random| {
                module.call_function(&name, &json, now_ms, random)
            })?;
            Ok(fact(&result))
        });
    }
    let sink = Arc::clone(sink);
    ctx.register_function("Handle", move |args: &[FactValue]| {
        let Some(FactValue::String(name)) = args.first() else {
            return Err(refuse(
                &sink,
                "Handle",
                "Handle(\"handlerName\", arguments…)",
            ));
        };
        let mut context = handler_context.clone();
        let rest = args.get(1..).unwrap_or_default();
        context.insert(
            "args".into(),
            Value::Array(rest.iter().map(value).collect()),
        );
        let json = Value::Object(context).canonical_json();
        let result = call(&sink, |module, random| {
            module.call_handler(name, &json, now_ms, random)
        })?;
        for effect in effects(&result, name) {
            with_sink(&sink, |s| s.effects.push(effect));
        }
        Ok(FactValue::Boolean(true))
    });
}

/// Calls into the lent module with the mock's random stream; the result decoded from JSON. A failure is kept as
/// the run's error message (the first one), as the functions' refusals are.
fn call(
    sink: &SharedSink,
    f: impl FnOnce(&mut ScriptModule, Box<dyn FnMut() -> f64>) -> Result<String, ScriptError>,
) -> Result<Value, StreamError> {
    let draws = Arc::clone(sink);
    let random: Box<dyn FnMut() -> f64> =
        Box::new(move || with_sink(&draws, |s| s.prng.next_f64()));
    let outcome = with_lent(|module| f(module, random)).unwrap_or_else(|| {
        Err(ScriptError::Exception(
            "the mock's script is not loaded".into(),
        ))
    });
    let text = outcome.map_err(|error| fail(sink, error.to_string()))?;
    decode_json(text.as_bytes())
        .map_err(|error| fail(sink, format!("the script's result is not JSON: {error}")))
}

fn fail(sink: &SharedSink, message: String) -> StreamError {
    with_sink(sink, |s| {
        if s.refusal.is_none() {
            s.refusal = Some(message.clone());
        }
    });
    StreamError::EvaluationError(message)
}

/// A handler's result: an array of effect objects (or one, or `null`).
pub(crate) fn effects(result: &Value, handler: &str) -> Vec<MockEffect> {
    match result {
        Value::Null => Vec::new(),
        Value::Array(items) => items.iter().map(|item| effect(item, handler)).collect(),
        other => vec![effect(other, handler)],
    }
}

fn effect(item: &Value, handler: &str) -> MockEffect {
    let invalid = |why: &str| MockEffect::Invalid(format!("handler {handler}: {why}"));
    let text = |key: &str| item.get(key).and_then(Value::as_str).map(str::to_owned);
    let number = |key: &str| match item.get(key) {
        Some(Value::Integer(i)) => {
            #[allow(clippy::cast_precision_loss)]
            let n = *i as f64;
            Some(n)
        }
        Some(Value::Real(r)) => Some(*r),
        _ => None,
    };
    let kind = text("effect").unwrap_or_default();
    let too_long = |ms: f64| {
        invalid(&format!(
            "{kind} delay must be a non-negative number of milliseconds, at most {MAX_DELAY_TEXT}, got {}",
            real_text(ms)
        ))
    };
    // respond/send/request: a missing delay is 0 and a negative one counts as 0; one too long to schedule is invalid.
    let delay = number("delayMs").unwrap_or(0.0).max(0.0);
    if matches!(kind.as_str(), "respond" | "send" | "request") && !is_valid_delay(delay) {
        return too_long(delay);
    }
    let payload = |key: &str| item.get(key).cloned().unwrap_or(Value::Null);
    match kind.as_str() {
        "respond" => {
            let Some(status) = item
                .get("status")
                .and_then(Value::as_integer)
                .filter(|s| (100..=599).contains(s))
            else {
                return invalid("respond needs a status from 100 to 599");
            };
            let headers = match item.get("headers") {
                Some(Value::Object(fields)) => fields
                    .iter()
                    .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
                    .collect(),
                _ => Default::default(),
            };
            MockEffect::Respond {
                status,
                headers,
                body: payload("body"),
                delay_ms: delay,
            }
        }
        "send" => match (text("target"), text("type")) {
            (Some(target), Some(event_type)) => MockEffect::Send {
                target,
                event_type,
                payload: payload("payload"),
                delay_ms: delay,
            },
            _ => invalid("send needs a target and a type"),
        },
        "request" => super::request::from_handler(item, delay)
            .map_or_else(|why| invalid(&why), MockEffect::Request),
        "startTimer" => match (text("name"), number("delayMs")) {
            (Some(name), Some(ms)) if ms >= 0.0 => {
                if is_valid_delay(ms) {
                    MockEffect::StartTimer { name, delay_ms: ms }
                } else {
                    too_long(ms)
                }
            }
            _ => invalid("startTimer needs a name and a non-negative delay"),
        },
        "cancelTimer" => text("name").map_or_else(
            || invalid("cancelTimer needs a name"),
            MockEffect::CancelTimer,
        ),
        "record" => MockEffect::Record {
            event_type: text("type").unwrap_or_else(|| "RECORD".into()),
            payload: payload("payload"),
        },
        "log" => MockEffect::Log(text("text").unwrap_or_default()),
        "noAnswer" => MockEffect::Withhold { close: false },
        "closeConnection" => MockEffect::Withhold { close: true },
        "arrive" => {
            text("barrier").map_or_else(|| invalid("arrive needs a barrier"), MockEffect::Arrive)
        }
        "set" => match text("fact") {
            None => invalid("set needs a fact name"),
            Some(name) if RESERVED_FACTS.contains(&name.as_str()) => invalid(&format!(
                "cannot set '{name}' (handlers cannot change state; use a rule or transition)"
            )),
            Some(name) => MockEffect::SetFact {
                name,
                value: payload("value"),
            },
        },
        other => invalid(&format!("unknown effect '{other}'")),
    }
}
