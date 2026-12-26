// Copyright (c) 2026 the Sarita project authors
//
// Derived from libyaml, src/emitter.c (https://github.com/yaml/libyaml),
// Copyright (c) 2017-2020 Ingy döt Net
// Copyright (c) 2006-2016 Kirill Simonov
// MIT (LICENSES/libyaml.txt).
// Changed: ported from C to Rust, only the parts that a contract draft needs.

//! libyaml's analysis of a scalar (`yaml_emitter_analyze_scalar`): which styles may write it.

/// What styles a scalar allows.
pub(crate) struct Analysis {
    /// Its length in bytes.
    pub(crate) length: usize,
    /// It holds a line break.
    pub(crate) multiline: bool,
    /// Plain in a flow collection.
    pub(crate) flow_plain_allowed: bool,
    /// Plain in block context.
    pub(crate) block_plain_allowed: bool,
    /// Single-quoted.
    pub(crate) single_quoted_allowed: bool,
}

/// libyaml's `IS_PRINTABLE` for Unicode output: line feed, ASCII graphics and space, and the BMP from U+00A0
/// except surrogates, U+FEFF, U+FFFE and U+FFFF. Tabs, other controls and characters beyond the BMP are not.
pub(crate) fn is_printable(c: char) -> bool {
    matches!(u32::from(c), 0x0A | 0x20..=0x7E | 0xA0..=0xD7FF | 0xE000..=0xFFFD) && c != '\u{FEFF}'
}

/// libyaml's `IS_BREAK`.
pub(crate) fn is_break(c: char) -> bool {
    matches!(c, '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

/// libyaml's `IS_BLANKZ` (the end of the text counts).
fn is_blankz(c: Option<&char>) -> bool {
    match c {
        None => true,
        Some(c) => matches!(*c, ' ' | '\t' | '\0') || is_break(*c),
    }
}

/// The analysis of `text`.
pub(crate) fn analyze(text: &str) -> Analysis {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return Analysis {
            length: 0,
            multiline: false,
            flow_plain_allowed: false,
            block_plain_allowed: true,
            single_quoted_allowed: true,
        };
    }
    let (mut block_indicators, mut flow_indicators) = (false, false);
    if text.starts_with("---") || text.starts_with("...") {
        block_indicators = true;
        flow_indicators = true;
    }
    let (mut line_breaks, mut special) = (false, false);
    let (mut leading_space, mut leading_break) = (false, false);
    let (mut trailing_space, mut trailing_break) = (false, false);
    let (mut break_space, mut space_break) = (false, false);
    let (mut previous_space, mut previous_break) = (false, false);
    let mut preceded_by_whitespace = true;
    let mut followed_by_whitespace = is_blankz(chars.get(1));
    let last = chars.len().saturating_sub(1);
    for (i, &c) in chars.iter().enumerate() {
        if i == 0 {
            if "#,[]{}&*!|>'\"%@`".contains(c) {
                flow_indicators = true;
                block_indicators = true;
            }
            if c == '?' || c == ':' {
                flow_indicators = true;
                block_indicators |= followed_by_whitespace;
            }
            if c == '-' && followed_by_whitespace {
                flow_indicators = true;
                block_indicators = true;
            }
        } else {
            if ",?[]{}".contains(c) {
                flow_indicators = true;
            }
            if c == ':' {
                flow_indicators = true;
                block_indicators |= followed_by_whitespace;
            }
            if c == '#' && preceded_by_whitespace {
                flow_indicators = true;
                block_indicators = true;
            }
        }
        if !is_printable(c) {
            special = true;
        }
        if is_break(c) {
            line_breaks = true;
        }
        if c == ' ' {
            leading_space |= i == 0;
            trailing_space |= i == last;
            break_space |= previous_break;
            previous_space = true;
            previous_break = false;
        } else if is_break(c) {
            leading_break |= i == 0;
            trailing_break |= i == last;
            space_break |= previous_space;
            previous_space = false;
            previous_break = true;
        } else {
            previous_space = false;
            previous_break = false;
        }
        preceded_by_whitespace = is_blankz(Some(&c));
        if i < last {
            followed_by_whitespace = is_blankz(chars.get(i.saturating_add(2)));
        }
    }
    let mut flow_plain = true;
    let mut block_plain = true;
    let mut single = true;
    if leading_space || leading_break || trailing_space || trailing_break {
        flow_plain = false;
        block_plain = false;
    }
    if break_space {
        flow_plain = false;
        block_plain = false;
        single = false;
    }
    if space_break || special {
        flow_plain = false;
        block_plain = false;
        single = false;
    }
    if line_breaks {
        flow_plain = false;
        block_plain = false;
    }
    if flow_indicators {
        flow_plain = false;
    }
    if block_indicators {
        block_plain = false;
    }
    Analysis {
        length: text.len(),
        multiline: line_breaks,
        flow_plain_allowed: flow_plain,
        block_plain_allowed: block_plain,
        single_quoted_allowed: single,
    }
}
