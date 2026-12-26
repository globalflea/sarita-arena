// Copyright (c) 2026 the Sarita project authors

//! Regular expression literals (`/pattern/flags`, `\/` for a slash) and compiling them with the `regex` crate,
//! with a size limit. A pattern the engine refuses is reported inside the pattern: `regex-syntax`'s parser gives the
//! span of the mistake, mapped back to the expression's bytes.

use regex::{Regex, RegexBuilder};
use regex_syntax::ast::parse::ParserBuilder;

use super::ast::RegexLiteral;
use super::error::FilterError;
use super::lexer::skip_space;

/// The largest compiled program of one pattern (bytes; `RegexBuilder::size_limit`).
pub const REGEX_SIZE_LIMIT: usize = 1 << 20;
/// The deepest nesting inside one pattern.
const REGEX_NEST_LIMIT: u32 = 64;

/// A literal read from the expression: the pattern, its flags, where it starts and ends, and for each byte of the
/// pattern the byte of the expression it came from.
pub(crate) struct ReadLiteral {
    pub(crate) literal: RegexLiteral,
    pub(crate) end: usize,
    pub(crate) origins: Vec<usize>,
    pub(crate) flags_at: usize,
}

/// Reads `/pattern/flags` at `at` (after white space).
pub(crate) fn read(source: &str, at: usize) -> Result<ReadLiteral, FilterError> {
    let start = skip_space(source, at);
    let rest = source.get(start..).unwrap_or_default();
    if !rest.starts_with('/') {
        return Err(FilterError::at(
            source,
            start,
            "a regular expression must be written /pattern/",
        )
        .expecting("'/'"));
    }
    let mut pattern = String::new();
    let mut origins = Vec::new();
    let mut chars = rest.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        let here = start.saturating_add(i);
        match c {
            '/' => {
                let flags_at = here.saturating_add(1);
                let after = source.get(flags_at..).unwrap_or_default();
                let len = after
                    .find(|c: char| !c.is_alphanumeric())
                    .unwrap_or(after.len());
                let flags = after.get(..len).unwrap_or_default().to_owned();
                return Ok(ReadLiteral {
                    literal: RegexLiteral { pattern, flags },
                    end: flags_at.saturating_add(len),
                    origins,
                    flags_at,
                });
            }
            '\\' => {
                let Some((_, next)) = chars.next() else { break };
                if next != '/' {
                    push(&mut pattern, &mut origins, '\\', here);
                }
                push(&mut pattern, &mut origins, next, here.saturating_add(1));
            }
            c => push(&mut pattern, &mut origins, c, here),
        }
    }
    Err(
        FilterError::at(source, start, "unterminated regular expression")
            .expecting("a closing '/'"),
    )
}

fn push(pattern: &mut String, origins: &mut Vec<usize>, c: char, at: usize) {
    pattern.push(c);
    origins.extend(std::iter::repeat_n(at, c.len_utf8()));
}

/// Checks the flags and compiles the pattern of a literal read from `source`.
pub(crate) fn check(source: &str, read: &ReadLiteral) -> Result<Regex, FilterError> {
    let flags = &read.literal.flags;
    for (i, flag) in flags.char_indices() {
        if !matches!(flag, 'i' | 'm' | 's' | 'x')
            || flags.get(..i).is_some_and(|f| f.contains(flag))
        {
            return Err(FilterError::at(
                source,
                read.flags_at.saturating_add(i),
                format!("bad flag '{flag}'"),
            )
            .expecting("the flags i, m, s and x, each at most once"));
        }
    }
    compile(&read.literal).map_err(|(offset, message)| {
        // Past the pattern's last byte: the closing slash; no offset: the pattern's start.
        let closing = read.flags_at.saturating_sub(1);
        let at = match offset {
            Some(o) => read.origins.get(o).copied().unwrap_or(closing),
            None => read.origins.first().copied().unwrap_or(closing),
        };
        FilterError::at(source, at, format!("bad regular expression: {message}"))
    })
}

/// Compiles a literal: the pattern's error and its byte offset in the pattern, when the engine refuses it.
pub(crate) fn compile(literal: &RegexLiteral) -> Result<Regex, (Option<usize>, String)> {
    let has = |f: char| literal.flags.contains(f);
    if let Err(error) = ParserBuilder::new()
        .ignore_whitespace(has('x'))
        .nest_limit(REGEX_NEST_LIMIT)
        .build()
        .parse(&literal.pattern)
    {
        return Err((Some(error.span().start.offset), error.kind().to_string()));
    }
    RegexBuilder::new(&literal.pattern)
        .case_insensitive(has('i'))
        .multi_line(has('m'))
        .dot_matches_new_line(has('s'))
        .ignore_whitespace(has('x'))
        .nest_limit(REGEX_NEST_LIMIT)
        .size_limit(REGEX_SIZE_LIMIT)
        .dfa_size_limit(REGEX_SIZE_LIMIT)
        .build()
        .map_err(|error| (None, first_line(&error.to_string())))
}

/// The last non-empty line of the engine's message (its first lines repeat the pattern).
fn first_line(message: &str) -> String {
    message
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or(message)
        .trim()
        .trim_start_matches("error: ")
        .to_owned()
}
