// Copyright (c) 2026 the Sarita project authors

//! `contract show|catalogue|draft|check` (Swift `ContractCommand`, guide 15):
//!
//! ```text
//! contract show  spec.yaml
//! contract catalogue spec.yaml [--filter TEXT] [--json]
//! contract draft run.jsonl [--node N] [--into spec.yaml] [--out file] [--json] [--title T]
//! contract check spec.yaml run.jsonl [--node N]
//! ```
//!
//! Exit codes: 0 fine (check: the traffic conforms), 1 check found traffic the contract does not describe, 2
//! usage or file error. As Swift, results and errors (`❌ …`) go to stdout. Unlike Swift, an option the
//! subcommand does not take is a usage error instead of being ignored.

use std::path::Path;

use sarita_arena::contract::{
    ApiContract, Catalogue, ContractReport, KEY_ORDER, ObservedExchange, draft, load_spec,
    merge_draft, openapi_document, read_frames, spec_json, spec_yaml,
};
use sarita_arena_js::SchemaValidator;

use super::args::{Parsed, Spec, UsageError, parse};
use super::catalogue_out;
use super::out::{err, out, out_raw, write_atomically};
use super::{EXIT_ERROR, EXIT_FAILED, EXIT_PASSED};

const SHOW: Spec = Spec {
    command: "contract show",
    values: &[],
    flags: &[],
};
const CATALOGUE: Spec = Spec {
    command: "contract catalogue",
    values: &["--filter"],
    flags: &["--json"],
};
const DRAFT: Spec = Spec {
    command: "contract draft",
    values: &["--node", "--into", "--out", "--title"],
    flags: &["--json"],
};
const CHECK: Spec = Spec {
    command: "contract check",
    values: &["--node"],
    flags: &[],
};

const USAGE: &str = "Usage:
  sarita-arena-runner contract show  <spec.yaml|json>
  sarita-arena-runner contract catalogue <spec.yaml|json> [--filter TEXT] [--json]
  sarita-arena-runner contract draft <run.jsonl> [--node N] [--into spec.yaml] [--out file] [--json] [--title T]
  sarita-arena-runner contract check <spec.yaml|json> <run.jsonl> [--node N]
A trace comes from `run … --trace run.jsonl`; OpenAPI 2.0/3.x and AsyncAPI 2.x/3.x, JSON or YAML
(catalogue: OpenAPI 3.0 and 3.1).";

/// Runs `contract <args>`.
///
/// # Errors
/// An option the subcommand does not take, or one without its value.
pub fn run(args: &[String]) -> Result<u8, UsageError> {
    let Some((sub, rest)) = args.split_first() else {
        return Ok(usage());
    };
    let outcome = match sub.as_str() {
        "show" => {
            let parsed = parse(&SHOW, rest)?;
            match parsed.positional.as_slice() {
                [spec] => show(spec),
                _ => return Ok(usage()),
            }
        }
        "catalogue" => {
            let parsed = parse(&CATALOGUE, rest)?;
            match parsed.positional.as_slice() {
                [spec] => catalogue(spec, &parsed),
                _ => return Ok(usage()),
            }
        }
        "draft" => {
            let parsed = parse(&DRAFT, rest)?;
            match parsed.positional.as_slice() {
                [trace] => draft_command(trace, &parsed),
                _ => return Ok(usage()),
            }
        }
        "check" => {
            let parsed = parse(&CHECK, rest)?;
            match parsed.positional.as_slice() {
                [spec, trace] => check(spec, trace, parsed.value("--node")),
                _ => return Ok(usage()),
            }
        }
        _ => return Ok(usage()),
    };
    Ok(outcome.unwrap_or_else(|error| {
        out(&format!("❌ {error}"));
        EXIT_ERROR
    }))
}

fn usage() -> u8 {
    out(USAGE);
    EXIT_ERROR
}

/// Swift's `padding(toLength: 7, …)`: padded with spaces or cut to 7 characters.
fn column(text: &str) -> String {
    format!("{:<7}", text.chars().take(7).collect::<String>())
}

fn show(path: &str) -> Result<u8, String> {
    let contract = ApiContract::load(Path::new(path)).map_err(|e| e.to_string())?;
    out(&format!(
        "{} {}: {}",
        contract.format.as_str(),
        contract.version,
        contract.title
    ));
    for op in &contract.operations {
        let statuses: Vec<&str> = op.responses.keys().map(String::as_str).collect();
        let body = if op.request.is_some() {
            "  (JSON body)"
        } else {
            ""
        };
        out(&format!(
            "  {} {}  →  {}{body}",
            column(&op.method),
            op.path,
            statuses.join(", ")
        ));
    }
    for message in &contract.messages {
        let schema = if message.payload.is_some() {
            "  (payload schema)"
        } else {
            ""
        };
        out(&format!(
            "  {} {}  {}{schema}",
            column(message.action.as_str()),
            message.address,
            message.name
        ));
    }
    Ok(EXIT_PASSED)
}

/// The messages of an OpenAPI 3.0 or 3.1 document with their fields, as serve mode's `/catalogue` answers them.
fn catalogue(path: &str, parsed: &Parsed) -> Result<u8, String> {
    let catalogue = Catalogue::load(Path::new(path), parsed.value("--filter"));
    let catalogue = catalogue.map_err(|e| e.to_string())?;
    catalogue_out::print(&catalogue, parsed.flag("--json"));
    Ok(EXIT_PASSED)
}

fn exchanges(trace: &str, node: Option<&str>) -> Result<Vec<ObservedExchange>, String> {
    let text = std::fs::read_to_string(trace).map_err(|e| format!("cannot read {trace}: {e}"))?;
    let frames = read_frames(&text).map_err(|e| format!("{trace}: {e}"))?;
    Ok(ObservedExchange::collect(&frames, node))
}

fn draft_command(trace: &str, parsed: &Parsed) -> Result<u8, String> {
    let node = parsed.value("--node");
    let exchanges = exchanges(trace, node)?;
    if exchanges.is_empty() {
        let to = node.map(|n| format!(" to {n}")).unwrap_or_default();
        out(&format!("❌ no requests{to} in {trace}"));
        return Ok(EXIT_ERROR);
    }
    let title = parsed.value("--title").or(node).unwrap_or("Observed API");
    let drafted = draft(&exchanges, title);
    let mut document = openapi_document(&drafted);
    if let Some(into) = parsed.value("--into") {
        let existing = load_spec(Path::new(into)).map_err(|e| e.to_string())?;
        let (merged, added) = merge_draft(&drafted, &existing);
        document = merged;
        if added.is_empty() {
            err("nothing new");
        } else {
            err(&format!("added:\n  {}", added.join("\n  ")));
        }
    }
    let text = if parsed.flag("--json") {
        spec_json(&document)
    } else {
        spec_yaml(&document, &KEY_ORDER)
    };
    match parsed.value("--out") {
        Some(file) => {
            write_atomically(Path::new(file), &text)
                .map_err(|e| format!("cannot write {file}: {e}"))?;
            out(&format!(
                "✅ {} operations from {} requests → {file}",
                drafted.operations.len(),
                exchanges.len()
            ));
        }
        None => out_raw(&text),
    }
    Ok(EXIT_PASSED)
}

fn check(spec: &str, trace: &str, node: Option<&str>) -> Result<u8, String> {
    let contract = ApiContract::load(Path::new(spec)).map_err(|e| e.to_string())?;
    let exchanges = exchanges(trace, node)?;
    let mut report = ContractReport::check(&contract, &exchanges);
    report
        .validate_bodies(&contract, &exchanges, &mut SchemaValidator::new())
        .map_err(|e| e.to_string())?;
    let sections = [
        ("Not in the contract", &report.undocumented),
        ("Status not in the contract", &report.undocumented_statuses),
        ("Body breaks its schema", &report.invalid_bodies),
        ("No response", &report.unanswered),
        ("Not exercised", &report.unexercised),
    ];
    for (title, items) in sections {
        if items.is_empty() {
            continue;
        }
        out(&format!("{title}:"));
        for item in items {
            out(&format!("  {item}"));
        }
    }
    for (operation, count) in &report.exercised {
        out(&format!("✓ {operation} ×{count}"));
    }
    if report.conforms() {
        out("✅ traffic conforms (paths, methods, statuses and bodies)");
        Ok(EXIT_PASSED)
    } else {
        out("❌ traffic the contract does not describe");
        Ok(EXIT_FAILED)
    }
}
