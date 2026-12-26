export function defineMock(spec) { return { kind: "mock", functions: spec.functions ?? {}, handlers: spec.handlers ?? {} }; }
export function defineMachine(spec) {
  const { functions, handlers, ...machine } = spec;
  return { kind: "machine", machine, functions: functions ?? {}, handlers: handlers ?? {} };
}
export const respond = (status, body = null, headers = {}, delayMs = 0) => ({ effect: "respond", status, body, headers, delayMs });
export const send = (target, type, payload = null, delayMs = 0) => ({ effect: "send", target, type, payload, delayMs });
export const startTimer = (name, delayMs) => ({ effect: "startTimer", name, delayMs });
export const cancelTimer = (name) => ({ effect: "cancelTimer", name });
export const record = (type, payload = null) => ({ effect: "record", type, payload });
export const log = (text) => ({ effect: "log", text: String(text) });
export const arrive = (barrier) => ({ effect: "arrive", barrier });
export const set = (fact, value) => ({ effect: "set", fact, value });
export const noAnswer = () => ({ effect: "noAnswer" });
export const closeConnection = () => ({ effect: "closeConnection" });
export const request = (target, method, path, body = null, headers = {}, delayMs = 0, tag = null) => ({ effect: "request", target, method, path, body, headers, delayMs, tag });
