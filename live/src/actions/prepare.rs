// Copyright (c) 2026 the Sarita project authors

//! What a live run checks and resolves about a scenario's `shell` and `http` actions before it starts: the suite
//! hooks' rule that commands run only from files inside the current directory, a build without HTTP, and the `${…}`
//! of each command and URL (resolved once; an unknown name is a located error).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sarita_arena::lang::SourceLocation;
use sarita_arena::lang::ast::Action;
use sarita_arena::plan::Plan;

use crate::LiveError;
use crate::env::{EnvironmentFile, LivePlan, normalized};

/// The commands and URLs of a scenario's actions, as written → as run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Resolved(pub(crate) BTreeMap<String, String>);

/// Checks every `shell` and `http` action of `plan` for a run against `file` and resolves their `${…}` with the
/// names of `live` and the process environment `env`.
pub(crate) fn resolve_actions(
    plan: &Plan,
    file: &EnvironmentFile,
    live: &LivePlan,
    env: &BTreeMap<String, String>,
) -> Result<Resolved, LiveError> {
    let mut found: Vec<(&Action, SourceLocation)> = Vec::new();
    plan.for_each_action(&mut |action, path| {
        if action.result_name().is_some() {
            let location = plan
                .source_map
                .get(&path)
                .cloned()
                .unwrap_or(SourceLocation {
                    file: plan.name.clone(),
                    line: 1,
                    column: 1,
                });
            found.push((action, location));
        }
    });
    let root = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    // A `uut`'s own `url` may use `${NAME}`: `${Uut.url}` here is the URL as resolved.
    let mut names = live.urls.clone();
    for uut in live.uuts.iter().filter(|u| !u.url.is_empty()) {
        names.0.by_name.insert(uut.name.clone(), uut.url.clone());
    }
    let mut resolved = Resolved::default();
    for (action, location) in found {
        let text = match action {
            Action::Shell(shell) => {
                let folder = Path::new(&location.file).parent().unwrap_or(Path::new(""));
                if !inside(folder, &root) || !inside(&file.base, &root) {
                    return Err(LiveError::Action(
                        format!(
                            "shell action '{}': a shell action runs a command, so (as suite shell hooks) only from \
                             scenario and environment files inside the current directory {}",
                            shell.name,
                            resolve(&root).display()
                        ),
                        location,
                    ));
                }
                &shell.command
            }
            Action::Http(http) => {
                if !cfg!(feature = "http") {
                    return Err(LiveError::NotInBuild {
                        subject: format!("{location}: http action '{}'", http.name),
                        protocol: "HTTP",
                        feature: "http",
                    });
                }
                &http.url
            }
            _ => continue,
        };
        let value = crate::env::interpolate_names(text, &names, env, &location)?;
        resolved.0.insert(text.clone(), value);
    }
    Ok(resolved)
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
