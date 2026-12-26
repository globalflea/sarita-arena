// Copyright (c) 2026 the Sarita project authors

//! Fault windows (capability `FAULTS`): Arena decides every fault itself and sends the
//! adapter only *stall* windows on the traffic the adapter sends it. While a window is open, what reaches the adapter
//! for its node and direction is held for the window's delay and then sent with `held_us` set. The
//! [`Arena`](crate::Arena) handle and [`Responder`](crate::Responder) apply the windows to everything they send, so
//! an adapter built on this crate supports `FAULTS` without code of its own.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::proto::value::Kind;
use crate::proto::{Direction, Fault};

/// The stall windows of one session: (node, direction) → (until, delay).
///
/// ```
/// use sarita_arena_adapter::FaultWindows;
/// use sarita_arena_adapter::proto::{Direction, Fault};
/// use sarita_arena_adapter::Value;
///
/// let mut windows = FaultWindows::default();
/// let stall = Fault {
///     id: 1,
///     node: "Plc".into(),
///     direction: Direction::Inbound as i32,
///     kind: "stall".into(),
///     params: Some(Value::object([("delayUs", Value::Int(200_000))]).into()),
///     for_us: 3_000_000,
/// };
/// assert_eq!(windows.apply(&stall), "fault stall Plc DIRECTION_INBOUND delay 200000 us for 3000000 us");
/// assert_eq!(windows.delay("Plc", Direction::Inbound), Some(std::time::Duration::from_millis(200)));
/// assert_eq!(windows.delay("Plc", Direction::Outbound), None);
/// ```
#[derive(Debug, Default)]
pub struct FaultWindows(BTreeMap<(String, i32), (Instant, Duration)>);

impl FaultWindows {
    /// Takes `fault` in (`stall` opens a window from now for `for_us`; `heal` closes the node's windows) and returns
    /// a line for the adapter's log.
    pub fn apply(&mut self, fault: &Fault) -> String {
        match fault.kind.as_str() {
            "stall" => {
                let delay = match fault.params.as_ref().and_then(|p| p.kind.as_ref()) {
                    Some(Kind::Object(object)) => {
                        match object.fields.get("delayUs").and_then(|v| v.kind.as_ref()) {
                            Some(Kind::Integer(us)) => u64::try_from(*us).unwrap_or(0),
                            _ => 0,
                        }
                    }
                    _ => 0,
                };
                let now = Instant::now();
                let until = now
                    .checked_add(Duration::from_micros(fault.for_us))
                    .unwrap_or(now);
                self.0.insert(
                    (fault.node.clone(), fault.direction),
                    (until, Duration::from_micros(delay)),
                );
                format!(
                    "fault stall {} {} delay {delay} us for {} us",
                    fault.node,
                    Direction::try_from(fault.direction).map_or("?", |d| d.as_str_name()),
                    fault.for_us
                )
            }
            "heal" => {
                self.0.retain(|(node, _), _| *node != fault.node);
                format!("fault heal {}", fault.node)
            }
            other => format!("fault {other} for {} ignored", fault.node),
        }
    }

    /// How long to hold what `node` sends in `direction` now, if a window is open (`DIRECTION_BOTH` counts for
    /// either direction).
    pub fn delay(&self, node: &str, direction: Direction) -> Option<Duration> {
        let now = Instant::now();
        [direction, Direction::Both]
            .into_iter()
            .filter_map(|d| self.0.get(&(node.to_owned(), d as i32)))
            .filter(|(until, delay)| now < *until && !delay.is_zero())
            .map(|(_, delay)| *delay)
            .max()
    }
}
