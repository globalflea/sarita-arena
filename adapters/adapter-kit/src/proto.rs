// Copyright (c) 2026 the Sarita project authors

//! The adapter protocol's messages and gRPC service, generated from
//! `proto/sarita/arena/adapter/v1/adapter.proto` (its comments are the specification). Most adapters never touch
//! these: the [`Adapter`](crate::Adapter) trait and the [`Arena`](crate::Arena) handle use this crate's own types.

#![allow(
    missing_docs,
    unreachable_pub,
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    rustdoc::all
)]

tonic::include_proto!("sarita.arena.adapter.v1");
