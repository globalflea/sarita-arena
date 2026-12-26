// Copyright (c) 2026 the Sarita project authors

//! A `uut`'s `exit`, `stop` and `startAgain`, and the load-time check that every `chaos
//! crash|stop|start` of a `uut` in a live run can be carried out.

use std::path::{Path, PathBuf};

use sarita_arena::lang::SourceLocation;
use sarita_arena::lang::SourcePath;
use sarita_arena::lang::ast::{Action, ChaosFault, Component, Rule};
use sarita_arena::plan::Plan;

use super::{EnvironmentFile, UutSpec, display, normalized};
use crate::LiveError;

/// What `chaos crash|stop|start` does to a `uut`, and what a process that ends by itself means.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UutControl {
    /// `exit: fail;`: a process Arena started that ends by itself fails the run (`exit: note;`, the default,
    /// only records `UUT_EXITED`).
    pub exit_fails: bool,
    /// `stop: "command";` for a node Arena did not start: what `chaos crash|stop` runs.
    pub stop: Option<String>,
    /// `startAgain: "command";` for a node Arena did not start: what a restart and `chaos start` run.
    pub start_again: Option<String>,
}

impl UutSpec {
    /// Whether `chaos crash|stop|start` can act on the node: Arena started it, or it has `stop` and `startAgain`.
    pub fn is_controllable(&self) -> bool {
        self.start.is_some() || self.control.stop.is_some()
    }
}

/// `exit`, `stop` and `startAgain` of `component` (`start`: its `start` command, interpolated).
pub(super) fn uut_control(
    file: &EnvironmentFile,
    component: &Component,
    start: &Option<String>,
    value: &dyn Fn(&str) -> Result<Option<String>, LiveError>,
) -> Result<UutControl, LiveError> {
    let at = &component.location;
    let name = display(&component.name);
    let problem = |text: String| LiveError::Uut(format!("uut {name}: {text}"), at.clone());
    let exit_fails = match value("exit")?.as_deref() {
        None | Some("note") => false,
        Some("fail") => true,
        Some(other) => {
            return Err(LiveError::InvalidValue {
                property: "exit".into(),
                value: other.into(),
                location: at.clone(),
            });
        }
    };
    if component.properties.contains_key("exit") && start.is_none() {
        return Err(problem(
            "`exit:` is about a process Arena starts; this uut has no `start:`".into(),
        ));
    }
    let (stop, start_again) = (value("stop")?, value("startAgain")?);
    if start.is_some() && (stop.is_some() || start_again.is_some()) {
        return Err(problem(
            "`stop:` and `startAgain:` are for a uut Arena does not start; with `start:`, Arena stops its process group \
             itself and starts it again with the same command"
                .into(),
        ));
    }
    if stop.is_some() != start_again.is_some() {
        return Err(problem("`stop:` and `startAgain:` go together".into()));
    }
    if stop.is_some() {
        let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        if !inside(&file.base, &root) {
            return Err(problem(format!(
                "`stop:` and `startAgain:` run commands, so (as suite shell hooks) only from an environment file \
                 inside the current directory {}",
                resolve(&root).display()
            )));
        }
    }
    Ok(UutControl {
        exit_fails,
        stop,
        start_again,
    })
}

fn resolve(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| normalized(path))
}

fn inside(directory: &Path, root: &Path) -> bool {
    let directory = if directory.as_os_str().is_empty() {
        Path::new(".")
    } else {
        directory
    };
    resolve(directory).starts_with(resolve(root))
}

/// Every `chaos crash|stop|start` of the scenario whose node is a `uut` Arena can neither stop nor start is a load
/// error that says what to add. Mocks and other nodes keep the virtual meaning (traffic blocked inside Arena).
pub(crate) fn check_process_actions(plan: &Plan, uuts: &[UutSpec]) -> Result<(), LiveError> {
    let mut found: Option<LiveError> = None;
    let mut check = |action: &Action, path: SourcePath| {
        let Action::Chaos(fault) = action else {
            return;
        };
        let (word, target) = match fault {
            ChaosFault::Crash { target, .. } => ("crash", target),
            ChaosFault::Stop { target, .. } => ("stop", target),
            ChaosFault::Start { target } => ("start", target),
            _ => return,
        };
        let Some(uut) = uuts.iter().find(|u| &u.name == target) else {
            return;
        };
        if uut.is_controllable() || found.is_some() {
            return;
        }
        let location = plan
            .source_map
            .get(&path)
            .cloned()
            .unwrap_or(SourceLocation {
                file: plan.name.clone(),
                line: 1,
                column: 1,
            });
        found = Some(LiveError::Uut(
            format!(
                "chaos {word} {target}: Arena did not start uut {target}, so it cannot stop or start it; give it \
                 `start:` (Arena starts it), or `stop:` and `startAgain:` commands"
            ),
            location,
        ));
    };
    for rule in &plan.rules {
        walk(None, rule, &rule.actions, &[], &mut check);
    }
    for role in &plan.roles {
        for rule in &role.rules {
            walk(Some(&role.name), rule, &rule.actions, &[], &mut check);
        }
    }
    found.map_or(Ok(()), Err)
}

fn walk(
    role: Option<&str>,
    rule: &Rule,
    actions: &[Action],
    prefix: &[usize],
    visit: &mut impl FnMut(&Action, SourcePath),
) {
    for (index, action) in actions.iter().enumerate() {
        let mut indexes = prefix.to_vec();
        indexes.push(index);
        visit(
            action,
            SourcePath::action(role, &rule.name, indexes.clone()),
        );
        if let Action::After { actions, .. } = action {
            walk(role, rule, actions, &indexes, visit);
        }
    }
}
