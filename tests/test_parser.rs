// Copyright (c) 2026 the Sarita project authors

//! The parser: the Swift parser, expectation, fault and mock tests, and where syntax errors point.

use sarita_arena::lang::ast::{
    Action, ChaosFault, DeviceTarget, Direction, Endpoint, ExpectCount, Expectation, MessageFault,
    MessageFaultKind, MockRange, NodePattern,
};
use sarita_arena::lang::{Duration, Scenario, SourcePath, Trigger, parse_scenario};

fn parse(source: &str) -> Scenario {
    parse_scenario(source, "m.arena").unwrap_or_else(|e| panic!("{e}"))
}

fn secs(s: u64) -> Duration {
    Duration::from_secs(s).expect("in range")
}

#[test]
fn a_full_scenario_parses_into_its_parts() {
    let ast = parse(
        r#"scenario "TestCluster" {
            description: "A test cluster scenario";
            topology { node Client: "client"; node Node1: "replica"; link Client <-> Node1; }
            barrier "ready" requires [Node1] timeout 2s;
            rule InitRule "Initial bootstrap" agenda "Init" salience 100 {
                when Arena.Time == 0ms
                then
                    scene "Bootstrapping";
                    emit Client -> Node1: "PING" payload "hello";
                    share { "status": "ok" } to [Coordinator];
                    arrive Node1 at "ready";
            }
            invariants { always not (Event.Type == "ERROR"); }
        }"#,
    );
    assert_eq!(ast.name, "TestCluster");
    assert_eq!(ast.description, "A test cluster scenario");
    assert_eq!(ast.topology.nodes.len(), 2);
    assert_eq!(ast.topology.links.len(), 1);
    assert_eq!(ast.barriers[0].name, "ready");
    assert_eq!(ast.barriers[0].timeout, secs(2));
    assert_eq!(ast.rules[0].name, "InitRule");
    assert_eq!(ast.rules[0].agenda, "Init");
    assert_eq!(ast.rules[0].salience, 100);
    assert_eq!(ast.rules[0].actions.len(), 4);
    assert_eq!(ast.invariants.len(), 1);
    let rule_location = ast
        .source_map
        .get(&SourcePath::rule(None, "InitRule"))
        .expect("recorded");
    assert_eq!((rule_location.line, rule_location.column), (5, 13));
    let action = ast
        .source_map
        .get(&SourcePath::action(None, "InitRule", vec![1]))
        .expect("recorded");
    assert_eq!((action.line, action.column), (9, 21));
}

#[test]
fn rules_inside_roles_get_role_paths_and_after_blocks_nest() {
    let ast = parse(
        "role Sensor { rule Seen { when true then after 5ms { log \"a\"; after 1ms { log \"b\"; } } } }\n\
         rule Tick salience -3 { every 10ms when Arena.Time > 0 then log \"t\"; }",
    );
    assert!(ast.is_fragment());
    let nested = SourcePath::action(Some("Sensor"), "Seen", vec![0, 1, 0]);
    assert_eq!(
        nested.to_string(),
        "role:Sensor/rule:Seen/then/0/after/1/after/0"
    );
    assert_eq!(ast.source_map.get(&nested).map(|l| l.column), Some(75));
    assert_eq!(ast.rules[0].salience, -3);
    assert!(matches!(
        ast.rules[0].trigger,
        Trigger::Every { guard: Some(_), .. }
    ));
}

#[test]
fn every_fault_parses() {
    let ast = parse(
        r#"scenario "S" { topology { node Hub: "uut"; mock D[1..2]: "d.grl"; } rule R { at 1ms then
            chaos drop to D2 rate 0.1 for 5s;
            chaos duplicate from D[*] rate 0.05 for 30s;
            chaos status from D1 code 500 for 1s;
            chaos fault tagged area: "Aisle3" code "ESTOP" for 1m;
            chaos drop on D1 rate 0.5 for 1s;
        } }"#,
    );
    let faults: Vec<&ChaosFault> = ast.rules[0]
        .actions
        .iter()
        .filter_map(|a| {
            if let Action::Chaos(f) = a {
                Some(f)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        faults[0],
        &ChaosFault::Message(MessageFault {
            kind: MessageFaultKind::Drop { rate: 0.1 },
            direction: Direction::To,
            target: Endpoint::Node("D2".into()),
            duration: secs(5),
        })
    );
    assert!(
        matches!(faults[1], ChaosFault::Message(MessageFault { target: Endpoint::Template(t), .. }) if t == "D")
    );
    assert!(
        matches!(faults[2], ChaosFault::Message(MessageFault { kind: MessageFaultKind::Status { code: 500, rate }, .. }) if *rate == 1.0)
    );
    assert_eq!(
        faults[3],
        &ChaosFault::Device {
            target: DeviceTarget::Tagged {
                key: "area".into(),
                value: "Aisle3".into()
            },
            code: "ESTOP".into(),
            duration: secs(60),
        }
    );
    assert_eq!(
        faults[4],
        &ChaosFault::Drop {
            target: "D1".into(),
            rate: 0.5,
            duration: secs(1)
        }
    );
}

#[test]
fn expectations_parse_with_their_counts_and_short_forms() {
    let ast = parse(
        r#"scenario "S" { topology { node Hub: "x"; mock D[1..2]: "d.grl"; } rule R { at 0ms then
            emit Hub -> D1: "POST" path "/a" as call;
            expect delivery Hub -> D[*]: POST "/a/{id}" where body.n > 1 then * -> Hub: "OK" within 2s;
            require no delivery D1 -> Hub: "BAD" atMost 0 within 1s else fail "never";
            expect response call.status == 201;
        } }"#,
    );
    let actions = &ast.rules[0].actions;
    let Action::Expect {
        expectation:
            Expectation::Delivery {
                patterns,
                count,
                within,
                negated,
                ..
            },
        hard: false,
        ..
    } = &actions[1]
    else {
        panic!("{:?}", actions[1]);
    };
    assert_eq!(
        patterns[0].target,
        NodePattern::Endpoint(Endpoint::Template("D".into()))
    );
    assert_eq!(patterns[0].message.as_deref(), Some("POST"));
    assert_eq!(patterns[0].path.as_deref(), Some("/a/{id}"));
    assert_eq!(patterns[1].source, NodePattern::Any);
    assert_eq!(
        (count, within, negated),
        (&ExpectCount::AtLeast(1), &Some(secs(2)), &false)
    );
    assert!(
        matches!(&actions[2], Action::Expect { hard: true, label: Some(l), expectation: Expectation::Delivery { negated: true, count: ExpectCount::AtMost(0), .. }, .. } if l == "never")
    );
    assert!(
        matches!(&actions[3], Action::Expect { expectation: Expectation::Response { exchange, checks, within: None }, .. } if exchange == "call" && checks.len() == 1)
    );
}

#[test]
fn mock_templates_declare_instances_and_properties() {
    let ast = parse(
        "scenario \"S\" {\n    topology {\n        node Hub: \"uut\";\n        mock Dev[1..3]: \"dev.grl\" [initialState: \"Off\", facts: \"dev.json\", unhandledStatus: 503];\n        mock Ctl: \"ctl.grl\";\n        link Hub <-> Dev[*] [latency: 3ms];\n    }\n}",
    );
    let dev = &ast.topology.mocks[0];
    assert_eq!(dev.range, Some(MockRange { first: 1, last: 3 }));
    assert_eq!(
        (
            dev.initial_state(),
            dev.facts_file(),
            dev.unhandled_status()
        ),
        ("Off", Some("dev.json"), 503)
    );
    let names: Vec<String> = dev.instances().into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["Dev1", "Dev2", "Dev3"]);
    let ctl = &ast.topology.mocks[1];
    assert_eq!(
        (ctl.initial_state(), ctl.unhandled_status(), ctl.instances()),
        ("Idle", 501, vec![("Ctl".into(), 1)])
    );
    assert_eq!(
        ast.source_map
            .get(&SourcePath::Mock("Dev".into()))
            .map(|l| l.line),
        Some(4)
    );
    assert_eq!(ast.topology.links[0].b, Endpoint::Template("Dev".into()));
}

#[test]
fn links_keep_whether_loss_was_written() {
    let ast = parse(
        r#"topology { node A: "a"; node B: "b"; link A <-> B [loss: 0.01]; link B <-> A [dropRate: 1]; link A <-> A; }"#,
    );
    let losses: Vec<Option<f64>> = ast.topology.links.iter().map(|l| l.loss).collect();
    assert_eq!(losses, [Some(0.01), Some(1.0), None]);
    assert_eq!(ast.topology.links[2].drop_rate(), 0.0);
}
