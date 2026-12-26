// Copyright (c) 2026 the Sarita project authors

//! What a mock's rules ask for during one engine run, the mock's random stream, and the delay bound.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use sarita_sim::Xoshiro256StarStar;

use crate::VirtualTime;
use crate::value::Value;

/// One request of a mock's rules, applied after the engine finishes, in the order asked.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MockEffect {
    /// Answer the current request.
    Respond {
        status: i64,
        headers: BTreeMap<String, String>,
        body: Value,
        delay_ms: f64,
    },
    /// Leave the current request without an answer (`NoAnswer()`), or close its connection without one
    /// (`CloseConnection()`, `close` true).
    Withhold {
        close: bool,
    },
    /// Send a message to a node.
    Send {
        target: String,
        event_type: String,
        payload: Value,
        delay_ms: f64,
    },
    /// Make a request to a node; its answer comes back as a `response` input.
    Request(super::request::MockRequest),
    StartTimer {
        name: String,
        delay_ms: f64,
    },
    CancelTimer(String),
    Arrive(String),
    /// A frame of this type.
    Record {
        event_type: String,
        payload: Value,
    },
    Log(String),
    /// A handler's `set`: assigns a fact after the run (as a GRL assignment would).
    SetFact {
        name: String,
        value: Value,
    },
    /// A function was given an argument it cannot use: a failure; nothing else happens for this call.
    Invalid(String),
}

/// The effects and the random stream of one engine run.
#[derive(Debug)]
pub(crate) struct Sink {
    pub(crate) effects: Vec<MockEffect>,
    pub(crate) prng: Xoshiro256StarStar,
    /// The message of the first function that refused its arguments (the engine then stops the run).
    pub(crate) refusal: Option<String>,
}

/// The sink shared by the functions registered for one engine run.
///
/// Sarita Stream requires registered functions to be `Fn + Send + Sync + 'static`, so they cannot borrow the
/// mock for the duration of the call; a short-lived `Arc<Mutex<…>>` is the one shared value. It is created for one
/// `RuleEngine::execute` call, only the functions of that call hold it, and the mock takes the contents back after
/// the call, when the data context (and with it every clone) is gone. Nothing else in the crate locks.
pub(crate) type SharedSink = Arc<Mutex<Sink>>;

/// Runs `f` on the sink. A poisoned lock (a panic inside a function) still gives the data: the sink holds no
/// invariant a panic could break.
pub(crate) fn with_sink<R>(sink: &SharedSink, f: impl FnOnce(&mut Sink) -> R) -> R {
    let mut guard = sink.lock().unwrap_or_else(PoisonError::into_inner);
    f(&mut guard)
}

/// The longest delay a mock may ask for, in milliseconds: 10^10 (about 115 days of virtual time), the bound of
/// durations in scenario files. Far below what virtual time can hold, so `now + delay` cannot overflow.
pub const MAX_DELAY_MS: f64 = 10_000_000_000.0;

/// The bound as written in messages.
pub(crate) const MAX_DELAY_TEXT: &str = "10000000000 (about 115 days)";

/// Whether `ms` is a delay a mock may ask for: finite, not negative, at most [`MAX_DELAY_MS`].
pub fn is_valid_delay(ms: f64) -> bool {
    ms.is_finite() && (0.0..=MAX_DELAY_MS).contains(&ms)
}

/// A delay in milliseconds as virtual time, rounded to whole microseconds. Clamps anyway (not finite or not
/// positive → 0, longer → the bound), so no delay can overflow the clock.
pub fn millis(ms: f64) -> VirtualTime {
    let micros = (ms * 1000.0).round();
    if !micros.is_finite() || micros <= 0.0 {
        return VirtualTime::ZERO;
    }
    let micros = micros.min(MAX_DELAY_MS * 1000.0);
    // In (0, 10^13]: exact as u64, and ×1000 fits.
    VirtualTime::from_ticks((micros as u64).saturating_mul(1_000))
}

/// The generator of stream `stream` for seed `seed`: FNV-1a 64 over the seed's little-endian bytes, a zero byte
/// and the stream name, as Swift's `StreamSeed` (stable across processes; adding a stream shifts no other).
pub fn stream_generator(seed: u64, stream: &str) -> Xoshiro256StarStar {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let bytes = seed
        .to_le_bytes()
        .into_iter()
        .chain(std::iter::once(0))
        .chain(stream.bytes());
    for byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Xoshiro256StarStar::new(hash)
}
