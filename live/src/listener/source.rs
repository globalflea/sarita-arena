// Copyright (c) 2026 the Sarita project authors

//! Telling instances apart (guide 18): a listener's URL given to one of several `uut`s carries `/~from/<Name>`;
//! the listener takes the prefix off and attributes the request to that name.

use std::sync::atomic::Ordering;

use sarita_arena::run::Inbound;

use super::Route;
use crate::bridge::Command;

/// The path prefix that names a request's sender.
const SOURCE_PREFIX: &str = "/~from/";

/// The path without a source prefix that names one of the listener's sources, and that name. A prefix naming
/// no source is left in the path and noted once.
pub(super) fn sender(route: &Route, path: &str) -> (String, Option<String>) {
    let Some(rest) = path.strip_prefix(SOURCE_PREFIX) else {
        return (path.to_owned(), None);
    };
    if route.sources.is_empty() {
        return (path.to_owned(), None);
    }
    let (name, after) = match rest.split_once('/') {
        Some((name, after)) => (name, format!("/{after}")),
        None => (rest, "/".to_owned()),
    };
    if route.sources.contains(name) || route.sources.contains("*") {
        return (after, Some(name.to_owned()));
    }
    if !route.told_unknown_source.swap(true, Ordering::Relaxed) {
        let line = format!(
            "a request's path begins {SOURCE_PREFIX}{name}, but {name} is not a uut of the environment: the path is \
             kept as it is and the request attributed as usual (said once)"
        );
        let note = Inbound::Note {
            source: route.subject.clone(),
            line,
        };
        let _ = route.commands.send(Command::Report(note));
    }
    (path.to_owned(), None)
}
