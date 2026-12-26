import { defineMachine } from "@sarita-arena/sdk";
export default defineMachine({
  initial: "Idle-A",
  states: {
    "Idle-A": { on: { "POST /a": { target: "Idle_A", respond: 200 } } },
    Idle_A: { on: { "POST /b": { target: "Idle-A", respond: 201 } } },
  },
});
