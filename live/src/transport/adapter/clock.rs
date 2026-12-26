// Copyright (c) 2026 the Sarita project authors

//! The adapter's clock as Arena sees it. Every message an adapter sends carries `at_us`,
//! its own monotonic time; Arena sends `Ping`s and times the `Pong`s. A `Pong`'s `at_us` was read about half a
//! round trip after the `Ping` left, so each round trip pairs an instant of Arena's clock (the midpoint) with one of
//! the adapter's. The sample with the smallest round trip is the most exact pairing; it maps any later `at_us` to
//! Arena's clock, and from there to the run's time (frame field `sourceTime`). Its error is at most half that round
//! trip.
//!
//! Drift: only the last [`WINDOW`] samples are kept and the best of them is used, so with a `Ping` every
//! [`PING_EVERY`] the pairing is never older than about [`WINDOW`] × [`PING_EVERY`] (40 s); a clock that drifts by
//! 100 ppm moves at most 4 ms in that time. The rate itself is not estimated.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use sarita_arena::VirtualTime;
use sarita_arena::run::SourceTime;

use crate::clock::{RunEpoch, virtual_time};

/// `Ping`s at the start of a session, [`BURST_EVERY`] apart, for a first estimate before the scenario starts.
pub(crate) const BURST: u64 = 5;
/// The spacing of the first `Ping`s (short: an adapter may start its traffic at `Ready`, and the scenario starts
/// only after the burst).
pub(crate) const BURST_EVERY: Duration = Duration::from_millis(1);
/// How long the session start waits for the first `Pong`s.
pub(crate) const BURST_LIMIT: Duration = Duration::from_millis(500);
/// The spacing of later `Ping`s.
pub(crate) const PING_EVERY: Duration = Duration::from_secs(5);
/// How many recent samples are kept.
const WINDOW: usize = 8;
/// How many `Ping`s may wait for their `Pong` (older ones are forgotten).
const OUTSTANDING: usize = 16;

/// One round trip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sample {
    round_trip: Duration,
    /// Arena's instant halfway through the round trip …
    middle: Instant,
    /// … and the adapter's time then.
    at_us: u64,
}

/// What is known of one adapter's clock.
#[derive(Debug)]
pub(crate) struct AdapterClock {
    epoch: RunEpoch,
    next_id: u64,
    waiting: VecDeque<(u64, Instant)>,
    samples: VecDeque<Sample>,
    answered: u64,
}

/// The estimate so far, for the session start's report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Estimate {
    /// `Pong`s received.
    pub(crate) answered: u64,
    /// The smallest round trip among the samples kept.
    pub(crate) round_trip: Option<Duration>,
}

impl AdapterClock {
    /// No samples yet; run times count from `epoch`.
    pub(crate) fn new(epoch: RunEpoch) -> AdapterClock {
        AdapterClock {
            epoch,
            next_id: 0,
            waiting: VecDeque::new(),
            samples: VecDeque::new(),
            answered: 0,
        }
    }

    /// The id of a `Ping` sent at `now`.
    pub(crate) fn ping(&mut self, now: Instant) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        if self.waiting.len() >= OUTSTANDING {
            self.waiting.pop_front();
        }
        self.waiting.push_back((self.next_id, now));
        self.next_id
    }

    /// How many `Ping`s were sent.
    pub(crate) fn sent(&self) -> u64 {
        self.next_id
    }

    /// A `Pong` with `id` and the adapter's `at_us` arrived at `now`. Unknown ids are ignored.
    pub(crate) fn pong(&mut self, id: u64, at_us: u64, now: Instant) {
        let Some(index) = self.waiting.iter().position(|(sent, _)| *sent == id) else {
            return;
        };
        let Some((_, sent)) = self.waiting.remove(index) else {
            return;
        };
        let round_trip = now.saturating_duration_since(sent);
        if self.samples.len() >= WINDOW {
            self.samples.pop_front();
        }
        self.samples.push_back(Sample {
            round_trip,
            middle: sent.checked_add(round_trip / 2).unwrap_or(sent),
            at_us,
        });
        self.answered = self.answered.saturating_add(1);
    }

    /// The estimate so far.
    pub(crate) fn estimate(&self) -> Estimate {
        Estimate {
            answered: self.answered,
            round_trip: self.best().map(|s| s.round_trip),
        }
    }

    fn best(&self) -> Option<&Sample> {
        self.samples.iter().min_by_key(|s| s.round_trip)
    }

    /// The run's time of the adapter's `at_us` (0 before the run started); `None` without an estimate.
    pub(crate) fn run_time(&self, at_us: u64) -> Option<VirtualTime> {
        let best = self.best()?;
        let instant = if at_us >= best.at_us {
            best.middle
                .checked_add(Duration::from_micros(at_us.saturating_sub(best.at_us)))?
        } else {
            best.middle
                .checked_sub(Duration::from_micros(best.at_us.saturating_sub(at_us)))?
        };
        Some(match self.epoch.get() {
            Some(epoch) => virtual_time(instant.saturating_duration_since(*epoch)),
            None => VirtualTime::ZERO,
        })
    }

    /// The source time of a message sent at the adapter's `at_us` after holding it `held_us`.
    pub(crate) fn source_time(&self, at_us: u64, held_us: u64) -> Option<SourceTime> {
        let at = self.run_time(at_us.saturating_sub(held_us))?;
        let held = VirtualTime::from_ticks(held_us.saturating_mul(1_000));
        Some(SourceTime { at, held })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_with_the_smallest_round_trip_maps_adapter_time_to_run_time() {
        let epoch = RunEpoch::default();
        let start = Instant::now();
        let _ = epoch.set(start);
        let mut clock = AdapterClock::new(epoch);
        assert_eq!(clock.run_time(5), None);
        // Round trip 10 ms, adapter time 1_000_000 µs at its middle (start + 105 ms).
        let a = clock.ping(start + Duration::from_millis(100));
        clock.pong(a, 1_000_000, start + Duration::from_millis(110));
        // A slower round trip (40 ms) with a pairing 7 ms off is not used.
        let b = clock.ping(start + Duration::from_millis(200));
        clock.pong(b, 1_093_000, start + Duration::from_millis(240));
        clock.pong(99, 0, start);
        let estimate = clock.estimate();
        assert_eq!(estimate.answered, 2);
        assert_eq!(estimate.round_trip, Some(Duration::from_millis(10)));
        let ms = |n: u64| VirtualTime::from_ticks(n * 1_000_000);
        assert_eq!(clock.run_time(1_000_000), Some(ms(105)));
        assert_eq!(clock.run_time(1_500_000), Some(ms(605)));
        assert_eq!(clock.run_time(0), Some(VirtualTime::ZERO));
        let stamped = clock.source_time(1_500_000, 200_000).unwrap();
        assert_eq!((stamped.at, stamped.held), (ms(405), ms(200)));
    }

    #[test]
    fn before_the_run_starts_every_adapter_time_is_run_time_zero() {
        let mut clock = AdapterClock::new(RunEpoch::default());
        let now = Instant::now();
        let id = clock.ping(now);
        clock.pong(id, 7, now + Duration::from_millis(2));
        assert_eq!(clock.run_time(9_000_000), Some(VirtualTime::ZERO));
    }
}
