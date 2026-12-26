// Copyright (c) 2026 the Sarita project authors

//! JavaScript for Sarita Arena, in an embedded QuickJS (quickjs-ng through `rquickjs`):
//!
//! - [`ScriptModule`]: a mock's ES module (`defineMock`, `defineMachine`; `.ts`/`.mts` bundled with esbuild first),
//!   its functions and handlers called with JSON text in and out, `Date` in virtual time (UTC) and `Math.random`
//!   from the caller's stream (guide chapter 14);
//! - [`SchemaValidator`]: JSON Schema validation with the Ajv bundle the Swift tool ships (guide chapter 15).
//!
//! Every engine is owned by one value and called synchronously on the caller's thread; nothing here is `Send`.
//! Each call runs under a memory limit, a JavaScript stack limit and an instruction budget, so a script or a
//! schema can fail a call but never crash or hang the caller. This crate does not depend on the Arena core.

#![deny(unsafe_code)]
#![warn(missing_docs)]

mod bundle;
mod engine;
mod error;
mod loader;
mod module;
mod sdk;
mod text;
mod validator;

pub use bundle::{esbuild_near, module_source};
pub use engine::live_engines;
pub use error::{ScriptError, ValidatorError};
pub use module::{ExportKind, Limits, ScriptExports, ScriptModule};
pub use text::js_string_literal;
pub use validator::{Dialect, SchemaValidator, SchemaViolation};
