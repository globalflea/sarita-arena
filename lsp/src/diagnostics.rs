// Copyright (c) 2026 the Sarita project authors

//! Real-time diagnostics for `.arena` (scenarios, fragments, environments, suites) and `.grl` mock files.

use std::path::Path;

use sarita_arena::lang::{
    AnalysisError, ArenaFile, ImportResolver, LoadError, Scenario, SourceLocation, Warning,
    analyze, parse_file,
};
use sarita_stream::error::StreamError;
use sarita_stream::parser::parse_rules;

use crate::protocol::{
    DiagnosticRelatedInformation, LspDiagnostic, LspLocation, LspRange, path_to_uri,
    token_range_at, uri_to_path,
};

const SOURCE: &str = "sarita-arena";
const SEVERITY_ERROR: u8 = 1;
const SEVERITY_WARNING: u8 = 2;

/// Computes LSP diagnostics for an open document identified by `uri` with current buffer `text`.
pub fn check_document(uri: &str, text: &str) -> Vec<LspDiagnostic> {
    let path = uri_to_path(uri);
    let is_grl = path
        .as_deref()
        .and_then(Path::extension)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("grl"))
        || uri.ends_with(".grl");

    if is_grl {
        return check_grl(text);
    }
    check_arena(uri, path.as_deref(), text)
}

fn check_grl(text: &str) -> Vec<LspDiagnostic> {
    match parse_rules(text) {
        Ok(_) => Vec::new(),
        Err(StreamError::LexerError {
            line,
            column,
            message,
        })
        | Err(StreamError::ParseError {
            line,
            column,
            message,
        }) => vec![LspDiagnostic {
            range: token_range_at(text, line, column),
            severity: SEVERITY_ERROR,
            source: SOURCE.to_owned(),
            message,
            related_information: Vec::new(),
        }],
        Err(other) => vec![LspDiagnostic {
            range: token_range_at(text, 1, 1),
            severity: SEVERITY_ERROR,
            source: SOURCE.to_owned(),
            message: other.to_string(),
            related_information: Vec::new(),
        }],
    }
}

fn check_arena(uri: &str, file_path: Option<&Path>, text: &str) -> Vec<LspDiagnostic> {
    let file_label = file_path.map_or_else(|| uri.to_owned(), |p| p.display().to_string());
    let parsed = match parse_file(text, &file_label) {
        Ok(parsed) => parsed,
        Err(syntax) => {
            return vec![LspDiagnostic {
                range: token_range_at(text, syntax.location.line, syntax.location.column),
                severity: SEVERITY_ERROR,
                source: SOURCE.to_owned(),
                message: syntax.kind.to_string(),
                related_information: Vec::new(),
            }];
        }
    };

    match parsed {
        ArenaFile::Scenario(local_scenario) => {
            check_scenario(file_path, &file_label, text, local_scenario)
        }
        ArenaFile::Environment(_) => Vec::new(),
        ArenaFile::Suite(suite) => check_suite_paths(file_path, text, &suite.environment),
    }
}

fn check_scenario(
    file_path: Option<&Path>,
    file_label: &str,
    text: &str,
    local: Scenario,
) -> Vec<LspDiagnostic> {
    let mut diagnostics = Vec::new();
    let merged = if let Some(base_dir) = file_path.and_then(Path::parent) {
        match ImportResolver::default().resolve_source(text, file_label, base_dir) {
            Ok(merged) => merged,
            Err(load_error) => {
                diagnostics.push(load_error_diagnostic(text, file_label, &load_error));
                local
            }
        }
    } else {
        local
    };

    match analyze(&merged) {
        Ok(warnings) => {
            for warning in warnings {
                if let Some(diag) = warning_diagnostic(text, file_label, &warning) {
                    diagnostics.push(diag);
                }
            }
        }
        Err(errors) => {
            for error in errors.0 {
                if let Some(diag) = analysis_error_diagnostic(text, file_label, &error) {
                    diagnostics.push(diag);
                }
            }
        }
    }

    diagnostics
}

fn load_error_diagnostic(text: &str, file_label: &str, error: &LoadError) -> LspDiagnostic {
    let loc = match error {
        LoadError::NotFound { location, .. }
        | LoadError::Circular { location, .. }
        | LoadError::TooDeep { location, .. }
        | LoadError::Unreadable { location, .. } => location.as_ref(),
        LoadError::Syntax(syntax) => Some(&syntax.location),
    };
    let range = local_range_or_top(text, file_label, loc);
    LspDiagnostic {
        range,
        severity: SEVERITY_ERROR,
        source: SOURCE.to_owned(),
        message: error.to_string(),
        related_information: Vec::new(),
    }
}

fn analysis_error_diagnostic(
    text: &str,
    file_label: &str,
    error: &AnalysisError,
) -> Option<LspDiagnostic> {
    if let Some(loc) = &error.location
        && !loc.file.is_empty()
        && loc.file != file_label
    {
        return None;
    }
    let range = local_range_or_top(text, file_label, error.location.as_ref());
    let mut related_information = Vec::new();
    if let Some(prev) = &error.previous {
        let prev_loc = external_or_local_location(text, file_label, prev);
        related_information.push(DiagnosticRelatedInformation {
            location: prev_loc,
            message: "First declared here".to_owned(),
        });
    }
    Some(LspDiagnostic {
        range,
        severity: SEVERITY_ERROR,
        source: SOURCE.to_owned(),
        message: error.kind.to_string(),
        related_information,
    })
}

fn warning_diagnostic(text: &str, file_label: &str, warning: &Warning) -> Option<LspDiagnostic> {
    if let Some(loc) = &warning.location
        && !loc.file.is_empty()
        && loc.file != file_label
    {
        return None;
    }
    let range = local_range_or_top(text, file_label, warning.location.as_ref());
    let full = warning.to_string();
    let clean = full
        .strip_prefix(&format!(
            "{}: ",
            warning.location.clone().unwrap_or_default()
        ))
        .unwrap_or(&full)
        .strip_prefix("warning: ")
        .unwrap_or(&full)
        .to_owned();
    Some(LspDiagnostic {
        range,
        severity: SEVERITY_WARNING,
        source: SOURCE.to_owned(),
        message: clean,
        related_information: Vec::new(),
    })
}

fn check_suite_paths(
    file_path: Option<&Path>,
    text: &str,
    env_rel: &Option<String>,
) -> Vec<LspDiagnostic> {
    let (Some(base), Some(rel)) = (file_path.and_then(Path::parent), env_rel.as_deref()) else {
        return Vec::new();
    };
    let candidate = base.join(rel);
    if candidate.is_file() {
        return Vec::new();
    }
    let (line, col) = find_quoted_position(text, rel).unwrap_or((1, 1));
    vec![LspDiagnostic {
        range: token_range_at(text, line, col),
        severity: SEVERITY_WARNING,
        source: SOURCE.to_owned(),
        message: format!(
            "environment file \"{rel}\" does not exist at {}",
            candidate.display()
        ),
        related_information: Vec::new(),
    }]
}

fn local_range_or_top(text: &str, file_label: &str, loc: Option<&SourceLocation>) -> LspRange {
    match loc {
        Some(l) if l.file.is_empty() || l.file == file_label => {
            token_range_at(text, l.line, l.column)
        }
        _ => token_range_at(text, 1, 1),
    }
}

fn external_or_local_location(text: &str, file_label: &str, loc: &SourceLocation) -> LspLocation {
    if loc.file.is_empty() || loc.file == file_label {
        LspLocation {
            uri: if file_label.starts_with("file://") {
                file_label.to_owned()
            } else {
                path_to_uri(Path::new(file_label))
            },
            range: token_range_at(text, loc.line, loc.column),
        }
    } else {
        let other_text = std::fs::read_to_string(&loc.file).unwrap_or_default();
        LspLocation {
            uri: path_to_uri(Path::new(&loc.file)),
            range: token_range_at(&other_text, loc.line, loc.column),
        }
    }
}

fn find_quoted_position(text: &str, target: &str) -> Option<(usize, usize)> {
    let quoted = format!("\"{target}\"");
    for (idx, line) in text.split('\n').enumerate() {
        if let Some(byte_pos) = line.find(&quoted) {
            let col = line[..byte_pos].chars().count() + 1;
            return Some((idx + 1, col));
        }
    }
    None
}
