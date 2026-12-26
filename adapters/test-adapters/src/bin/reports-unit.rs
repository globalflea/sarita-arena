// Copyright (c) 2026 the Sarita project authors

//! A unit under test that sends datagrams of the described protocol `report-stream` (test-only):
//! `reports-unit --to HOST:PORT [--count N] [--messages N] [--garbage N] [--trailing N] [--pause MS]` sends N datagrams
//! (default 1) of so many messages each (default 1), the ones numbered by `--garbage` and `--trailing` broken, and then
//! stays until it is stopped.

#![deny(unsafe_code)]

use std::process::ExitCode;
use std::time::Duration;

use sarita_arena_test_adapters::arg;
use sarita_arena_test_adapters::reports::{Reports, send};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = report(&args) {
        eprintln!("reports-unit: {error}");
        return ExitCode::from(2);
    }
    println!("reports-unit: sent");
    loop {
        std::thread::park();
    }
}

fn report(args: &[String]) -> Result<(), String> {
    let number = |flag: &str| {
        let given = arg(args, flag).map(|text| text.parse::<u8>());
        given
            .transpose()
            .map_err(|_| format!("{flag} must be a number up to 255"))
    };
    let to = arg(args, "--to").ok_or("--to HOST:PORT is missing")?;
    let reports = Reports {
        count: number("--count")?.unwrap_or(1),
        messages: number("--messages")?.unwrap_or(1),
        garbage: number("--garbage")?,
        trailing: number("--trailing")?,
    };
    let pause = Duration::from_millis(number("--pause")?.unwrap_or(1).into());
    send(&to, &reports, pause)
}
