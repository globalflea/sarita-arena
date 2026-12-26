// Copyright (c) 2026 the Sarita project authors

//! Report writers: JUnit (ported from Swift `RunnerFoundationsTests`), the console report (guide 17.2), the
//! artifacts of a failed run, Foundation's JSON layout, counterexample files written by the Swift tool, and the C
//! number forms exploration prints.

mod common;

use common::runs::{ms, run};
use sarita_arena::explore::{ArenaCounterexample, c_exponent, c_general};
use sarita_arena::report::{
    ArtifactFolder, Coverage, JUnitEntry, Report, escape_attribute, escape_text, junit_xml,
    rerun_line,
};

#[test]
fn junit_lists_failures_with_locations_and_escapes_text() {
    let (report, _) = run(
        r#"scenario "S <&>" { rule R { at 0ms then assert(false, "a \"quoted\" <msg>"); } }"#,
        ms(100),
    );
    let xml = junit_xml(
        &[JUnitEntry::new("test.arena", &report)],
        "Sarita Arena",
        false,
    );
    assert!(xml.contains("<testsuites name=\"Sarita Arena\" tests=\"1\" failures=\"1\">"));
    assert!(xml.contains("name=\"S &lt;&amp;&gt;\""));
    assert!(xml.contains("<failure message=\"test.arena:1:"));
    assert!(xml.contains("&quot;quoted&quot; &lt;msg&gt;"));
    assert!(
        xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n")
            && xml.ends_with("</testsuites>\n")
    );
}

#[test]
fn junit_lists_pending_checks_as_properties_and_system_out_without_failing_or_skipping() {
    let (report, _) = run(
        r#"scenario "S" { topology { node A: "a"; } invariants { eventually within 5s: (Event.Type == "X"); } }"#,
        ms(1_000),
    );
    assert!(report.is_success);
    assert_eq!(report.pending_checks.len(), 1);
    let xml = junit_xml(
        &[JUnitEntry::new("test.arena", &report)],
        "Sarita Arena",
        true,
    );
    assert!(xml.contains("failures=\"0\""));
    assert!(xml.contains("<property name=\"pending\" value=\"⏳ [PENDING]"));
    assert!(xml.contains("<system-out>⏳ [PENDING]"));
    assert!(!xml.contains("<skipped") && !xml.contains("<failure"));
}

#[test]
fn junit_marks_flaky_entries_with_flaky_failures_or_fails_them_when_asked() {
    let (failed, _) = run(
        r#"scenario "S" { rule R { at 0ms then assert(false, "boom"); } }"#,
        ms(10),
    );
    let (passed, _) = run(
        r#"scenario "S" { rule R { at 0ms then log "fine"; } }"#,
        ms(10),
    );
    let entry = JUnitEntry {
        file: "s.arena".into(),
        report: &passed,
        earlier_attempts: vec![&failed],
    };
    let lenient = junit_xml(std::slice::from_ref(&entry), "suite", false);
    assert!(
        lenient.contains("failures=\"0\"")
            && lenient.contains("<flakyFailure message=\"test.arena:1:")
    );
    let strict = junit_xml(&[entry], "suite", true);
    assert!(strict.contains("failures=\"1\""));
    assert!(strict.contains("<failure message=\"flaky: passed on attempt 2 after test.arena:1:"));
}

#[test]
fn xml_escaping_keeps_line_breaks_in_attributes_and_replaces_characters_xml_cannot_hold() {
    assert_eq!(escape_attribute("a\nb\tc\rd"), "a&#10;b&#9;c&#13;d");
    assert_eq!(escape_text("a\nb\tc\rd"), "a\nb\tc&#13;d");
    assert_eq!(
        escape_text("ctl\u{1}\u{1b} end\u{FFFE}"),
        "ctl\u{FFFD}\u{FFFD} end\u{FFFD}"
    );
    assert_eq!(escape_attribute("<'&\">"), "&lt;&apos;&amp;&quot;&gt;");
    assert_eq!(escape_text("é ✓ 🙂"), "é ✓ 🙂");
}

#[test]
fn the_console_report_has_the_layout_of_the_guide() {
    let (report, _) = run(
        r#"scenario "Ping pong (broken)" {
            topology { node Client: "c"; node Server: "s"; link Client <-> Server [latency: 5ms]; }
            rule SendPing { at 100ms then emit Client -> Server: "PING";
                expect delivery Server -> Client: "PONG" within 50ms else fail "the server answers within 50 ms"; }
        }"#,
        ms(1_000),
    );
    let text = report.console_text();
    let rule = "==================================================================";
    let head = [
        "",
        rule,
        "📊 SCENARIO EXECUTION REPORT",
        rule,
        "   • Status:                 FAILED ❌",
        "   • Scenario Name:          Ping pong (broken)",
        "   • Active Scene:           Init",
        "",
    ]
    .join("\n");
    assert!(text.starts_with(&head), "{text}");
    let tail = [
        "   • Barriers Satisfied:     true",
        "   • Runtime Errors:          0",
        "   • Barrier Failures:        0",
        "   • Assertion Failures:      0",
        "   • Invariant Violations:    0",
        rule,
        "test.arena:",
    ]
    .join("\n");
    assert!(text.contains(&tail), "{text}");
    assert!(text.contains(&format!(
        "   • Events Processed:       {}\n",
        report.total_events_processed
    )));
    assert!(text.ends_with(
        "(expected delivery Server -> Client: \"PONG\" within 50ms; actual no matching delivery)\n"
    ));
    assert_eq!(
        rerun_line("x.arena", 7),
        "Rerun: sarita-arena-runner run x.arena --seed 7"
    );
}

#[test]
fn the_artifacts_of_a_failed_run_hold_the_failures_the_rerun_command_trace_and_coverage() {
    let (report, frames) = run(
        r#"scenario "S" { rule R { at 0ms then assert(false, "boom"); } }"#,
        ms(10),
    );
    let folder = ArtifactFolder::of_failed_run(
        "/p/dir/s.arena",
        9,
        &report,
        Some(&frames),
        &Coverage::default(),
    );
    assert_eq!(folder.name, "s-seed9");
    let names: Vec<&str> = folder.files.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, ["report.txt", "trace.jsonl", "coverage.json"]);
    let text = &folder.files[0].1;
    assert_eq!(
        text.lines().count(),
        3,
        "one failure, a blank line, the rerun command: {text}"
    );
    assert!(text.ends_with("\n\nrerun: sarita-arena-runner run /p/dir/s.arena --seed 9"));
    let aborted = Report::aborted("s.arena", "cannot read s.arena");
    let folder = ArtifactFolder::of_failed_run("s.arena", 1, &aborted, None, &Coverage::default());
    assert_eq!(
        folder.files[0].1,
        "cannot read s.arena\n\nrerun: sarita-arena-runner run s.arena --seed 1"
    );
    assert_eq!(
        folder.files.len(),
        2,
        "no trace for a run that did not load"
    );
}

#[test]
fn coverage_and_reports_use_foundations_pretty_json_layout() {
    // Recorded from the Swift tool (`--coverage` of a scenario without mocks).
    assert_eq!(
        Coverage::default().to_json_text(),
        "{\n  \"mocks\" : {\n\n  }\n}"
    );
    let (report, _) = run(r#"scenario "a/b" { topology { node A: "a"; } }"#, ms(10));
    let text = report.to_json_text();
    assert!(
        text.starts_with("{\n  \"activeScene\" : \"Init\",\n  \"allBarriersSatisfied\" : true,\n")
    );
    assert!(text.contains("  \"assertionFailures\" : [\n\n  ],\n"));
    assert!(text.contains("\"scenario\" : \"a\\/b\""));
}

#[test]
fn counterexample_files_written_by_the_swift_tool_read_back_and_write_identically() {
    for name in [
        "swift_counterexample_order_ties.json",
        "swift_counterexample_retry.json",
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/scenarios")
            .join(name);
        let text = std::fs::read_to_string(&path).expect("read");
        let file = ArenaCounterexample::decoded(&text).expect("decode");
        assert_eq!(file.encoded(), text, "{name}");
    }
}

#[test]
fn counterexample_files_of_another_version_or_with_impossible_values_are_refused() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/scenarios/swift_counterexample_retry.json");
    let text = std::fs::read_to_string(path).expect("read");
    let version = text.replacen("\"version\" : 1\n}", "\"version\" : 2\n}", 1);
    assert!(
        ArenaCounterexample::decoded(&version)
            .unwrap_err()
            .to_string()
            .contains("version 2 is not supported")
    );
    let huge = text.replace(
        "\"maxDurationMicros\" : 5000000",
        "\"maxDurationMicros\" : -5",
    );
    assert!(ArenaCounterexample::decoded(&huge).is_err());
    let loss = text.replacen(
        "{\n  \"changedMessages\"",
        "{\n  \"assumedLoss\" : 1.5,\n  \"changedMessages\"",
        1,
    );
    assert_ne!(loss, text);
    assert!(
        ArenaCounterexample::decoded(&loss)
            .unwrap_err()
            .to_string()
            .contains("between 0 and 1")
    );
    assert!(ArenaCounterexample::decoded("[]").is_err());
    assert!(ArenaCounterexample::decoded("{").is_err());
}

#[test]
fn numbers_are_printed_as_c_printf_prints_them() {
    assert_eq!(c_exponent(1e-4, 1), "1.0e-04");
    assert_eq!(c_exponent(0.01, 1), "1.0e-02");
    assert_eq!(c_exponent(1.0, 1), "1.0e+00");
    assert_eq!(c_exponent(2.5e-12, 1), "2.5e-12");
    assert_eq!(c_general(0.01), "0.01");
    assert_eq!(c_general(0.0001), "0.0001");
    assert_eq!(c_general(1e-5), "1e-05");
    assert_eq!(c_general(0.5), "0.5");
    assert_eq!(c_general(1.0), "1");
    assert_eq!(c_general(0.0), "0");
    assert_eq!(c_general(123_456_789.0), "1.23457e+08");
}
