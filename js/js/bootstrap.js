// Copyright (c) 2026 the Sarita project authors
// Global code run before a mock module: virtual time and randomness, and the call bridge (Swift ScriptSDK.bootstrap).
(() => {
  // DATE
  Math.random = () => __arenaRandom();
  globalThis.__arena = {
    module: null,
    describe() {
      const m = this.module ?? {};
      return JSON.stringify({
        kind: m.kind ?? "mock",
        functions: Object.keys(m.functions ?? {}).sort(),
        handlers: Object.keys(m.handlers ?? {}).sort(),
        machine: m.machine == null ? null : JSON.stringify(m.machine),
      });
    },
    call(kind, name, argumentsJSON) {
      const m = this.module ?? {};
      const table = kind === "function" ? m.functions : m.handlers;
      const f = table ? table[name] : undefined;
      if (typeof f !== "function") throw new Error(kind + " '" + name + "' is not defined in the module");
      const input = JSON.parse(argumentsJSON);
      const result = kind === "function" ? f(...input) : f(input);
      return JSON.stringify(result === undefined ? null : result);
    },
  };
})();
