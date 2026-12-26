// Copyright (c) 2026 the Sarita project authors

//! Reading the values of environment members: `${…}` interpolation, addresses, `"METHOD /path"` checks and
//! durations (Swift `LiveEnvironment`'s helpers).

use std::collections::{BTreeMap, BTreeSet};

use sarita_arena::lang::{Duration, SourceLocation};

use crate::LiveError;

/// What `${…}` can name besides process environment variables.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Urls {
    /// Node or template → base URL (`Device` → `http://127.0.0.1:3911`, `Device1` → `…/Device1`, `Service` → its url).
    pub(crate) by_name: BTreeMap<String, String>,
    /// Mock components (templates and single mocks) whose numbered instances `${Name3.url}` may name.
    pub(crate) mocks: BTreeSet<String>,
    /// The names (mocks, templates, instances) whose URL is an HTTP listener of the run: interpolated into a `uut`'s
    /// `env`, such a URL carries the source prefix `/~from/<Uut>` when the environment has more than one `uut`.
    pub(crate) listeners: BTreeSet<String>,
}

/// The names `${Node.url}` can take in a run, kept with its [`LivePlan`](super::LivePlan) for what is interpolated
/// while the run goes on (a scenario's `shell` and `http` actions).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UrlNames(pub(crate) Urls);

/// The path prefix that names the sender of a request to a listener (guide 18): `/~from/<Name>`. `~` cannot begin a
/// node name, so it never meets a template's instance segment.
pub(crate) const SOURCE_PREFIX: &str = "/~from/";

impl Urls {
    /// Whether `name`'s URL is an HTTP listener of the run (a template's numbered instance counts as its template).
    fn is_listener(&self, name: &str) -> bool {
        self.listeners.contains(name)
            || self.listeners.iter().any(|t| {
                name.strip_prefix(t.as_str())
                    .is_some_and(|i| !i.is_empty() && i.chars().all(|c| c.is_ascii_digit()))
            })
    }

    fn url(&self, name: &str) -> Option<String> {
        if let Some(url) = self.by_name.get(name) {
            return Some(url.clone());
        }
        // `Device3` when only the template `Device` is bound: its listener plus the instance prefix. The longest
        // matching template wins (Swift took whichever its dictionary listed first).
        self.mocks
            .iter()
            .filter(|template| {
                name.strip_prefix(template.as_str()).is_some_and(|index| {
                    !index.is_empty() && index.chars().all(|c| c.is_ascii_digit())
                })
            })
            .max_by_key(|template| template.len())
            .and_then(|template| self.by_name.get(template))
            .map(|base| format!("{base}/{name}"))
    }
}

/// `${NAME}` from the process environment, `${Node.url}` from `urls`.
pub(crate) fn interpolate(
    text: &str,
    urls: &Urls,
    env: &BTreeMap<String, String>,
    location: &SourceLocation,
) -> Result<String, LiveError> {
    interpolate_from(text, urls, env, location, None)
}

/// [`interpolate`] with the names of a run ([`UrlNames`]).
pub(crate) fn interpolate_names(
    text: &str,
    names: &UrlNames,
    env: &BTreeMap<String, String>,
    location: &SourceLocation,
) -> Result<String, LiveError> {
    interpolate_from(text, &names.0, env, location, None)
}

/// `url` with the source prefix of `source` after its authority (`http://h:1/Dev3` → `http://h:1/~from/A/Dev3`).
pub(crate) fn with_source(url: &str, source: &str) -> String {
    let after_scheme = url.find("://").map_or(0, |i| i.saturating_add(3));
    let rest = url.get(after_scheme..).unwrap_or_default();
    let split = rest
        .find('/')
        .map_or(url.len(), |i| after_scheme.saturating_add(i));
    let (authority, path) = (
        url.get(..split).unwrap_or(url),
        url.get(split..).unwrap_or_default(),
    );
    format!("{authority}{SOURCE_PREFIX}{source}{path}")
}

/// [`interpolate`]; with `source`, a listener's URL carries the source prefix naming it ([`with_source`]).
pub(crate) fn interpolate_from(
    text: &str,
    urls: &Urls,
    env: &BTreeMap<String, String>,
    location: &SourceLocation,
    source: Option<&str>,
) -> Result<String, LiveError> {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find("${") {
        out.push_str(rest.get(..open).unwrap_or_default());
        let after = rest.get(open.saturating_add(2)..).unwrap_or_default();
        let Some(close) = after.find('}') else {
            return Err(LiveError::Unresolved(after.to_owned(), location.clone()));
        };
        let key = after.get(..close).unwrap_or_default();
        let url = key.strip_suffix(".url").and_then(|name| {
            let url = urls.url(name)?;
            Some(match source {
                Some(source) if urls.is_listener(name) => with_source(&url, source),
                _ => url,
            })
        });
        match (url, env.get(key)) {
            (Some(url), _) => out.push_str(&url),
            (None, Some(value)) => out.push_str(value),
            (None, None) => return Err(LiveError::Unresolved(key.to_owned(), location.clone())),
        }
        rest = after.get(close.saturating_add(1)..).unwrap_or_default();
    }
    out.push_str(rest);
    Ok(out)
}

/// `host:port`, or `mqtt://host[:port]` with `default_port`. Port 0 is accepted only where `allow_zero` (a
/// listener: the system picks a free port; Swift refused it).
pub(crate) fn host_port(
    text: &str,
    property: &str,
    location: &SourceLocation,
    default_port: Option<u16>,
    allow_zero: bool,
) -> Result<(String, u16), LiveError> {
    let invalid = || LiveError::InvalidValue {
        property: property.to_owned(),
        value: text.to_owned(),
        location: location.clone(),
    };
    let address = text.strip_prefix("mqtt://").unwrap_or(text);
    // As Swift's `split`: empty pieces are left out.
    let parts: Vec<&str> = address.split(':').filter(|p| !p.is_empty()).collect();
    let (host, port) = match parts.as_slice() {
        [host, port] => (*host, port.parse::<u16>().ok()),
        [host] => (*host, default_port),
        _ => return Err(invalid()),
    };
    match port {
        Some(port) if port > 0 || allow_zero => Ok((host.to_owned(), port)),
        _ => Err(invalid()),
    }
}

/// `"GET /health"` → (`GET`, `/health`).
pub(crate) fn endpoint(
    text: &str,
    property: &str,
    location: &SourceLocation,
) -> Result<(String, String), LiveError> {
    match text.split_once(' ') {
        Some((method, path)) if !method.is_empty() && path.starts_with('/') => {
            Ok((method.to_uppercase(), path.to_owned()))
        }
        _ => Err(LiveError::InvalidValue {
            property: property.to_owned(),
            value: text.to_owned(),
            location: location.clone(),
        }),
    }
}

/// `30s`, `500ms` or the parser's `30000000us`, as a std duration.
pub(crate) fn duration(
    text: &str,
    property: &str,
    location: &SourceLocation,
) -> Result<std::time::Duration, LiveError> {
    Duration::parse_text(text, false)
        .map(|d| std::time::Duration::from_micros(d.as_micros()))
        .ok_or_else(|| LiveError::InvalidValue {
            property: property.to_owned(),
            value: text.to_owned(),
            location: location.clone(),
        })
}

/// A duration as Swift prints a `Duration` (`30.0 seconds`), for messages that quote it.
pub(crate) fn swift_seconds(duration: std::time::Duration) -> String {
    let seconds = duration.as_secs_f64();
    let text = sarita_arena::value::real_text(seconds);
    format!("{text} seconds")
}
