#!/usr/bin/env bash
# Arena tested with Arena: runs every case under tests/selftest/cases/ (one outer run each, whose unit under test is a
# second sarita-arena-runner running the case's inner scenario) and compares the outcome with the case's `expect:`
# header; a case expected to fail must also fail for the reason its `detect:` header names (a text of the outer run's
# output). Cases run in parallel: each case gets loopback ports of its own (SELFTEST_PORT, SELFTEST_PORT_2,
# SELFTEST_PORT_3), from a base drawn at random for each run of the script, below the ephemeral port ranges, so two
# runs of the script at once rarely meet (README.md); the HTTPS cases' certificates are made for each run
# (SELFTEST_CERTS, by the test program make-test-certs beside the runner).
#
#   tests/selftest/run.sh [CASE…]      from anywhere; CASE is a folder name under cases/ (default: all)
#
# Environment: ARENA, the sarita-arena-runner to test (default: this workspace's target/debug build; the test program
# make-test-certs must be beside it); ARENA_ADAPTERS, the folder of sarita-arena-net-adapter (default: the runner's);
# SELFTEST_OUT, where each case's output and traces go (default: target/selftest).
# Exit code: 0 when every case behaves as its header says, 1 otherwise, 2 without a runner.
cd "$(dirname "$0")/../.." || exit 2
ARENA=${ARENA:-target/debug/sarita-arena-runner}
if [ ! -x "$ARENA" ]; then echo "no sarita-arena-runner at $ARENA (cargo build --workspace, or set ARENA)"; exit 2; fi
export ARENA_BIN; ARENA_BIN=$(cd "$(dirname "$ARENA")" && pwd)/$(basename "$ARENA")
OUT=${SELFTEST_OUT:-target/selftest}
mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd)
CASES=tests/selftest/cases
names=("$@"); [ ${#names[@]} -eq 0 ] && names=($(ls "$CASES"))
export SELFTEST_CERTS=$OUT/certs
# The adapter programs beside the runner (the net adapter's cases).
export ARENA_ADAPTERS=${ARENA_ADAPTERS:-$(dirname "$ARENA_BIN")}
CERTS_BIN=$(dirname "$ARENA_BIN")/make-test-certs
if [ ! -x "$CERTS_BIN" ]; then echo "no make-test-certs beside the runner (cargo build --workspace)"; exit 2; fi
"$CERTS_BIN" "$SELFTEST_CERTS" || exit 2
# Ports 28800 to 29799: a random base, then three per case in name order.
BASE=$((28800 + (RANDOM % 600)))

run_case() { # name index: writes $OUT/name.out and $OUT/name.code
  local dir=$CASES/$1 port=$((BASE + 3 * $2)) duration
  # A folder of the case's own for what its runs write (the inner run's report and trace).
  rm -rf "${OUT:?}/$1"; mkdir -p "$OUT/$1"
  # The outer run's length: the header's `// duration: D`, 4 s by default.
  duration=$(grep -o 'duration: [0-9a-z]*' "$dir/outer.arena" | head -1 | cut -d' ' -f2)
  SELFTEST_PORT=$port SELFTEST_PORT_2=$((port + 1)) SELFTEST_PORT_3=$((port + 2)) SELFTEST_CASE_OUT=$OUT/$1 \
    "$ARENA_BIN" run "$dir/outer.arena" --env "$dir/outer-env.arena" \
    --max-duration "${duration:-4s}" --trace "$OUT/$1.jsonl" > "$OUT/$1.out" 2>&1
  echo $? > "$OUT/$1.code"
}

start=$SECONDS
index=0
for name in "${names[@]}"; do
  [ -f "$CASES/$name/outer.arena" ] || { echo "no case $name"; exit 2; }
  run_case "$name" $index &
  index=$((index + 1))
done
wait
status=0
for name in "${names[@]}"; do
  header=$CASES/$name/outer.arena
  want=$(grep -o 'expect: [a-z]*' "$header" | head -1 | cut -d' ' -f2)
  detect=$(grep -o 'detect: .*' "$header" | head -1 | cut -d' ' -f2-)
  code=$(cat "$OUT/$name.code")
  got=pass; [ "$code" -eq 1 ] && got=fail; [ "$code" -ge 2 ] && got="error($code)"
  if [ "$got" != "$want" ]; then
    echo "WRONG $name: want $want, got $got (output: $OUT/$name.out)"; status=1
  elif [ -n "$detect" ] && ! grep -qF -- "$detect" "$OUT/$name.out"; then
    echo "WRONG $name: failed, but not on '$detect' (output: $OUT/$name.out)"; status=1
  else
    echo "ok    $name ($got${detect:+, on '$detect'})"
  fi
done
echo "self-tests: ${#names[@]} cases in $((SECONDS - start)) s"
exit $status
