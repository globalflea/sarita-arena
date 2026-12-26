// Copyright (c) 2026 the Sarita project authors

//! Contracts from traffic (stage 12): exchanges read back from a trace, a draft, its YAML, a merge into a document,
//! and `contract check` with body validation (Swift `ContractTests.draftAndCheck`, `merge`,
//! `SchemaValidatorTests.contractBodies`).

mod common;

use common::bench::Bench;
use common::runs::ms;
use sarita_arena::contract::{
    ApiContract, ContractReport, HttpOperation, KEY_ORDER, ObservedExchange, draft, merge_draft,
    openapi_document, parse_spec, spec_json, spec_yaml,
};
use sarita_arena::value::Value;
use sarita_arena_js::SchemaValidator;

const OPENAPI: &str = include_str!("scenarios/js/contracts/gateway_doc.yaml");

fn text(v: &str) -> Value {
    Value::from(v)
}

fn names(contract: &ApiContract) -> Vec<String> {
    contract
        .operations
        .iter()
        .map(|o| format!("{} {}", o.method, o.path))
        .collect()
}

/// Traffic from a virtual run: Hub calls a mock gateway `D`.
fn traffic() -> Vec<ObservedExchange> {
    let bench = Bench::new();
    bench.write(
        "d.grl",
        r#"rule Busy { when request.method == "POST" && request.body.bay == 9 then Respond(409, { "error": "busy" }, 0); Complete(); }
rule Store { when request.method == "POST" && request.body.bay != 9 then Respond(202, { "job": request.body.id }, 0); Complete(); }
rule Get { when request.method == "GET" then Respond(200, { "id": "D", "state": "Idle" }, 0); Complete(); }"#,
    );
    let outcome = bench.run(
        r#"scenario "S" { topology { node Hub: "uut"; mock D: "d.grl"; }
            rule Go { at 10ms then
                emit Hub -> D: "POST" path "/devices/1/store" payload { "id": "J1", "bay": 3 };
                emit Hub -> D: "POST" path "/devices/2/store?trace=1" payload { "id": "J2", "bay": 9 };
                emit Hub -> D: "GET" path "/devices/1";
            } }"#,
        42,
        ms(1000),
    );
    let reread =
        sarita_arena::contract::read_frames(&sarita_arena::trace::json_lines(&outcome.frames))
            .expect("frames");
    assert_eq!(reread, outcome.frames);
    ObservedExchange::collect(&outcome.frames, Some("D"))
}

#[test]
fn a_draft_from_traffic_reads_back_the_same_and_checks_against_it() {
    let exchanges = traffic();
    let statuses: Vec<Option<i64>> = exchanges.iter().map(|e| e.status).collect();
    assert_eq!(statuses, [Some(202), Some(409), Some(200)]);
    assert_eq!(exchanges[1].query, ["trace"]);
    let drafted = draft(&exchanges, "D");
    assert_eq!(
        names(&drafted),
        ["GET /devices/{deviceId}", "POST /devices/{deviceId}/store"]
    );
    let store = &drafted.operations[1];
    let required = store
        .request
        .as_ref()
        .and_then(|r| r.get("required"))
        .cloned();
    assert_eq!(required, Some(Value::Array(vec![text("bay"), text("id")])));
    assert_eq!(store.responses.keys().collect::<Vec<_>>(), ["202", "409"]);
    let yaml = spec_yaml(&openapi_document(&drafted), &KEY_ORDER);
    assert!(yaml.starts_with("openapi: 3.1.0"));
    let reread = ApiContract::parse(&yaml, "draft").expect("reread");
    let paths: Vec<&str> = reread.operations.iter().map(|o| o.path.as_str()).collect();
    assert_eq!(
        paths,
        drafted
            .operations
            .iter()
            .map(|o| o.path.as_str())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        reread.operations[1].responses,
        drafted.operations[1].responses
    );
    assert!(ContractReport::check(&reread, &exchanges).conforms());
    let mut strict = reread.clone();
    strict.operations[1].responses.remove("409");
    strict
        .operations
        .push(HttpOperation::new("DELETE", "/devices/{id}"));
    let report = ContractReport::check(&strict, &exchanges);
    assert!(!report.conforms());
    assert_eq!(
        report.undocumented_statuses,
        ["POST /devices/2/store → 409"]
    );
    assert_eq!(report.unexercised, ["DELETE /devices/{id}"]);
}

#[test]
fn merging_a_draft_adds_what_is_missing_and_keeps_what_is_there() {
    let mut drafted = draft(&traffic(), "D");
    let mut put = HttpOperation::new("PUT", "/devices/{deviceId}");
    put.responses.insert("204".into(), Value::Null);
    drafted.operations.push(put);
    drafted.operations[0]
        .responses
        .insert("404".into(), Value::Null);
    let (merged, added) = merge_draft(&drafted, &parse_spec(OPENAPI, "doc").expect("doc"));
    assert_eq!(added, ["GET /devices/{id} 404", "PUT /devices/{id}"]);
    let contract = ApiContract::parse(&spec_json(&merged), "merged").expect("merged");
    assert_eq!(
        names(&contract),
        [
            "GET /devices/{id}",
            "PUT /devices/{id}",
            "POST /devices/{id}/store"
        ]
    );
    assert!(contract.operation("PUT", "/devices/1").is_some());
    let get = contract.operation("GET", "/devices/1").expect("get");
    assert_eq!(get.responses.keys().collect::<Vec<_>>(), ["200", "404"]);
    assert_eq!(
        merged.get("info").and_then(|i| i.get("title")),
        Some(&text("Device gateway"))
    );
}

#[test]
fn a_contract_check_validates_request_and_response_bodies_self_references_included() {
    let contract = ApiContract::parse(OPENAPI, "document").expect("parse");
    let body = |json: &str| parse_spec(json, "b").expect("json");
    let exchange = |path: &str, request: &str, response: &str| ObservedExchange {
        source: "Service".into(),
        target: "Gw".into(),
        method: "POST".into(),
        path: path.into(),
        query: Vec::new(),
        body: body(request),
        status: Some(202),
        response_body: Some(body(response)),
    };
    let good = exchange(
        "/devices/1/store",
        r#"{"id": "J1", "bay": 2, "next": {"id": "J2", "bay": 3}}"#,
        r#"{"job": "J1"}"#,
    );
    let bad = exchange(
        "/devices/2/store",
        r#"{"id": "J3", "next": {"id": 4, "bay": 1}}"#,
        r#"{"job": 7}"#,
    );
    let exchanges = [good, bad];
    let mut report = ContractReport::check(&contract, &exchanges);
    assert!(report.conforms());
    report
        .validate_bodies(&contract, &exchanges, &mut SchemaValidator::new())
        .expect("validate");
    assert!(!report.conforms());
    let mut found = report.invalid_bodies.clone();
    found.sort();
    assert_eq!(
        found,
        [
            "POST /devices/2/store request: (body) must have required property 'bay'",
            "POST /devices/2/store request: /next/id must be string",
            "POST /devices/2/store response 202: /job must be string",
        ]
    );
}
