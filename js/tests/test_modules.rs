// Copyright (c) 2026 the Sarita project authors

//! Mock modules: exports, functions, handlers, imports, errors and limits (Swift `MockScriptTests`,
//! `ScriptRobustnessTests`).

mod common;

use common::{fixed, module, scratch, write};
use sarita_arena_js::{ExportKind, ScriptError, ScriptModule};

const SDK: &str =
    r#"import { defineMock, defineMachine, respond, set, log } from "@sarita-arena/sdk";"#;

#[test]
fn a_module_describes_its_functions_handlers_and_machine() {
    let dir = scratch();
    write(
        &dir,
        "geometry.mjs",
        "export const distance = (bay) => bay * 2;\n",
    );
    let file = write(
        &dir,
        "device.mjs",
        &format!(
            r#"{SDK}
import {{ distance }} from "./geometry.mjs";
export default defineMock({{
  functions: {{ TravelTime: (bay) => 1000 + distance(bay) * 100, Roll: () => Math.random() }},
  handlers: {{ accept(ctx) {{ return [respond(202, {{ bay: ctx.args[0] }}), set("stored", 1), log("ok")]; }} }},
}});"#
        ),
    );
    let mut m = ScriptModule::load(&file).expect("load");
    assert_eq!(m.exports().kind, ExportKind::Mock);
    assert_eq!(m.exports().functions, ["Roll", "TravelTime"]);
    assert_eq!(m.exports().handlers, ["accept"]);
    assert_eq!(
        m.call_function("TravelTime", "[3]", 0.0, fixed(0.0))
            .expect("call"),
        "1600"
    );
    assert_eq!(
        m.call_function("Roll", "[]", 0.0, fixed(0.25))
            .expect("call"),
        "0.25"
    );
    let effects = m
        .call_handler("accept", r#"{"args":[7]}"#, 0.0, fixed(0.0))
        .expect("call");
    assert_eq!(
        effects,
        r#"[{"effect":"respond","status":202,"body":{"bay":7},"headers":{},"delayMs":0},{"effect":"set","fact":"stored","value":1},{"effect":"log","text":"ok"}]"#
    );
    let machine = module(&format!(
        r#"{SDK} export default defineMachine({{ initial: "Idle", states: {{ Idle: {{}} }}, functions: {{ F: () => 1 }} }});"#
    ));
    let m = ScriptModule::load(&machine).expect("load");
    assert_eq!(m.exports().kind, ExportKind::Machine);
    assert_eq!(m.exports().functions, ["F"]);
    assert_eq!(
        m.exports().machine_json.as_deref(),
        Some(r#"{"initial":"Idle","states":{"Idle":{}}}"#)
    );
}

#[test]
fn a_throwing_handler_reports_its_message_and_location() {
    let file = module(&format!(
        r#"{SDK}
export default defineMock({{ handlers: {{ boom() {{ throw new Error("jammed"); }} }} }});"#
    ));
    let mut m = ScriptModule::load(&file).expect("load");
    let Err(ScriptError::Exception(text)) = m.call_handler("boom", "{}", 0.0, fixed(0.0)) else {
        panic!("the handler did not throw");
    };
    assert!(text.starts_with("Error: jammed (at boom ("), "{text}");
    assert!(text.contains("m.mjs:2:"), "{text}");
    let Err(ScriptError::Exception(text)) = m.call_handler("nope", "{}", 0.0, fixed(0.0)) else {
        panic!("an unknown handler was called");
    };
    assert!(
        text.starts_with("Error: handler 'nope' is not defined in the module"),
        "{text}"
    );
}

#[test]
fn runaway_recursive_and_greedy_calls_are_stopped_and_the_module_stays_usable() {
    let file = module(&format!(
        r#"{SDK}
export default defineMock({{ functions: {{
  Spin: () => {{ for (;;) {{}} }},
  Deep: () => {{ const r = (n) => r(n + 1) + 1; return r(0); }},
  Greedy: () => {{ const a = []; for (;;) a.push("x".repeat(4096)); }},
  Regex: () => /(a+)+$/.test("a".repeat(40) + "b"),
  Ok: () => 1,
}} }});"#
    ));
    let mut m = ScriptModule::load(&file).expect("load");
    for (name, wanted) in [
        ("Spin", "interrupted"),
        ("Deep", "stack"),
        ("Greedy", "memory"),
        ("Regex", "interrupted"),
    ] {
        let started = std::time::Instant::now();
        let result = m.call_function(name, "[]", 0.0, fixed(0.0));
        let Err(ScriptError::Exception(text)) = result else {
            panic!("{name} was not stopped: {result:?}");
        };
        assert!(text.to_lowercase().contains(wanted), "{name}: {text}");
        assert!(started.elapsed().as_secs() < 30, "{name} took too long");
        assert_eq!(
            m.call_function("Ok", "[]", 0.0, fixed(0.0)).as_deref(),
            Ok("1")
        );
    }
}

#[test]
fn broken_modules_are_load_errors() {
    let cases = [
        ("export default {", "SyntaxError"),
        (
            r#"import x from "./nowhere.mjs"; export default x;"#,
            "cannot load module",
        ),
        (
            r#"throw new Error("at load"); export default 1;"#,
            "at load",
        ),
        ("for (;;) {} export default 1;", "interrupted"),
        (
            r#"export default { get kind() { throw new Error("no describe"); } };"#,
            "no describe",
        ),
    ];
    for (source, wanted) in cases {
        let error = ScriptModule::load(&module(source)).expect_err(source);
        assert!(error.to_string().contains(wanted), "{source}: {error}");
    }
    // A module without a default export does not link (as in Swift); one whose default export is not a mock is
    // a mock with no functions or handlers.
    let error = ScriptModule::load(&module("const x = 1;")).expect_err("loaded");
    assert!(
        error
            .to_string()
            .contains("Could not find export 'default'"),
        "{error}"
    );
    let m = ScriptModule::load(&module("export default 42;")).expect("load");
    assert_eq!(m.exports().kind, ExportKind::Mock);
    assert!(m.exports().functions.is_empty() && m.exports().handlers.is_empty());
}

#[test]
fn text_with_nul_and_line_separators_crosses_whole() {
    let file = module(&format!(
        r#"{SDK} export default defineMock({{ functions: {{ Echo: (s) => s.length + ":" + s }} }});"#
    ));
    let mut m = ScriptModule::load(&file).expect("load");
    let result = m
        .call_function("Echo", "[\"a\\u0000b\u{2028}é\"]", 0.0, fixed(0.0))
        .expect("call");
    assert_eq!(result, "\"5:a\\u0000b\u{2028}é\"");
    let missing = module("import x from \"./missing\\nfile\u{2028}.mjs\"; export default x;");
    let error = ScriptModule::load(&missing).expect_err("loaded");
    let text = error.to_string();
    assert!(
        text.contains("cannot load module") && text.contains("missing\nfile\u{2028}.mjs"),
        "{text}"
    );
}
