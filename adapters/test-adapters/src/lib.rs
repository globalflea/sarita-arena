// Copyright (c) 2026 the Sarita project authors

//! Adapter programs for Sarita Arena's tests (never published), both built on the adapter library
//! (`sarita-arena-adapter`): `echo-adapter` serves the adapter protocol properly (echoing what is delivered to real
//! nodes, and driving mocks from their config; the reference "template" of an adapter built on the library),
//! `misbehaving-adapter` breaks it in one chosen way per run. `registers-unit` is no adapter: it is a unit under test that
//! speaks a described protocol over TCP ([`registers`]), and `reports-unit` one that sends datagrams of another
//! ([`reports`]).

#![deny(unsafe_code)]
#![warn(missing_docs)]

pub mod codec;
pub mod echo;
pub mod misbehave;
pub mod proto;
pub mod registers;
pub mod reports;
pub mod tls;

use std::collections::BTreeSet;

use crate::echo::EchoSettings;
use crate::proto::Capability;

/// The value after `flag` in `args`.
pub fn arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i.saturating_add(1)))
        .cloned()
}

/// `--token T`, `--without A,B` and `--faults` from `args`.
pub fn echo_settings(args: &[String]) -> Result<EchoSettings, String> {
    let mut without = BTreeSet::new();
    for name in arg(args, "--without")
        .unwrap_or_default()
        .split(',')
        .filter(|n| !n.is_empty())
    {
        let capability = Capability::from_str_name(&format!("CAPABILITY_{name}"))
            .ok_or_else(|| format!("unknown capability {name}"))?;
        without.insert(capability as i32);
    }
    Ok(EchoSettings {
        token: arg(args, "--token").unwrap_or_default(),
        without,
        faults: args.iter().any(|a| a == "--faults"),
    })
}
