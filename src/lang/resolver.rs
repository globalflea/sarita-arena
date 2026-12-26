// Copyright (c) 2026 the Sarita project authors

//! The import resolver: a scenario file and everything it imports, merged into one [`Scenario`].

use std::path::{Component, Path, PathBuf};

use thiserror::Error;

use super::ast::{Mock, Scenario};
use super::error::{SourceLocation, SyntaxError};
use super::parser::parse_scenario;
use super::source_map::SourcePath;

/// The deepest chain of imports accepted (the root file is level 0).
pub const MAX_IMPORT_DEPTH: usize = 32;

/// Why a scenario could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LoadError {
    /// No file at the import path (also tried with `.arena`, and in each search path).
    #[error("{}import \"{path}\" not found (looked in {base_directory})", at(.location))]
    NotFound {
        /// The path as written.
        path: String,
        /// The folder of the importing file.
        base_directory: String,
        /// The `import` statement.
        location: Option<SourceLocation>,
    },
    /// A file imports itself, directly or through others.
    #[error("{}circular import: {chain}", at(.location))]
    Circular {
        /// The file names along the cycle, `a.arena -> b.arena -> a.arena`.
        chain: String,
        /// The `import` statement that closes the cycle.
        location: Option<SourceLocation>,
    },
    /// Imports nested deeper than [`MAX_IMPORT_DEPTH`].
    #[error("{}imports nested more than {depth} levels deep at {file}", at(.location))]
    TooDeep {
        /// The depth reached.
        depth: usize,
        /// The file at that depth.
        file: String,
        /// The `import` statement that goes one level too deep.
        location: Option<SourceLocation>,
    },
    /// A file that cannot be read as UTF-8 text.
    #[error("{}cannot read {path}: {reason}", at(.location))]
    Unreadable {
        /// The file.
        path: String,
        /// What went wrong.
        reason: String,
        /// The `import` statement naming it (`None` for the file being loaded itself).
        location: Option<SourceLocation>,
    },
    /// A syntax error in one of the files.
    #[error(transparent)]
    Syntax(#[from] SyntaxError),
}

/// `file:line:column: ` for an error that has a location.
fn at(location: &Option<SourceLocation>) -> String {
    location
        .as_ref()
        .map_or_else(String::new, |location| format!("{location}: "))
}

/// Reads scenario files and their imports.
///
/// Import paths are relative to the importing file (`.arena` may be left out), then to each search path. A file
/// imported twice (directly or through two others) is merged once; a cycle is an error showing the chain. Mock
/// paths (`source`, `facts`, `contract`, `script`) are made absolute against the folder of the file declaring
/// the mock. Paths are normalised lexically (`.` and `..` removed); symbolic links are not followed.
#[derive(Debug, Clone, Default)]
pub struct ImportResolver {
    search_paths: Vec<PathBuf>,
}

impl ImportResolver {
    /// A resolver that also looks in `search_paths`, in order.
    pub fn new(search_paths: Vec<PathBuf>) -> ImportResolver {
        ImportResolver { search_paths }
    }

    /// Reads `root` and everything it imports. A relative `root` is taken from the current directory.
    pub fn resolve_file(&self, root: &Path) -> Result<Scenario, LoadError> {
        let root = if root.is_absolute() {
            root.to_path_buf()
        } else {
            std::env::current_dir()
                .map_err(|error| unreadable(root, &error, None))?
                .join(root)
        };
        let mut state = State::default();
        self.resolve(&normalize(&root), &mut state, 0, None)
    }

    /// Parses `source` (named `file_name` in errors) and resolves its imports against `base_directory`. The source
    /// itself is not a file, so an import cycle back to it is not detected (its file would be merged once more).
    pub fn resolve_source(
        &self,
        source: &str,
        file_name: &str,
        base_directory: &Path,
    ) -> Result<Scenario, LoadError> {
        let mut scenario = parse_scenario(source, file_name)?;
        let base = normalize(base_directory);
        absolutize_mocks(&mut scenario.topology.mocks, &base);
        let mut state = State::default();
        for (import, location) in import_sites(&scenario) {
            let target = self.locate(&import, &base, &location)?;
            let imported = self.resolve(&target, &mut state, 1, location)?;
            scenario.merge(imported);
        }
        Ok(scenario)
    }

    /// Loads `file` at `depth`; `location` is the `import` statement that names it (`None` for the root file).
    fn resolve(
        &self,
        file: &Path,
        state: &mut State,
        depth: usize,
        location: Option<SourceLocation>,
    ) -> Result<Scenario, LoadError> {
        if depth >= MAX_IMPORT_DEPTH {
            return Err(LoadError::TooDeep {
                depth,
                file: file.display().to_string(),
                location,
            });
        }
        if state.active.iter().any(|active| active == file) {
            let chain: Vec<String> = state
                .active
                .iter()
                .chain([&file.to_path_buf()])
                .map(|p| file_name(p))
                .collect();
            return Err(LoadError::Circular {
                chain: chain.join(" -> "),
                location,
            });
        }
        if state.visited.iter().any(|visited| visited == file) {
            return Ok(Scenario::default());
        }
        state.visited.push(file.to_path_buf());
        state.active.push(file.to_path_buf());
        let result = self.load(file, state, depth, location);
        state.active.pop();
        result
    }

    fn load(
        &self,
        file: &Path,
        state: &mut State,
        depth: usize,
        location: Option<SourceLocation>,
    ) -> Result<Scenario, LoadError> {
        let content =
            std::fs::read_to_string(file).map_err(|error| unreadable(file, &error, location))?;
        let mut scenario = parse_scenario(&content, &file.display().to_string())?;
        let base = file
            .parent()
            .map_or_else(|| PathBuf::from("/"), Path::to_path_buf);
        absolutize_mocks(&mut scenario.topology.mocks, &base);
        for (import, location) in import_sites(&scenario) {
            let target = self.locate(&import, &base, &location)?;
            let imported = self.resolve(&target, state, depth + 1, location)?;
            scenario.merge(imported);
        }
        Ok(scenario)
    }

    /// The file an import names: next to the importing file, then in each search path; `.arena` is added when the
    /// path has no extension. As in Swift, a path starting with `/` is still taken relative to those folders.
    fn locate(
        &self,
        path: &str,
        base: &Path,
        location: &Option<SourceLocation>,
    ) -> Result<PathBuf, LoadError> {
        let relative = path.trim_start_matches('/');
        let folders = std::iter::once(base).chain(self.search_paths.iter().map(PathBuf::as_path));
        for folder in folders {
            let direct = normalize(&folder.join(relative));
            if direct.exists() {
                return Ok(direct);
            }
            if direct.extension().is_none() {
                let with_extension = direct.with_extension("arena");
                if with_extension.exists() {
                    return Ok(with_extension);
                }
            }
        }
        Err(LoadError::NotFound {
            path: path.to_owned(),
            base_directory: base.display().to_string(),
            location: location.clone(),
        })
    }
}

#[derive(Default)]
struct State {
    visited: Vec<PathBuf>,
    active: Vec<PathBuf>,
}

fn unreadable(path: &Path, error: &std::io::Error, location: Option<SourceLocation>) -> LoadError {
    LoadError::Unreadable {
        path: path.display().to_string(),
        reason: error.to_string(),
        location,
    }
}

/// The imports of a parsed file (before anything is merged into it), each with its statement's location.
fn import_sites(scenario: &Scenario) -> Vec<(String, Option<SourceLocation>)> {
    let mut seen: Vec<&str> = Vec::new();
    scenario
        .imports
        .iter()
        .map(|import| {
            let earlier = seen.iter().filter(|s| **s == import.as_str()).count();
            seen.push(import);
            let path = SourcePath::Import(import.clone());
            let location = scenario.source_map.all(&path).get(earlier).cloned();
            (import.clone(), location)
        })
        .collect()
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Makes the rules, facts, contract and script paths of `mocks` absolute against `directory`.
fn absolutize_mocks(mocks: &mut [Mock], directory: &Path) {
    let absolute = |path: &str| {
        if path.starts_with('/') {
            path.to_owned()
        } else {
            normalize(&directory.join(path)).display().to_string()
        }
    };
    for mock in mocks {
        mock.source = absolute(&mock.source);
        for key in Mock::PATH_PROPERTIES {
            if let Some(value) = mock.properties.get_mut(key) {
                *value = absolute(value);
            }
        }
    }
}

/// Removes `.` and resolves `..` lexically (`..` at the root stays at the root).
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(component),
            },
            other => out.push(other),
        }
    }
    out
}
