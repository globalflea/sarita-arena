// Copyright (c) 2026 the Sarita project authors

//! Ported from Swift `CoverageTests` (without the contract part, stage 12): rules fired and never fired, states,
//! transitions, unhandled inputs; merging sums. Counted from what the mocks did, not from frames they recorded.

mod common;

use std::collections::BTreeMap;

use common::bench::Bench;
use common::runs::ms;

fn counts(pairs: &[(&str, u64)]) -> BTreeMap<String, u64> {
    pairs.iter().map(|(k, n)| ((*k).to_owned(), *n)).collect()
}

#[test]
fn rules_states_transitions_and_unhandled_inputs_are_counted_per_template_and_merging_sums() {
    let bench = Bench::new();
    bench.write(
        "gw.grl",
        r#"rule Store { when state == "Idle" && request.method == "POST" then Respond(202, { "job": "J" }, 0); state = "Moving"; StartTimer("t", 10); Complete(); }
        rule Busy { when state == "Moving" && request.method == "POST" then Respond(409, { "error": "busy" }, 0); Complete(); }
        rule Done { when timer.name == "t" then state = "Idle"; Complete(); }
        rule Never { when event.type == "NEVER" then Complete(); }
        rule Fake { when event.type == "FAKE" then Record("RULE_FIRED", { "rule": "Never" }); Record("UNHANDLED_INPUT", {}); Complete(); }"#,
    );
    let outcome = bench.run(
        r#"scenario "S" {
            topology { node Hub: "uut"; mock D[1..2]: "gw.grl"; }
            rule Go { at 10ms then
                emit Hub -> D1: "POST" path "/devices/1/store" payload { "id": "J1", "bay": 1 };
                emit Hub -> D2: "PUT" path "/x";
                emit Hub -> D2: "FAKE";
            }
        }"#,
        42,
        ms(1000),
    );
    let coverage = &outcome.coverage;
    let d = &coverage.mocks["D"];
    assert_eq!(
        d.rules,
        counts(&[
            ("Store", 1),
            ("Busy", 0),
            ("Done", 1),
            ("Never", 0),
            ("Fake", 1)
        ])
    );
    assert_eq!(d.never_fired(), ["Busy", "Never"]);
    // The initial Idle once per instance, back to Idle once.
    assert_eq!(d.states, counts(&[("Idle", 3), ("Moving", 1)]));
    assert_eq!(
        d.transitions,
        counts(&[("Idle -> Moving", 1), ("Moving -> Idle", 1)])
    );
    // The PUT only: frames the mock records itself with Arena's frame names do not count.
    assert_eq!(d.unhandled, 1);
    assert!(
        coverage
            .text()
            .contains("rules 3/5 fired · never: Busy, Never"),
        "{}",
        coverage.text()
    );
    assert!(
        coverage
            .text()
            .contains("transitions: Idle -> Moving ×1, Moving -> Idle ×1")
    );

    let mut twice = coverage.clone();
    twice.merge(coverage);
    assert_eq!(twice.mocks["D"].rules["Store"], 2);
    assert_eq!(twice.mocks["D"].transitions["Idle -> Moving"], 2);
    assert_eq!(twice.mocks["D"].unhandled, 2);
    let json = coverage.to_json();
    assert_eq!(json["mocks"]["D"]["rules"]["Store"], 1);
    assert_eq!(json["mocks"]["D"]["unhandled"], 1);
}

#[test]
fn a_template_that_failed_to_load_has_no_coverage() {
    let bench = Bench::new();
    let outcome = bench.run(
        r#"scenario "S" { topology { node Hub: "uut"; mock Gone: "missing.grl"; } }"#,
        42,
        ms(10),
    );
    assert!(outcome.coverage.mocks.is_empty());
}
