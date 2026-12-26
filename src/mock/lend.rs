// Copyright (c) 2026 the Sarita project authors

//! Lending a mock's JavaScript module to the GRL functions of one engine run.
//!
//! Sarita Stream requires registered functions to be `Fn + Send + Sync + 'static`; a QuickJS module is neither
//! `Send` nor `Sync` (it is owned by one mock on one thread). So the module is not captured: for the duration of
//! one synchronous `RuleEngine::execute` call the mock moves it into this thread's slot, the functions (which run
//! on this thread, inside that call) use it from there, and the [`Lease`] moves it back when the call is over,
//! on every path. No lock and no sharing: the module has exactly one owner at any time.

use std::cell::RefCell;

use sarita_arena_js::ScriptModule;

thread_local! {
    static LENT: RefCell<Option<ScriptModule>> = const { RefCell::new(None) };
}

/// The module lent to this thread until the lease is dropped.
pub(crate) struct Lease<'a> {
    home: &'a mut Option<ScriptModule>,
}

/// Lends `home`'s module (if any) to this thread's functions.
pub(crate) fn lend(home: &mut Option<ScriptModule>) -> Lease<'_> {
    let module = home.take();
    LENT.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut() {
            *slot = module;
        }
    });
    Lease { home }
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let module = LENT.with(|slot| slot.try_borrow_mut().ok().and_then(|mut s| s.take()));
        *self.home = module;
    }
}

/// Runs `f` with the lent module; `None` if there is none (or it is in use: a call cannot re-enter itself).
pub(crate) fn with_lent<R>(f: impl FnOnce(&mut ScriptModule) -> R) -> Option<R> {
    LENT.with(|slot| {
        let mut slot = slot.try_borrow_mut().ok()?;
        slot.as_mut().map(f)
    })
}
