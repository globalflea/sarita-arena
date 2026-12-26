// Copyright (c) 2026 the Sarita project authors

//! Arena's value functions in mock rules (guide 13.2 and 13.3): virtual time (`Now`, `Today`, `IsPast`,
//! `IsFuture`, which replace the rule engine's wall-clock versions), `ToJSON`, `Ms`, `Seconds`, `MatchPath`,
//! `PathParam`, and the seeded draws `Uniform`, `Normal` and `Exponential` from the mock's own stream.

use std::collections::BTreeMap;

use sarita_stream::model::{DataContext, FactValue};

use super::functions::{add, refuse};
use super::sink::{SharedSink, with_sink};
use super::values::{canonical_json, number, string};

/// Registers the value functions; `now_us` is the virtual time of the input, in microseconds since the start.
pub(crate) fn register(ctx: &mut DataContext, sink: &SharedSink, now_us: i64) {
    // Dates are whole milliseconds in the rule engine; virtual time 0 is 1970-01-01T00:00:00Z.
    let now_ms = now_us.div_euclid(1000);
    ctx.register_function("Now", move |_: &[FactValue]| Ok(FactValue::Date(now_ms)));
    ctx.register_function("Today", move |_: &[FactValue]| {
        Ok(FactValue::Date(
            now_us.div_euclid(86_400_000_000).saturating_mul(86_400_000),
        ))
    });
    let s = std::sync::Arc::clone(sink);
    ctx.register_function("IsPast", move |args: &[FactValue]| {
        compare(args.first(), now_ms, now_us)
            .map(|order| FactValue::Boolean(order.is_lt()))
            .ok_or_else(|| refuse(&s, "IsPast", "IsPast(date)"))
    });
    let s = std::sync::Arc::clone(sink);
    ctx.register_function("IsFuture", move |args: &[FactValue]| {
        compare(args.first(), now_ms, now_us)
            .map(|order| FactValue::Boolean(order.is_gt()))
            .ok_or_else(|| refuse(&s, "IsFuture", "IsFuture(date)"))
    });
    add(ctx, "ToJSON", sink, |_, args| {
        Ok(FactValue::String(canonical_json(
            args.first().unwrap_or(&FactValue::Null),
        )))
    });
    add(ctx, "Ms", sink, |sink, args| {
        number(args.first())
            .map(FactValue::Real)
            .ok_or_else(|| refuse(sink, "Ms", "Ms(n)"))
    });
    add(ctx, "Seconds", sink, |sink, args| {
        number(args.first())
            .map(|n| FactValue::Real(n * 1000.0))
            .ok_or_else(|| refuse(sink, "Seconds", "Seconds(n)"))
    });
    // No path (the input is not a request) is simply no match, so conditions can be written in any order.
    add(ctx, "MatchPath", sink, |sink, args| {
        let template = string(args.get(1))
            .ok_or_else(|| refuse(sink, "MatchPath", "MatchPath(path, template)"))?;
        let matched = string(args.first()).is_some_and(|p| match_path(&p, &template).is_some());
        Ok(FactValue::Boolean(matched))
    });
    add(ctx, "PathParam", sink, |sink, args| {
        let usage = "PathParam(path, template, name)";
        let [path, template, name] = args else {
            return Err(refuse(sink, "PathParam", usage));
        };
        let (Some(template), Some(name)) = (string(Some(template)), string(Some(name))) else {
            return Err(refuse(sink, "PathParam", usage));
        };
        let found = string(Some(path))
            .and_then(|p| match_path(&p, &template))
            .and_then(|mut params| params.remove(&name));
        Ok(found.map_or(FactValue::Null, FactValue::String))
    });
    register_draws(ctx, sink);
}

/// A date argument (a date, or a number of milliseconds since 1970) compared with virtual now. Dates compare at
/// millisecond resolution (so `IsPast(Now())` is false); numbers with the full microseconds of now.
fn compare(argument: Option<&FactValue>, now_ms: i64, now_us: i64) -> Option<std::cmp::Ordering> {
    match argument? {
        FactValue::Date(ms) => Some(ms.cmp(&now_ms)),
        other => number(Some(other))?.partial_cmp(&(now_us as f64 / 1000.0)),
    }
}

/// The parameters captured by `template` (`/devices/{id}/store`: `{name}` matches one non-empty segment), or
/// `None` if `path` does not match. A query string is ignored.
pub(crate) fn match_path(path: &str, template: &str) -> Option<BTreeMap<String, String>> {
    let path = path.split('?').next().unwrap_or(path);
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let pattern: Vec<&str> = template.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() != pattern.len() {
        return None;
    }
    let mut params = BTreeMap::new();
    for (part, pat) in parts.iter().zip(&pattern) {
        let name = pat
            .strip_prefix('{')
            .and_then(|p| p.strip_suffix('}'))
            .filter(|n| !n.is_empty());
        match name {
            Some(name) => {
                params.insert(name.to_owned(), (*part).to_owned());
            }
            None if part == pat => {}
            None => return None,
        }
    }
    Some(params)
}

/// `Uniform`, `Normal`, `Exponential`: draws from the mock's own stream. Negative draws of `Uniform` and `Normal`
/// are redrawn, at most 16 times, then 0 (they are usually durations).
fn register_draws(ctx: &mut DataContext, sink: &SharedSink) {
    add(ctx, "Uniform", sink, |sink, args| {
        let (Some(lo), Some(hi)) = (number(args.first()), number(args.get(1))) else {
            return Err(refuse(sink, "Uniform", "Uniform(min, max) with max ≥ min"));
        };
        let ordered = hi >= lo;
        if !ordered {
            return Err(refuse(sink, "Uniform", "Uniform(min, max) with max ≥ min"));
        }
        Ok(FactValue::Real(non_negative(|| {
            lo + (hi - lo) * unit(sink)
        })))
    });
    add(ctx, "Normal", sink, |sink, args| {
        let (Some(mean), Some(sd)) = (number(args.first()), number(args.get(1))) else {
            return Err(refuse(sink, "Normal", "Normal(mean, sd) with sd ≥ 0"));
        };
        let spread = sd >= 0.0;
        if !spread {
            return Err(refuse(sink, "Normal", "Normal(mean, sd) with sd ≥ 0"));
        }
        Ok(FactValue::Real(non_negative(|| {
            // Box–Muller; 1 - u keeps the logarithm finite.
            let u1 = 1.0 - unit(sink);
            let u2 = unit(sink);
            mean + sd * (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
        })))
    });
    add(ctx, "Exponential", sink, |sink, args| {
        let mean = number(args.first())
            .filter(|m| *m >= 0.0)
            .ok_or_else(|| refuse(sink, "Exponential", "Exponential(mean) with mean ≥ 0"))?;
        Ok(FactValue::Real(-mean * (1.0 - unit(sink)).ln()))
    });
}

/// Uniform in [0, 1) from the mock's stream.
fn unit(sink: &SharedSink) -> f64 {
    with_sink(sink, |s| s.prng.next_f64())
}

fn non_negative(mut draw: impl FnMut() -> f64) -> f64 {
    for _ in 0..16 {
        let value = draw();
        if value >= 0.0 {
            return value;
        }
    }
    0.0
}
