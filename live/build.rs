// Copyright (c) 2026 the Sarita project authors

//! Generates the adapter protocol's client code from `proto/sarita/arena/adapter/v1/adapter.proto`, only when the
//! Cargo feature `adapter` is on. The schema is compiled by protox (a protobuf compiler written in Rust), so no
//! `protoc` is needed. Maps become `BTreeMap`s, so a message's debug form (the `--adapter-log` lines) is
//! deterministic.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(feature = "adapter")]
    if let Err(error) = adapter::generate() {
        println!("cargo:warning=cannot generate the adapter protocol code: {error}");
        std::process::exit(1);
    }
}

#[cfg(feature = "adapter")]
mod adapter {
    use std::path::Path;

    pub fn generate() -> Result<(), Box<dyn std::error::Error>> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../proto");
        let file = root.join("sarita/arena/adapter/v1/adapter.proto");
        println!("cargo:rerun-if-changed={}", file.display());
        let descriptors = protox::compile([&file], [&root])?;
        let mut config = tonic_prost_build::Config::new();
        config.btree_map(["."]);
        tonic_prost_build::configure()
            .build_server(false)
            .build_client(true)
            .build_transport(false)
            .compile_fds_with_config(descriptors, config)?;
        Ok(())
    }
}
