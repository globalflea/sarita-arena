// Probe q09: a TypeScript module for a GRL mock (functions and a handler), importing another TypeScript file.
import { defineMock, respond, send, record } from "@sarita-arena/sdk";
import { Grade, PriceList, gradeOf, type Line } from "./q09_lib.ts";

const prices = new PriceList<number>({ "A-1": 12.5 });

export default defineMock({
  functions: {
    Total: (qty: number, unit: number): number => qty * unit,
  },
  handlers: {
    price(ctx: { args: Line[] }) {
      const line = ctx.args[0];
      const total = prices.get(line.sku) * line.qty;
      const grade: Grade = gradeOf(line.qty);
      return [
        respond(200, { total, grade: Grade[grade] }),
        send("Hub", "PRICED", { sku: line.sku }, 1),
        record("GRADE", { grade }),
      ];
    },
  },
});
