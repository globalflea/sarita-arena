// Copyright (c) 2026 the Sarita project authors

//! Named values: the grammar of `expect delivery … as name`, `shell … as name` and `http … as
//! name`, their printed form (a round trip), and every load error of the one namespace of `as` names.

mod common;

use sarita_arena::lang::{ImportResolver, analyze, parse_scenario, print_scenario};

fn errors(source: &str) -> String {
    let scenario = ImportResolver::new(vec![])
        .resolve_source(source, "test.arena", &std::env::temp_dir())
        .expect("parse");
    match analyze(&scenario) {
        Ok(_) => String::new(),
        Err(errors) => errors.to_string(),
    }
}

const TOPOLOGY: &str = r#"topology { node Panel: "client"; node Service: "server"; }"#;

fn scenario(rules: &str) -> String {
    format!("scenario \"S\" {{\n    {TOPOLOGY}\n{rules}\n}}\n")
}

#[test]
fn the_new_forms_parse_and_print_back_to_the_same_tree() {
    let text = scenario(
        r#"    rule R { at 1s then
        expect delivery Panel -> Service: "POST" "/task" where body.id == 7 times 2 as first within 2s else fail "seen";
        shell "./rows.sh --count" timeout 3s as rows;
        http POST "${Service.url}/task" headers { "x-try": "1" } payload { "id": first.body.id } timeout 2s as call;
        http get "http://127.0.0.1:1/x" timeout 1s as plain;
        require that rows.exit == 0 && rows.json.count == 1 && call.status == 200;
    }"#,
    );
    let parsed = parse_scenario(&text, "t.arena").expect("parse");
    let printed = print_scenario(&parsed);
    for form in [
        r#"expect delivery Panel -> Service: "POST" "/task" where (body.id == 7) times 2 as first within 2s else fail "seen";"#,
        r#"shell "./rows.sh --count" timeout 3s as rows;"#,
        r#"http POST "${Service.url}/task" headers { "x-try": "1" } payload { "id": first.body.id } timeout 2s as call;"#,
        r#"http GET "http://127.0.0.1:1/x" timeout 1s as plain;"#,
    ] {
        assert!(printed.contains(form), "{form}\nin\n{printed}");
    }
    assert_eq!(
        parse_scenario(&printed, "t.arena").expect("reparse"),
        parsed
    );
}

#[test]
fn shell_and_http_stay_usable_as_names_and_as_is_read_only_where_it_names() {
    let text = r#"scenario "S" {
    topology { node shell: "a"; node http: "b"; node timeout2: "c"; }
    rule R { at 1s then emit shell -> http: "PING" payload { "as": 1 }; expect delivery shell -> http: "PING" within 1s; }
}"#;
    let parsed = parse_scenario(text, "t.arena").expect("parse");
    assert_eq!(errors(text), "");
    assert_eq!(
        parse_scenario(&print_scenario(&parsed), "t.arena").expect("reparse"),
        parsed
    );
}

#[test]
fn malformed_actions_are_syntax_errors_that_say_what_was_expected() {
    let cases = [
        (
            r#"    rule R { at 1s then shell "x" as rows; }"#,
            "expected 'timeout' in the shell action",
        ),
        (
            r#"    rule R { at 1s then shell "x" timeout 1s; }"#,
            "expected 'as name' ending the shell action",
        ),
        (
            r#"    rule R { at 1s then shell "x" timeout 0s as rows; }"#,
            "shell (the time limit must be more than 0)",
        ),
        (
            r#"    rule R { at 1s then http "P0ST" "http://x" timeout 1s as c; }"#,
            "http (a method is 1 to 32 letters)",
        ),
        (
            r#"    rule R { at 1s then http GET timeout 1s as c; }"#,
            "expected URL string after the method",
        ),
        (
            r#"    rule R { at 1s then expect delivery Panel -> Service as within 1s; }"#,
            "expected name after 'as'",
        ),
    ];
    for (rule, wanted) in cases {
        let error = parse_scenario(&scenario(rule), "t.arena")
            .expect_err(rule)
            .to_string();
        assert!(error.contains(wanted), "{rule}: {error}");
    }
}

#[test]
fn every_load_error_of_the_names_is_located_and_says_what_is_wrong() {
    let text = scenario(
        r#"    rule A { at 1s then expect delivery Panel -> Service as first within 1s; }
    rule B { at 2s then shell "true" timeout 1s as first; }
    rule C { at 3s then emit Panel -> Service: "GET" path "/a" as call; }
    rule D { at 4s then expect delivery Service -> Panel as call within 1s; }
    rule E { at 5s then http GET "http://127.0.0.1:9/" timeout 1s as body; }
    rule F { at 6s then expect no delivery Service -> Panel as never within 1s; }
    rule G { at 7s then emit Panel -> Service: "GET" path "/b" as call; }
    invariants { always first.status != 500; }"#,
    );
    assert_eq!(
        errors(&text),
        "test.arena:9:25: duplicateExchange: 'as call' is used by more than one emit (first declared at test.arena:5:25)\n\
         test.arena:4:25: duplicateName: 'first' is declared more than once (first declared at test.arena:3:25)\n\
         test.arena:6:25: duplicateName: 'call' is declared more than once (first declared at test.arena:5:25)\n\
         test.arena:7:25: reservedName: 'body' cannot name a value: expressions already give it a meaning\n\
         test.arena:8:25: namedNoDelivery: 'as never' after 'no delivery': a delivery that must not happen cannot be named\n\
         test.arena:10:18: nameInInvariant: an invariant reads 'first', a named value; named values are read by rules and checks, not by invariants"
    );
}

#[test]
fn every_reserved_word_of_expressions_is_refused_as_a_name_except_by_an_emit() {
    // `headers` is a keyword, so it cannot follow `as` at all.
    for name in ["Shared", "Arena", "Event", "body", "status", "elapsed"] {
        let text = scenario(&format!(
            "    rule A {{ at 1s then shell \"true\" timeout 1s as {name}; }}"
        ));
        let found = errors(&text);
        assert!(
            found.contains(&format!("reservedName: '{name}' cannot name a value")),
            "{name}: {found}"
        );
        // An emit keeps its earlier rules: such a name is accepted there (guide 9.3 warns against it).
        let emit = scenario(&format!(
            "    rule A {{ at 1s then emit Panel -> Service: \"GET\" path \"/a\" as {name}; }}"
        ));
        assert_eq!(errors(&emit), "", "{name}");
    }
}
