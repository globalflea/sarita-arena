// Copyright (c) 2026 the Sarita project authors

//! Go-to-definition, hover documentation, and autocompletion for `.arena` and `.grl` files.

use std::path::{Path, PathBuf};

use sarita_arena::lang::token::Keyword;
use sarita_arena::lang::{
    ArenaFile, ImportResolver, Scenario, SourceLocation, SourcePath, parse_file,
};

use crate::builtins::{BUILTIN_PATHS, CONTEXTUAL_WORDS, builtin_hover};
use crate::cursor::{dotted_word_at_offset, line_at, string_at_offset, word_at_offset};
use crate::documentation::{documented_hover, with_documentation};
use crate::protocol::{
    CompletionItem, LspLocation, LspPosition, path_to_uri, token_range_at, uri_to_path,
    utf16_col_to_byte_offset,
};

const COMP_KEYWORD: u8 = 14;
const COMP_VARIABLE: u8 = 6;
const COMP_FUNCTION: u8 = 3;
const COMP_CLASS: u8 = 7;
const COMP_EVENT: u8 = 23;

/// Resolves `textDocument/definition` at `pos` inside `uri` (`text`).
pub fn find_definition(uri: &str, text: &str, pos: LspPosition) -> Option<LspLocation> {
    let line = line_at(text, pos.line)?;
    let byte_col = utf16_col_to_byte_offset(line, pos.character);
    let file_path = uri_to_path(uri);
    let base_dir = file_path.as_deref().and_then(Path::parent);

    if let Some(quoted) = string_at_offset(line, byte_col) {
        if let Some(base) = base_dir
            && let Some(target_file) = resolve_relative_file(base, &quoted)
        {
            return Some(LspLocation {
                uri: path_to_uri(&target_file),
                range: token_range_at("", 1, 1),
            });
        }
        if let Some(scenario) = load_merged_scenario(uri, file_path.as_deref(), text)
            && let Some(loc) = scenario.source_map.get(&SourcePath::Barrier(quoted))
        {
            return Some(source_location_to_lsp(uri, text, loc));
        }
    }

    let word = word_at_offset(line, byte_col)?;
    let scenario = load_merged_scenario(uri, file_path.as_deref(), text)?;
    for candidate in [
        SourcePath::Node(word.clone()),
        SourcePath::Mock(word.clone()),
        SourcePath::Role(word.clone()),
        SourcePath::rule(None, &word),
    ] {
        if let Some(loc) = scenario.source_map.get(&candidate) {
            return Some(source_location_to_lsp(uri, text, loc));
        }
    }
    None
}

/// Computes hover markdown for the token at `pos` inside `uri` (`text`).
pub fn hover_markdown(uri: &str, text: &str, pos: LspPosition) -> Option<String> {
    let line = line_at(text, pos.line)?;
    let byte_col = utf16_col_to_byte_offset(line, pos.character);
    if let Some(doc) = documented_hover(uri, text, pos) {
        return Some(doc);
    }
    let dotted = dotted_word_at_offset(line, byte_col);
    if let Some(doc) = builtin_hover(dotted.as_deref().unwrap_or("")) {
        return Some(doc.to_owned());
    }
    let word = word_at_offset(line, byte_col)?;
    if let Some(doc) = builtin_hover(&word) {
        return Some(doc.to_owned());
    }
    let file_path = uri_to_path(uri);
    let scenario = load_merged_scenario(uri, file_path.as_deref(), text)?;
    if let Some(node) = scenario.topology.nodes.iter().find(|n| n.name == word) {
        return Some(with_documentation(
            format!("**node** `{}`: `\"{}\"`", node.name, node.role_type),
            node.documentation.as_deref(),
        ));
    }
    if let Some(mock) = scenario.topology.mocks.iter().find(|m| m.name == word) {
        return Some(with_documentation(
            format!("**mock** `{}` → `\"{}\"`", mock.name, mock.source),
            mock.documentation.as_deref(),
        ));
    }
    if let Some(role) = scenario.topology.roles.iter().find(|r| r.name == word) {
        return Some(with_documentation(
            format!("**role** `{}` ({} rule(s))", role.name, role.rules.len()),
            role.documentation.as_deref(),
        ));
    }
    if let Some(rule) = scenario.rules.iter().find(|r| r.name == word) {
        let title = if rule.description.is_empty() {
            format!("**rule** `{}` (agenda `\"{}\"`)", rule.name, rule.agenda)
        } else {
            format!("**rule** `{}` — {}", rule.name, rule.description)
        };
        return Some(with_documentation(title, rule.documentation.as_deref()));
    }
    None
}

/// Computes completion items at `pos` inside `uri` (`text`).
pub fn completions(uri: &str, text: &str, pos: LspPosition) -> Vec<CompletionItem> {
    let line = line_at(text, pos.line).unwrap_or("");
    let byte_col = utf16_col_to_byte_offset(line, pos.character);
    let prefix = &line[..byte_col];

    if prefix.ends_with("Event.") {
        return [
            "Type",
            "Source",
            "Destination",
            "Data",
            "Payload",
            "Delivery",
        ]
        .into_iter()
        .map(|f| {
            item(
                f,
                COMP_VARIABLE,
                "Event field",
                builtin_hover(&format!("Event.{f}")),
            )
        })
        .collect();
    }
    if prefix.ends_with("Arena.") {
        return vec![item(
            "Time",
            COMP_VARIABLE,
            "Virtual time (µs)",
            builtin_hover("Arena.Time"),
        )];
    }

    let mut items: Vec<CompletionItem> = Keyword::ALL
        .iter()
        .map(|kw| item(kw.as_str(), COMP_KEYWORD, "keyword", None))
        .chain(
            CONTEXTUAL_WORDS
                .iter()
                .map(|w| item(w, COMP_KEYWORD, "contextual keyword", None)),
        )
        .chain([item(
            "math.abs",
            COMP_FUNCTION,
            "math.abs(x)",
            builtin_hover("math.abs"),
        )])
        .chain(
            BUILTIN_PATHS
                .iter()
                .map(|b| item(b, COMP_VARIABLE, "built-in", builtin_hover(b))),
        )
        .collect();

    let file_path = uri_to_path(uri);
    if let Some(scenario) = load_merged_scenario(uri, file_path.as_deref(), text) {
        for node in &scenario.topology.nodes {
            items.push(item(
                &node.name,
                COMP_VARIABLE,
                &format!("node ({})", node.role_type),
                node.documentation.as_deref(),
            ));
        }
        for mock in &scenario.topology.mocks {
            items.push(item(
                &mock.name,
                COMP_CLASS,
                &format!("mock ({})", mock.source),
                mock.documentation.as_deref(),
            ));
        }
        for role in &scenario.topology.roles {
            items.push(item(
                &role.name,
                COMP_CLASS,
                "role",
                role.documentation.as_deref(),
            ));
        }
        for barrier in &scenario.barriers {
            items.push(item(
                &barrier.name,
                COMP_EVENT,
                "barrier",
                barrier.documentation.as_deref(),
            ));
        }
    }
    items
}

fn item(label: &str, kind: u8, detail: &str, doc: Option<&str>) -> CompletionItem {
    CompletionItem {
        label: label.to_owned(),
        kind,
        detail: Some(detail.to_owned()),
        documentation: doc.map(str::to_owned),
    }
}

pub(crate) fn load_merged_scenario(
    uri: &str,
    file_path: Option<&Path>,
    text: &str,
) -> Option<Scenario> {
    let label = file_path.map_or_else(|| uri.to_owned(), |p| p.display().to_string());
    if let Some(base) = file_path.and_then(Path::parent)
        && let Ok(merged) = ImportResolver::default().resolve_source(text, &label, base)
    {
        return Some(merged);
    }
    match parse_file(text, &label).ok()? {
        ArenaFile::Scenario(scenario) => Some(scenario),
        ArenaFile::Environment(_) | ArenaFile::Suite(_) => None,
    }
}

fn resolve_relative_file(base: &Path, raw: &str) -> Option<PathBuf> {
    let direct = base.join(raw.trim_start_matches('/'));
    if direct.is_file() {
        return Some(direct);
    }
    if direct.extension().is_none() {
        let arena = direct.with_extension("arena");
        if arena.is_file() {
            return Some(arena);
        }
    }
    None
}

pub(crate) fn source_location_to_lsp(
    current_uri: &str,
    current_text: &str,
    loc: &SourceLocation,
) -> LspLocation {
    let current_path = uri_to_path(current_uri);
    let is_same = loc.file.is_empty()
        || loc.file == current_uri
        || current_path
            .as_deref()
            .is_some_and(|p| p == Path::new(&loc.file));
    if is_same {
        LspLocation {
            uri: current_uri.to_owned(),
            range: token_range_at(current_text, loc.line, loc.column),
        }
    } else {
        let other = std::fs::read_to_string(&loc.file).unwrap_or_default();
        LspLocation {
            uri: path_to_uri(Path::new(&loc.file)),
            range: token_range_at(&other, loc.line, loc.column),
        }
    }
}
