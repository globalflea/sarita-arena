// Copyright (c) 2026 the Sarita project authors

//! Bodies and headers on the wire (Swift `LiveBody`): JSON when the text parses as a JSON object or array,
//! otherwise text; an empty body is `null`. W3C trace context for every request Arena sends.

use sarita_arena::value::{Value, decode_json};

/// The largest request or response body read, 10 MiB.
pub const BODY_LIMIT: usize = 10 * 1024 * 1024;

/// Headers that belong to one connection, not to the message: never copied between requests or responses.
#[cfg(feature = "http")]
pub const PER_CONNECTION: [&str; 10] = [
    "host",
    "content-length",
    "connection",
    "transfer-encoding",
    "keep-alive",
    "upgrade",
    "te",
    "trailer",
    "proxy-connection",
    "x-arena-source",
];

/// Whether `name` (any case) is a per-connection header.
#[cfg(feature = "http")]
pub fn is_per_connection(name: &str) -> bool {
    PER_CONNECTION
        .iter()
        .any(|header| header.eq_ignore_ascii_case(name))
}

/// The value of a body: `null` when empty, JSON when it starts (after white space) with `{` or `[` and parses,
/// otherwise the text (invalid UTF-8 replaced).
pub fn decode(bytes: &[u8]) -> Value {
    if bytes.is_empty() {
        return Value::Null;
    }
    let first = bytes
        .iter()
        .find(|b| !matches!(b, b' ' | b'\n' | b'\r' | b'\t'));
    if matches!(first, Some(b'{' | b'['))
        && let Ok(value) = decode_json(bytes)
    {
        return value;
    }
    Value::String(String::from_utf8_lossy(bytes).into_owned())
}

/// The text and content type of a body: nothing for `null`, plain text for a string, JSON otherwise.
pub fn encode(body: &Value) -> (String, Option<&'static str>) {
    match body {
        Value::Null => (String::new(), None),
        Value::String(text) => (text.clone(), Some("text/plain; charset=utf-8")),
        other => (other.canonical_json(), Some("application/json")),
    }
}

/// W3C trace context of one run: one trace per run (from the seed), one span per exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceContext {
    trace_id: String,
}

impl TraceContext {
    /// The trace of a run with `seed`.
    pub fn new(seed: u64) -> TraceContext {
        TraceContext {
            trace_id: format!("{seed:016x}{:016x}", seed ^ 0x9e37_79b9_7f4a_7c15),
        }
    }

    /// The `traceparent` header of exchange `exchange`.
    pub fn traceparent(&self, exchange: u64) -> String {
        format!("00-{}-{exchange:016x}-01", self.trace_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies_decode_as_json_only_when_they_look_like_json() {
        assert_eq!(decode(b""), Value::Null);
        assert_eq!(decode(b"  [1]").canonical_json(), "[1]");
        assert_eq!(decode(b"42"), Value::String("42".into()));
        assert_eq!(decode(b"{oops"), Value::String("{oops".into()));
        assert_eq!(decode(&[0xff, 0x41]), Value::String("\u{fffd}A".into()));
    }

    #[test]
    fn a_traceparent_has_the_run_trace_and_the_exchange_as_span() {
        let trace = TraceContext::new(42);
        assert_eq!(
            trace.traceparent(7),
            "00-000000000000002a9e3779b97f4a7c3f-0000000000000007-01"
        );
    }
}
