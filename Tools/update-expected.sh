#!/usr/bin/env bash
# Rewrites the stored expected outputs (tests/expected) from this workspace's sarita-arena-runner. Use it only when a
# change of the tool's output is intended: then review the rewritten files with `git diff tests/expected` and commit
# them with the change. Tools/ci.sh never updates them; on a mismatch it fails with a diff.
#
# usage: Tools/update-expected.sh [CASE…]
#   CASE: a case id or a prefix of one (cli/run, cli/explore/retry_k1, replay, live/l04_contract, …; default: all).
#   The workspace is built first (cargo build --workspace --all-targets). Live cases need node; the MQTT case a broker
#   on 127.0.0.1:1883 and `npm ci` in Examples/SampleUUT; cases that cannot run here keep their stored outputs.
#   A case whose expected output is the Rust tool's own on purpose (where it differs from what the Swift tool did) has a
#   CASE.why beside it; write one for a new such case.
set -u
cd "$(dirname "$0")/.." || exit 2
PKG=$PWD
TARGET=${CARGO_TARGET_DIR:-$PKG/target}
case $TARGET in /*) ;; *) TARGET=$PKG/$TARGET ;; esac
cargo build --workspace --all-targets --locked || exit 2
parts=""
for c in "${@:-all}"; do
  case $c in
    all) parts="run explore sweep folder fmt probe contract replay live" ;;
    cli) parts="$parts run explore sweep folder fmt probe contract" ;;
    cli/*) p=${c#cli/}; parts="$parts ${p%%/*}" ;;
    replay*) parts="$parts replay" ;;
    live*) parts="$parts live" ;;
    *) echo "unknown case $c (cli/…, replay/…, live/…)"; exit 2 ;;
  esac
done
OUT=$PKG/ci-out/update-expected
rm -rf "$OUT"
# With new explorations, the replays replay the counterexample files just written (they become the stored ones).
case " $parts " in *" explore "*) export REPLAY_FROM=$OUT/cli/explore ;; esac
# shellcheck disable=SC2086 # one word per part
bash tests/expected/outputs.sh "$TARGET/debug/sarita-arena-runner" "$OUT" $parts || exit 2
if [ $# -eq 0 ]; then python3 tests/expected/expected.py update "$OUT"; else python3 tests/expected/expected.py update "$OUT" "$@"; fi
