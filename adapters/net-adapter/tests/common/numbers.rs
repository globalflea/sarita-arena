// Copyright (c) 2026 the Sarita project authors

//! Numbers that may differ between a built-in run and one through the net adapter while meaning the same: exchange
//! numbers of requests from outside, and frame numbers in a report (`normalise.rs` says why).

use std::collections::BTreeMap;

use regex::Regex;
use serde_json::Value;

/// Exchange numbers of requests from outside (2^40 and up) as `#1`, `#2`, … in order of first appearance.
pub fn renumber_exchanges(text: &str, seen: &mut BTreeMap<u64, usize>) -> String {
    let number = Regex::new(r#""exchange":(\d+)"#).unwrap();
    number
        .replace_all(text, |c: &regex::Captures<'_>| {
            let n: u64 = c[1].parse().unwrap_or(0);
            if n < 1 << 40 {
                return c[0].to_owned();
            }
            let next = seen.len() + 1;
            format!("\"exchange\":\"#{}\"", seen.entry(n).or_insert(next))
        })
        .into_owned()
}

/// `frames: [13]` in a report as positions among the compared frames.
pub fn renumber(value: &mut Value, positions: &BTreeMap<u64, u64>) {
    match value {
        Value::Object(fields) => {
            for (key, field) in fields.iter_mut() {
                if let (true, Value::Array(items)) = (key == "frames", &mut *field) {
                    for item in items.iter_mut() {
                        if let Some(seq) = item.as_u64() {
                            *item = Value::from(positions.get(&seq).copied().unwrap_or(u64::MAX));
                        }
                    }
                } else {
                    renumber(field, positions);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|i| renumber(i, positions)),
        _ => {}
    }
}
