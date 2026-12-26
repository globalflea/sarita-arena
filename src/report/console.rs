// Copyright (c) 2026 the Sarita project authors

//! The console report of `run`, as the Swift runner prints it: the report block, the coverage block and the rerun
//! line. Each function returns text; printing is the caller's.

use super::{Coverage, Report};

const RULE: &str = "==================================================================";

impl Report {
    /// The report block, from the blank line before `📊 SCENARIO EXECUTION REPORT` to the failure lines, one per
    /// line, each ending in a newline (what Swift's `printReportConsole` prints). Documentation comments are shown as
    /// written, indented: the scenario's first, a failed check's below its failure line.
    pub fn console_text(&self) -> String {
        let mut lines = vec![
            String::new(),
            RULE.to_owned(),
            "📊 SCENARIO EXECUTION REPORT".to_owned(),
            RULE.to_owned(),
        ];
        if let Some(block) = self.documentation_block("       ") {
            lines.push("   • Documentation:".to_owned());
            lines.push(block);
        }
        lines.extend([
            format!(
                "   • Status:                 {}",
                if self.is_success {
                    "PASSED ✅"
                } else {
                    "FAILED ❌"
                }
            ),
            format!("   • Scenario Name:          {}", self.scenario_name),
            format!("   • Active Scene:           {}", self.active_scene),
            format!(
                "   • Events Processed:       {}",
                self.total_events_processed
            ),
            format!(
                "   • Barriers Satisfied:     {}",
                self.all_barriers_satisfied
            ),
        ]);
        if self.interrupted {
            lines.push("   • Interrupted:            true".to_owned());
        }
        let sections: [(&str, &[String]); 4] = [
            ("Runtime Errors", &self.runtime_errors),
            ("Barrier Failures", &self.barrier_failures),
            ("Assertion Failures", &self.assertion_failures),
            ("Invariant Violations", &self.ltl_violations),
        ];
        for (title, items) in sections {
            // Swift pads to 24 characters (counted in Characters; the titles are ASCII).
            let padding = " ".repeat(24usize.saturating_sub(title.len()).max(1));
            lines.push(format!("   • {title}:{padding}{}", items.len()));
            lines.extend(items.iter().map(|item| format!("     - ⚠️ {item}")));
        }
        if !self.pending_checks.is_empty() {
            lines.push(format!(
                "   • Pending Checks:         {}",
                self.pending_checks.len()
            ));
            lines.extend(
                self.pending_checks
                    .iter()
                    .map(|item| format!("     - {item}")),
            );
        }
        lines.push(RULE.to_owned());
        lines.extend(
            self.failures
                .iter()
                .map(|failure| failure.documented_style()),
        );
        let mut text = lines.join("\n");
        text.push('\n');
        text
    }
}

impl Coverage {
    /// The coverage block a console run prints after its report when it has mocks (`\nCoverage\n` and one block
    /// per template, ending in a newline), or `None` without mocks. `title` is `Coverage` for one run and
    /// `Coverage (all runs)` for a sweep or a folder.
    pub fn console_block(&self, title: &str) -> Option<String> {
        if self.mocks.is_empty() {
            return None;
        }
        Some(format!("\n{title}\n{}\n", self.text()))
    }

    /// The `--coverage` file's text, as Swift's `JSONEncoder` writes it (no trailing newline).
    pub fn to_json_text(&self) -> String {
        super::swift_json::pretty(&self.to_json())
    }
}

/// `Rerun: sarita-arena-runner run <file> --seed <seed>`, the last line of a failed console run.
pub fn rerun_line(file: &str, seed: u64) -> String {
    format!("Rerun: sarita-arena-runner run {file} --seed {seed}")
}
