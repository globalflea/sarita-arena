// Copyright (c) 2026 the Sarita project authors

//! Hover text from documentation comments (`///`, `/** … */`) of `.arena` declarations.

use sarita_arena::lang::{ArenaFile, Scenario, SourcePath, parse_file};

use crate::cursor::{line_at, string_at_offset, word_at_offset};
use crate::navigation::{load_merged_scenario, source_location_to_lsp};
use crate::protocol::{LspPosition, uri_to_path, utf16_col_to_byte_offset};

/// `title` followed by the documentation (Markdown, as written), when there is any text in it.
pub(crate) fn with_documentation(title: String, documentation: Option<&str>) -> String {
    match present(documentation) {
        Some(text) => format!("{title}\n\n---\n\n{text}"),
        None => title,
    }
}

/// Hover text for the documented declarations that [`hover_markdown`](crate::navigation::hover_markdown) does not
/// look up itself: scenarios, barriers and rules of roles; environments, their components, and suites.
/// `None` when the name at `pos` is not one of these or has no documentation.
pub(crate) fn documented_hover(uri: &str, text: &str, pos: LspPosition) -> Option<String> {
    let line = line_at(text, pos.line)?;
    let byte_col = utf16_col_to_byte_offset(line, pos.character);
    let quoted = string_at_offset(line, byte_col);
    let named = |keyword: &str, name: &str| {
        quoted.as_deref() == Some(name) && has_word(&line[..byte_col], keyword)
    };
    let (title, documentation) = match parse_file(text, uri).ok()? {
        ArenaFile::Suite(suite) if named("suite", &suite.name) => {
            (format!("**suite** `{}`", suite.name), suite.documentation)
        }
        ArenaFile::Suite(_) => return None,
        ArenaFile::Environment(env) if named("environment", &env.name) => {
            (format!("**environment** `{}`", env.name), env.documentation)
        }
        ArenaFile::Environment(env) => {
            if quoted.is_some() {
                return None;
            }
            let word = word_at_offset(line, byte_col)?;
            let component = env.components.into_iter().find(|c| c.name.name() == word)?;
            (
                format!("**{}** `{}`", component.kind, component.name),
                component.documentation,
            )
        }
        ArenaFile::Scenario(_) => {
            let path = uri_to_path(uri);
            let scenario = load_merged_scenario(uri, path.as_deref(), text)?;
            if named("scenario", &scenario.name) {
                let title = match scenario.description.as_str() {
                    "" => format!("**scenario** `{}`", scenario.name),
                    description => format!("**scenario** `{}` — {description}", scenario.name),
                };
                (title, scenario.documentation)
            } else if let Some(barrier) = scenario
                .barriers
                .iter()
                .find(|b| named("barrier", &b.name) || named("arrive", &b.name))
            {
                (
                    format!(
                        "**barrier** `{}` (timeout {})",
                        barrier.name, barrier.timeout
                    ),
                    barrier.documentation.clone(),
                )
            } else if quoted.is_none() {
                role_rule(uri, text, pos, &scenario, &word_at_offset(line, byte_col)?)?
            } else {
                return None;
            }
        }
    };
    let documentation = present(documentation.as_deref())?;
    Some(with_documentation(title, Some(documentation)))
}

/// The rule `name` of a role when it is declared on the line of `pos` (rules of several roles may share a name).
fn role_rule(
    uri: &str,
    text: &str,
    pos: LspPosition,
    scenario: &Scenario,
    name: &str,
) -> Option<(String, Option<String>)> {
    scenario.topology.roles.iter().find_map(|role| {
        let rule = role.rules.iter().find(|rule| rule.name == name)?;
        let path = SourcePath::rule(Some(&role.name), name);
        let declared = source_location_to_lsp(uri, text, scenario.source_map.get(&path)?);
        (declared.uri == uri && declared.range.start.line == pos.line).then(|| {
            let title = match rule.description.as_str() {
                "" => format!("**rule** `{name}` (role `{}`)", role.name),
                description => format!("**rule** `{name}` (role `{}`) — {description}", role.name),
            };
            (title, rule.documentation.clone())
        })
    })
}

fn present(documentation: Option<&str>) -> Option<&str> {
    documentation.filter(|text| !text.trim().is_empty())
}

fn has_word(text: &str, word: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
        .any(|w| w == word)
}
