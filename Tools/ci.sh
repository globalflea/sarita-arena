#!/usr/bin/env bash
# Sarita Arena's checks, the same on a laptop and on GitHub Actions.
# Run from anywhere; works in the workspace folder. Logs go to ci-out/ (git-ignored; uploaded by the workflow).
#
#   Tools/ci.sh     build, fmt, the neutral-names check (Tools/neutral_names.py), clippy, the workspace tests (and the
#                   ignored keep-alive test), the web interface (web/: npm ci, check, test, build, then the runner
#                   with `serve` embedding it; needs Node), the Cargo feature combinations, the sibling crates' tests, the User
#                   Guide examples (Docs/UserGuide/examples/run-all.sh) and the commands it quotes
#                   (Tools/guide_commands.py), the self-tests (tests/selftest: Arena tested
#                   with Arena), the guide as one PDF (Tools/build-guide-pdf.sh --check, when typst is installed),
#                   the exploration gate, and the expected outputs (tests/expected: the outputs the Swift tool produced,
#                   frozen on 2026-11-17, and the Rust tool's own where it deliberately differs)
#
# Environment:
#   ARENA_CI_STRICT=1       fail when Node, the MQTT broker on 127.0.0.1:1883, the sample service's `mqtt` package,
#                           the Node adapter example's gRPC packages, esbuild or python3 is missing, instead of letting
#                           the tests and examples that need them skip
#   CARGO_TARGET_DIR        honoured (the Rust binary is looked for there)
#   ARENA_CI_CLEAN_SIBLINGS=1  with CARGO_TARGET_DIR: remove each sibling crate's build folder after its tests, so
#                           only one of them takes disk space at a time (the workflow sets it: GitHub's runner has
#                           about 14 GB free); nothing after those tests uses them
#   ARENA_CI_PRUNE_TESTS=1  delete the test executables in the build folder once their step has run, and build only the
#                           programs (not the tests) again after the feature combinations, so the build folder stays
#                           small (statically linked test executables are most of it; the workflow sets it)
#
# Needs python3 for the expected outputs. The tests of the crates this one is built on run when those crates are checked out
# next to this folder (sarita-core, sarita-spatial, sarita-math, sarita-stream, sarita-sim).
# A copy of the workspace may lack the User Guide, the worked example, Tools/neutral_names.py or the sibling crates: a step
# that needs a part that is not there is skipped by name and counted in the summary; with ARENA_CI_STRICT=1 it is a
# failure, and nothing is run (the rule: Tools/parts.sh).
# Exit code: 0 when every check passed, 1 otherwise. Every check runs even after one fails.
set -u
cd "$(dirname "$0")/.." || exit 2
PKG=$PWD
INCUBATOR=$(cd .. && pwd)
OUT=$PKG/ci-out
mkdir -p "$OUT"
. "$PKG/Tools/parts.sh" || exit 2
TARGET=${CARGO_TARGET_DIR:-$PKG/target}
case $TARGET in /*) ;; *) TARGET=$PKG/$TARGET ;; esac
RUST_BIN=$TARGET/debug/sarita-arena-runner
failed=""
# What went wrong in a failed step's log: the output of the failed tests (each test program lists it from `failures:` to
# its `test result:`) and compiler errors; of any other log its end. At most the last 300 lines, 400 characters of each.
what_failed() { # log
  local found
  found=$(LC_ALL=C awk '
    /^failures:$/ { inside = 1 }
    /^error(\[E[0-9]+\])?:/ && !/^error: (test failed|[0-9]+ target)/ { follow = 20 }
    inside || follow > 0 { print substr($0, 1, 400) }
    /^test result:/ { inside = 0 }
    follow > 0 { follow-- }' "$1" | tail -n 300)
  [ -n "$found" ] || found=$(tail -n 120 "$1" | LC_ALL=C cut -c 1-400)
  echo "---- what failed (from $1)"
  printf '%s\n' "$found"
  echo "----"
}
step() { # name command…
  local name=$1; shift
  echo "::group::$name"; local start=$SECONDS
  "$@" > "$OUT/$name.log" 2>&1; local code=$?
  tail -40 "$OUT/$name.log"; echo "::endgroup::"
  if [ $code -eq 0 ]; then echo "✅ $name ($((SECONDS - start)) s)"; else echo "❌ $name: exit $code ($((SECONDS - start)) s)"; failed="$failed $name"; what_failed "$OUT/$name.log"; fi
  return 0
}
# A step whose failure is reported but does not fail the run (the sibling crates' own tests: see there).
warned=""
advisory() { # name command…
  local name=$1; shift
  echo "::group::$name"; local start=$SECONDS
  "$@" > "$OUT/$name.log" 2>&1; local code=$?
  tail -40 "$OUT/$name.log"; echo "::endgroup::"
  if [ $code -eq 0 ]; then echo "✅ $name ($((SECONDS - start)) s)"; else echo "⚠️  $name: exit $code ($((SECONDS - start)) s), not counted"; warned="$warned $name"; fi
  return 0
}
skipped=0
skip() { # name reason
  echo "⏭️  $1 skipped: $2"; skipped=$((skipped + 1))
}
# Whether the parts of the workspace a step needs are in this copy (Tools/parts.sh). When one is not: the step is
# skipped, or, with ARENA_CI_STRICT=1, failed; the caller does not run it.
left_out=""
in_copy() { # name part…
  local name=$1 part; shift
  part=$(missing_part "$@") || return 0
  if [ "${ARENA_CI_STRICT:-0}" = 1 ]; then
    echo "❌ $name: $part is missing (ARENA_CI_STRICT=1: no step may be skipped)"; failed="$failed $name"
  else
    echo "⏭ $name: skipped ($part is not in this copy)"; skipped=$((skipped + 1)); left_out="$left_out"$'\n'"  $name: needs $part"
  fi
  return 1
}
# With ARENA_CI_STRICT=1 a copy that lacks a part cannot pass, so it fails here, before anything is built.
GUIDE=Docs/UserGuide; WORKED_EXAMPLE=Examples/WorkedExample; NAMES=Tools/neutral_names.py
SIBLINGS="sarita-core sarita-spatial sarita-math sarita-stream sarita-sim"
if [ "${ARENA_CI_STRICT:-0}" = 1 ]; then
  # shellcheck disable=SC2086 # one word per crate
  in_copy whole-workspace $GUIDE $WORKED_EXAMPLE Docs/Design $NAMES $(printf '../%s ' $SIBLINGS) || exit 1
fi

# What this machine has. The live tests and examples skip without Node or a broker; the TypeScript test without esbuild.
uname -sm
rustc --version; cargo --version
have_node=no; command -v node > /dev/null && have_node="yes ($(node --version))"
# esbuild as both tools look for it: node_modules/.bin/esbuild in this folder or above, else on the PATH.
find_esbuild() {
  local d=$PKG
  while :; do
    [ -x "$d/node_modules/.bin/esbuild" ] && { echo "$d/node_modules/.bin/esbuild"; return 0; }
    [ "$d" = / ] && break; d=$(dirname "$d")
  done
  command -v esbuild
}
esbuild_bin=$(find_esbuild)
have_esbuild=no; [ -n "$esbuild_bin" ] && have_esbuild="yes ($("$esbuild_bin" --version 2> /dev/null), $esbuild_bin)"
broker_up() {
  if command -v nc > /dev/null; then nc -z -w 2 127.0.0.1 1883 > /dev/null 2>&1; else (exec 3<> /dev/tcp/127.0.0.1/1883) 2> /dev/null; fi
}
have_broker=no; broker_up && have_broker=yes
SAMPLE=$PKG/Examples/SampleUUT
if [ ! -d "$SAMPLE/node_modules/mqtt" ] && command -v npm > /dev/null && [ -f "$SAMPLE/package-lock.json" ]; then
  echo "installing the sample service's npm packages (Examples/SampleUUT, git-ignored)"
  (cd "$SAMPLE" && npm ci --no-audit --no-fund --loglevel=error) > "$OUT/npm-sample.log" 2>&1 || echo "npm ci failed (see $OUT/npm-sample.log)"
fi
have_mqtt=no; [ -d "$SAMPLE/node_modules/mqtt" ] && have_mqtt=yes
# The Node adapter example (adapters/examples/node-echo): its gRPC packages, the same way (git-ignored node_modules).
NODE_ADAPTER=$PKG/adapters/examples/node-echo
if [ ! -d "$NODE_ADAPTER/node_modules/@grpc/grpc-js" ] && command -v npm > /dev/null && [ -f "$NODE_ADAPTER/package-lock.json" ]; then
  echo "installing the Node adapter example's npm packages (adapters/examples/node-echo, git-ignored)"
  (cd "$NODE_ADAPTER" && npm ci --no-audit --no-fund --loglevel=error) > "$OUT/npm-node-adapter.log" 2>&1 || echo "npm ci failed (see $OUT/npm-node-adapter.log)"
fi
have_grpc=no; [ -d "$NODE_ADAPTER/node_modules/@grpc/grpc-js" ] && [ -d "$NODE_ADAPTER/node_modules/@grpc/proto-loader" ] && have_grpc=yes
have_python=no; command -v python3 > /dev/null && have_python="yes ($(python3 --version 2>&1))"
echo "node: $have_node; MQTT broker on 127.0.0.1:1883: $have_broker; sample service's mqtt package: $have_mqtt; Node adapter's gRPC packages: $have_grpc; esbuild: $have_esbuild; python3: $have_python"
prerequisites() {
  local ok=0 what
  for what in "node:$have_node" "broker:$have_broker" "mqtt package:$have_mqtt" "grpc packages:$have_grpc" "esbuild:$have_esbuild" "python3:$have_python"; do
    case $what in *:no) echo "missing: ${what%:no}"; ok=1 ;; *) echo "present: $what" ;; esac
  done
  return $ok
}
if [ "${ARENA_CI_STRICT:-0}" = 1 ]; then step prerequisites prerequisites; fi

step build cargo build --workspace --all-targets --locked
step fmt cargo fmt --check -p sarita-arena -p sarita-arena-cli -p sarita-arena-js -p sarita-arena-live \
  -p sarita-arena-adapter -p sarita-arena-test-adapters -p sarita-arena-net-adapter -p sarita-arena-serve \
  -p sarita-arena-lsp -p sarita-arena-wire
# Neutral names: a script that is not in this repository looks for names that do not belong into a general tool.
if ! in_copy neutral-names $NAMES; then :
elif [ "$have_python" = no ] && [ "${ARENA_CI_STRICT:-0}" != 1 ]; then
  skip neutral-names "python3 is not installed"
else
  step neutral-names python3 "$PKG/Tools/neutral_names.py" "$PKG"
fi
step clippy cargo clippy --workspace --all-targets --locked -- -D warnings
# The adapter library with its optional `json` feature (clippy, its tests and doc tests).
step adapter-library bash -c 'cargo clippy -p sarita-arena-adapter --all-targets --all-features --locked -- -D warnings && cargo test -p sarita-arena-adapter --all-features --locked'
step tests cargo test --workspace --no-fail-fast --locked
# The adapter test that waits for gRPC keep-alive (about 35 s), ignored in plain `cargo test`.
step keepalive cargo test -p sarita-arena-live --test test_adapter_keepalive --locked -- --ignored

# ARENA_CI_PRUNE_TESTS=1: the test executables that have run are deleted (tests compile again next time anyway).
prune_tests() {
  [ "${ARENA_CI_PRUNE_TESTS:-0}" = 1 ] || return 0
  local before; before=$(du -sh "$TARGET" 2> /dev/null | cut -f1)
  find "$TARGET/debug/deps" -maxdepth 1 -type f -perm -u+x ! -name '*.so' ! -name '*.dylib' ! -name '*.d' -delete
  echo "build folder: $before, without the test executables $(du -sh "$TARGET" 2> /dev/null | cut -f1)"
}
prune_tests

# The Cargo feature combinations other than the default: clippy for each (which also
# compiles it; the net adapter alone builds the live crate with `http` and `mqtt` but without `adapter`), and the tests of the builds whose "not in this build" refusals only they can run: the live crate
# without protocols, the CLI without `live` (virtual only) and the CLI with `live` but no protocol (which also
# refuses adapters); and the live crate with adapters only (adapter links without HTTP: its unit tests, the adapter
# tests and the build-feature refusals, the only tests that build runs differently; the other live tests run in the
# default build and without protocols. The adapter tests use the test adapters built by the workspace build above).
# Serve mode (the CLI's `serve` feature, off by default; its crate's own tests run in the workspace tests above):
# clippy of the CLI with it, and its command-line test (`serve` started, asked, stopped with SIGINT).
feature_combinations() {
  local code=0 args
  for args in "-p sarita-arena-live --no-default-features" \
              "-p sarita-arena-live --no-default-features --features http" \
              "-p sarita-arena-live --no-default-features --features mqtt" \
              "-p sarita-arena-live --no-default-features --features adapter" \
              "-p sarita-arena-live --no-default-features --features wire" \
              "-p sarita-arena-cli --no-default-features" \
              "-p sarita-arena-cli --no-default-features --features live" \
              "-p sarita-arena-cli --no-default-features --features http" \
              "-p sarita-arena-cli --no-default-features --features mqtt" \
              "-p sarita-arena-cli --no-default-features --features adapter" \
              "-p sarita-arena-cli --no-default-features --features wire" \
              "-p sarita-arena-cli --features serve" \
              "-p sarita-arena-net-adapter"; do
    echo "== cargo clippy $args"
    # shellcheck disable=SC2086 # the arguments are meant to split
    cargo clippy $args --all-targets --locked -- -D warnings || code=1
  done
  for args in "-p sarita-arena-live --no-default-features" \
              "-p sarita-arena-live --no-default-features --features adapter --lib --test test_adapter_* --test test_build_features" \
              "-p sarita-arena-live --no-default-features --features wire --lib --test test_described_* --test test_protocol_packs" \
              "-p sarita-arena-cli --no-default-features" \
              "-p sarita-arena-cli --no-default-features --features live" \
              "-p sarita-arena-cli --features serve --test serve_cli"; do
    echo "== cargo test $args"
    # shellcheck disable=SC2086 # split, but `test_adapter_*` is cargo's pattern, not the shell's
    (set -f; cargo test $args --no-fail-fast --locked) || code=1
  done
  # Every feature set writes the same target/debug/sarita-arena-runner: build the default one again for the guide
  # examples, the exploration gate and the expected outputs below (only relinks; nothing is recompiled). With
  # ARENA_CI_PRUNE_TESTS=1 only the programs and examples (the adapters of the guide's examples), not the tests.
  if [ "${ARENA_CI_PRUNE_TESTS:-0}" = 1 ]; then
    echo "== cargo build --workspace --bins --examples (the default binary again)"
    cargo build --workspace --bins --examples --locked || code=1
  else
    echo "== cargo build --workspace --all-targets (the default binary again)"
    cargo build --workspace --all-targets --locked || code=1
  fi
  return $code
}
# The web interface (web/: Svelte 5, TypeScript, Vite): its
# packages exactly as locked, svelte-check, the component tests (vitest), the static build into web/dist; the built
# page checked for inline scripts and styles (the runner's Content-Security-Policy refuses them); then the runner with
# `serve`, so the serve crate embeds the real web/dist, and the serve crate's interface tests against that build. Runs
# before the feature combinations, whose last build puts the default binary back. Never skipped: without Node it fails.
web_interface() {
  if ! command -v node > /dev/null || ! command -v npm > /dev/null; then
    echo "the web step needs Node (22.22.2 or newer) and npm, which are not installed: install Node to build the web interface"
    return 2
  fi
  echo "node $(node --version), npm $(npm --version)"
  (cd "$PKG/web" && npm ci --no-audit --no-fund --loglevel=error && npm run check && npm test && npm run build) || return 1
  local inline
  inline=$(grep -oE '<script[^>]*>|<style|style=' "$PKG/web/dist/index.html" | grep -v 'src=')
  if [ -n "$inline" ]; then echo "web/dist/index.html has inline script or style: $inline"; return 1; fi
  cargo build -p sarita-arena-cli --features serve --locked || return 1
  cargo test -p sarita-arena-serve --test ui --locked
}
step web web_interface
step features feature_combinations
prune_tests

# The sibling crates this workspace builds on, each with its default features (its own full test suite). Advisory:
# they are repositories of their own. What this workspace needs from them is covered by its own build and tests; a failure here is shown with a
# warning sign and listed at the end, but does not fail the run. Each
# builds in its own target folder: with one CARGO_TARGET_DIR shared by these workspaces (the container, the workflow),
# a crate's own tests were seen compiling against its library built with another workspace's features (2026-11-15,
# Linux: unresolved imports of `async`-gated items in Sarita Core, `can't find crate` in Sarita Spatial).
# One test is left out here: Sarita Stream's `test_high_throughput_pipeline_benchmark` asserts a speed (more than
# 25 000 events a second), which a slow GitHub runner did not reach in 2 of 3 runs (2026-11-17/18). It measures the
# machine, not this workspace; it still runs in that crate's own `cargo test`.
sibling_skips() { # crate
  [ "$1" = sarita-stream ] && echo "-- --skip test_high_throughput_pipeline_benchmark"
  return 0
}
sibling_tests() { # crate
  local skips; skips=$(sibling_skips "$1")
  if [ -n "${CARGO_TARGET_DIR:-}" ]; then
    local code=0
    # shellcheck disable=SC2086 # the arguments are meant to split
    (cd "$INCUBATOR/$1" && CARGO_TARGET_DIR="$TARGET/siblings/$1" cargo test --no-fail-fast $skips) || code=$?
    if [ "${ARENA_CI_CLEAN_SIBLINGS:-0}" = 1 ]; then
      echo "build folder: $(du -sh "$TARGET/siblings/$1" | cut -f1) (removed: ARENA_CI_CLEAN_SIBLINGS=1)"
      rm -rf "${TARGET:?}/siblings/$1"
    fi
    return $code
  else
    # shellcheck disable=SC2086
    (cd "$INCUBATOR/$1" && cargo test --no-fail-fast $skips)  # the crate's own target/ folder
  fi
}
for crate in $SIBLINGS; do
  in_copy "tests-$crate" "../$crate" && advisory "tests-$crate" sibling_tests "$crate"
done

# The User Guide's examples, each against the outcome its `expect:` header names (the adapter examples, chapter 18A,
# and those of described protocols, chapter 18C, start the
# adapter and test programs of this build).
guide_examples() {
  [ -x "$RUST_BIN" ] || { echo "no Rust binary at $RUST_BIN (the build failed?)"; return 2; }
  ARENA=$RUST_BIN ARENA_ADAPTERS=$TARGET/debug bash "$PKG/Docs/UserGuide/examples/run-all.sh"
}
in_copy guide-examples $GUIDE && step guide-examples guide_examples

# Arena tested with Arena (tests/selftest/README.md): each case is a live run whose unit under test is a second
# sarita-arena-runner of this build running an inner scenario; the outer scenario checks what the inner run sends
# and answers, and its verdict. Needs nothing but the runner (never skipped).
selftest() {
  [ -x "$RUST_BIN" ] || { echo "no Rust binary at $RUST_BIN (the build failed?)"; return 2; }
  ARENA=$RUST_BIN SELFTEST_OUT=$OUT/selftest bash "$PKG/tests/selftest/run.sh"
}
step selftest selftest

# The README's scenario: it passes, and `explore` finds the two lost messages that make it fail.
quickstart() {
  "$RUST_BIN" run quickstart/retry.arena || return 1
  "$RUST_BIN" explore quickstart/retry.arena --max-losses 2 --max-duration 5s --out "$OUT/quickstart.json"; [ $? -eq 1 ] || return 1
  "$RUST_BIN" replay "$OUT/quickstart.json"; [ $? -eq 1 ]
}
step quickstart quickstart

# The User Guide as one PDF, checked (Tools/build-guide-pdf.sh --check: every chapter the README lists exists, in that
# order, and no link inside the guide is unresolved). Needs typst (and python3 with markdown-it-py); without typst it
# is skipped, also with ARENA_CI_STRICT=1.
if ! in_copy guide-pdf $GUIDE; then :
elif command -v typst > /dev/null; then
  step guide-pdf bash "$PKG/Tools/build-guide-pdf.sh" --check
else
  skip guide-pdf "typst is not installed"
fi

# The User Guide's quoted virtual-time commands and those of chapter 18C (live runs of the workspace's test programs),
# run as quoted (exit codes, and the output shown for `wire`; Tools/guide_commands.py), and its chapter
# 23 example program (harness/guide_run.rs) on a passing and a failing example. The guide's links and chapter 23's
# code block are checked by the workspace tests (tests/test_user_guide.rs).
guide_commands() {
  [ -x "$RUST_BIN" ] || { echo "no Rust binary at $RUST_BIN (the build failed?)"; return 2; }
  local ok=0 example=$TARGET/debug/examples/guide_run code
  python3 "$PKG/Tools/guide_commands.py" "$RUST_BIN" || ok=1
  "$example" Docs/UserGuide/examples/ex01_ping_pong.arena; code=$?
  echo "guide_run ex01_ping_pong.arena: exit $code (want 0)"; [ $code -eq 0 ] || ok=1
  "$example" Docs/UserGuide/examples/ex02_ping_pong_broken.arena; code=$?
  echo "guide_run ex02_ping_pong_broken.arena: exit $code (want 1)"; [ $code -eq 1 ] || ok=1
  return $ok
}
if ! in_copy guide-commands $GUIDE $WORKED_EXAMPLE; then :
elif [ "$have_python" = no ] && [ "${ARENA_CI_STRICT:-0}" != 1 ]; then
  skip guide-commands "python3 is not installed"
else
  step guide-commands guide_commands
fi

# The exploration gate (carried over from the Swift tool's Tools/ci.sh): the checkout example's naive designs must be
# caught, the fixed ones must come out clean with a complete search (explore: 0 clean and complete, 1 counterexample,
# 2 error or incomplete).
explore_expect() { # want file options…
  local want=$1 file=$2 code; shift 2
  "$RUST_BIN" explore "Examples/CheckoutExample/Scenarios/$file" "$@" --out "$OUT/gate/$file.json"
  code=$?
  echo "explore $file $*: exit $code (want $want)"
  [ $code -eq "$want" ]
}
exploration_gate() {
  [ -x "$RUST_BIN" ] || { echo "no Rust binary at $RUST_BIN (the build failed?)"; return 2; }
  local ok=0
  rm -rf "$OUT/gate"; mkdir -p "$OUT/gate"
  explore_expect 1 explore_charge_retry_naive.arena --max-losses 1 || ok=1
  explore_expect 0 explore_charge_retry_idempotent.arena --max-losses 2 || ok=1
  explore_expect 1 explore_cancel_race_naive.arena --ties || ok=1
  explore_expect 0 explore_cancel_race_fixed.arena --ties || ok=1
  return $ok
}
step exploration-gate exploration_gate

# The expected outputs (tests/expected): every command of the matrix run with the Rust binary
# and compared with the stored outputs (exit codes, stdout and stderr, reports, traces and the other files byte for
# byte after the paths are written as $ROOT and $OUT; replays of the Swift-recorded counterexamples; live runs by
# outcome). A difference fails the step with a diff; Tools/update-expected.sh rewrites the stored outputs on purpose.
expected_outputs() {
  [ -x "$RUST_BIN" ] || { echo "no Rust binary at $RUST_BIN (the build failed?)"; return 2; }
  rm -rf "$OUT/expected"
  bash "$PKG/tests/expected/outputs.sh" "$RUST_BIN" "$OUT/expected" || return 2
  python3 "$PKG/tests/expected/expected.py" check "$OUT/expected"
}
if [ "$have_python" = no ] && [ "${ARENA_CI_STRICT:-0}" != 1 ]; then
  skip expected "python3 is not installed"
else
  step expected expected_outputs
fi

echo "build folder at the end: $(du -sh "$TARGET" 2> /dev/null | cut -f1) ($TARGET)"
[ -n "$warned" ] && echo "Warnings (not counted):$warned (logs in $OUT/)"
# What a copy without some parts left out: whole steps, tests (tests/common/needs.rs says so in the logs) and cases.
if [ -n "$left_out" ]; then
  echo "Steps skipped: $skipped; of these, for parts that are not in this copy:$left_out"
  echo "Tests that skipped, or left something out, for the same reason:" \
    "$(cat "$OUT"/{adapter-library,tests,keepalive,web,features}.log 2> /dev/null | sed -n 's/.*skipped: needs .* not in this copy (\(.*\)).*/\1/p' | sort -u | wc -l | tr -d ' ')"
  [ -z "$failed" ] && echo "Everything else passed." && exit 0
fi
if [ -z "$failed" ]; then echo "All checks passed."; exit 0; fi
echo "Failed:$failed (logs in $OUT/)"; exit 1
