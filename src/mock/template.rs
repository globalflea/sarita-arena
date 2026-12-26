// Copyright (c) 2026 the Sarita project authors

//! Loading one mock template (Swift `MockLoader`): its rules (a GRL file, or a `defineMachine` module compiled to
//! GRL), its `[script: …]` module, its facts and its contract. Any failure is one message, reported at the mock's
//! declaration when the run starts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sarita_arena_js::{ExportKind, ScriptModule};
use sarita_stream::engine::KnowledgeBase;
use sarita_stream::parser::parse_rules;

use super::RESERVED_FACTS;
use super::load::{MockTemplate, ScriptSpec};
use super::machine::compile_machine;
use crate::contract::ApiContract;
use crate::lang::ast::Mock;
use crate::value::{Object, Value, decode_json};

/// Rules files that are JavaScript or TypeScript modules rather than GRL.
const SCRIPT_EXTENSIONS: [&str; 4] = ["js", "mjs", "ts", "mts"];

pub(super) fn load_template(mock: &Mock, base: Option<&Path>) -> Result<MockTemplate, String> {
    let name = &mock.name;
    let rules_path = resolve(&mock.source, base);
    let mut declaration = mock.clone();
    let mut script = None;
    let mut rule_sources = BTreeMap::new();
    let extension = rules_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let grl = if SCRIPT_EXTENSIONS.contains(&extension) {
        let file = file_name(&rules_path);
        let module =
            ScriptModule::load(&rules_path).map_err(|e| format!("mock {name}: {file}: {e}"))?;
        let exports = module.exports().clone();
        // Checked here; each run loads the template's module again at its first input.
        drop(module);
        let machine = match (exports.kind, &exports.machine_json) {
            (ExportKind::Machine, Some(json)) => json.clone(),
            _ => {
                return Err(format!(
                    "mock {name}: {file} must export defineMachine(…) to be a mock's rules; a module with functions and handlers goes in [script: …] next to a .grl file"
                ));
            }
        };
        let spec =
            decode_json(machine.as_bytes()).map_err(|e| format!("mock {name}: machine: {e}"))?;
        // The source only gives line numbers; a file that cannot be read again gives none.
        let text = std::fs::read_to_string(&rules_path).ok();
        let compiled = compile_machine(&spec, &file, text.as_deref())
            .map_err(|e| format!("mock {name}: {e}"))?;
        rule_sources = compiled.rule_sources;
        if let Some(initial) = compiled.initial {
            declaration
                .properties
                .entry("initialState".into())
                .or_insert(initial);
        }
        script = Some(ScriptSpec {
            path: rules_path.clone(),
            exports,
        });
        compiled.grl
    } else {
        std::fs::read_to_string(&rules_path).map_err(|error| {
            format!(
                "cannot read the rules file {} of mock {name}: {error}",
                rules_path.display()
            )
        })?
    };
    if let Some(file) = mock.properties.get("script") {
        let path = resolve(file, base);
        let module = ScriptModule::load(&path)
            .map_err(|e| format!("mock {name}: script {}: {e}", file_name(&path)))?;
        script = Some(ScriptSpec {
            path,
            exports: module.exports().clone(),
        });
    }
    let parsed = parse_rules(&grl)
        .map_err(|error| format!("rules in {} do not compile: {error}", mock.source))?;
    let mut rules = KnowledgeBase::new();
    for rule in parsed {
        rules.add_rule(rule);
    }
    let rule_names = rules.rules().iter().map(|r| r.name.clone()).collect();
    let seed_facts = facts(mock, base)?;
    if let Some(reserved) = RESERVED_FACTS.iter().find(|r| seed_facts.contains_key(**r)) {
        let file = mock.facts_file().unwrap_or("");
        return Err(format!(
            "facts file {file} may not set '{reserved}' (reserved)"
        ));
    }
    let contract = match mock.properties.get("contract") {
        Some(file) => {
            let path = resolve(file, base);
            let shown = path.display();
            Some(
                ApiContract::load(&path)
                    .map_err(|e| format!("contract {shown} of mock {name}: {e}"))?,
            )
        }
        None => None,
    };
    Ok(MockTemplate {
        tags: mock.tags(),
        declaration,
        rules,
        rule_names,
        seed_facts,
        script,
        rule_sources,
        contract,
    })
}

fn facts(mock: &Mock, base: Option<&Path>) -> Result<Object, String> {
    let Some(file) = mock.facts_file() else {
        return Ok(Object::new());
    };
    let path = resolve(file, base);
    let shown = path.display();
    let bytes = std::fs::read(&path).map_err(|error| {
        format!(
            "cannot read the facts file {shown} of mock {}: {error}",
            mock.name
        )
    })?;
    let decoded = decode_json(&bytes)
        .map_err(|error| format!("facts file {shown} is not valid JSON: {error}"))?;
    match decoded {
        Value::Object(fields) => Ok(fields),
        _ => Err(format!("facts file {shown} must hold a JSON object")),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// `path` as given when absolute, else against `base` (or the current directory).
fn resolve(path: &str, base: Option<&Path>) -> PathBuf {
    let path = Path::new(path);
    let joined = match base {
        Some(base) if !path.is_absolute() => base.join(path),
        _ => path.to_path_buf(),
    };
    std::path::absolute(&joined).unwrap_or(joined)
}
