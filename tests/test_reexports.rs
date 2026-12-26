// Copyright (c) 2026 the Sarita project authors

//! A program using the core needs no other dependency: every type of a sibling crate that appears in
//! the core's public interface (the rustdoc of `sarita_arena` linking into
//! `sarita_sim`, `sarita_stream`, `sarita_core` or `sarita_arena_js`) is named here through
//! `sarita_arena` alone, and a scenario runs with the command line's generator, as chapter 23 shows.

#[path = "common/needs.rs"]
mod needs;

use std::path::Path;

use needs::{GUIDE, needs};
use sarita_arena::contract::{Dialect, SchemaValidator, ValidatorError};
use sarita_arena::explore::{
    Counterexample, ExplorationReport, ExplorationStrategy, ExplorerError, Progress, Scenario,
    ScenarioRun,
};
use sarita_arena::lang::{ImportResolver, analyze};
use sarita_arena::mock::{FactValue, KnowledgeBase, ScriptExports};
use sarita_arena::plan::{LinkProperties, Routing, VirtualMesh, compile};
use sarita_arena::run::{
    ChoiceError, ChoiceOracle, RunError, RunOptions, RunOutcome, Runner, Xoshiro256StarStar,
};
use sarita_arena::{SimError, VirtualTime};

/// The name of `T`, so that each type is used.
fn named<T: ?Sized>() -> &'static str {
    std::any::type_name::<T>()
}

#[test]
fn every_foreign_type_of_the_public_interface_is_named_through_the_core() {
    let names = [
        named::<Dialect>(),
        named::<SchemaValidator>(),
        named::<ValidatorError>(),
        named::<Counterexample>(),
        named::<ExplorationReport>(),
        named::<ExplorationStrategy>(),
        named::<ExplorerError<RunError>>(),
        named::<Progress>(),
        named::<dyn Scenario<Output = (), Error = RunError>>(),
        named::<ScenarioRun<RunOutcome>>(),
        named::<FactValue>(),
        named::<KnowledgeBase>(),
        named::<ScriptExports>(),
        named::<LinkProperties>(),
        named::<Routing>(),
        named::<VirtualMesh>(),
        named::<ChoiceError>(),
        named::<dyn ChoiceOracle>(),
        named::<Xoshiro256StarStar>(),
        named::<SimError>(),
        named::<VirtualTime>(),
    ];
    assert!(names.iter().all(|name| !name.is_empty()));
}

#[test]
fn a_scenario_runs_with_the_core_alone_as_in_chapter_23() {
    if !needs(GUIDE) {
        return;
    }
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("Docs/UserGuide/examples/ex02_ping_pong_broken.arena");
    let folder = file.parent().unwrap().to_path_buf();
    let scenario = ImportResolver::new(vec![folder])
        .resolve_file(&file)
        .unwrap();
    analyze(&scenario).unwrap();
    let plan = compile(&scenario).unwrap();
    let options = RunOptions {
        max_duration: VirtualTime::from_ticks(10_000_000_000),
        ..RunOptions::default()
    };
    let mut oracle = Xoshiro256StarStar::new(options.seed);
    let outcome = Runner::new(&plan, options).run(&mut oracle).unwrap();
    assert!(!outcome.report.is_success);
    assert_eq!(outcome.frames.len(), 3);
}
