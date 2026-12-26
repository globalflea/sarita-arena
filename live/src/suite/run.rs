// Copyright (c) 2026 the Sarita project authors

//! Running a suite: hooks, the shared UUTs, every scenario with its retries.

use std::path::{Path, PathBuf};

use sarita_arena::VirtualTime;
use sarita_arena::lang::ast::{Hook, HookPhase};
use sarita_arena::lang::{ImportResolver, analyze};
use sarita_arena::plan::compile;
use sarita_arena::report::Report;
use sarita_arena::run::{RunOptions, Runner};
use sarita_sim::Xoshiro256StarStar;

use super::hooks::HookRunner;
use super::paths::{absolute, check_inside, file_name, relative};
use super::{SuiteEntry, SuiteError, SuiteFile, SuiteOptions, SuiteResult, files};
use crate::LiveError;
use crate::env::{EnvironmentFile, normalized, resolve_uuts};
use crate::runner::{LiveSettings, process_environment, run_live};
use crate::runtime::LiveRuntime;
use crate::sockets::ReservedPorts;
use crate::uuts::LiveUuts;

struct Settings {
    retries: u32,
    max_duration: VirtualTime,
    seed: u64,
}

/// Runs `file`. An error is a suite that cannot start (missing files, a bad environment, shell hooks outside the
/// project, `http` hooks in a build without HTTP); failing hooks and scenarios are in the result. The UUTs Arena started are stopped on every path.
pub fn run_suite(
    file: &SuiteFile,
    options: &SuiteOptions,
    runtime: &LiveRuntime,
    say: &mut dyn FnMut(&str),
) -> Result<SuiteResult, SuiteError> {
    let suite = &file.suite;
    if !cfg!(feature = "http")
        && let Some(hook) = suite
            .hooks
            .values()
            .flatten()
            .find(|h| matches!(h, Hook::Http { .. }))
    {
        return Err(SuiteError::Live(LiveError::NotInBuild {
            subject: format!("{}: an http hook", hook.location()),
            protocol: "HTTP",
            feature: "http",
        }));
    }
    let base = normalized(&absolute(&file.base));
    if suite.has_shell_hooks() {
        check_inside(&base, &options.project_root, &file.path)?;
    }
    if suite.scenarios.is_empty() {
        return Err(SuiteError::NoScenarios(suite.name.clone()));
    }
    let scenario_files = files::expand(&suite.scenarios, &base)?;
    let environment = match &suite.environment {
        Some(path) => {
            let mut environment = EnvironmentFile::load(&normalized(&base.join(path)))?;
            environment.protocols.clone_from(&options.protocols);
            Some(environment)
        }
        None => None,
    };
    let reserved = match &environment {
        Some(env) => ReservedPorts::reserve(env)?,
        None => ReservedPorts::default(),
    };
    let mut uuts = match &environment {
        Some(env) => {
            let specs = resolve_uuts(env, &process_environment(), &reserved.ports())?;
            Some(LiveUuts::new(specs, runtime)?)
        }
        None => None,
    };
    let settings = Settings {
        retries: options
            .retries
            .unwrap_or_else(|| u32::from(suite.retries.unwrap_or(0))),
        max_duration: options.max_duration.unwrap_or_else(|| {
            suite
                .timeout
                .map_or(VirtualTime::from_ticks(10_000_000_000), |d| {
                    d.to_virtual_time()
                })
        }),
        seed: options.seed.or(suite.seed).unwrap_or(42),
    };
    let mut hooks = HookRunner {
        directory: base.clone(),
        timeout: std::time::Duration::from_micros(suite.hook_timeout.as_micros()),
        runtime,
        interrupts: runtime.interrupts(),
        groups: Vec::new(),
    };
    let mut result = SuiteResult {
        name: suite.name.clone(),
        entries: Vec::new(),
        setup_failures: Vec::new(),
        fail_on_flaky: options.fail_on_flaky,
    };
    let mut setup = hooks.run(
        HookPhase::BeforeAll,
        suite.hooks(HookPhase::BeforeAll),
        None,
        uuts.as_ref(),
        say,
    );
    if setup.is_none()
        && let Some(uuts) = uuts.as_mut()
        && let Err(error) = uuts.launch(runtime, say)
    {
        setup = Some(error.to_string());
    }
    let context = Context {
        file,
        base: &base,
        environment: environment.as_ref(),
        reserved: &reserved,
        settings: &settings,
        runtime,
    };
    if let Some(setup) = setup {
        result.setup_failures.push(setup.clone());
        result.entries = scenario_files
            .iter()
            .map(|f| SuiteEntry {
                file: relative(f, &base),
                report: Report::aborted(file_name(f), format!("not run: {setup}")),
                earlier_attempts: Vec::new(),
            })
            .collect();
    } else {
        for scenario in &scenario_files {
            say(&format!("▶ {}", relative(scenario, &base)));
            let entry = context.scenario(scenario, &mut hooks, uuts.as_mut(), say);
            let verdict = if entry.is_flaky() {
                let attempt = entry.earlier_attempts.len().saturating_add(1);
                format!("   ⚠️ flaky: passed on attempt {attempt}")
            } else if entry.report.is_success {
                "   ✅ passed".to_owned()
            } else {
                "   ❌ failed".to_owned()
            };
            say(&verdict);
            result.entries.push(entry);
        }
    }
    if let Some(uuts) = uuts.as_mut() {
        uuts.stop(runtime);
    }
    let after = suite.hooks(HookPhase::AfterAll);
    if let Some(failure) = hooks.run(HookPhase::AfterAll, after, None, uuts.as_ref(), say) {
        result.setup_failures.push(failure);
    }
    // The suite ended normally: what hooks left running is the hooks' business, not the interrupt watcher's.
    if let Some(interrupts) = &hooks.interrupts {
        for group in hooks.groups.drain(..) {
            interrupts.unregister(&group);
        }
    }
    Ok(result)
}

struct Context<'a> {
    file: &'a SuiteFile,
    base: &'a Path,
    environment: Option<&'a EnvironmentFile>,
    reserved: &'a ReservedPorts,
    settings: &'a Settings,
    runtime: &'a LiveRuntime,
}

impl Context<'_> {
    /// Attempts until one passes; each runs `beforeEach` first and compiles the file again, so a hook can change
    /// what the scenario reads.
    fn scenario(
        &self,
        scenario: &Path,
        hooks: &mut HookRunner<'_>,
        mut uuts: Option<&mut LiveUuts>,
        say: &mut dyn FnMut(&str),
    ) -> SuiteEntry {
        let suite = &self.file.suite;
        let total = self.settings.retries.saturating_add(1);
        let mut attempts: Vec<Report> = Vec::new();
        for attempt in 0..total {
            if attempt > 0 {
                say(&format!(
                    "   ↻ attempt {} of {total}",
                    attempt.saturating_add(1)
                ));
            }
            let before = suite.hooks(HookPhase::BeforeEach);
            let mut report = match hooks.run(
                HookPhase::BeforeEach,
                before,
                Some(scenario),
                uuts.as_deref(),
                say,
            ) {
                Some(failure) => Report::aborted(file_name(scenario), failure),
                None => self.run_one(scenario, uuts.as_deref_mut(), say),
            };
            let after = suite.hooks(HookPhase::AfterEach);
            if let Some(failure) = hooks.run(
                HookPhase::AfterEach,
                after,
                Some(scenario),
                uuts.as_deref(),
                say,
            ) {
                report = Report::aborted(report.scenario_name.clone(), failure);
            }
            if report.is_success {
                return SuiteEntry {
                    file: relative(scenario, self.base),
                    report,
                    earlier_attempts: attempts,
                };
            }
            for failure in &report.failures {
                say(&format!("     {}", failure.compiler_style()));
                if let Some(block) = failure.documentation_block("         ") {
                    say(&block);
                }
            }
            if let Some(reason) = &report.failure_reason {
                say(&format!("     {reason}"));
            }
            attempts.push(report);
        }
        let last = attempts
            .pop()
            .unwrap_or_else(|| Report::aborted(file_name(scenario), "not run"));
        SuiteEntry {
            file: relative(scenario, self.base),
            report: last,
            earlier_attempts: attempts,
        }
    }

    fn run_one(
        &self,
        scenario: &Path,
        uuts: Option<&mut LiveUuts>,
        say: &mut dyn FnMut(&str),
    ) -> Report {
        let folder = scenario
            .parent()
            .map_or_else(PathBuf::new, Path::to_path_buf);
        let loaded = ImportResolver::new(vec![folder])
            .resolve_file(scenario)
            .map_err(|e| e.to_string())
            .and_then(|ast| {
                let warnings = analyze(&ast).map_err(|e| e.to_string())?;
                for warning in warnings {
                    say(&format!("⚠️ {warning}"));
                }
                compile(&ast).map_err(|e| e.to_string())
            });
        let plan = match loaded {
            Ok(plan) => plan,
            Err(error) => return Report::aborted(file_name(scenario), error),
        };
        let (seed, max_duration) = (self.settings.seed, self.settings.max_duration);
        let outcome = match (self.environment, uuts) {
            (Some(env), Some(uuts)) => {
                let settings = LiveSettings { seed, max_duration };
                run_live(
                    self.runtime,
                    &plan,
                    env,
                    settings,
                    Some(uuts),
                    self.reserved,
                    say,
                )
                .map_err(|e| e.to_string())
            }
            _ => {
                let options = RunOptions {
                    seed,
                    max_duration,
                    ..RunOptions::default()
                };
                Runner::new(&plan, options)
                    .run(&mut Xoshiro256StarStar::new(seed))
                    .map_err(|e| e.to_string())
            }
        };
        match outcome {
            Ok(outcome) => outcome.report,
            Err(error) => Report::aborted(file_name(scenario), error),
        }
    }
}
