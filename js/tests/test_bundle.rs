// Copyright (c) 2026 the Sarita project authors

//! TypeScript bundling: esbuild's two pipes cannot deadlock (Swift `ScriptRobustnessTests.bundlerPipes`).

#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;

use common::{scratch, write};
use sarita_arena_js::{ScriptError, module_source};

#[test]
fn a_large_error_output_from_esbuild_is_read_without_a_deadlock() {
    let dir = scratch();
    // A stand-in for esbuild: 300 kB on stderr (well past a pipe's buffer) before anything on stdout.
    let fake = write(
        &dir,
        "node_modules/.bin/esbuild",
        "#!/bin/sh\nhead -c 300000 /dev/zero | tr '\\0' 'x' >&2\ncase \"$1\" in *fail.ts) exit 3;; esac\necho 'export default 1;'\n",
    );
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let ok = write(&dir, "ok.ts", "export default 1;\n");
    assert_eq!(module_source(&ok).expect("bundle"), "export default 1;\n");
    let failing = write(&dir, "fail.ts", "export default 1;\n");
    let Err(ScriptError::Bundling(message)) = module_source(&failing) else {
        panic!("the bundler succeeded");
    };
    assert!(message.starts_with("esbuild failed on fail.ts"));
    assert_eq!(message.matches('x').count(), 300_000);
}
