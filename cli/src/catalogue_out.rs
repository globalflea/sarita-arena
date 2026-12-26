// Copyright (c) 2026 the Sarita project authors

//! A message catalogue printed: as JSON (what serve mode answers) or as text, each message with its fields. Used by
//! `contract catalogue` and `protocols --catalogue`.

use sarita_arena::contract::{Catalogue, Entry, Field};
use serde_json::Value;

use crate::out::{display, out};

/// Prints `catalogue`.
pub fn print(catalogue: &Catalogue, json: bool) {
    if json {
        out(&serde_json::to_string_pretty(&catalogue.to_json()).unwrap_or_default());
        return;
    }
    let mut lines = Vec::new();
    let version = catalogue.version.as_ref();
    let version = version.map_or(String::new(), |version| format!(" {version}"));
    let count = catalogue.total;
    let messages = if count == 1 { "message" } else { "messages" };
    lines.push(format!("{}{version}: {count} {messages}", catalogue.title));
    let mut tag = None;
    for entry in &catalogue.entries {
        let own = entry.tags.first();
        if !catalogue.tags.is_empty() && (own != tag || lines.len() == 1) {
            lines.push(own.map_or("without a tag:".to_owned(), |tag| format!("{tag}:")));
            tag = own;
        }
        lines.push(format!("  {}", title(entry)));
        for field in &entry.fields {
            fields(field, &mut lines);
        }
        let answers: Vec<&str> = entry
            .answers
            .iter()
            .filter_map(|answer| {
                let name = answer
                    .details
                    .get("status")
                    .or(answer.details.get("message"));
                name.and_then(Value::as_str)
            })
            .collect();
        if !answers.is_empty() {
            lines.push(format!("      answers: {}", answers.join(", ")));
        }
    }
    if catalogue.truncated() {
        let shown = catalogue.entries.len();
        lines.push(format!(
            "… the first {shown} of {count}; --filter TEXT narrows them"
        ));
    }
    for problem in &catalogue.problems {
        let place = problem.place;
        let place = place.map_or(String::new(), |(line, column)| {
            format!("line {line} column {column}, ")
        });
        lines.push(format!("⚠️ {place}{}: {}", problem.at, problem.message));
    }
    let lines: Vec<String> = lines.iter().map(|line| display(line)).collect();
    out(&lines.join("\n"));
}

/// Prints the messages of the description called `name`; the exit code.
#[cfg(feature = "live")]
pub fn described(
    registry: &sarita_arena_live::packs::Registry,
    name: &str,
    parsed: &crate::args::Parsed,
) -> u8 {
    use sarita_arena_live::packs::Source;

    use crate::out::err;
    use crate::{EXIT_ERROR, EXIT_FAILED, EXIT_PASSED};

    let (code, message) = match registry.find(name).map(|pack| pack.map(|p| &p.source)) {
        Err(clash) => (EXIT_FAILED, clash),
        Ok(Some(Source::Description { checked, file, .. })) => match checked {
            Ok(protocol) => {
                let catalogue = Catalogue::described(protocol, parsed.value("--filter"));
                print(&catalogue, parsed.flag("--json"));
                return EXIT_PASSED;
            }
            Err(failure) => {
                err(&display(&failure.report(&file.display().to_string())));
                return EXIT_FAILED;
            }
        },
        Ok(Some(_)) => (
            EXIT_ERROR,
            format!("'{name}' has no description, so its messages are not known"),
        ),
        Ok(None) => {
            let known = registry.packs().iter().map(|pack| pack.name.as_str());
            let known: Vec<&str> = known.collect();
            let known = known.join(", ");
            let text = format!("no protocol pack is called '{name}' (known: {known})");
            (EXIT_ERROR, text)
        }
    };
    err(&format!("❌ {}", display(&message)));
    code
}

/// The identifier, and what it stands for when it does not say so.
fn title(entry: &Entry) -> String {
    let text = |key: &str| entry.details.get(key).and_then(Value::as_str);
    let mut said = entry.id.clone();
    let what = match (text("method"), text("path"), text("direction")) {
        (Some(method), Some(path), _) => format!("{method} {path}"),
        (_, _, Some(direction)) => direction.to_owned(),
        _ => String::new(),
    };
    if what != said {
        said = format!("{said}  ({what})");
    }
    if let Some(summary) = text("summary") {
        said = format!("{said}  {summary}");
    }
    said
}

/// One line for a field, then those inside it.
fn fields(field: &Field, lines: &mut Vec<String>) {
    let place = field.place.as_str();
    let inside = if field.path.is_empty() {
        field.name.as_deref().unwrap_or_default()
    } else {
        &field.path
    };
    let name = if inside.is_empty() {
        place.to_owned()
    } else {
        format!("{place} {inside}")
    };
    let mut said = vec![field.kind.clone()];
    let shown = |key: &str| {
        field.detail(key).map(|value| match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        })
    };
    if field.required {
        said.push("required".to_owned());
    }
    if let Some(derived) = field.detail("derived") {
        said.push(match (&derived["kind"], &derived["value"]) {
            (Value::String(kind), Value::Null) => format!("computed ({kind})"),
            (_, value) => format!("always {value}"),
        });
    }
    match (shown("minimum"), shown("maximum")) {
        (Some(least), Some(most)) => said.push(format!("{least} to {most}")),
        (Some(least), None) => said.push(format!("at least {least}")),
        (None, Some(most)) => said.push(format!("at most {most}")),
        (None, None) => {}
    }
    if let Some(values) = field.detail("enum").and_then(Value::as_array) {
        let values = values.iter().map(|value| match &value["value"] {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        });
        said.push(values.collect::<Vec<_>>().join("|"));
    }
    if let Some(unit) = shown("unit") {
        said.push(unit);
    }
    if let Some(default) = shown("default") {
        said.push(format!("default {default}"));
    }
    if let Some(choice) = &field.choice {
        let forms = choice.alternatives.iter().map(|form| form.name.clone());
        let forms: Vec<String> = choice.chosen.iter().cloned().chain(forms).collect();
        said.push(format!("{} by {}", forms.join("|"), choice.on.join(", ")));
    }
    if let Some(reason) = &field.raw {
        said.push(format!("raw: {reason}"));
    }
    lines.push(format!("      {name}: {}", said.join(", ")));
    let item = field.item.as_deref();
    for inner in field.fields.iter().chain(item) {
        fields(inner, lines);
    }
}
