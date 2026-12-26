// Copyright (c) 2026 the Sarita project authors

//! The report as JSON, with the keys of the Swift runner's `--report json`.

use serde_json::{Map, Value as Json, json};

use super::{Failure, Report};

impl Report {
    /// The report as a JSON object with the keys of Swift's `--report json` (`scenario`, `status`, `activeScene`,
    /// `totalEvents`, `allBarriersSatisfied`, `violations`, `assertionFailures`, `barrierFailures`,
    /// `runtimeErrors`, `interrupted`, `pendingChecks`, `failures`), and `documentation` when the scenario has a
    /// documentation comment.
    pub fn to_json(&self) -> Json {
        let mut object = json!({
            "scenario": self.scenario_name,
            "status": if self.is_success { "PASSED" } else { "FAILED" },
            "activeScene": self.active_scene,
            "totalEvents": self.total_events_processed,
            "allBarriersSatisfied": self.all_barriers_satisfied,
            "violations": self.ltl_violations,
            "assertionFailures": self.assertion_failures,
            "barrierFailures": self.barrier_failures,
            "runtimeErrors": self.runtime_errors,
            "interrupted": self.interrupted,
            "pendingChecks": self.pending_checks,
            "failures": self.failures.iter().map(Failure::to_json).collect::<Vec<_>>(),
        });
        if let (Some(text), Some(fields)) = (self.documentation(), object.as_object_mut()) {
            fields.insert("documentation".into(), json!(text));
        }
        object
    }

    /// The JSON form as Swift prints it (Foundation's pretty, sorted-key form; no trailing newline).
    pub fn to_json_text(&self) -> String {
        super::swift_json::pretty(&self.to_json())
    }
}

impl Failure {
    /// One failure as the Swift runner writes it: `kind`, `message`, `timeMicros`, `seed` (as a signed 64-bit
    /// number, as Swift truncates it), `frames`, `summary`, and when known `location`, `rule`, `scene`,
    /// `expected`, `actual`, `documentation` (of the check, barrier or invariant) and `ruleDocumentation`.
    pub fn to_json(&self) -> Json {
        let mut object = Map::new();
        object.insert("kind".into(), json!(self.kind.as_str()));
        object.insert("message".into(), json!(self.message));
        object.insert("timeMicros".into(), json!(self.time.as_micros()));
        // Swift writes `Int(truncatingIfNeeded: seed)`: the same 64 bits read as a signed number.
        object.insert(
            "seed".into(),
            json!(i64::from_ne_bytes(self.seed.to_ne_bytes())),
        );
        object.insert("frames".into(), json!(self.frames));
        object.insert("summary".into(), json!(self.compiler_style()));
        if let Some(location) = &self.location {
            object.insert(
                "location".into(),
                json!({ "file": location.file, "line": location.line, "column": location.column }),
            );
        }
        for (key, value) in [
            ("rule", self.rule.as_deref()),
            ("scene", self.scene.as_deref()),
            ("expected", self.expected.as_deref()),
            ("actual", self.actual.as_deref()),
            ("documentation", self.documentation()),
            ("ruleDocumentation", self.rule_documentation()),
        ] {
            if let Some(value) = value {
                object.insert(key.into(), json!(value));
            }
        }
        Json::Object(object)
    }
}
