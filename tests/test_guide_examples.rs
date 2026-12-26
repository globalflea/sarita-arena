// Copyright (c) 2026 the Sarita project authors

//! The User Guide's runnable examples behave as their `expect:` header says (as the guide's `run-all.sh` checks
//! for the command-line tool), JavaScript and contract examples included, and every other scenario of the corpus
//! runs twice with the same outcome.

mod common;

use std::path::Path;

use common::needs::{GUIDE, needs, whole_corpus};
use common::runs::{ms, run_plan, summaries};
use sarita_arena::lang::{ImportResolver, Scenario, analyze};
use sarita_arena::plan::compile;

fn load(relative: &Path) -> Option<Scenario> {
    let file = common::corpus_root().join(relative);
    let folder = file.parent()?.to_path_buf();
    ImportResolver::new(vec![folder]).resolve_file(&file).ok()
}

#[test]
fn the_guide_examples_pass_or_fail_as_their_headers_say() {
    if !needs(GUIDE) {
        return;
    }
    let mut checked = Vec::new();
    for relative in common::corpus() {
        let Some(name) = relative.to_str() else {
            continue;
        };
        if !name.starts_with("Docs/UserGuide/examples/ex") {
            continue;
        }
        let text = common::read(&relative);
        let want = text
            .split("expect: ")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap_or("");
        let scenario = load(&relative).expect("load");
        assert!(analyze(&scenario).is_ok(), "{name} does not load");
        let Ok(plan) = compile(&scenario);
        let report = run_plan(&plan, ms(10_000)).report;
        let got = if report.is_success { "pass" } else { "fail" };
        assert_eq!(
            got,
            want.trim_end_matches(['.', ',', ';']),
            "{name}: {:?}",
            summaries(&report)
        );
        checked.push(name.to_owned());
    }
    // Every example runs, ex10 and ex11 (JavaScript), ex12 (a contract), ex17 (a mock's own requests) and ex18 (named
    // deliveries) included.
    assert_eq!(checked.len(), 19, "{checked:?}");
}

#[test]
fn every_scenario_of_the_corpus_runs_the_same_twice() {
    let mut ran = 0;
    for relative in common::corpus() {
        let text = common::read(&relative);
        if !text.contains("scenario \"") {
            continue;
        }
        let Some(scenario) = load(&relative) else {
            continue;
        };
        if scenario.is_fragment() || analyze(&scenario).is_err() {
            continue;
        }
        let Ok(plan) = compile(&scenario);
        let first = run_plan(&plan, ms(10_000));
        assert_eq!(first, run_plan(&plan, ms(10_000)), "{}", relative.display());
        ran += 1;
    }
    let least = if whole_corpus() { 35 } else { 8 };
    assert!(ran >= least, "{ran}");
}
