// Copyright (c) 2026 the Sarita project authors

//! Measures how deeply nested a schema Ajv can compile within the validator's stack limit (development probe).

use sarita_arena_js::{Dialect, SchemaValidator};

fn deepest() -> usize {
    let mut v = SchemaValidator::new();
    let mut best = 0;
    for depth in [4, 8, 16, 24, 32, 40, 48, 56, 60, 64, 96, 128] {
        let mut schema = String::from(r#"{"type":"integer"}"#);
        let mut value = String::from("1");
        for _ in 0..depth {
            schema = format!(r#"{{"type":"object","properties":{{"a":{schema}}}}}"#);
            value = format!(r#"{{"a":{value}}}"#);
        }
        match v.validate(&value, &schema, Dialect::Draft2020) {
            Ok(_) => best = depth,
            Err(e) => {
                println!("depth {depth}: {e}");
                break;
            }
        }
    }
    best
}

fn main() {
    println!("main thread: deepest {}", deepest());
    let worker = std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(deepest);
    if let Ok(handle) = worker {
        println!("2 MiB thread: deepest {:?}", handle.join().ok());
    }
}
