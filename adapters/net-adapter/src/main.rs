// Copyright (c) 2026 the Sarita project authors

//! `sarita-arena-net-adapter`: HTTP and MQTT as a protocol adapter.
//! The nodes of a run are served with the built-in live transports' own code (`sarita_arena_live::net`), so a
//! scenario sees the same traffic whether its protocol end runs inside Arena or here, on another machine. Each node's
//! `config { }` names what its built-in binding would (`listen`, `mqtt`, `url`, `ready`, `reset`, …); see `--help`
//! and the User Guide, chapter 18B.

#![deny(unsafe_code)]

mod adapter;
mod gate;
mod listeners;
mod nodes;
mod options;
mod pump;
mod tls;
mod value;

use std::process::ExitCode;
use std::sync::Arc;

use sarita_arena_adapter::Server;

use crate::adapter::NetAdapter;
use crate::gate::Gate;
use crate::options::{Command, USAGE};

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (listen, token_env, settings) = match options::parse(&args) {
        Ok(Command::Help) => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Command::Version) => {
            println!("sarita-arena-net-adapter {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Ok(Command::Serve {
            listen,
            token_env,
            settings,
        }) => (listen, token_env, settings),
        Err(error) => {
            eprintln!("sarita-arena-net-adapter: {error}");
            return ExitCode::from(2);
        }
    };
    let token = match token_env {
        Some(name) => match std::env::var(&name) {
            Ok(token) if !token.is_empty() => token,
            _ => {
                eprintln!(
                    "sarita-arena-net-adapter: the environment variable {name} (--token-env) is not set"
                );
                return ExitCode::from(2);
            }
        },
        None => String::new(),
    };
    let settings = Arc::new(settings);
    let gate = Gate::default();
    let server = Server::new(
        "sarita-arena-net-adapter",
        env!("CARGO_PKG_VERSION"),
        move || NetAdapter::new(Arc::clone(&settings), gate.clone()),
    )
    .token(token);
    match server.serve(listen).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sarita-arena-net-adapter: {error}");
            ExitCode::from(2)
        }
    }
}
