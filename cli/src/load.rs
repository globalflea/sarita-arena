// Copyright (c) 2026 the Sarita project authors

//! Loading a scenario file: resolve its imports, check it, compile it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use sarita_arena::lang::ast::Endpoint;
use sarita_arena::lang::{ImportResolver, Scenario, Warning, analyze, parse_environment};
use sarita_arena::plan::{Plan, compile};

use crate::out::{display, err};

/// `path` made absolute against the working directory, with `.` and `..` removed (Swift's `standardizedFileURL`).
pub fn absolute(path: &str) -> PathBuf {
    let path = Path::new(path);
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(path))
    };
    let mut normal = PathBuf::new();
    for component in joined.components() {
        match component {
            std::path::Component::ParentDir => {
                normal.pop();
            }
            std::path::Component::CurDir => {}
            other => normal.push(other),
        }
    }
    normal
}

/// The file's last path component, for messages.
pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Reads `path` and everything it imports (imports are looked up next to the file).
pub fn resolve(path: &Path) -> Result<Scenario, String> {
    let folder = path.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    ImportResolver::new(vec![folder])
        .resolve_file(path)
        .map_err(|e| e.to_string())
}

/// Checks a resolved scenario and returns its warnings.
pub fn check(scenario: &Scenario) -> Result<Vec<Warning>, String> {
    analyze(scenario).map_err(|e| e.to_string())
}

/// Compiles a checked scenario (refusing features of later stages with their location).
pub fn compiled(scenario: &Scenario) -> Result<Plan, String> {
    compile(scenario).map_err(|e| e.to_string())
}

/// Resolves and checks `path`; warnings go to stderr, so stdout stays a clean report.
pub fn load_checked(path: &Path) -> Result<Scenario, String> {
    let scenario = resolve(path)?;
    for warning in check(&scenario)? {
        err(&format!("⚠️ {}", display(&warning.to_string())));
    }
    Ok(scenario)
}

/// What the `run` progress lines count: nodes, links, mock instances, scenario rules.
pub fn counts(scenario: &Scenario) -> (usize, usize, usize, usize) {
    let topology = &scenario.topology;
    let instances: BTreeSet<String> = topology
        .mocks
        .iter()
        .flat_map(|mock| mock.instances().into_iter().map(|(name, _)| name))
        .collect();
    (
        topology.nodes.len(),
        topology.links.len(),
        instances.len(),
        scenario.rules.len(),
    )
}

/// The components an environment file binds (`uut Service`, `mock Device[*]`), read with the core's parser, so commands
/// that only refuse environments (`explore --env`) work in every build; the texts are those of the live crate's
/// `EnvironmentFile::load` and `component_names`.
pub fn environment_components(path: &Path) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let environment =
        parse_environment(&text, &path.display().to_string()).map_err(|e| e.to_string())?;
    Ok(environment
        .components
        .iter()
        .map(|c| match &c.name {
            Endpoint::Node(name) => format!("{} {name}", c.kind),
            Endpoint::Template(name) => format!("{} {name}[*]", c.kind),
        })
        .collect())
}
