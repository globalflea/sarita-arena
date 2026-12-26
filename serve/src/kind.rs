// Copyright (c) 2026 the Sarita project authors

//! What kind of file an entry is, decided cheaply: by extension, and for some extensions by a look at the start of
//! the file. `.arena`: the first word, as the parser tells them apart (`environment`, `suite`; anything else is a
//! scenario or a fragment of one). `.grl`: a mock's rules. `.jsonl`: a trace when its first line is a frame (the
//! tool's own frame reader). `.json`: a report when it has a report's top-level keys, a contract when it has
//! `openapi`/`asyncapi`/`swagger`. `.yaml`/`.yml`: a contract on the same keys. JavaScript and TypeScript files cannot
//! be told from their names to be mocks: `other`.

use std::fs::{File, Metadata};
use std::io::Read;
use std::path::Path;

use serde_json::Value as Json;

/// How much of a file is read to tell its kind (the start of it), except `.json`, read whole up to
/// [`JSON_LIMIT`].
const PREFIX: u64 = 64 * 1024;
/// The largest `.json` file parsed to tell a report or contract from other JSON; larger ones are `other`.
const JSON_LIMIT: u64 = 2 * 1024 * 1024;
/// The top-level keys every report has (`--report json`).
const REPORT_KEYS: [&str; 4] = ["scenario", "status", "totalEvents", "failures"];
/// The top-level keys that make a JSON or YAML file a contract.
const CONTRACT_KEYS: [&str; 3] = ["openapi", "asyncapi", "swagger"];

/// The kind of an entry under the root.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// A folder.
    Folder,
    /// A scenario (or a fragment of one) in `.arena`.
    Scenario,
    /// An environment in `.arena`.
    Environment,
    /// A suite in `.arena`.
    Suite,
    /// A mock's rules (`.grl`).
    Mock,
    /// An OpenAPI/AsyncAPI contract (`.json`, `.yaml`, `.yml`).
    Contract,
    /// A trace (`.jsonl` of frames).
    Trace,
    /// A report (`--report json`).
    Report,
    /// Anything else.
    Other,
}

impl FileKind {
    /// The kind as the interface writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            FileKind::Folder => "folder",
            FileKind::Scenario => "scenario",
            FileKind::Environment => "environment",
            FileKind::Suite => "suite",
            FileKind::Mock => "mock",
            FileKind::Contract => "contract",
            FileKind::Trace => "trace",
            FileKind::Report => "report",
            FileKind::Other => "other",
        }
    }
}

/// The kind of the entry at `path` with `metadata` (symlinks already followed).
pub(crate) fn detect(path: &Path, metadata: &Metadata) -> FileKind {
    if metadata.is_dir() {
        return FileKind::Folder;
    }
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("arena") => prefix(path, PREFIX).map_or(FileKind::Scenario, |text| arena_kind(&text)),
        Some("grl") => FileKind::Mock,
        Some("jsonl") => match prefix(path, PREFIX) {
            Some(text) if is_trace_line(text.split('\n').next().unwrap_or_default()) => {
                FileKind::Trace
            }
            _ => FileKind::Other,
        },
        Some("json") if metadata.len() <= JSON_LIMIT => {
            prefix(path, JSON_LIMIT).map_or(FileKind::Other, |t| json_kind(&t))
        }
        Some("yaml" | "yml") => match prefix(path, PREFIX) {
            Some(text) if is_contract_yaml(&text) => FileKind::Contract,
            _ => FileKind::Other,
        },
        _ => FileKind::Other,
    }
}

/// At most `limit` bytes from the start of `path`, as text (an invalid sequence, such as a character cut at the
/// limit, is replaced).
fn prefix(path: &Path, limit: u64) -> Option<String> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(limit)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// `.arena` by its first word after spaces and comments (`#`, `//`, `/* */`, as the lexer skips them).
pub(crate) fn arena_kind(text: &str) -> FileKind {
    match first_word(text) {
        "environment" => FileKind::Environment,
        "suite" => FileKind::Suite,
        _ => FileKind::Scenario,
    }
}

fn first_word(mut text: &str) -> &str {
    loop {
        text = text.trim_start();
        if text.starts_with('#') || text.starts_with("//") {
            text = text.split_once('\n').map_or("", |(_, rest)| rest);
        } else if let Some(rest) = text.strip_prefix("/*") {
            text = rest.split_once("*/").map_or("", |(_, rest)| rest);
        } else {
            let end = text
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(text.len());
            return text.get(..end).unwrap_or_default();
        }
    }
}

/// Whether `line` is one frame as the tool reads them.
pub(crate) fn is_trace_line(line: &str) -> bool {
    !line.trim().is_empty() && sarita_arena::contract::read_frames(line).is_ok_and(|f| f.len() == 1)
}

/// `.json` text: a report, a contract or other.
pub(crate) fn json_kind(text: &str) -> FileKind {
    match serde_json::from_str::<Json>(text) {
        Ok(json) if is_report(&json) => FileKind::Report,
        Ok(Json::Object(object)) if CONTRACT_KEYS.iter().any(|k| object.contains_key(*k)) => {
            FileKind::Contract
        }
        _ => FileKind::Other,
    }
}

/// Whether `json` has a report's top-level keys.
pub(crate) fn is_report(json: &Json) -> bool {
    json.as_object()
        .is_some_and(|object| REPORT_KEYS.iter().all(|k| object.contains_key(*k)))
}

fn is_contract_yaml(text: &str) -> bool {
    text.lines().any(|line| {
        CONTRACT_KEYS
            .iter()
            .any(|k| line.strip_prefix(k).is_some_and(|r| r.starts_with(':')))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_files_are_told_apart_by_their_first_word() {
        assert_eq!(arena_kind(r#"scenario "S" { }"#), FileKind::Scenario);
        assert_eq!(
            arena_kind("# note\n// more\n/* block\n */ environment \"e\" { }"),
            FileKind::Environment
        );
        assert_eq!(arena_kind("\n  suite \"S\" { }"), FileKind::Suite);
        assert_eq!(arena_kind("suites_are_not_this"), FileKind::Scenario);
        assert_eq!(arena_kind("import \"x.arena\""), FileKind::Scenario);
        assert_eq!(arena_kind("/* never closed"), FileKind::Scenario);
        assert_eq!(arena_kind(""), FileKind::Scenario);
    }

    #[test]
    fn trace_lines_reports_and_contracts() {
        let frame = r#"{"checksum":1,"eventType":"PING","id":"x","payload":"{}","sequenceID":1,"sourceNode":"Device1","timestamp":{"microseconds":5}}"#;
        assert!(is_trace_line(frame));
        assert!(!is_trace_line(r#"{"id":"x"}"#));
        assert!(!is_trace_line(""));
        let report = r#"{"scenario":"S","status":"PASSED","totalEvents":3,"failures":[]}"#;
        assert_eq!(json_kind(report), FileKind::Report);
        assert_eq!(json_kind(r#"{"scenario":"S"}"#), FileKind::Other);
        assert_eq!(json_kind(r#"{"openapi":"3.1.0"}"#), FileKind::Contract);
        assert_eq!(json_kind("[1, 2"), FileKind::Other);
        assert!(is_contract_yaml("# c\nopenapi: 3.1.0\n"));
        assert!(!is_contract_yaml("openapix: 1\n  openapi: 2\n"));
    }

    #[test]
    fn files_on_disk_by_extension_and_content() {
        let dir = std::env::temp_dir().join(format!("arena-serve-kind-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cases = [
            ("e.ARENA", "environment \"e\" { }", FileKind::Environment),
            ("r.grl", "rule", FileKind::Mock),
            ("m.mjs", "export default {}", FileKind::Other),
            ("t.jsonl", "not a frame\n", FileKind::Other),
            ("c.yaml", "openapi: 3.0.0\n", FileKind::Contract),
            ("n.json", "{}", FileKind::Other),
            ("x.txt", "text", FileKind::Other),
        ];
        for (name, text, kind) in cases {
            let path = dir.join(name);
            std::fs::write(&path, text).unwrap();
            assert_eq!(
                detect(&path, &std::fs::metadata(&path).unwrap()),
                kind,
                "{name}"
            );
        }
        assert_eq!(
            detect(&dir, &std::fs::metadata(&dir).unwrap()),
            FileKind::Folder
        );
    }
}
