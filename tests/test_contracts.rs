// Copyright (c) 2026 the Sarita project authors

//! Contracts (stage 12): reading OpenAPI and AsyncAPI, YAML scalars, `$ref`s, schema inference (Swift
//! `ContractTests`, the contract part of `RobustnessTests`).

use sarita_arena::contract::{
    ApiContract, ContractFormat, MessageAction, MessageOperation, infer_schema, parse_spec,
    template,
};
use sarita_arena::value::{Object, Value};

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

#[test]
fn openapi_3_operations_bodies_and_statuses_with_refs_resolved_and_a_self_reference_left() {
    let contract = ApiContract::parse(OPENAPI, "document").expect("parse");
    assert_eq!(contract.format, ContractFormat::OpenApi);
    assert_eq!(
        (contract.version.as_str(), contract.title.as_str()),
        ("3.1.0", "Device gateway")
    );
    assert_eq!(
        names(&contract),
        ["GET /devices/{id}", "POST /devices/{id}/store"]
    );
    let store = contract
        .operation("post", "/devices/7/store?x=1")
        .expect("store");
    assert_eq!(store.operation_id.as_deref(), Some("store"));
    let request = store.request.as_ref().expect("request");
    assert_eq!(
        request.get("required"),
        Some(&Value::Array(vec![text("id"), text("bay")]))
    );
    let mut node = Some(request);
    let mut depth = 0;
    while let Some(current) = node.filter(|n| n.get("$ref").is_none() && depth < 4) {
        node = current.get("properties").and_then(|p| p.get("next"));
        depth += 1;
    }
    assert_eq!(
        node.and_then(|n| n.get("$ref")),
        Some(&text("#/components/schemas/Job"))
    );
    let job_type = store
        .responses
        .get("202")
        .and_then(|r| r.get("properties"))
        .and_then(|p| p.get("job"));
    assert_eq!(job_type.and_then(|j| j.get("type")), Some(&text("string")));
    assert_eq!(store.responses.get("4XX"), Some(&Value::Null));
    assert_eq!(store.response_for(409).as_deref(), Some("4XX"));
    assert_eq!(store.response_for(500), None);
    assert!(contract.operation("POST", "/devices/7").is_none());
}

#[test]
fn swagger_2_asyncapi_2_and_asyncapi_3_are_read_too() {
    let swagger = ApiContract::parse(
        r#"{"swagger": "2.0", "info": {"title": "Old"}, "paths": {"/jobs": {"post": {
          "parameters": [{"in": "body", "name": "job", "schema": {"type": "object"}}],
          "responses": {"201": {"description": "c", "schema": {"type": "array"}}}}}}}"#,
        "document",
    )
    .expect("swagger");
    assert_eq!(swagger.version, "2.0");
    let first = swagger.operations.first().expect("an operation");
    assert_eq!(
        first.request.as_ref().and_then(|r| r.get("type")),
        Some(&text("object"))
    );
    assert_eq!(
        first.responses.get("201").and_then(|r| r.get("type")),
        Some(&text("array"))
    );
    let v2 = ApiContract::parse(
        "asyncapi: 2.6.0\ninfo: { title: Plant }\nchannels:\n  plant/{id}/cmd:\n    publish: { message: { name: Command, payload: { type: object } } }\n  plant/{id}/evt:\n    subscribe:\n      message:\n        oneOf:\n          - { name: Status, payload: { type: object } }\n          - { name: Fault, payload: { type: object, required: [code] } }\n",
        "document",
    )
    .expect("v2");
    assert_eq!(v2.format, ContractFormat::AsyncApi);
    let listed: Vec<String> = v2
        .messages
        .iter()
        .map(|m| format!("{} {} {}", m.action.as_str(), m.address, m.name))
        .collect();
    assert_eq!(
        listed,
        [
            "receive plant/{id}/cmd Command",
            "send plant/{id}/evt Status",
            "send plant/{id}/evt Fault"
        ]
    );
    let v3 = ApiContract::parse(
        "asyncapi: 3.0.0\ninfo: { title: Plant }\nchannels:\n  events: { address: \"plant/{id}/evt\", messages: { status: { name: Status, payload: { type: object } } } }\noperations:\n  reportStatus:\n    action: send\n    channel: { $ref: \"#/channels/events\" }\n    messages: [{ $ref: \"#/channels/events/messages/status\" }]\n",
        "document",
    )
    .expect("v3");
    let object = Value::Object(Object::from([("type".to_owned(), text("object"))]));
    assert_eq!(
        v3.messages,
        [MessageOperation {
            action: MessageAction::Send,
            address: "plant/{id}/evt".into(),
            name: "Status".into(),
            payload: Some(object)
        }]
    );
    assert!(ApiContract::parse("title: nothing", "document").is_err());
}

#[test]
fn paths_become_templates_and_schemas_are_inferred_from_every_sample() {
    assert_eq!(template("/devices/1/store"), "/devices/{deviceId}/store");
    assert_eq!(template("/orders/O-17"), "/orders/{orderId}");
    assert_eq!(template("/Device3/devices/3"), "/{p0}/devices/{deviceId}");
    let samples = parse_spec(
        r#"[{"id": "a", "n": 1, "at": "2026-11-08T10:00:00Z", "tags": ["x"]}, {"id": "b", "n": 1.5, "at": "2026-11-08T10:00:01.5+01:00"}]"#,
        "s",
    );
    // A JSON array is YAML too; read it as a list of samples.
    let Ok(Value::Array(samples)) = samples else {
        panic!("samples");
    };
    let schema = infer_schema(&samples, false);
    assert_eq!(schema.get("type"), Some(&text("object")));
    assert_eq!(
        schema.get("required"),
        Some(&Value::Array(vec![text("at"), text("id"), text("n")]))
    );
    let property = |name: &str, key: &str| {
        schema
            .get("properties")
            .and_then(|p| p.get(name))
            .and_then(|p| p.get(key))
            .cloned()
    };
    assert_eq!(property("n", "type"), Some(text("number")));
    assert_eq!(property("at", "format"), Some(text("date-time")));
    let items = schema
        .get("properties")
        .and_then(|p| p.get("tags"))
        .and_then(|t| t.get("items"));
    assert_eq!(items.and_then(|i| i.get("type")), Some(&text("string")));
    let nullable = infer_schema(&[text("x"), Value::Null], false);
    assert_eq!(
        nullable.get("type"),
        Some(&Value::Array(vec![text("null"), text("string")]))
    );
}

#[test]
fn yaml_scalars_keep_their_types() {
    let doc = parse_spec(
        "block:\n  minimum: 1\n  multipleOf: 0.5\n  nullable: true\n  example: null\nflow: { maxLength: 8, exclusive: false, quoted: \"1\", answer: yes, day: 2026-11-09 }\n",
        "d",
    )
    .expect("yaml");
    let at = |a: &str, b: &str| doc.get(a).and_then(|x| x.get(b)).cloned();
    assert_eq!(at("block", "minimum"), Some(Value::Integer(1)));
    assert_eq!(at("block", "multipleOf"), Some(Value::Real(0.5)));
    assert_eq!(at("block", "nullable"), Some(Value::Boolean(true)));
    assert_eq!(at("block", "example"), Some(Value::Null));
    assert_eq!(at("flow", "maxLength"), Some(Value::Integer(8)));
    assert_eq!(at("flow", "exclusive"), Some(Value::Boolean(false)));
    assert_eq!(at("flow", "quoted"), Some(text("1")));
    assert_eq!(at("flow", "answer"), Some(text("yes")));
    assert_eq!(at("flow", "day"), Some(text("2026-11-09")));
}

#[test]
fn a_json_pointer_with_a_negative_or_non_numeric_index_stays_an_unresolved_ref() {
    let spec = |reference: &str| {
        format!(
            "{{\"openapi\": \"3.1.0\", \"list\": [\"a\", {{\"type\": \"string\"}}], \"paths\": {{\"/x\": {{\"post\": {{\"requestBody\": {{\"content\": {{\"application/json\": {{\"schema\": {{\"$ref\": \"{reference}\"}}}}}}}}, \"responses\": {{}}}}}}}}}}"
        )
    };
    let request = |reference: &str| {
        ApiContract::parse(&spec(reference), "d")
            .expect("parse")
            .operations[0]
            .request
            .clone()
    };
    assert_eq!(
        request("#/list/1").and_then(|r| r.get("type").cloned()),
        Some(text("string"))
    );
    for reference in ["#/list/-1", "#/list/-", "#/list/x", "#/list/2"] {
        let kept = request(reference);
        assert_eq!(
            kept.and_then(|r| r.get("$ref").cloned()),
            Some(text(reference)),
            "{reference}"
        );
    }
}
