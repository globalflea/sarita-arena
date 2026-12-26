// Copyright (c) 2026 the Sarita project authors

//! One QuickJS runtime and context with its limits, and the text of a JavaScript exception.
//!
//! The engine is owned by one value ([`ScriptModule`](crate::ScriptModule) or
//! [`SchemaValidator`](crate::SchemaValidator)) and freed when that value is dropped, on every path: a load that
//! fails part-way drops the engine it made. `rquickjs` updates QuickJS's stack top on every entry, so the stack
//! limit holds on whichever thread the owner calls from (the owner is not `Send`, so it is always the thread that
//! made it).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rquickjs::{Coerced, Context, Ctx, Error, Runtime, Value};

/// Engines alive in this process (tests check that failed loads free theirs).
static LIVE: AtomicUsize = AtomicUsize::new(0);

/// How many engines (QuickJS runtimes) are alive in this process.
pub fn live_engines() -> usize {
    LIVE.load(Ordering::Relaxed)
}

/// Counts one engine while it lives.
struct Live;

impl Live {
    fn new() -> Live {
        LIVE.fetch_add(1, Ordering::Relaxed);
        Live
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The interrupt checks of the running call. QuickJS calls the interrupt handler about every 10 000 instructions
/// (and from long regular-expression runs); the call is stopped once it has been called `limit` times.
#[derive(Debug, Default)]
struct Budget {
    calls: Cell<u64>,
    limit: Cell<u64>,
}

/// A QuickJS runtime and its one context.
pub(crate) struct Engine {
    // Fields drop in this order: the context, then the runtime, then the counter.
    context: Context,
    runtime: Runtime,
    budget: Rc<Budget>,
    _live: Live,
}

impl Engine {
    /// A runtime with a heap limit of `memory` bytes and a JavaScript stack limit of `stack` bytes.
    pub(crate) fn new(memory: usize, stack: usize) -> Result<Engine, String> {
        let live = Live::new();
        let runtime = Runtime::new().map_err(|e| format!("no JavaScript runtime: {e}"))?;
        runtime.set_memory_limit(memory);
        runtime.set_max_stack_size(stack);
        let budget = Rc::new(Budget::default());
        let checks = Rc::clone(&budget);
        runtime.set_interrupt_handler(Some(Box::new(move || {
            let calls = checks.calls.get().saturating_add(1);
            checks.calls.set(calls);
            calls > checks.limit.get()
        })));
        let context = Context::full(&runtime).map_err(|e| format!("no JavaScript context: {e}"))?;
        Ok(Engine {
            context,
            runtime,
            budget,
            _live: live,
        })
    }

    /// The runtime (to install a module loader).
    pub(crate) fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// Runs `body` in the context with a fresh instruction budget of `limit` interrupt checks.
    pub(crate) fn enter<R>(&self, limit: u64, body: impl for<'js> FnOnce(Ctx<'js>) -> R) -> R {
        self.budget.calls.set(0);
        self.budget.limit.set(limit);
        self.context.with(body)
    }
}

/// The text of a failed call: for a JavaScript exception its string form and, for an error object, the first
/// stack line outside Arena's own code (`Error: jammed (at boom (/x/device.mjs:20:15))`), as Swift reports it.
pub(crate) fn error_text(ctx: &Ctx<'_>, error: &Error) -> String {
    match error {
        Error::Exception => exception_text(ctx, &ctx.catch()),
        other => other.to_string(),
    }
}

fn exception_text<'js>(ctx: &Ctx<'js>, exception: &Value<'js>) -> String {
    // QuickJS throws `null` when it runs out of memory while making the error itself: say both.
    if exception.is_null() {
        return "null (thrown by the script, or out of memory: the engine could not even allocate the error)".into();
    }
    let mut text = match exception.get::<Coerced<String>>() {
        Ok(Coerced(shown)) => shown,
        Err(_) => {
            // Converting the exception threw in turn: drop that one, it is not the error.
            let _ = ctx.catch();
            "(unknown exception)".to_owned()
        }
    };
    if let Some(object) = exception.as_object()
        && let Ok(stack) = object.get::<_, Value<'js>>("stack")
        && let Some(stack) = stack.as_string()
        && let Ok(full) = stack.to_string()
        && let Some(first) = full
            .split('\n')
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .find(|line| !line.contains("<arena"))
    {
        text.push_str(&format!(" ({first})"));
    }
    text
}
