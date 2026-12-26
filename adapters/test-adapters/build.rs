// Copyright (c) 2026 the Sarita project authors

//! Generates the misbehaving adapter's gRPC service from the workspace's `proto/` folder (protox: no `protoc`
//! needed), over the message types of the adapter library (`extern_path`), encoding through this crate's own codec
//! (`src/codec.rs`), which can also write bytes that are not protobuf.

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if let Err(error) = generate() {
        println!("cargo:warning=cannot generate the adapter protocol code: {error}");
        std::process::exit(1);
    }
}

fn generate() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../proto");
    let file = root.join("sarita/arena/adapter/v1/adapter.proto");
    println!("cargo:rerun-if-changed={}", file.display());
    let descriptors = protox::compile([&file], [&root])?;
    let mut config = tonic_prost_build::Config::new();
    config.btree_map(["."]);
    config.extern_path(".sarita.arena.adapter.v1", "::sarita_arena_adapter::proto");
    tonic_prost_build::configure()
        .build_server(true)
        .build_client(false)
        .build_transport(false)
        .codec_path("crate::codec::AdapterCodec")
        .compile_fds_with_config(descriptors, config)?;
    Ok(())
}
