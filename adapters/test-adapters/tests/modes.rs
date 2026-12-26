// Copyright (c) 2026 the Sarita project authors

//! The adapter programs start and refuse what they cannot do (their sessions are tested from Arena's side, in
//! `live/tests/test_adapter_*.rs`). Having this test also makes `cargo test` build the two programs.

use std::process::Command;

#[test]
fn the_misbehaving_adapter_refuses_an_unknown_mode_with_exit_code_2() {
    let output = Command::new(env!("CARGO_BIN_EXE_misbehaving-adapter"))
        .args(["--mode", "nope"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("--mode must be one of no-socket, silent")
    );
}

#[test]
fn the_echo_adapter_needs_a_socket_or_a_port() {
    let output = Command::new(env!("CARGO_BIN_EXE_echo-adapter"))
        .env_remove("ARENA_ADAPTER_SOCKET")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("ARENA_ADAPTER_SOCKET is not set"));
}

#[test]
fn the_registers_unit_needs_a_port() {
    let output = Command::new(env!("CARGO_BIN_EXE_registers-unit"))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--port must be a port"));
}
