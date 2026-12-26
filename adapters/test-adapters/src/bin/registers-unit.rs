// Copyright (c) 2026 the Sarita project authors

//! A unit under test of the described protocol `modbus-tcp` (test-only): `registers-unit --port PORT [--after MS]`
//! listens on 127.0.0.1, at once or (a unit that starts slowly) after so many milliseconds. With `--ask HOST:PORT --read
//! ADDRESS [--count N]` it is a client instead: it reads registers there and prints the answer as JSON.

#![deny(unsafe_code)]

use std::net::TcpListener;
use std::process::ExitCode;
use std::time::Duration;

use sarita_arena_test_adapters::{arg, registers};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match arg(&args, "--ask") {
        Some(at) => ask(&at, &args),
        None => serve(&args),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("registers-unit: {error}");
            ExitCode::from(2)
        }
    }
}

fn ask(at: &str, args: &[String]) -> Result<(), String> {
    let number = |flag: &str| arg(args, flag).and_then(|n| n.parse::<u16>().ok());
    let address = number("--read").ok_or("--read must be the address of a register")?;
    // An environment gives a mock's address as `tcp://host:port`.
    let at = at.strip_prefix("tcp://").unwrap_or(at);
    let answer = registers::ask(at, address, number("--count").unwrap_or(1))?;
    println!("{answer}");
    Ok(())
}

fn serve(args: &[String]) -> Result<(), String> {
    let port = arg(args, "--port").and_then(|port| port.parse::<u16>().ok());
    let port = port.ok_or("--port must be a port of 127.0.0.1")?;
    if let Some(after) = arg(args, "--after") {
        let after = after.parse().map_err(|_| "--after must be milliseconds")?;
        std::thread::sleep(Duration::from_millis(after));
    }
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    println!("registers-unit: listening");
    registers::serve(&listener)
}
