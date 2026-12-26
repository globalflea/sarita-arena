// Copyright (c) 2026 the Sarita project authors

//! `shell` and `http` actions as `.arena` text (one line each).

use super::expr::{print_expression, quoted};
use crate::lang::ast::{HttpAction, ShellAction};

/// `shell "command" timeout D as name;`
pub(super) fn print_shell(shell: &ShellAction) -> String {
    format!(
        "shell {} timeout {} as {};",
        quoted(&shell.command),
        shell.timeout,
        shell.name
    )
}

/// `http METHOD "url" [headers { … }] [payload expr] timeout D as name;`
pub(super) fn print_http(http: &HttpAction) -> String {
    let mut out = format!("http {} {}", http.method, quoted(&http.url));
    if let Some(headers) = &http.headers {
        let fields: Vec<String> = headers
            .iter()
            .map(|(key, value)| format!("{}: {}", quoted(key), quoted(value)))
            .collect();
        out.push_str(&format!(" headers {{ {} }}", fields.join(", ")));
    }
    if let Some(payload) = &http.payload {
        out.push_str(&format!(" payload {}", print_expression(payload)));
    }
    out.push_str(&format!(" timeout {} as {};", http.timeout, http.name));
    out
}
