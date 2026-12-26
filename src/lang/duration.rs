// Copyright (c) 2026 the Sarita project authors

//! Durations as scripts and command lines write them: `250us`, `500ms`, `2.5s`, `1m`.

use std::fmt;

use sarita_sim::VirtualTime;

/// A scenario duration in whole microseconds, from 0 to [`Duration::MAX_MICROS`].
///
/// Scenario files, `Arena.Time` and traces count in microseconds; the simulation kernel's [`VirtualTime`] counts in
/// nanoseconds, so use [`Duration::to_virtual_time`] at that edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Duration {
    micros: u64,
}

impl Duration {
    /// The largest duration a script may write: 10^13 µs, about 115 days.
    pub const MAX_MICROS: u64 = 10_000_000_000_000;
    /// No time at all.
    pub const ZERO: Duration = Duration { micros: 0 };

    /// `micros` microseconds, or `None` above [`Duration::MAX_MICROS`].
    pub const fn from_micros(micros: u64) -> Option<Duration> {
        if micros <= Self::MAX_MICROS {
            Some(Duration { micros })
        } else {
            None
        }
    }

    /// Whole seconds; `None` above the bound.
    pub fn from_secs(secs: u64) -> Option<Duration> {
        secs.checked_mul(1_000_000).and_then(Self::from_micros)
    }

    /// A number of microseconds given as a real: rounded to the nearest whole microsecond (halves away from zero).
    /// `None` when it is not finite, negative, or above the bound.
    pub fn from_micros_f64(value: f64) -> Option<Duration> {
        let micros = value.round();
        // The range check comes first, so the cast below is exact.
        (micros.is_finite() && micros >= 0.0 && micros <= Self::MAX_MICROS as f64).then_some(
            Duration {
                micros: micros as u64,
            },
        )
    }

    /// Text with a unit (`250us`, `500ms`, `2.5s`, and `1m` when `minutes` is true), as the Swift `DurationText`
    /// reads it: the unit is a case-sensitive suffix and the rest must be a number. `None` for any other text and
    /// for a value that is not finite, negative or above the bound.
    pub fn parse_text(text: &str, minutes: bool) -> Option<Duration> {
        const UNITS: [(&str, f64); 4] = [
            ("ms", 1_000.0),
            ("us", 1.0),
            ("s", 1_000_000.0),
            ("m", 60_000_000.0),
        ];
        let (suffix, scale) = UNITS
            .into_iter()
            .find(|(suffix, _)| text.ends_with(suffix))?;
        if suffix == "m" && !minutes {
            return None;
        }
        let number: f64 = text.get(..text.len() - suffix.len())?.parse().ok()?;
        Self::from_micros_f64(number * scale)
    }

    /// The number of microseconds.
    pub const fn as_micros(self) -> u64 {
        self.micros
    }

    /// The duration as virtual time (nanoseconds). Cannot overflow: the bound is far inside `u64` nanoseconds.
    pub fn to_virtual_time(self) -> VirtualTime {
        VirtualTime::from_ticks(self.micros.saturating_mul(1_000))
    }
}

impl fmt::Display for Duration {
    /// The canonical spelling: `0ms`, whole seconds as `2s`, whole milliseconds as `15ms`, otherwise `250us`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let us = self.micros;
        if us == 0 {
            f.write_str("0ms")
        } else if us.is_multiple_of(1_000_000) {
            write!(f, "{}s", us / 1_000_000)
        } else if us.is_multiple_of(1_000) {
            write!(f, "{}ms", us / 1_000)
        } else {
            write!(f, "{us}us")
        }
    }
}
