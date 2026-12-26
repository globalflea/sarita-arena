// Copyright (c) 2026 the Sarita project authors

//! Language Server Protocol (LSP 3.17) implementation for Sarita Arena (`.arena` and `.grl` files).

#![deny(unsafe_code)]
#![warn(missing_docs)]

pub mod builtins;
pub mod cursor;
pub mod diagnostics;
mod documentation;
pub mod format;
pub mod navigation;
pub mod protocol;
pub mod server;
pub mod symbols;
pub mod transport;

pub use server::{DispatchOutcome, Server};
