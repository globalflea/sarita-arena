// Copyright (c) 2026 the Sarita project authors

//! Generates the adapter protocol's messages and server from the workspace's `proto/` folder (protox: a protobuf
//! compiler in Rust, so no `protoc` is needed).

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
    tonic_prost_build::configure()
        .build_server(true)
        .build_client(false)
        .build_transport(false)
        .compile_fds_with_config(descriptors, config)?;
    Ok(())
}
