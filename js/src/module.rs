// Copyright (c) 2026 the Sarita project authors

//! A mock's JavaScript module (guide chapter 14), called synchronously with JSON text in and out.

use std::cell::RefCell;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use rquickjs::context::EvalOptions;
use rquickjs::function::This;
use rquickjs::{Coerced, Ctx, Function, Module, Object, Value};

use crate::engine::{Engine, error_text};
use crate::error::ScriptError;
use crate::loader::{ModuleLoader, ModuleResolver};
use crate::sdk::bootstrap;
use crate::text::js_string_literal;

/// The limits of one module (guide 14.4): heap, JavaScript stack, and the instruction budget of one call (and of
/// the load), in interrupt checks of about 10 000 instructions each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The heap limit in bytes.
    pub memory_bytes: usize,
    /// The JavaScript stack limit in bytes.
    pub stack_bytes: usize,
    /// Interrupt checks allowed per call.
    pub budget: u64,
}

impl Default for Limits {
    /// Swift's: 64 MiB, 256 KiB, 2 000 checks.
    fn default() -> Limits {
        Limits {
            memory_bytes: 64 << 20,
            stack_bytes: 256 << 10,
            budget: 2_000,
        }
    }
}

/// What the module's default export is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportKind {
    /// `defineMock({ functions, handlers })` (or anything else).
    Mock,
    /// `defineMachine({ initial, states, functions, handlers })`.
    Machine,
}

/// What a module exports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptExports {
    /// Mock or machine.
    pub kind: ExportKind,
    /// The names of its functions, sorted.
    pub functions: Vec<String>,
    /// The names of its handlers, sorted.
    pub handlers: Vec<String>,
    /// The `defineMachine` spec (without functions and handlers) as JSON text.
    pub machine_json: Option<String>,
}

/// What the host functions `__arenaNow` and `__arenaRandom` read during a call.
#[derive(Default)]
struct CallScope {
    now_ms: f64,
    random: Option<Box<dyn FnMut() -> f64>>,
}

/// A loaded module: one QuickJS runtime of its own, freed when the module is dropped.
pub struct ScriptModule {
    // Dropped first: the engine holds the host functions, which hold the scope.
    engine: Engine,
    scope: Rc<RefCell<CallScope>>,
    exports: ScriptExports,
    file: String,
    budget: u64,
}

impl std::fmt::Debug for ScriptModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptModule")
            .field("file", &self.file)
            .field("exports", &self.exports)
            .finish_non_exhaustive()
    }
}

impl ScriptModule {
    /// Loads `file` with the default [`Limits`].
    ///
    /// # Errors
    /// The file cannot be read or bundled, the module throws while loading, or it does not describe itself.
    pub fn load(file: &Path) -> Result<ScriptModule, ScriptError> {
        ScriptModule::load_with(file, Limits::default())
    }

    /// Loads `file` (an ES module; `.ts`/`.mts`/`.tsx` bundled with esbuild first). Relative imports are read from
    /// disk; `@sarita-arena/sdk` is built in.
    ///
    /// # Errors
    /// As [`load`](ScriptModule::load).
    pub fn load_with(file: &Path, limits: Limits) -> Result<ScriptModule, ScriptError> {
        let entry = standardized(file).ok_or_else(|| ScriptError::Load {
            file: file.display().to_string(),
            why: "the path is not UTF-8".to_owned(),
        })?;
        let source = crate::bundle::module_source(file)?;
        let engine = Engine::new(limits.memory_bytes, limits.stack_bytes).map_err(|why| {
            ScriptError::Load {
                file: entry.clone(),
                why,
            }
        })?;
        engine.runtime().set_loader(
            ModuleResolver,
            ModuleLoader {
                entry: entry.clone(),
                entry_source: source,
            },
        );
        let scope = Rc::new(RefCell::new(CallScope::default()));
        let description = engine
            .enter(limits.budget, |ctx| setup(&ctx, &scope, &entry))
            .map_err(ScriptError::Exception)?;
        let exports = describe(&description).ok_or_else(|| ScriptError::Load {
            file: entry.clone(),
            why: "the module did not describe itself".to_owned(),
        })?;
        Ok(ScriptModule {
            engine,
            scope,
            exports,
            file: entry,
            budget: limits.budget,
        })
    }

    /// What the module exports.
    pub fn exports(&self) -> &ScriptExports {
        &self.exports
    }

    /// The module's absolute path, as its name in stack traces.
    pub fn file(&self) -> &str {
        &self.file
    }

    /// Calls function `name` with `arguments_json` (a JSON array); returns its result as JSON text. `Date` is
    /// `now_ms` (virtual milliseconds since 1970) and `Math.random` draws from `random`.
    ///
    /// # Errors
    /// The function is not defined, throws, or runs out of a limit.
    pub fn call_function(
        &mut self,
        name: &str,
        arguments_json: &str,
        now_ms: f64,
        random: Box<dyn FnMut() -> f64>,
    ) -> Result<String, ScriptError> {
        self.call("function", name, arguments_json, now_ms, random)
    }

    /// Calls handler `name` with its context (a JSON object); returns its result (effects, or `null`) as JSON
    /// text.
    ///
    /// # Errors
    /// As [`call_function`](ScriptModule::call_function).
    pub fn call_handler(
        &mut self,
        name: &str,
        context_json: &str,
        now_ms: f64,
        random: Box<dyn FnMut() -> f64>,
    ) -> Result<String, ScriptError> {
        self.call("handler", name, context_json, now_ms, random)
    }

    fn call(
        &mut self,
        kind: &str,
        name: &str,
        argument: &str,
        now_ms: f64,
        random: Box<dyn FnMut() -> f64>,
    ) -> Result<String, ScriptError> {
        if let Ok(mut scope) = self.scope.try_borrow_mut() {
            scope.now_ms = now_ms;
            scope.random = Some(random);
        }
        let result = self.engine.enter(self.budget, |ctx| {
            bridge(&ctx, "call", Some((kind, name, argument))).map_err(|e| error_text(&ctx, &e))
        });
        if let Ok(mut scope) = self.scope.try_borrow_mut() {
            scope.random = None;
        }
        result.map_err(ScriptError::Exception)
    }
}

/// Host functions, the bootstrap, the entry module (evaluated to completion), then `describe()`.
fn setup(ctx: &Ctx<'_>, scope: &Rc<RefCell<CallScope>>, entry: &str) -> Result<String, String> {
    let run = || -> rquickjs::Result<String> {
        let now = Rc::clone(scope);
        let random = Rc::clone(scope);
        let globals = ctx.globals();
        globals.set(
            "__arenaNow",
            Function::new(ctx.clone(), move || {
                now.try_borrow().map_or(0.0, |s| s.now_ms)
            })?,
        )?;
        globals.set(
            "__arenaRandom",
            Function::new(ctx.clone(), move || {
                random
                    .try_borrow_mut()
                    .ok()
                    .and_then(|mut s| s.random.as_mut().map(|draw| draw()))
                    .unwrap_or(0.0)
            })?,
        )?;
        let mut options = EvalOptions::default();
        options.global = true;
        options.strict = false;
        options.filename = Some("<arena-bootstrap>".to_owned());
        ctx.eval_with_options::<(), _>(bootstrap(), options)?;
        let loader = format!(
            "import m from {}; globalThis.__arena.module = m ?? {{}};",
            js_string_literal(entry)
        );
        let (_, done) = Module::declare(ctx.clone(), "<arena-entry>", loader)?.eval()?;
        done.finish::<()>()?;
        bridge(ctx, "describe", None)
    };
    run().map_err(|e| error_text(ctx, &e))
}

/// `__arena.describe()`, or `__arena.call(kind, name, json)`, as a string.
fn bridge(
    ctx: &Ctx<'_>,
    method: &str,
    arguments: Option<(&str, &str, &str)>,
) -> rquickjs::Result<String> {
    let arena: Object = ctx.globals().get("__arena")?;
    let function: Function = arena.get(method)?;
    let result: Value = match arguments {
        None => function.call((This(arena.clone()),))?,
        Some((a, b, c)) => function.call((This(arena.clone()), a, b, c))?,
    };
    let Coerced(text) = result.get::<Coerced<String>>()?;
    Ok(text)
}

/// The exports from `describe()`'s JSON.
fn describe(text: &str) -> Option<ScriptExports> {
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    let fields = json.as_object()?;
    let names = |key: &str| -> Vec<String> {
        fields
            .get(key)
            .and_then(serde_json::Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|n| n.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let kind = match fields.get("kind").and_then(serde_json::Value::as_str) {
        Some("machine") => ExportKind::Machine,
        _ => ExportKind::Mock,
    };
    Some(ScriptExports {
        kind,
        functions: names("functions"),
        handlers: names("handlers"),
        machine_json: fields
            .get("machine")
            .and_then(|m| m.as_str())
            .map(str::to_owned),
    })
}

/// The absolute path with `.` and `..` resolved lexically (Swift's `standardizedFileURL`), as UTF-8.
fn standardized(file: &Path) -> Option<String> {
    let absolute = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out.to_str().map(str::to_owned)
}
