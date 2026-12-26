// Copyright (c) 2026 the Sarita project authors

//! `sarita-arena-serve`: serve mode of `sarita-arena-runner`, the tool as a local HTTP server. Read-only: under
//! `/api/v1`, `GET /info`, `/files`,
//! `/file`, `/trace` and `/report`, all inside one root folder, behind a Host check and an optional bearer token; and
//! the web interface at `/` (the files of `web/dist` embedded at build time, or a placeholder page);
//! filter expressions on `/trace` (`where=`, `highlight=`) and `/filter`, which checks one; and `/catalogue/sources`
//! and `/catalogue`, the messages of an OpenAPI file or a described protocol with their fields.
//!
//! The server is a value: [`Server::start`] binds (port 0 allowed) inside a Tokio runtime, [`Server::stop`] stops it
//! gracefully. [`serve_until_signal`] is what the command line calls: its own runtime, until SIGINT or SIGTERM.
//! Errors are answered as `{ "error": { "kind", "message", "location" } }` with the kinds of [`ErrorKind`].

#![deny(unsafe_code)]
#![warn(missing_docs)]

mod catalogue;
mod error;
mod files;
mod filter;
mod guard;
mod kind;
mod query;
mod root;
mod routes;
mod server;
mod sources;
mod trace;
mod ui;

pub use error::ErrorKind;
pub use kind::FileKind;
pub use server::{DEFAULT_LISTEN, ServeConfig, ServeError, Server, serve_until_signal};
pub use ui::UiFiles;
