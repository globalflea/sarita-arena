// Copyright (c) 2026 the Sarita project authors

//! Write a Sarita Arena protocol adapter in Rust.
//!
//! An adapter is a separate program that speaks one protocol on one side and Arena's adapter protocol (gRPC, the
//! schema `proto/sarita/arena/adapter/v1/adapter.proto`) on the other. This crate owns everything the protocol
//! demands of the adapter, so an author writes only the protocol side:
//!
//! - listening where Arena expects it ([`Listen::from_env`] for a local adapter, TLS for a remote one), the token
//!   check, `Describe`, and a clean stop on SIGTERM ([`Server`]);
//! - the session's order (`Hello` → `Welcome`, `Configure` → `Ready`, … `Finish` → `Bye`), `seq` and `at_us` on
//!   every message, `Pong` for every `Ping` ([`session`]);
//! - fault windows: what a stall window covers is held and sent with `held_us`, in order ([`FaultWindows`]), so
//!   the capability `FAULTS` comes for free;
//! - exactly one answer per request ([`Responder`]) and replies matched to requests ([`Arena::request`]).
//!
//! The author implements [`Adapter`] (two required methods) and uses the [`Arena`] handle to send what comes from
//! outside into the run. A complete adapter is in `examples/counter-adapter.rs`.
//!
//! Logging: what the adapter prints on stdout and stderr is its log; Arena records each line of a local adapter in
//! the trace. Unix only (macOS and Linux).

#![deny(unsafe_code)]
#![warn(missing_docs)]

mod adapter;
mod arena;
mod capabilities;
mod delivery;
mod error;
mod faults;
#[cfg(feature = "json")]
mod json;
mod outbox;
pub mod proto;
mod server;
mod service;
mod session;
mod stopping;
mod value;

pub use adapter::{Adapter, Failure, Node, Ready, Waiting};
pub use arena::{Arena, Event, PendingReply, Reply, Request};
pub use capabilities::Capabilities;
pub use delivery::{Answer, Delivery, Responder};
pub use error::AdapterError;
pub use faults::FaultWindows;
pub use outbox::SessionStream;
pub use server::{Bound, Listen, Server};
pub use session::{About, PROTOCOL_MINOR, session};
pub use value::Value;
