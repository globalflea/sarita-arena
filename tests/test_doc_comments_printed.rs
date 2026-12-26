// Copyright (c) 2026 the Sarita project authors

//! Documentation comments printed by `fmt`: the output form, and print → parse over generated scenarios with
//! documentation on random declarations; and what an import merges.

use sarita_arena::lang::{Scenario, first_lost_comment, parse_scenario, print_scenario};
use sarita_sim::Xoshiro256StarStar;

/// Prints, parses back and compares (documentation included); returns the text.
fn round_trip(source: &str) -> String {
    let parsed = parse_scenario(source, "p.arena").unwrap_or_else(|e| panic!("{source}\n{e}"));
    let printed = print_scenario(&parsed);
    let again = parse_scenario(&printed, "p.arena").unwrap_or_else(|e| panic!("{printed}\n{e}"));
    assert_eq!(again, parsed, "{source}\n=>\n{printed}");
    assert_eq!(print_scenario(&again), printed);
    assert_eq!(
        first_lost_comment(&printed, "p.arena"),
        Ok(None),
        "{printed}"
    );
    printed
}

#[test]
fn documentation_is_printed_as_line_comments_above_the_declaration_at_its_indentation() {
    let printed = round_trip(
        r#"/** # Title
             *
             * plain
             *   indented */
        scenario "S" {
            topology { /// The device.
                /// The panel.
                node Panel: "p"; }
            /// A rule.
            rule R { at 0ms then log "x"; /** Must hold. */ expect that 1 == 1;
                after 5ms { log "y";
                    /// Later.
                    assert(true); }
                after 6ms { log "z"; } }
            invariants {
                scoped (scene: "s") {
                    /// Inside.
                    always 1 == 1; } } }"#,
    );
    let expected = r#"/// # Title
///
/// plain
///   indented
scenario "S" {
    topology {
        /// The panel.
        node Panel: "p";
    }

    /// A rule.
    rule R {
        at 0ms
        then
            log "x";
            /// Must hold.
            expect that (1 == 1);
            after 5ms {
                log "y";
                /// Later.
                assert(true);
            }
            after 6ms { log "z"; }
    }

    invariants {
        scoped (scene: "s") {
            /// Inside.
            always (1 == 1);
        }
    }

}
"#;
    assert_eq!(printed, expected);
}

#[test]
fn a_documented_scenario_without_a_name_keeps_its_block() {
    assert!(round_trip("/// d\nscenario \"\" { }").starts_with("/// d\nscenario \"\" {"));
}

fn parsed(source: &str) -> Scenario {
    parse_scenario(source, "p.arena").unwrap_or_else(|e| panic!("{source}\n{e}"))
}

#[test]
fn an_imported_scenario_gives_its_documentation_only_with_its_name() {
    let mut library = parsed("/// mine\nscenario \"Mine\" { }");
    library.merge(parsed("/// other\nscenario \"Other\" { }"));
    assert_eq!(library.documentation, Some("mine".to_owned()));
    let mut undocumented = parsed("scenario \"Mine\" { }");
    undocumented.merge(parsed("/// other\nscenario \"Other\" { }"));
    assert_eq!(undocumented.documentation, None);
    let mut fragment = parsed("rule R { at 0ms then log \"x\"; }");
    fragment.merge(parsed("/// other\nscenario \"Other\" { }"));
    assert_eq!(fragment.documentation, Some("other".to_owned()));
}

struct Random(Xoshiro256StarStar);

impl Random {
    fn below(&mut self, n: u64) -> u64 {
        self.0.next_u64() % n
    }

    /// Nothing, or a documentation comment of either form before a declaration (starting a line of its own).
    fn doc(&mut self) -> String {
        const LINES: [&str; 12] = [
            "",
            "plain",
            "  indented",
            "\ttab",
            "* bullet",
            "**bold**",
            "/ slash",
            "// slashes",
            "# heading \"q\" {",
            "trailing  ",
            " ",
            "ünï ✓",
        ];
        let count = self.below(4);
        let lines: Vec<&str> = (0..count)
            .map(|_| LINES[self.below(LINES.len() as u64) as usize])
            .collect();
        match (count, self.below(4)) {
            (0, _) => "\n".to_owned(),
            (_, 0) => format!("\n/**\n * {}\n */ ", lines.join("\n * ")),
            (_, 1) => format!("\n/** {} */\n// ordinary\n", lines.join("\n")),
            _ => format!("\n/// {}\n", lines.join("\n/// ")),
        }
    }

    fn actions(&mut self, depth: u64) -> String {
        let mut out = String::new();
        for _ in 0..=self.below(3) {
            out += &match self.below(if depth < 3 { 5 } else { 4 }) {
                0 => format!("{}assert(1 == 1, \"m\");", self.doc()),
                1 => format!("{}expect that 1 == 1;", self.doc()),
                2 => format!("{}require no delivery A -> B within 1s;", self.doc()),
                3 => "log \"x\";".to_owned(),
                _ => format!("after 5ms {{ {} }}", self.actions(depth + 1)),
            };
        }
        out
    }

    fn invariants(&mut self, depth: u64) -> String {
        let mut out = String::new();
        for _ in 0..=self.below(3) {
            let doc = self.doc();
            out += &match self.below(if depth < 3 { 3 } else { 2 }) {
                0 => format!("{doc}always 1 == 1;"),
                1 => format!("{doc}eventually within 1s: (1 == 1);"),
                _ => format!(
                    "{doc}scoped (scene: \"s\") {{ {} }}",
                    self.invariants(depth + 1)
                ),
            };
        }
        out
    }

    fn rule(&mut self, name: &str) -> String {
        let (doc, actions) = (self.doc(), self.actions(0));
        format!("{doc}rule {name} {{ at 0ms then {actions} }}")
    }

    fn scenario(&mut self) -> String {
        let mut out = format!("{}scenario \"S\" {{ topology {{", self.doc());
        for declaration in [
            "node A: \"a\";",
            "node B: \"b\" [k: \"v\"];",
            "mock M: \"m.grl\";",
            "cast A plays W;",
            "link A <-> B;",
            "mesh [A, B];",
        ] {
            out += &(self.doc() + declaration);
        }
        let role_doc = self.doc();
        out += &format!("{role_doc}role W {{ {} }} }}", self.rule("Inner"));
        out += &format!("{}barrier \"b\" requires [A] timeout 1s;", self.doc());
        out += &(self.rule("R1") + &self.rule("R2"));
        out + &format!("invariants {{ {} }} }}", self.invariants(0))
    }
}

#[test]
fn generated_scenarios_with_documentation_anywhere_print_and_parse_back_identically() {
    let mut random = Random(Xoshiro256StarStar::new(15));
    let mut documented = 0;
    for _ in 0..500 {
        let printed = round_trip(&random.scenario());
        documented += usize::from(printed.contains("///"));
    }
    assert!(documented > 450, "{documented}");
}
