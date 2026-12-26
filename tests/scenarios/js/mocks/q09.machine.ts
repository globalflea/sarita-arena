// Probe q09: defineMachine in TypeScript (Swift's MockScriptTests.typeScript, plus a second state).
import { defineMachine } from "@sarita-arena/sdk";
interface Job { id: string }
const travel = (job: Job): number => job.id.length * 100;
export default defineMachine({
  initial: "Idle",
  states: {
    Idle: { on: { "POST /store": { target: "Busy", respond: [202, { t: "$Travel(request.body)" }] } } },
    Busy: { on: { "POST /store": { respond: [409, { reason: "busy" }] } } },
  },
  functions: { Travel: travel },
});
