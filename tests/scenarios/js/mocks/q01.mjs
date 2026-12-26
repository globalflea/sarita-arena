// Probe q01: every effect kind, and the ways a handler can go wrong.
import { defineMock, respond, send, startTimer, cancelTimer, record, log, arrive, set } from "@sarita-arena/sdk";
import { square } from "./q01_util.mjs";

export default defineMock({
  functions: {
    Square: (n) => square(n),
    Stamp: () => new Date().toISOString() + " " + Date() + " " + new Date(2026, 1, 3, 4, 5).toLocaleString(),
    Draw: () => Math.random(),
    Pair: (...all) => ({ all, count: all.length, kinds: all.map((x) => typeof x) }),
  },
  handlers: {
    all(ctx) {
      return [
        respond(201, { n: ctx.args[0], state: ctx.state, label: ctx.facts.label, self: ctx.self, arena: ctx.arena,
                       path: ctx.request.path }, { "x-kind": "all", "x-number": 7 }, 5),
        send("Hub", "SENT", { n: ctx.args[0] }, 12.5),
        startTimer("t1", 20),
        startTimer("t2", 30),
        cancelTimer("t2"),
        record("NOTE", { at: Date.now() }),
        record("PLAIN"),
        log("handled " + ctx.request.method + " " + ctx.request.path),
        arrive("gate"),
        set("seen", (ctx.facts.seen ?? 0) + 1),
      ];
    },
    bad() {
      return [
        { effect: "teleport" },
        { effect: "send", target: "Hub" },
        { effect: "startTimer", name: "x", delayMs: -1 },
        { effect: "startTimer", name: "x", delayMs: 1e20 },
        { effect: "send", target: "Hub", type: "LATE", delayMs: 1e11 },
        { effect: "cancelTimer" },
        { effect: "arrive" },
        { effect: "set", fact: "state", value: "Hacked" },
        { effect: "set" },
        respond(99999),
        42,
      ];
    },
    boom() { throw new Error("jammed\nhard"); },
    tickle(ctx) { return ctx.event.type === "TICKLE" ? log("tickled " + JSON.stringify(ctx.event)) : null; },
  },
});
