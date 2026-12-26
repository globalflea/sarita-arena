// Copyright (c) 2026 the Sarita project authors

//! A listener's address: its `listen` (with `${NAME}` from the process environment, so a suite can pass ports in)
//! and its base URL (`https://` when it serves TLS).

use std::collections::BTreeMap;

use sarita_arena::lang::ast::Component;

use super::display;
use super::values::{Urls, host_port, interpolate};
use crate::LiveError;

/// A listener's `listen` (`${NAME}` replaced from the process environment).
pub(super) fn listen(
    component: &Component,
    process_env: &BTreeMap<String, String>,
) -> Result<(String, u16), LiveError> {
    let Some(text) = component.properties.get("listen") else {
        return Err(LiveError::Missing {
            property: "listen".into(),
            component: display(&component.name),
            location: component.location.clone(),
        });
    };
    let text = interpolate(text, &Urls::default(), process_env, &component.location)?;
    host_port(&text, "listen", &component.location, None, true)
}

/// `http://host:port`, or `https://…` for a listener with a `tls` block.
pub(super) fn listener_base(component: &Component, host: &str, port: u16) -> String {
    let scheme = if component.tls.is_some() {
        "https"
    } else {
        "http"
    };
    format!("{scheme}://{host}:{port}")
}
