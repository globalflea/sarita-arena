// Copyright (c) 2026 the Sarita project authors

//! A scenario against real nodes in real time (Swift `LiveRunner`): bind the listeners → resolve the environment
//! → start the listeners and MQTT clients → launch the UUTs and wait for `ready` → `reset` → run → answer what
//! still waits → stop what Arena started and close the listeners. Scenario times (`at 1s`, `within 2s`) are wall
//! clock time from the start of the run. A seed does not reproduce a live run: ordering is recorded, timing is
//! approximate.

use std::collections::{BTreeMap, BTreeSet};

use sarita_arena::VirtualTime;
use sarita_arena::contract::ApiContract;
use sarita_arena::plan::Plan;
use sarita_arena::run::{RunOptions, RunOutcome, Runner};
use sarita_sim::Xoshiro256StarStar;

use crate::LiveError;
use crate::bridge::{Command, RealNode};
use crate::clock::WallClock;
use crate::env::{EnvironmentFile, LivePlan, NodeRole, resolve, resolve_with};
use crate::faults::LiveFaults;
use crate::runtime::LiveRuntime;
use crate::session::{RunInfo, Session};
use crate::sockets::ReservedPorts;
use crate::uuts::LiveUuts;

/// The settings of one live run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveSettings {
    /// Labels failures and seeds the mocks' draws (it does not reproduce a live run).
    pub seed: u64,
    /// The run ends this long after it started.
    pub max_duration: VirtualTime,
}

/// The process environment, for `${NAME}`.
pub fn process_environment() -> BTreeMap<String, String> {
    std::env::vars().collect()
}

/// Runs `plan` against the environment of `file`. With `shared` (a suite), the real nodes are already running:
/// they are only attached and reset, and left running. Without, they are launched after the listeners are up and
/// stopped at the end. Every path, errors included, ends with the listeners closed and nothing Arena started left
/// running.
pub fn run_live(
    runtime: &LiveRuntime,
    plan: &Plan,
    file: &EnvironmentFile,
    settings: LiveSettings,
    shared: Option<&mut LiveUuts>,
    reserved: &ReservedPorts,
    say: &mut dyn FnMut(&str),
) -> Result<RunOutcome, LiveError> {
    let process_env = process_environment();
    // Everything that can be wrong with the environment is reported before anything is bound or started.
    let draft = resolve(file, plan, &process_env, &reserved.ports())?;
    crate::env::check_process_actions(plan, &draft.uuts)?;
    crate::actions::resolve_actions(plan, file, &draft, &process_env)?;
    let tolerance = file.tolerance()?;
    let contracts = file.contracts()?;
    let sockets = reserved.bind(&draft)?;
    let bound = sockets.ports.clone();
    let mut live = resolve(file, plan, &process_env, &bound)?;
    for line in sockets.reachable(&live) {
        say(&format!("   • {line}"));
    }
    let launch = shared.is_none();
    if launch {
        mark_awaited(&mut live);
    }
    // Adapters first: `${Node.url}` of a node behind one is the address it gave in `Ready`.
    let mut session = Session::new();
    let run = RunInfo {
        scenario: plan.name.clone(),
        seed: settings.seed,
        tolerance_us: tolerance.as_micros(),
    };
    let addresses = session.start_adapters(runtime, &live, &run, say)?;
    let live = if live.adapters.is_empty() {
        live
    } else {
        match resolve_with(file, plan, &process_env, &bound, Some(&addresses)) {
            Ok(mut live) => {
                if launch {
                    mark_awaited(&mut live);
                }
                live
            }
            Err(error) => {
                session.finish(runtime, say);
                return Err(error);
            }
        }
    };
    session.start(runtime, &live, sockets, settings.seed, say)?;
    let mut own;
    let uuts = match shared {
        Some(uuts) => uuts,
        None => match LiveUuts::new(live.uuts.clone(), runtime) {
            Ok(uuts) => {
                own = uuts;
                &mut own
            }
            Err(error) => {
                session.finish(runtime, say);
                return Err(error);
            }
        },
    };
    uuts.attach(Some(session.inbox()));
    // The run borrows the clock, so that its inbox still collects what is said while everything is stopped.
    let mut clock = session.clock(runtime);
    let resolved = crate::actions::resolve_actions(plan, file, &live, &process_env);
    let outcome = execute(
        runtime,
        plan,
        (&live, resolved),
        &contracts,
        tolerance,
        settings,
        &mut session,
        uuts,
        clock.as_mut(),
        launch,
        say,
    );
    session.finish_exchanges(runtime, say);
    if launch {
        uuts.stop(runtime);
    }
    uuts.attach(None);
    session.finish(runtime, say);
    let mut outcome = outcome?;
    if let Some(clock) = clock.as_mut() {
        crate::run_end::record_after_the_end(&mut outcome, clock);
    }
    crate::run_end::say_exits(&outcome, say);
    Ok(outcome)
}

/// In a single run Arena starts the uuts' processes after the adapters said `Ready`: a real node behind an adapter
/// that Arena starts is `awaited` (asked with `AwaitNode`, and reset after that).
fn mark_awaited(plan: &mut LivePlan) {
    let started: BTreeSet<String> = plan
        .uuts
        .iter()
        .filter(|u| u.start.is_some())
        .map(|u| u.name.clone())
        .collect();
    for node in plan.adapters.iter_mut().flat_map(|a| a.nodes.iter_mut()) {
        node.awaited = node.role == NodeRole::Real && started.contains(&node.name);
    }
}

#[allow(clippy::too_many_arguments)]
fn execute(
    runtime: &LiveRuntime,
    plan: &Plan,
    (live, resolved): (&LivePlan, Result<crate::actions::Resolved, LiveError>),
    contracts: &BTreeMap<String, ApiContract>,
    tolerance: VirtualTime,
    settings: LiveSettings,
    session: &mut Session,
    uuts: &mut LiveUuts,
    clock: Option<&mut WallClock>,
    launch: bool,
    say: &mut dyn FnMut(&str),
) -> Result<RunOutcome, LiveError> {
    if launch {
        uuts.launch_with(runtime, Some(&session.bridge()), say)?;
    } else {
        uuts.restore(runtime, say)?;
    }
    uuts.reset(runtime)?;
    let Some(clock) = clock else {
        return Err(LiveError::Runtime(
            "the run's clock was already taken".into(),
        ));
    };
    let bridge = session.bridge();
    bridge.send(Command::Begin);
    let options = RunOptions {
        seed: settings.seed,
        max_duration: settings.max_duration,
        deadline_tolerance: tolerance,
        ..RunOptions::default()
    };
    let resolved = resolved?;
    let mut actions =
        crate::actions::LiveActions::new(runtime, session.inbox(), resolved, live.uuts.clone());
    let keepers = uuts.lend(runtime, session.inbox(), bridge.clone());
    let faults = LiveFaults::new(&plan.mocks, bridge.clone()).with_processes(keepers.senders());
    let mut runner = Runner::new(plan, options)
        .with_time_source(clock)
        .with_fault_hooks(faults)
        .with_action_runner(&mut actions);
    for node in live.real_nodes() {
        let real = RealNode {
            name: node.clone(),
            bridge: bridge.clone(),
            answers: live.answers_messages(&node),
        };
        runner = runner.with_behaviour(node, real);
    }
    for (node, contract) in contracts {
        runner = runner.with_contract(node.clone(), contract);
    }
    let mut oracle = Xoshiro256StarStar::new(settings.seed);
    let outcome = runner
        .run(&mut oracle)
        .map_err(|e| LiveError::Runtime(e.to_string()));
    actions.finish(runtime);
    uuts.take_back(runtime, keepers);
    outcome
}
