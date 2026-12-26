// Copyright (c) 2026 the Sarita project authors

//! # Sarita Arena
//!
//! A test tool for distributed systems. This crate is the synchronous, deterministic core: no
//! async runtime, no locks, no wall clock.
//!
//! - [`value`]: dynamic values (JSON-shaped), paths into them, and the canonical JSON text used in traces.
//! - [`lang`]: the `.arena` language: lexer, syntax tree, parser, printer, import resolver and static analyzer.
//! - [`expr`]: evaluating expressions against a run's values.
//! - [`plan`]: compiling a scenario into an immutable run plan.
//! - [`mock`]: rule-driven mocks: templates, instances, and Arena's GRL functions.
//! - [`run`]: the virtual-time run loop, with its extension points (time source, fault hooks, node behaviours),
//!   and the scenario's faults.
//! - [`check`]: temporal formulas and invariants over a recorded trace.
//! - [`trace`]: frames and their JSON Lines form, and frame classes.
//! - [`filter`]: filter expressions over trace frames (serve mode's `where=`, the command line's `--where`).
//! - [`report`]: failures and the run report, with its JSON form.

#![deny(unsafe_code)]
#![warn(missing_docs)]

pub mod check;
pub mod contract;
pub mod explore;
pub mod expr;
pub mod filter;
pub mod lang;
pub mod mock;
pub mod plan;
pub mod report;
pub mod run;
pub mod trace;
pub mod value;

// Every type of a sibling crate that appears in this crate's public interface is re-exported, so that a program
// using the core needs no other dependency: `VirtualTime` here, the rest in the module that uses it
// (`run`: the oracle and its generator; `plan`: links; `explore`: the schedule explorer's types; `mock`: GRL facts
// and script exports; `contract`: the JSON Schema validator). `tests/test_reexports.rs` names each through this crate.
pub use sarita_sim::{SimError, VirtualTime};
