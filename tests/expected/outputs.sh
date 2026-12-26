#!/usr/bin/env bash
# Runs one sarita-arena-runner binary over the expected-outputs matrix and keeps every output, for
# tests/expected/expected.py to compare with (or to store as) the expected outputs in this folder.
# usage: outputs.sh BIN OUT [PART…]
#   PART: run explore sweep folder fmt probe contract replay live (default: all). Runs from the workspace folder, so
#   the scenario paths in the outputs are relative to it; expected.py writes absolute paths as $ROOT and $OUT.
#   replay: replays every counterexample file under $REPLAY_FROM (default: the stored cli/explore of this folder, the
#   files the Swift tool recorded) with --trace. live: needs node; the MQTT case also a broker on 127.0.0.1:1883 and
#   the sample service's `mqtt` package; skipped cases are listed in OUT/live/skipped.txt. Live runs use fixed ports:
#   never run two of them at once.
#   Cases whose inputs are in a part of the workspace that is not in this copy (Tools/parts.sh) are not run; they are
#   listed in OUT/left_out.txt, one `CASE needs PART` per line (`*` in CASE: every case that begins so).
BIN=$1; OUT=$2; shift 2
# The binary as an absolute path (the suites run from their own folders).
case $BIN in */*) BIN=$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN") ;; esac
PARTS=${*:-run explore sweep folder fmt probe contract replay live}
HERE=$(cd "$(dirname "$0")" && pwd)
cd "$HERE/../.." || exit 2
ROOT=$PWD
export LC_ALL=C
mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd); C=$OUT/cli
. Tools/parts.sh || exit 2
: > "$OUT/left_out.txt"
JS=tests/scenarios/js; G=Docs/UserGuide/examples; X=tests/fixtures
GUIDE=Docs/UserGuide; WORKED_EXAMPLE=Examples/WorkedExample
# Whether a case can run here: every input that is in the guide or the worked example is in this copy. Else lists it.
can_run() { # case input…
  local case=$1 input part; shift
  for input in "$@"; do
    case $input in
      $G*|"$OUT"/contract-traces/ex1[0-2]_*) part=$GUIDE ;;
      $WORKED_EXAMPLE*) part=$WORKED_EXAMPLE ;;
      *) continue ;;
    esac
    part=$(missing_part "$part") && { echo "$case needs $part" >> "$OUT/left_out.txt"; return 1; }
  done
  return 0
}
# The cases named after the files of a part that is not here: `run` and `fmt` name them by path.
corpus_left_out() { # run|fmt
  local part
  for part in $G $WORKED_EXAMPLE; do can_run "cli/$1/$(echo "$part" | tr '/' '_')_*" "$part"; done
}
corpus() { find $(ls -d $G 2> /dev/null) Examples $X -name node_modules -prune -o -name '*.arena' -print | sort; }
for part in $PARTS; do case $part in
run|probe)
  mkdir -p "$C/$part"; [ "$part" = run ] && corpus_left_out run
  if [ "$part" = run ]; then files=$(corpus); else files=$(ls $JS/*.arena); fi
  for f in $files; do
    grep -qE '^\s*scenario ' "$f" || continue
    if [ "$part" = run ]; then n=$(echo "$f" | tr '/' '_'); else n=$(basename "$f" .arena); fi
    for seed in 42 7; do
      p="$C/$part/$n.$seed"
      "$BIN" run "$f" --seed $seed --max-duration 10s --report json --junit "$p.junit.xml" --trace "$p.jsonl" \
        --coverage "$p.coverage.json" > "$p.json" 2> "$p.err"; echo $? > "$p.exit"
      "$BIN" run "$f" --seed $seed --max-duration 10s > "$p.console.txt" 2> "$p.console.err"; echo $? > "$p.console.exit"
    done
  done ;;
explore)
  mkdir -p "$C/explore"
  K=Examples/CheckoutExample/Scenarios; W=Examples/WorkedExample/Scenarios
  while IFS='|' read -r name file opts; do
    [ -z "$name" ] && continue
    can_run "cli/explore/$name" "$file" || continue
    p="$C/explore/$name"; mkdir -p "$p"
    # shellcheck disable=SC2086
    "$BIN" explore "$file" $opts --out "$p/cx.json" --junit "$p/junit.xml" > "$p/stdout.txt" 2> "$p/stderr.txt"
    echo $? > "$p/exit"
  done <<LIST
retry_k1|$X/planted_retry_bug.arena|--max-losses 1 --max-duration 5s
retry_k2|$X/planted_retry_bug.arena|--max-losses 2 --max-duration 5s
retry_all|$X/planted_retry_bug.arena|--all --max-duration 5s
three_all|$X/planted_retry_three_messages.arena|--all --max-duration 5s
three_all_runs6|$X/planted_retry_three_messages.arena|--all --max-runs 6 --max-duration 5s
three_k2|$X/planted_retry_three_messages.arena|--max-losses 2 --max-duration 5s
order_plain|$X/planted_order_bug.arena|--max-losses 1 --max-duration 2s
order_ties|$X/planted_order_bug.arena|--ties --max-losses 1 --max-duration 2s
order_ties_all|$X/planted_order_bug.arena|--ties --all --max-duration 2s
gate1_assume|$X/gate1_lossy_chaos.arena|--max-losses 1 --max-runs 30 --max-duration 2s
charge_naive_k1|$K/explore_charge_retry_naive.arena|--max-losses 1
charge_naive_all|$K/explore_charge_retry_naive.arena|--all --max-losses 2
charge_naive_assume|$K/explore_charge_retry_naive.arena|--assume-loss 0.01 --max-losses 1
charge_idem_k2|$K/explore_charge_retry_idempotent.arena|--max-losses 2
cancel_naive_k1|$K/explore_cancel_race_naive.arena|--max-losses 1
cancel_naive_ties|$K/explore_cancel_race_naive.arena|--ties
cancel_naive_ties_all|$K/explore_cancel_race_naive.arena|--ties --all --max-losses 1
cancel_fixed_ties|$K/explore_cancel_race_fixed.arena|--ties
jam|$W/explore_jam.arena|--assume-loss 0.01 --max-losses 2 --max-duration 40s
jam_all|$W/explore_jam.arena|--all --assume-loss 0.01 --max-losses 2 --max-duration 40s
jam_A_all|$W/explore_jam_A_acked_alarm.arena|--all --assume-loss 0.01 --max-losses 2 --max-duration 40s
jam_A_v2a_all|$W/explore_jam_A_v2a_idempotent.arena|--all --assume-loss 0.01 --max-losses 2 --max-duration 40s
jam_A_v2b_all|$W/explore_jam_A_v2b_query.arena|--all --assume-loss 0.01 --max-losses 2 --max-duration 40s
jam_B_all|$W/explore_jam_B_alarm_state.arena|--all --assume-loss 0.01 --max-losses 2 --max-duration 40s
jam_C_all|$W/explore_jam_C_watchdog.arena|--all --assume-loss 0.01 --max-losses 2 --max-duration 40s
jam_rec_k2|$W/explore_jam_recommended.arena|--all --assume-loss 0.01 --max-losses 2 --max-duration 40s
weak_warning|$W/test_jam.arena|--max-losses 1 --assume-loss 0.01 --max-runs 5
natural_fails|$G/ex02_ping_pong_broken.arena|--max-losses 1
bad_probability|$X/planted_retry_bug.arena|--assume-loss 2
LIST
  ;;
sweep)
  can_run cli/sweep $G || continue
  mkdir -p "$C/sweep"
  "$BIN" sweep $G/ex13_seeded.arena --seeds 1..50 --workers 1 --junit "$C/sweep/junit.xml" \
    --coverage "$C/sweep/coverage.json" --artifacts "$C/sweep/artifacts" > "$C/sweep/stdout.txt" 2> "$C/sweep/stderr.txt"
  echo $? > "$C/sweep/exit"
  "$BIN" sweep $G/ex13_seeded.arena --seeds 1..50 --workers 4 --junit "$C/sweep/junit4.xml" \
    --coverage "$C/sweep/coverage4.json" --artifacts "$C/sweep/artifacts4" > "$C/sweep/stdout4.txt" 2> "$C/sweep/stderr4.txt"
  echo $? > "$C/sweep/exit4" ;;
folder)
  for d in Examples/CheckoutExample/Scenarios $X $G; do
    n=$(echo "$d" | tr '/' '_'); can_run "cli/folder/$n" "$d" || continue
    p="$C/folder/$n"; mkdir -p "$p"
    "$BIN" run "$d" --seed 42 --workers 4 --junit "$p/junit.xml" --coverage "$p/coverage.json" --artifacts "$p/artifacts" \
      > "$p/stdout.txt" 2> "$p/stderr.txt"; echo $? > "$p/exit"
  done ;;
contract)
  CO="$C/contract"; T="$OUT/contract-traces"; mkdir -p "$CO" "$T"
  for f in $G/ex10_js_mock $G/ex11_state_machine $G/ex12_contract $JS/q01_handler_effects $JS/q02_machine \
           $JS/q05_contract_yaml_refs $JS/q06_asyncapi $JS/q07_formats $JS/q08_contract_single; do
    "$BIN" run "$f.arena" --seed 42 --max-duration 10s --trace "$T/$(basename "$f").jsonl" > /dev/null 2>&1
  done
  echo 'not a trace' > "$T/garbage.jsonl"
  item() { # name, then the arguments of `contract`
    local n=$1; shift
    can_run "cli/contract/$n" "$@" || return 0
    mkdir -p "$CO/$n"
    "$BIN" contract "$@" > "$CO/$n/stdout.txt" 2> "$CO/$n/stderr.txt"; echo $? > "$CO/$n/exit"
  }
  item show_orders.openapi.yaml show $G/contracts/orders.openapi.yaml
  for f in $JS/contracts/*.yaml $JS/contracts/*.json $JS/contracts/shared/*.yaml; do
    item "show_$(basename "$f")" show "$f"
  done
  item show_missing show nowhere.yaml
  item check_ex12_Orders check $G/contracts/orders.openapi.yaml "$T/ex12_contract.jsonl" --node Orders
  item check_ex12_all check $G/contracts/orders.openapi.yaml "$T/ex12_contract.jsonl"
  item check_ex10_against_orders check $G/contracts/orders.openapi.yaml "$T/ex10_js_mock.jsonl"
  item check_q05_Shop check $JS/contracts/q05_shop.yaml "$T/q05_contract_yaml_refs.jsonl" --node Shop
  item check_q08_Shop check $JS/contracts/q08_shop_single.yaml "$T/q08_contract_single.jsonl" --node Shop
  item check_q06_P2 check $JS/contracts/q06_plant_v2.yaml "$T/q06_asyncapi.jsonl" --node P2
  item check_q07_Jobs check $JS/contracts/q07_swagger.json "$T/q07_formats.jsonl" --node Jobs
  item check_q07_Things check $JS/contracts/q07_openapi30.yaml "$T/q07_formats.jsonl" --node Things
  item check_q07_Unusable check $JS/contracts/q07_unusable.yaml "$T/q07_formats.jsonl" --node Unusable
  item check_q07_broken check $JS/contracts/q07_broken.yaml "$T/q07_formats.jsonl"
  item check_missing_trace check $G/contracts/orders.openapi.yaml nowhere.jsonl
  item check_garbage_trace check $G/contracts/orders.openapi.yaml "$T/garbage.jsonl"
  item draft_ex12 draft "$T/ex12_contract.jsonl" --node Orders
  item draft_ex12_json draft "$T/ex12_contract.jsonl" --node Orders --json
  item draft_ex12_title draft "$T/ex12_contract.jsonl" --title "Orders as seen"
  item draft_ex12_out draft "$T/ex12_contract.jsonl" --node Orders --out "$CO/draft_ex12_out/draft.yaml"
  item draft_ex12_into draft "$T/ex12_contract.jsonl" --node Orders --into $G/contracts/orders.openapi.yaml
  item draft_ex12_into_json draft "$T/ex12_contract.jsonl" --into $JS/contracts/q05_shop.yaml --json
  item draft_ex10 draft "$T/ex10_js_mock.jsonl"
  item draft_ex11 draft "$T/ex11_state_machine.jsonl" --node Door1
  item draft_q01 draft "$T/q01_handler_effects.jsonl" --node H
  item draft_q02 draft "$T/q02_machine.jsonl"
  item draft_q05 draft "$T/q05_contract_yaml_refs.jsonl" --node Shop
  item draft_q07 draft "$T/q07_formats.jsonl"
  item draft_nobody draft "$T/ex12_contract.jsonl" --node Nobody
  item draft_garbage draft "$T/garbage.jsonl"
  item usage_none
  item usage_show show
  item usage_unknown frob x
  item usage_check_one check $G/contracts/orders.openapi.yaml ;;
fmt)
  mkdir -p "$C/fmt"; corpus_left_out fmt
  for f in $(corpus); do
    n=$(echo "$f" | tr '/' '_')
    "$BIN" fmt "$f" > "$C/fmt/$n.out" 2> "$C/fmt/$n.err"; echo $? > "$C/fmt/$n.exit"
  done ;;
replay)
  # The stored counterexample files hold $ROOT where the recording machine had the workspace's path.
  FROM=${REPLAY_FROM:-$HERE/cli/explore}
  for cx in $(cd "$FROM" && find . -name 'cx*.json' | sort); do
    cx=${cx#./}; name=$(echo "$cx" | tr '/' '_' | sed 's/\.json$//')
    grep -q "${WORKED_EXAMPLE##*/}" "$FROM/$cx" && { can_run "replay/$name" $WORKED_EXAMPLE || continue; }
    grep -q "${GUIDE##*/}" "$FROM/$cx" && { can_run "replay/$name" $G || continue; }
    fixture="$OUT/replay-fixtures/$cx"; mkdir -p "$(dirname "$fixture")"
    sed "s#\\\$ROOT#$ROOT#g" "$FROM/$cx" > "$fixture"
    d="$OUT/replay/$name"; mkdir -p "$d"
    "$BIN" replay "$fixture" --trace "$d/trace.jsonl" > "$d/stdout.txt" 2>&1; echo $? > "$d/exit"
  done ;;
live)
  bash "$HERE/live_outputs.sh" "$BIN" "$OUT/live" ;;
*) echo "unknown part $part"; exit 2 ;;
esac; done
