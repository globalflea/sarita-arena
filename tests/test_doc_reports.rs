// Copyright (c) 2026 the Sarita project authors

//! Documentation comments in reports: optional JSON fields and JUnit text, and their place in the console report and
//! in `report.txt`; without documentation, nothing of it anywhere.

mod common;

use common::runs::{ms, run};
use sarita_arena::report::{ArtifactFolder, Coverage, JUnitEntry, Report, junit_xml};

const DOCUMENTED: &str = r#"
/// # Start-up
///
/// *Fast* <b>
scenario "S" {
    topology {
        node A: "a";
    }
    /// Barrier text.
    barrier "b" requires [A] timeout 20ms;
    /// Rule text.
    rule R { at 0ms then
        /// First.
        ///   - more
        assert(false, "one");
        after 1ms { log "x";
            /// Nested.
            expect that 1 == 2 else fail "two"; }
        expect delivery A -> A: "X" within 5ms else fail "three";
        /// Passes.
        expect that 1 == 1;
    }
    invariants {
        /// Invariant text.
        always not (Event.Type == "LOG");
        scoped (scene: "Init") {
            /// Scoped text.
            always not (Event.Type == "LOG");
        }
    }
}"#;

fn plain() -> String {
    let lines = DOCUMENTED.lines();
    let kept = lines.map(|l| match l.trim_start().starts_with("///") {
        true => "", // the same line numbers
        false => l,
    });
    kept.collect::<Vec<_>>().join("\n")
}

fn report(source: &str) -> Report {
    run(source, ms(100)).0
}

#[test]
fn each_failure_carries_the_documentation_of_its_own_check() {
    let report = report(DOCUMENTED);
    let mut found: Vec<(&str, Option<&str>)> = report
        .failures
        .iter()
        .map(|f| (f.kind.as_str(), f.documentation()))
        .collect();
    found.sort();
    assert_eq!(
        found,
        [
            ("assertion", Some("First.\n  - more")),
            ("barrier", Some("Barrier text.")),
            ("expectation", None),
            ("expectation", Some("Nested.")),
            ("invariant", Some("Invariant text.")),
            ("invariant", Some("Scoped text.")),
        ]
    );
}

#[test]
fn the_json_report_has_the_optional_fields_only_with_documentation() {
    let json = report(DOCUMENTED).to_json();
    assert_eq!(json["documentation"], "# Start-up\n\n*Fast* <b>");
    assert_eq!(json["failures"][0]["documentation"], "First.\n  - more");
    assert_eq!(json["failures"][0]["ruleDocumentation"], "Rule text.");
    // Without documentation there is no such key, and every other field is the same.
    let mut stripped = json.clone();
    stripped.as_object_mut().unwrap().remove("documentation");
    for failure in stripped["failures"].as_array_mut().unwrap() {
        failure.as_object_mut().unwrap().remove("documentation");
        failure.as_object_mut().unwrap().remove("ruleDocumentation");
    }
    assert_eq!(report(&plain()).to_json(), stripped);
    let blank = report("///\n///  \nscenario \"S\" { }").to_json();
    assert!(blank.get("documentation").is_none());
}

#[test]
fn the_console_report_shows_the_scenario_text_first_and_a_failed_check_text_below_its_line() {
    let text = report(DOCUMENTED).console_text();
    let head = "📊 SCENARIO EXECUTION REPORT\n\
        ==================================================================\n   • Documentation:\n       \
        # Start-up\n\n       *Fast* <b>\n   • Status:                 FAILED ❌\n";
    assert!(text.contains(head), "{text}");
    assert!(text.contains("assertion failed: one (expected false; actual evaluated to false)\n    First.\n      - more\ntest.arena:"), "{text}");
    assert!(
        !text.contains("Passes.") && !text.contains("Rule text."),
        "{text}"
    );
    assert!(!report(&plain()).console_text().contains("Documentation"));
}

#[test]
fn junit_and_the_artifacts_carry_the_text_escaped_for_their_format() {
    let failed = report(DOCUMENTED);
    let xml = junit_xml(&[JUnitEntry::new("s.arena", &failed)], "suite", false);
    assert!(xml.contains(
        "<property name=\"documentation\" value=\"# Start-up&#10;&#10;*Fast* &lt;b&gt;\"/>"
    ));
    assert!(xml.contains("\n    First.\n      - more\n"), "{xml}");
    let folder = ArtifactFolder::of_failed_run("s.arena", 1, &failed, None, &Coverage::default());
    let (name, text) = &folder.files[0];
    assert_eq!(*name, "report.txt");
    assert!(
        text.starts_with("# Start-up\n\n*Fast* <b>\n\ntest.arena:"),
        "{text}"
    );
    assert!(text.contains("\n    Barrier text.\n"), "{text}");
    let passed = report("scenario \"S\" { }");
    let xml = junit_xml(&[JUnitEntry::new("s.arena", &passed)], "suite", false);
    assert!(xml.contains("name=\"S\"/>") && !xml.contains("<properties>"));
}
