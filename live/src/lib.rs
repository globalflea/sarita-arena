// Copyright (c) 2026 the Sarita project authors

//! Live runs of Sarita Arena scenarios (stage 14): the same scenario against real systems, in real time, over
//! real HTTP and MQTT, and suites of scenarios with hooks and retries (guide chapters 18 and 19).
//!
//! This crate is the only place with async code, sockets, child processes and the wall clock. The run loop of
//! the core stays exactly as it is: synchronous, one owner, on the caller's thread. Live I/O runs on a Tokio
//! runtime owned by [`LiveRuntime`]. They meet at the core's extension points:
//!
//! - the [`WallClock`] is the run's `TimeSource`: `now` is the monotonic clock since the first reading;
//!   `advance_to` blocks until the target time or until something arrives; `drain_inbox` hands over what arrived
//!   (requests to mocks, answers of real nodes, output lines, errors), all through one channel, in arrival order;
//! - a real node is a `NodeBehaviour` whose deliveries go to the dispatcher (one task that owns the parked
//!   requests and the run's transports: HTTP and MQTT, each behind its Cargo feature), never waited on by the run
//!   loop;
//! - `chaos disconnect` reaches the mock transports through the fault hooks.
//!
//! Cargo features (all on by default): `http` (mock and proxy listeners, requests to real nodes, `ready` and
//! `reset` checks, `http` hooks), `mqtt` (MQTT mocks), `adapter` (protocol adapters: separate programs reached
//! over gRPC) and `wire` (protocols described by a `.awire` file, over TCP and
//! UDP). An environment or suite that needs a protocol the build lacks
//! is refused before anything starts ([`LiveError::NotInBuild`]).
//!
//! Supported on Unix (macOS and Linux): process groups and signals. A Windows port is in progress and not supported
//! yet: process control and interrupts compile for Windows (`win32`), adapter
//! connections do not.

#![deny(unsafe_code)]
#![warn(missing_docs)]

mod actions;
mod body;
mod bridge;
mod clock;
mod dispatch;
pub mod env;
mod error;
mod faults;
#[cfg(feature = "http")]
mod http_out;
pub mod interrupts;
mod keeper;
#[cfg(feature = "http")]
mod listener;
#[cfg(feature = "mqtt")]
mod mqtt;
#[cfg(any(feature = "http", feature = "mqtt"))]
pub mod net;
pub mod packs;
pub mod process;
mod run_end;
mod runner;
mod runtime;
mod session;
mod sockets;
pub mod suite;
#[cfg(feature = "http")]
mod tls;
mod transport;
mod uuts;
mod waiting;
#[cfg(windows)]
mod win32;

pub use body::{BODY_LIMIT, TraceContext, decode as decode_body, encode as encode_body};
pub use clock::WallClock;
pub use env::{EnvironmentFile, LivePlan, UutControl, UutSpec};
pub use error::LiveError;
pub use runner::{LiveSettings, process_environment, run_live};
pub use runtime::LiveRuntime;
pub use sockets::ReservedPorts;
#[cfg(feature = "adapter")]
pub use transport::{CheckOutcome, CheckReport, CheckSettings, CheckStep, check_adapter};
pub use uuts::LiveUuts;

/// Exchange numbers of requests that arrive from outside start above this, so they never meet the run's own.
pub const LIVE_EXCHANGE_BASE: u64 = 1 << 40;
