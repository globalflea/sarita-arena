// Copyright (c) 2026 the Sarita project authors

//! `sarita-arena-lsp`: Language Server Protocol server over stdio for `.arena` and `.grl` files.

#![deny(unsafe_code)]
#![warn(missing_docs)]

use std::io::{self, BufReader};
use std::process::ExitCode;

use sarita_arena_lsp::Server;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    if let Some(first) = args.next() {
        match first.as_str() {
            "--version" | "-V" => {
                println!("sarita-arena-lsp {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "--help" | "-h" => {
                println!(
                    "sarita-arena-lsp {} — Language Server Protocol server over stdio for .arena and .grl files\n\
                     Usage: sarita-arena-lsp [--stdio]",
                    env!("CARGO_PKG_VERSION")
                );
                return ExitCode::SUCCESS;
            }
            "--stdio" => {}
            other => {
                eprintln!("sarita-arena-lsp: unknown option '{other}' (try --help)");
                return ExitCode::from(2);
            }
        }
    }

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut server = Server::new();
    match server.run_stdio(&mut reader, &mut writer) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("sarita-arena-lsp: {error}");
            ExitCode::from(2)
        }
    }
}
