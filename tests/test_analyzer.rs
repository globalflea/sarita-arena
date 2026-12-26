// Copyright (c) 2026 the Sarita project authors

//! The analyzer: the Swift semantic and shared-read tests, and the errors Rust adds for expressions that can
//! never be right.

use sarita_arena::lang::{
    AnalysisErrorKind, Scenario, SourcePath, Warning, WarningKind, analyze, check_semantics,
    parse_scenario,
};

fn parse(source: &str) -> Scenario {
    parse_scenario(source, "a.arena").unwrap_or_else(|e| panic!("{e}"))
}

fn errors(source: &str) -> Vec<AnalysisErrorKind> {
    check_semantics(&parse(source))
        .into_iter()
        .map(|e| e.kind)
        .collect()
}

fn warnings(source: &str) -> Vec<Warning> {
    analyze(&parse(source)).unwrap_or_else(|e| panic!("{e}"))
}

fn names(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

const ROLE: &str = r#"role Thermometer { rule Report { when Event.Type == "READ" then share { "celsius": 21 } to [Coordinator]; } }"#;

#[test]
fn references_must_resolve() {
    assert_eq!(
        errors(
            r#"scenario "S" { topology { node A: "x"; } rule R { at 0ms then expect response nope.status == 1; } }"#
        ),
        [AnalysisErrorKind::UndefinedExchange("nope".into())]
    );
    assert_eq!(
        errors(
            r#"scenario "S" { topology { node A: "x"; } rule R { at 0ms then expect delivery A -> Ghost; } }"#
        ),
        [AnalysisErrorKind::UndefinedNode("Ghost".into())]
    );
    assert_eq!(
        errors(
            r#"scenario "S" { topology { node Hub: "uut"; } rule R { at 1ms then chaos disconnect Nope for 1s; } }"#
        ),
        [AnalysisErrorKind::UndefinedNode("Nope".into())]
    );
    assert_eq!(
        errors(r#"scenario "S" { topology { node Hub: "x"; link Hub <-> Nope[*]; } }"#),
        [AnalysisErrorKind::UndefinedNode("Nope[*]".into())]
    );
    assert_eq!(
        errors(
            r#"topology { node A: "a"; cast B plays Missing; } barrier "b" requires [A, Z] timeout 1s; barrier "e" requires [] timeout 1s; rule R { when true then arrive A at "nope"; } "#
        ),
        [
            AnalysisErrorKind::UndefinedRole {
                role: "Missing".into(),
                actor: "B".into()
            },
            AnalysisErrorKind::InvalidBarrierParticipant {
                participant: "Z".into(),
                barrier: "b".into()
            },
            AnalysisErrorKind::EmptyBarrier("e".into()),
            AnalysisErrorKind::UndefinedBarrier {
                barrier: "nope".into(),
                actor: "A".into()
            },
        ]
    );
}

#[test]
fn mock_instances_are_nodes_and_may_not_clash() {
    let ok = r#"scenario "S" {
        topology { node Hub: "uut"; mock Dev[1..2]: "d.grl"; link Hub <-> Dev[*]; }
        barrier "b" requires [Dev1, Dev2] timeout 1s;
        rule R { at 0ms then emit Hub -> Dev2: "PING"; chaos stall to Dev[*] delay 1ms for 1s; }
    }"#;
    assert_eq!(errors(ok), []);
    assert_eq!(
        errors(r#"scenario "S" { topology { node Dev1: "x"; mock Dev[1..2]: "d.grl"; } }"#),
        [AnalysisErrorKind::DuplicateNodeName("Dev1".into())]
    );
    let clash = check_semantics(&parse("topology {\n  mock Coordinator: \"c.grl\";\n}"));
    assert_eq!(
        clash[0].kind,
        AnalysisErrorKind::DuplicateNodeName("Coordinator".into())
    );
    assert_eq!(clash[0].location.as_ref().map(|l| l.line), Some(2));
}

#[test]
fn names_may_not_be_declared_twice() {
    assert_eq!(
        errors(
            r#"topology { node A: "a"; node A: "a"; node Coordinator: "c"; } role P { rule X { when true then log "1"; } rule X { when true then log "2"; } } role P { } rule R { when true then log "x"; } rule R { when true then emit A -> A: "M" as e; after 1ms { emit A -> A: "M" as e; } }"#
        ),
        [
            AnalysisErrorKind::DuplicateNodeName("A".into()),
            AnalysisErrorKind::DuplicateRule("P.X".into()),
            AnalysisErrorKind::DuplicateRole("P".into()),
            AnalysisErrorKind::DuplicateRule("R".into()),
            AnalysisErrorKind::DuplicateExchange("e".into()),
        ]
    );
}

#[test]
fn errors_inside_after_blocks_carry_the_nested_action_location() {
    let found = check_semantics(&parse(
        "rule R {\n  at 0ms then\n    after 1ms {\n      emit X -> Y: \"M\";\n    }\n}",
    ));
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].kind, AnalysisErrorKind::UndefinedNode("X".into()));
    assert_eq!(
        found[0].location.as_ref().map(|l| (l.line, l.column)),
        Some((4, 7))
    );
}

#[test]
fn expressions_that_can_never_be_right_are_errors() {
    let found = check_semantics(&parse(
        "rule R {\n  when max(1, 2) > 0 && x is strng\n  then assert(math.abs() == 1 && MATH.ABS(-1) == 1); expect delivery * -> *: X where body matches \"(\";\n}\ninvariants { always len(x) == 0; }\nbarrier \"b\" requires [Coordinator] timeout 1s { validate: y is thing; };",
    ));
    let kinds: Vec<_> = found.iter().map(|e| e.kind.clone()).collect();
    assert_eq!(kinds.len(), 6, "{kinds:?}");
    assert_eq!(kinds[0], AnalysisErrorKind::UnknownFunction("max".into()));
    assert_eq!(kinds[1], AnalysisErrorKind::UnknownType("strng".into()));
    assert_eq!(
        kinds[2],
        AnalysisErrorKind::WrongArgumentCount {
            name: "math.abs".into(),
            expected: 1,
            found: 0
        }
    );
    assert!(
        matches!(&kinds[3], AnalysisErrorKind::InvalidPattern { pattern, .. } if pattern == "(")
    );
    assert_eq!(kinds[4], AnalysisErrorKind::UnknownType("thing".into()));
    assert_eq!(kinds[5], AnalysisErrorKind::UnknownFunction("len".into()));
    assert_eq!(found[0].location.as_ref().map(|l| l.line), Some(1));
    assert_eq!(found[2].location.as_ref().map(|l| l.line), Some(3));
    assert_eq!(found[5].location.as_ref().map(|l| l.line), Some(5));
}

#[test]
fn reading_the_node_named_after_to_warns_where_the_value_went() {
    let found = warnings(
        "scenario \"S\" {\n    topology { node Hub: \"hub\"; }\n    rule Ask { at 0ms then share { \"asked\": true } to [Hub]; }\n    rule Check { at 10ms then assert(Shared[\"Hub\"].asked == true, \"x\"); }\n}",
    );
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].kind,
        WarningKind::SharedNodeNeverWritten {
            node: "Hub".into(),
            writers: names(&["Coordinator"]),
            stored_under: names(&["Coordinator"])
        }
    );
    assert_eq!(found[0].path, SourcePath::rule(None, "Check"));
    assert_eq!(found[0].location.as_ref().map(|l| l.line), Some(4));
    assert_eq!(
        found[0].to_string(),
        "a.arena:4:5: warning: Shared[\"Hub\"] is read in rule:Check, but nothing is ever shared under Hub. 'share … to [Hub]' stores under the node running the rule, not under Hub: read Shared[\"Coordinator\"]."
    );
}

#[test]
fn reads_of_the_right_sections_do_not_warn() {
    let source = format!(
        "{ROLE}\nscenario \"S\" {{ topology {{ node Hub: \"hub\"; cast Sensor plays Thermometer; }}\n rule Ask {{ at 0ms then share {{ \"asked\": true }} to [Coordinator]; emit Hub -> Sensor: \"READ\"; }}\n rule Check {{ when Shared[\"Coordinator\"].asked == true && Shared.Sensor.celsius == 21 then log \"ok\"; }}\n invariants {{ always Shared[\"Coordinator\"].asked != false; }} }}"
    );
    assert_eq!(warnings(&source), []);
}

#[test]
fn a_roles_name_is_not_a_node() {
    let source = format!(
        "{ROLE}\nscenario \"S\" {{ topology {{ cast Sensor plays Thermometer; }} rule Check {{ at 10ms then expect that Shared[\"Thermometer\"].celsius == 21; }} }}"
    );
    let found = warnings(&source);
    assert_eq!(
        found.iter().map(|w| w.kind.clone()).collect::<Vec<_>>(),
        [WarningKind::SharedNodeNeverWritten {
            node: "Thermometer".into(),
            writers: names(&["Sensor"]),
            stored_under: vec![]
        }]
    );
    assert!(found[0].to_string().ends_with("(values are shared only under Sensor). A share is stored under the node running the rule: Coordinator for scenario rules, the cast node for role rules."));
}

#[test]
fn a_key_no_literal_share_writes_is_reported_and_computed_payloads_are_not_guessed_at() {
    let typo = warnings(
        r#"scenario "S" { topology { node A: "a"; } rule Count { every 10ms then share { "count": 1 } to [Coordinator]; } invariants { always Shared["Coordinator"].cout < 5; } }"#,
    );
    assert_eq!(
        typo.iter().map(|w| w.kind.clone()).collect::<Vec<_>>(),
        [WarningKind::SharedKeyNeverWritten {
            node: "Coordinator".into(),
            key: "cout".into(),
            written: names(&["count"])
        }]
    );
    assert!(typo[0].path.to_string().starts_with("invariant:"));
    let computed = warnings(
        r#"scenario "S" { topology { node A: "a"; } rule Copy { when Event.Type == "X" then share Event.Data to [Coordinator]; } rule Check { at 10ms then assert(Shared["Coordinator"].anything == null, "x"); } }"#,
    );
    assert_eq!(computed, []);
}

#[test]
fn reads_nested_in_after_blocks_payloads_checks_and_where_conditions_are_found() {
    let found = warnings(
        r#"scenario "S" { topology { node A: "a"; node B: "b"; } rule R { at 0ms then after 5ms { emit A -> B: "GO" payload { "n": Shared["B"].n }; } } }"#,
    );
    assert_eq!(
        found.iter().map(|w| w.kind.clone()).collect::<Vec<_>>(),
        [WarningKind::SharedNodeNeverWritten {
            node: "B".into(),
            writers: vec![],
            stored_under: vec![]
        }]
    );
    assert!(found[0].to_string().contains("(no rule shares anything)"));
    // Swift does not look at `where` conditions; they see the blackboard too.
    let found = warnings(
        r#"scenario "S" { topology { node A: "a"; } rule R { at 0ms then expect delivery A -> A where Shared.A.x == 1; } }"#,
    );
    assert_eq!(found.len(), 1);
}
