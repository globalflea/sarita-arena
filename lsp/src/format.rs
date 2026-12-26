// Copyright (c) 2026 the Sarita project authors

//! Canonical `.arena` formatting for `textDocument/formatting` and `saritaArena/format`.

use sarita_arena::lang::{LostCommentKind, first_lost_comment, parse_file, print_file};
use thiserror::Error;

use crate::protocol::{TextEdit, full_document_range};

/// Why a document could not be formatted.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum FormatError {
    /// Formatting would strip comments unless `strip_comments` is enabled.
    #[error(
        "Refusing to format '{0}': it contains {1}, which canonical formatting would remove. \
         Run 'Sarita Arena: Format Document (Strip Comments)' or enable 'saritaArena.format.stripComments' to format anyway."
    )]
    ContainsComments(String, String),
    /// The file is not `.arena` (for example `.grl`, which has no canonical printer).
    #[error("Formatting is supported for '.arena' files only ('{0}').")]
    UnsupportedLanguage(String),
    /// The `.arena` document contains a syntax error.
    #[error("{0}")]
    Syntax(String),
}

/// Options controlling `.arena` document formatting.
#[derive(Debug, Clone, Copy, Default)]
pub struct FormatOptions {
    /// When `true`, format even if the document contains comments (comments are dropped by the AST printer, except
    /// documentation comments directly before a declaration).
    pub strip_comments: bool,
}

/// Formats an `.arena` document into a full-buffer [`TextEdit`], or `Ok(Vec::new())` when already canonical.
pub fn format_document(
    uri: &str,
    display_name: &str,
    source: &str,
    options: FormatOptions,
) -> Result<Vec<TextEdit>, FormatError> {
    if uri.ends_with(".grl") || display_name.ends_with(".grl") {
        return Err(FormatError::UnsupportedLanguage(display_name.to_owned()));
    }
    let parsed =
        parse_file(source, display_name).map_err(|err| FormatError::Syntax(err.to_string()))?;
    let lost = first_lost_comment(source, display_name)
        .map_err(|err| FormatError::Syntax(err.to_string()))?;
    if let Some(comment) = lost.filter(|_| !options.strip_comments) {
        let what = match comment.kind {
            LostCommentKind::Ordinary => "comments",
            LostCommentKind::Unattached => {
                "a documentation comment that is not directly before a declaration"
            }
        };
        let at = comment.position;
        return Err(FormatError::ContainsComments(
            display_name.to_owned(),
            format!("{what} (first at line {}, column {})", at.line, at.column),
        ));
    }
    let formatted = print_file(&parsed);
    if formatted == source {
        return Ok(Vec::new());
    }
    Ok(vec![TextEdit {
        range: full_document_range(source),
        new_text: formatted,
    }])
}
