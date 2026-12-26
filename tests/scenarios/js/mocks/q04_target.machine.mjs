import { defineMachine } from "@sarita-arena/sdk";
export default defineMachine({ initial: "A", states: { A: { on: { "GET /x": { target: "Nowhere" } } } } });
