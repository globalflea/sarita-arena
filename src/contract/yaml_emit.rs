// Copyright (c) 2026 the Sarita project authors
//
// Derived from libyaml, src/emitter.c (https://github.com/yaml/libyaml),
// Copyright (c) 2017-2020 Ingy döt Net
// Copyright (c) 2006-2016 Kirill Simonov
// MIT (LICENSES/libyaml.txt).
// Changed: ported from C to Rust, only the parts that a contract draft needs.

//! YAML text as Swift writes a contract draft: Yams (libyaml's emitter) in block style, indent 2, no line width,
//! Unicode as it is. This is a port of the parts of libyaml's `emitter.c` such a document uses (block and empty
//! flow collections, simple and complex keys, plain, single- and double-quoted scalars), so drafts are identical
//! byte for byte.

use super::yaml_analysis::{Analysis, analyze, is_break, is_printable};

/// A node to write: a scalar (double-quoted when asked, otherwise the plainest style allowed), or a collection.
pub(crate) enum Node {
    Scalar { text: String, quoted: bool },
    Sequence(Vec<Node>),
    Mapping(Vec<(Node, Node)>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScalarStyle {
    Plain,
    Single,
    Double,
}

const BEST_INDENT: i64 = 2;

/// The YAML text of a one-document stream holding `root` (ends with a line break).
pub(crate) fn emit(root: &Node) -> String {
    let mut emitter = Emitter {
        out: String::new(),
        column: 0,
        whitespace: true,
        indention: true,
        indent: -1,
        indents: Vec::new(),
        flow_level: 0,
        mapping_context: false,
        simple_key_context: false,
    };
    emitter.node(root, false, false);
    emitter.write_indent();
    emitter.out
}

struct Emitter {
    out: String,
    column: usize,
    whitespace: bool,
    indention: bool,
    indent: i64,
    indents: Vec<i64>,
    flow_level: usize,
    mapping_context: bool,
    simple_key_context: bool,
}

impl Emitter {
    fn node(&mut self, node: &Node, mapping: bool, simple_key: bool) {
        self.mapping_context = mapping;
        self.simple_key_context = simple_key;
        match node {
            Node::Scalar { text, quoted } => self.scalar(text, *quoted),
            Node::Sequence(items) if items.is_empty() => self.empty("[", "]"),
            Node::Mapping(pairs) if pairs.is_empty() => self.empty("{", "}"),
            Node::Sequence(items) => {
                let indentless = self.mapping_context && !self.indention;
                self.increase_indent(false, indentless);
                for item in items {
                    self.write_indent();
                    self.write_indicator("-", true, false, true);
                    self.node(item, false, false);
                }
                self.pop_indent();
            }
            Node::Mapping(pairs) => {
                self.increase_indent(false, false);
                for (key, value) in pairs {
                    self.write_indent();
                    if simple(key) {
                        self.node(key, true, true);
                        self.write_indicator(":", false, false, false);
                    } else {
                        self.write_indicator("?", true, false, true);
                        self.node(key, true, false);
                        self.write_indent();
                        self.write_indicator(":", true, false, true);
                    }
                    self.node(value, true, false);
                }
                self.pop_indent();
            }
        }
    }

    fn empty(&mut self, open: &str, close: &str) {
        self.write_indicator(open, true, true, false);
        // The flow level rises and falls around no items: nothing else changes.
        self.increase_indent(true, false);
        self.pop_indent();
        self.write_indicator(close, false, false, false);
    }

    fn scalar(&mut self, text: &str, quoted: bool) {
        let analysis = analyze(text);
        let style = self.style(&analysis, quoted);
        self.increase_indent(true, false);
        let allow_breaks = !self.simple_key_context;
        match style {
            ScalarStyle::Plain => self.write_plain(text),
            ScalarStyle::Single => self.write_single_quoted(text, allow_breaks),
            ScalarStyle::Double => self.write_double_quoted(text),
        }
        self.pop_indent();
    }

    /// libyaml's `yaml_emitter_select_scalar_style` for implicit scalars.
    fn style(&self, a: &Analysis, quoted: bool) -> ScalarStyle {
        if quoted || (self.simple_key_context && a.multiline) {
            return ScalarStyle::Double;
        }
        let mut style = ScalarStyle::Plain;
        let flow = self.flow_level > 0;
        if (flow && !a.flow_plain_allowed) || (!flow && !a.block_plain_allowed) {
            style = ScalarStyle::Single;
        }
        if a.length == 0 && (flow || self.simple_key_context) {
            style = ScalarStyle::Single;
        }
        if style == ScalarStyle::Single && !a.single_quoted_allowed {
            style = ScalarStyle::Double;
        }
        style
    }

    fn increase_indent(&mut self, flow: bool, indentless: bool) {
        self.indents.push(self.indent);
        if self.indent < 0 {
            self.indent = if flow { BEST_INDENT } else { 0 };
        } else if !indentless {
            self.indent = self.indent.saturating_add(BEST_INDENT);
        }
    }

    fn pop_indent(&mut self) {
        self.indent = self.indents.pop().unwrap_or(-1);
    }

    fn put(&mut self, c: char) {
        self.out.push(c);
        self.column = self.column.saturating_add(1);
    }

    fn put_break(&mut self) {
        self.out.push('\n');
        self.column = 0;
    }

    fn write_indent(&mut self) {
        let indent = usize::try_from(self.indent.max(0)).unwrap_or(0);
        if !self.indention || self.column > indent || (self.column == indent && !self.whitespace) {
            self.put_break();
        }
        while self.column < indent {
            self.put(' ');
        }
        self.whitespace = true;
        self.indention = true;
    }

    fn write_indicator(&mut self, indicator: &str, need_ws: bool, is_ws: bool, is_indention: bool) {
        if need_ws && !self.whitespace {
            self.put(' ');
        }
        for c in indicator.chars() {
            self.put(c);
        }
        self.whitespace = is_ws;
        self.indention = self.indention && is_indention;
    }

    fn write_plain(&mut self, text: &str) {
        if !self.whitespace && (!text.is_empty() || self.flow_level > 0) {
            self.put(' ');
        }
        for c in text.chars() {
            self.put(c);
        }
        self.whitespace = false;
        self.indention = false;
    }

    fn write_break(&mut self, c: char) {
        if c == '\n' {
            self.put_break();
        } else {
            self.out.push(c);
            self.column = 0;
        }
    }

    fn write_single_quoted(&mut self, text: &str, _allow_breaks: bool) {
        self.write_indicator("'", true, false, false);
        let mut breaks = false;
        for c in text.chars() {
            if c == ' ' {
                // Line folding needs a line width; Swift's drafts have none.
                self.put(c);
            } else if is_break(c) {
                if !breaks && c == '\n' {
                    self.put_break();
                }
                self.write_break(c);
                self.indention = true;
                breaks = true;
            } else {
                if breaks {
                    self.write_indent();
                }
                if c == '\'' {
                    self.put('\'');
                }
                self.put(c);
                self.indention = false;
                breaks = false;
            }
        }
        if breaks {
            self.write_indent();
        }
        self.write_indicator("'", false, false, false);
        self.whitespace = false;
        self.indention = false;
    }

    fn write_double_quoted(&mut self, text: &str) {
        self.write_indicator("\"", true, false, false);
        for c in text.chars() {
            if !is_printable(c) || c == '\u{FEFF}' || is_break(c) || c == '"' || c == '\\' {
                self.put('\\');
                let code = u32::from(c);
                let short = match code {
                    0x00 => Some('0'),
                    0x07 => Some('a'),
                    0x08 => Some('b'),
                    0x09 => Some('t'),
                    0x0A => Some('n'),
                    0x0B => Some('v'),
                    0x0C => Some('f'),
                    0x0D => Some('r'),
                    0x1B => Some('e'),
                    0x22 => Some('"'),
                    0x5C => Some('\\'),
                    0x85 => Some('N'),
                    0xA0 => Some('_'),
                    0x2028 => Some('L'),
                    0x2029 => Some('P'),
                    _ => None,
                };
                if let Some(letter) = short {
                    self.put(letter);
                } else {
                    let (letter, width) = match code {
                        0..=0xFF => ('x', 2),
                        0x100..=0xFFFF => ('u', 4),
                        _ => ('U', 8),
                    };
                    self.put(letter);
                    for digit in format!("{code:0width$X}").chars() {
                        self.put(digit);
                    }
                }
            } else {
                self.put(c);
            }
        }
        self.write_indicator("\"", false, false, false);
        self.whitespace = false;
        self.indention = false;
    }
}

/// libyaml's `yaml_emitter_check_simple_key`: a one-line scalar of at most 128 bytes, or an empty collection.
fn simple(key: &Node) -> bool {
    match key {
        Node::Scalar { text, .. } => {
            let analysis = analyze(text);
            !analysis.multiline && analysis.length <= 128
        }
        Node::Sequence(items) => items.is_empty(),
        Node::Mapping(pairs) => pairs.is_empty(),
    }
}
