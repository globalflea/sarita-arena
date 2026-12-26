#!/usr/bin/env bash
# The live cases of the expected outputs (run by outputs.sh): the guide's service tutorial, the worked example
# (HTTP and MQTT), both suites and the probes in tests/scenarios/live. Per case: exit code, stdout (the JSON report of
# a run), stderr, trace, JUnit, and the processes left running afterwards. Runs from the workspace folder.
# usage: live_outputs.sh BIN OUT. Cases that cannot run here are listed in OUT/skipped.txt with the reason.
BIN=$1; OUT=$2
cd "$(dirname "$0")/../.." || exit 2
ROOT=$PWD; PROBES=$ROOT/tests/scenarios/live
mkdir -p "$OUT"; : > "$OUT/skipped.txt"
leftovers() { pgrep -f "shop.mjs|server.mjs|probe.mjs|sleep 30" | while read -r pid; do ps -o command= -p "$pid"; done || true; }
broker_up() {
  if command -v nc > /dev/null; then nc -z -w 2 127.0.0.1 1883 > /dev/null 2>&1; else (exec 3<> /dev/tcp/127.0.0.1/1883) 2> /dev/null; fi
}
# Cases whose inputs are in a part that is not in this copy go to left_out.txt (outputs.sh).
. Tools/parts.sh || exit 2
in_copy() { # part case…
  local part=$1 case; shift
  missing_part "$part" > /dev/null || return 0
  for case in "$@"; do echo "live/$case needs $part" >> "$OUT/../left_out.txt"; done
  return 1
}
SVC=Docs/UserGuide/examples/service
EXAMPLE=Examples/WorkedExample/Scenarios
CASES="svc_t1_order_paid svc_t2_declined svc_t3_payments_down svc_t4_payments_slow example_http example_mqtt
l01_never_ready l01_exits_early l02_slow_silent l03_proxy l04_contract l05_ignores_term suite_service suite_example
s01_before_all s02_before_each s03_flaky s04_live s03_flaky_strict"
if ! command -v node > /dev/null; then
  for c in $CASES; do echo "$c needs node" >> "$OUT/skipped.txt"; done; exit 0
fi
run_case() { # name scenario env max [extra…]
  local name="$1" scenario="$2" env="$3" max="$4"; shift 4
  local d="$OUT/$name"; mkdir -p "$d"
  "$BIN" run "$scenario" --env "$env" --max-duration "$max" --report json \
    --trace "$d/trace.jsonl" --junit "$d/junit.xml" "$@" > "$d/stdout.txt" 2> "$d/stderr.txt"
  echo $? > "$d/exit"
  sleep 1; leftovers > "$d/leftovers"
}
run_suite() { # name cwd suite [extra…]
  local name="$1" cwd="$2" suite="$3"; shift 3
  local d="$OUT/$name"; mkdir -p "$d"
  (cd "$cwd" && "$BIN" suite "$suite" --junit "$d/junit.xml" "$@" > "$d/stdout.txt" 2> "$d/stderr.txt")
  echo $? > "$d/exit"
  sleep 1; leftovers > "$d/leftovers"
}
if in_copy Docs/UserGuide svc_t1_order_paid svc_t2_declined svc_t3_payments_down svc_t4_payments_slow suite_service; then
  for t in t1_order_paid t2_declined t3_payments_down t4_payments_slow; do
    run_case "svc_$t" "$SVC/$t.arena" "$SVC/envs/local.arena" 5s
  done
fi
example=no; in_copy "${EXAMPLE%/*}" example_http example_mqtt suite_example && example=yes
[ $example = yes ] && run_case example_http "$EXAMPLE/live_store_confirm.arena" "$EXAMPLE/envs/local.arena" 3s
if [ $example = no ]; then :
elif ! broker_up; then
  echo "example_mqtt needs an MQTT broker on 127.0.0.1:1883" >> "$OUT/skipped.txt"
elif [ ! -d Examples/SampleUUT/node_modules/mqtt ]; then
  echo "example_mqtt needs the sample service's mqtt package (npm ci in Examples/SampleUUT)" >> "$OUT/skipped.txt"
else
  run_case example_mqtt "$EXAMPLE/live_store_confirm.arena" "$EXAMPLE/envs/local-mqtt.arena" 3s
fi
run_case l01_never_ready "$PROBES/l01_ready.arena" "$PROBES/env_never_ready.arena" 3s
run_case l01_exits_early "$PROBES/l01_ready.arena" "$PROBES/env_exits_early.arena" 3s
run_case l02_slow_silent "$PROBES/l02_slow.arena" "$PROBES/env_probe.arena" 3s
run_case l03_proxy "$PROBES/l03_proxy.arena" "$PROBES/env_proxy.arena" 3s
run_case l04_contract "$PROBES/l04_contract.arena" "$PROBES/env_contract.arena" 2s
run_case l05_ignores_term "$PROBES/l05_term.arena" "$PROBES/env_ignores_term.arena" 2s
[ -e "$SVC" ] && run_suite suite_service "$ROOT" "$SVC/suite.arena"
[ $example = yes ] && run_suite suite_example "$ROOT" "$EXAMPLE/live_suite.arena"
for s in s01_before_all s02_before_each s03_flaky s04_live; do
  run_suite "$s" "$PROBES/suites" "$s.arena"
done
run_suite s03_flaky_strict "$PROBES/suites" s03_flaky.arena --fail-on-flaky
