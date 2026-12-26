// Copyright (c) 2026 the Sarita project authors

//! Arena's effect functions in mock rules (guide 13.1): `Respond`, `RespondWith`, `Headers`, `Send`, `StartTimer`,
//! `CancelTimer`, `Arrive`, `Record`, `Log`, `LogFormat`. Each call appends an effect to the run's sink; nothing is
//! applied until the engine has finished. Delays are milliseconds.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use sarita_stream::StreamError;
use sarita_stream::model::{DataContext, FactValue};

use super::sink::{MAX_DELAY_TEXT, MockEffect, SharedSink, is_valid_delay, with_sink};
use super::values::{number, string, text, value};
use crate::value::{Object, Value, exact_integer};

/// What a registered function returns.
pub(crate) type GrlResult = sarita_stream::Result<FactValue>;

/// A function of the sink and the arguments.
pub(crate) type SinkFunction = fn(&SharedSink, &[FactValue]) -> GrlResult;

/// Registers `function` as `name`, holding its own handle on the sink.
pub(crate) fn add(ctx: &mut DataContext, name: &str, sink: &SharedSink, function: SinkFunction) {
    let sink = Arc::clone(sink);
    ctx.register_function(name, move |args: &[FactValue]| function(&sink, args));
}

/// Registers the effect functions. `unhandled_status` answers a request whose `Respond` delay is invalid.
pub(crate) fn register(ctx: &mut DataContext, sink: &SharedSink, unhandled_status: i64) {
    let s = Arc::clone(sink);
    ctx.register_function("Respond", move |args: &[FactValue]| {
        respond(&s, args, BTreeMap::new(), 2, unhandled_status, "Respond")
    });
    let s = Arc::clone(sink);
    ctx.register_function("RespondWith", move |args: &[FactValue]| {
        let mut headers = BTreeMap::new();
        if let Some(FactValue::Object(given)) = args.get(2) {
            for (key, v) in given {
                headers.insert(key.clone(), string(Some(v)).unwrap_or_else(|| text(v)));
            }
        }
        respond(&s, args, headers, 3, unhandled_status, "RespondWith")
    });
    add(ctx, "Headers", sink, |_, args| {
        let mut object = HashMap::new();
        let (pairs, _) = args.as_chunks::<2>();
        for [key, v] in pairs {
            if let Some(key) = string(Some(key)) {
                object.insert(key, v.clone());
            }
        }
        Ok(FactValue::Object(object))
    });
    add(ctx, "NoAnswer", sink, |sink, _| {
        push(sink, MockEffect::Withhold { close: false });
        Ok(FactValue::Null)
    });
    add(ctx, "CloseConnection", sink, |sink, _| {
        push(sink, MockEffect::Withhold { close: true });
        Ok(FactValue::Null)
    });
    add(ctx, "Send", sink, send);
    add(ctx, "StartTimer", sink, start_timer);
    add(ctx, "CancelTimer", sink, |sink, args| {
        let name =
            string(args.first()).ok_or_else(|| refuse(sink, "CancelTimer", "CancelTimer(name)"))?;
        push(sink, MockEffect::CancelTimer(name));
        Ok(FactValue::Null)
    });
    add(ctx, "Arrive", sink, |sink, args| {
        let barrier =
            string(args.first()).ok_or_else(|| refuse(sink, "Arrive", "Arrive(barrier)"))?;
        push(sink, MockEffect::Arrive(barrier));
        Ok(FactValue::Null)
    });
    add(ctx, "Record", sink, |sink, args| {
        let event_type =
            string(args.first()).ok_or_else(|| refuse(sink, "Record", "Record(type, payload?)"))?;
        let payload = args.get(1).map_or(Value::Null, value);
        push(
            sink,
            MockEffect::Record {
                event_type,
                payload,
            },
        );
        Ok(FactValue::Null)
    });
    add(ctx, "Log", sink, |sink, args| {
        let line = args.iter().map(text).collect::<Vec<_>>().join(" ");
        push(sink, MockEffect::Log(line.clone()));
        Ok(FactValue::String(line))
    });
    add(ctx, "LogFormat", sink, |sink, args| {
        let line = format(args);
        push(sink, MockEffect::Log(line.clone()));
        Ok(FactValue::String(line))
    });
}

fn push(sink: &SharedSink, effect: MockEffect) {
    with_sink(sink, |s| s.effects.push(effect));
}

/// The error of a function given arguments it cannot use; the first one is kept for the mock's error message.
pub(crate) fn refuse(sink: &SharedSink, function: &str, usage: &str) -> StreamError {
    let message = format!("Invalid arguments for function '{function}': usage: {usage}");
    with_sink(sink, |s| {
        if s.refusal.is_none() {
            s.refusal = Some(message.clone());
        }
    });
    StreamError::EvaluationError(message)
}

fn respond(
    sink: &SharedSink,
    args: &[FactValue],
    headers: BTreeMap<String, String>,
    delay_index: usize,
    unhandled_status: i64,
    name: &str,
) -> GrlResult {
    let status = number(args.first())
        .and_then(exact_integer)
        .filter(|s| (100..=599).contains(s))
        .ok_or_else(|| refuse(sink, name, &format!("{name}(status 100–599, body?, …)")))?;
    let body = args.get(1).map_or(Value::Null, value);
    let Some(delay_ms) = delay_argument(sink, args, delay_index, name) else {
        // Never leave the requester waiting: a request whose delay is invalid is still answered.
        let body = Object::from([("error".to_owned(), Value::from("invalid delay"))]);
        push(
            sink,
            MockEffect::Respond {
                status: unhandled_status,
                headers: BTreeMap::new(),
                body: Value::Object(body),
                delay_ms: 0.0,
            },
        );
        return Ok(FactValue::Null);
    };
    push(
        sink,
        MockEffect::Respond {
            status,
            headers,
            body,
            delay_ms,
        },
    );
    Ok(FactValue::Null)
}

fn send(sink: &SharedSink, args: &[FactValue]) -> GrlResult {
    let usage = "Send(target, type, payload?, delayMs?)";
    let (Some(target), Some(event_type)) = (string(args.first()), string(args.get(1))) else {
        return Err(refuse(sink, "Send", usage));
    };
    let payload = args.get(2).map_or(Value::Null, value);
    if let Some(delay_ms) = delay_argument(sink, args, 3, "Send") {
        push(
            sink,
            MockEffect::Send {
                target,
                event_type,
                payload,
                delay_ms,
            },
        );
    }
    Ok(FactValue::Null)
}

fn start_timer(sink: &SharedSink, args: &[FactValue]) -> GrlResult {
    let name = string(args.first())
        .filter(|_| args.len() > 1)
        .ok_or_else(|| refuse(sink, "StartTimer", "StartTimer(name, delayMs)"))?;
    if let Some(delay_ms) = delay_argument(sink, args, 1, "StartTimer") {
        push(sink, MockEffect::StartTimer { name, delay_ms });
    }
    Ok(FactValue::Null)
}

/// The delay argument at `index` (0 when absent). A negative, non-numeric or too long delay is recorded as an
/// invalid effect, and `None` returned.
pub(crate) fn delay_argument(
    sink: &SharedSink,
    args: &[FactValue],
    index: usize,
    function: &str,
) -> Option<f64> {
    let Some(given) = args.get(index) else {
        return Some(0.0);
    };
    match number(Some(given)) {
        Some(ms) if is_valid_delay(ms) => Some(ms),
        _ => {
            let message = format!(
                "{function}: delay must be a non-negative number of milliseconds, at most {MAX_DELAY_TEXT}, got {}",
                text(given)
            );
            push(sink, MockEffect::Invalid(message));
            None
        }
    }
}

/// `LogFormat("%s at %v", a, b)`: each `%s`, `%v` or `%d` takes the next argument.
fn format(args: &[FactValue]) -> String {
    let Some(pattern) = string(args.first()) else {
        return args.iter().map(text).collect::<Vec<_>>().join(" ");
    };
    let mut rest = args.iter().skip(1);
    let mut out = String::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let Some(spec) = chars.next() else {
            out.push(c);
            break;
        };
        match ("svd".contains(spec)).then(|| rest.next()).flatten() {
            Some(argument) => out.push_str(&text(argument)),
            None => {
                out.push(c);
                out.push(spec);
            }
        }
    }
    out
}
