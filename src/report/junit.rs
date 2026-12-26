// Copyright (c) 2026 the Sarita project authors

//! JUnit XML, the test-report format CI systems read (GitHub Actions, GitLab, Jenkins, Azure DevOps), laid out as
//! the Swift runner writes it: one `<testcase>` per scenario (per seed in a sweep), its failures in compiler style,
//! pending checks as properties and in `<system-out>`, the scenario's documentation comment as a property, and the Surefire flaky elements suites use.
//!
//! Unlike Swift's writer, text is escaped for XML 1.0 completely: line breaks and tabs in attribute values become
//! character references (a parser would otherwise turn them into spaces), and characters XML 1.0 cannot hold at
//! all (most control characters, unpaired-surrogate stand-ins, U+FFFE, U+FFFF) become U+FFFD.

use super::Report;

/// One scenario's result.
#[derive(Debug, Clone, PartialEq)]
pub struct JUnitEntry<'r> {
    /// The `classname`: the scenario file (or `seed N` in a sweep).
    pub file: String,
    /// The final attempt's report.
    pub report: &'r Report,
    /// Failed attempts before `report` (suite retries).
    pub earlier_attempts: Vec<&'r Report>,
}

impl<'r> JUnitEntry<'r> {
    /// An entry with no earlier attempts.
    pub fn new(file: impl Into<String>, report: &'r Report) -> Self {
        JUnitEntry {
            file: file.into(),
            report,
            earlier_attempts: Vec::new(),
        }
    }

    /// Failed, then passed on a retry.
    pub fn is_flaky(&self) -> bool {
        self.report.is_success && !self.earlier_attempts.is_empty()
    }
}

/// The JUnit document for `entries`, ending in a newline. A flaky entry passes with `<flakyFailure>` elements, or
/// fails when `fail_on_flaky`; an entry that failed every attempt carries `<rerunFailure>` for the earlier ones.
pub fn junit_xml(entries: &[JUnitEntry<'_>], suite_name: &str, fail_on_flaky: bool) -> String {
    let failed = entries
        .iter()
        .filter(|e| !e.report.is_success || (fail_on_flaky && e.is_flaky()))
        .count();
    let name = escape_attribute(suite_name);
    let tests = entries.len();
    let mut lines = vec![
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>".to_owned(),
        format!("<testsuites name=\"{name}\" tests=\"{tests}\" failures=\"{failed}\">"),
        format!("  <testsuite name=\"{name}\" tests=\"{tests}\" failures=\"{failed}\">"),
    ];
    for entry in entries {
        let report = entry.report;
        let open = format!(
            "    <testcase classname=\"{}\" name=\"{}\"",
            escape_attribute(&entry.file),
            escape_attribute(&report.scenario_name)
        );
        let pending = &report.pending_checks;
        let documentation = report.documentation();
        let plain = pending.is_empty() && documentation.is_none();
        if report.is_success && entry.earlier_attempts.is_empty() && plain {
            lines.push(format!("{open}/>"));
            continue;
        }
        lines.push(format!("{open}>"));
        if !plain {
            // Schema order: properties first, system-out after failures.
            lines.push("      <properties>".to_owned());
            lines.extend(documentation.map(|text| {
                format!(
                    "        <property name=\"documentation\" value=\"{}\"/>",
                    escape_attribute(text)
                )
            }));
            lines.extend(pending.iter().map(|check| {
                format!(
                    "        <property name=\"pending\" value=\"{}\"/>",
                    escape_attribute(check)
                )
            }));
            lines.push("      </properties>".to_owned());
        }
        if !report.is_success {
            lines.push(element("failure", report, ""));
        } else if fail_on_flaky
            && entry.is_flaky()
            && let Some(first) = entry.earlier_attempts.first()
        {
            let prefix = format!(
                "flaky: passed on attempt {} after ",
                entry.earlier_attempts.len().saturating_add(1)
            );
            lines.push(element("failure", first, &prefix));
        }
        let rerun_tag = if report.is_success {
            "flakyFailure"
        } else {
            "rerunFailure"
        };
        for attempt in &entry.earlier_attempts {
            lines.push(element(rerun_tag, attempt, ""));
        }
        if !pending.is_empty() {
            lines.push(format!(
                "      <system-out>{}</system-out>",
                escape_text(&pending.join("\n"))
            ));
        }
        lines.push("    </testcase>".to_owned());
    }
    lines.push("  </testsuite>".to_owned());
    lines.push("</testsuites>".to_owned());
    let mut xml = lines.join("\n");
    xml.push('\n');
    xml
}

fn element(tag: &str, report: &Report, prefix: &str) -> String {
    let first = report.failures.first();
    let summary = first.map_or_else(
        || {
            report
                .failure_reason
                .clone()
                .unwrap_or_else(|| "scenario failed".to_owned())
        },
        |failure| failure.compiler_style(),
    );
    let kind = first.map_or("failure", |failure| failure.kind.as_str());
    let body = if report.failures.is_empty() {
        report.failure_reason.clone().unwrap_or_default()
    } else {
        report
            .failures
            .iter()
            .map(|failure| failure.documented_style())
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "      <{tag} message=\"{}\" type=\"{}\">{}</{tag}>",
        escape_attribute(&format!("{prefix}{summary}")),
        escape_attribute(kind),
        escape_text(&body)
    )
}

/// Text for an attribute value: markup characters as entities; tab, line feed and carriage return as character
/// references, so they survive attribute-value normalisation; characters XML 1.0 forbids as U+FFFD.
pub fn escape_attribute(text: &str) -> String {
    escape(text, true)
}

/// Element content: markup characters as entities (tab and line breaks kept); characters XML 1.0 forbids as
/// U+FFFD.
pub fn escape_text(text: &str) -> String {
    escape(text, false)
}

fn escape(text: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' if attribute => out.push_str("&#9;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' | '\n' => out.push(c),
            c if is_xml_char(c) => out.push(c),
            _ => out.push('\u{FFFD}'),
        }
    }
    out
}

/// XML 1.0's `Char` production (tab, line feed and carriage return are handled before).
fn is_xml_char(c: char) -> bool {
    matches!(u32::from(c), 0x20..=0xD7FF | 0xE000..=0xFFFD | 0x1_0000..=0x10_FFFF)
}
