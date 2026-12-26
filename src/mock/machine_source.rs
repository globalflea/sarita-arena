// Copyright (c) 2026 the Sarita project authors

//! Where a key of a `defineMachine` spec is written in its module, for `RULE_FIRED` sources (`door.machine.mjs:9`).
//! As Swift: the first line (after a given one) where the key stands as a property name (`Idle:`, `"POST /x":`,
//! `'timer:t':`). Unlike Swift, comments are blanked out first, so a key mentioned in a comment is not taken.

/// The lines of a module's source with its comments blanked.
pub(crate) struct SourceLines {
    lines: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scan {
    Code,
    LineComment,
    BlockComment,
    Quoted(char),
}

impl SourceLines {
    /// The lines of `source` (none without a source).
    pub(crate) fn new(source: Option<&str>) -> SourceLines {
        let Some(source) = source else {
            return SourceLines { lines: Vec::new() };
        };
        let mut out = String::with_capacity(source.len());
        let mut state = Scan::Code;
        let mut chars = source.chars().peekable();
        while let Some(c) = chars.next() {
            match state {
                Scan::Code => match (c, chars.peek()) {
                    ('/', Some('/')) => {
                        state = Scan::LineComment;
                        out.push(' ');
                    }
                    ('/', Some('*')) => {
                        state = Scan::BlockComment;
                        out.push(' ');
                    }
                    ('"' | '\'' | '`', _) => {
                        state = Scan::Quoted(c);
                        out.push(c);
                    }
                    _ => out.push(c),
                },
                Scan::LineComment => {
                    if c == '\n' {
                        state = Scan::Code;
                        out.push('\n');
                    } else {
                        out.push(' ');
                    }
                }
                Scan::BlockComment => {
                    if c == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        out.push_str("  ");
                        state = Scan::Code;
                    } else {
                        out.push(if c == '\n' { '\n' } else { ' ' });
                    }
                }
                Scan::Quoted(quote) => {
                    out.push(c);
                    if c == '\\' {
                        if let Some(next) = chars.next() {
                            out.push(next);
                        }
                    } else if c == quote || (c == '\n' && quote != '`') {
                        state = Scan::Code;
                    }
                }
            }
        }
        SourceLines {
            lines: out.split('\n').map(str::to_owned).collect(),
        }
    }

    /// The 1-based line where `key` appears as a property name, on a line after `after` (any line when `None`).
    pub(crate) fn find(&self, key: &str, after: Option<usize>) -> Option<usize> {
        let after = after.unwrap_or(0);
        let forms = [format!("\"{key}\""), format!("'{key}'"), key.to_owned()];
        for (index, line) in self.lines.iter().enumerate() {
            let number = index.saturating_add(1);
            if number <= after {
                continue;
            }
            for (n, form) in forms.iter().enumerate() {
                let Some(start) = line.find(form.as_str()) else {
                    continue;
                };
                let rest = line.get(start.saturating_add(form.len())..).unwrap_or("");
                let before = line.get(..start).and_then(|b| b.chars().next_back());
                let bare = n == 2;
                let separate = before.is_none_or(|b| !(b.is_alphanumeric() || b == '_'));
                if rest.trim_start_matches(' ').starts_with(':') && (!bare || separate) {
                    return Some(number);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::SourceLines;

    #[test]
    fn keys_are_found_as_property_names_outside_comments() {
        let source = "// Idle: the start\nconst m = {\n  /* \"GET /x\": old */\n  Idle: {\n    \"GET /x\": {},\n  },\n};";
        let lines = SourceLines::new(Some(source));
        assert_eq!(lines.find("Idle", None), Some(4));
        assert_eq!(lines.find("GET /x", Some(4)), Some(5));
        assert_eq!(lines.find("GET /x", None), Some(5));
        assert_eq!(
            SourceLines::new(Some("const s = \"// x\"; // Idle:\nIdle: 1")).find("Idle", None),
            Some(2)
        );
        assert_eq!(SourceLines::new(None).find("Idle", None), None);
    }
}
