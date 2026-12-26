// Probe q02: a lift. "POST /lifts/{id}/call": mentioned in a comment before its real line.
import { defineMachine, log, record } from "@sarita-arena/sdk";

/* Idle-A: also only a comment */
export default defineMachine({
  initial: "Idle-A",
  states: {
    "Idle-A": {
      on: {
        start: { record: ["BOOT", { id: "$self.id" }], log: "booted" },
        "POST /lifts/{id}/call": {
          when: "request.body.floor > 0",
          target: "Moving",
          respond: [202, { floor: "$request.body.floor", lift: "$self.id" }, 3],
          set: { floor: "$request.body.floor", trips: "$trips + 1" },
          startTimer: ["travel", "TravelTime"],
        },
        "post /lifts/{id}/call": { respond: [400, { error: "floor must be positive" }] },
        "GET /lifts/{id}": { respond: [200, { state: "$state", trips: "$trips" }] },
        "event:FAULT": { target: "Broken", record: ["FAULT", { code: "$event.data.code" }], handle: ["note", "fault"] },
      },
    },
    Moving: {
      on: {
        "POST /lifts/{id}/call": { respond: [409, { error: "moving" }] },
        "timer:travel": {
          target: "Idle-A",
          send: [["Hub", "ARRIVED", { floor: "$floor" }, 2], ["Hub", "DOORS", { open: true }]],
          arrive: "up",
          cancelTimer: "never",
        },
      },
    },
    Broken: { on: { "GET /lifts/{id}": { respond: 503 } } },
  },
  functions: { TravelTime: () => 250 + Math.floor(Math.random() * 100) },
  handlers: { note: (ctx) => [log("note " + ctx.args.join(",") + " in " + ctx.state), record("NOTED", ctx.args)] },
});
