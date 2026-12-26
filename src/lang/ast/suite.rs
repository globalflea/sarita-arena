// Copyright (c) 2026 the Sarita project authors

//! Suite files: scenarios run together against one environment, with hooks.

use std::collections::BTreeMap;

use super::Expr;
use crate::lang::{Duration, SourceLocation};

/// `suite "Name" { environment: "…"; scenarios: [...]; timeout: d; beforeEach { … } }`.
///
/// Equality ignores locations.
#[derive(Debug, Clone)]
pub struct Suite {
    /// The suite's name.
    pub name: String,
    /// The environment file, relative to the suite file; `None` runs every scenario in virtual time.
    pub environment: Option<String>,
    /// Files or patterns (`*`, `?`, `**`), relative to the suite file, in run order.
    pub scenarios: Vec<String>,
    /// Hooks by phase; several blocks of one phase are joined in order.
    pub hooks: BTreeMap<HookPhase, Vec<Hook>>,
    /// The run limit of each scenario.
    pub timeout: Option<Duration>,
    /// The limit of each hook (default 60 s).
    pub hook_timeout: Duration,
    /// Extra attempts for a failing scenario (0 to 20).
    pub retries: Option<u8>,
    /// The seed of every run.
    pub seed: Option<u64>,
    /// The documentation comment before it.
    pub documentation: Option<String>,
    /// Where the suite starts.
    pub location: SourceLocation,
}

impl Suite {
    /// The default hook limit.
    pub const DEFAULT_HOOK_TIMEOUT: Duration = match Duration::from_micros(60_000_000) {
        Some(d) => d,
        None => Duration::ZERO,
    };

    /// The hooks of `phase`, in order.
    pub fn hooks(&self, phase: HookPhase) -> &[Hook] {
        self.hooks.get(&phase).map_or(&[], Vec::as_slice)
    }

    /// Whether any hook runs a shell command.
    pub fn has_shell_hooks(&self) -> bool {
        self.hooks
            .values()
            .flatten()
            .any(|hook| matches!(hook, Hook::Shell { .. }))
    }
}

impl PartialEq for Suite {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.environment == other.environment
            && self.scenarios == other.scenarios
            && self.hooks == other.hooks
            && self.timeout == other.timeout
            && self.hook_timeout == other.hook_timeout
            && self.retries == other.retries
            && self.seed == other.seed
            && self.documentation == other.documentation
    }
}

/// When a hook runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HookPhase {
    /// Once, before the first scenario.
    BeforeAll,
    /// Before every scenario.
    BeforeEach,
    /// After every scenario.
    AfterEach,
    /// Once, after the last scenario.
    AfterAll,
}

impl HookPhase {
    /// Every phase, in run order.
    pub const ALL: [HookPhase; 4] = [
        HookPhase::BeforeAll,
        HookPhase::BeforeEach,
        HookPhase::AfterEach,
        HookPhase::AfterAll,
    ];

    /// The word as written.
    pub const fn as_str(self) -> &'static str {
        match self {
            HookPhase::BeforeAll => "beforeAll",
            HookPhase::BeforeEach => "beforeEach",
            HookPhase::AfterEach => "afterEach",
            HookPhase::AfterAll => "afterAll",
        }
    }

    /// The phase spelled `word`.
    pub fn from_word(word: &str) -> Option<HookPhase> {
        Self::ALL.into_iter().find(|phase| phase.as_str() == word)
    }
}

/// One hook. Equality ignores the location.
#[derive(Debug, Clone)]
pub enum Hook {
    /// `shell "cmd";`: `/bin/sh -c cmd` in the suite file's folder; a non-zero exit fails the hook.
    Shell {
        /// The command.
        command: String,
        /// Where the hook is.
        location: SourceLocation,
    },
    /// `http Node: METHOD "/path" [payload expr] [expect 200];`: without `expect`, any 2xx passes.
    Http {
        /// The node to call.
        node: String,
        /// The method, upper-cased.
        method: String,
        /// The request path.
        path: String,
        /// The request body.
        payload: Option<Expr>,
        /// The status wanted (100 to 599).
        status: Option<u16>,
        /// Where the hook is.
        location: SourceLocation,
    },
}

impl Hook {
    /// Where the hook is.
    pub fn location(&self) -> &SourceLocation {
        match self {
            Hook::Shell { location, .. } | Hook::Http { location, .. } => location,
        }
    }
}

impl PartialEq for Hook {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Hook::Shell { command: a, .. }, Hook::Shell { command: b, .. }) => a == b,
            (
                Hook::Http {
                    node,
                    method,
                    path,
                    payload,
                    status,
                    ..
                },
                Hook::Http {
                    node: n2,
                    method: m2,
                    path: p2,
                    payload: l2,
                    status: s2,
                    ..
                },
            ) => node == n2 && method == m2 && path == p2 && payload == l2 && status == s2,
            _ => false,
        }
    }
}
