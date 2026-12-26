// Copyright (c) 2026 the Sarita project authors

//! The usage screen: every command and option, with the exit codes.

/// What `--help` prints.
pub const USAGE: &str = r#"========================================================================
  sarita-arena-runner: Distributed Proving Ground & Scenario CLI
========================================================================
Usage:
  sarita-arena-runner <command> [options]

Commands:
  run <file.arena>       Execute a distributed scenario script
  run <folder>           Run every scenario in a folder (see 'Sweep and folder runs')
  suite <suite.arena>    Run a suite: hooks, many scenarios, one environment, retries
  explore <file.arena>   Search for lost (with --ties: also reordered) messages that make a scenario fail
  replay <cx.json>       Re-run a counterexample written by 'explore' bit for bit
  sweep <file.arena>     Run one scenario across many seeds (--seeds 1..200)
  contract show|draft|check  OpenAPI/AsyncAPI: summarise a spec, draft one from a trace, check a trace
  contract catalogue <spec>  The operations of an OpenAPI 3.0/3.1 file with their fields (--filter, --json)
  fmt <file.arena>       Format an .arena file using canonical AST printer
  trace <file.jsonl>     List the frames of a trace (--where <expr>: only those a filter expression matches)
  filter <expr>          Check a filter expression and print its normal form (--json: its syntax tree)
  wire check <file.awire>  Check a description of a binary message format (experimental; --json: its model)
  wire decode|encode <file.awire> <type> <hex|json>  One message of a type as JSON, or back as bytes (experimental)
  protocols              List the protocols a live run can name, and the descriptions found (--json)
  adapter check <command | address>  Check a protocol adapter without a run (adapter --help)
  serve                  Serve the files, traces and reports of a folder over HTTP (experimental; feature 'serve')
  --help, -h             Show this help information
  --version, -V          Show the version

Options for 'run':
  --max-duration <time>  Virtual time execution limit (e.g. 5s, 500ms, default: 10s)
  --report <format>      Report format: 'console' (default) or 'json'
  --junit <file.xml>     Also write a JUnit XML report for CI
  --trace <file.jsonl>   Also write the trace as JSON Lines (same seed → identical file)
  --env <env.arena>      Live run against real nodes in real time (mock listeners, UUT launch)
  --adapter-log <file>   With --env: every message of every adapter session, tokens redacted
  --protocols <folder>   With --env: look for protocol packs there first (may be given several times)
  --seed <n>             Seed (default 42); a failing run prints the command that reruns it
  --coverage <file.json> Also write mock coverage (rules, states, transitions, contract operations)

Sweep and folder runs (virtual time):
  sarita-arena-runner sweep <file.arena> --seeds 1..200 [--workers n] [--max-duration t]
  sarita-arena-runner run <folder> [--filter regex] [--seed n] [--workers n] [--max-duration t]
  both: [--junit f.xml] [--artifacts dir] [--coverage f.json]; exit 0 all passed, 1 any failed, 2 error

Exit codes for 'run': 0 passed, 1 scenario failures, 2 load or runtime error

Options for 'suite':
  --junit <file.xml>     JUnit XML; flaky scenarios carry <flakyFailure>
  --retries <n>          Extra attempts for a failing scenario (overrides the suite's 'retries')
  --fail-on-flaky        A scenario that failed and then passed fails the suite
  --max-duration <time>  Limit of each scenario (overrides the suite's 'timeout')
  --seed <n>             Seed of every scenario (overrides the suite's 'seed')
  --adapter-log <file>   Every message of every adapter session, tokens redacted
  --protocols <folder>   Look for protocol packs there first (may be given several times)
Exit codes for 'suite': 0 passed, 1 scenario failures (or flaky with --fail-on-flaky), 2 setup or hook failure
Shell hooks run only from suite files inside the current directory (the project folder).

Options for 'explore' (virtual time only; refuses a live --env and a scenario whose natural run fails):
  --max-losses <k>       Changed drop decisions per run (default 2)
  --max-choice-index <n> Only messages among the first n choice points (default 500)
  --assume-loss <p>      Drop rate of every link without its own 'loss' (default: none)
  --max-duration <time>  Virtual length of each run (default 10s; liveness windows must close before it)
  --seed <n>             Seed (default 42) · --max-runs <r> · --workers <w> (accepted; runs are sequential)
  --out <file.json>      Counterexample file (default counterexample.json) · --junit <file.xml>
  --all                  Keep going after the first counterexample: every failing schedule within the
                         bounds, grouped into minimal sets of lost messages; --out writes <out>-<schedule>.json
                         per counterexample; still stops at --max-runs (and says so)
  --ties                 Also explore the order of work due at the same virtual time; --max-losses
                         then counts losses and reorderings together
Exit codes for 'explore': 0 no failure and complete, 1 counterexample(s), 2 error, refusal or incomplete
Options for 'replay':
  --trace <file.jsonl>   Write the replayed run's trace (exit 1 when the failure reproduces, 2 otherwise)

Options for 'fmt':
  --write, -w            Overwrite file in-place instead of printing to stdout (refused for a file with ordinary comments)

Options for 'trace' and 'filter' (filter expressions over the frames of a trace):
  --where <expr>         'trace': only frames the expression matches, e.g. "class = faults or payload.id = 7"
  --json                 'trace': the matching lines of the file as they are; 'filter': the syntax tree as JSON
Exit codes for 'trace' and 'filter': 0 listed (also none) or valid, 2 a bad expression (caret at the mistake) or file

Options for 'wire check' (experimental):
  --json                 Print the checked model of the description as JSON instead of a summary
Options for 'wire encode' (experimental):
  --message NAME         The message that a 'match' of the type is to hold
Exit codes for 'wire check': 0 valid, 1 mistakes (each with file, line, column and a caret), 2 cannot be read or bad usage
Exit codes for 'wire decode' and 'wire encode': 0 done, 1 the message or value does not follow the description, 2 other

Options for 'protocols' (looks in --protocols, the folders in SARITA_ARENA_PROTOCOLS, Protocols/ beside the
environment file, Protocols/ here):
  --protocols <folder>   Look there first (may be given several times)
  --env <env.arena>      Also list the adapters this environment declares, and the packs beside it
  --catalogue <name>     The messages of one described protocol with their fields, instead of the list
  --filter <text>        With --catalogue: only messages whose name or description holds the text
  --json                 Print the list (or the catalogue) as JSON
Exit codes for 'protocols': 0 every pack can be used, 1 a description with mistakes or two packs of one name, 2 other

Options for 'serve' (read-only; runs until Ctrl-C or SIGTERM, then exit code 0):
  --listen <addr:port>   Address to serve (default 127.0.0.1:7600; port 0: any free port, printed)
  --root <folder>        The only folder served (default: the current directory)
  --token-env <NAME>     Require 'Authorization: Bearer <token>' with the token in environment variable NAME
                         (required for an address that is not loopback, unless --no-token)
  --no-token             Serve an address that is not loopback without a token (inside a container; prints a
                         warning: anyone who can reach the port can use it; publish it as -p 127.0.0.1:PORT:PORT)

Examples:
  sarita-arena-runner run Scenarios/smoke.arena --max-duration 5s
  sarita-arena-runner suite Scenarios/live_suite.arena --junit report.xml --retries 1
  sarita-arena-runner explore Scenarios/smoke.arena --assume-loss 0.01 --max-losses 2 --max-duration 60s
  sarita-arena-runner fmt Scenarios/smoke.arena --write
  sarita-arena-runner adapter check "./my-adapter --verbose" --config nodes.json
========================================================================
Every command rejects unknown options and missing or bad values (exit code 2); an output file that cannot be
written is exit code 2 too. 'adapter check <command | address>' checks a protocol adapter (adapter --help)."#;
