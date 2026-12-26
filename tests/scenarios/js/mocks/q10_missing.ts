import { defineMock } from "@sarita-arena/sdk";
import { nothing } from "./no_such_file.ts";
export default defineMock({ functions: { Total: () => nothing } });
