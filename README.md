# Sarita Arena

A test tool for distributed systems. You describe the parts of a system, the links between them, what should happen and
what must hold in a scenario file (`.arena`); the tool runs it and reports what passed and what failed.

- **Virtual time:** a run is deterministic. The same file and seed give the same result, and the same trace byte for byte.
- **Mocks with rules:** a part that is not there is played by rules, by JavaScript or TypeScript, or from an OpenAPI or
  AsyncAPI description.
- **Faults and exploration:** links lose, delay and reorder messages, parts stop and restart, and `explore` searches for the
  lost or reordered messages that make a scenario fail.
- **Live runs:** the same scenario against real services over HTTP and MQTT, through adapters (separate programs, over
  gRPC), or over binary protocols described in a file (`.awire`).
- **A web interface** for reading traces, served by the tool itself (optional).

## Status

Version 0.x. The scenario language still changes between versions, and so do the options and the libraries' interfaces.
There is no guide yet: `--help` lists every command and option, and `Examples/` and `tests/` have scenarios to read.

## Build

Needs a C compiler and a current stable Rust toolchain; it is tested with 1.98.1 and 1.101. The runner is not on crates.io.

```sh
git clone https://github.com/globalflea/sarita-arena
cd sarita-arena
cargo build --release -p sarita-arena-cli
target/release/sarita-arena-runner --help
```

The web interface is optional and needs Node (22.22.2 or newer) to build:

```sh
(cd web && npm ci && npm run build)
cargo build --release -p sarita-arena-cli --features serve
target/release/sarita-arena-runner serve
```

## A first scenario

This is `quickstart/retry.arena`:

```
// A asks B once, and once more after 1 s when no answer came. The run passes. Losing one message does no harm;
// losing the request and its retry does, and `explore` finds that.
scenario "Retry" {
    topology {
        node A: "client";
        node B: "server";
        link A <-> B [latency: 5ms, loss: 0.01];
    }

    rule Request "A sends REQ and waits for the ACK" agenda "Init" {
        at 0ms then
            emit A -> B: "REQ";
            expect delivery B -> A: "ACK" within 3s else fail "B acknowledges A's request";
    }

    rule Answer "B acknowledges every REQ" {
        when Event.Type == "REQ" then
            emit B -> A: "ACK";
    }

    rule Acked "A notes the ACK" {
        when Event.Type == "ACK" then
            share { "acked": true } to [Coordinator];
    }

    rule Retry "A retries once after 1 s without an ACK" {
        at 1s when Shared["Coordinator"].acked != true then
            emit A -> B: "REQ";
    }
}
```

```sh
target/release/sarita-arena-runner run quickstart/retry.arena
target/release/sarita-arena-runner explore quickstart/retry.arena --max-losses 2 --max-duration 5s --out lost.json
target/release/sarita-arena-runner replay lost.json
```

The first command passes (exit code 0). The second finds that the run fails when both requests are lost (exit code 1) and
writes that case to `lost.json`; the third repeats it.

## Commands

| Command | What it does |
|---|---|
| `run <file.arena>` | Run a scenario; with `--env <env.arena>` against real services, in real time |
| `run <folder>` | Run every scenario in a folder |
| `suite <suite.arena>` | Run a suite: hooks, many scenarios, one environment, retries |
| `explore <file.arena>` | Search for lost (with `--ties` also reordered) messages that make a scenario fail |
| `replay <cx.json>` | Run a case written by `explore` again |
| `sweep <file.arena>` | Run one scenario with many seeds |
| `contract show\|draft\|check` | OpenAPI and AsyncAPI: summarise a description, draft one from a trace, check a trace |
| `fmt <file.arena>` | Format a scenario file |
| `trace <file.jsonl>` | List the frames of a trace, or those that a filter expression matches |
| `filter <expr>` | Check a filter expression |
| `wire check\|decode\|encode` | Check a description of a binary message format, or use it on one message (experimental) |
| `protocols` | List the protocols a live run can name |
| `adapter check` | Check a protocol adapter without a run |
| `serve` | Serve the files, traces and reports of a folder over HTTP (experimental; feature `serve`) |

Exit codes of `run`: 0 passed, 1 failed, 2 an error or bad usage.

A scenario can start programs and run commands on your machine: run only files you trust.

## Platforms

macOS and Linux. On Windows, run the Linux version in a container (`Container/Dockerfile`); a native Windows build is
untested.

## Check

`Tools/ci.sh` runs every check: the build, the tests, the web interface, the tool tested with itself, and stored outputs. It
needs Node, Python 3 and, for the stored outputs of TypeScript mocks, `esbuild` on the `PATH`. Checks that need parts which are not in this repository are skipped, and the summary names them.

## How this was built

Much of this code was written with AI coding assistants, Anthropic's Claude and Google's Gemini, under the author's direction and review. The author is responsible for it.

## Acknowledgements

The rule language of mocks is the one defined by the
[Grule Rule Engine](https://github.com/hyperjumptech/grule-rule-engine). The rule engine is
[sarita-stream](https://github.com/globalflea/sarita-stream), parts of which are ported from it.

## Licence

Apache License, Version 2.0; parts are derived from projects under the MIT licence. See [LICENSE](LICENSE), [NOTICE](NOTICE)
and [LICENSES](LICENSES). `js/resources/ajv-bundle.js` holds other projects' code under their own licences:
[js/resources/THIRD_PARTY_LICENSES.txt](js/resources/THIRD_PARTY_LICENSES.txt).
