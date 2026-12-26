// Copyright (c) 2026 the Sarita project authors

//! The properties of a `uut`, `mock` or `proxy`: the neutral ones, which mean the same whatever protocol carries the
//! node, and the settings of the pack that its `protocol:` names. Anything else is refused at its place. A node behind
//! an adapter is not checked here: `adapter.rs` and the adapter itself decide.

use sarita_arena::lang::ast::Component;

use super::display;
use crate::LiveError;
use crate::packs::Capabilities;

/// The properties that belong to no protocol. `env` and `tls` are blocks. Which of them a kind of component uses is
/// not checked here.
pub const NEUTRAL_PROPERTIES: [&str; 15] = [
    "protocol",
    "url",
    "listen",
    "upstream",
    "source",
    "tls",
    "start",
    "cwd",
    "env",
    "logs",
    "exit",
    "stop",
    "startAgain",
    "readyTimeout",
    "contract",
];

/// The first property of `component`, as written, that is neither neutral nor a setting of the pack called `name`.
pub(super) fn check(
    component: &Component,
    name: &str,
    capabilities: &dyn Capabilities,
) -> Result<(), LiveError> {
    let settings = capabilities.settings(component.kind);
    let strange = component.properties.keys().filter(|key| {
        !NEUTRAL_PROPERTIES.contains(&key.as_str()) && !settings.contains(&key.as_str())
    });
    let Some(first) = strange.min_by_key(|key| {
        let at = component.place(key);
        (at.line, at.column)
    }) else {
        return Ok(());
    };
    let has = if settings.is_empty() {
        "it has none there".to_owned()
    } else {
        format!("it has: {}", settings.join(", "))
    };
    let kind = component.kind;
    let text = format!(
        "{kind} {}: `{first}` is not a setting of protocol '{}' on a {kind} ({has})",
        display(&component.name),
        name
    );
    Err(LiveError::Protocol(text, component.place(first).clone()))
}
