// Copyright (c) 2026 the Sarita project authors

//! The JavaScript every mock module runs with (guide 14.1, 14.4): the `@sarita-arena/sdk` module and the
//! bootstrap that makes `Date` virtual (UTC) and `Math.random` the caller's stream, and lets Rust call functions
//! and handlers by name. The texts are Swift's `ScriptSDK` (the SDK byte for byte, so stack lines match), with two
//! changes in the bootstrap: a date string without a zone is read as UTC by naming the zone instead of undoing the
//! host's offset (`date.js`), and `describe()` gives the machine as JSON text.

/// The name of the built-in module.
pub(crate) const SDK_NAME: &str = "@sarita-arena/sdk";

/// `import { defineMock, defineMachine, respond, send, … } from "@sarita-arena/sdk"`.
pub(crate) const SDK_MODULE: &str = include_str!("../js/sdk.mjs");

const DATE: &str = include_str!("../js/date.js");
const BOOTSTRAP: &str = include_str!("../js/bootstrap.js");

/// Global code run before the module: virtual time and randomness, and the call bridge `globalThis.__arena`.
pub(crate) fn bootstrap() -> String {
    BOOTSTRAP.replacen("// DATE", DATE, 1)
}
