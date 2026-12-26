// Copyright (c) 2026 the Sarita project authors

//! Filter expressions under generated input (deterministic seeds): printing a generated tree and parsing it gives
//! the same tree; random and mangled text never panics, and whatever parses prints to a normal form that parses to
//! the same tree again.

use sarita_arena::VirtualTime;
use sarita_arena::filter::{
    CompareOp, Condition, Expr, Field, Filter, Literal, RegexLiteral, Segment, Test,
};
use sarita_arena::trace::{Frame, FrameClass};

/// A small deterministic generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

const TEXTS: &[&str] = &[
    "",
    "a",
    "Device1",
    "and",
    "true",
    "12",
    "x y",
    "quote\"d",
    "back\\slash",
    "line\nbreak",
    "tab\t",
    "é ü",
    "*?",
    "\u{1}",
    "slash/",
    "(",
    "payload.a",
];
const PATTERNS: &[&str] = &[
    "^a$", "a/b", "(x|y)+", "\\d{2}", "[a-z]*", "é", "\\\\", "\\.", " a # c",
];

fn literal(rng: &mut Rng) -> Literal {
    match rng.below(5) {
        0 => Literal::Text((*rng.pick(TEXTS)).to_owned()),
        1 => Literal::Number((*rng.pick(&["0", "3", "-1.5", "100.25"])).to_owned()),
        2 => Literal::Duration((*rng.pick(&["500ms", "2s", "1m", "1.5s", "250us"])).to_owned()),
        3 => Literal::Bool(rng.below(2) == 0),
        _ => Literal::Null,
    }
}

fn field(rng: &mut Rng) -> Field {
    match rng.below(7) {
        0 => Field::N,
        1 => Field::Time,
        2 => Field::Source,
        3 => Field::Type,
        4 => Field::Class,
        5 => Field::Text,
        _ => Field::Payload(
            (0..rng.below(4))
                .map(|_| match rng.below(3) {
                    0 => Segment::Name((*rng.pick(TEXTS)).to_owned()),
                    1 => Segment::Index(rng.below(5) as u64),
                    _ => Segment::Any,
                })
                .collect(),
        ),
    }
}

fn condition(rng: &mut Rng) -> Condition {
    let ops = [
        CompareOp::Eq,
        CompareOp::Ne,
        CompareOp::Lt,
        CompareOp::Le,
        CompareOp::Gt,
        CompareOp::Ge,
        CompareOp::Contains,
        CompareOp::Like,
    ];
    let test = match rng.below(4) {
        0 => Test::Compare(*rng.pick(&ops), literal(rng)),
        1 => Test::In((0..=rng.below(3)).map(|_| literal(rng)).collect()),
        2 => Test::Exists,
        _ => Test::Match {
            negated: rng.below(2) == 0,
            regex: RegexLiteral {
                pattern: (*rng.pick(PATTERNS)).to_owned(),
                flags: (*rng.pick(&["", "i", "ms", "x", "imsx"])).to_owned(),
            },
        },
    };
    let field = field(rng);
    // A class is compared with `=`, `!=` or `in` only by its name (anything else is a positioned error).
    let test = match test {
        Test::Compare(op @ (CompareOp::Eq | CompareOp::Ne), _) if field == Field::Class => {
            Test::Compare(op, class_name(rng))
        }
        Test::In(values) if field == Field::Class => {
            Test::In(values.iter().map(|_| class_name(rng)).collect())
        }
        other => other,
    };
    Condition { field, test }
}

fn class_name(rng: &mut Rng) -> Literal {
    Literal::Text(rng.pick(&FrameClass::ALL).as_str().to_owned())
}

fn expr(rng: &mut Rng, depth: usize) -> Expr {
    if depth == 0 {
        return Expr::Cond(condition(rng));
    }
    match rng.below(4) {
        0 => Expr::And(
            (0..2 + rng.below(2))
                .map(|_| expr(rng, depth - 1))
                .collect(),
        ),
        1 => Expr::Or(
            (0..2 + rng.below(2))
                .map(|_| expr(rng, depth - 1))
                .collect(),
        ),
        2 => Expr::Not(Box::new(expr(rng, depth - 1))),
        _ => Expr::Cond(condition(rng)),
    }
}

fn frames() -> Vec<Frame> {
    vec![
        Frame::new(
            1,
            VirtualTime::from_ticks(0),
            "Device1",
            "DELIVERED",
            r#"{"a":[1,{"b":"x"}],"12":true}"#,
        ),
        Frame::new(
            2,
            VirtualTime::from_ticks(2_000_000_000),
            "Panel",
            "LOG",
            "plain\ntext",
        ),
    ]
}

#[test]
fn printing_a_tree_and_parsing_it_gives_the_same_tree() {
    let mut rng = Rng(0x5EED_0001);
    for round in 0..3000 {
        let tree = expr(&mut rng, 4);
        let text = tree.to_string();
        let parsed =
            Filter::parse(&text).unwrap_or_else(|e| panic!("round {round}: {text:?}: {e}"));
        assert_eq!(parsed.expr(), &tree, "round {round}: {text}");
        assert_eq!(parsed.to_string(), text, "round {round}");
        for frame in frames() {
            let _ = parsed.matches(&frame);
        }
        let rebuilt = Filter::from_expr(tree.clone()).unwrap();
        assert_eq!(rebuilt.to_json(), parsed.to_json());
    }
}

const PIECES: &[&str] = &[
    "n",
    "time",
    "source",
    "type",
    "class",
    "text",
    "payload",
    "payload.a",
    "payload[0]",
    "payload[*]",
    "[\"k\"]",
    ".b",
    " ",
    "=",
    "!=",
    "<",
    "<=",
    ">",
    ">=",
    "=~",
    "!~",
    "contains",
    "like",
    "in",
    "exists",
    "and",
    "or",
    "not",
    "AND",
    "(",
    ")",
    ",",
    "\"",
    "\"x\"",
    "/",
    "/a/",
    "/[/",
    "/(?=a)/",
    "\\",
    "\\/",
    "500ms",
    "1.5",
    "-",
    "*",
    "?",
    "true",
    "null",
    "é",
    "\u{0}",
    "\n",
    "[",
    "]",
    "\\u12",
    "\\ud800",
];

fn assert_parses_or_errs(text: &str) {
    match Filter::parse(text) {
        Ok(filter) => {
            let normal = filter.to_string();
            let again =
                Filter::parse(&normal).unwrap_or_else(|e| panic!("{text:?} → {normal:?}: {e}"));
            assert_eq!(again.expr(), filter.expr(), "{text:?}");
            for frame in frames() {
                let _ = filter.matches(&frame);
            }
        }
        Err(error) => {
            assert!(error.offset <= text.len(), "{text:?}: {error}");
            assert!(text.is_char_boundary(error.offset), "{text:?}: {error}");
            assert!(error.line >= 1 && error.column >= 1);
            let _ = error.caret(text);
        }
    }
}

#[test]
fn random_and_mangled_input_never_panics() {
    let mut rng = Rng(0x5EED_0002);
    for _ in 0..20_000 {
        let text: String = (0..rng.below(12))
            .map(|_| *rng.pick(PIECES))
            .collect::<Vec<_>>()
            .join(if rng.below(2) == 0 { " " } else { "" });
        assert_parses_or_errs(&text);
    }
    for _ in 0..5_000 {
        let mut chars: Vec<char> = expr(&mut rng, 3).to_string().chars().collect();
        for _ in 0..1 + rng.below(3) {
            let at = rng.below(chars.len() + 1);
            match rng.below(3) {
                0 if at < chars.len() => {
                    chars.remove(at);
                }
                1 => chars.insert(
                    at,
                    *rng.pick(&['(', ')', '"', '/', '\\', '[', ']', 'é', ' ', '=']),
                ),
                _ if at + 1 < chars.len() => chars.swap(at, at + 1),
                _ => {}
            }
        }
        assert_parses_or_errs(&chars.into_iter().collect::<String>());
    }
    for _ in 0..2_000 {
        let text: String = (0..rng.below(40))
            .filter_map(|_| char::from_u32((rng.next() % 0x3000) as u32))
            .collect();
        assert_parses_or_errs(&text);
    }
}
