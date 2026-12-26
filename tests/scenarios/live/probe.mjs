// Probe service for the live differential test. Plain Node, no packages.
//   PORT          port (default 3951)
//   SLOW_MS       GET /slow waits this long before answering (default 1500)
//   RELAY_URL     POST /relay forwards its body to `${RELAY_URL}/echo` and answers with the status it got
//   IGNORE_TERM   "1": SIGTERM is ignored (Arena must SIGKILL after its grace period)
//   ACCESS_LOG    "1": every request is logged as one line, `access METHOD URL HEADERS BODY` (headers as JSON, sorted)
//   GET /health · GET /slow · POST /orders → 201 { id: 7 } · POST /relay · POST /echo → 200 body · POST /events
//   POST /api/report → 202 { received: true }
import http from "node:http";

const port = Number(process.env.PORT ?? 3951);
if (process.env.IGNORE_TERM === "1") process.on("SIGTERM", () => console.log("ignoring SIGTERM"));
const send = (res, status, body) => {
  res.writeHead(status, { "content-type": "application/json" });
  res.end(JSON.stringify(body));
};
const read = (req) => new Promise((resolve) => {
  let text = "";
  req.on("data", (c) => (text += c));
  req.on("end", () => resolve(text));
});

const accessLog = process.env.ACCESS_LOG === "1";
const sorted = (headers) => Object.fromEntries(Object.entries(headers).sort(([a], [b]) => (a < b ? -1 : 1)));

http.createServer(async (req, res) => {
  const body = await read(req);
  if (accessLog) console.log(`access ${req.method} ${req.url} ${JSON.stringify(sorted(req.headers))} ${body}`);
  if (req.url === "/health") return send(res, 200, { ok: true });
  if (req.url === "/slow") {
    setTimeout(() => send(res, 200, { slow: true }), Number(process.env.SLOW_MS ?? 1500));
    return;
  }
  if (req.method === "POST" && req.url === "/orders") return send(res, 201, { id: 7 });
  if (req.method === "POST" && req.url === "/echo") return send(res, 200, body ? JSON.parse(body) : {});
  if (req.method === "POST" && req.url === "/relay") {
    try {
      const reply = await fetch(`${process.env.RELAY_URL}/echo`, {
        method: "POST", headers: { "content-type": "application/json" }, body,
        signal: AbortSignal.timeout(1500),
      });
      return send(res, reply.status, { relayed: reply.status });
    } catch {
      return send(res, 504, { relayed: 0 });
    }
  }
  if (req.method === "POST" && req.url === "/api/report") return send(res, 202, { received: true });
  if (req.method === "POST" && req.url === "/events") { console.log(`event ${body}`); return send(res, 200, {}); }
  send(res, 404, { error: "not found" });
}).listen(port, "127.0.0.1", () => console.log(`probe listening on ${port}`));
