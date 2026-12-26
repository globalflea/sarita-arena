// Copyright (c) 2026 the Sarita project authors

//! Line and token span extraction helpers for cursor-based LSP queries.

/// Returns the 0-based line slice in `text` without a trailing `\r`.
pub fn line_at(text: &str, line_0: u32) -> Option<&str> {
    text.split('\n')
        .nth(usize::try_from(line_0).ok()?)
        .map(|l| l.trim_end_matches('\r'))
}

/// Returns the unescaped contents of a double-quoted string literal spanning `byte_col`, if any.
pub fn string_at_offset(line: &str, byte_col: usize) -> Option<String> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i;
            i += 1;
            let mut value = String::new();
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    if let Some(ch) = line[i + 1..].chars().next() {
                        value.push(ch);
                        i += 1 + ch.len_utf8();
                        continue;
                    }
                } else if bytes[i] == b'"' {
                    if byte_col >= start && byte_col <= i {
                        return Some(value);
                    }
                    i += 1;
                    break;
                }
                let ch = line[i..].chars().next()?;
                value.push(ch);
                i += ch.len_utf8();
            }
        } else {
            i += 1;
        }
    }
    None
}

/// Extracts an `.arena` identifier (`[A-Za-z0-9_-]+`) touching `byte_col`.
pub fn word_at_offset(line: &str, byte_col: usize) -> Option<String> {
    is_span_at(line, byte_col, |c| {
        c.is_alphanumeric() || c == '_' || c == '-'
    })
}

/// Extracts a dotted path (`Arena.Time`, `Event.Type`, `math.abs`) touching `byte_col`.
pub fn dotted_word_at_offset(line: &str, byte_col: usize) -> Option<String> {
    is_span_at(line, byte_col, |c| {
        c.is_alphanumeric() || c == '_' || c == '-' || c == '.'
    })
}

fn is_span_at(line: &str, byte_col: usize, keep: fn(char) -> bool) -> Option<String> {
    let clamped = byte_col.min(line.len());
    let start = line[..clamped]
        .char_indices()
        .rev()
        .take_while(|&(_, c)| keep(c))
        .last()
        .map_or(clamped, |(idx, _)| idx);
    let end = line[clamped..]
        .char_indices()
        .take_while(|&(_, c)| keep(c))
        .last()
        .map_or(clamped, |(idx, c)| clamped + idx + c.len_utf8());
    (end > start).then(|| line[start..end].to_owned())
}
