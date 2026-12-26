// Copyright (c) 2026 the Sarita project authors

//! LSP 3.17 data structures, `file://` URI conversions, and UTF-16 source coordinates.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A 0-based line and UTF-16 code-unit character offset in a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LspPosition {
    /// 0-based line index.
    pub line: u32,
    /// 0-based UTF-16 code-unit offset within the line.
    pub character: u32,
}

/// A half-open `[start, end)` span in a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LspRange {
    /// Inclusive start position.
    pub start: LspPosition,
    /// Exclusive end position.
    pub end: LspPosition,
}

/// A target span in a document identified by URI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LspLocation {
    /// Document URI (`file:///...`).
    pub uri: String,
    /// Target span inside the document.
    pub range: LspRange,
}

/// Related diagnostic location (such as the earlier declaration of a duplicate name).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticRelatedInformation {
    /// Where the related item is located.
    pub location: LspLocation,
    /// Explanation of the relationship.
    pub message: String,
}

/// An LSP diagnostic reported via `textDocument/publishDiagnostics`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LspDiagnostic {
    /// Span highlighted in the editor.
    pub range: LspRange,
    /// `1` = Error, `2` = Warning, `3` = Information, `4` = Hint.
    pub severity: u8,
    /// Source tool identifier (`"sarita-arena"`).
    pub source: String,
    /// Human-readable diagnostic text.
    pub message: String,
    /// Optional related locations (e.g., first declaration).
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub related_information: Vec<DiagnosticRelatedInformation>,
}

/// A text replacement returned by `textDocument/formatting`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextEdit {
    /// Span to replace.
    pub range: LspRange,
    /// Replacement text.
    pub new_text: String,
}

/// Hierarchical symbol entry returned by `textDocument/documentSymbol`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentSymbol {
    /// Symbol display name.
    pub name: String,
    /// Optional detail text (role type, trigger, timeout, etc.).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// LSP `SymbolKind` numeric constant.
    pub kind: u8,
    /// Enclosing declaration span.
    pub range: LspRange,
    /// Identifier span inside `range`.
    pub selection_range: LspRange,
    /// Nested child symbols.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub children: Vec<DocumentSymbol>,
}

/// Completion candidate returned by `textDocument/completion`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionItem {
    /// Text inserted and shown in the completion list.
    pub label: String,
    /// LSP `CompletionItemKind` numeric constant.
    pub kind: u8,
    /// Short type or category label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Optional description string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub documentation: Option<String>,
}

/// Builds a JSON-RPC 2.0 success response.
pub fn ok_response(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

/// Builds a JSON-RPC 2.0 error response.
pub fn error_response(id: Value, code: i32, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into(),
        },
    })
}

/// Builds a JSON-RPC 2.0 notification message.
pub fn notification(method: &str, params: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": method,
        "params": params,
    })
}

/// Converts a 1-based `(line, char_column)` coordinate in `source` to an [`LspRange`] covering the token at that spot.
pub fn token_range_at(source: &str, line_1: usize, col_1: usize) -> LspRange {
    let line_idx = line_1.saturating_sub(1);
    let line_text = source
        .split('\n')
        .nth(line_idx)
        .unwrap_or("")
        .trim_end_matches('\r');
    let char_start = col_1.saturating_sub(1);

    let mut utf16_start: u32 = 0;
    let mut chars = line_text.chars();
    for _ in 0..char_start {
        if let Some(c) = chars.next() {
            utf16_start = utf16_start.saturating_add(u32::try_from(c.len_utf16()).unwrap_or(1));
        } else {
            break;
        }
    }

    let rest: String = chars.collect();
    let token_utf16_len = rest_token_utf16_len(&rest);
    let line_u32 = u32::try_from(line_idx).unwrap_or(u32::MAX);
    LspRange {
        start: LspPosition {
            line: line_u32,
            character: utf16_start,
        },
        end: LspPosition {
            line: line_u32,
            character: utf16_start.saturating_add(token_utf16_len),
        },
    }
}

/// Full-document [`LspRange`] from `(0, 0)` to the end of `source`.
pub fn full_document_range(source: &str) -> LspRange {
    let mut line_count: u32 = 0;
    let mut last_line = "";
    for segment in source.split('\n') {
        last_line = segment;
        line_count = line_count.saturating_add(1);
    }
    let end_line = line_count.saturating_sub(1);
    let end_char: u32 = last_line
        .chars()
        .map(|c| u32::try_from(c.len_utf16()).unwrap_or(1))
        .fold(0_u32, u32::saturating_add);
    LspRange {
        start: LspPosition {
            line: 0,
            character: 0,
        },
        end: LspPosition {
            line: end_line,
            character: end_char,
        },
    }
}

/// Converts an LSP 0-based UTF-16 column on `line_text` into a valid UTF-8 byte index.
pub fn utf16_col_to_byte_offset(line_text: &str, utf16_col: u32) -> usize {
    let mut seen: u32 = 0;
    for (byte_idx, ch) in line_text.char_indices() {
        if seen >= utf16_col {
            return byte_idx;
        }
        seen = seen.saturating_add(u32::try_from(ch.len_utf16()).unwrap_or(1));
    }
    line_text.len()
}

/// Converts a `file://` URI into a local filesystem [`PathBuf`].
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
    let decoded = percent_decode(path_part)?;
    Some(PathBuf::from(decoded))
}

/// Converts an absolute filesystem [`Path`] into a `file://` URI.
pub fn path_to_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut encoded = String::from("file://");
    for byte in raw.as_bytes() {
        match *byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => {
                encoded.push(char::from(*byte))
            }
            other => {
                let hi = char::from_digit(u32::from(other >> 4), 16).unwrap_or('0');
                let lo = char::from_digit(u32::from(other & 0x0f), 16).unwrap_or('0');
                encoded.push('%');
                encoded.push(hi.to_ascii_uppercase());
                encoded.push(lo.to_ascii_uppercase());
            }
        }
    }
    encoded
}

fn rest_token_utf16_len(rest: &str) -> u32 {
    let mut chars = rest.chars();
    let Some(first) = chars.next() else {
        return 0;
    };
    let mut count = u32::try_from(first.len_utf16()).unwrap_or(1);
    if first == '"' {
        let mut escaped = false;
        for c in chars {
            count = count.saturating_add(u32::try_from(c.len_utf16()).unwrap_or(1));
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                break;
            }
        }
    } else if first.is_alphanumeric() || first == '_' {
        for c in chars {
            if c.is_alphanumeric() || c == '_' || c == '-' || c == '.' {
                count = count.saturating_add(u32::try_from(c.len_utf16()).unwrap_or(1));
            } else {
                break;
            }
        }
    }
    count
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = char::from(bytes[i + 1]).to_digit(16)?;
            let lo = char::from(bytes[i + 2]).to_digit(16)?;
            let value = u8::try_from((hi << 4) | lo).ok()?;
            out.push(value);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}
