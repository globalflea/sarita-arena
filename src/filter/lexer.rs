// Copyright (c) 2026 the Sarita project authors

//! The tokens of a filter expression, read on demand at a byte offset (the parser asks for the next token where it
//! stands; a regular expression literal is read by [`super::regex_lit`] instead, after `=~` or `!~`).

use super::error::FilterError;

/// A token and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Token {
    /// What it is.
    pub(crate) kind: Kind,
    /// Its first byte.
    pub(crate) start: usize,
    /// The byte after it.
    pub(crate) end: usize,
}

/// The kinds of token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A bare word: letters, digits, `_`, `-`, `.`, `*`, `?` (keywords, fields, numbers, durations, words).
    Word(String),
    /// A quoted string, its escapes decoded.
    Str(String),
    /// `(`
    Open,
    /// `)`
    Close,
    /// `[`
    OpenBracket,
    /// `]`
    CloseBracket,
    /// `,`
    Comma,
    /// `= != < <= > >= =~ !~`
    Op(&'static str),
    /// The end of the expression.
    End,
}

impl Kind {
    /// The token as the error messages name it.
    pub(crate) fn describe(&self) -> String {
        match self {
            Kind::Word(word) => format!("'{word}'"),
            Kind::Str(_) => "a quoted string".into(),
            Kind::Open => "'('".into(),
            Kind::Close => "')'".into(),
            Kind::OpenBracket => "'['".into(),
            Kind::CloseBracket => "']'".into(),
            Kind::Comma => "','".into(),
            Kind::Op(op) => format!("'{op}'"),
            Kind::End => "the end of the expression".into(),
        }
    }

    /// The message for this token where it does not fit.
    pub(crate) fn unexpected(&self) -> String {
        match self {
            Kind::End => "the expression ends too early".into(),
            other => format!("unexpected {}", other.describe()),
        }
    }

    /// Whether this is the keyword `word` (any case).
    pub(crate) fn is_keyword(&self, word: &str) -> bool {
        matches!(self, Kind::Word(w) if w.eq_ignore_ascii_case(word))
    }
}

/// Whether `c` can be part of a bare word.
pub(crate) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '*' | '?')
}

/// The offset of the first character at or after `at` that is not white space.
pub(crate) fn skip_space(source: &str, at: usize) -> usize {
    let rest = source.get(at..).unwrap_or_default();
    let skipped = rest.len().saturating_sub(rest.trim_start().len());
    at.saturating_add(skipped)
}

/// The token at `at` (after white space).
pub(crate) fn next_token(source: &str, at: usize) -> Result<Token, FilterError> {
    let start = skip_space(source, at);
    let rest = source.get(start..).unwrap_or_default();
    let Some(first) = rest.chars().next() else {
        return Ok(Token {
            kind: Kind::End,
            start,
            end: start,
        });
    };
    let single = |kind: Kind, len: usize| Token {
        kind,
        start,
        end: start.saturating_add(len),
    };
    let second = rest.chars().nth(1);
    Ok(match first {
        '(' => single(Kind::Open, 1),
        ')' => single(Kind::Close, 1),
        '[' => single(Kind::OpenBracket, 1),
        ']' => single(Kind::CloseBracket, 1),
        ',' => single(Kind::Comma, 1),
        '=' if second == Some('~') => single(Kind::Op("=~"), 2),
        '=' if second == Some('=') => {
            return Err(FilterError::at(source, start, "'==' is written '='").expecting("'='"));
        }
        '=' => single(Kind::Op("="), 1),
        '!' if second == Some('=') => single(Kind::Op("!="), 2),
        '!' if second == Some('~') => single(Kind::Op("!~"), 2),
        '<' if second == Some('=') => single(Kind::Op("<="), 2),
        '<' => single(Kind::Op("<"), 1),
        '>' if second == Some('=') => single(Kind::Op(">="), 2),
        '>' => single(Kind::Op(">"), 1),
        '"' => string(source, start)?,
        c if is_word_char(c) => {
            let len = rest.find(|c: char| !is_word_char(c)).unwrap_or(rest.len());
            let word = rest.get(..len).unwrap_or_default().to_owned();
            single(Kind::Word(word), len)
        }
        c => {
            return Err(FilterError::at(
                source,
                start,
                format!("unexpected character '{c}'"),
            ));
        }
    })
}

/// A quoted string starting at `start` (the opening quote).
fn string(source: &str, start: usize) -> Result<Token, FilterError> {
    let body = source.get(start.saturating_add(1)..).unwrap_or_default();
    let mut text = String::new();
    let mut chars = body.char_indices();
    let at = |i: usize| start.saturating_add(1).saturating_add(i);
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => {
                return Ok(Token {
                    kind: Kind::Str(text),
                    start,
                    end: at(i).saturating_add(1),
                });
            }
            '\\' => {
                let Some((j, escaped)) = chars.next() else {
                    break;
                };
                match escaped {
                    '"' => text.push('"'),
                    '\\' => text.push('\\'),
                    '/' => text.push('/'),
                    'n' => text.push('\n'),
                    'r' => text.push('\r'),
                    't' => text.push('\t'),
                    'b' => text.push('\u{08}'),
                    'f' => text.push('\u{0C}'),
                    'u' => {
                        let hex = body
                            .get(j.saturating_add(1)..j.saturating_add(5))
                            .unwrap_or_default();
                        let decoded = (hex.len() == 4
                            && hex.chars().all(|h| h.is_ascii_hexdigit()))
                        .then(|| u32::from_str_radix(hex, 16).ok())
                        .flatten()
                        .and_then(char::from_u32);
                        let Some(decoded) = decoded else {
                            return Err(FilterError::at(source, at(i), "bad \\u escape")
                                .expecting("four hexadecimal digits of a character that is not a surrogate"));
                        };
                        text.push(decoded);
                        for _ in 0..4 {
                            chars.next();
                        }
                    }
                    other => {
                        return Err(FilterError::at(
                            source,
                            at(i),
                            format!("unknown escape '\\{other}'"),
                        )
                        .expecting("one of \\\" \\\\ \\/ \\n \\r \\t \\b \\f \\uXXXX"));
                    }
                }
            }
            c => text.push(c),
        }
    }
    Err(FilterError::at(source, start, "unterminated string").expecting("a closing '\"'"))
}
