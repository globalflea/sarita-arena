// Copyright (c) 2026 the Sarita project authors

//! Documentation comments (`/// …`, `/** … */`): their text, what they attach to, and that nothing else changes.

mod common;

use sarita_arena::lang::ast::{Action, Invariant};
use sarita_arena::lang::{
    ArenaFile, LostCommentKind, Scenario, first_lost_comment, parse_environment, parse_file,
    parse_scenario, parse_suite, print_file, tokenize,
};

fn parse(source: &str) -> Scenario {
    parse_scenario(source, "d.arena").unwrap_or_else(|e| panic!("{source}\n{e}"))
}

/// The documentation of the one rule after `comment`.
fn text(comment: &str) -> Option<String> {
    let scenario = parse(&format!("{comment}\nrule R {{ at 0ms then log \"x\"; }}"));
    scenario.rules[0].documentation.clone()
}

fn some(text: &str) -> Option<String> {
    Some(text.to_owned())
}

/// `(kind, line, column)` of the first comment printing would lose.
fn lost(source: &str) -> Option<(LostCommentKind, usize, usize)> {
    first_lost_comment(source, "d.arena")
        .expect("parses")
        .map(|c| (c.kind, c.position.line, c.position.column))
}

#[test]
fn the_line_form_drops_the_marker_and_one_space_and_keeps_blank_lines() {
    assert_eq!(text("/// One"), some("One"));
    assert_eq!(text("///One\n///\n///   three"), some("One\n\n  three"));
    assert_eq!(text("   /// a\r\n\t/// b  \r"), some("a\nb  "));
    assert_eq!(text("///\ttab"), some("\ttab"));
    assert_eq!(text("///"), some(""));
    assert_eq!(
        text("/// // \"quoted\" /* { ünï ✓"),
        some("// \"quoted\" /* { ünï ✓")
    );
}

#[test]
fn the_block_form_drops_the_decoration_and_the_common_indentation() {
    assert_eq!(text("/** One */"), some("One"));
    assert_eq!(text("/** */"), some(""));
    assert_eq!(
        text("/**\n * # Title\n *\n *   indented\n */"),
        some("# Title\n\n  indented")
    );
    assert_eq!(
        text("  /**\n      Plain\n\n        deeper\n  */"),
        some("Plain\n\n  deeper")
    );
    assert_eq!(text("/** First\n  * second\r\n  */"), some("First\nsecond"));
    // Not every line is decorated, so nothing is a decoration; `**bold**` never is one.
    assert_eq!(text("/**\n * a\n b\n*/"), some("* a\nb"));
    assert_eq!(text("/**\n **bold**\n */"), some("**bold**"));
    assert_eq!(text("/**\n\ta\n\t\tb\n*/"), some("a\n\tb"));
}

#[test]
fn other_comments_stay_ordinary() {
    for comment in [
        "//// four",
        "/**/",
        "/*** three */",
        "/***/",
        "// two",
        "# hash",
        "#/// hash",
        "/* block */",
        "/* a */ /// not at the start of the line",
        "; /// after a token",
    ] {
        assert_eq!(text(comment), None, "{comment}");
        let source = format!("{comment}\nrule R {{ at 0ms then log \"x\"; }}");
        let kind = lost(&source).map(|(kind, _, _)| kind);
        assert_eq!(kind, Some(LostCommentKind::Ordinary), "{comment}");
    }
    assert!(parse_scenario("/** open", "d.arena").is_err());
    let string = parse("rule R { at 0ms then log \"\n/// text\n\"; }");
    assert_eq!(
        string.rules[0].actions,
        [Action::Log("\n/// text\n".into())]
    );
}

#[test]
fn ordinary_comments_may_stand_between_and_the_nearest_documentation_comment_counts() {
    assert_eq!(
        text("/// kept\n\n// between\n# too\n/* and */"),
        some("kept")
    );
    assert_eq!(text("/// far\n\n/// near"), some("near"));
    assert_eq!(text("/// far\n/** near */"), some("near"));
    let far = "/// far\n\n/// near\nrule R { at 0ms then log \"x\"; }";
    assert_eq!(lost(far), Some((LostCommentKind::Unattached, 1, 1)));
}

const EVERYTHING: &str = r#"
/// scenario
scenario "S" {
    topology {
        /// role
        role Worker {
            /// role rule
            rule Work { at 1ms then log "x"; }
        }
        /// node
        node A: "a";
        /// second node
        node B: "b";
        /// mock
        mock M[1..2]: "m.grl";
        /// cast
        cast A plays Worker;
        /// link
        link A <-> B [latency: 1ms];
        /// mesh
        mesh [A, B];
    }
    /// barrier
    barrier "b" requires [A] timeout 1s;
    /// rule
    rule R "short" {
        at 0ms then
            /// assert
            assert(true, "m");
            log "x";
            /// expect
            expect that 1 == 1;
            after 5ms { log "y"; /** require */ require that 1 == 1; after 1ms {
                /// deep
                assert(true); } }
    }
    invariants {
        /// always
        always 1 == 1;
        /// response
        response trigger: (1 == 1), response: (1 == 1), within: 1s;
        /// eventually
        eventually within 1s: (1 == 1);
        /// scoped
        scoped (scene: "s") {
            always 1 == 2;
            /// member
            always 1 == 3;
        }
    }
}
"#;

#[test]
fn every_documentable_declaration_takes_the_comment_before_it() {
    let s = parse(EVERYTHING);
    let t = &s.topology;
    let mut found = vec![
        &s.documentation,
        &t.roles[0].documentation,
        &t.roles[0].rules[0].documentation,
        &t.nodes[0].documentation,
        &t.nodes[1].documentation,
        &t.mocks[0].documentation,
        &t.casts[0].documentation,
        &t.links[0].documentation,
        &t.meshes[0].documentation,
        &s.barriers[0].documentation,
        &s.rules[0].documentation,
    ]
    .into_iter()
    .map(|d| d.as_deref().expect("documented"))
    .collect::<Vec<_>>();
    let actions = &s.rules[0].actions;
    let Action::After { actions: later, .. } = &actions[3] else {
        panic!("{actions:?}");
    };
    let Action::After { actions: deep, .. } = &later[2] else {
        panic!("{later:?}");
    };
    for action in [&actions[0], &actions[2], &later[1], &deep[0]] {
        found.push(action.documentation().expect("documented"));
    }
    found.extend(s.invariants.iter().filter_map(Invariant::documentation));
    let Invariant::Scoped { invariants, .. } = s.invariants[3].undocumented() else {
        panic!("{:?}", s.invariants);
    };
    assert_eq!(invariants[0].documentation(), None);
    found.extend(invariants[1].documentation());
    let expected = "scenario,role,role rule,node,second node,mock,cast,link,mesh,barrier,rule,assert,expect,require,\
                    deep,always,response,eventually,scoped,member";
    assert_eq!(found.join(","), expected);
    assert_eq!(lost(EVERYTHING), None);
    assert_eq!(s.rules[0].description, "short");
}

#[test]
fn environments_their_components_and_suites_take_documentation() {
    let source = "/// env\nenvironment \"e\" { /// not at a line start\n tolerance: 1ms;\n/// uut\nuut A { url: \
                  \"http://x\"; }\n/** mock */ mock B { protocol: \"http\"; listen: \"127.0.0.1:0\"; } }";
    let environment = parse_environment(source, "e.arena").expect("parses");
    assert_eq!(environment.documentation, some("env"));
    assert_eq!(environment.components[0].documentation, some("uut"));
    assert_eq!(environment.components[1].documentation, some("mock"));
    let suite = parse_suite("/// suite\nsuite \"s\" { }", "s.arena").expect("parses");
    assert_eq!(suite.documentation, some("suite"));
    for file in [ArenaFile::Environment(environment), ArenaFile::Suite(suite)] {
        let printed = print_file(&file);
        assert_eq!(
            parse_file(&printed, "x.arena").expect("parses"),
            file,
            "{printed}"
        );
    }
}

#[test]
fn a_comment_before_nothing_documentable_is_ignored_and_reported_as_unattached() {
    let cases = [
        ("rule R { at 0ms then log \"x\"; }\n/// end of file", 2, 1),
        (
            "rule R { at 0ms then\n  /// statement\n  log \"x\"; }",
            2,
            3,
        ),
        ("rule R { at 0ms then log \"x\";\n/** brace */ }", 2, 1),
        ("/// import\nimport \"x\";", 1, 1),
        ("/// block\ntopology { }", 1, 1),
        ("scenario \"S\" {\n/// title\ndescription: \"d\"; }", 2, 1),
        ("scenario \"S\" {\n/// timeline\ntimeline { } }", 2, 1),
        (
            "/// empty statement\n; rule R { at 0ms then log \"x\"; }",
            1,
            1,
        ),
        ("role A {\n/// signal\nsignal s at \"x\"; }", 2, 1),
        ("rule\n/// name\nR { at 0ms then log \"x\"; }", 2, 1),
    ];
    for (source, line, column) in cases {
        let kind = LostCommentKind::Unattached;
        assert_eq!(lost(source), Some((kind, line, column)), "{source}");
        let bare = source
            .lines()
            .map(|l| {
                if l.trim_start().starts_with("///") {
                    ""
                } else {
                    l
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            .replace("/** brace */", "");
        assert_eq!(parse(source), parse(&bare), "{source}");
    }
}

#[test]
fn documentation_comments_leave_the_tokens_as_they_are() {
    let kinds = |source: &str| {
        let tokens = tokenize(source, "").expect("lexes");
        tokens.into_iter().map(|t| t.kind).collect::<Vec<_>>()
    };
    let plain = EVERYTHING.replace("///", "//").replace("/**", "/*");
    assert_eq!(kinds(EVERYTHING), kinds(&plain));
    assert_ne!(parse(EVERYTHING), parse(&plain));
}

/// The compatibility guarantee, for the shipped files: none of them uses `///` or `/**` for something else.
#[test]
fn a_file_without_documentation_comments_has_no_documentation() {
    for path in common::corpus() {
        let source = common::read(&path);
        if source.contains("///") || source.contains("/**") {
            continue;
        }
        let name = path.display().to_string();
        let parsed = parse_file(&source, &name).unwrap_or_else(|e| panic!("{e}"));
        assert!(!print_file(&parsed).contains("///"), "{name}");
        assert!(
            !format!("{parsed:?}").contains("documentation: Some"),
            "{name}"
        );
    }
}
